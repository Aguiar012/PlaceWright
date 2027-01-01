//! Letting go of instances: some seconds after one was destroyed, or was left with no parent
//! by a script, and once neither a script nor the runtime can come to it any more, its place
//! in the tree is freed, and what is kept with it.
//!
//! The tree finds out what its own properties name, with a [`Collector`]. Here is the rest:
//! what scripts hold, which Luau's own collector says, and what the runtime would give them
//! again.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::streaming::ReplicationFoci;
use placewright_core::{Collector, DataModel, InstanceId};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::runtime::{Runtime, Shared};

/// How many seconds after it was destroyed an instance is looked at, and after which it is
/// looked at again if it could not go.
const AFTER: f64 = 5.0;

/// In how many steps all that waits would be looked at, and the least and the most a step
/// looks at: enough that a game which destroys without end does not fall behind, and few
/// enough that no frame is late for it.
const SPREAD: usize = 240;
const LEAST: usize = 100;
const MOST: usize = 1000;

/// Classes the runtime has one instance of, or one for each name, and gives scripts again
/// whenever they ask for it.
const LASTING: [&str; 11] = [
    "DataStore",
    "GlobalDataStore",
    "InputObject",
    "Logger",
    "MemoryStoreHashMap",
    "MemoryStoreQueue",
    "MemoryStoreSortedMap",
    "OrderedDataStore",
    "PlayerMouse",
    "UserGameSettings",
    "UserSettings",
];

/// Classes no script can make with `Instance.new` whose instances may go though they were
/// never destroyed. Any other such class is of something the engine looks after, which stays
/// with all that is over and under it.
const NOT_LOOKED_AFTER: [&str; 11] = [
    "CSGMesh",
    "EditableImage",
    "EditableMesh",
    "IntersectOperation",
    "NegateOperation",
    "PartOperation",
    "Path",
    "Status",
    "TerrainRegion",
    "TouchTransmitter",
    "UnionOperation",
];

/// Instances that were let go.
pub(crate) type Gone = FxHashSet<InstanceId>;

/// How many destroyed instances scripts seem to hold before Luau is made to look which of
/// them they still do, and in how many steps it does.
const FEW_HELD: usize = 64;
const TURN: usize = 600;

/// How many seconds after Luau last looked it is made to again though fewer are held than
/// it would take: a game that has fallen quiet may never come to hold as many.
const AGAIN: f64 = 30.0;

/// The bytes of its heap Luau goes through at a time, and the fewest and the most times it
/// does in a step then.
const AT_A_TIME: usize = 2048;
const FEWEST: usize = 4;
const MOST_TIMES: usize = 256;

type Counts = Rc<RefCell<FxHashMap<InstanceId, u32>>>;

/// Holds an instance for something that names it by its id and may give it to a script
/// again: while there is one of these it is not let go.
pub(crate) struct Keep {
    pub(crate) id: InstanceId,
    all: Counts,
}

impl Drop for Keep {
    fn drop(&mut self) {
        let mut all = self.all.borrow_mut();
        if let Some(count) = all.get_mut(&self.id) {
            *count -= 1;
            if *count == 0 {
                all.remove(&self.id);
            }
        }
    }
}

/// Takes instances that are gone out of what is kept by them.
pub(crate) fn forget<V>(kept: &RefCell<HashMap<InstanceId, V>>, gone: &Gone) {
    let mut kept = kept.borrow_mut();
    if !kept.is_empty() {
        for id in gone {
            kept.remove(id);
        }
    }
}

/// What the runtime knows of the instances that are to be let go.
#[derive(Default)]
pub(crate) struct Collecting {
    collector: RefCell<Collector>,
    kept: Counts,
    /// Whether the last step had something left to do and it was put off.
    late: Cell<bool>,
    /// The destroyed instances, the topmost of those with no parent, and the tweens of
    /// some, that had a userdata when they were last looked at. One that no script holds has
    /// it until Luau has collected it.
    held: RefCell<Gone>,
    luau: Cell<Luau>,
    /// What a `Content` was made from, which gives it again as its `Object`.
    in_content: RefCell<Gone>,
    /// When the tweens are next looked through.
    tweens: Cell<f64>,
}

/// What Luau's collector is doing for this.
#[derive(Clone, Copy, Default)]
enum Luau {
    /// It goes by itself until a few are held.
    #[default]
    Usual,
    /// It goes by itself until so many are held, or a few are at this time.
    Until(usize, f64),
    /// It goes through its heap, some in each step, and so many times more after this one:
    /// what was let go of as it went stays until the next.
    Goes(u8),
    /// It has, and by then all that are held will have been looked at again.
    Went(f64),
}

