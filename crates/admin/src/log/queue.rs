//! Lines on their way to the log, held in so much memory and no more.

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::line::{Level, Line, Writer};
use crate::wall_clock;

/// The most bytes of lines that wait.
const MOST: usize = 2 * 1024 * 1024;
/// What the coordinator, the admin and the machines may fill beyond that, so that no script
/// keeps their lines out.
const MORE: usize = 256 * 1024;
/// What one writer may write at once, and a second after that, in bytes. What a flood
/// writes goes on at this pace, and a day of it leaves room for the days before.
const BURST: f64 = 256.0 * 1024.0;
const PACE: f64 = 4.0 * 1024.0;
/// How long lines are left out before that is written.
const TELL_AFTER: Duration = Duration::from_secs(5);
/// The writers remembered, but for those that are at it.
const MOST_WRITERS: usize = 500;

/// A queue of lines, which never has anyone wait who puts one in.
#[derive(Default)]
pub struct Queue {
    waiting: Mutex<Waiting>,
    came: Condvar,
}

#[derive(Default)]
struct Waiting {
    lines: VecDeque<Line>,
    bytes: usize,
    writers: HashMap<Writer, Share>,
    closed: bool,
}

/// What a writer has left to write, and what was left out of what it wrote.
struct Share {
    left: f64,
    at: Instant,
    out: u64,
    since: Instant,
}

impl Share {
    fn new(now: Instant) -> Share {
        Share {
            left: BURST,
            at: now,
            out: 0,
            since: now,
        }
    }

    /// Takes so many bytes of it, if it has them.
    fn take(&mut self, bytes: usize, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.at).as_secs_f64();
        self.left = (self.left + passed * PACE).min(BURST);
        self.at = now;
        let enough = self.left >= bytes as f64;
        if enough {
            self.left -= bytes as f64;
        }
        enough
    }

    fn leave_out(&mut self, now: Instant) {
        if self.out == 0 {
            self.since = now;
        }
        self.out += 1;
    }
}

impl Waiting {
    fn room(&self, line: &Line) -> bool {
        let most = match line.writer {
            Writer::Server(_) => MOST,
            _ => MOST + MORE,
        };
        self.bytes + line.size() <= most
    }

    fn put(&mut self, line: Line) {
        self.bytes += line.size();
        self.lines.push_back(line);
    }

    fn share(&mut self, writer: &Writer, now: Instant) -> &mut Share {
        if !self.writers.contains_key(writer) {
            if self.writers.len() >= MOST_WRITERS {
                // The one that has been quiet for longest, and has nothing left to tell.
                let quiet = self.writers.iter().filter(|(_, share)| share.out == 0);
                let quiet = quiet.min_by_key(|(_, share)| share.at);
                if let Some(quiet) = quiet.map(|(writer, _)| writer.clone()) {
                    self.writers.remove(&quiet);
                }
            }
            self.writers.insert(writer.clone(), Share::new(now));
        }
        let share = self.writers.entry(writer.clone());
        share.or_insert_with(|| Share::new(now))
    }

    /// Lines of so many bytes at most, but for the first, with what was left out where that
    /// is to be told now.
    fn take(&mut self, most: usize, now: Instant) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut bytes = 0;
        while let Some(next) = self.lines.front() {
            bytes += next.size();
            if bytes > most && !lines.is_empty() {
                break;
            }
            self.bytes -= next.size();
            lines.extend(self.lines.pop_front());
        }
        for (writer, share) in &mut self.writers {
            let due = now.saturating_duration_since(share.since) >= TELL_AFTER || self.closed;
            if share.out > 0 && due {
                let out = std::mem::take(&mut share.out);
                let text = match out {
                    1 => "1 line was left out of the log: there were too many".to_owned(),
                    out => format!("{out} lines were left out of the log: there were too many"),
                };
                let writer = writer.clone();
                lines.push(Line::new(wall_clock(), Level::Warning, writer, None, &text));
            }
        }
        lines
    }
}

