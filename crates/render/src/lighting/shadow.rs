//! Where the sun's shadow maps lie.
//!
//! The sun's shadows come from [`CASCADES`] depth pictures taken from the sun, each
//! covering a slice of what the camera sees: a small sharp one near the eye and wider,
//! coarser ones beyond. Nothing here touches the device.

use crate::lighting::keys::{stir, KEY};
use crate::math::{self, cross, dot, unit, Mat4};
use crate::Camera;

/// How many shadow maps the sun has.
pub const CASCADES: usize = 3;

/// How many shadow maps there are in all: the sun's, then the roofs'.
pub const MAPS: usize = CASCADES + 1;

/// How far to each side of the eye the roofs' map reaches, in studs.
pub const ROOF_REACH: f32 = 160.0;

/// How far towards the sun, beyond what the camera sees, a block still casts a shadow.
pub const BEHIND: f32 = 2048.0;

/// One shadow map: the slice of the view it covers and how the world maps into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// World space to the map: x and y from -1 to 1 with y up, depth 0 nearest the sun
    /// and 1 farthest.
    pub matrix: Mat4,
    /// The distance from the eye, along its look, where this map ends.
    pub far: f32,
    /// How many studs one texel of the map covers.
    pub texel: f32,
    /// The ball it holds, in the world.
    middle: [f32; 3],
    radius: f32,
    /// The way to the light it is seen from.
    back: [f32; 3],
}

/// How much wider than its slice of the view a map is that is to be [kept](keep), so that
/// the camera may move a little before the map must be drawn again.
const SPARE: f32 = 1.0 / 16.0;

/// The most a map kept may be wider than it would be made now.
const WIDEST_KEPT: f32 = 1.2;

/// How tall a thing is, in studs, whose shadow moves by no more than half a texel before
/// the map is drawn again for the light having turned.
const CASTER: f32 = 40.0;

/// For each of the maps `now` wants, the one drawn `last` if it still holds all of its slice and the light
/// has hardly turned since, else the new one, made a little wider so that it may be kept in its turn.
/// Where the sun moves with the time of day every map would else be drawn every frame.
pub fn keep(
    last: &[Option<Cascade>; CASCADES],
    now: [Cascade; CASCADES],
    resolution: u32,
) -> [Cascade; CASCADES] {
    std::array::from_fn(|which| match last[which] {
        Some(last) if last.serves(&now[which]) => last,
        _ => now[which].widened(resolution),
    })
}

/// The map of the roofs `now` wants, or the `last` if it still holds all of that, as [`keep`] says.
pub fn keep_roofs(last: Option<&Cascade>, camera: &Camera, resolution: u32) -> Cascade {
    let now = roofs(camera, ROOF_REACH, resolution);
    match last {
        Some(last) if last.serves(&now) => *last,
        _ => roofs(camera, ROOF_REACH * (1.0 + SPARE), resolution),
    }
}

impl Cascade {
    /// A map of the ball of `radius` about `middle`, seen from the way `back`.
    fn of(middle: [f32; 3], radius: f32, back: [f32; 3], far: f32, resolution: u32) -> Cascade {
        // The light's own axes: it looks along its -Z, as a camera does.
        let hint = if back[1].abs() > 0.99 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(hint, back));
        let up = cross(back, right);
        let texel = 2.0 * radius / resolution as f32;
        let snap = |along: f32| (along / texel).round() * texel;
        let (x, y, z) = (
            snap(dot(middle, right)),
            snap(dot(middle, up)),
            dot(middle, back),
        );
        let (nearest, farthest) = (z + radius + BEHIND, z - radius);
        let deep = 1.0 / (nearest - farthest);
        Cascade {
            matrix: [
                [right[0] / radius, up[0] / radius, -back[0] * deep, 0.0],
                [right[1] / radius, up[1] / radius, -back[1] * deep, 0.0],
                [right[2] / radius, up[2] / radius, -back[2] * deep, 0.0],
                [-x / radius, -y / radius, nearest * deep, 1.0],
            ],
            far,
            texel,
            middle,
            radius,
            back,
        }
    }

    fn widened(&self, resolution: u32) -> Cascade {
        let radius = self.radius * (1.0 + SPARE);
        Cascade::of(self.middle, radius, self.back, self.far, resolution)
    }

    /// Whether this map can be looked in where `now` is wanted.
    fn serves(&self, now: &Cascade) -> bool {
        let turned = math::away(self.back, now.back);
        // A texel of slack, as the map moves in whole ones.
        let holds = math::away(self.middle, now.middle) + now.radius + self.texel <= self.radius;
        self.far == now.far
            && turned * CASTER <= 0.5 * self.texel
            && holds
            && self.radius <= now.radius * WIDEST_KEPT
    }
}