impl Collecting {
    pub(super) fn new(model: &mut DataModel) -> Self {
        Collecting {
            collector: RefCell::new(Collector::new(model)),
            ..Collecting::default()
        }
    }

    /// Has what a `Content` was made from stay for good: a `Content` is a value, and
    /// nothing counts those there are.
    pub(crate) fn note_content(&self, id: InstanceId) {
        self.in_content.borrow_mut().insert(id);
    }

    /// Notes whether scripts seem to hold an instance that is to go once they do not.
    pub(crate) fn note(&self, id: InstanceId, is_held: bool) {
        let mut held = self.held.borrow_mut();
        if is_held {
            held.insert(id);
        } else {
            held.remove(&id);
        }
    }
}

impl Shared {
    /// Has an instance stay for as long as what is given is there.
    pub(crate) fn keep(&self, id: InstanceId) -> Keep {
        *self.collecting.kept.borrow_mut().entry(id).or_default() += 1;
        Keep {
            id,
            all: self.collecting.kept.clone(),
        }
    }

    /// Whether anything of a script's has to do with the instance: one holds it, listens to
    /// it or is it and runs.
    pub(crate) fn is_used(&self, model: &DataModel, id: InstanceId) -> bool {
        self.is_held(id)
            || self.collecting.kept.borrow().contains_key(&id)
            || self.running.is_running(id)
            || model.connection_count(id) > self.own_connections(id)
    }

    /// How many connections to the instance are the runtime's own.
    fn own_connections(&self, id: InstanceId) -> usize {
        self.scripts.own_connections(id)
            + self.attributes.own_connections(id)
            + self.lighting.own_connections(id)
    }

    /// Whether the engine looks after an instance that was not destroyed by its id: it is of
    /// a class only the engine makes, or a thread waits for its callback.
    fn is_looked_after(&self, model: &DataModel, id: InstanceId) -> bool {
        let is_engines = model.class_name(id).is_ok_and(|class| {
            let info = model.class_db().class(&class);
            info.is_none_or(|info| info.tags().not_creatable)
                && NOT_LOOKED_AFTER.binary_search(&&*class).is_err()
        });
        is_engines || self.remote.is_waited_for(id)
    }

    /// What the engine does something with, or by, though it may have no parent, and which it
    /// would not go on with if it were destroyed.
    fn engaged(&self, model: &DataModel) -> Gone {
        // What a tween moves is named by its `Tween`.
        let mut all: Gone = self.haptics.playing().into_iter().collect();
        all.extend(self.core_gui.reset_event());
        let used = |track| self.is_used(model, track);
        all.extend(self.animation.animators_used(used));
        for player in self.players.borrow().players() {
            if let Ok(foci) = model.attached::<ReplicationFoci>(player) {
                all.extend(foci.all());
            }
        }
        all
    }

    /// Whether the runtime itself may give a destroyed instance to a script again, or has
    /// to know it.
    fn is_needed(&self, model: &DataModel, id: InstanceId) -> bool {
        model
            .class_name(id)
            .is_ok_and(|class| LASTING.binary_search(&&*class).is_ok())
            || self.sound.is_listener(id)
            || self.teleport.holds(id)
            || self.actions.has_button(id)
            || self.modules.is_of_asset(id)
            || self.collecting.in_content.borrow().contains(&id)
            || self.core_gui.is_event(id)
            // Its client goes by the `Player` until it leaves.
            || self.players.borrow().has(id)
    }

    /// Whether something waits that names instances by their ids, as a queued event does.
    fn is_busy(&self) -> bool {
        self.turns.is_behind()
            || self.model.borrow().has_pending()
            || self.scheduler.borrow().deferred_len() > 0
            || self.parallel.waiting_len() > 0
            || self.actors.has_mail()
    }

    /// Drops what the runtime kept with instances that are gone.
    fn forget(&self, gone: &Gone) {
        self.attributes.forget(gone);
        self.bindings.forget(gone);
        self.camera.forget(gone);
        self.haptics.forget(gone);
        self.lighting.forget(gone);
        self.modules.forget_modules(gone);
        self.remote.forget(gone);
        self.sound.forget(gone);
        self.running
            .tidy(|script| self.model.borrow().contains(script));
    }
}

