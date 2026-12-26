//! Which functions of scripts run so much that they are worth making into the processor's
//! own code, and the making of it.
//!
//! Making all of a game's code so takes seconds, most of them for what runs once. So
//! every script begins in Luau's interpreter. Luau interrupts at each turn of a loop and
//! each call; at one interrupt in every so many the function that is running is counted, and one
//! counted often enough is made, with those inside it, before a later step. Calls after
//! that run the new code; a call that is under way goes on as it was. A browser has no
//! way to make code, and there all is interpreted.
//!
//! Luau's compiler of such code is a foreign function that `mlua` gives no way to call for a function
//! already loaded, and calling one is `unsafe`, which the workspace denies; it is allowed
//! in this module alone.
#![cfg_attr(not(target_arch = "wasm32"), allow(unsafe_code))]

#[cfg(target_arch = "wasm32")]
pub(super) use interpreted::Hot;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use made::Hot;

/// How many interrupts pass between two at which the function running is counted.
pub(super) const SAMPLE_INTERVAL: u32 = 64;

#[cfg(target_arch = "wasm32")]
mod interpreted {
    #[derive(Default)]
    pub(in crate::runtime) struct Hot;

    impl Hot {
        pub(in crate::runtime) fn count(&self, _: &mlua::Lua) {}

        pub(in crate::runtime) fn make(&self, _: &mlua::Lua) {}
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod made {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::hash::{Hash, Hasher};

    use mlua::{ffi, Function, Lua};
    use rustc_hash::{FxHashMap, FxHasher};

    /// How often a function is counted before it is made.
    const ENOUGH: u32 = 8;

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

        /// Makes one function that was counted enough, if there is one. No script may be
        /// running.
        pub(in crate::runtime) fn make(&self, lua: &Lua) {
            let Some(function) = self.due.borrow_mut().pop_front() else {
                return;
            };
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
