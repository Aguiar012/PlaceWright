//! What the layout objects do: `UIListLayout`, `UIGridLayout`, `UITableLayout` and
//! `UIPageLayout`, and objects placed by their own `Position` where there is none.

use std::collections::HashMap;

use placewright_core::easing::{ease, EasingDirection, EasingStyle};
use placewright_core::value::{UDim, UDim2};
use placewright_core::InstanceId;

use crate::solve::{lengths, limits, with_aspect, Offer, Solver, Space};
use crate::style::{Aspect, Layout, LayoutKind};
use crate::tree::Item;

/// Where the children of a node go in its room.
#[derive(Debug, Default)]
pub(crate) struct Arranged {
    pub items: Vec<Item>,
    /// How far right and down they reach.
    pub extent: [f32; 2],
    /// Where a table's cells go in each of its rows.
    pub cells: Vec<(usize, Vec<Item>)>,
    /// A grid's cell size and how many cells it has each way.
    pub grid: Option<([f32; 2], [f32; 2])>,
}

/// Where a `UIPageLayout` is among its pages.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Page {
    pub current: Option<InstanceId>,
    /// The place it slides from, and how long it has.
    pub from: f32,
    pub elapsed: f32,
    pub sliding: bool,
    /// Where it was last shown.
    pub shown: f32,
}

/// Every `UIPageLayout`, and what the layouts found out for scripts to read.
#[derive(Debug, Default)]
pub(crate) struct Pages {
    pub states: HashMap<InstanceId, Page>,
    /// The size of what each layout arranged, and a grid's cell size and count.
    pub contents: HashMap<InstanceId, [f32; 2]>,
    pub cells: HashMap<InstanceId, ([f32; 2], [f32; 2])>,
}

/// Where something of `size` starts in `room`.
fn aligned(align: i8, room: f32, size: f32) -> f32 {
    match align {
        -1 => 0.0,
        0 => (room - size) / 2.0,
        _ => room - size,
    }
}

/// How a flex alignment spreads the room left over among `count` things: the space
/// before the first, and that added between each two.
fn spread(flex: u32, left: f32, count: usize) -> Option<(f32, f32)> {
    let count = count as f32;
    if left < 0.0 && flex != 0 {
        return Some((0.0, 0.0));
    }
    match flex {
        2 => Some((left / count / 2.0, left / count)),
        3 if count > 1.0 => Some((0.0, left / (count - 1.0))),
        3 => Some((0.0, 0.0)),
        4 => Some((left / (count + 1.0), left / (count + 1.0))),
        _ => None,
    }
}

/// Shares the room that is left along a line, or lacking, among its items by weight. Each
/// is its length, its weight, and the least and the most it may be; what one cannot take
/// goes to the others.
fn share(items: &[(f32, f32, [f32; 2])], left: f32) -> Vec<f32> {
    let mut out: Vec<f32> = items.iter().map(|item| item.0).collect();
    let mut stuck = vec![false; items.len()];
    for _ in 0..items.len() {
        let free = |stuck: &[bool]| {
            let free = items.iter().zip(stuck).filter(|(_, stuck)| !**stuck);
            free.map(|(item, _)| item.1).sum::<f32>()
        };
        let taken: f32 = out
            .iter()
            .zip(items)
            .zip(&stuck)
            .filter(|(_, stuck)| **stuck)
            .map(|((long, item), _)| long - item.0)
            .sum();
        let whole = free(&stuck);
        if whole <= 0.0 {
            break;
        }
        let each = (left - taken) / whole;
        let wanted = |item: &(f32, f32, [f32; 2])| item.0 + each * item.1;
        let kept =
            |item: &(f32, f32, [f32; 2])| wanted(item).min(item.2[1]).max(item.2[0].max(0.0));
        let over: f32 = items
            .iter()
            .zip(&stuck)
            .filter(|(item, stuck)| !**stuck && item.1 > 0.0)
            .map(|(item, _)| kept(item) - wanted(item))
            .sum();
        let mut settled = true;
        for (at, item) in items.iter().enumerate() {
            if stuck[at] || item.1 <= 0.0 {
                continue;
            }
            let off = kept(item) - wanted(item);
            out[at] = kept(item);
            // Those held back on the side that is off the most stay there, and the rest
            // share again.
            if off.abs() > 1e-3 && off * over >= 0.0 {
                stuck[at] = true;
                settled = false;
            }
        }
        if settled {
            break;
        }
    }
    out
}

