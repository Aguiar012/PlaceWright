//! Finds out that a script has run too long where no other thread can look, as in a browser.
//!
//! Luau calls its interrupt at every turn of a loop and every call. `mlua`'s goes through all
//! that makes it safe to run anything there, which costs a script a sixth of its time. The
//! one here only counts, reads the clock now and then, and calls for `mlua`'s once the time
//! is up.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::Rc;

use mlua::{ffi, InterruptHandle, Lua};

/// How many times Luau asks between two readings of the clock.
const TURNS: u32 = 1024;

/// When the script code that runs now is to be stopped, and by what.
pub(crate) struct Until {
    pub(crate) clock: Rc<dyn Fn() -> f64>,
    pub(crate) time: f64,
    pub(crate) stop: InterruptHandle,
}

thread_local! {
    static LEFT: Cell<u32> = const { Cell::new(TURNS) };
    /// Of the runtime whose code runs on this thread. One that runs inside a host function
    /// of another's puts back what it found.
    static UNTIL: RefCell<Option<Until>> = const { RefCell::new(None) };
}

/// Where one Lua state keeps its interrupt.
pub(crate) struct Pacer(*mut Option<ffi::lua_InterruptFunction>);

impl Pacer {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Pacer> {
        let mut slot = std::ptr::null_mut();
        // SAFETY: the callbacks are the state's own and stay in their place while it lives.
        unsafe {
            lua.exec_raw::<()>((), |state| {
                slot = &raw mut (*ffi::lua_callbacks(state)).interrupt;
            })?;
        }
        Ok(Pacer(slot))
    }

    /// Script code is about to run, until then or for as long as it likes. Gives what was so
    /// before, for [`end`]. The state lives, since it is about to run, and no other thread
    /// interrupts it.
    pub(crate) fn begin(&self, until: Option<Until>) -> Option<Until> {
        self.put(until.as_ref().map(|_| count as ffi::lua_InterruptFunction));
        UNTIL.with(|now| now.replace(until))
    }

    /// Counts no more: another thread interrupts from now on. The state lives.
    pub(crate) fn leave(&self) {
        self.put(None);
    }

    fn put(&self, interrupt: Option<ffi::lua_InterruptFunction>) {
        // SAFETY: the state lives and only this thread writes here, as both callers say.
        unsafe { self.0.write(interrupt) }
    }
}

/// What ran has ended.
pub(crate) fn end(before: Option<Until>) {
    UNTIL.with(|now| now.replace(before));
}

unsafe extern "C-unwind" fn count(_: *mut ffi::lua_State, gc: c_int) {
    if gc >= 0 {
        return;
    }
    let left = LEFT.get();
    if left > 1 {
        LEFT.set(left - 1);
        return;
    }
    LEFT.set(TURNS);
    UNTIL.with_borrow(|until| {
        if let Some(until) = until {
            if (until.clock)() >= until.time {
                // `mlua`'s takes this one's place, and runs at the next turn.
                until.stop.arm();
            }
        }
    });
}
