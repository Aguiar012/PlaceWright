//! The nearest point of a surface, the nearest of some points, and the triangle over a
//! point of an image, each found without looking at all there is.

use crate::edit::near::{apart, mixed, nearest};

type Vector = [f32; 3];

/// Triangles in boxes, each box in a larger one.
pub(super) struct Near {
    triangles: Vec<([u32; 3], [Vector; 3])>,
    rooms: Vec<Room>,
}

struct Room {
    low: Vector,
    high: Vector,
    /// Its triangles, for one that holds no rooms.
    first: usize,
    last: usize,
    /// Its two rooms, the second at this place and the first right after this one.
    second: Option<usize>,
}

/// How many triangles a room is not parted any more at.
const FEW: usize = 4;

impl Near {
    pub(super) fn new(points: &[Vector], triangles: &[[u32; 3]]) -> Near {
        let with_corners = |corners: &[u32; 3]| (*corners, corners.map(|n| points[n as usize]));
        let mut near = Near {
            triangles: triangles.iter().map(with_corners).collect(),
            rooms: Vec::new(),
        };
        if !near.triangles.is_empty() {
            near.part(0, near.triangles.len());
        }
        near
    }

    fn part(&mut self, first: usize, last: usize) {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for at in self.triangles[first..last].iter().flat_map(|(_, at)| at) {
            for axis in 0..3 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis]);
            }
        }
        let here = self.rooms.len();
        self.rooms.push(Room {
            low,
            high,
            first,
            last,
            second: None,
        });
        if last - first <= FEW {
            return;
        }
        let long = |axis: usize| high[axis] - low[axis];
        let axis = (1..3).fold(
            0,
            |best, axis| {
                if long(axis) > long(best) {
                    axis
                } else {
                    best
                }
            },
        );
        let middle = |(_, at): &([u32; 3], [Vector; 3])| at[0][axis] + at[1][axis] + at[2][axis];
        let half = (last - first) / 2;
        self.triangles[first..last]
            .select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
        self.part(first, first + half);
        self.rooms[here].second = Some(self.rooms.len());
        self.part(first + half, last);
    }

    /// The corners of the triangle nearest to a point, and how much of its nearest point
    /// each is.
    pub(super) fn find(&self, point: Vector) -> Option<([u32; 3], [f32; 3])> {
        let off = |room: usize| {
            let Room { low, high, .. } = &self.rooms[room];
            apart(point, [0, 1, 2].map(|i| point[i].max(low[i]).min(high[i])))
        };
        let mut best = None;
        let mut least = f32::INFINITY;
        let mut todo = Vec::new();
        if !self.rooms.is_empty() {
            todo.push((0, off(0)));
        }
        while let Some((at, away)) = todo.pop() {
            if away >= least {
                continue;
            }
            let room = &self.rooms[at];
            if let Some(second) = room.second {
                let mut two = [(at + 1, off(at + 1)), (second, off(second))];
                // The nearer is looked in first.
                two.sort_by(|a, b| b.1.total_cmp(&a.1));
                todo.extend(two);
                continue;
            }
            for (corners, at) in &self.triangles[room.first..room.last] {
                let shares = nearest(*at, point);
                let far = apart(mixed(*at, shares), point);
                if far < least {
                    (least, best) = (far, Some((*corners, shares)));
                }
            }
        }
        best
    }
}

/// Points, to find the nearest of.
pub(super) struct Points {
    /// Each with its number, laid as a tree: the middle one of a stretch parts it in two
    /// along an axis.
    points: Vec<(u32, Vector)>,
}

impl Points {
    pub(super) fn new(points: impl Iterator<Item = Vector>) -> Points {
        let mut points: Vec<_> = (0..).zip(points).collect();
        part_points(&mut points, 0);
        Points { points }
    }

    /// The number of the point nearest to another; of several, the first.
    pub(super) fn find(&self, to: Vector) -> Option<usize> {
        let mut best = (f32::INFINITY, u32::MAX);
        nearest_of(&self.points, 0, to, &mut best);
        (best.1 != u32::MAX).then_some(best.1 as usize)
    }
}

fn part_points(points: &mut [(u32, Vector)], axis: usize) {
    if points.len() < 2 {
        return;
    }
    let half = points.len() / 2;
    points.select_nth_unstable_by(half, |a, b| a.1[axis].total_cmp(&b.1[axis]));
    let (before, after) = points.split_at_mut(half);
    part_points(before, (axis + 1) % 3);
    part_points(&mut after[1..], (axis + 1) % 3);
}

fn nearest_of(points: &[(u32, Vector)], axis: usize, to: Vector, best: &mut (f32, u32)) {
    let half = points.len() / 2;
    let Some((number, at)) = points.get(half) else {
        return;
    };
    let away = apart(*at, to);
    if away < best.0 || (away == best.0 && *number < best.1) {
        *best = (away, *number);
    }
    let across = to[axis] - at[axis];
    let (before, after) = (&points[..half], &points[half + 1..]);
    let (first, second) = if across < 0.0 {
        (before, after)
    } else {
        (after, before)
    };
    nearest_of(first, (axis + 1) % 3, to, best);
    if across * across <= best.0 {
        nearest_of(second, (axis + 1) % 3, to, best);
    }
}

