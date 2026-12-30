//! What Luau's C runtime needs from the module it is linked into, as the browser spike
//! found (`.claude/docs/spikes.md`, "Three rules for the client crate"):
//!
//! 1. One allocator: Rust allocates through the C runtime's `posix_memalign` and
//!    `free`, so both sides manage the same memory.
//! 2. The C runtime is initialised once, by [`initialise`]. Referring to
//!    `__wasm_call_ctors` here is also what stops the linker from wrapping every
//!    exported function in a constructor and destructor call.
//!
//! Calling a foreign function is `unsafe`, which the workspace denies; it is allowed in
//! this module alone, and each block says why it is sound.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Once;

extern "C" {
    fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> i32;
    fn malloc(size: usize) -> *mut c_void;
    fn free(pointer: *mut c_void);
    fn __wasm_call_ctors();
}

/// The bytes of a page of memory.
const PAGE: usize = 1 << 16;

/// How much memory is asked of the browser at once: an eighth of what there is, within
/// these. Each time costs as long as going over all the memory there is, some milliseconds
/// of a large game, however little is asked for; and the C runtime asks for no more than it
/// is short of.
const LEAST_GROWTH: usize = 1 << 20;
const MOST_GROWTH: usize = 64 << 20;

/// The memory there was, in pages, when some was last set aside.
static PAGES: AtomicUsize = AtomicUsize::new(0);

/// Sets memory aside for what comes next, if the C runtime has just had to ask for more.
fn set_aside() {
    let pages = core::arch::wasm32::memory_size::<0>();
    if pages == PAGES.load(Relaxed) {
        return;
    }
    let size = (pages * PAGE / 8).clamp(LEAST_GROWTH, MOST_GROWTH);
    // SAFETY: what `malloc` gives, null or not, `free` takes. The C runtime gives no memory
    // back to the browser, so it has this at hand from now on.
    //
    // Out of the compiler's sight, or it leaves out what is let go of unused.
    unsafe { free(std::hint::black_box(malloc(size))) };
    PAGES.store(core::arch::wasm32::memory_size::<0>(), Relaxed);
}

struct CAllocator;

// SAFETY: `posix_memalign` returns memory of at least `size` bytes aligned to `align`,
// or fails and is reported as null, which `GlobalAlloc` allows. `align` is raised to
// the pointer size, the least `posix_memalign` accepts; a layout's alignment is always
// a power of two. `free` takes exactly what `posix_memalign` gave.
unsafe impl GlobalAlloc for CAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut pointer = std::ptr::null_mut();
        let align = layout.align().max(std::mem::size_of::<usize>());
        // SAFETY: `pointer` is a valid place to write the result; see above.
        if unsafe { posix_memalign(&mut pointer, align, layout.size()) } != 0 {
            return std::ptr::null_mut();
        }
        set_aside();
        pointer.cast()
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _: Layout) {
        // SAFETY: `pointer` came from `alloc`, so from `posix_memalign`.
        unsafe { free(pointer.cast()) }
    }
}

#[global_allocator]
static ALLOCATOR: CAllocator = CAllocator;

/// Initialises the C runtime, the first time it is called. The page must have handed
/// the WASI functions the module's memory first.
pub fn initialise() {
    static ONCE: Once = Once::new();
    // SAFETY: the linker made `__wasm_call_ctors` to run the C runtime's constructors,
    // which must run once before any C code; `Once` sees that they do.
    ONCE.call_once(|| unsafe { __wasm_call_ctors() });
}
