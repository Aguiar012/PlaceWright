//! The parallel phases of a frame: which threads and listeners wait for one, running it,
//! and what the code in it may use of the engine.
//!
//! A script under an `Actor` goes into a parallel phase with `task.desynchronize`, with
//! `ConnectParallel` and its like, and comes out with `task.synchronize`. A phase comes at
//! a resumption point once the serial work of it is done, and after what `RunService`
//! calls in parallel. The threads of a phase run one after another here, in the order they
//! came: which of them run at the same moment is nothing a script is told.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use mlua::{Function, Lua, Table, Thread, Value as LuaValue};
use placewright_classdata::api::{member, Member};
use placewright_core::{ConnectionId, InstanceId, Value};

use crate::instance::{scriptable, signal_named};
use crate::runtime::call::{fail, guard, instance_of};
use crate::runtime::running::RunId;
use crate::runtime::Shared;

/// How often what `RunService` calls in parallel may go to serial and back before the step
/// goes on without it.
const TURN_LIMIT: u32 = 1000;

/// What a call in a parallel phase is for. One that is disconnected before the phase comes
/// is not made.
pub(crate) enum Source {
    /// A signal's connection, and `Class.Signal`.
    Signal(ConnectionId, Rc<str>),
    /// What `BindToSimulationParallel` and its like gave.
    Bound(u64),
    /// What `BindToMessageParallel` gave.
    Message(u64),
}

/// A function a parallel phase is to call.
pub(crate) struct Call {
    pub(crate) function: Function,
    pub(crate) run: Option<RunId>,
    pub(crate) args: Vec<Value>,
    pub(crate) source: Source,
}

enum Work {
    Resume(Thread, Vec<LuaValue>),
    Call(Call),
}

pub(crate) struct ParallelState {
    now: Cell<bool>,
    /// The table in which the glue reads whether it is a parallel phase.
    told: Table,
    /// What the next parallel phase runs.
    parallel: RefCell<VecDeque<Work>>,
    /// The threads that called `task.synchronize`.
    serial: RefCell<VecDeque<Thread>>,
}

impl ParallelState {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Self> {
        Ok(ParallelState {
            now: Cell::new(false),
            told: lua.create_table()?,
            parallel: RefCell::default(),
            serial: RefCell::default(),
        })
    }

    /// Whether the code that runs now runs in a parallel phase.
    pub(crate) fn is_now(&self) -> bool {
        self.now.get()
    }

    fn set_now(&self, now: bool) {
        self.now.set(now);
        // Fails only when memory runs out.
        let _ = self.told.raw_set("parallel", now);
    }

    /// Has the next parallel phase resume a thread.
    pub(crate) fn resume_later(&self, thread: Thread, args: Vec<LuaValue>) {
        let work = Work::Resume(thread, args);
        self.parallel.borrow_mut().push_back(work);
    }

    /// Has the next parallel phase call a function.
    pub(crate) fn call_later(&self, call: Call) {
        self.parallel.borrow_mut().push_back(Work::Call(call));
    }

    /// Takes a thread out of what waits for a phase.
    pub(super) fn forget(&self, thread: &Thread) {
        self.parallel
            .borrow_mut()
            .retain(|work| !matches!(work, Work::Resume(waiting, _) if waiting == thread));
        self.serial.borrow_mut().retain(|waiting| waiting != thread);
    }

    pub(super) fn waiting_len(&self) -> usize {
        self.parallel.borrow().len() + self.serial.borrow().len()
    }
}

/// Runs one parallel phase: everything that waited for one when it began. Returns whether
/// anything did.
pub(super) fn run_phase(shared: &Rc<Shared>, lua: &Lua) -> bool {
    let state = &shared.parallel;
    let count = state.parallel.borrow().len();
    state.set_now(true);
    for _ in 0..count {
        let next = state.parallel.borrow_mut().pop_front();
        match next {
            Some(Work::Resume(thread, args)) => {
                shared.resume(&thread, args);
            }
            Some(Work::Call(call)) => make(shared, lua, call),
            None => break,
        }
    }
    state.set_now(false);
    count > 0
}

fn make(shared: &Rc<Shared>, lua: &Lua, call: Call) {
    let run = || shared.call_of_run(lua, call.run, &call.function, &call.args);
    match &call.source {
        Source::Signal(connection, event) => {
            if shared.model.borrow().is_connected(*connection) {
                shared.telling_of(event, run);
            }
        }
        Source::Bound(id) if super::simulating::is_bound(shared, *id) => run(),
        Source::Message(id) if super::actors::is_bound(shared, *id) => run(),
        Source::Bound(_) | Source::Message(_) => {}
    }
}

