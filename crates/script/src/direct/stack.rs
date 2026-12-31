//! Reading a quick function's arguments from Luau's stack and pushing what it gives.

use std::cell::RefCell;
use std::ffi::{c_char, c_int};
use std::panic::{catch_unwind, AssertUnwindSafe};

use mlua::ffi::{self, lua_State};
use placewright_core::{InstanceId, Value};
use rustc_hash::FxHashMap;

use super::held;
use crate::runtime::Shared;
use crate::values::Operand;

/// What each quick function keeps, by place: the instances and the enum items scripts
/// were given, the glue's methods of instances and of values, the runtime's own state and
/// a number.
const INSTANCES: c_int = ffi::lua_upvalueindex(1);
const ENUMS: c_int = ffi::lua_upvalueindex(2);
pub(super) const METHODS: c_int = ffi::lua_upvalueindex(3);
pub(super) const VALUE_METHODS: c_int = ffi::lua_upvalueindex(4);
const SHARED: c_int = ffi::lua_upvalueindex(5);
const EXTRA: c_int = ffi::lua_upvalueindex(6);
pub(super) const KEPT: usize = 6;

/// One call of a quick function: Luau's state for as long as the call lasts.
///
/// What it gives of the state's memory lives no longer than it is borrowed for. Pushing
/// takes it by unique reference, so nothing read is still held when Luau may collect.
pub(super) struct Call {
    state: *mut lua_State,
    count: usize,
}

/// A text of Luau's, with the number it has for as long as this thread runs.
#[derive(Clone, Copy)]
pub(super) struct Text<'a> {
    pub(super) text: &'a str,
    /// `None` once there have been too many texts to number.
    pub(super) atom: Option<i16>,
}

impl Call {
    /// # Safety
    ///
    /// `state` is what Luau called a function with that [`super::Host::function`] made.
    pub(super) unsafe fn new(state: *mut lua_State) -> Call {
        // SAFETY: as the caller says.
        let count = unsafe { ffi::lua_gettop(state) };
        Call {
            state,
            count: count as usize,
        }
    }

    /// How many arguments there are.
    pub(super) fn count(&self) -> usize {
        self.count
    }

    /// The runtime's state.
    pub(super) fn shared(&self) -> &Shared {
        // SAFETY: the value is the address of the `Shared` that the state's own data holds.
        unsafe { &*ffi::lua_tolightuserdata(self.state, SHARED).cast::<Shared>() }
    }

    /// The number the function was made with.
    pub(super) fn extra(&self) -> usize {
        // SAFETY: the value is a number, whatever the arguments are.
        unsafe { ffi::lua_tonumberx(self.state, EXTRA, std::ptr::null_mut()) as usize }
    }

    fn kind(&self, index: usize) -> c_int {
        // SAFETY: any index above the top reads as none.
        unsafe { ffi::lua_type(self.state, index as c_int) }
    }

    /// Whether an argument is nil or was not given.
    pub(super) fn is_nil(&self, index: usize) -> bool {
        matches!(self.kind(index), ffi::LUA_TNIL | ffi::LUA_TNONE)
    }

    /// Whether an argument is nil, `false` or was not given.
    pub(super) fn is_off(&self, index: usize) -> bool {
        // SAFETY: as for `kind`.
        self.is_nil(index)
            || (self.kind(index) == ffi::LUA_TBOOLEAN
                && unsafe { ffi::lua_toboolean(self.state, index as c_int) } == 0)
    }

    pub(super) fn instance(&self, index: usize) -> Option<InstanceId> {
        // SAFETY: the id is copied out at once.
        unsafe { held::at::<InstanceId>(self.state, index as c_int).copied() }
    }

    /// A value that has no Luau type of its own.
    pub(super) fn value(&self, index: usize) -> Option<&Value> {
        // SAFETY: the reference borrows `self`, and the value stays an argument until the
        // function returns; pushing needs `self` to itself.
        unsafe { held::at::<Value>(self.state, index as c_int) }
    }

    pub(super) fn number(&self, index: usize) -> Option<f64> {
        if self.kind(index) != ffi::LUA_TNUMBER {
            return None;
        }
        // SAFETY: the argument is a number.
        Some(unsafe { ffi::lua_tonumberx(self.state, index as c_int, std::ptr::null_mut()) })
    }

