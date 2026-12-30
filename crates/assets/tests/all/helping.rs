//! The ways a feed's slow work is done, and helpers that share nothing with it but bytes.

use placewright_scene::helpers::{Bench, Helpers};
use placewright_scene::images::ImageFeed;

/// Two helpers whose answers come a frame late, and which may fail after so many.
struct Beside {
    benches: Vec<Bench>,
    tasks: Vec<(usize, u64, Vec<u8>)>,
    sent: u64,
    left: usize,
}

impl Helpers for Beside {
    fn count(&self) -> usize {
        self.benches.len()
    }

    fn send(&mut self, which: usize, task: Vec<u8>) -> u64 {
        self.sent += 1;
        self.tasks.push((which, self.sent, task));
        self.sent
    }

    fn answers(&mut self) -> Result<Vec<(u64, Vec<u8>)>, String> {
        let mut answers = Vec::new();
        for (which, number, task) in self.tasks.drain(..) {
            if self.left == 0 {
                return Err("it stopped".to_owned());
            }
            self.left -= 1;
            answers.push((number, self.benches[which].work(&task)));
        }
        Ok(answers)
    }
}

/// How a feed's slow work is done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Here,
    OnThreads,
    ByHelpers,
    /// By helpers that fail once they have answered so often.
    ByFailing(usize),
}

pub const WAYS: [Way; 7] = [
    Way::Here,
    Way::OnThreads,
    Way::ByHelpers,
    Way::ByFailing(0),
    Way::ByFailing(3),
    Way::ByFailing(12),
    Way::ByFailing(25),
];

impl Way {
    pub fn set(self, feed: &mut ImageFeed) {
        let left = match self {
            Way::Here => return,
            Way::OnThreads => {
                let run = |work: Box<dyn FnOnce() + Send>| {
                    std::thread::spawn(work);
                };
                return feed.set_runner(Box::new(run), 2);
            }
            Way::ByHelpers => usize::MAX,
            Way::ByFailing(left) => left,
        };
        feed.set_helpers(Box::new(Beside {
            benches: vec![Bench::default(), Bench::default()],
            tasks: Vec::new(),
            sent: 0,
            left,
        }));
    }
}

/// The warnings but for the one that says that the helpers have failed.
pub fn of_files(warnings: Vec<String>) -> Vec<String> {
    let of_files = |warning: &String| !warning.ends_with("it stopped");
    warnings.into_iter().filter(of_files).collect()
}
