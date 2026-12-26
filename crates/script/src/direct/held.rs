//! The userdata scripts hold for instances and for values with no Luau type of their own.

use std::ffi::{c_int, c_void};

use mlua::{ffi, AnyUserData, Lua, Table};
use placewright_core::{InstanceId, Value};

/// What a userdata made here holds: first a mark that says which kind it is, for whoever
/// has the userdata and no Luau state to ask its tag of.
#[repr(C)]
pub(super) struct Held<T> {
    mark: usize,
    pub(super) what: T,
}

/// Bytes no one else has the address of: the two marks.
static MARKS: [u8; 2] = [0; 2];

/// One kind of userdata.
pub(super) trait Kind: Sized {
    /// Luau's tag of the kind. `mlua` uses none but 0, and `newproxy` the last there is.
    const TAG: c_int;
    /// Which of [`MARKS`] is the kind's.
    const MARK: usize;

    fn mark() -> usize {
        (&raw const MARKS[Self::MARK]).addr()
    }
}

impl Kind for InstanceId {
    const TAG: c_int = 1;
    const MARK: usize = 0;
}

impl Kind for Value {
    const TAG: c_int = 2;
    const MARK: usize = 1;
}

/// Luau aligns what a userdata holds to eight bytes or more.
const _: () = assert!(align_of::<Held<Value>>() <= 8 && align_of::<Held<InstanceId>>() <= 8);

/// Pushes a new userdata.
///
/// # Safety
///
/// `state` is one that [`prepare`] was called for, with a free place on its stack.
pub(super) unsafe fn push<T: Kind>(state: *mut ffi::lua_State, what: T) {
    let mark = T::mark();
    // SAFETY: the state is as the caller says, and the memory is new, large enough and
    // aligned, so the value is written and not assigned.
    unsafe {
        let place = ffi::lua_newuserdatataggedwithmetatable(state, size_of::<Held<T>>(), T::TAG);
        place.cast::<Held<T>>().write(Held { mark, what });
    }
}

/// What the userdata at `index` holds, if it is of that kind.
///
/// # Safety
///
/// `state` is valid, and the reference is let go before the userdata leaves the stack and
/// before any other code of Luau's runs.
pub(super) unsafe fn at<'a, T: Kind>(state: *mut ffi::lua_State, index: c_int) -> Option<&'a T> {
    // SAFETY: only `push` makes userdata of this tag, and it always writes a `Held<T>`.
    unsafe {
        let place = ffi::lua_touserdatatagged(state, index, T::TAG).cast::<Held<T>>();
        place.as_ref().map(|held| &held.what)
    }
}

/// The memory of a userdata, if it is of that kind.
fn place<T: Kind>(data: &AnyUserData) -> Option<*mut Held<T>> {
    let place = data.to_pointer().cast_mut().cast::<Held<T>>();
    // SAFETY: `data` keeps the userdata, so its memory is there. All userdata is at least a
    // mark long: ours is, whatever `mlua` makes begins with a word that counts borrows or
    // with its value, and `newproxy` is replaced by one that makes them so.
    let mark = unsafe { place.cast::<usize>().read_unaligned() };
    (mark == T::mark()).then_some(place)
}

/// The instance a userdata stands for, if it stands for one.
pub(crate) fn instance_of(data: &AnyUserData) -> Option<InstanceId> {
    // SAFETY: the mark says what is there, and nothing changes it.
    place::<InstanceId>(data).map(|place| unsafe { (*place).what })
}

/// The value a userdata holds, if it holds one.
pub(crate) fn value_of(data: &AnyUserData) -> Option<Value> {
    // SAFETY: the mark says what is there. The reference ends with the call, and making a
    // copy of a value runs no code of Luau's.
    place::<Value>(data).map(|place| unsafe { (*place).what.clone() })
}

/// Puts another value in a userdata that holds one.
pub(crate) fn set_value(data: &AnyUserData, value: Value) {
    if let Some(place) = place::<Value>(data) {
        // SAFETY: the mark says what is there, and no reference to it outlives a call into
        // this module.
        let before = unsafe { std::mem::replace(&mut (*place).what, value) };
        drop(before);
    }
}

fn new<T: Kind>(lua: &Lua, what: T) -> mlua::Result<AnyUserData> {
    // SAFETY: `push` is all that is done, and `exec_raw` leaves room for one value. If
    // memory runs out, it is before `what` is moved into Luau's.
    unsafe { lua.exec_raw((), |state| push(state, what)) }
}

/// A new userdata for an instance. Scripts are given the one that
/// [`Shared::instance`](crate::runtime::Shared::instance) keeps, and never a second.
pub(crate) fn new_instance(lua: &Lua, id: InstanceId) -> mlua::Result<AnyUserData> {
    new(lua, id)
}

/// A new userdata that holds a value.
pub(crate) fn new_value(lua: &Lua, value: Value) -> mlua::Result<AnyUserData> {
    new(lua, value)
}

/// Called by Luau as it frees a value's userdata.
unsafe extern "C" fn drop_value(_: *mut ffi::lua_State, place: *mut c_void) {
    // SAFETY: Luau calls this once for each userdata of the tag, and `push` wrote it.
    unsafe { place.cast::<Held<Value>>().drop_in_place() };
}

/// The size of what `newproxy` makes: a mark, of zeroes.
const PROXY: usize = size_of::<usize>();

/// `newproxy(true)` gives a userdata with a metatable of its own, and `newproxy()` one
/// with none, as Luau's own does.
unsafe extern "C-unwind" fn new_proxy(state: *mut ffi::lua_State) -> c_int {
    // SAFETY: the function is called by Luau, which gives it room on the stack, and holds
    // nothing that is to be dropped.
    unsafe {
        let kind = ffi::lua_type(state, 1);
        if !matches!(kind, ffi::LUA_TNONE | ffi::LUA_TNIL | ffi::LUA_TBOOLEAN) {
            ffi::luaL_typeerror(state, 1, c"nil or boolean".as_ptr());
        }
        let own_table = ffi::lua_toboolean(state, 1) != 0;
        let place = ffi::lua_newuserdatatagged(state, PROXY, ffi::LUA_UTAG_LIMIT + 1);
        place.cast::<usize>().write_unaligned(0);
        if own_table {
            ffi::lua_createtable(state, 0, 0);
            ffi::lua_setmetatable(state, -2);
        }
    }
    1
}

/// Tells a new state of the kinds: the metatable of each, which is what every userdata of
/// the kind has. Nothing here makes or reads one before.
pub(crate) fn prepare(lua: &Lua, instance: Table, value: Table) -> mlua::Result<()> {
    // SAFETY: the two tables are the arguments, and each call takes the topmost. The
    // state is new, so no metatable was given to a tag before.
    let proxy: mlua::Function = unsafe {
        lua.exec_raw((instance, value), |state| {
            ffi::lua_setuserdatametatable(state, <Value as Kind>::TAG);
            ffi::lua_setuserdatametatable(state, <InstanceId as Kind>::TAG);
            ffi::lua_setuserdatadtor(state, <Value as Kind>::TAG, Some(drop_value));
            ffi::lua_pushcclosurek(state, new_proxy, c"newproxy".as_ptr(), 0, None);
        })?
    };
    lua.globals().raw_set("newproxy", proxy)
}