    pub(super) fn vector(&self, index: usize) -> Option<[f32; 3]> {
        // SAFETY: the pointer is none, or to the three floats of a vector, copied at once.
        unsafe {
            let place = ffi::lua_tovector(self.state, index as c_int);
            (!place.is_null()).then(|| place.cast::<[f32; 3]>().read_unaligned())
        }
    }

    /// An argument as one side of a sum.
    pub(super) fn operand(&self, index: usize) -> Operand {
        if let Some(n) = self.number(index) {
            return Operand::Number(n as f32);
        }
        if let Some(v) = self.vector(index) {
            return Operand::Vector3(v);
        }
        self.value(index).map_or(Operand::Other, Operand::of)
    }

    /// A text argument; `None` for one that is not UTF-8 or is no text.
    pub(super) fn text(&self, index: usize) -> Option<Text<'_>> {
        if self.kind(index) != ffi::LUA_TSTRING {
            return None;
        }
        let (mut length, mut atom) = (0, 0);
        // SAFETY: the argument is a text, which stays where it is while it is an argument.
        let bytes = unsafe {
            let index = index as c_int;
            let place = ffi::lua_tolstringatom(self.state, index, &mut length, &mut atom);
            std::slice::from_raw_parts(place.cast::<u8>(), length)
        };
        Some(Text {
            text: std::str::from_utf8(bytes).ok()?,
            atom: i16::try_from(atom).ok().filter(|atom| *atom >= 0),
        })
    }

    /// An argument to set a property to, of the types that are all a property of the type
    /// can be given: a number, a boolean, a vector or a value of a type of its own.
    pub(super) fn settable(&self, index: usize) -> Option<Value> {
        if let Some(n) = self.number(index) {
            return Some(Value::Number(n));
        }
        if let Some(v) = self.vector(index) {
            return Some(Value::Vector3(v));
        }
        if self.kind(index) == ffi::LUA_TBOOLEAN {
            // SAFETY: the argument is a boolean.
            let is = unsafe { ffi::lua_toboolean(self.state, index as c_int) } != 0;
            return Some(Value::Bool(is));
        }
        self.value(index).cloned()
    }

    fn push_text(&mut self, bytes: &[u8]) {
        // SAFETY: Luau copies the bytes. A function has room for twenty values.
        unsafe { ffi::lua_pushlstring_(self.state, bytes.as_ptr().cast::<c_char>(), bytes.len()) }
    }

    /// Pushes what a table a function keeps has under a text argument, unless it has
    /// nothing there.
    pub(super) fn push_kept(&mut self, table: c_int, index: usize) -> bool {
        // SAFETY: the kept value is a table, and there is room for one value.
        unsafe {
            ffi::lua_pushvalue(self.state, index as c_int);
            ffi::lua_rawget(self.state, table) != ffi::LUA_TNIL
        }
    }

    /// Pushes the userdata of an instance, the same each time, as
    /// [`Shared::instance`] does.
    fn push_instance(&mut self, id: InstanceId) {
        let number = id.number();
        // SAFETY: the kept value is a table, and there is room for four values.
        unsafe {
            ffi::lua_pushnumber(self.state, number);
            if ffi::lua_rawget(self.state, INSTANCES) != ffi::LUA_TNIL {
                return;
            }
            ffi::lua_pop(self.state, 1);
            if self.shared().is_gone(id) {
                return ffi::lua_pushnil(self.state);
            }
            held::push(self.state, id);
            ffi::lua_pushnumber(self.state, number);
            ffi::lua_pushvalue(self.state, -2);
            ffi::lua_rawset(self.state, INSTANCES);
        }
    }

    /// Pushes the userdata of an enum's item, if a script was given it before.
    fn push_enum_item(&mut self, name: &str, value: u32) -> bool {
        let Ok(value) = c_int::try_from(value) else {
            return false;
        };
        self.push_text(name.as_bytes());
        // SAFETY: the kept value is a table, and so is what it has if it has any.
        unsafe {
            ffi::lua_rawget(self.state, ENUMS) == ffi::LUA_TTABLE
                && ffi::lua_rawgeti_(self.state, -1, value) != ffi::LUA_TNIL
        }
    }

    /// Pushes a value as a script gets it. Gives `false` for one that only
    /// [`to_lua`](crate::values::to_lua) can make; what is then on the stack is of no use.
    pub(super) fn push(&mut self, value: Value) -> bool {
        // SAFETY: there is room for one value.
        unsafe {
            match value {
                Value::Nil | Value::Instance(None) | Value::PhysicalProperties(None) => {
                    ffi::lua_pushnil(self.state);
                }
                Value::Bool(b) => ffi::lua_pushboolean(self.state, c_int::from(b)),
                Value::Int(n) => ffi::lua_pushnumber(self.state, n as f64),
                Value::Number(n) => ffi::lua_pushnumber(self.state, n),
                Value::Vector3([x, y, z]) => ffi::lua_pushvector(self.state, x, y, z),
                Value::String(text) => self.push_text(text.as_bytes()),
                Value::Bytes(bytes) => self.push_text(&bytes),
                Value::Instance(Some(id)) => self.push_instance(id),
                Value::Enum(item) => return self.push_enum_item(&item.enum_name, item.value),
                Value::Other(_) => return false,
                plain => held::push(self.state, plain),
            }
        }
        true
    }

    /// Pushes a list of instances.
    pub(super) fn push_list(&mut self, ids: &[InstanceId]) {
        let count = c_int::try_from(ids.len()).unwrap_or(0);
        // SAFETY: there is room for the table and what `push_instance` needs.
        unsafe { ffi::lua_createtable(self.state, count, 0) };
        for (id, place) in ids.iter().zip(1..) {
            self.push_instance(*id);
            // SAFETY: the table is under the instance.
            unsafe { ffi::lua_rawseti_(self.state, -2, place) };
        }
    }

    /// Ends the call with what was pushed last, and with `true` for the glue.
    pub(super) fn done(self) -> c_int {
        // SAFETY: there is room for one value.
        unsafe { ffi::lua_pushboolean(self.state, 1) };
        2
    }

    /// Ends a call that is no part of a function of the glue's, with this value alone.
    pub(super) fn answer(mut self, value: Value) -> c_int {
        c_int::from(self.push(value))
    }

    /// Ends the call with this value.
    pub(super) fn give(mut self, value: Option<Value>) -> c_int {
        if value.is_some_and(|value| self.push(value)) {
            self.done()
        } else {
            LEFT
        }
    }
}