/// The sphere round the part of the view between two distances: how far along the look
/// its centre is, and its radius. A sphere, so that turning the camera does not change
/// the map's size.
fn slice_sphere(camera: &Camera, aspect: f32, near: f32, far: f32) -> (f32, f32) {
    let [wide, high] = camera.half_size(aspect);
    // The square of how far a corner is from the look, for each stud ahead, or anywhere
    // for a camera that is parallel.
    let k = wide * wide + high * high;
    if camera.parallel.is_some() {
        return (0.5 * (near + far), (0.25 * (far - near).powi(2) + k).sqrt());
    }
    if k >= (far - near) / (far + near) {
        (far, far * k.sqrt())
    } else {
        let centre = 0.5 * (far + near) * (1.0 + k);
        let radius = 0.5
            * ((far - near).powi(2)
                + 2.0 * (far * far + near * near) * k
                + (far + near).powi(2) * k * k)
                .sqrt();
        (centre, radius)
    }
}

/// The shadow maps for a camera and a light. `towards_light` need not be unit length;
/// `resolution` is the maps' side in texels and `reach` how far from the eye each map
/// reaches, in studs; past the last there are no shadows.
///
/// Each map is square about the sphere round its slice, and moves in whole texels, so
/// a shadow's edge does not crawl as the camera moves.
pub fn cascades(
    camera: &Camera,
    aspect: f32,
    towards_light: [f32; 3],
    resolution: u32,
    reach: [f32; CASCADES],
) -> [Cascade; CASCADES] {
    let aspect = math::shape(aspect);
    let back = unit(towards_light);
    let eye = camera.transform.position;
    let look = camera.transform.look();
    let mut near = math::NEAR;
    reach.map(|far| {
        let (ahead, radius) = slice_sphere(camera, aspect, near, far);
        near = far;
        let centre = [
            eye[0] + look[0] * ahead,
            eye[1] + look[1] * ahead,
            eye[2] + look[2] * ahead,
        ];
        Cascade::of(centre, radius, back, far, resolution)
    })
}

/// The map of what stands under a roof: the world seen from straight overhead, square
/// about the eye and reaching so far to each side of it, moving in whole texels as the sun's maps
/// do.
fn roofs(camera: &Camera, reach: f32, resolution: u32) -> Cascade {
    let eye = camera.transform.position;
    let texel = 2.0 * reach / resolution as f32;
    let snap = |along: f32| (along / texel).round() * texel;
    let (x, z) = (snap(eye[0]), snap(eye[2]));
    let (nearest, farthest) = (eye[1] + reach + BEHIND, eye[1] - reach);
    let deep = 1.0 / (nearest - farthest);
    Cascade {
        // Right is +X and up the map is -Z.
        matrix: [
            [1.0 / reach, 0.0, 0.0, 0.0],
            [0.0, 0.0, -deep, 0.0],
            [0.0, -1.0 / reach, 0.0, 0.0],
            [-x / reach, z / reach, nearest * deep, 1.0],
        ],
        far: ROOF_REACH,
        texel,
        middle: eye,
        radius: reach,
        back: [0.0, 1.0, 0.0],
    }
}

/// One block as a shadow map sees it: a key of where it is, its shape and its size,
/// and the texels of the map it can draw into, from `low` up to `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cast {
    key: u64,
    low: [f32; 2],
    high: [f32; 2],
}

/// A change of the shadows cast: a box round what came, went or moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved {
    pub(crate) low: [f32; 3],
    pub(crate) high: [f32; 3],
    /// The most that what was drawn there and what is stray from the full mesh, where a level of
    /// detail is all that changed, else endless. A map drawn no finer than this shows both alike.
    pub(crate) strays: f32,
    /// Whether what stands still changed, rather than what is restless alone.
    pub(crate) still: bool,
}

/// Some of the meshes that cast shadows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Those {
    All,
    /// Those that have not moved for a while.
    Still,
    /// Those that have.
    Restless,
}

/// The last changes of the shadows cast, numbered from the first there ever was.
#[derive(Default)]
pub(crate) struct Moves {
    from: u64,
    list: Vec<Moved>,
}

/// How many changes of the shadows are remembered.
const MOST_MOVES: usize = 8192;

impl Moves {
    pub(crate) fn push(&mut self, moved: Moved) {
        if self.list.len() == MOST_MOVES {
            self.from = self.now();
            self.list.clear();
        }
        self.list.push(moved);
    }

    /// How many there have been.
    pub(crate) fn now(&self) -> u64 {
        self.from + self.list.len() as u64
    }

