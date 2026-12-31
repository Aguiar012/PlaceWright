//! The run's log: a file in the game's save folder that says how the run went, so that what
//! ended a game nobody was watching can be read afterwards.
//!
//! It holds what the program, the graphics and the game were, a line each minute of play,
//! and every panic, on whichever thread, with its backtrace. A game opened from its icon on
//! Windows has no console, and all it would have printed there goes into the file too, the
//! game's own scripts' words among it. The logs of the last few runs are kept beside it. It
//! is never sent anywhere.
//!
//! Handing the system a file for the program's output, and being told of a crash that is no
//! panic, are calls of its own, `unsafe` as any foreign function is, which the workspace
//! denies; it is allowed in this module alone.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The run's log, in the save folder.
const NAME: &str = "log.txt";
/// How many logs of earlier runs are kept: `log-1.txt` is the last one's.
const KEPT: usize = 4;
/// How large a log may grow, in bytes, before what it holds is dropped: a script may print
/// every frame. **Proposed.**
const MOST: u64 = 8 * 1024 * 1024;
/// How often a game that goes on says so.
const EVERY: Duration = Duration::from_secs(60);

static LOG: Mutex<Log> = Mutex::new(Log::new());

fn log() -> MutexGuard<'static, Log> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A log, before its file is known and after.
struct Log {
    file: Option<File>,
    path: PathBuf,
    /// What was said before there was a file, and what each file begins with.
    head: String,
    /// Whether what the program prints goes into the file by itself.
    takes_output: bool,
    /// What must not be written, as the code that friends join with.
    secrets: Vec<String>,
    began: Option<Instant>,
    /// What the first panic said.
    panicked: Option<String>,
    /// The game's name, once its world has been shown.
    played: Option<String>,
    told: Option<Instant>,
}

impl Log {
    const fn new() -> Log {
        Log {
            file: None,
            path: PathBuf::new(),
            head: String::new(),
            takes_output: false,
            secrets: Vec::new(),
            began: None,
            panicked: None,
            played: None,
            told: None,
        }
    }

    /// Goes on in a file in `folder`, moving those of earlier runs one place back.
    fn open(&mut self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let path = folder.join(NAME);
        let kept = |n: usize| folder.join(format!("log-{n}.txt"));
        if path.exists() {
            for n in (1..KEPT).rev() {
                // Those there are.
                let _ = std::fs::rename(kept(n), kept(n + 1));
            }
            // One another run still writes to stays that run's, where the system lets it be
            // moved, and is else written to by both.
            let _ = std::fs::rename(&path, kept(1));
        }
        // To append is to write whole lines whoever else writes.
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(self.head.as_bytes())?;
        self.path = path;
        self.file = Some(file);
        Ok(())
    }

    /// Writes a line with how long the run has gone on.
    fn line(&mut self, words: &str) {
        let after = self.began.get_or_insert_with(Instant::now).elapsed();
        let mut line = format!("[{:9.3}] {words}\n", after.as_secs_f64());
        for secret in &self.secrets {
            line = line.replace(secret.as_str(), "(left out)");
        }
        match &mut self.file {
            // A disk that is full must not end the game.
            Some(file) => drop(file.write_all(line.as_bytes())),
            None => self.head.push_str(&line),
        }
    }

    /// Drops what the file holds once it is too large.
    fn trim(&mut self, most: u64) {
        let Some(file) = &mut self.file else { return };
        if !file.metadata().is_ok_and(|held| held.len() > most) {
            return;
        }
        // One that may only be added to may not be emptied, on Windows.
        let whole = OpenOptions::new().write(true).open(&self.path);
        if whole.and_then(|whole| whole.set_len(0)).is_ok() {
            let _ = file.write_all(self.head.as_bytes());
            self.line("the log grew too large, and what it held until here was dropped");
        }
    }
}

/// Starts the log, and has every panic from here on written to it.
pub fn start() {
    let now = time::OffsetDateTime::now_utc();
    log().line(&format!(
        "PlaceWright {} on {}, {} {:02}:{:02}:{:02} UTC",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        now.date(),
        now.hour(),
        now.minute(),
        now.second(),
    ));
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        // One while the log is written to is printed alone: waiting would be for ever.
        if let Ok(mut log) = LOG.try_lock() {
            log.panic(panic);
            if log.takes_output {
                return;
            }
        }
        usual(panic);
    }));
    let _ = log::set_logger(&Libraries).map(|()| log::set_max_level(log::LevelFilter::Warn));
    crashes::watch();
}

impl Log {
    fn panic(&mut self, panic: &PanicHookInfo<'_>) {
        let thread = std::thread::current();
        let said = panic.payload_as_str().unwrap_or("nothing");
        self.panicked.get_or_insert_with(|| said.to_owned());
        let at = panic.location().map(ToString::to_string);
        self.line(&format!(
            "PANIC on the thread `{}` at {}: {said}\n{}",
            thread.name().unwrap_or("without a name"),
            at.unwrap_or_default(),
            trace(),
        ));
    }
}

/// Where the program is, with the addresses: a release has no names in it, and what each is
/// follows from how far it is from `start`, in a build of the same version that has them.
fn trace() -> String {
    let trace = std::backtrace::Backtrace::force_capture();
    format!("`start` is at {:?}\n{trace:#}", start as fn() as *const ())
}

/// Goes on in the save folder's file. What cannot be written there is said and no more.
pub fn open(folder: &Path) {
    let mut log = log();
    if let Err(error) = log.open(folder) {
        let folder = folder.display();
        eprintln!("placewright-player: no log can be kept in `{folder}`: {error}");
        return;
    }
    if let Some(file) = &log.file {
        log.takes_output = output::to(file);
    }
}