struct ListRule {
    padding: UDim,
    flex: [u32; 2],
    line_align: u32,
    wraps: bool,
}

impl Solver<'_> {
    /// Places the objects in a node in its room.
    pub fn arrange(&mut self, index: usize, space: Space, scale: f32) -> Arranged {
        let node = self.tree.get(index);
        if let Some(cells) = &node.cells {
            return Arranged {
                extent: extent(cells),
                items: cells.clone(),
                ..Arranged::default()
            };
        }
        let objects = self.tree.objects_in(index);
        let Some((id, layout)) = self.tree.get(index).parts.layout.clone() else {
            let mut arranged = Arranged::default();
            for (child, _) in objects {
                let (at, measured) = self.own_box(child, space, scale);
                arranged.items.push((child, at, measured.size));
                if self.shows(child) && !self.is_path(child) {
                    let reach = if space.reach {
                        measured.reach
                    } else {
                        measured.size
                    };
                    for axis in [0, 1] {
                        let end = at[axis] + reach[axis].max(0.0);
                        arranged.extent[axis] = arranged.extent[axis].max(end);
                    }
                }
            }
            return arranged;
        };
        // One that is hidden, or in a folder, is not the layout's to place.
        let (mut ours, others): (Vec<_>, Vec<_>) = objects
            .into_iter()
            .partition(|(child, direct)| *direct && self.shows(*child));
        ours.sort_by(|(a, _), (b, _)| self.tree.in_order(id, &layout, *a, *b));
        let ours: Vec<usize> = ours.into_iter().map(|(child, _)| child).collect();
        let (mut arranged, content) = match layout.what {
            LayoutKind::List {
                padding,
                flex,
                line_align,
                wraps,
            } => {
                let rule = ListRule {
                    padding,
                    flex,
                    line_align,
                    wraps,
                };
                self.list(&ours, &layout, &rule, space, scale)
            }
            LayoutKind::Grid {
                cell,
                padding,
                most,
                from_end,
                aspect,
            } => {
                let rule = (cell, padding, most, from_end, aspect);
                self.grid(&ours, &layout, rule, space, scale)
            }
            LayoutKind::Table {
                padding,
                fill,
                columns_first,
            } => self.table(
                &ours,
                (id, &layout),
                (padding, fill, columns_first),
                space,
                scale,
            ),
            LayoutKind::Page {
                padding, circular, ..
            } => self.pages(id, &ours, &layout, padding, circular, space, scale),
        };
        arranged.extent = content;
        for (child, _) in others {
            let (at, measured) = self.own_box(child, space, scale);
            arranged.items.push((child, at, measured.size));
        }
        arranged
    }

    fn shows(&self, index: usize) -> bool {
        self.tree.object(index).is_some_and(|o| o.visible)
    }

    /// Whether a list makes an item as thick as its line. One with an aspect ratio stays
    /// as it is.
    fn fills(&self, item: usize, rule: &ListRule, cross: usize) -> bool {
        let parts = &self.tree.get(item).parts;
        let own = parts.flex.map_or(0, |flex| flex.align);
        let align = if own == 0 { rule.line_align } else { own };
        parts.aspect.is_none() && (align == 4 || (align == 0 && rule.flex[cross] == 1))
    }

    /// The least and the most an item's `UISizeConstraint` lets a side of it be.
    fn limits_of(&self, item: usize, axis: usize, scale: f32) -> [f32; 2] {
        let parts = &self.tree.get(item).parts;
        let (least, most) = limits(parts, scale * parts.scale);
        [least[axis], most[axis]]
    }

    fn limited(&self, item: usize, axis: usize, long: f32, scale: f32) -> f32 {
        let [least, most] = self.limits_of(item, axis, scale);
        long.min(most).max(least)
    }

    /// The size of an item a flexible list made `long` along `main`: its other side
    /// follows if it is automatic.
    fn flexed(
        &mut self,
        item: usize,
        space: Space,
        main: usize,
        long: f32,
        scale: f32,
    ) -> [f32; 2] {
        let mut offer: Offer = space.offer();
        offer.fixed[main] = Some(long);
        let mut size = self.measure(item, offer, scale).size;
        size[main] = long;
        size
    }

    fn list(
        &mut self,
        ours: &[usize],
        layout: &Layout,
        rule: &ListRule,
        space: Space,
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let Space { room, open, .. } = space;
        let main = layout.axis;
        let cross = 1 - main;
        let gap = rule.padding.length(room[main], scale);
        let mut sizes: Vec<[f32; 2]> = Vec::with_capacity(ours.len());
        for &child in ours {
            let mut offer = space.offer();
            // The one line there is fills the room across, so that is known first.
            if !rule.wraps && !open[cross] && self.fills(child, rule, cross) {
                offer.fixed[cross] = Some(self.limited(child, cross, room[cross], scale));
            }
            sizes.push(self.measure(child, offer, scale).size);
        }
        // Broken into lines.
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        let mut along = 0.0;
        for (at, size) in sizes.iter().enumerate() {
            let more = if at == start { 0.0 } else { gap } + size[main];
            let breaks = rule.wraps && at > start;
            if breaks && along + more > room[main] + 0.01 {
                lines.push(start..at);
                start = at;
                along = size[main];
            } else {
                along += more;
            }
        }
        if start < sizes.len() {
            lines.push(start..sizes.len());
        }
        // Each line's items grow or shrink into the room along it.
        let mut thick: Vec<f32> = Vec::with_capacity(lines.len());
        let mut before: Vec<(f32, f32)> = Vec::with_capacity(lines.len());
        let mut longest = f32::NEG_INFINITY;
        for line in &lines {
            let count = line.len();
            let gaps = gap * (count.saturating_sub(1)) as f32;
            let used = |sizes: &[[f32; 2]]| {
                sizes[line.clone()].iter().map(|s| s[main]).sum::<f32>() + gaps
            };
            let left = room[main] - used(&sizes);
            // A list that grows with its items does not make them grow.
            if left < -0.01 || (left > 0.01 && !open[main]) {
                let weights: Vec<f32> = line
                    .clone()
                    .map(|at| {
                        let flex = self.tree.get(ours[at]).parts.flex;
                        let (grow, shrink) = match flex {
                            Some(flex) => (flex.grow, flex.shrink),
                            None if rule.flex[main] == 1 => (1.0, 1.0),
                            None => (0.0, 0.0),
                        };
                        if left > 0.0 {
                            grow
                        } else {
                            shrink * sizes[at][main]
                        }
                    })
                    .collect();
                let ways: Vec<(f32, f32, [f32; 2])> = line
                    .clone()
                    .zip(weights)
                    .map(|(at, weight)| {
                        let limits = self.limits_of(ours[at], main, scale);
                        (sizes[at][main], weight, limits)
                    })
                    .collect();
                for (at, long) in line.clone().zip(share(&ways, left)) {
                    if (long - sizes[at][main]).abs() > 1e-3 {
                        let fixed = sizes[at][cross];
                        sizes[at] = self.flexed(ours[at], space, main, long, scale);
                        if !rule.wraps && !open[cross] && self.fills(ours[at], rule, cross) {
                            sizes[at][cross] = fixed;
                        }
                    }
                }
            }
            let used = used(&sizes);
            longest = longest.max(used);
            let spaces = if open[main] {
                None
            } else {
                spread(rule.flex[main], room[main] - used, count)
            };
            before.push(
                spaces.unwrap_or((aligned(layout.align[main], room[main].max(0.0), used), 0.0)),
            );
            thick.push(
                sizes[line.clone()]
                    .iter()
                    .fold(0.0, |most, size| most.max(size[cross])),
            );
        }
        // The lines go across the room the other way.
        let gaps = gap * (lines.len().saturating_sub(1)) as f32;
        let mut total = thick.iter().sum::<f32>() + gaps;
        let mut between = 0.0;
        let mut at_cross = aligned(layout.align[cross], room[cross], total);
        if !open[cross] && !lines.is_empty() {
            let left = room[cross] - total;
            if rule.flex[cross] == 1 && left > 0.0 {
                let each = left / lines.len() as f32;
                thick.iter_mut().for_each(|t| *t += each);
                total = room[cross];
                at_cross = 0.0;
            } else if let Some((first, more)) = spread(rule.flex[cross], left, lines.len()) {
                at_cross = first;
                between = more;
            } else if rule.flex[cross] == 1 && lines.len() == 1 {
                thick[0] = room[cross];
                total = room[cross];
                at_cross = 0.0;
            }
        }
        if open[cross] {
            at_cross = 0.0;
        }
        let mut items = Vec::with_capacity(ours.len());
        for ((line, thick), (first, more)) in lines.iter().zip(&thick).zip(&before) {
            let mut along = if open[main] { 0.0 } else { *first };
            for at in line.clone() {
                let own = self.tree.get(ours[at]).parts.flex.map_or(0, |f| f.align);
                let align = if own == 0 { rule.line_align } else { own };
                if self.fills(ours[at], rule, cross) {
                    sizes[at][cross] = self.limited(ours[at], cross, *thick, scale);
                }
                let align = match align {
                    1 | 4 => -1,
                    2 => 0,
                    3 => 1,
                    _ => layout.align[cross],
                };
                let mut position = [0.0; 2];
                position[main] = along;
                position[cross] = at_cross + aligned(align, *thick, sizes[at][cross]);
                items.push((ours[at], position, sizes[at]));
                along += sizes[at][main] + gap + more;
            }
            at_cross += thick + gap + between;
        }
        let mut content = [0.0; 2];
        content[main] = if lines.is_empty() { 0.0 } else { longest };
        content[cross] = total;
        let arranged = Arranged {
            items,
            ..Arranged::default()
        };
        (arranged, content)
    }

    #[allow(clippy::too_many_arguments)]
    fn grid(
        &mut self,
        ours: &[usize],
        layout: &Layout,
        (cell, padding, most, from_end, aspect): (UDim2, UDim2, i64, [bool; 2], Option<Aspect>),
        Space { room, open, .. }: Space,
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let main = layout.axis;
        let cross = 1 - main;
        let gap = lengths(padding, room, scale);
        let cell = lengths(cell, room, scale).map(|n| n.max(0.0));
        let cell = with_aspect(aspect, cell, room);
        let fit = ((room[main] + gap[main] + 0.01) / (cell[main] + gap[main]).max(1.0)).floor();
        let mut across = (fit as usize).max(1);
        if let Some(most) = usize::try_from(most).ok().filter(|most| *most > 0) {
            across = across.min(most);
        }
        let across = across.min(ours.len()).max(1);
        let lines = ours.len().div_ceil(across);
        let block = |count: usize, axis: usize| {
            (count as f32 * (cell[axis] + gap[axis]) - gap[axis]).max(0.0)
        };
        let mut counts = [0; 2];
        counts[main] = across.min(ours.len());
        counts[cross] = lines;
        let content = [0, 1].map(|axis| block(counts[axis], axis));
        let start = [0, 1].map(|axis| {
            if open[axis] {
                0.0
            } else {
                aligned(layout.align[axis], room[axis], content[axis])
            }
        });
        let items = ours
            .iter()
            .enumerate()
            .map(|(at, &child)| {
                let mut place = [0; 2];
                place[main] = at % across;
                place[cross] = at / across;
                let position = [0, 1].map(|axis| {
                    let nth = if from_end[axis] {
                        counts[axis] - 1 - place[axis]
                    } else {
                        place[axis]
                    };
                    start[axis] + nth as f32 * (cell[axis] + gap[axis])
                });
                (child, position, cell)
            })
            .collect();
        let arranged = Arranged {
            items,
            grid: Some((cell, counts.map(|count| count as f32))),
            ..Arranged::default()
        };
        (arranged, content)
    }

    fn table(
        &mut self,
        ours: &[usize],
        (id, layout): (InstanceId, &Layout),
        (padding, fill, columns_first): (UDim2, [bool; 2], bool),
        space: Space,
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let Space { room, open, .. } = space;
        // `line` is the axis the table's own children run along: they are stacked down
        // when they are rows.
        let (along, stacked) = if columns_first { (1, 0) } else { (0, 1) };
        let gap = lengths(padding, room, scale);
        let mut widths: Vec<f32> = Vec::new();
        let mut heights: Vec<f32> = Vec::new();
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for &row in ours {
            let own = self.measure(row, space.offer(), scale).size;
            let mut cells: Vec<usize> = self
                .tree
                .objects_in(row)
                .into_iter()
                .filter(|(cell, direct)| *direct && self.shows(*cell))
                .map(|(cell, _)| cell)
                .collect();
            cells.sort_by(|a, b| self.tree.in_order(id, layout, *a, *b));
            let mut height = if cells.is_empty() { own[stacked] } else { 0.0 };
            for (at, &cell) in cells.iter().enumerate() {
                let size = self.measure(cell, space.offer(), scale).size;
                if at == widths.len() {
                    widths.push(0.0);
                }
                widths[at] = widths[at].max(size[along]);
                height = height.max(size[stacked]);
            }
            heights.push(height);
            rows.push(cells);
        }
        let total = |sizes: &[f32], gap: f32| {
            sizes.iter().sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32
        };
        for (sizes, axis) in [(&mut widths, along), (&mut heights, stacked)] {
            let left = room[axis] - total(sizes, gap[axis]);
            if fill[axis] && !open[axis] && left > 0.0 && !sizes.is_empty() {
                let each = left / sizes.len() as f32;
                sizes.iter_mut().for_each(|size| *size += each);
            }
        }
        let mut content = [0.0; 2];
        content[along] = total(&widths, gap[along]);
        content[stacked] = total(&heights, gap[stacked]);
        let start = [0, 1].map(|axis| {
            if open[axis] {
                0.0
            } else {
                aligned(layout.align[axis], room[axis], content[axis])
            }
        });
        let mut arranged = Arranged::default();
        let mut down = start[stacked];
        for ((&row, cells), height) in ours.iter().zip(rows).zip(&heights) {
            let mut at = [0.0; 2];
            at[along] = start[along];
            at[stacked] = down;
            let mut size = [0.0; 2];
            size[along] = content[along];
            size[stacked] = *height;
            arranged.items.push((row, at, size));
            let mut x = 0.0;
            let cells = cells
                .into_iter()
                .zip(&widths)
                .map(|(cell, width)| {
                    let mut at = [0.0; 2];
                    at[along] = x;
                    let mut size = [0.0; 2];
                    size[along] = *width;
                    size[stacked] = *height;
                    x += width + gap[along];
                    (cell, at, size)
                })
                .collect();
            arranged.cells.push((row, cells));
            down += height + gap[stacked];
        }
        (arranged, content)
    }

    #[allow(clippy::too_many_arguments)]
    fn pages(
        &mut self,
        id: InstanceId,
        ours: &[usize],
        layout: &Layout,
        padding: UDim,
        circular: bool,
        space: Space,
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let room = space.room;
        let main = layout.axis;
        let step = room[main] + padding.length(room[main], scale);
        let ids: Vec<InstanceId> = ours.iter().map(|page| self.tree.get(*page).id).collect();
        let state = self.pages.states.entry(id).or_default();
        let current = state
            .current
            .and_then(|current| ids.iter().position(|id| *id == current));
        let at = current.unwrap_or(0);
        if current.is_none() {
            state.current = ids.first().copied();
            state.sliding = false;
        }
        let shown = if state.sliding {
            state.shown
        } else {
            at as f32
        };
        state.shown = shown;
        let count = ours.len() as f32;
        let mut content = [0.0_f32; 2];
        let items = ours
            .iter()
            .enumerate()
            .map(|(nth, &page)| {
                let size = self.measure(page, space.offer(), scale).size;
                let mut away = nth as f32 - shown;
                if circular && count > 1.0 {
                    away = (away + count / 2.0).rem_euclid(count) - count / 2.0;
                }
                let mut position =
                    [0, 1].map(|axis| aligned(layout.align[axis], room[axis], size[axis]));
                position[main] += away * step;
                content = [0, 1].map(|axis| content[axis].max(size[axis]));
                (page, position, size)
            })
            .collect();
        let arranged = Arranged {
            items,
            ..Arranged::default()
        };
        (arranged, content)
    }
}

impl Page {
    /// Moves a slide on by `seconds`. Returns whether it is over.
    pub fn advance(
        &mut self,
        seconds: f32,
        to: f32,
        length: f32,
        style: u32,
        direction: u32,
    ) -> bool {
        self.elapsed += seconds;
        let share = if length > 0.0 {
            (self.elapsed / length).min(1.0)
        } else {
            1.0
        };
        let style = EasingStyle::from_number(style).unwrap_or(EasingStyle::Quad);
        let direction = EasingDirection::from_number(direction).unwrap_or(EasingDirection::Out);
        let eased = ease(style, direction, f64::from(share)) as f32;
        self.shown = self.from + (to - self.from) * eased;
        self.sliding = share < 1.0;
        !self.sliding
    }
}

fn extent(items: &[Item]) -> [f32; 2] {
    items.iter().fold([0.0; 2], |most, (_, at, size)| {
        [most[0].max(at[0] + size[0]), most[1].max(at[1] + size[1])]
    })
}
