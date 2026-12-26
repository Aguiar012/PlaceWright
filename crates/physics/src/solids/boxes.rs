//! The boxes round the parts, in a tree that finds those along a ray and in a place.

use rapier3d::math::Vector;
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::parry::partitioning::{Bvh, BvhLeafCost, BvhNode};

/// How far, in studs, a box may go from where it was put into the tree before it is put
/// in anew.
const STRAY: f32 = 2.0;

/// The boxes, each by a number of the caller's.
#[derive(Default)]
pub(super) struct Boxes {
    tree: Bvh,
    /// Where each may be and stay at its place in the tree.
    room: Vec<Option<Aabb>>,
}

/// A way through the boxes.
#[derive(Clone, Copy)]
pub(super) struct Way {
    pub(super) origin: Vector,
    /// Of length 1.
    pub(super) way: Vector,
    pub(super) reach: f32,
}

impl Boxes {
    /// Puts a box where it is now.
    ///
    /// The tree makes the boxes above one that moves larger and never smaller again, so
    /// one that goes far would leave them reaching all along its way, and every search
    /// would look into them. It is taken out and put in at its new place instead.
    pub(super) fn put(&mut self, slot: u32, bounds: Aabb) {
        let at = slot as usize;
        if at >= self.room.len() {
            self.room.resize(at + 1, None);
        }
        let room = &mut self.room[at];
        if !room.as_ref().is_some_and(|room| room.contains(&bounds)) {
            if room.is_some() {
                self.tree.remove(slot);
            }
            *room = Some(bounds.loosened(STRAY));
        }
        self.tree.insert(bounds, slot);
    }

    pub(super) fn remove(&mut self, slot: u32) {
        if let Some(room) = self.room.get_mut(slot as usize) {
            if room.take().is_some() {
                self.tree.remove(slot);
            }
        }
    }

    /// The best of what `meet` finds in the boxes along a way, each made larger by `half`
    /// on every side. It is told how far the best so far is.
    pub(super) fn first_along<L: BvhLeafCost>(
        &self,
        along: Way,
        half: Vector,
        meet: impl Fn(u32, f32) -> Option<L>,
    ) -> Option<L> {
        // As far as a number goes stands for never along an axis the way does not go.
        let turn = |way: f32| if way == 0.0 { f32::MAX } else { 1.0 / way };
        let turned = Vector::new(turn(along.way.x), turn(along.way.y), turn(along.way.z));
        let enters = |node: &BvhNode, best: f32| {
            let one = (node.mins() - half - along.origin) * turned;
            let two = (node.maxs() + half - along.origin) * turned;
            let enters = one.min(two).max_element().max(0.0);
            let leaves = one.max(two).min_element().min(best);
            if enters <= leaves {
                enters
            } else {
                f32::MAX
            }
        };
        let best = self.tree.find_best(along.reach, enters, meet);
        best.map(|(_, met)| met)
    }

    /// The boxes that share space with one.
    pub(super) fn near<'a>(&'a self, bounds: &'a Aabb) -> impl Iterator<Item = u32> + 'a {
        self.tree
            .leaves(move |node: &BvhNode| node.aabb().intersects(bounds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::parry::query::{Ray, RayCast};
    use std::cell::Cell;

    /// Numbers that look random and are the same at every run, from 0 to 1.
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn place(&mut self, wide: f32) -> Vector {
            Vector::new(self.roll(), self.roll(), self.roll()) * wide
        }
    }

    fn cube(middle: Vector, half: f32) -> Aabb {
        Aabb::new(middle - Vector::splat(half), middle + Vector::splat(half))
    }

    fn first(boxes: &Boxes, all: &[Option<Aabb>], along: Way, looks: &Cell<u32>) -> Option<f32> {
        let ray = Ray::new(along.origin, along.way);
        boxes.first_along(along, Vector::ZERO, |slot, best| {
            looks.set(looks.get() + 1);
            all[slot as usize]?.cast_local_ray(&ray, best, true)
        })
    }

    #[test]
    fn finds_what_a_look_at_every_box_finds() {
        let mut dice = Dice(7);
        let mut boxes = Boxes::default();
        let mut all: Vec<Option<Aabb>> = vec![None; 300];
        let mut met = 0;
        for turn in 0..6000 {
            let slot = (dice.roll() * 299.0) as usize;
            if turn % 7 == 0 {
                all[slot] = None;
                boxes.remove(slot as u32);
            } else {
                let step = dice.place(1.0);
                let next = match all[slot] {
                    Some(now) if turn % 3 != 0 => cube(now.center() + step, 1.0),
                    _ => cube(dice.place(60.0), 1.0),
                };
                all[slot] = Some(next);
                boxes.put(slot as u32, next);
            }
            let mut way = dice.place(1.0) - Vector::splat(0.5);
            if turn % 4 == 0 {
                way = Vector::new(0.0, -1.0, 0.0);
            }
            let along = Way {
                origin: dice.place(60.0),
                way: way.normalize(),
                reach: 40.0,
            };
            let ray = Ray::new(along.origin, along.way);
            let by_hand = all.iter().flatten();
            let by_hand = by_hand
                .filter_map(|one| one.cast_local_ray(&ray, along.reach, true))
                .filter(|far| *far < along.reach)
                .min_by(f32::total_cmp);
            assert_eq!(first(&boxes, &all, along, &Cell::new(0)), by_hand);
            met += u32::from(by_hand.is_some());

            let place = cube(dice.place(60.0), 5.0);
            let mut near: Vec<u32> = boxes.near(&place).collect();
            near.sort_unstable();
            let by_hand = (0..300)
                .filter(|slot| all[*slot as usize].is_some_and(|one: Aabb| one.intersects(&place)));
            assert_eq!(near, by_hand.collect::<Vec<u32>>());
        }
        assert!(met > 500, "{met}");
    }

    #[test]
    fn a_box_that_goes_far_leaves_the_others_as_quick_to_search() {
        let mut dice = Dice(3);
        let mut boxes = Boxes::default();
        let mut all = Vec::new();
        for slot in 0..2000 {
            let mut at = dice.place(1000.0);
            at.y = 0.0;
            all.push(Some(cube(at, 1.0)));
            boxes.put(slot, cube(at, 1.0));
        }
        let looks = |boxes: &Boxes| {
            let seen = Cell::new(0);
            for step in 0..400 {
                let origin = Vector::new((step * 5 / 2) as f32, 5.0, (step * 5 / 2) as f32);
                let way = Vector::new(0.0, -1.0, 0.0);
                boxes.first_along(
                    Way {
                        origin,
                        way,
                        reach: 20.0,
                    },
                    Vector::splat(2.0),
                    |_, _| {
                        seen.set(seen.get() + 1);
                        None::<f32>
                    },
                );
            }
            seen.get()
        };
        let before = looks(&boxes);
        for step in 0..2000 {
            for slot in 0..20 {
                let at = Vector::new(step as f32 / 2.0, slot as f32 / 10.0, step as f32 / 2.0);
                boxes.put(slot, cube(at, 1.0));
            }
        }
        for slot in 0..20 {
            boxes.put(slot, all[slot as usize].unwrap());
        }
        assert_eq!(looks(&boxes), before);
        // Not one of the boxes above the leaves still reaches along the way.
        let nodes = Cell::new(0);
        let count = |node: &BvhNode| {
            nodes.set(nodes.get() + 1);
            node.aabb()
                .intersects(&cube(Vector::new(500.0, 1.0, 500.0), 1.0))
        };
        assert!(boxes.tree.leaves(count).count() < 4);
        assert!(nodes.get() < 80, "{}", nodes.get());
    }
}
