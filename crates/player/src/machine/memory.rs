//! Whether the machine runs short of memory, and how much the game takes.

/// The machine is short of memory with less than this free, in bytes. **Proposed.**
const LEAST_FREE: u64 = 512 * 1024 * 1024;

/// Whether the machine runs short of memory, as far as the system says.
pub fn is_low() -> bool {
    free().is_some_and(|free| free < LEAST_FREE)
}

/// The bytes of the machine's memory nothing uses.
#[cfg(windows)]
#[allow(unsafe_code)]
fn free() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: it writes the one struct it is given, whose length is set.
    let read = unsafe { GlobalMemoryStatusEx(&mut status) };
    (read != 0).then_some(status.ullAvailPhys)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn free() -> Option<u64> {
    let all = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = all
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kilobytes: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// Elsewhere the system is not asked.
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
fn free() -> Option<u64> {
    None
}

/// The bytes of memory this program takes for itself.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn used() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut used = PROCESS_MEMORY_COUNTERS_EX {
        cb: size,
        ..Default::default()
    };
    let into = (&raw mut used).cast::<PROCESS_MEMORY_COUNTERS>();
    // SAFETY: it writes the one struct it is given, whose length is told; the handle is this
    // process's own and needs no closing.
    let read = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), into, size) };
    (read != 0).then_some(used.PrivateUsage as u64)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn used() -> Option<u64> {
    let all = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = all.lines().find_map(|line| line.strip_prefix("RssAnon:"))?;
    let kilobytes: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kilobytes * 1024)
}

/// Elsewhere the system is not asked.
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
pub fn used() -> Option<u64> {
    None
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    #[test]
    fn the_system_says_how_much_memory_is_free() {
        assert!(super::free().unwrap() > 0);
    }

    #[test]
    fn the_system_says_how_much_this_program_takes() {
        let held = std::hint::black_box(vec![1u8; 64 << 20]);
        let used = super::used().unwrap();
        assert!((held.len() as u64..1 << 40).contains(&used), "{used}");
    }
}
