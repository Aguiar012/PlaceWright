//! What the player asks of the system for its threads: to be run as those of a program
//! whose every frame is waited for.
//!
//! Left to itself, Windows takes a program it does not know to be one for a lesser one:
//! on a machine whose cores are not all alike it may put the frames on a slow core, and
//! another program's work, or the player's own on its other threads, may hold a frame up
//! for a whole turn of the scheduler, some 20 milliseconds.

/// Asks that the whole program is run at full speed, on whichever cores that takes, and
/// that the thread this is called on, which works out the frames, goes before the others.
/// A system that refuses runs the game all the same.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn ask() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, ProcessPowerThrottling, SetProcessInformation,
        SetThreadPriority, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        THREAD_PRIORITY_ABOVE_NORMAL,
    };
    // Its speed is the program's to say, and it says that it is not to be held back.
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: both handles stand for the caller's own process and thread and need no
    // closing, and the one struct is read for its own length.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        );
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

/// Elsewhere the system is not asked.
#[cfg(not(windows))]
pub fn ask() {}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    #[allow(unsafe_code)]
    fn the_thread_that_asks_goes_before_the_others() {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        super::ask();
        // SAFETY: the handle stands for this thread.
        let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
        assert_eq!(priority, THREAD_PRIORITY_ABOVE_NORMAL);
    }
}
