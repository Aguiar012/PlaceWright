//! The log's files: one a day, by UTC, named for it as `2027-01-31.log`. A day of more than
//! a part's bytes goes on in `2027-01-31.2.log`. Files are dropped whole, the oldest first,
//! by their age and by the bytes of all.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use placewright_native::files::{make_folder, write_secret};

use super::line::{day_of, day_text, read_day};

/// The days kept, today's among them.
const DAYS: i64 = 14;
/// The most bytes of all files.
const MOST: u64 = 500 * 1024 * 1024;
/// The most bytes of one.
const PART: u64 = 32 * 1024 * 1024;

/// A file's name, which sorts as its lines were written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Name {
    /// Days since 1970.
    pub day: i64,
    pub part: u32,
}

impl Name {
    fn file(self) -> String {
        let day = day_text(self.day);
        match self.part {
            1 => format!("{day}.log"),
            part => format!("{day}.{part}.log"),
        }
    }

    /// Reads the name of a file of the log's own, and of no other.
    fn of(file: &str) -> Option<Name> {
        let bare = file.strip_suffix(".log")?;
        let (day, part) = match bare.split_once('.') {
            Some((day, part)) => (day, part.parse().ok()?),
            None => (bare, 1),
        };
        let name = Name {
            day: read_day(day)?,
            part,
        };
        (name.file() == file).then_some(name)
    }

    pub fn path(self, folder: &Path) -> PathBuf {
        folder.join(self.file())
    }
}

/// The files of a folder and the bytes of each, the oldest first.
pub(super) fn list(folder: &Path) -> io::Result<Vec<(Name, u64)>> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry?;
        if let Some(name) = entry.file_name().to_str().and_then(Name::of) {
            // Asked of the file: what the folder says of one being written may be old.
            files.push((name, std::fs::metadata(entry.path())?.len()));
        }
    }
    files.sort_unstable();
    Ok(files)
}

/// What is kept, and how much of it.
#[derive(Clone, Copy)]
struct Limits {
    most: u64,
    part: u64,
}

/// The files, and the one that is written now.
pub(super) struct Files {
    folder: PathBuf,
    limits: Limits,
    /// The oldest first.
    all: Vec<(Name, u64)>,
    now: Option<(Name, File)>,
}