/// Lets go of some of what was destroyed long enough ago. It is called where a step has
/// ended, and where the next begins if there was too much going on then.
pub(super) fn step(shared: &Shared) {
    let state = &shared.collecting;
    state.late.set(shared.is_busy());
    if state.late.get() {
        return;
    }
    let now = shared.scheduler.borrow().time();
    if now >= state.tweens.get() {
        state.tweens.set(now + AFTER);
        // One that is over names what it moved.
        crate::playback::tween::sweep(shared);
    }
    let mut gone = Gone::default();
    for group in find_loose(shared, now) {
        gone.extend(Collector::free(&mut shared.model.borrow_mut(), group));
    }
    {
        let mut model = shared.model.borrow_mut();
        let mut collector = state.collector.borrow_mut();
        let most = (collector.len() / SPREAD).clamp(LEAST, MOST);
        let groups = collector.find(&mut model, (now, AFTER), most, |model, id| {
            shared.remote.drop_callbacks(model, id);
            state.note(id, shared.is_held(id));
            shared.is_used(model, id) || shared.is_needed(model, id)
        });
        for group in groups {
            gone.extend(Collector::free(&mut model, group));
        }
    }
    if !gone.is_empty() {
        shared.forget(&gone);
    }
    help_luau(shared, now);
}

/// Finds what was never destroyed, has no parent and can be reached no more.
fn find_loose(shared: &Shared, now: f64) -> Vec<Vec<InstanceId>> {
    let state = &shared.collecting;
    let found = {
        let mut model = shared.model.borrow_mut();
        let mut collector = state.collector.borrow_mut();
        let most = (collector.loose_len() / SPREAD).clamp(LEAST, MOST);
        let engaged = OnceCell::new();
        collector.find_loose(&mut model, (now, AFTER), most, |model, id| {
            shared.is_used(model, id)
                || shared.is_needed(model, id)
                || model.is_destroyed(id) == Ok(false)
                    && (shared.is_looked_after(model, id)
                        || engaged.get_or_init(|| shared.engaged(model)).contains(&id))
        })
    };
    for (id, by) in found.kept {
        state.note(id, by.is_some_and(|by| shared.is_held(by)));
    }
    let freed = found.groups.iter().flatten();
    for id in freed.clone().chain(&found.settled) {
        state.note(*id, false);
    }
    for id in freed {
        // What an `EditableImage` or an `EditableMesh` holds is far larger than it is.
        crate::solid::destroyed(shared, *id);
    }
    found.groups
}

/// Has Luau collect what scripts let go of, a little in each step. By itself it does so
/// only once its heap has about doubled, and an instance is far smaller there than here. It
/// is asked each time as many again are held as really were the last time, and after a while
/// if there are more than a few.
fn help_luau(shared: &Shared, now: f64) {
    let state = &shared.collecting;
    let held = state.held.borrow().len();
    let next = match state.luau.get() {
        Luau::Usual if held >= FEW_HELD => Luau::Goes(1),
        Luau::Until(many, from) if held >= many || held >= FEW_HELD && now >= from => Luau::Goes(1),
        Luau::Went(until) if now > until => Luau::Until((held * 2).max(FEW_HELD), now + AGAIN),
        Luau::Goes(more) => {
            let Some(lua) = shared.lua.try_upgrade() else {
                return;
            };
            let times = (lua.used_memory() / AT_A_TIME / TURN).clamp(FEWEST, MOST_TIMES);
            // It fails only where a finalizer does, and no script can give one.
            let is_through = (0..times).any(|_| lua.gc_step().unwrap_or(true));
            match (is_through, more.checked_sub(1)) {
                (false, _) => Luau::Goes(more),
                (true, Some(more)) => Luau::Goes(more),
                (true, None) => Luau::Went(now + 2.0 * AFTER),
            }
        }
        as_it_is => as_it_is,
    };
    state.luau.set(next);
}

/// Does what the step before had to put off.
pub(super) fn catch_up(shared: &Shared) {
    if shared.collecting.late.get() {
        step(shared);
    }
}

impl Runtime {
    /// Whether no script has anything to do with any of the instances: none holds one,
    /// listens to one or is one that runs. A client that streamed them out may then let go
    /// of them.
    pub fn is_unused(&self, all: &[InstanceId]) -> bool {
        let model = self.shared.model.borrow();
        !all.iter().any(|id| self.shared.is_used(&model, *id))
    }

    /// How many destroyed instances have yet to be let go.
    pub fn uncollected(&self) -> usize {
        self.shared.collecting.collector.borrow().len()
    }
}