    /// Those since there had been `count`, if that is not too long ago.
    pub(crate) fn since(&self, count: u64) -> Option<&[Moved]> {
        self.list.get(count.checked_sub(self.from)? as usize..)
    }
}

/// What a shadow map was drawn from: the map's place and the light's way, the blocks that can
/// cast into it, and how many times the shadows of the ground and of the meshes had changed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    matrix: [[u32; 4]; 4],
    /// A key of the ground's being there, and how many times it had changed.
    ground: (bool, u64),
    meshes: u64,
    /// A number that changes whenever a block that casts a shadow anywhere does.
    all: u64,
    /// The blocks that can cast into it, in order of their keys.
    casts: Vec<Cast>,
}

/// For how many frames in turn blocks must have moved to be held to go on moving, and for how
/// many none must have moved to be held to stand still again.
const MOVES: u32 = 8;
const STANDS: u32 = 120;

/// Whether the blocks that cast shadows keep moving.
#[derive(Debug, Default)]
pub(crate) struct Restless {
    key: u64,
    /// How many frames in turn were unlike what is held.
    other: u32,
    is: bool,
}

impl Restless {
    /// Takes in a frame's key of the blocks, and says whether what is held changed.
    pub(crate) fn follow(&mut self, key: u64) -> bool {
        let moved = std::mem::replace(&mut self.key, key) != key;
        self.other = if moved == self.is { 0 } else { self.other + 1 };
        let turned = self.other >= if self.is { STANDS } else { MOVES };
        if turned {
            self.is = !self.is;
            self.other = 0;
        }
        turned
    }

    pub(crate) fn is(&self) -> bool {
        self.is
    }
}

/// What casts shadows in a frame.
#[derive(Clone, Copy)]
pub(crate) struct Casters<'a> {
    /// The changes of the ground's shadows, where there is ground.
    pub ground: Option<&'a Moves>,
    pub meshes: &'a Moves,
    /// A number that changes whenever a block that casts a shadow does.
    pub all: u64,
    /// Looks for the blocks that can cast into a map; see [`casts`].
    pub blocks: &'a dyn Fn(&Cascade) -> Vec<Cast>,
}

impl Drawn {
    /// Whether it is a drawing of `map`, whatever has moved in it since.
    pub(crate) fn is_of(&self, map: &Cascade) -> bool {
        self.matrix == map.matrix.map(|column| column.map(f32::to_bits))
    }

    /// How much of `map`, which was drawn from `was`, if from anything, must be drawn again to
    /// show what casts shadows now, and what it is then drawn from. Where what casts them alone
    /// has changed, that is where something came, went or moved. A map of `those` that stand still
    /// is as it was where only the restless changed.
    pub(crate) fn follow(
        was: Option<&Drawn>,
        map: &Cascade,
        of: &Casters<'_>,
        side: u32,
        those: Those,
    ) -> (Redraw, Drawn) {
        let mut now = Drawn {
            matrix: map.matrix.map(|column| column.map(f32::to_bits)),
            ground: (of.ground.is_some(), of.ground.map_or(0, Moves::now)),
            meshes: of.meshes.now(),
            all: of.all,
            casts: Vec::new(),
        };
        let look = || {
            let mut casts = (of.blocks)(map);
            casts.sort_unstable_by_key(|cast| cast.key);
            casts
        };
        let same = |was: &&Drawn| was.matrix == now.matrix && was.ground.0 == now.ground.0;
        let kept = was.filter(same).and_then(|was| {
            let ground = match of.ground {
                Some(ground) => ground.since(was.ground.1)?,
                None => &[],
            };
            Some((was, ground, of.meshes.since(was.meshes)?))
        });
        let Some((was, ground, meshes)) = kept else {
            now.casts = look();
            return (Redraw::All, now);
        };
        let mut parts = Parts::default();
        for moved in ground.iter().chain(meshes) {
            // The same is drawn into the map for either level of detail.
            let told = moved.still || those != Those::Still;
            if told && moved.strays > map.texel / 2.0 {
                parts.take(cast_of(map, side, moved.low, moved.high));
            }
        }
        if was.all == now.all {
            now.casts.clone_from(&was.casts);
        } else {
            now.casts = look();
            differ(&was.casts, &now.casts, &mut |cast| {
                parts.take((cast.low, cast.high))
            });
        }
        (parts.redraw(side), now)
    }
}

/// How much of a shadow map must be drawn again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Redraw {
    /// None: it would be drawn as it is.
    Nothing,
    /// All of it: it is another map, or it is not known what changed.
    All,
    /// All of it, as what changed reaches over much of it.
    Most,
    /// Only these texels, each a square from so far across and down, so wide and so high, where
    /// something moved, came or went.
    Parts(Vec<[u32; 4]>),
}

