//! What a [`Collector`] finds of the instances that were destroyed, and what it leaves.

use placewright_core::{Collector, DataModel, InstanceId, Value};

use crate::tree_support::class_db;

/// How long after it was destroyed an instance is looked at here.
const AFTER: f64 = 5.0;

struct World {
    dm: DataModel,
    collector: Collector,
}

fn world() -> World {
    let mut dm = DataModel::new(class_db());
    let collector = Collector::new(&mut dm);
    World { dm, collector }
}

impl World {
    fn make(&mut self, class: &str) -> InstanceId {
        self.dm.create(class).unwrap()
    }

    /// Makes one `ObjectValue` that names an instance.
    fn naming(&mut self, target: InstanceId) -> InstanceId {
        let value = self.make("ObjectValue");
        self.name(value, Some(target));
        value
    }

    fn name(&mut self, value: InstanceId, target: Option<InstanceId>) {
        self.dm
            .set(value, "Value", Value::Instance(target))
            .unwrap();
    }

    /// Frees what can go at a time, looking at so many, and says how many went.
    fn collect(&mut self, now: f64, most: usize, used: &[InstanceId]) -> usize {
        let groups = self
            .collector
            .find(&mut self.dm, (now, AFTER), most, |_, id| used.contains(&id));
        let freed = groups
            .into_iter()
            .map(|group| Collector::free(&mut self.dm, group).len());
        freed.sum()
    }

    /// Has what was destroyed be waited for from 0 on, and collects once it is due.
    fn collect_all(&mut self, used: &[InstanceId]) -> usize {
        self.collect(0.0, 1000, used) + self.collect(AFTER, 1000, used)
    }
}

#[test]
fn a_destroyed_instance_goes_once_its_time_has_come() {
    let mut w = world();
    let part = w.make("Part");
    let lives = w.make("Part");
    w.dm.destroy(part).unwrap();
    assert_eq!(w.collect(0.0, 100, &[]), 0);
    assert_eq!(w.collect(AFTER - 0.1, 100, &[]), 0);
    assert!(w.dm.contains(part));
    assert_eq!(w.collect(AFTER, 100, &[]), 1);
    assert!(!w.dm.contains(part));
    assert!(w.dm.contains(lives), "it was not destroyed");
    assert!(w.collector.is_empty());
}

#[test]
fn one_in_use_stays_until_it_is_not() {
    let mut w = world();
    let part = w.make("Part");
    w.dm.destroy(part).unwrap();
    assert_eq!(w.collect_all(&[part]), 0);
    assert_eq!(w.dm.is_destroyed(part), Ok(true));
    assert_eq!(w.collect(AFTER * 1.5, 100, &[]), 0, "it has to wait again");
    assert_eq!(w.collect(AFTER * 2.0, 100, &[]), 1);
}

#[test]
fn what_a_living_instance_names_stays_until_that_lets_go() {
    let mut w = world();
    let part = w.make("Part");
    let first = w.naming(part);
    let second = w.naming(part);
    w.dm.destroy(part).unwrap();
    assert_eq!(w.collect_all(&[]), 0);
    // The same again is no other.
    w.name(first, Some(part));
    w.name(first, None);
    assert_eq!(w.collect(AFTER, 100, &[]), 0);
    let other = w.make("Part");
    w.name(second, Some(other));
    assert_eq!(w.collect(AFTER, 100, &[]), 1, "at once: it is long due");
    assert!(!w.dm.contains(part));
}

#[test]
fn what_only_destroyed_ones_name_goes_with_them_in_a_circle_too() {
    let mut w = world();
    let (one, two) = (w.make("ObjectValue"), w.make("ObjectValue"));
    w.name(one, Some(two));
    w.name(two, Some(one));
    let own = w.make("ObjectValue");
    w.name(own, Some(own));
    let part = w.make("Part");
    let chain = w.naming(part);
    let chain = w.naming(chain);
    for id in [one, two, own, part, chain] {
        w.dm.destroy(id).unwrap();
    }
    // The middle of the chain lives, and keeps what it names.
    let count = w.dm.instance_count();
    assert_eq!(w.collect_all(&[]), 4);
    assert_eq!(w.dm.instance_count(), count - 4);
    assert!(w.dm.contains(part));
}

