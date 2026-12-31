//! Laying out: how large each object is and where it goes. Only what changed, what is
//! round it and what is in it are worked out again.

use std::rc::Rc;

use placewright_core::value::UDim2;
use placewright_text::{Fonts, Request, TextLayout};

use crate::arrange::Pages;
use crate::style::{Aspect, Kind, Object, Parts};
use crate::tree::{Canvas, Placed, Tree, Words};

/// What a parent tells an object: where to be, how it is turned and what shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Inputs {
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// What its insides are laid out in, as [`Measured`] has them.
    pub room: [f32; 2],
    pub avail: [f32; 2],
    /// The point the parent turns about, and by how much.
    pub pivot: [f32; 2],
    pub rotation: f32,
    pub scale: f32,
    pub clip: [f32; 4],
}

/// How many answers a node keeps of how large it is.
const KEPT: usize = 6;

/// What a parent offers an object that is to say how large it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Offer {
    /// What the scale of its `Size` is of.
    pub room: [f32; 2],
    /// How far it may grow before its words wrap and its lists break: more than `room`
    /// in a parent that is to grow with it.
    pub avail: [f32; 2],
    /// The sides of the parent that wait for how large this is.
    pub loose: [bool; 2],
    /// Whether how far what is in it reaches is asked too.
    pub reach: bool,
    /// What a flexible list made of its sides.
    pub fixed: [Option<f32>; 2],
}

impl Offer {
    /// Without what makes no difference to an object, so that an answer it gave holds
    /// for as many offers as it can.
    fn for_object(mut self, object: &Object, parts: &Parts) -> Offer {
        let shares = [object.size.x.scale, object.size.y.scale];
        for axis in [0, 1] {
            let used = match object.size_constraint {
                0 => shares[axis] != 0.0,
                constraint => constraint as usize == axis + 1 && shares != [0.0; 2],
            };
            if !used && parts.aspect.is_none() {
                self.room[axis] = 0.0;
            }
            self.loose[axis] &= shares[axis] != 0.0;
            if !object.automatic[axis] && !self.loose[axis] {
                self.avail[axis] = 0.0;
            }
        }
        self
    }
}

/// How large an object is, and what its insides are laid out in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Measured {
    /// Less than nothing along a side that goes back from its corner: left, or up.
    pub size: [f32; 2],
    /// How far right and down it and what is in it reach, from its corner.
    pub reach: [f32; 2],
    /// The box what is in it is placed in: less than its size where that had to grow past
    /// its limit, or grew in the second round.
    pub room: [f32; 2],
    pub avail: [f32; 2],
}

/// The room objects are arranged in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Space {
    pub room: [f32; 2],
    pub avail: [f32; 2],
    /// The sides that grow with what is in them, so that nothing is spread along them.
    pub open: [bool; 2],
    pub loose: [bool; 2],
    /// Whether what is in the objects counts as well as their own boxes.
    pub reach: bool,
}

impl Space {
    /// Room whose size is known.
    pub fn closed(room: [f32; 2]) -> Space {
        Space {
            room,
            avail: room,
            open: [false; 2],
            loose: [false; 2],
            reach: false,
        }
    }

    pub fn offer(&self) -> Offer {
        Offer {
            room: self.room,
            avail: self.avail,
            loose: self.loose,
            reach: self.reach,
            fixed: [None; 2],
        }
    }
}

/// An object's `UISizeConstraint` in pixels. One that has it is never of a negative size.
pub(crate) fn limits(parts: &Parts, scale: f32) -> ([f32; 2], [f32; 2]) {
    match parts.limits {
        Some((least, most)) => (
            least.map(|n| n.max(0.0) * scale),
            most.map(|n| n.max(0.0) * scale),
        ),
        None => ([f32::NEG_INFINITY; 2], [f32::INFINITY; 2]),
    }
}

/// Farther than anything of a layer.
pub(crate) const FAR: f32 = 100_000.0;
pub(crate) const UNCLIPPED: [f32; 4] = [-FAR, -FAR, FAR, FAR];

pub(crate) fn lengths(udim: UDim2, whole: [f32; 2], scale: f32) -> [f32; 2] {
    [
        udim.x.length(whole[0], scale),
        udim.y.length(whole[1], scale),
    ]
}

/// `UIPadding`'s left, top, right and bottom in pixels, and what a ready-made look adds
/// to each.
pub(crate) fn padding(parts: &Parts, size: [f32; 2], scale: f32) -> [f32; 4] {
    let own = parts.inset * scale;
    let edges = match parts.padding {
        Some([left, top, right, bottom]) => [
            left.length(size[0], scale),
            top.length(size[1], scale),
            right.length(size[0], scale),
            bottom.length(size[1], scale),
        ],
        None => [0.0; 4],
    };
    edges.map(|edge| edge + own)
}

