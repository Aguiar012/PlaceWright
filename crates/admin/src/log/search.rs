//! Finds lines in the log's files, from the newest back, so much of them at a time.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};

use super::files::{list, Name};
use super::line::{Level, Line, Writer};

/// The most bytes looked through at once, and the longest that may take. The page asks again
/// from where it came to.
const MOST: u64 = 64 * 1024 * 1024;
const LONGEST: Duration = Duration::from_millis(1_500);
/// The bytes read at a time: more than any line has.
const BLOCK: u64 = 256 * 1024;

/// A place between two lines of the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Cursor {
    file: Name,
    at: u64,
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.file.day, self.file.part, self.at)
    }
}

impl FromStr for Cursor {
    type Err = ();

    fn from_str(text: &str) -> Result<Cursor, ()> {
        let mut parts = text.splitn(3, '-');
        let mut part = || parts.next().ok_or(());
        let (day, number, at) = (part()?, part()?, part()?);
        Ok(Cursor {
            file: Name {
                day: day.parse().map_err(drop)?,
                part: number.parse().map_err(drop)?,
            },
            at: at.parse().map_err(drop)?,
        })
    }
}

/// What is looked for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Search {
    pub level: Option<Level>,
    pub writer: Option<Writer>,
    /// Only what scripts wrote.
    pub scripts: bool,
    /// Words that are all in the text, or in the script's name.
    pub words: String,
    /// Only what is before, and after.
    pub before: Option<Cursor>,
    pub after: Option<Cursor>,
    /// The most lines; 0 for the usual.
    pub most: usize,
}

/// The lines that were found.
#[derive(Debug, Default)]
pub(crate) struct Found {
    /// Each with the place it begins at, the newest first.
    pub lines: Vec<(Cursor, Line)>,
    /// Where the search came to, if there is more of the log before.
    pub older: Option<Cursor>,
    /// Where the log ended.
    pub end: Option<Cursor>,
}

const USUAL: usize = 100;

struct Wanted<'a> {
    search: &'a Search,
    words: Vec<String>,
}

impl Wanted<'_> {
    fn has(&self, line: &Line) -> bool {
        let search = self.search;
        if search.level.is_some_and(|level| line.level != level)
            || search
                .writer
                .as_ref()
                .is_some_and(|writer| line.writer != *writer)
            || search.scripts && line.script.is_none()
        {
            return false;
        }
        if self.words.is_empty() {
            return true;
        }
        let text = line.text.to_lowercase();
        let script = line.script.as_deref().unwrap_or_default().to_lowercase();
        let has = |word: &String| text.contains(word) || script.contains(word);
        self.words.iter().all(has)
    }
}

/// Searches the files of a folder. It reads files, so it is no task for a thread that others
/// wait for.
pub(crate) fn search(folder: &Path, search: &Search) -> io::Result<Found> {
    let began = Instant::now();
    bounded(folder, search, MOST, |_| began.elapsed() >= LONGEST)
}

fn bounded(
    folder: &Path,
    search: &Search,
    most_bytes: u64,
    late: impl Fn(u64) -> bool,
) -> io::Result<Found> {
    let words = search.words.split_whitespace().map(str::to_lowercase);
    let wanted = Wanted {
        search,
        words: words.collect(),
    };
    let most = match search.most {
        0 => USUAL,
        most => most,
    };
    let mut found = Found::default();
    let mut read = 0;
    for (name, size) in list(folder)?.into_iter().rev() {
        if search.before.is_some_and(|before| before.file < name) {
            continue;
        }
        let mut file = match File::open(name.path(folder)) {
            // Dropped since it was listed.
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            file => file?,
        };
        let end = match search.before {
            Some(before) if before.file == name => before.at.min(size),
            _ => size,
        };
        let floor = match search.after {
            Some(after) if after.file == name => after.at,
            Some(after) if after.file > name => return Ok(found),
            _ => 0,
        };
        // The line being written is left for the next time.
        let end = ends_whole(&mut file, end, floor)?;
        found.end.get_or_insert(Cursor {
            file: name,
            at: end,
        });
        let mut at = end;
        while at > floor {
            let from = at.saturating_sub(BLOCK).max(floor);
            let mut block = vec![0; (at - from) as usize];
            file.seek(SeekFrom::Start(from))?;
            file.read_exact(&mut block)?;
            read += at - from;
            // Half a line at the block's start is read again with the next.
            let first = match from > floor {
                true => block
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(block.len(), |n| n + 1),
                false => 0,
            };
            let mut line_end = block.len();
            while line_end > first {
                let body = &block[first..line_end - 1];
                let start = first + body.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1);
                let cursor = Cursor {
                    file: name,
                    at: from + start as u64,
                };
                let text = String::from_utf8_lossy(&block[start..line_end - 1]);
                if let Some(line) = Line::decode(&text).filter(|line| wanted.has(line)) {
                    found.lines.push((cursor, line));
                    if found.lines.len() == most {
                        found.older = Some(cursor);
                        return Ok(found);
                    }
                }
                line_end = start;
            }
            // A line longer than a block is none of ours, and is passed over.
            at = if first == block.len() {
                from
            } else {
                from + first as u64
            };
            if at > floor && (read >= most_bytes || late(read)) {
                found.older = Some(Cursor { file: name, at });
                return Ok(found);
            }
        }
        if read >= most_bytes || late(read) {
            found.older = Some(Cursor {
                file: name,
                at: floor,
            });
            return Ok(found);
        }
    }
    Ok(found)
}