/// Ends a call with nothing: it is left to the host function that knows every case.
pub(super) const LEFT: c_int = 0;

/// Works something out that calls nothing of Luau's. A panic must not go through Luau, so
/// one here leaves the call to the other function, which panics where `mlua` can pass it
/// on.
pub(super) fn try_out<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or(None)
}

/// How many texts are given a number.
const MOST: usize = 30_000;

thread_local! {
    /// The number of each text a quick function was given on this thread.
    static ATOMS: RefCell<FxHashMap<Box<[u8]>, i16>> = RefCell::default();
}

/// Called by Luau once for each text a quick function reads, for the number it keeps with
/// the text.
unsafe extern "C-unwind" fn number_text(
    _: *mut lua_State,
    text: *const c_char,
    length: usize,
) -> i16 {
    // SAFETY: Luau gives a text of its own and its length.
    let text = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), length) };
    ATOMS.with_borrow_mut(|atoms| {
        if let Some(atom) = atoms.get(text) {
            return *atom;
        }
        match i16::try_from(atoms.len()) {
            Ok(next) if atoms.len() < MOST => {
                atoms.insert(text.into(), next);
                next
            }
            _ => -1,
        }
    })
}

/// Has a state number the texts quick functions read.
pub(super) fn number_texts(lua: &mlua::Lua) -> mlua::Result<()> {
    // SAFETY: the callbacks are the state's own, and `mlua` sets every one it uses by
    // itself and not this one.
    unsafe {
        lua.exec_raw((), |state| {
            (*ffi::lua_callbacks(state)).useratom = Some(number_text);
        })
    }
}
