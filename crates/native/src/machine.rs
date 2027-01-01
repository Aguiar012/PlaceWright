//! How busy this machine is: its processors, memory, network and disk, and the memory this
//! process holds.
//!
//! [`watch`] looks every two seconds on a thread of its own, so whoever asks never waits:
//! a look may take a while, as at a disk on the network. Windows and Linux are looked at;
//! elsewhere there is nothing to tell.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use placewright_roles::MachineLoad;

/// How often the machine is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Counters that only go up, as the system keeps them: what was used between two looks is
/// their difference.
#[derive(Clone, Copy, Debug, Default)]
struct Counters {
    /// Time the processors were busy, and time there was, in the system's own unit.
    busy: u64,
    time: u64,
    /// Bytes over the network, the loopback left out.
    received: u64,
    sent: u64,
}

/// Bytes in use, and bytes there are.
type Used = (u64, u64);

/// What was last seen of the machine. The watch ends when this is dropped.
#[derive(Clone, Default)]
pub struct Watched(Arc<Mutex<Option<MachineLoad>>>);

impl Watched {
    /// The last look, which is none until two seconds after the watch began.
    pub fn last(&self) -> Option<MachineLoad> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Watches this machine, and the disk that `folder` is on.
pub fn watch(folder: &Path) -> Watched {
    let watched = Watched::default();
    let to = Arc::downgrade(&watched.0);
    let folder = PathBuf::from(folder);
    let watching = std::thread::Builder::new()
        .name("machine".to_owned())
        .spawn(move || {
            let mut before = (system::counters(), Instant::now());
            loop {
                std::thread::sleep(LOOK_EVERY);
                let now = (system::counters(), Instant::now());
                let load = between(
                    &before.0,
                    &now.0,
                    (now.1 - before.1).as_secs_f64(),
                    system::memory().unwrap_or_default(),
                    system::disk(&folder).unwrap_or_default(),
                );
                before = now;
                let Some(to) = to.upgrade() else {
                    return;
                };
                *to.lock().unwrap_or_else(PoisonError::into_inner) = load;
            }
        });
    if let Err(error) = watching {
        eprintln!("warning: this machine's load is not watched: {error}");
    }
    watched
}

/// How busy the machine was between two looks. A counter that went back, as a network
/// card's does when it is taken out, counts as nothing.
fn between(
    before: &Option<Counters>,
    now: &Option<Counters>,
    seconds: f64,
    memory: Used,
    disk: Used,
) -> Option<MachineLoad> {
    let (before, now) = (before.as_ref()?, now.as_ref()?);
    let busy = now.busy.saturating_sub(before.busy) as f64;
    let time = now.time.saturating_sub(before.time) as f64;
    let rate = |before: u64, now: u64| (now.saturating_sub(before) as f64 / seconds) as u64;
    Some(MachineLoad {
        processor: if time > 0.0 {
            (busy / time).clamp(0.0, 1.0) as f32
        } else {
            0.0
        },
        memory_used: memory.0,
        memory_total: memory.1,
        received_per_second: rate(before.received, now.received),
        sent_per_second: rate(before.sent, now.sent),
        disk_used: disk.0,
        disk_total: disk.1,
    })
}

/// The bytes of memory this process holds, or 0 where that cannot be told.
pub fn own_memory() -> u64 {
    system::own_memory().unwrap_or(0)
}

/// The share of the machine's processors that this process has used, between one look and
/// the next.
pub struct OwnProcessor {
    used: Duration,
    at: Instant,
    processors: f64,
}

impl OwnProcessor {
    pub fn watch() -> OwnProcessor {
        OwnProcessor {
            used: system::own_time().unwrap_or_default(),
            at: Instant::now(),
            processors: std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64),
        }
    }

    /// The share used since the last look, from 0 to 1: 0 where that cannot be told.
    pub fn look(&mut self) -> f32 {
        let (used, at) = (system::own_time().unwrap_or_default(), Instant::now());
        let worked = used.saturating_sub(self.used).as_secs_f64();
        let passed = (at - self.at).as_secs_f64() * self.processors;
        (self.used, self.at) = (used, at);
        if passed <= 0.0 {
            return 0.0;
        }
        (worked / passed).clamp(0.0, 1.0) as f32
    }
}

/// What Linux says in the files under `/proc`, read as text.
#[cfg(any(target_os = "linux", test))]
mod proc {
    use super::{Counters, Used};

