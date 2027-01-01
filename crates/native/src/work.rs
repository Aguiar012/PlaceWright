//! Work done on threads of its own, away from the frames and the steps that need it.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::clock::GameClock;

/// Work a crate that starts no thread hands its host.
pub type Job = Box<dyn FnOnce() + Send>;

/// How long a thread that has done its job waits for another before it ends.
const LINGERS: Duration = Duration::from_secs(10);

/// The jobs that wait for a thread that waits for one, and how many such threads there are.
#[derive(Default)]
struct Waiting {
    jobs: VecDeque<Job>,
    threads: usize,
}

#[derive(Default)]
struct Crew {
    waiting: Mutex<Waiting>,
    given: Condvar,
}

impl Crew {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leaves a job to a thread that waits for one. Gives it back if none does.
    fn hand_over(&self, job: Job) -> Option<Job> {
        let mut waiting = self.waiting();
        if waiting.threads <= waiting.jobs.len() {
            return Some(job);
        }
        waiting.jobs.push_back(job);
        self.given.notify_one();
        None
    }

    /// Waits for another job. `None` once none came for a while.
    fn next(&self) -> Option<Job> {
        let mut waiting = self.waiting();
        waiting.threads += 1;
        let waited =
            (self.given).wait_timeout_while(waiting, LINGERS, |waiting| waiting.jobs.is_empty());
        waiting = waited.unwrap_or_else(PoisonError::into_inner).0;
        waiting.threads -= 1;
        waiting.jobs.pop_front()
    }
}

/// Runs each job it is given at once on a thread named `name`: one that has done with the
/// jobs before it, or a new one. A thread that is new for every job costs its start, and
/// leaves behind memory that only another thread's need takes up again. A job whose thread
/// cannot be started is run where it is given.
pub fn runner(name: &'static str) -> Box<dyn Fn(Job) + Send> {
    let crew = Arc::new(Crew::default());
    Box::new(move |job: Job| {
        let Some(job) = crew.hand_over(job) else {
            return;
        };
        let job = Arc::new(Mutex::new(Some(job)));
        let theirs = (Arc::clone(&job), Arc::clone(&crew));
        let take = |job: &Mutex<Option<Job>>| job.lock().ok().and_then(|mut job| job.take());
        let started = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let (first, crew) = theirs;
                let mut next = take(&first);
                while let Some(job) = next {
                    job();
                    next = crew.next();
                }
            });
        if started.is_err() {
            if let Some(job) = take(&job) {
                job();
            }
        }
    })
}

/// How often [`pulse`] beats.
const BEAT: Duration = Duration::from_millis(4);

/// Calls `beat` every few milliseconds on a thread of its own until it says `false`: for a
/// script runtime, which is to be looked at now and then while its scripts run. It rests
/// while `clock` stands still.
pub fn pulse(clock: &GameClock, name: &'static str, beat: impl Fn() -> bool + Send + 'static) {
    let clock = clock.clone();
    let started = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            while beat() {
                std::thread::sleep(BEAT);
                clock.until_it_goes(Duration::MAX);
            }
        });
    if let Err(error) = started {
        eprintln!("placewright: no thread watches the scripts: {error}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::thread;

    use super::*;

    #[test]
    fn jobs_run_side_by_side_and_one_after_another_on_the_same_thread() {
        let run = runner("test");
        let (tell, told) = channel();
        let (go, wait) = channel::<()>();
        let first = tell.clone();
        run(Box::new(move || {
            // Ends only once the second has run.
            wait.recv().unwrap();
            first.send(thread::current().id()).unwrap();
        }));
        let second = tell.clone();
        run(Box::new(move || {
            go.send(()).unwrap();
            second.send(thread::current().id()).unwrap();
        }));
        let mut had = vec![told.recv().unwrap(), told.recv().unwrap()];
        assert_ne!(had[0], had[1]);
        for _ in 0..50 {
            // The thread that told of the job before is soon free.
            thread::sleep(Duration::from_millis(1));
            let tell = tell.clone();
            run(Box::new(move || {
                tell.send(thread::current().id()).unwrap();
            }));
            had.push(told.recv().unwrap());
        }
        had.sort_by_key(|id| format!("{id:?}"));
        had.dedup();
        assert!(had.len() < 10, "{} threads", had.len());
    }

    #[test]
    fn a_job_that_panics_takes_no_other_with_it() {
        let run = runner("test");
        let (tell, told) = channel();
        run(Box::new(|| panic!("this one is meant to")));
        thread::sleep(Duration::from_millis(5));
        for n in 0..5 {
            let tell = tell.clone();
            run(Box::new(move || tell.send(n).unwrap()));
        }
        let mut all: Vec<i32> = (0..5).map(|_| told.recv().unwrap()).collect();
        all.sort_unstable();
        assert_eq!(all, [0, 1, 2, 3, 4]);
    }
}