/// Resumes the threads that called `task.synchronize`. Returns whether there were any.
pub(super) fn run_serial(shared: &Rc<Shared>) -> bool {
    let count = shared.parallel.serial.borrow().len();
    for _ in 0..count {
        let next = shared.parallel.serial.borrow_mut().pop_front();
        if let Some(thread) = next {
            shared.resume(&thread, Vec::new());
        }
    }
    count > 0
}

/// Runs parallel phases, each with the serial code that follows it, until nothing waits for
/// either.
pub(super) fn finish(shared: &Rc<Shared>, lua: &Lua) {
    for _ in 0..TURN_LIMIT {
        let ran = run_phase(shared, lua);
        // What is left once the host's turn is over waits for a resumption point.
        if (!run_serial(shared) && !ran) || shared.turns.is_behind() {
            break;
        }
    }
}

/// Fails if a script in a parallel phase may not read the member `key` of the instance, or
/// name the event it is.
pub(crate) fn check_read(shared: &Shared, id: InstanceId, key: &str) -> mlua::Result<()> {
    let model = shared.model.borrow();
    let class = model.class_name(id).unwrap_or_default();
    match member(&class, key) {
        Some((owner, Member::Property { reads: false })) => fail(format!(
            "Property {owner}.{key} is not safe to read in parallel"
        )),
        Some((owner, Member::Event)) => fail(unsafe_event(owner, key)),
        None if scriptable(&model, id, key).is_none()
            && signal_named(&model, id, key).is_some() =>
        {
            fail(unsafe_event(&class, key))
        }
        _ => Ok(()),
    }
}

fn unsafe_event(class: &str, name: &str) -> String {
    format!("Event {class}.{name} is not safe to access in parallel")
}

/// Fails if the instance has the property or the callback `key`: a parallel phase writes
/// none. What it does not have fails as it does in serial.
pub(crate) fn check_write(shared: &Shared, id: InstanceId, key: &str) -> mlua::Result<()> {
    let model = shared.model.borrow();
    let class = model.class_name(id).unwrap_or_default();
    let (owner, what) = match member(&class, key) {
        Some((owner, Member::Property { .. })) => (owner, "Property"),
        Some(_) => return Ok(()),
        None if crate::remote::unreadable(&model, id, key).is_some() => (&*class, "Callback"),
        None if scriptable(&model, id, key).is_some() => (&*class, "Property"),
        None => return Ok(()),
    };
    fail(format!(
        "{what} {owner}.{key} is not safe to write in parallel"
    ))
}

/// Fails in a parallel phase, where nothing may be given a parent.
pub(crate) fn check_parent(shared: &Shared) -> mlua::Result<()> {
    if shared.parallel.is_now() {
        return fail("Property Instance.Parent is not safe to write in parallel");
    }
    Ok(())
}

/// Adds `task.desynchronize`, `task.synchronize` and what the glue asks before it calls a
/// method in a parallel phase.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let state = &shared.parallel;
    state.set_now(false);
    raw.raw_set("phase", &state.told)?;

    let s = shared.clone();
    raw.raw_set(
        "may_call",
        guard(lua, "may_call", move |_, args| {
            // What is called on something else fails by itself.
            let Some(id) = instance_of(args.get(1)) else {
                return Ok(());
            };
            let name = args.string(0)?;
            let class = s.model.borrow().class_name(id).unwrap_or_default();
            let owner = match member(&class, &name) {
                Some((_, Member::Method { calls: true })) => return Ok(()),
                Some((owner, _)) => owner,
                None => &*class,
            };
            fail(format!(
                "Function {owner}.{name} is not safe to call in parallel"
            ))
        })?,
    )?;

    // Each gives whether the calling thread is to yield.
    for (name, to_parallel) in [("desynchronize", true), ("synchronize", false)] {
        let s = shared.clone();
        let switch = guard(lua, name, move |lua, _| {
            if s.running.current_actor().is_none() {
                return fail(format!(
                    "task.{name}() should only be called from a script that is a descendant \
                     of an Actor"
                ));
            }
            if s.parallel.is_now() == to_parallel {
                return Ok(false);
            }
            let thread = s.waiting_thread(lua);
            if to_parallel {
                s.parallel.resume_later(thread, Vec::new());
            } else {
                s.parallel.serial.borrow_mut().push_back(thread);
            }
            Ok(true)
        })?;
        raw.raw_set(name, switch)?;
    }
    Ok(())
}