#[test]
fn a_circle_stays_whole_while_one_of_it_is_in_use() {
    let mut w = world();
    let (one, two) = (w.make("ObjectValue"), w.make("ObjectValue"));
    w.name(one, Some(two));
    w.name(two, Some(one));
    w.dm.destroy(one).unwrap();
    w.dm.destroy(two).unwrap();
    assert_eq!(w.collect_all(&[one]), 0);
    assert_eq!(w.dm.get(one, "Value"), Ok(Value::Instance(Some(two))));
    assert_eq!(w.dm.get(two, "Value"), Ok(Value::Instance(Some(one))));
    assert_eq!(w.collect(AFTER * 2.0, 100, &[]), 2);
}

#[test]
fn a_clone_goes_whole_whatever_names_what_in_it() {
    let mut w = world();
    let before = w.dm.instance_count();
    let folder = w.make("Folder");
    let part = w.make("Part");
    let values = [w.naming(part), w.naming(folder)];
    w.dm.set_parent(part, Some(folder)).unwrap();
    w.dm.set_parent(values[0], Some(part)).unwrap();
    w.dm.set_parent(values[1], Some(folder)).unwrap();
    let copy = w.dm.clone_archivable(folder).unwrap().unwrap();
    w.dm.destroy(copy).unwrap();
    assert_eq!(w.collect_all(&[]), 4);
    assert_eq!(w.dm.instance_count(), before + 4);
    w.dm.destroy(folder).unwrap();
    assert_eq!(w.collect(AFTER, 100, &[]), 0);
    assert_eq!(w.collect(AFTER * 2.0, 100, &[]), 4);
    assert_eq!(w.dm.instance_count(), before);
}

#[test]
fn a_reused_slot_never_answers_for_an_old_id() {
    let mut w = world();
    let mut old = Vec::new();
    for _ in 0..50 {
        let part = w.make("Part");
        assert!(!old.contains(&part));
        w.dm.destroy(part).unwrap();
        assert_eq!(w.collect_all(&[]), 1);
        old.push(part);
    }
    let new = w.make("Folder");
    for id in old {
        assert!(!w.dm.contains(id));
        assert!(w.dm.name(id).is_err());
        assert!(w.dm.destroy(id).is_err());
        assert!(w.dm.release(id).is_err());
    }
    assert!(w.dm.contains(new));
}

#[test]
fn one_look_does_a_bounded_amount() {
    let mut w = world();
    for _ in 0..1000 {
        let part = w.make("Part");
        w.dm.destroy(part).unwrap();
    }
    w.collect(0.0, 100, &[]);
    let mut looks = 0;
    while !w.collector.is_empty() {
        let freed = w.collect(AFTER, 100, &[]);
        assert!((1..=100).contains(&freed), "{freed}");
        looks += 1;
    }
    assert!((10..=20).contains(&looks), "{looks}");
}

#[test]
fn a_long_chain_goes_one_after_another_and_a_long_circle_stays() {
    let mut w = world();
    let start = w.dm.instance_count();
    let chain = |w: &mut World| -> Vec<InstanceId> {
        let mut all = vec![w.make("ObjectValue")];
        for _ in 0..1500 {
            let next = w.naming(*all.last().unwrap());
            all.push(next);
        }
        for id in &all {
            w.dm.destroy(*id).unwrap();
        }
        all
    };
    chain(&mut w);
    w.collect(0.0, 100, &[]);
    for look in 0..1000 {
        w.collect(AFTER * f64::from(look), 100_000, &[]);
        if w.dm.instance_count() == start {
            break;
        }
    }
    assert_eq!(w.dm.instance_count(), start);
    let all = chain(&mut w);
    // Closed after it was destroyed, which nothing forbids.
    w.name(all[0], all.last().copied());
    let count = w.dm.instance_count();
    w.collect(0.0, 100_000, &[]);
    for look in 1..4 {
        w.collect(AFTER * f64::from(look), 100_000, &[]);
    }
    assert_eq!(w.dm.instance_count(), count);
}