/// How many texels round what moved are drawn again too: a tap reads a texel past
/// where it falls, and a block's box is turned to the map's texels.
const REDRAW_MARGIN: f32 = 2.0;

/// The most squares of a map that are drawn again one by one.
const MOST_PARTS: usize = 8;

/// How much of a map of `side` texels the squares must, at the least, be drawn again
/// for the whole map to be: drawing it all costs little more.
const MOST_PART: f32 = 0.25;

/// The low and the high corner of a square of a map, in texels.
type Square = ([f32; 2], [f32; 2]);

/// The squares of a map to draw again. Those near each other are made one.
#[derive(Default)]
struct Parts(Vec<Square>);

impl Parts {
    fn take(&mut self, square: Square) {
        // A small one costs draws of its own, however small it is.
        let area = |(low, high): Square| (high[0] - low[0] + 32.0) * (high[1] - low[1] + 32.0);
        let round = |a: Square, b: Square| {
            (
                [0, 1].map(|axis| a.0[axis].min(b.0[axis])),
                [0, 1].map(|axis| a.1[axis].max(b.1[axis])),
            )
        };
        // How much more is drawn if the two are one.
        let grown = |held: Square| area(round(held, square)) - area(held);
        let growths = self.0.iter().map(|held| grown(*held)).enumerate();
        let nearest = growths.min_by(|a, b| a.1.total_cmp(&b.1));
        match nearest {
            Some((at, grown)) if self.0.len() == MOST_PARTS || grown <= 2.0 * area(square) => {
                self.0[at] = round(self.0[at], square);
            }
            _ => self.0.push(square),
        }
    }

    fn redraw(self, side: u32) -> Redraw {
        let side = side as f32;
        let mut parts = Vec::new();
        let mut whole = 0.0;
        for (low, high) in self.0 {
            let from = low.map(|at| (at - REDRAW_MARGIN).floor().clamp(0.0, side));
            let to = high.map(|at| (at + REDRAW_MARGIN).ceil().clamp(0.0, side));
            let (width, height) = (to[0] - from[0], to[1] - from[1]);
            if width > 0.0 && height > 0.0 {
                whole += width * height;
                parts.push([from[0], from[1], width, height].map(|n| n as u32));
            }
        }
        if whole > MOST_PART * side * side {
            Redraw::Most
        } else if parts.is_empty() {
            Redraw::Nothing
        } else {
            Redraw::Parts(parts)
        }
    }
}

/// Gives the blocks that are in one of two lists and not in the other, both being in order of
/// their keys.
fn differ(old: &[Cast], new: &[Cast], take: &mut dyn FnMut(&Cast)) {
    let (mut a, mut b) = (old.iter().peekable(), new.iter().peekable());
    loop {
        match (a.peek(), b.peek()) {
            (None, None) => break,
            (Some(old), Some(new)) if old.key == new.key => {
                a.next();
                b.next();
            }
            (Some(old), Some(new)) if old.key < new.key => {
                take(old);
                a.next();
            }
            (Some(old), None) => {
                take(old);
                a.next();
            }
            (_, Some(new)) => {
                take(new);
                b.next();
            }
        }
    }
}

/// The square of a map of `side` texels that what is in a box can cast into.
fn cast_of(map: &Cascade, side: u32, low: [f32; 3], high: [f32; 3]) -> Square {
    let m = map.matrix;
    let half = side as f32 / 2.0;
    let middle = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
    let at = math::transform_point(&m, middle);
    let at = [(at[0] + 1.0) * half, (1.0 - at[1]) * half];
    let reach = [0, 1].map(|row| {
        let along = |i: usize| m[i][row].abs() * (high[i] - low[i]) / 2.0;
        (along(0) + along(1) + along(2)) * half
    });
    (
        [at[0] - reach[0], at[1] - reach[1]],
        [at[0] + reach[0], at[1] + reach[1]],
    )
}

/// A matrix that takes what `map` takes to the texels of `part`, of a map of `side`
/// texels, to the whole of clip space, for finding what can draw into that part.
pub(crate) fn part_matrix(map: &Mat4, side: u32, part: [u32; 4]) -> Mat4 {
    let side = side as f32;
    let [x, y, width, height] = part.map(|n| n as f32);
    // The part's middle and half size in the map's clip space, whose y runs up.
    let (cx, hx) = ((x + width / 2.0) / side * 2.0 - 1.0, width / side);
    let (cy, hy) = (1.0 - (y + height / 2.0) / side * 2.0, height / side);
    map.map(|column| {
        [
            (column[0] - cx * column[3]) / hx,
            (column[1] - cy * column[3]) / hy,
            column[2],
            column[3],
        ]
    })
}

