//! Reading instances and the methods that ask something of the tree.

use std::cell::RefCell;
use std::ffi::c_int;

use mlua::ffi::lua_State;
use mlua::Table;
use placewright_core::{DataModel, InstanceId, Value};
use rustc_hash::FxHashMap;

use super::stack::{try_out, Call, Text, LEFT, METHODS};
use super::{Host, Quick};
use crate::instance::{attributes, is_plain_write, read_kind, refresh, value_read, Reads};
use crate::runtime::signal::immediate_in;
use crate::runtime::Shared;

/// What was found of each class and name, which stays so for as long as the runtime runs.
#[derive(Default)]
pub(crate) struct Routes {
    /// What a name reads of an instance.
    reads: RefCell<FxHashMap<(usize, i16), Reads>>,
    /// Whether a write of a name does no more than set the property.
    writes: RefCell<FxHashMap<(usize, i16), bool>>,
    /// Whether the class is the named one or inherits from it.
    is: RefCell<FxHashMap<(usize, i16), bool>>,
}

/// Something kept by a class and a name, or worked out and then kept.
fn kept<T: Copy>(
    table: &RefCell<FxHashMap<(usize, i16), T>>,
    class: Option<usize>,
    atom: Option<i16>,
    work: impl FnOnce() -> T,
) -> T {
    let (Some(class), Some(atom)) = (class, atom) else {
        return work();
    };
    if let Some(found) = table.borrow().get(&(class, atom)) {
        return *found;
    }
    let found = work();
    table.borrow_mut().insert((class, atom), found);
    found
}

impl Routes {
    fn is_a(&self, model: &DataModel, id: InstanceId, class: Text) -> bool {
        kept(&self.is, model.class_key(id), class.atom, || {
            model.is_a(id, class.text) == Ok(true)
        })
    }
}

/// What a read gives.
enum Found {
    Value(Value),
    /// The method of that name.
    Method,
}

fn read(shared: &Shared, id: InstanceId, key: Text) -> Option<Found> {
    let kind = {
        let model = shared.model.try_borrow().ok()?;
        kept(
            &shared.routes.reads,
            Some(model.class_key(id)?),
            key.atom,
            || read_kind(shared, &model, id, key.text),
        )
    };
    let value = match kind {
        Reads::Method => return Some(Found::Method),
        Reads::Other => return None,
        Reads::Stored => {
            let model = shared.model.try_borrow().ok()?;
            model.get(id, key.text).ok()?
        }
        Reads::WorkedOut => {
            refresh(shared, id, key.text);
            let model = shared.model.try_borrow().ok()?;
            value_read(shared, &model, id, key.text).ok()?
        }
        Reads::Child => {
            let model = shared.model.try_borrow().ok()?;
            Value::Instance(Some(model.find_first_child(id, key.text).ok()??))
        }
    };
    Some(Found::Value(value))
}

unsafe extern "C-unwind" fn index(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let mut call = unsafe { Call::new(state) };
    let found = {
        let (Some(id), Some(key)) = (call.instance(1), call.text(2)) else {
            return LEFT;
        };
        let shared = call.shared();
        if shared.parallel.is_now() {
            return LEFT;
        }
        try_out(|| read(shared, id, key))
    };
    match found {
        Some(Found::Value(value)) => call.give(Some(value)),
        Some(Found::Method) if call.push_kept(METHODS, 2) => call.done(),
        _ => LEFT,
    }
}

/// Sets a property, if that is all there is to do. `None` if it is not, or cannot be
/// done, and nothing was.
fn write(call: &Call) -> Option<()> {
    let (id, key) = (call.instance(1)?, call.text(2)?);
    let shared = call.shared();
    if shared.parallel.is_now() {
        return None;
    }
    let mut model = shared.model.try_borrow_mut().ok()?;
    let plain = kept(
        &shared.routes.writes,
        Some(model.class_key(id)?),
        key.atom,
        || is_plain_write(&model, id, key.text),
    );
    // Whoever listens where events are heard at once hears of it before this returns.
    if !plain || (model.hears_sets(id) && immediate_in(&model)) {
        return None;
    }
    model.set(id, key.text, call.settable(3)?).ok()
}

