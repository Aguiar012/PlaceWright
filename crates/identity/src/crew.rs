//! Threads that do what a login waits for, so that the coordinator never does.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use placewright_roles::RequestId;

type Job<A> = (RequestId, Box<dyn FnOnce() -> A + Send>);

/// A few threads, started as they are needed, that take jobs in turn. Dropping it waits
/// for none.
pub(crate) struct Crew<A> {
    name: &'static str,
    most_threads: usize,
    most_jobs: usize,
    threads: usize,
    jobs: Sender<Job<A>>,
    to_do: Arc<Mutex<Receiver<Job<A>>>>,
    answer: Sender<(RequestId, A)>,
    answers: Receiver<(RequestId, A)>,
    busy: Arc<AtomicUsize>,
}

impl<A: Send + 'static> Crew<A> {
    /// At most `most_threads` threads, with at most `most_jobs` under way or waiting.
    pub(crate) fn new(name: &'static str, most_threads: usize, most_jobs: usize) -> Crew<A> {
        let (jobs, to_do) = mpsc::channel();
        let (answer, answers) = mpsc::channel();
        Crew {
            name,
            most_threads,
            most_jobs,
            threads: 0,
            jobs,
            to_do: Arc::new(Mutex::new(to_do)),
            answer,
            answers,
            busy: Arc::default(),
        }
    }

    /// Hands a job over, whose answer goes by `id`. `false` if there are too many.
    pub(crate) fn hand(&mut self, id: RequestId, job: impl FnOnce() -> A + Send + 'static) -> bool {
        let busy = self.busy.load(Ordering::Relaxed);
        if busy >= self.most_jobs {
            return false;
        }
        if busy >= self.threads && self.threads < self.most_threads {
            self.start_thread();
        }
        if self.threads == 0 {
            return false;
        }
        self.busy.fetch_add(1, Ordering::Relaxed);
        self.jobs.send((id, Box::new(job))).is_ok()
    }

    fn start_thread(&mut self) {
        let to_do = Arc::clone(&self.to_do);
        let (answer, busy) = (self.answer.clone(), Arc::clone(&self.busy));
        let started = std::thread::Builder::new()
            .name(self.name.to_owned())
            .spawn(move || loop {
                let next = to_do.lock().unwrap_or_else(PoisonError::into_inner).recv();
                let Ok((id, job)) = next else { return };
                let done = job();
                busy.fetch_sub(1, Ordering::Relaxed);
                if answer.send((id, done)).is_err() {
                    return;
                }
            });
        self.threads += usize::from(started.is_ok());
    }

    /// The jobs done since the last call.
    pub(crate) fn done(&self) -> Vec<(RequestId, A)> {
        self.answers.try_iter().collect()
    }
}