/// Floats of an instance that place and shape what it casts: its axes and size, its
/// centre, and the radius its edges are rounded with; see `plan::Plan::push`.
const PLACING: [std::ops::Range<usize>; 2] = [0..15, 32..33];

/// A key of the instances the shadow pass draws: where they are, and their shapes and sizes.
pub(crate) fn casters_key(
    instances: &[f32],
    floats_each: usize,
    draws: &[(std::ops::Range<u32>, std::ops::Range<u32>)],
) -> u64 {
    let mut key = KEY;
    for (vertices, range) in draws {
        key = stir(key, u64::from(vertices.start));
        key = stir(key, u64::from(vertices.end));
        let (from, to) = (range.start as usize, range.end as usize);
        let told = instances.get(from * floats_each..to * floats_each);
        for floats in told.unwrap_or_default().chunks_exact(floats_each) {
            for value in PLACING.into_iter().flat_map(|range| &floats[range]) {
                key = stir(key, u64::from(value.to_bits()));
            }
        }
    }
    key
}

/// For each map of `side` texels, the blocks that can cast into it: of each draw of
/// the shadow pass, given as its corners of the mesh and its instances, every instance
/// whose box can reach into the map, with a key of where it is, its shape and its size.
pub(crate) fn casts(
    instances: &[f32],
    floats_each: usize,
    draws: &[(std::ops::Range<u32>, std::ops::Range<u32>)],
    maps: &[Cascade],
    side: u32,
) -> Vec<Vec<Cast>> {
    let mut out = vec![Vec::new(); maps.len()];
    for (vertices, range) in draws {
        for instance in range.clone() {
            let Some(floats) = instances
                .get(instance as usize * floats_each..)
                .and_then(|rest| rest.get(..floats_each))
            else {
                continue;
            };
            let mut key = stir(KEY, u64::from(vertices.start));
            key = stir(key, u64::from(vertices.end));
            for range in PLACING {
                for value in &floats[range] {
                    key = stir(key, u64::from(value.to_bits()));
                }
            }
            let centre = [floats[12], floats[13], floats[14]];
            let size = [floats[3], floats[7], floats[11]];
            let radius = 0.5 * math::length(size);
            cast_into(maps, side, key, centre, radius, &mut out);
        }
    }
    out
}

