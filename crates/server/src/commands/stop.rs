//! What asks a command to stop: Ctrl+C (and, where the system has them, the other
//! signals that ask a process to end), or a line `stop` on standard input. A process
//! listens once: a command that starts again in it is asked by the same.

use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use crate::launcher::control;

/// Set once the command has been asked to stop.
#[derive(Clone)]
pub struct Stop(Arc<AtomicBool>);

/// What the process listens with, once it does: the system takes one handler alone, and
/// standard input has one reader.
static LISTENING: OnceLock<Stop> = OnceLock::new();

impl Stop {
    /// Starts listening for a stop. With `at_end_of_input`, standard input ending
    /// asks too, as it does for a server a launcher started: the launcher is gone.
    /// Without it, input that ends asks nothing, so a command run with no input runs
    /// on. Asked again, it gives the one that is listening.
    pub fn listen(at_end_of_input: bool) -> Result<Stop, String> {
        Stop::listen_with(at_end_of_input, |_| false)
    }

    /// As [`listen`](Self::listen), handing `heard` each line of standard input that
    /// does not ask for a stop. It says whether the line was for it.
    pub fn listen_with(
        at_end_of_input: bool,
        mut heard: impl FnMut(&str) -> bool + Send + 'static,
    ) -> Result<Stop, String> {
        if let Some(listening) = LISTENING.get() {
            return Ok(listening.clone());
        }
        let flag = Arc::new(AtomicBool::new(false));
        {
            let flag = Arc::clone(&flag);
            ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))
                .map_err(|error| format!("cannot listen for Ctrl+C: {error}"))?;
        }
        {
            let flag = Arc::clone(&flag);
            crate::commands::start::input_taken();
            std::thread::Builder::new()
                .name("stop".to_owned())
                .spawn(move || {
                    for line in std::io::stdin().lock().lines() {
                        match line {
                            Ok(line) if line.trim() == control::STOP => {
                                flag.store(true, Ordering::Relaxed);
                                return;
                            }
                            Ok(line) if heard(&line) => {}
                            Ok(_) => crate::commands::start::line_heard(),
                            Err(_) => break,
                        }
                    }
                    if at_end_of_input {
                        flag.store(true, Ordering::Relaxed);
                    }
                })
                .map_err(|error| format!("cannot start a thread to read input: {error}"))?;
        }
        Ok(LISTENING.get_or_init(|| Stop(flag)).clone())
    }

    pub fn asked(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
