//! What scripts do thousands of times a frame, done straight on Luau's stack.
//!
//! A host function made with `mlua` takes its arguments and gives its results through
//! `mlua`'s own values, which costs several times what most reads and sums do. So
//! instances and values are userdata of our own here, told apart by Luau's tags, and the
//! commonest reads, methods, sums and constructors have a function each that reads the
//! stack, works on Rust values and pushes the result.
//!
//! None of these functions fails or decides anything by itself. One gives its result and
//! then `true`, or it gives nothing, when the call is not of the plain kind it knows:
//! the glue then calls the host function that knows them all and words every error. What
//! both do is one piece of code that both call.
//!
//! Luau's own interface is foreign functions, and calling one is `unsafe`, which the
//! workspace denies; in this crate it is allowed in this module and in `runtime::native`.
//! Outside of it all is safe: [`held`] gives safe functions to make and read userdata, and
//! nothing here keeps a reference into Luau's memory once it returns.
#![allow(unsafe_code)]

mod held;
mod instances;
pub(crate) mod pace;
mod stack;
mod values;

pub(crate) use held::{instance_of, new_instance, new_value, prepare, set_value, value_of};
pub(crate) use instances::Routes;

use std::ffi::{c_int, CStr};
use std::rc::Rc;

use mlua::{ffi, Lua, Table, Value as LuaValue};

use crate::runtime::Shared;

/// A function as Luau calls it.
type Quick = ffi::lua_CFunction;

/// Makes the function that gives the glue every quick function. It is called with the
/// glue's tables of instance methods and of value methods, which the glue fills later.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let shared = Rc::downgrade(shared);
    let make = lua.create_function(move |lua, (methods, value_methods): (Table, Table)| {
        let made = lua.create_table()?;
        let Some(shared) = shared.upgrade() else {
            return Ok(made);
        };
        let host = Host {
            lua,
            shared: &shared,
            kept: [
                LuaValue::Table(shared.instance_cache.clone()),
                LuaValue::Table(shared.enum_cache.clone()),
                LuaValue::Table(methods),
                LuaValue::Table(value_methods),
            ],
        };
        instances::add(&host, &made)?;
        values::add(&host, &made)?;
        Ok(made)
    })?;
    raw.raw_set("direct", make)
}

/// What a quick function is made with.
struct Host<'a> {
    lua: &'a Lua,
    shared: &'a Rc<Shared>,
    /// The tables every function has, at the places [`stack`] names.
    kept: [LuaValue; 4],
}

impl Host<'_> {
    /// Makes a Luau function of a quick one. `extra` is a number it can read.
    fn function(&self, name: &'static CStr, quick: Quick, extra: usize) -> mlua::Result<LuaValue> {
        let shared = Rc::as_ptr(self.shared);
        let [instances, enums, methods, value_methods] = self.kept.clone();
        // SAFETY: the closure pushes two values and makes a function of the six there are,
        // for which `exec_raw` leaves room. It holds nothing that is to be dropped. The
        // state's own data holds the `Shared` for as long as the state runs any code.
        unsafe {
            self.lua
                .exec_raw((instances, enums, methods, value_methods), |state| {
                    ffi::lua_pushlightuserdata(state, shared.cast_mut().cast());
                    ffi::lua_pushnumber(state, extra as f64);
                    let kept = stack::KEPT as c_int;
                    ffi::lua_pushcclosurek(state, quick, name.as_ptr(), kept, None);
                })
        }
    }
}
