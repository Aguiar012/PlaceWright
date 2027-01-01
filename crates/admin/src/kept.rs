//! What the game itself keeps: its saved data, its sales and who its players are, asked on
//! threads of the panel's own, which may wait.
//!
//! There is a thread for each of [`Desk::people`], [`Desk::data`] and [`Desk::sales`], each
//! with a handle of its own, so that a slow question holds up neither the coordinator nor
//! another screen. A handle is opened at the first question.

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use placewright_roles::{Counted, DataStore, GameId, Goods, UserRecords};
use tokio::sync::{oneshot, Mutex};

use crate::refusal::Refusal;
use crate::screens::KeptTotals;

/// The most questions that wait for a thread. One more is refused.
const MOST_WAITING: usize = 32;

/// How long an answer is waited for.
const WAIT: Duration = Duration::from_secs(10);

/// How long a count of players is good for, and how long it is waited for.
const COUNT_KEPT: Duration = Duration::from_secs(10);
const COUNT_WITHIN: Duration = Duration::from_secs(2);

/// Opens a handle, on the thread that is to have it.
pub type Opens<T> = Arc<dyn Fn() -> Result<Box<T>, String> + Send + Sync>;

/// Where the game's records are, as chosen at startup, and the names of what is in them.
#[derive(Clone)]
pub struct Kept {
    pub game: GameId,
    pub people: Opens<dyn UserRecords>,
    /// `None` where each host of the game has data of its own.
    pub data: Option<Opens<dyn DataStore>>,
    /// The payment providers there are: each one's name in an order, and as people know it.
    pub providers: Vec<(String, String)>,
    /// What is for sale, by its name.
    pub items: Vec<(Goods, i64, String)>,
}

/// The threads, and what they have handles to.
pub(crate) struct Desk {
    pub(crate) game: GameId,
    pub(crate) providers: Vec<(String, String)>,
    pub(crate) items: Vec<(Goods, i64, String)>,
    pub(crate) people: Line<dyn UserRecords>,
    data: Option<Line<dyn DataStore>>,
    sales: Option<Line<dyn DataStore>>,
    /// The sums made last, for a screen that asks again and again.
    pub(crate) totals: Mutex<KeptTotals>,
    counted: Mutex<Option<(Instant, u64, Option<Counted>)>>,
}

impl Desk {
    pub(crate) fn new(kept: Kept) -> Desk {
        let data = |name| {
            let opens = kept.data.clone();
            opens.map(|opens| Line::start(name, opens))
        };
        Desk {
            game: kept.game,
            data: data("panel data"),
            sales: data("panel sales"),
            people: Line::start("panel people", kept.people),
            providers: kept.providers,
            items: kept.items,
            totals: Mutex::default(),
            counted: Mutex::default(),
        }
    }

    /// How many players there are, and how many of them were here since a time; `None` while
    /// that cannot be told. Screens ask it every 2 seconds, and it is up to 10 seconds old.
    pub(crate) async fn counted(&self, since_ms: u64) -> Option<Counted> {
        // Held meanwhile, so that of two who ask at once one counts.
        let mut kept = self.counted.lock().await;
        if let Some((at, since, counted)) = *kept {
            if since == since_ms && at.elapsed() < COUNT_KEPT {
                return counted;
            }
        }
        let counted = self
            .people
            .ask_within(COUNT_WITHIN, move |people| people.count(since_ms));
        let counted = counted.await.ok();
        *kept = Some((Instant::now(), since_ms, counted));
        counted
    }

    /// Whether there is one data store for all the game's servers.
    pub(crate) fn is_shared(&self) -> bool {
        self.data.is_some()
    }

    pub(crate) fn data(&self) -> Result<&Line<dyn DataStore>, Refusal> {
        self.data.as_ref().ok_or_else(each_its_own)
    }

    pub(crate) fn sales(&self) -> Result<&Line<dyn DataStore>, Refusal> {
        self.sales.as_ref().ok_or_else(each_its_own)
    }
}

fn each_its_own() -> Refusal {
    Refusal::not_found("Each machine that hosts this game keeps data of its own.")
}

/// A thread's handle, once it is open.
struct Handle<T: ?Sized> {
    opens: Opens<T>,
    open: Option<Box<T>>,
}

impl<T: ?Sized> Handle<T> {
    fn ask<R>(&mut self, act: impl FnOnce(&mut T) -> Result<R, String>) -> Result<R, String> {
        let open = match &mut self.open {
            Some(open) => open,
            closed => closed.insert((self.opens)()?),
        };
        let done = act(open);
        if done.is_err() {
            // Opened anew for the next, in case it was the handle.
            self.open = None;
        }
        done
    }
}

type Job<T> = Box<dyn FnOnce(&mut Handle<T>) + Send>;

/// The way to a thread, and what may wait for it.
pub(crate) struct Line<T: ?Sized>(mpsc::SyncSender<Job<T>>);