/// How much of a point of an image each corner of a triangle over it is, if it is in it.
fn within([a, b, c]: [[f32; 2]; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let sub = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let turn = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    let (ab, ac, to) = (sub(b, a), sub(c, a), sub(at, a));
    let whole = turn(ab, ac);
    if whole.abs() < 1e-12 {
        return None;
    }
    let (v, w) = (turn(to, ac) / whole, turn(ab, to) / whole);
    let shares = [1.0 - v - w, v, w];
    let is_in = shares.iter().all(|share| *share >= -OUTSIDE);
    is_in.then_some(shares)
}

/// How little of a corner a point may be and count as in the triangle.
const OUTSIDE: f32 = 1e-3;

/// The most squares along a side of an image that triangles are sorted into.
const MOST_SQUARES: usize = 32;

/// Triangles over an image, sorted by the squares of it that they are over.
pub(super) struct Over {
    low: [f32; 2],
    /// How many squares there are to a side, and to a unit of the image each way.
    side: usize,
    by: [f32; 2],
    squares: Vec<Vec<u32>>,
}

impl Over {
    pub(super) fn new(uvs: &[[f32; 2]], triangles: &[[u32; 3]]) -> Over {
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for uv in uvs.iter().filter(|uv| uv.iter().all(|n| n.is_finite())) {
            for axis in 0..2 {
                low[axis] = low[axis].min(uv[axis]);
                high[axis] = high[axis].max(uv[axis]);
            }
        }
        let side = (triangles.len() as f32).sqrt() as usize;
        let side = side.clamp(1, MOST_SQUARES);
        let mut over = Over {
            low,
            side,
            by: [0, 1].map(|axis| side as f32 / (high[axis] - low[axis]).max(1e-6)),
            squares: vec![Vec::new(); side * side],
        };
        for (number, triangle) in (0..).zip(triangles) {
            let at = triangle.map(|n| uvs[n as usize]);
            let ends = [0, 1].map(|axis| {
                let of = at.map(|uv| uv[axis]);
                let least = of.into_iter().fold(f32::INFINITY, f32::min);
                let most = of.into_iter().fold(f32::NEG_INFINITY, f32::max);
                // What is a little outside still counts, and sums are not exact.
                let more = 4.0 * OUTSIDE * (most - least) + 1e-6;
                let square = |n| over.square(n, axis);
                square(least - more)..=square(most + more)
            });
            let [across, down] = ends;
            for y in down {
                for x in across.clone() {
                    over.squares[y * side + x].push(number);
                }
            }
        }
        over
    }

    fn square(&self, n: f32, axis: usize) -> usize {
        (((n - self.low[axis]) * self.by[axis]) as usize).min(self.side - 1)
    }

    /// The first triangle over a point, and how much of it each corner is.
    pub(super) fn find(
        &self,
        uvs: &[[f32; 2]],
        triangles: &[[u32; 3]],
        at: [f32; 2],
    ) -> Option<([usize; 3], [f32; 3])> {
        let square = self.square(at[1], 1) * self.side + self.square(at[0], 0);
        self.squares[square].iter().find_map(|number| {
            let corners = triangles[*number as usize].map(|n| n as usize);
            Some((corners, within(corners.map(|n| uvs[n]), at)?))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers from 0 to 1 that look like chance, the same each time.
    fn numbers() -> impl FnMut() -> f32 {
        let mut state = 7_u32;
        move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as f32 / 65535.0
        }
    }

    #[test]
    fn the_nearest_point_is_the_one_found_by_looking_at_all() {
        let mut next = numbers();
        // On a coarse grid, so that many are as near as each other and some are one.
        let mut point = |to: f32| [0; 3].map(|_| (next() * to).round() / to);
        let points: Vec<Vector> = (0..400).map(|_| point(6.0)).collect();
        let tree = Points::new(points.iter().copied());
        for turn in 0..400 {
            let to = point(if turn % 2 == 0 { 6.0 } else { 1000.0 });
            let all = 0..points.len();
            let near = |a: &usize| apart(points[*a], to);
            let first = all.min_by(|a, b| near(a).total_cmp(&near(b)));
            assert_eq!(tree.find(to), first);
        }
        assert_eq!(Points::new(std::iter::empty()).find([0.0; 3]), None);
    }

    #[test]
    fn the_triangle_over_a_point_is_the_one_found_by_looking_at_all() {
        let mut next = numbers();
        let mut uvs: Vec<[f32; 2]> = Vec::new();
        for _ in 0..300 {
            let at = [next(), next()];
            uvs.extend([0; 3].map(|_| [at[0] + next() * 0.2, at[1] + next() * 0.2]));
        }
        let triangles: Vec<[u32; 3]> = (0..300).map(|n| [n * 3, n * 3 + 1, n * 3 + 2]).collect();
        let over = Over::new(&uvs, &triangles);
        let mut found = 0;
        for turn in 0..3000 {
            // Some are on a corner or just past it, and some are off the image.
            let at = match turn % 3 {
                0 => uvs[turn % uvs.len()],
                1 => uvs[turn % uvs.len()].map(|n| n + 1e-4),
                _ => [next() * 1.6 - 0.2, next() * 1.6 - 0.2],
            };
            let all = triangles.iter().find_map(|triangle| {
                let corners = triangle.map(|n| n as usize);
                Some((corners, within(corners.map(|n| uvs[n]), at)?))
            });
            found += usize::from(all.is_some());
            assert_eq!(over.find(&uvs, &triangles, at), all);
        }
        assert!((1000..3000).contains(&found));
        assert_eq!(over.find(&uvs, &triangles, [f32::NAN; 2]), None);
        assert_eq!(Over::new(&[], &[]).find(&[], &[], [0.5; 2]), None);
    }
}