impl Queue {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a line, unless its writer has had its share or there is no room. What is left
    /// out is counted, and told as a line of the writer's.
    pub fn push(&self, line: Line, now: Instant) {
        let mut waiting = self.waiting();
        let room = waiting.room(&line);
        let share = waiting.share(&line.writer, now);
        if share.take(line.size(), now) && room {
            waiting.put(line);
            self.came.notify_one();
        } else {
            share.leave_out(now);
        }
    }

    /// Takes lines whose writers were held to their share before.
    pub(super) fn pass(&self, lines: Vec<Line>) {
        let now = Instant::now();
        let mut waiting = self.waiting();
        for line in lines {
            let room = waiting.room(&line);
            let share = waiting.share(&line.writer, now);
            if room {
                waiting.put(line);
            } else {
                share.leave_out(now);
            }
        }
        self.came.notify_one();
    }

    /// The lines that wait, of so many bytes at most, but for the first.
    pub fn take(&self, most: usize, now: Instant) -> Vec<Line> {
        self.waiting().take(most, now)
    }

    /// Whether nothing waits.
    pub fn is_empty(&self) -> bool {
        self.waiting().lines.is_empty()
    }

    /// As [`take`](Self::take), once there is a line or so long has passed. None once the
    /// queue is closed and empty.
    pub(super) fn wait(&self, most: usize, long: Duration) -> Option<Vec<Line>> {
        let mut waiting = self.waiting();
        if waiting.lines.is_empty() && !waiting.closed {
            let waited = self.came.wait_timeout(waiting, long);
            waiting = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
        let lines = waiting.take(most, Instant::now());
        (!lines.is_empty() || !waiting.closed).then_some(lines)
    }

    /// Has [`wait`](Self::wait) end once all is taken.
    pub fn close(&self) {
        self.waiting().closed = true;
        self.came.notify_one();
    }

    pub(super) fn writers(&self) -> Vec<Writer> {
        let mut writers: Vec<Writer> = self.waiting().writers.keys().cloned().collect();
        writers.sort();
        writers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(writer: Writer, text: &str) -> Line {
        Line::new(0, Level::Info, writer, None, text)
    }

    #[test]
    fn a_flood_is_bounded_and_counted_and_keeps_no_one_else_out() {
        let queue = Queue::default();
        let start = Instant::now();
        let text = "x".repeat(200);
        let mut sent = 0;
        for server in 0..20 {
            for _ in 0..5_000 {
                queue.push(line(Writer::Server(server), &text), start);
                sent += 1;
            }
        }
        assert!(queue.waiting().bytes <= MOST);
        queue.push(line(Writer::Coordinator, "still heard"), start);
        let mut kept = 0;
        loop {
            let lines = queue.take(64 * 1024, start);
            if lines.is_empty() {
                break;
            }
            let bytes: usize = lines.iter().map(Line::size).sum();
            assert!(bytes <= 64 * 1024);
            kept += lines.len();
            let last = lines.last().unwrap();
            assert!(last.writer != Writer::Coordinator || last.text == "still heard");
        }
        assert!(queue.is_empty());
        // What was left out is told once a while has passed, by who wrote it.
        assert!(queue.take(1, start + Duration::from_secs(4)).is_empty());
        let told = queue.take(1, start + Duration::from_secs(5));
        assert_eq!(told.len(), 20);
        let left: usize = told
            .iter()
            .map(|line| {
                line.text
                    .split(' ')
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            })
            .sum();
        assert_eq!(left + kept, sent + 1);
        assert!(queue.take(1, start + Duration::from_secs(20)).is_empty());
        // And it is heard again at its pace.
        let later = start + Duration::from_secs(10);
        for _ in 0..1_000 {
            queue.push(line(Writer::Server(0), &text), later);
        }
        let heard = queue.take(usize::MAX, later).len();
        assert!((100..250).contains(&heard), "{heard}");
    }

    #[test]
    fn writers_that_are_gone_are_forgotten() {
        let queue = Queue::default();
        let start = Instant::now();
        for server in 0..2_000 {
            let at = start + Duration::from_millis(server);
            queue.push(line(Writer::Server(server), "x"), at);
        }
        let writers = queue.writers();
        assert_eq!(writers.len(), MOST_WRITERS);
        assert!(writers.contains(&Writer::Server(1_999)));
    }
}
