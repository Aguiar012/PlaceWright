//! Work done on threads of its own, away from the frames and the steps that need it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Work a crate that starts no thread hands its host.
pub type Job = Box<dyn FnOnce() + Send>;

/// Runs each job it is given on a thread of its own, named `name`. A job whose thread
/// cannot be started is run where it is given.
pub fn runner(name: &'static str) -> Box<dyn Fn(Job) + Send> {
    Box::new(move |job: Job| {
        let job = Arc::new(Mutex::new(Some(job)));
        let theirs = Arc::clone(&job);
        let take = |job: &Mutex<Option<Job>>| job.lock().ok().and_then(|mut job| job.take());
        let started = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                if let Some(job) = take(&theirs) {
                    job();
                }
            });
        if started.is_err() {
            if let Some(job) = take(&job) {
                job();
            }
        }
    })
}

/// How often [`pulse`] beats: as often as finds the functions of a game that take some
/// thousandths of its scripts' time within seconds, for a beat costs about a microsecond.
const BEAT: Duration = Duration::from_millis(1);

/// Calls `beat` every millisecond or two on a thread of its own until it says `false`: for a
/// script runtime, which is to be looked at now and then while its scripts run.
pub fn pulse(name: &'static str, beat: impl Fn() -> bool + Send + 'static) {
    let started = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            while beat() {
                std::thread::sleep(BEAT);
            }
        });
    if let Err(error) = started {
        eprintln!("placewright: no thread watches the scripts: {error}");
    }
}