unsafe extern "C-unwind" fn newindex(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    match try_out(|| write(&call)) {
        Some(()) => call.done(),
        None => LEFT,
    }
}

/// What a method gives.
enum Answer {
    Value(Value),
    List(Vec<InstanceId>),
}

/// A method: what it gives of an instance, or `None` if this call of it is not plain.
type Ask = fn(&Call, &Shared, &DataModel, InstanceId) -> Option<Answer>;

fn one(found: Option<InstanceId>) -> Option<Answer> {
    Some(Answer::Value(Value::Instance(found)))
}

const ASKS: [(&str, Ask); 8] = [
    ("IsA", |call, shared, model, id| {
        let is = shared.routes.is_a(model, id, call.text(2)?);
        Some(Answer::Value(Value::Bool(is)))
    }),
    ("FindFirstChild", |call, _, model, id| {
        let name = call.text(2)?;
        if !call.is_off(3) {
            return None;
        }
        one(model.find_first_child(id, name.text).ok()?)
    }),
    ("FindFirstChildOfClass", |call, _, model, id| {
        let class = call.text(2)?;
        one(model.find_first_child_of_class(id, class.text).ok()?)
    }),
    ("FindFirstChildWhichIsA", |call, shared, model, id| {
        let class = call.text(2)?;
        if !call.is_off(3) {
            return None;
        }
        let mut children = model.children_of(id);
        one(children.find(|child| shared.routes.is_a(model, *child, class)))
    }),
    ("IsDescendantOf", |call, _, model, id| {
        let above = call.instance(2)?;
        let is = model.is_descendant_of(id, above).ok()?;
        Some(Answer::Value(Value::Bool(is)))
    }),
    ("IsAncestorOf", |call, _, model, id| {
        let below = call.instance(2)?;
        let is = model.is_descendant_of(below, id).ok()?;
        Some(Answer::Value(Value::Bool(is)))
    }),
    ("GetAttribute", |call, _, model, id| {
        let found = attributes::value(model, id, call.text(2)?.text);
        Some(Answer::Value(found.unwrap_or(Value::Nil)))
    }),
    ("GetChildren", |_, _, model, id| {
        Some(Answer::List(model.children(id).ok()?))
    }),
];

unsafe extern "C-unwind" fn method(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let mut call = unsafe { Call::new(state) };
    let answer = {
        let Some(id) = call.instance(1) else {
            return LEFT;
        };
        let shared = call.shared();
        if shared.parallel.is_now() {
            return LEFT;
        }
        try_out(|| {
            let (_, ask) = ASKS.get(call.extra())?;
            let model = shared.model.try_borrow().ok()?;
            // One that is gone is an error, and the other function words it.
            if !model.contains(id) {
                return None;
            }
            ask(&call, shared, &model, id)
        })
    };
    match answer {
        Some(Answer::Value(value)) => call.give(Some(value)),
        Some(Answer::List(ids)) => {
            call.push_list(&ids);
            call.done()
        }
        None => LEFT,
    }
}

unsafe extern "C-unwind" fn clock(state: *mut lua_State) -> c_int {
    // SAFETY: Luau calls this as `Host::function` made it.
    let call = unsafe { Call::new(state) };
    let now = try_out(|| Some(call.shared().precise_time()));
    call.answer(Value::Number(now.unwrap_or(0.0)))
}

/// Adds `index`, `newindex`, `clock` and the methods by name.
pub(super) fn add(host: &Host, made: &Table) -> mlua::Result<()> {
    super::stack::number_texts(host.lua)?;
    made.raw_set("index", host.function(c"index", index as Quick, 0)?)?;
    made.raw_set(
        "newindex",
        host.function(c"newindex", newindex as Quick, 0)?,
    )?;
    made.raw_set("clock", host.function(c"clock", clock as Quick, 0)?)?;
    let methods = host.lua.create_table()?;
    for (at, (name, _)) in ASKS.iter().enumerate() {
        methods.raw_set(*name, host.function(c"method", method as Quick, at)?)?;
    }
    made.raw_set("methods", methods)
}