impl<T: ?Sized + 'static> Line<T> {
    fn start(name: &str, opens: Opens<T>) -> Line<T> {
        let (jobs, to_do) = mpsc::sync_channel::<Job<T>>(MOST_WAITING);
        let run = move || {
            let mut handle = Handle { opens, open: None };
            while let Ok(job) = to_do.recv() {
                job(&mut handle);
            }
        };
        // It is never waited for: one that is at a slow question ends after it. Without a
        // thread every question is refused, and the log says why.
        let started = std::thread::Builder::new().name(name.to_owned()).spawn(run);
        if let Err(error) = started {
            eprintln!("error: the admin panel's thread `{name}` did not start: {error}");
        }
        Line(jobs)
    }

    /// Has the thread ask something, and waits for the answer: 10 seconds at most.
    pub(crate) async fn ask<R: Send + 'static>(
        &self,
        act: impl FnOnce(&mut T) -> Result<R, String> + Send + 'static,
    ) -> Result<R, Refusal> {
        self.ask_within(WAIT, act).await
    }

    /// As [`ask`](Line::ask), for a question that may take longer.
    pub(crate) async fn ask_within<R: Send + 'static>(
        &self,
        wait: Duration,
        act: impl FnOnce(&mut T) -> Result<R, String> + Send + 'static,
    ) -> Result<R, Refusal> {
        let answer = self.hand(wait, act)?;
        match tokio::time::timeout(wait, answer).await {
            Ok(answer) => read(answer, wait),
            // What has not begun by now never does.
            Err(_) => Err(slow(wait)),
        }
    }

    /// Has the thread change something. If it has not begun in 10 seconds it is never done;
    /// once it has, this waits for it to end, so that what became of it is known.
    pub(crate) async fn change<R: Send + 'static>(
        &self,
        act: impl FnOnce(&mut T) -> Result<R, String> + Send + 'static,
    ) -> Result<R, Refusal> {
        read(self.hand(WAIT, act)?.await, WAIT)
    }

    fn hand<R: Send + 'static>(
        &self,
        wait: Duration,
        act: impl FnOnce(&mut T) -> Result<R, String> + Send + 'static,
    ) -> Result<oneshot::Receiver<Result<R, String>>, Refusal> {
        let (reply, answer) = oneshot::channel();
        let until = Instant::now() + wait;
        let job: Job<T> = Box::new(move |handle| {
            // Nobody waits for it any longer.
            if reply.is_closed() || Instant::now() > until {
                return;
            }
            let _ = reply.send(handle.ask(act));
        });
        match self.0.try_send(job) {
            Ok(()) => Ok(answer),
            Err(mpsc::TrySendError::Full(_)) => Err(Refusal::busy(
                "Too much is being asked of the game's data at once. Try again in a moment.",
            )),
            Err(mpsc::TrySendError::Disconnected(_)) => {
                Err(Refusal::failed("the thread for the game's data has ended"))
            }
        }
    }
}

fn read<R>(
    answer: Result<Result<R, String>, oneshot::error::RecvError>,
    wait: Duration,
) -> Result<R, Refusal> {
    match answer {
        // The words may say where a database is, so the log alone has them.
        Ok(answer) => answer.map_err(Refusal::failed),
        Err(_) => Err(slow(wait)),
    }
}

fn slow(wait: Duration) -> Refusal {
    Refusal::busy(format!(
        "The game's data did not answer within {} seconds. Try again in a moment.",
        wait.as_secs_f32()
    ))
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn on_runtime(check: impl Future<Output = ()>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime.unwrap().block_on(check);
    }

    fn words(refusal: Result<(), Refusal>) -> String {
        format!("{:?}", refusal.unwrap_err())
    }

    #[test]
    fn a_slow_question_is_given_up_and_what_waits_behind_it_is_never_begun() {
        on_runtime(async {
            let (go, wait) = mpsc::channel::<()>();
            let line = Line::<u32>::start("test", Arc::new(|| Ok(Box::new(7))));
            let short = Duration::from_millis(30);
            // The thread is at a question, however late it starts, before any is given up.
            let (at_it, is_at_it) = mpsc::channel();
            let hold = move |_: &mut u32| {
                let _ = at_it.send(());
                let _ = wait.recv();
                Ok(())
            };
            let _held = line.hand(WAIT, hold).unwrap();
            is_at_it.recv().unwrap();
            let waiting = line.ask_within(short, |_| Ok(()));
            assert!(words(waiting.await).contains("did not answer"));
            let begun = Arc::new(AtomicUsize::new(0));
            let count = || {
                let begun = Arc::clone(&begun);
                move |_: &mut u32| {
                    begun.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                }
            };
            // As many as may wait, each given up; and no room for another.
            for _ in 1..MOST_WAITING {
                drop(line.hand(short, count()).unwrap());
            }
            assert!(words(line.ask(count()).await).contains("Too much"));
            go.send(()).unwrap();
            while line.hand(WAIT, |_| Ok(())).is_err() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(line.ask(|n| Ok(*n)).await, Ok(7));
            assert_eq!(begun.load(Ordering::SeqCst), 0);
        });
    }

    #[test]
    fn a_handle_that_failed_is_opened_again_and_its_words_stay_in_the_log() {
        on_runtime(async {
            let opened = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&opened);
            let opens: Opens<u32> = Arc::new(move || match count.fetch_add(1, Ordering::SeqCst) {
                0 => Err("postgres at db.internal".to_owned()),
                n => Ok(Box::new(n as u32)),
            });
            let line = Line::start("test", opens);
            assert!(!words(line.ask(|_| Ok(())).await).contains("internal"));
            assert_eq!(line.ask(|n| Ok(*n)).await, Ok(1));
            assert!(line.ask(|_| Err::<(), _>("no".to_owned())).await.is_err());
            assert_eq!(line.change(|n| Ok(*n)).await, Ok(2));
        });
    }
}