/// Prints words and writes them to the log.
pub fn say(words: &str) {
    let mut log = log();
    if !log.takes_output {
        eprintln!("placewright-player: {words}");
    }
    log.line(words);
}

/// Writes words to the log alone.
pub fn note(words: &str) {
    log().line(words);
}

/// Keeps a word out of the log.
pub fn hide(secret: &str) {
    log().secrets.push(secret.to_owned());
}

/// The game's world is shown: what goes wrong from here on stops a game.
pub fn playing(name: &str) {
    let mut log = log();
    log.line("showed the world");
    log.told = Some(Instant::now());
    log.played = Some(name.to_owned());
}

/// Whether a game that is played should [`note`] how it goes, as it should each minute.
pub fn due() -> bool {
    let mut log = log();
    let due = log.told.is_some_and(|told| told.elapsed() >= EVERY);
    if due {
        log.told = Some(Instant::now());
        log.trim(MOST);
    }
    due
}

/// The run goes on after a panic: it is not what ends it, should another.
pub fn went_on() {
    log().panicked = None;
}

/// What the first panic said, if there was one.
pub fn panicked() -> Option<String> {
    log().panicked.clone()
}

/// What a box that tells of `words` is headed, and what it says: where the log is too.
pub fn told(words: &str) -> (String, String) {
    let log = log();
    let head = match &log.played {
        Some(name) => format!("{name} has stopped"),
        None => "The game cannot start".to_owned(),
    };
    let text = match &log.file {
        Some(_) => format!("{words}\n\nWhat happened is in:\n{}", log.path.display()),
        None => words.to_owned(),
    };
    (head, text)
}

/// What the libraries warn of, the graphics' of why a device was lost among it.
struct Libraries;

impl log::Log for Libraries {
    fn enabled(&self, about: &log::Metadata<'_>) -> bool {
        about.level() <= log::Level::Warn
    }

    fn log(&self, said: &log::Record<'_>) {
        if self.enabled(said.metadata()) {
            // One that warns each frame is still held to the log's size.
            if let Ok(mut log) = LOG.try_lock() {
                log.line(&format!(
                    "{} {}: {}",
                    said.level(),
                    said.target(),
                    said.args()
                ));
            }
        }
    }

    fn flush(&self) {}
}

#[cfg(windows)]
mod output {
    use std::fs::File;
    use std::os::windows::io::IntoRawHandle;

    use windows_sys::Win32::System::Console::{
        GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };

    /// Has what the program prints go to `file` where it would go nowhere, and gives whether
    /// its errors now do.
    pub fn to(file: &File) -> bool {
        let mut errors = false;
        for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: it takes a plain value and only reads the process's handles.
            if !unsafe { GetStdHandle(which) }.is_null() {
                continue;
            }
            // Never closed, as the program prints until it ends.
            if let Ok(file) = file.try_clone() {
                // SAFETY: the handle is a file's, open for as long as the process lives.
                let set = unsafe { SetStdHandle(which, file.into_raw_handle()) };
                errors |= which == STD_ERROR_HANDLE && set != 0;
            }
        }
        errors
    }
}

#[cfg(not(windows))]
mod output {
    /// Elsewhere a program always has the output it was started with.
    pub fn to(_: &std::fs::File) -> bool {
        false
    }
}

/// Crashes that are no panic: a fault in a driver, or in what is not written in Rust.
#[cfg(windows)]
mod crashes {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SetUnhandledExceptionFilter, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };

    pub fn watch() {
        // SAFETY: the function given lives as long as the program.
        unsafe {
            SetUnhandledExceptionFilter(Some(crashed));
        }
    }

    /// Writes what the system says of a crash, and leaves the crash to go on as it would.
    unsafe extern "system" fn crashed(about: *const EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system gives a record that is valid for the call.
        let record = unsafe {
            about
                .as_ref()
                .and_then(|about| about.ExceptionRecord.as_ref())
        };
        if let (Some(record), Ok(mut log)) = (record, super::LOG.try_lock()) {
            let (code, at) = (record.ExceptionCode, record.ExceptionAddress);
            let thread = std::thread::current();
            let thread = thread.name().unwrap_or("without a name");
            log.line(&format!(
                "CRASH {code:#010x} at {at:?} on the thread `{thread}`\n{}",
                super::trace()
            ));
        }
        EXCEPTION_CONTINUE_SEARCH
    }
}

#[cfg(not(windows))]
mod crashes {
    /// Elsewhere the system says it itself.
    pub fn watch() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let group = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp");
        let folder = Path::new(group).join(format!("log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn a_log_holds_what_was_said_before_its_file_was_known_and_keeps_the_last_few() {
        let folder = folder("kept");
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
        for run in 0..7 {
            let mut log = Log::new();
            log.secrets.push("k3vq".to_owned());
            log.line(&format!("run {run}"));
            log.open(&folder).unwrap();
            log.line("friends join with k3vq");
        }
        let last = read(NAME);
        assert!(last.contains("run 6") && last.contains("friends join with (left out)"));
        assert!(read("log-1.txt").contains("run 5"));
        assert!(read("log-4.txt").contains("run 2"));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1 + KEPT);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_log_that_grows_too_large_begins_again() {
        let folder = folder("large");
        let mut log = Log::new();
        log.line("the head");
        log.open(&folder).unwrap();
        for _ in 0..100 {
            log.line("the same words again");
        }
        log.trim(1_000_000);
        let read = || std::fs::read_to_string(folder.join(NAME)).unwrap();
        assert!(read().contains("again"));
        log.trim(1000);
        log.line("after");
        let held = read();
        assert!(held.contains("the head") && held.contains("was dropped"));
        assert!(held.ends_with("after\n") && !held.contains("again"));
        drop(log);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