/// Adds what is drawn within `radius` of `centre`, known by `key`, to what casts into
/// each map of `side` texels that it can reach.
pub(crate) fn cast_into(
    maps: &[Cascade],
    side: u32,
    key: u64,
    centre: [f32; 3],
    radius: f32,
    casts: &mut [Vec<Cast>],
) {
    let side = side as f32;
    for (casts, map) in casts.iter_mut().zip(maps) {
        let m = map.matrix;
        // How many of a map's units there are to a stud.
        let scale = math::length([m[0][0], m[1][0], m[2][0]]);
        let at = math::transform_point(&map.matrix, centre);
        // In texels, across and down, as the map is drawn.
        let middle = [(at[0] * 0.5 + 0.5) * side, (0.5 - at[1] * 0.5) * side];
        let half = radius * scale * 0.5 * side;
        let low = middle.map(|m| m - half);
        let high = middle.map(|m| m + half);
        if high[0] >= 0.0 && high[1] >= 0.0 && low[0] <= side && low[1] <= side {
            casts.push(Cast { key, low, high });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACH: [f32; CASCADES] = crate::Detail::FULL.shadow_reach;
    use crate::math::transform_point;
    use crate::Transform;

    const SUN: [f32; 3] = [-0.558, 0.728, -0.399];

    fn camera() -> Camera {
        Camera {
            // Turned a quarter about Y, off the origin.
            transform: Transform {
                position: [13.0, 9.0, -40.0],
                rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            },
            field_of_view: 70.0,
            ..Camera::default()
        }
    }

    /// The corners of the view at a distance along the look.
    fn corners(camera: &Camera, aspect: f32, distance: f32) -> Vec<[f32; 3]> {
        let tan = (camera.field_of_view.to_radians() / 2.0).tan();
        let mut out = Vec::new();
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                out.push(camera.transform.point_to_world([
                    x * tan * aspect * distance,
                    y * tan * distance,
                    -distance,
                ]));
            }
        }
        out
    }

    #[test]
    fn blocks_that_move_in_every_frame_are_restless_until_they_stand_for_a_while() {
        let mut blocks = Restless::default();
        let turned: Vec<u64> = (1..=20).filter(|key| blocks.follow(*key)).collect();
        assert_eq!((turned, blocks.is()), (vec![8], true));
        // Now and then one stands for a moment.
        assert!((0..100).all(|_| !blocks.follow(20)));
        assert!(!blocks.follow(21));
        let stood = (0..200).filter(|_| blocks.follow(21)).count();
        assert_eq!((stood, blocks.is()), (1, false));
        // One that moves once is not.
        assert!(!blocks.follow(22) && !blocks.follow(22) && !blocks.is());
    }

    #[test]
    fn each_map_holds_its_slice_of_the_view() {
        let (camera, aspect) = (camera(), 16.0 / 9.0);
        let maps = cascades(&camera, aspect, SUN, 2048, REACH);
        let mut near = math::NEAR;
        for map in maps {
            for distance in [near, map.far] {
                for corner in corners(&camera, aspect, distance) {
                    let at = transform_point(&map.matrix, corner);
                    // A texel of slack: the map moves in whole texels.
                    assert!(at[0].abs() <= 1.002 && at[1].abs() <= 1.002, "{at:?}");
                    assert!(at[2] > 0.0 && at[2] < 1.0, "{at:?}");
                    assert_eq!(at[3], 1.0);
                }
            }
            near = map.far;
        }
        assert_eq!(maps.map(|map| map.far), REACH);
    }

    #[test]
    fn a_parallel_view_is_held_by_its_maps_too() {
        let camera = Camera {
            parallel: Some(30.0),
            ..camera()
        };
        let mut near = math::NEAR;
        for map in cascades(&camera, 1.5, SUN, 2048, REACH) {
            for (distance, across, up) in [
                (near, 45.0, 30.0),
                (near, -45.0, 30.0),
                (map.far, 45.0, -30.0),
                (map.far, -45.0, -30.0),
            ] {
                let own = [across, up, -distance];
                let corner = camera.transform.point_to_world(own);
                let at = transform_point(&map.matrix, corner);
                assert!(at[0].abs() <= 1.002 && at[1].abs() <= 1.002, "{at:?}");
            }
            near = map.far;
        }
    }

    #[test]
    fn nearer_the_sun_is_less_deep_and_a_far_caster_is_kept() {
        let camera = camera();
        let map = cascades(&camera, 1.5, SUN, 2048, REACH)[0];
        let ahead = camera.transform.point_to_world([0.0, 0.0, -10.0]);
        let towards = |studs: f32| {
            let sun = unit(SUN);
            [
                ahead[0] + sun[0] * studs,
                ahead[1] + sun[1] * studs,
                ahead[2] + sun[2] * studs,
            ]
        };
        let here = transform_point(&map.matrix, ahead);
        let above = transform_point(&map.matrix, towards(1500.0));
        // Straight towards the sun: the same place in the map, nearer.
        assert!((here[0] - above[0]).abs() < 1e-3 && (here[1] - above[1]).abs() < 1e-3);
        assert!(above[2] < here[2] && above[2] > 0.0);
    }

    #[test]
    fn a_map_moves_in_whole_texels() {
        let mut camera = camera();
        let resolution = 2048;
        for step in 0..5 {
            camera.transform.position[0] += 0.37 * step as f32;
            camera.transform.position[2] -= 0.11 * step as f32;
            for map in cascades(&camera, 1.5, SUN, resolution, REACH) {
                // Where the world's origin falls, in texels from the map's middle.
                let origin = transform_point(&map.matrix, [0.0; 3]);
                for along in [origin[0], origin[1]] {
                    let texels = along * resolution as f32 / 2.0;
                    assert!((texels - texels.round()).abs() < 0.02, "{texels}");
                }
            }
        }
    }

    #[test]
    fn a_texel_is_small_near_the_eye() {
        let maps = cascades(&camera(), 16.0 / 9.0, SUN, 2048, REACH);
        assert!(maps[0].texel < 0.06);
        assert!(maps[0].texel < maps[1].texel && maps[1].texel < maps[2].texel);
    }

    /// One instance of a block of `size` at `centre`, laid out as the plan's.
    fn block(centre: [f32; 3], size: f32) -> Vec<f32> {
        let mut floats = vec![0.0; 36];
        for axis in 0..3 {
            floats[axis * 4 + axis] = 1.0;
            floats[axis * 4 + 3] = size;
        }
        floats[12..15].copy_from_slice(&centre);
        floats
    }

    /// How much of each map is drawn again for blocks in `instances`, after it was drawn from
    /// `was`, and what it is then drawn from.
    fn follow(
        was: Option<&[Drawn]>,
        maps: &[Cascade; CASCADES],
        instances: &[f32],
        (ground, meshes): (&Moves, &Moves),
    ) -> (Vec<Redraw>, Vec<Drawn>) {
        follow_those(Those::All, was, maps, instances, (ground, meshes))
    }

    fn follow_those(
        those: Those,
        was: Option<&[Drawn]>,
        maps: &[Cascade; CASCADES],
        instances: &[f32],
        (ground, meshes): (&Moves, &Moves),
    ) -> (Vec<Redraw>, Vec<Drawn>) {
        let draws = [(0..36, 0..(instances.len() / 36) as u32)];
        let blocks = |map: &Cascade| {
            let maps = std::slice::from_ref(map);
            let mut found = casts(instances, 36, &draws, maps, 2048);
            found.pop().unwrap_or_default()
        };
        let of = Casters {
            ground: Some(ground),
            meshes,
            all: casters_key(instances, 36, &draws),
            blocks: &blocks,
        };
        let each = maps.iter().enumerate();
        each.map(|(at, map)| Drawn::follow(was.map(|was| &was[at]), map, &of, 2048, those))
            .unzip()
    }

    fn moved(at: [f32; 3], strays: f32) -> Moved {
        Moved {
            low: at.map(|n| n - 1.0),
            high: at.map(|n| n + 1.0),
            strays,
            still: true,
        }
    }

    #[test]
    fn a_map_is_drawn_again_only_where_what_casts_into_it_moved() {
        let camera = camera();
        let maps = cascades(&camera, 1.5, SUN, 2048, REACH);
        // A block just ahead of the eye, in the nearest map, and one far off, in the
        // farthest only.
        let near = camera.transform.point_to_world([0.0, 0.0, -8.0]);
        let far = camera.transform.point_to_world([0.0, 0.0, -400.0]);
        let mut instances = block(near, 2.0);
        instances.extend(block(far, 2.0));
        let (mut ground, mut meshes) = (Moves::default(), Moves::default());
        // A map never drawn is drawn whole.
        let (all, before) = follow(None, &maps, &instances, (&ground, &meshes));
        assert_eq!(all, [Redraw::All, Redraw::All, Redraw::All]);
        let again =
            |maps: &[Cascade; CASCADES], instances: &[f32], ground: &Moves, meshes: &Moves| {
                follow(Some(&before), maps, instances, (ground, meshes)).0
            };

        // Nothing changed: no map is drawn.
        let same = again(&maps, &instances, &ground, &meshes);
        assert_eq!(same, [Redraw::Nothing, Redraw::Nothing, Redraw::Nothing]);

        // Whether something is drawn again in the farthest map alone, round `far`.
        let only_far = |redraw: &[Redraw]| {
            assert_eq!(redraw[0], Redraw::Nothing);
            let Redraw::Parts(parts) = &redraw[2] else {
                panic!("the farthest map should be drawn in part: {redraw:?}");
            };
            let [part] = parts[..] else {
                panic!("{parts:?}");
            };
            let [x, y, width, height] = part;
            let at = math::transform_point(&maps[2].matrix, far);
            let middle = [(at[0] * 0.5 + 0.5) * 2048.0, (0.5 - at[1] * 0.5) * 2048.0];
            assert!(
                (x as f32) < middle[0] && middle[0] < (x + width) as f32,
                "{x} {width} {middle:?}"
            );
            assert!((y as f32) < middle[1] && middle[1] < (y + height) as f32);
            assert!(width < 32 && height < 32, "{width} {height}");

            // The part's matrix takes the part to the whole of clip space.
            let part = part_matrix(&maps[2].matrix, 2048, part);
            let in_part = transform_point(&part, far);
            assert!(
                in_part[0].abs() <= 1.0 && in_part[1].abs() <= 1.0,
                "{in_part:?}"
            );
            let elsewhere = transform_point(&part, near);
            assert!(
                elsewhere[0].abs() > 1.0 || elsewhere[1].abs() > 1.0,
                "{elsewhere:?}"
            );
        };
        // The far block moves a little, another comes, or it goes.
        let mut other = instances.clone();
        other[36 + 12] += 1.0;
        only_far(&again(&maps, &other, &ground, &meshes));
        let mut more = instances.clone();
        more.extend(block(far, 1.0));
        only_far(&again(&maps, &more, &ground, &meshes));
        only_far(&again(&maps, &instances[..36], &ground, &meshes));

        // A mesh there is drawn at another level of detail, which this map is too coarse to
        // show, and then moves.
        meshes.push(moved(far, maps[2].texel / 4.0));
        assert_eq!(
            again(&maps, &instances, &ground, &meshes)[2],
            Redraw::Nothing
        );
        meshes.push(moved(far, f32::INFINITY));
        only_far(&again(&maps, &instances, &ground, &meshes));

        // The ground changes there.
        ground.push(moved(far, f32::INFINITY));
        only_far(&again(&maps, &instances, &ground, &Moves::default()));

        // The camera moves, or so much changed that it is not known what: the whole map is drawn.
        let mut away = camera;
        away.transform.position[0] += 3.0;
        let elsewhere = cascades(&away, 1.5, SUN, 2048, REACH);
        assert_eq!(
            again(&elsewhere, &instances, &ground, &meshes)[0],
            Redraw::All
        );
        for _ in 0..=MOST_MOVES {
            meshes.push(moved(far, 0.0));
        }
        assert_eq!(again(&maps, &instances, &ground, &meshes)[0], Redraw::All);
    }

    #[test]
    fn what_moves_in_two_places_is_drawn_again_in_each() {
        let camera = camera();
        let maps = cascades(&camera, 1.5, SUN, 2048, REACH);
        let (ground, mut meshes) = (Moves::default(), Moves::default());
        let (_, before) = follow(None, &maps, &[], (&ground, &meshes));
        let ahead = |across: f32| camera.transform.point_to_world([across, 0.0, -400.0]);
        for (across, nudge) in [(-150.0, 0.0), (150.0, 0.0), (-150.0, 0.5), (150.0, 0.5)] {
            meshes.push(moved(ahead(across + nudge), f32::INFINITY));
        }
        let (again, _) = follow(Some(&before), &maps, &[], (&ground, &meshes));
        let Redraw::Parts(parts) = &again[2] else {
            panic!("{again:?}");
        };
        assert_eq!(parts.len(), 2, "{parts:?}");
        assert!(parts
            .iter()
            .all(|[_, _, width, height]| width * height < 2000));
    }

    #[test]
    fn what_is_restless_leaves_the_map_of_what_stands_still_as_it_was() {
        let camera = camera();
        let maps = cascades(&camera, 1.5, SUN, 2048, REACH);
        let (ground, mut meshes) = (Moves::default(), Moves::default());
        let (_, before) = follow(None, &maps, &[], (&ground, &meshes));
        let far = camera.transform.point_to_world([0.0, 0.0, -400.0]);
        meshes.push(Moved {
            still: false,
            ..moved(far, f32::INFINITY)
        });
        let of = |those, meshes: &Moves| {
            let (again, _) = follow_those(those, Some(&before), &maps, &[], (&ground, meshes));
            again[2].clone()
        };
        assert_eq!(of(Those::Still, &meshes), Redraw::Nothing);
        assert!(matches!(of(Those::All, &meshes), Redraw::Parts(_)));
        meshes.push(moved(far, f32::INFINITY));
        assert!(matches!(of(Those::Still, &meshes), Redraw::Parts(_)));
    }

    #[test]
    fn the_roofs_map_is_kept_while_it_holds_what_is_near() {
        let mut camera = camera();
        let first = keep_roofs(None, &camera, 2048);
        camera.transform.position[0] += 5.0;
        assert_eq!(keep_roofs(Some(&first), &camera, 2048), first);
        camera.transform.position[2] += 9.0;
        let next = keep_roofs(Some(&first), &camera, 2048);
        assert_ne!(next, first);
        // Either holds all that is within reach.
        let eye = camera.transform.position;
        for off in [[-ROOF_REACH, 0.0, 0.0], [ROOF_REACH, 0.0, ROOF_REACH]] {
            let at = transform_point(&next.matrix, [0, 1, 2].map(|i| eye[i] + off[i]));
            assert!(at[0].abs() <= 1.0 && at[1].abs() <= 1.0, "{at:?}");
        }
    }

    #[test]
    fn the_roofs_map_looks_straight_down_about_the_eye() {
        let camera = camera();
        let map = roofs(&camera, ROOF_REACH, 2048);
        let eye = camera.transform.position;
        let at = |off: [f32; 3]| transform_point(&map.matrix, [0, 1, 2].map(|i| eye[i] + off[i]));
        let (here, over) = (at([0.0; 3]), at([0.0, 50.0, 0.0]));
        assert!(here[0].abs() < 1e-3 && here[1].abs() < 1e-3);
        assert!(over[2] < here[2] && over[2] > 0.0 && here[2] < 1.0);
        assert!(at([10.0, 0.0, 0.0])[0] > 0.0 && at([0.0, 0.0, -10.0])[1] > 0.0);
    }

    #[test]
    fn a_sun_straight_overhead_still_gives_maps() {
        for map in cascades(&camera(), 1.0, [0.0, 1.0, 0.0], 1024, REACH) {
            assert!(map.matrix.iter().flatten().all(|value| value.is_finite()));
        }
    }
}
