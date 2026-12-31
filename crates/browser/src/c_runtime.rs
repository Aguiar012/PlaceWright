//! What Luau's C runtime needs from the module it is linked into, as the browser spike
//! found (`.claude/docs/spikes.md`, "Three rules for the client crate"):
//!
//! 1. One allocator: Rust allocates through the C runtime's own functions, so both
//!    sides manage the same memory.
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
    fn realloc(pointer: *mut c_void, size: usize) -> *mut c_void;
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

/// What the C runtime aligns all it gives to: the most any plain type of C needs.
/// `posix_memalign` cuts what it gives out of something larger, for a smaller alignment
/// than this too, which takes several times as long.
const PLAIN: usize = 16;

struct CAllocator;

// SAFETY: `malloc` and `posix_memalign` return memory of at least `size` bytes, or fail
// and are reported as null, which `GlobalAlloc` allows. The first aligns it to `PLAIN`;
// the second to `align`, which is above that and so above the pointer size, the least it
// accepts, and a layout's alignment is always a power of two. `free` and `realloc` take
// exactly what either gave.
unsafe impl GlobalAlloc for CAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = if layout.align() <= PLAIN {
            // SAFETY: see above.
            unsafe { malloc(layout.size()) }
        } else {
            let mut pointer = std::ptr::null_mut();
            // SAFETY: `pointer` is a valid place to write the result; see above.
            if unsafe { posix_memalign(&mut pointer, layout.align(), layout.size()) } != 0 {
                return std::ptr::null_mut();
            }
            pointer
        };
        set_aside();
        pointer.cast()
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _: Layout) {
        // SAFETY: `pointer` came from `alloc` or `realloc`, so from the C runtime.
        unsafe { free(pointer.cast()) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if layout.align() <= PLAIN {
            // SAFETY: `pointer` came from the C runtime, and what this gives is aligned as
            // what `malloc` does. If it fails, what there was stays.
            let pointer = unsafe { realloc(pointer.cast(), size) };
            set_aside();
            return pointer.cast();
        }
        // SAFETY: the caller sees to it that `size` is above zero and not too large.
        let new = unsafe { self.alloc(Layout::from_size_align_unchecked(size, layout.align())) };
        if !new.is_null() {
            // SAFETY: both are at least that long, and the new one is apart from the old,
            // which is let go of once.
            unsafe {
                std::ptr::copy_nonoverlapping(pointer, new, layout.size().min(size));
                self.dealloc(pointer, layout);
            }
        }
        new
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