pub(crate) fn within(size: [f32; 2], padding: [f32; 4]) -> [f32; 2] {
    [
        (size[0] - padding[0] - padding[2]).max(0.0),
        (size[1] - padding[1] - padding[3]).max(0.0),
    ]
}

/// The box two boxes share, each left, top, right and bottom. Its right is not past its
/// left, or its bottom its top, where they share none.
pub fn overlap(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// A point turned clockwise about another, y down.
pub fn turn(point: [f32; 2], about: [f32; 2], degrees: f32) -> [f32; 2] {
    if degrees == 0.0 {
        return point;
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let [x, y] = [point[0] - about[0], point[1] - about[1]];
    [about[0] + x * cos - y * sin, about[1] + x * sin + y * cos]
}

/// The size an aspect ratio gives. Both sides take the sign of the one it goes by, and a
/// size cut down to the parent's is never negative, as in Studio.
pub(crate) fn with_aspect(aspect: Option<Aspect>, size: [f32; 2], parent: [f32; 2]) -> [f32; 2] {
    let Some(aspect) = aspect else {
        return size;
    };
    let ratio = aspect.ratio;
    let fit = |most: [f32; 2]| {
        if most[0].abs() <= most[1].abs() * ratio {
            [most[0], most[0] / ratio]
        } else {
            [most[1] * ratio, most[1]]
        }
    };
    if !aspect.with_parent {
        return fit(size);
    }
    let wanted = if aspect.by_height {
        [size[1] * ratio, size[1]]
    } else {
        [size[0], size[0] / ratio]
    };
    let long = wanted.map(f32::abs);
    if long[0] > parent[0] || long[1] > parent[1] {
        fit([long[0].min(parent[0]), long[1].min(parent[1])])
    } else {
        wanted
    }
}

/// Lays the layers out.
pub(crate) struct Solver<'a> {
    pub tree: &'a mut Tree,
    pub fonts: &'a mut Fonts,
    pub pages: &'a mut Pages,
    /// How many of the window's pixels one of the interface's is.
    pub pixels: f32,
    /// The text box being typed in.
    pub focus: Option<usize>,
    /// Its text with what an input method is composing in it, while one is.
    pub composed: Option<Rc<str>>,
    /// Every node placed in this round.
    pub placed: Vec<usize>,
}

impl Solver<'_> {
    /// The words an object shows, laid out for a box of `bounds`. `None` if it is not of
    /// a class that shows text.
    pub fn words(
        &mut self,
        index: usize,
        bounds: [f32; 2],
        scale: f32,
        keep: bool,
    ) -> Option<Rc<TextLayout>> {
        let node = self.tree.get(index);
        let object = self.tree.object(index)?;
        let style = object.text.as_ref()?;
        let typing = self.focus == Some(index);
        let composed = self.composed.clone().filter(|_| typing);
        let placeholder = style.typing.is_some() && style.text.is_empty() && composed.is_none();
        let generation = self.fonts.generation();
        if let Some(words) = &node.words {
            if words.bounds == bounds
                && words.scale == scale
                && words.placeholder == placeholder
                && (words.generation == generation || !words.layout.pending)
            {
                return Some(words.layout.clone());
            }
        }
        let node_text = node.translated.as_ref();
        let text = match &style.typing {
            Some(typing) if placeholder => node_text.unwrap_or(&typing.placeholder),
            Some(_) => composed.as_ref().unwrap_or(&style.text),
            None => node_text.unwrap_or(&style.text),
        };
        let limits = node.parts.text_limits;
        let scaled = style.scaled.then(|| {
            let (least, most) = limits.unwrap_or((1.0, 100.0));
            (least.max(1.0) * scale, most.max(least).max(1.0) * scale)
        });
        let size = match limits {
            Some((least, most)) => style.size.min(most.max(least)).max(least),
            None => style.size,
        };
        let request = Request {
            rich: style.rich && !typing && !placeholder,
            // The larger or smaller text of a `UIScale` is of a whole size again.
            size: (size * scale + 0.001).floor().max(1.0),
            pixels: self.pixels,
            line_height: style.line_height,
            bounds: Some(bounds),
            wrapped: style.wrapped,
            scaled,
            truncate: if typing {
                Default::default()
            } else {
                style.truncate
            },
            x_align: style.x_align,
            y_align: style.y_align,
            max_graphemes: style.max_graphemes,
            direction: style.direction,
            features: &style.features,
            ..Request::new(text, &style.face, style.size)
        };
        let layout = Rc::new(self.fonts.layout(&request));
        if keep {
            self.tree.get_mut(index).words = Some(Words {
                bounds,
                scale,
                generation,
                placeholder,
                layout: layout.clone(),
            });
        }
        Some(layout)
    }

    /// Whether a node is a `Path2D`, which takes no room.
    pub fn is_path(&self, index: usize) -> bool {
        let object = self.tree.object(index);
        object.is_some_and(|object| object.kind == Kind::Path)
    }

    /// How large an object is in what its parent offers. The answer is kept in the node
    /// as `settled` too.
    pub fn measure(&mut self, index: usize, offer: Offer, scale: f32) -> Measured {
        let Some(object) = self.tree.object(index) else {
            return Measured::default();
        };
        let offer = offer.for_object(object, &self.tree.get(index).parts);
        let known = self.tree.get(index).measured.iter().find(|(of, by, _)| {
            let same = Offer {
                reach: offer.reach,
                ..*of
            };
            *by == scale && same == offer && (of.reach || !offer.reach)
        });
        let measured = match known {
            Some((_, _, measured)) => *measured,
            None => {
                let measured = self.measure_new(index, offer, scale);
                let kept = &mut self.tree.get_mut(index).measured;
                if kept.len() >= KEPT {
                    kept.remove(0);
                }
                kept.push((offer, scale, measured));
                measured
            }
        };
        self.tree.get_mut(index).settled = measured;
        measured
    }

    /// An automatic side is found in two rounds, as Roblox was seen to: what is in the
    /// object is first laid out in all the room there is if a layout places it, or else
    /// in the object's own `Size`, and then once more in what that came to.
    fn measure_new(&mut self, index: usize, offer: Offer, scale: f32) -> Measured {
        let Some(object) = self.tree.object(index) else {
            return Measured::default();
        };
        let parts = &self.tree.get(index).parts;
        let own = parts.scale;
        let inner = scale * own;
        let aspect = parts.aspect;
        let has_layout = parts.layout.is_some();
        let basis = match object.size_constraint {
            1 => [offer.room[0]; 2],
            2 => [offer.room[1]; 2],
            _ => offer.room,
        };
        let size = lengths(object.size, basis, scale).map(|n| n * own);
        let size = [0, 1].map(|axis| offer.fixed[axis].unwrap_or(size[axis]));
        let (least, most) = limits(parts, inner);
        let limit = |axis: usize, n: f32| {
            if offer.fixed[axis].is_some() {
                n
            } else {
                n.min(most[axis]).max(least[axis])
            }
        };
        let automatic = [0, 1].map(|axis| object.automatic[axis] && offer.fixed[axis].is_none());
        let scrolls = object.scroll.is_some();
        let has_words = object.text.is_some() && object.automatic != [false; 2];
        // What the parent's own size waits for: its share of that says nothing yet, and
        // it is as large as what is in it.
        let loose = [0, 1].map(|axis| {
            let share = [object.size.x.scale, object.size.y.scale][axis];
            offer.loose[axis] && !automatic[axis] && share != 0.0 && !scrolls
        });
        let open = [0, 1].map(|axis| automatic[axis] || loose[axis]);

        let mut size = [0, 1].map(|axis| limit(axis, size[axis]));
        let avail = [0, 1].map(|axis| {
            if open[axis] {
                (offer.avail[axis] * own).min(most[axis])
            } else {
                size[axis].abs()
            }
        });
        // What is in a side that goes back is laid out in its box all the same.
        let mut room = [0, 1].map(|axis| {
            if automatic[axis] {
                size[axis].max(0.0)
            } else {
                size[axis].abs()
            }
        });
        let mut reach = size;
        if open != [false; 2] || (offer.reach && !scrolls) {
            if has_words {
                let edges = padding(&self.tree.get(index).parts, room, inner);
                let bounds = within(avail, edges);
                if let Some(words) = self.words(index, bounds, inner, false) {
                    for axis in [0, 1] {
                        let need = words.size[axis] + edges[axis] + edges[axis + 2];
                        if automatic[axis] {
                            size[axis] = limit(axis, size[axis].max(need));
                        }
                        if loose[axis] {
                            reach[axis] = reach[axis].max(need);
                        }
                    }
                }
            }
            let first = [0, 1].map(|axis| {
                if open[axis] && has_layout {
                    avail[axis]
                } else {
                    room[axis]
                }
            });
            let mut space = Space {
                room: first,
                avail,
                open,
                loose: if has_layout { [false; 2] } else { open },
                reach: !has_layout,
            };
            let need = self.need(index, space, inner);
            for axis in [0, 1] {
                if automatic[axis] {
                    size[axis] = size[axis].max(need[axis]);
                    room[axis] = size[axis].min(most[axis]);
                }
                reach[axis] = reach[axis].max(need[axis]).max(size[axis]);
            }
            if automatic != [false; 2] && room != first {
                space.room = [0, 1].map(|axis| if loose[axis] { first[axis] } else { room[axis] });
                space.loose = if has_layout { [false; 2] } else { loose };
                let need = self.need(index, space, inner);
                for axis in [0, 1] {
                    if automatic[axis] {
                        size[axis] = size[axis].max(need[axis]);
                    }
                    reach[axis] = reach[axis].max(need[axis]).max(size[axis]);
                }
            }
        }
        if automatic != [true; 2] && offer.fixed == [None; 2] {
            let fitted = with_aspect(aspect, size, offer.room);
            if fitted != size {
                size = fitted;
                room = fitted.map(f32::abs);
                reach = [0, 1].map(|axis| reach[axis].max(size[axis]));
            }
        }
        Measured {
            size,
            reach,
            room,
            avail,
        }
    }

    /// The size an object needs for what is in it, laid out in a box of `space`.
    fn need(&mut self, index: usize, space: Space, scale: f32) -> [f32; 2] {
        let edges = padding(&self.tree.get(index).parts, space.room, scale);
        let inside = Space {
            room: within(space.room, edges),
            avail: within(space.avail, edges),
            ..space
        };
        let arranged = self.arrange(index, inside, scale);
        [0, 1].map(|axis| arranged.extent[axis] + edges[axis] + edges[axis + 2])
    }

    /// Puts an object, and what is in it, where its parent says.
    pub fn place(&mut self, index: usize, inputs: Inputs) {
        let node = self.tree.get(index);
        if !node.stale && !node.below && node.inputs == Some(inputs) {
            return;
        }
        let Some(object) = self.tree.object(index) else {
            return;
        };
        let size = inputs.size;
        let middle = [
            inputs.position[0] + size[0] / 2.0,
            inputs.position[1] + size[1] / 2.0,
        ];
        let centre = turn(middle, inputs.pivot, inputs.rotation);
        // The box itself, whichever way its size goes from its corner.
        let back = size.map(|n| n < 0.0);
        let size = size.map(f32::abs);
        let position = [centre[0] - size[0] / 2.0, centre[1] - size[1] / 2.0];
        let rotation = inputs.rotation + object.rotation;
        let scale = inputs.scale * node.parts.scale;
        let mut inner_clip = inputs.clip;
        // A turned frame clips nothing, as Roblox documents.
        let clips = object.clips && rotation % 360.0 == 0.0;
        let edges = padding(&node.parts, inputs.room, scale);
        let mut origin = [position[0] + edges[0], position[1] + edges[1]];
        let mut space = Space {
            avail: within(inputs.avail, edges),
            ..Space::closed(within(inputs.room, edges))
        };
        let mut canvas = Canvas::default();
        if object.scroll.is_some() {
            canvas = self.canvas(index, size, scale);
            let left = position[0] + canvas.left;
            if clips {
                let window = [
                    left,
                    position[1],
                    left + canvas.window[0],
                    position[1] + canvas.window[1],
                ];
                inner_clip = overlap(inner_clip, window);
            }
            let whole = [0, 1].map(|axis| canvas.canvas[axis].max(canvas.window[axis]));
            let edges = padding(&self.tree.get(index).parts, canvas.window, scale);
            origin = [
                left + edges[0] - canvas.position[0] - canvas.stretch[0],
                position[1] + edges[1] - canvas.position[1] - canvas.stretch[1],
            ];
            space = Space::closed(within(whole, edges));
        } else if clips {
            let own = [
                position[0],
                position[1],
                position[0] + size[0],
                position[1] + size[1],
            ];
            inner_clip = overlap(inner_clip, own);
        }
        let place = Placed {
            position,
            size,
            back,
            rotation,
            scale,
            clip: inputs.clip,
            inner_clip,
        };
        self.words(index, within(size, edges), scale, true);
        let node = self.tree.get_mut(index);
        node.stale = false;
        node.below = false;
        node.inputs = Some(inputs);
        node.place = place;
        node.canvas = canvas;
        self.placed.push(index);
        self.fill(index, origin, space, place);
    }

    /// Places everything in a node, whose room starts at `origin`.
    pub fn fill(&mut self, index: usize, origin: [f32; 2], space: Space, place: Placed) {
        let arranged = self.arrange(index, space, place.scale);
        if let Some((id, _)) = &self.tree.get(index).parts.layout {
            self.pages.contents.insert(*id, arranged.extent);
            if let Some(grid) = arranged.grid {
                self.pages.cells.insert(*id, grid);
            }
        }
        let mut rows = Vec::new();
        for (row, cells) in arranged.cells {
            rows.push(row);
            let node = self.tree.get_mut(row);
            if node.cells.as_ref() != Some(&cells) {
                node.cells = Some(cells);
                node.stale = true;
            }
        }
        for (child, offset, size) in arranged.items {
            let row = rows.contains(&child);
            let node = self.tree.get_mut(child);
            if node.cells.is_some() && !row {
                node.cells = None;
                node.stale = true;
            }
            // A side its parent made another than it asked for is as any of a known size.
            let settled = node.settled;
            let or_size = |axis: usize, of: [f32; 2]| {
                if settled.size[axis] == size[axis] {
                    of[axis]
                } else {
                    size[axis].abs()
                }
            };
            let inputs = Inputs {
                position: [origin[0] + offset[0], origin[1] + offset[1]],
                size,
                room: [0, 1].map(|axis| or_size(axis, settled.room)),
                avail: [0, 1].map(|axis| or_size(axis, settled.avail)),
                pivot: place.centre(),
                rotation: place.rotation,
                scale: place.scale,
                clip: place.inner_clip,
            };
            self.place(child, inputs);
        }
    }

    /// How a scrolling frame's canvas lies in it.
    fn canvas(&mut self, index: usize, size: [f32; 2], scale: f32) -> Canvas {
        let Some(style) = self
            .tree
            .object(index)
            .and_then(|object| object.scroll.as_deref())
            .cloned()
        else {
            return Canvas::default();
        };
        let bar = style.bar * scale;
        let mut window = size;
        let mut canvas = [0.0; 2];
        let mut bars = [false; 2];
        // The bar that takes room may make the other one needed, so twice round.
        for _ in 0..2 {
            canvas = lengths(style.canvas, window, scale);
            if style.automatic != [false; 2] {
                let edges = padding(&self.tree.get(index).parts, window, scale);
                let room = within([0, 1].map(|axis| canvas[axis].max(window[axis])), edges);
                let space = Space {
                    open: style.automatic,
                    reach: true,
                    ..Space::closed(room)
                };
                let arranged = self.arrange(index, space, scale);
                for axis in [0, 1] {
                    if style.automatic[axis] {
                        let need = arranged.extent[axis] + edges[axis] + edges[axis + 2];
                        canvas[axis] = canvas[axis].max(need);
                    }
                }
            }
            for axis in [0, 1] {
                let needed = canvas[axis] > window[axis] + 0.01 && style.ways[axis];
                bars[axis] = match style.insets[axis] {
                    1 => needed,
                    2 => true,
                    _ => false,
                };
            }
            // The bar across is along the bottom and takes from the height.
            window = [
                (size[0] - if bars[1] { bar } else { 0.0 }).max(0.0),
                (size[1] - if bars[0] { bar } else { 0.0 }).max(0.0),
            ];
        }
        let mut lies = Canvas {
            window,
            left: if bars[1] && style.bar_left { bar } else { 0.0 },
            canvas,
            position: [0.0; 2],
            stretch: self.tree.get(index).stretch,
        };
        let reach = lies.reach();
        lies.position = [0, 1].map(|axis| style.position[axis].clamp(0.0, reach[axis]));
        lies
    }

    /// The corner of the box an object with no layout to place it has in its parent's
    /// room, and what it measures.
    pub fn own_box(&mut self, index: usize, space: Space, scale: f32) -> ([f32; 2], Measured) {
        let Some(Object {
            position, anchor, ..
        }) = self.tree.object(index)
        else {
            return ([0.0; 2], Measured::default());
        };
        let (position, anchor) = (*position, *anchor);
        // What it may take grows from its anchor: to the far side, to the near one, or
        // so much of each.
        let at = lengths(position, space.avail, scale);
        let avail = [0, 1].map(|axis| {
            let after = space.avail[axis] - at[axis];
            (after + (at[axis] - after) * anchor[axis]).max(0.0)
        });
        let offer = Offer {
            avail,
            ..space.offer()
        };
        let measured = self.measure(index, offer, scale);
        let at = lengths(position, space.room, scale);
        let corner = [0, 1].map(|axis| at[axis] - anchor[axis] * measured.size[axis]);
        (corner, measured)
    }
}