/// The end of the last whole line before `end`, or `floor`.
fn ends_whole(file: &mut File, end: u64, floor: u64) -> io::Result<u64> {
    let mut end = end;
    while end > floor {
        let from = end.saturating_sub(BLOCK).max(floor);
        let mut block = vec![0; (end - from) as usize];
        file.seek(SeekFrom::Start(from))?;
        file.read_exact(&mut block)?;
        if let Some(last) = block.iter().rposition(|b| *b == b'\n') {
            return Ok(from + last as u64 + 1);
        }
        end = from;
    }
    Ok(floor)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::files::tests::{folder, open, DAY};
    use super::*;

    /// A log of three days: a line a minute for so many minutes of each.
    fn filled(name: &str, minutes: i64, pad: &str) -> PathBuf {
        let folder = folder(name);
        let mut files = open(&folder, u64::MAX, 10_000);
        for day in 0..3 {
            for minute in 0..minutes {
                let ms = day * DAY + minute * 60_000;
                let (writer, script) = match minute % 2 {
                    0 => (Writer::Coordinator, None),
                    _ => (Writer::Server(7), Some("Shop")),
                };
                let level = if minute % 10 == 9 {
                    Level::Error
                } else {
                    Level::Info
                };
                let text = format!("Day {day} minute {minute} \\ {pad}");
                let line = Line::new(ms, level, writer, script, &text);
                files.write(ms, line.encode().as_bytes()).unwrap();
            }
        }
        folder
    }

    #[test]
    fn lines_are_found_back_across_days_each_once() {
        let folder = filled("across", 400, "");
        let mut asked = Search {
            most: 70,
            ..Search::default()
        };
        let mut times = Vec::new();
        loop {
            let found = search(&folder, &asked).unwrap();
            assert!(found.lines.len() <= 70);
            times.extend(found.lines.iter().map(|(_, line)| line.ms));
            // What a page sends back is what it was given.
            let older = found.older.map(|older| older.to_string().parse().unwrap());
            asked.before = match older {
                Some(older) => Some(older),
                None => break,
            };
        }
        assert_eq!(times.len(), 1_200);
        assert!(times.is_sorted_by(|a, b| a > b));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn lines_are_found_by_level_writer_and_words() {
        let folder = filled("by", 100, "<b>");
        let count = |asked: Search| {
            let all = Search {
                most: 1_000,
                ..asked
            };
            search(&folder, &all).unwrap().lines.len()
        };
        let errors = Search {
            level: Some(Level::Error),
            ..Search::default()
        };
        assert_eq!(count(errors), 30);
        let coordinator = Search {
            writer: Some(Writer::Coordinator),
            ..Search::default()
        };
        assert_eq!(count(coordinator), 150);
        let scripts = Search {
            scripts: true,
            ..Search::default()
        };
        assert_eq!(count(scripts), 150);
        for (words, many) in [
            ("minute 42", 3),
            ("DAY  1 42", 1),
            ("shop", 150),
            ("shop 42", 0),
            ("\\ <b>", 300),
            ("nothing", 0),
        ] {
            let words = words.to_owned();
            assert_eq!(
                count(Search {
                    words: words.clone(),
                    ..Search::default()
                }),
                many,
                "{words}"
            );
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_came_since_is_read_alone_and_half_a_line_waits() {
        let folder = filled("since", 10, "");
        let end = search(&folder, &Search::default()).unwrap().end;
        let since = || {
            let asked = Search {
                after: end,
                ..Search::default()
            };
            search(&folder, &asked).unwrap()
        };
        assert!(since().lines.is_empty());
        assert_eq!(since().end, end);
        let line = Line::new(0, Level::Info, Writer::Admin, None, "new").encode();
        let path = end.unwrap().file.path(&folder);
        let old = std::fs::read(&path).unwrap();
        let (half, rest) = line.as_bytes().split_at(20);
        std::fs::write(&path, [&old[..], half].concat()).unwrap();
        assert!(since().lines.is_empty());
        assert_eq!(since().end, end);
        std::fs::write(&path, [&old[..], half, rest].concat()).unwrap();
        // Also once another file has been begun.
        open(&folder, u64::MAX, 10_000)
            .write(5 * DAY, line.as_bytes())
            .unwrap();
        let found = since();
        assert_eq!(found.lines.len(), 2);
        assert!(found.older.is_none() && found.end > end);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_search_that_finds_nothing_stops_in_time_and_goes_on_from_there() {
        let folder = filled("bound", 600, &"x".repeat(1_000));
        let mut asked = Search {
            words: "day 0 minute 0 ".to_owned(),
            ..Search::default()
        };
        asked.words.push_str("xxx");
        let mut turns = 0;
        let mut lines = 0;
        loop {
            let found = bounded(&folder, &asked, 300_000, |_| false).unwrap();
            turns += 1;
            lines += found.lines.len();
            asked.before = match found.older {
                Some(older) => Some(older),
                None => break,
            };
        }
        // Every minute with a 0 in it, of the day with one.
        assert!(lines > 0);
        assert!((5..12).contains(&turns), "{turns}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_cursor_that_is_none_does_not_read() {
        for wrong in ["", "1", "1-2", "a-1-2", "1-2-3-4", "1-2--3"] {
            assert!(wrong.parse::<Cursor>().is_err(), "{wrong}");
        }
        assert!(search(Path::new("no/such/folder"), &Search::default())
            .unwrap()
            .end
            .is_none());
    }
}