    /// The processors' line of `/proc/stat`: busy and all time. Waiting for a disk is not
    /// busy, and a guest's time is in the user's already.
    pub fn processors(stat: &str) -> Option<(u64, u64)> {
        let line = stat.lines().find_map(|line| line.strip_prefix("cpu "))?;
        let times: Vec<u64> = line
            .split_whitespace()
            .map_while(|n| n.parse().ok())
            .collect();
        let time: u64 = times.iter().take(8).sum();
        let idle = times.get(3)? + times.get(4).unwrap_or(&0);
        Some((time.saturating_sub(idle), time))
    }

    /// The bytes received and sent of `/proc/net/dev`, the loopback left out.
    pub fn network(dev: &str) -> (u64, u64) {
        let cards = dev.lines().filter_map(|line| line.split_once(':'));
        let cards = cards.filter(|(name, _)| name.trim() != "lo");
        let counts = cards.filter_map(|(_, counts)| {
            let mut counts = counts.split_whitespace().map(str::parse::<u64>);
            Some((counts.next()?.ok()?, counts.nth(7)?.ok()?))
        });
        counts.fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1))
    }

    /// The bytes of a line such as `MemTotal:  16 kB`.
    pub fn field(text: &str, name: &str) -> Option<u64> {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        let count = line.strip_prefix(':')?.split_whitespace().next()?;
        Some(count.parse::<u64>().ok()? * 1024)
    }

    pub fn memory(info: &str) -> Option<Used> {
        let all = field(info, "MemTotal")?;
        let free = field(info, "MemAvailable")?;
        Some((all.saturating_sub(free), all))
    }

    pub fn counters(stat: &str, dev: &str) -> Option<Counters> {
        let (busy, time) = processors(stat)?;
        let (received, sent) = network(dev);
        Some(Counters {
            busy,
            time,
            received,
            sent,
        })
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs::read_to_string;
    use std::path::Path;
    use std::time::Duration;

    use super::{proc, Counters, Used};

    pub fn counters() -> Option<Counters> {
        let dev = read_to_string("/proc/net/dev").unwrap_or_default();
        proc::counters(&read_to_string("/proc/stat").ok()?, &dev)
    }

    pub fn memory() -> Option<Used> {
        proc::memory(&read_to_string("/proc/meminfo").ok()?)
    }

    pub fn own_memory() -> Option<u64> {
        proc::field(&read_to_string("/proc/self/status").ok()?, "VmRSS")
    }

    pub fn own_time() -> Option<Duration> {
        let used = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
        used.try_into().ok()
    }

    pub fn disk(folder: &Path) -> Option<Used> {
        let disk = rustix::fs::statvfs(folder).ok()?;
        let all = disk.f_blocks * disk.f_frsize;
        Some((all.saturating_sub(disk.f_bfree * disk.f_frsize), all))
    }
}

