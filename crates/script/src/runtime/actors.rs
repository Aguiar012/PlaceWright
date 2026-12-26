//! `Actor`: the environment its scripts share, and the messages sent to it.
//!
//! Every actor's scripts have globals of their own, `_G` and `shared` among them, and run
//! their own copy of each module they require. The Luau state is one for all, so nothing
//! else tells a script of one actor from another's: what is handed from actor to actor is
//! copied on its way, and a function does not cross.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Value};

use crate::remote::carry::Arguments;
use crate::runtime::call::{cannot_cast, fail, missing, Args};
use crate::runtime::parallel::{Call, Source};
use crate::runtime::running::RunId;
use crate::runtime::sandbox::SHARED_TABLES;
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;

const ACTOR: &str = "Actor";

pub(crate) const METHODS: [ServiceMethod; 3] = [
    (ACTOR, "SendMessage", Does::Answers(send)),
    (ACTOR, "BindToMessage", Does::Answers(bind_serial)),
    (ACTOR, "BindToMessageParallel", Does::Answers(bind_parallel)),
];

/// A function bound to a topic of an actor.
struct Bound {
    id: u64,
    actor: InstanceId,
    topic: Rc<str>,
    parallel: bool,
    function: Function,
    run: Option<RunId>,
}

struct Message {
    actor: InstanceId,
    topic: String,
    args: Value,
}

#[derive(Default)]
pub(crate) struct ActorState {
    /// What the scripts of each actor read their globals through.
    globals: RefCell<HashMap<InstanceId, Table>>,
    bound: RefCell<Vec<Bound>>,
    last: Cell<u64>,
    mail: RefCell<VecDeque<Message>>,
}

impl ActorState {
    pub(super) fn has_mail(&self) -> bool {
        !self.mail.borrow().is_empty()
    }
}

/// The closest `Actor` above the instance.
pub(super) fn above(model: &DataModel, id: InstanceId) -> Option<InstanceId> {
    let parent = |id: InstanceId| model.parent(id).ok().flatten();
    std::iter::successors(parent(id), |id| parent(*id))
        .find(|id| model.is_a(*id, ACTOR) == Ok(true))
}

impl Shared {
    /// The globals the scripts of an actor read through: those of every script, with `_G`
    /// and `shared` of their own.
    pub(super) fn globals_of(&self, lua: &Lua, actor: Option<InstanceId>) -> mlua::Result<Table> {
        let Some(actor) = actor else {
            return Ok(self.base_env.clone());
        };
        if let Some(globals) = self.actors.globals.borrow().get(&actor) {
            return Ok(globals.clone());
        }
        let globals = lua.create_table()?;
        for pair in self.base_env.pairs::<LuaValue, LuaValue>() {
            let (name, value) = pair?;
            globals.raw_set(name, value)?;
        }
        for name in SHARED_TABLES {
            globals.raw_set(name, lua.create_table()?)?;
        }
        globals.set_readonly(true);
        let kept = globals.clone();
        self.actors.globals.borrow_mut().insert(actor, kept);
        Ok(globals)
    }
}

/// Drops what is kept for the actors that were destroyed.
pub(super) fn sweep(shared: &Shared) {
    let mut globals = shared.actors.globals.borrow_mut();
    let model = shared.model.borrow();
    let is_gone = |actor: InstanceId| model.is_destroyed(actor) != Ok(false);
    let before = globals.len();
    globals.retain(|actor, _| !is_gone(*actor));
    if globals.len() != before {
        shared.modules.forget(is_gone);
    }
}

fn topic(args: &Args) -> mlua::Result<String> {
    args.cast_string(1)
}

fn send(lua: &Lua, s: &Rc<Shared>, actor: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let message = Message {
        actor,
        topic: topic(args)?,
        args: Arguments::message(s, lua, &args.rest(2))?.into_value(),
    };
    s.actors.mail.borrow_mut().push_back(message);
    nothing()
}

fn bind_serial(l: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    bind(l, s, id, args, false)
}

fn bind_parallel(l: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    bind(l, s, id, args, true)
}

fn bind(
    lua: &Lua,
    s: &Rc<Shared>,
    actor: InstanceId,
    args: &Args,
    parallel: bool,
) -> mlua::Result<MultiValue> {
    let topic = topic(args)?;
    let function = match args.get(2) {
        LuaValue::Function(function) => function.clone(),
        LuaValue::Nil => return missing(2),
        other => return cannot_cast(other, "function"),
    };
    let run = s.running.of_function(&function);
    let is_within = s.running.actor_of(run).is_some_and(|own| {
        own == actor || s.model.borrow().is_descendant_of(own, actor) == Ok(true)
    });
    if !is_within {
        return fail("The script must be a descendant of the Actor to bind to its messages");
    }
    let state = &s.actors;
    let id = state.last.get() + 1;
    state.last.set(id);
    let mut bound = state.bound.borrow_mut();
    bound.retain(|bound| !bound.run.is_some_and(|run| s.is_stopped(run)));
    bound.push(Bound {
        id,
        actor,
        topic: topic.into(),
        parallel,
        function,
        run,
    });
    lua.create_userdata(ConnectionRef::Message(id))?
        .into_lua_multi(lua)
}

pub(super) fn is_bound(s: &Shared, id: u64) -> bool {
    s.actors.bound.borrow().iter().any(|bound| bound.id == id)
}

pub(super) fn unbind(s: &Shared, id: u64) {
    s.actors.bound.borrow_mut().retain(|bound| bound.id != id);
}

/// Hands the messages sent so far to what is bound to their topics: calls what is bound in
/// serial, and has the next parallel phase call the rest. Returns whether there were any.
pub(super) fn deliver(s: &Rc<Shared>, lua: &Lua) -> bool {
    let mail = s.actors.mail.take();
    let any = !mail.is_empty();
    for message in mail {
        let to: Vec<u64> = {
            let bound = s.actors.bound.borrow();
            let hears = |b: &&Bound| b.actor == message.actor && *b.topic == *message.topic;
            bound.iter().filter(hears).map(|bound| bound.id).collect()
        };
        for id in to {
            // One before it may have disconnected it.
            let found = {
                let bound = s.actors.bound.borrow();
                let bound = bound.iter().find(|bound| bound.id == id);
                bound.map(|bound| (bound.function.clone(), bound.run, bound.parallel))
            };
            let Some((function, run, parallel)) = found else {
                continue;
            };
            let args = vec![message.args.clone()];
            if parallel {
                s.parallel.call_later(Call {
                    function,
                    run,
                    args,
                    source: Source::Message(id),
                });
            } else {
                s.call_of_run(lua, run, &function, &args);
            }
        }
    }
    any
}