impl Files {
    /// The files in `held`, which are opened in `folder` if they are not yet.
    pub fn opened<'a>(held: &'a mut Option<Files>, folder: &Path) -> io::Result<&'a mut Files> {
        let files = match held.take() {
            Some(files) => files,
            None => Files::open(
                folder,
                Limits {
                    most: MOST,
                    part: PART,
                },
            )?,
        };
        Ok(held.insert(files))
    }

    fn open(folder: &Path, limits: Limits) -> io::Result<Files> {
        make_folder(folder).map_err(io::Error::other)?;
        Ok(Files {
            folder: folder.to_path_buf(),
            limits,
            all: list(folder)?,
            now: None,
        })
    }

    /// Writes whole lines, at a time in milliseconds since 1970.
    pub fn write(&mut self, now_ms: i64, lines: &[u8]) -> io::Result<()> {
        // A clock that is put back goes on in the newest file, so that lines stay in the
        // order they were written.
        let newest = self.all.last().map(|(name, _)| name.day);
        let day = newest.map_or(day_of(now_ms), |newest| newest.max(day_of(now_ms)));
        let bytes = lines.len() as u64;
        let name = match self.all.last() {
            Some((name, size)) if name.day == day => match size + bytes > self.limits.part {
                true if *size > 0 => Name {
                    day,
                    part: name.part + 1,
                },
                _ => *name,
            },
            _ => Name { day, part: 1 },
        };
        self.drop_old(name, bytes)?;
        let mut file = match self.now.take() {
            Some((open, file)) if open == name => file,
            _ => self.start(name)?,
        };
        // After a write that failed the file is opened anew.
        file.write_all(lines)?;
        self.now = Some((name, file));
        if let Some((_, size)) = self.all.last_mut() {
            *size += bytes;
        }
        Ok(())
    }

    /// Opens a file to write at its end, making it if it is not there.
    fn start(&mut self, name: Name) -> io::Result<File> {
        let path = name.path(&self.folder);
        make_folder(&self.folder).map_err(io::Error::other)?;
        // For its owner alone, as players are in it.
        match write_secret(&path, b"") {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        let mut file = OpenOptions::new().read(true).append(true).open(&path)?;
        let mut size = file.metadata()?.len();
        if size > 0 {
            // A program that was killed may have left half a line.
            let mut last = [0];
            file.seek(SeekFrom::End(-1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
                size += 1;
            }
        }
        self.all.retain(|(other, _)| *other != name);
        self.all.push((name, size));
        Ok(file)
    }

    /// Drops what is too old, and what is too much with so many bytes more, but never the
    /// file that is written now.
    fn drop_old(&mut self, now: Name, more: u64) -> io::Result<()> {
        loop {
            let total: u64 = self.all.iter().map(|(_, size)| size).sum();
            let Some(&(oldest, _)) = self.all.first().filter(|(name, _)| *name != now) else {
                return Ok(());
            };
            if oldest.day > now.day - DAYS && total + more <= self.limits.most {
                return Ok(());
            }
            if self.now.as_ref().is_some_and(|(open, _)| *open == oldest) {
                self.now = None;
            }
            match std::fs::remove_file(oldest.path(&self.folder)) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            self.all.remove(0);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const DAY: i64 = 24 * 60 * 60 * 1000;

    /// An empty folder of a test's own.
    pub fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("placewright-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    pub fn open(folder: &Path, most: u64, part: u64) -> Files {
        Files::open(folder, Limits { most, part }).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let all = list(folder).unwrap();
        all.iter().map(|(name, _)| name.file()).collect()
    }

    #[test]
    fn there_is_a_file_a_day_and_14_of_them() {
        let folder = folder("days");
        let mut files = open(&folder, 1_000, 1_000);
        std::fs::write(folder.join("notes.log"), "the host's own").unwrap();
        for day in 0..20 {
            files.write(day * DAY, b"a\n").unwrap();
            files.write(day * DAY + DAY - 1, b"b\n").unwrap();
        }
        let kept = names(&folder);
        assert_eq!(kept.len(), 14);
        assert_eq!(
            (kept[0].as_str(), kept[13].as_str()),
            ("1970-01-07.log", "1970-01-20.log")
        );
        let text = std::fs::read_to_string(folder.join("1970-01-20.log")).unwrap();
        assert_eq!(text, "a\nb\n");
        // A clock put back goes on where it was.
        files.write(3 * DAY, b"c\n").unwrap();
        assert_eq!(names(&folder), kept);
        // One that was not started for a month drops them as it is.
        drop(files);
        open(&folder, 1_000, 1_000).write(50 * DAY, b"d\n").unwrap();
        assert_eq!(names(&folder), ["1970-02-20.log"]);
        assert!(folder.join("notes.log").exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_day_that_is_too_much_drops_the_oldest_first() {
        let folder = folder("bytes");
        let mut files = open(&folder, 100, 30);
        let line = b"0123456789\n";
        files.write(0, line).unwrap();
        for _ in 0..40 {
            files.write(DAY, line).unwrap();
            let all = list(&folder).unwrap();
            assert!(all.iter().map(|(_, size)| size).sum::<u64>() <= 100);
            assert!(all.iter().all(|(_, size)| *size <= 30));
        }
        let kept = names(&folder);
        assert_eq!(kept.last().unwrap(), "1970-01-02.20.log");
        assert!(!kept.contains(&"1970-01-01.log".to_owned()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn half_a_line_left_by_a_program_that_was_killed_is_ended() {
        let folder = folder("half");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("1970-01-01.log"), "a\nhal").unwrap();
        open(&folder, 100, 100).write(0, b"b\n").unwrap();
        let text = std::fs::read_to_string(folder.join("1970-01-01.log")).unwrap();
        assert_eq!(text, "a\nhal\nb\n");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