/// Windows is asked through `windows-sys`. Calling a foreign function is `unsafe`, which
/// the workspace denies; it is allowed in this module alone, and each block says why it is
/// sound.
#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{FILETIME, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, GetSystemTimes,
    };

    use super::{Counters, Used};

    fn count(time: FILETIME) -> u64 {
        u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
    }

    pub fn counters() -> Option<Counters> {
        let none = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut idle, mut kernel, mut user) = (none, none, none);
        // SAFETY: each pointer is to a `FILETIME` of this function's own, which the call
        // writes and does not keep.
        let told = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if told == 0 {
            return None;
        }
        // The kernel's time has the idle time in it.
        let time = count(kernel) + count(user);
        let (received, sent) = network().unwrap_or_default();
        Some(Counters {
            busy: time.saturating_sub(count(idle)),
            time,
            received,
            sent,
        })
    }

    /// Whether a row of the table is a card: each is listed again for every filter that
    /// looks at its traffic, and other rows are the loopback and tunnels, whose bytes go
    /// over a card too.
    fn is_card(row: &MIB_IF_ROW2) -> bool {
        const HARDWARE: u8 = 1;
        row.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0
    }

    fn network() -> Option<(u64, u64)> {
        let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
        // SAFETY: the call writes a pointer to a table it has allocated, which is freed
        // below and nowhere else.
        if unsafe { GetIfTable2(&mut table) } != NO_ERROR || table.is_null() {
            return None;
        }
        // SAFETY: the table holds `NumEntries` rows from `Table` on, and is only read here,
        // before it is freed.
        let all = unsafe {
            let first = ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>();
            let rows = std::slice::from_raw_parts(first, (*table).NumEntries as usize);
            let cards = rows.iter().filter(|row| is_card(row));
            cards.fold((0, 0), |(received, sent), row| {
                (received + row.InOctets, sent + row.OutOctets)
            })
        };
        // SAFETY: `table` is what `GetIfTable2` gave, freed once and not used after.
        unsafe { FreeMibTable(table.cast()) };
        Some(all)
    }

    pub fn memory() -> Option<Used> {
        // SAFETY: a structure of numbers alone, for which zeros are a value.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: the pointer is to a structure of this function's own, whose length is in
        // it as the call wants.
        let told = unsafe { GlobalMemoryStatusEx(&mut status) };
        let all = status.ullTotalPhys;
        (told != 0).then(|| (all.saturating_sub(status.ullAvailPhys), all))
    }

    pub fn own_memory() -> Option<u64> {
        // SAFETY: a structure of numbers alone, for which zeros are a value.
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: the handle is this process's own, which needs no closing, and the pointer
        // is to a structure of this function's own of the size given.
        let told = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        (told != 0).then_some(counters.WorkingSetSize as u64)
    }

    pub fn own_time() -> Option<Duration> {
        let none = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut made, mut ended, mut kernel, mut user) = (none, none, none, none);
        // SAFETY: the handle is this process's own, which needs no closing, and each
        // pointer is to a `FILETIME` of this function's own.
        let told = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut made,
                &mut ended,
                &mut kernel,
                &mut user,
            )
        };
        // In units of 100 nanoseconds.
        (told != 0).then(|| Duration::from_nanos((count(kernel) + count(user)) * 100))
    }

    pub fn disk(folder: &Path) -> Option<Used> {
        let name: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let (mut all, mut free) = (0, 0);
        // SAFETY: the name ends with a zero and outlives the call, and the numbers written
        // to are this function's own; the pointer that is null may be.
        let told =
            unsafe { GetDiskFreeSpaceExW(name.as_ptr(), ptr::null_mut(), &mut all, &mut free) };
        (told != 0).then(|| (all.saturating_sub(free), all))
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    use std::path::Path;
    use std::time::Duration;

    use super::{Counters, Used};

    pub fn own_time() -> Option<Duration> {
        None
    }
    pub fn counters() -> Option<Counters> {
        None
    }
    pub fn memory() -> Option<Used> {
        None
    }
    pub fn own_memory() -> Option<u64> {
        None
    }
    pub fn disk(_: &Path) -> Option<Used> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_is_seen() {
        if cfg!(not(any(windows, target_os = "linux"))) {
            return;
        }
        let watched = watch(Path::new("."));
        let started = Instant::now();
        let load = loop {
            if let Some(load) = watched.last() {
                break load;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "no look");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!((0.0..=1.0).contains(&load.processor), "{load:?}");
        assert!(load.memory_used > 0 && load.memory_used < load.memory_total);
        assert!(load.disk_used > 0 && load.disk_used <= load.disk_total);
        let mut processor = OwnProcessor::watch();
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(100) {
            std::hint::spin_loop();
        }
        let share = processor.look();
        assert!(share > 0.0 && share <= 1.0, "{share}");
        let own = own_memory();
        assert!(own > 100_000 && own < load.memory_total, "{own}");
    }

    #[test]
    fn what_linux_says_is_read() {
        let stat = "cpu  100 5 45 800 50 0 0 0 7 0\ncpu0 1 1 1 1\n";
        assert_eq!(proc::processors(stat), Some((150, 1000)));
        let dev = "Inter-|   Receive  |  Transmit\n face |bytes packets errs|bytes\n\
                   \x20   lo: 900 1 0 0 0 0 0 0 900 1 0 0 0 0 0 0\n\
                   \x20 eth0: 1000 1 0 0 0 0 0 0 2000 1 0 0 0 0 0 0\n\
                   wlan0:5 1 0 0 0 0 0 0 6 1 0 0 0 0 0 0\n";
        assert_eq!(proc::network(dev), (1005, 2006));
        let info = "MemTotal:       16 kB\nMemFree:  1 kB\nMemAvailable:    6 kB\n";
        assert_eq!(proc::memory(info), Some((10 * 1024, 16 * 1024)));
        assert!(proc::counters("", "").is_none());

        let at = |busy, time, received| {
            Some(Counters {
                busy,
                time,
                received,
                sent: 0,
            })
        };
        let load = between(&at(10, 100, 50), &at(40, 200, 250), 2.0, (1, 2), (3, 4)).unwrap();
        assert!((load.processor - 0.3).abs() < 1e-6);
        assert_eq!(load.received_per_second, 100);
        assert_eq!((load.memory_used, load.disk_total), (1, 4));
        // A card that was taken out counts as nothing.
        let load = between(&at(0, 0, 50), &at(0, 0, 0), 2.0, (1, 2), (3, 4)).unwrap();
        assert_eq!((load.processor, load.received_per_second), (0.0, 0));
    }
}
