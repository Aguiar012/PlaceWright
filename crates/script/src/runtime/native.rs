//! Which functions of scripts run so much that they are worth making into the processor's
//! own code, and the making of it.
//!
//! Making all of a game's code so takes seconds, most of them for what runs once. So
//! every script begins in Luau's interpreter. Every so often the function that is
//! running is counted, when the [watchdog](super::watchdog) looks, and one counted often
//! enough is made, with those inside it, before a later step, as many before one step as
//! there is a moment for. Calls after
//! that run the new code; a call that is under way goes on as it was. A browser has no
//! way to make code, and there all is interpreted.
//!
//! Luau's compiler of such code is a foreign function that `mlua` gives no way to call for a function
//! already loaded, and calling one is `unsafe`, which the workspace denies; it is allowed
//! in this module and in [`direct`](crate::direct).
#![cfg_attr(not(target_arch = "wasm32"), allow(unsafe_code))]

#[cfg(target_arch = "wasm32")]
pub(super) use interpreted::Hot;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use made::Hot;

#[cfg(target_arch = "wasm32")]
mod interpreted {
    #[derive(Default)]
    pub(in crate::runtime) struct Hot;

    impl Hot {
        pub(in crate::runtime) fn count(&self, _: &mlua::Lua) {}

        pub(in crate::runtime) fn make(&self, _: &mlua::Lua, _: impl Fn() -> Option<f64>) {}
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod made {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::hash::{Hash, Hasher};

    use mlua::{ffi, Function, Lua};
    use rustc_hash::{FxHashMap, FxHasher};

    /// How often a function is counted before it is made. A function seen twice has most
    /// often run for some milliseconds, and takes less than one to make.
    const ENOUGH: u32 = 2;

    /// For how many seconds of one step another function is begun on.
    const MOMENT: f64 = 0.001;

    #[derive(Default)]
    pub(in crate::runtime) struct Hot {
        /// How often each function was counted, by a key of its script and its line.
        counts: RefCell<FxHashMap<u64, u32>>,
        /// Those counted enough, still to be made.
        due: RefCell<VecDeque<Function>>,
    }

    impl Hot {
        /// Counts the function that is running.
        pub(in crate::runtime) fn count(&self, lua: &Lua) {
            lua.inspect_stack(0, |debug| {
                let source = debug.source();
                // The body of a script runs once.
                if source.what != "Lua" {
                    return;
                }
                let mut hasher = FxHasher::default();
                (&source.source, source.line_defined).hash(&mut hasher);
                let mut counts = self.counts.borrow_mut();
                let count = counts.entry(hasher.finish()).or_default();
                *count = count.saturating_add(1);
                if *count == ENOUGH {
                    self.due.borrow_mut().push_back(debug.function());
                }
            });
        }

        /// Makes the functions that were counted enough, for a moment of the clock `now`,
        /// or one of them where there is no clock. No script may be running.
        pub(in crate::runtime) fn make(&self, lua: &Lua, now: impl Fn() -> Option<f64>) {
            if self.due.borrow().is_empty() {
                return;
            }
            let began = now();
            while let Some(function) = self.next() {
                Self::make_one(lua, function);
                let spent = began.zip(now()).map(|(began, now)| now - began);
                if spent.is_none_or(|spent| spent >= MOMENT) {
                    break;
                }
            }
        }

        fn next(&self) -> Option<Function> {
            self.due.borrow_mut().pop_front()
        }

        fn make_one(lua: &Lua, function: Function) {
            // SAFETY: the compiler is given the function at the top of the stack, which
            // `exec_raw` put there and takes away again, of a state for which `mlua` has
            // made what the compiler keeps, as it does wherever the compiler is supported.
            // It raises no Lua error and keeps no hold of the state.
            let made: mlua::Result<()> = unsafe {
                lua.exec_raw(function, |state| {
                    if ffi::luau_codegen_supported() != 0 {
                        ffi::luau_codegen_compile(state, -1);
                    }
                    ffi::lua_pop(state, 1);
                })
            };
            debug_assert!(made.is_ok());
        }
    }
}
