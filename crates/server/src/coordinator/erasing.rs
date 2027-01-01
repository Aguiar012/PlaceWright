//! Erases what a game keeps of users who were deleted.
//!
//! A deletion is a note in the user records, written in the same step that removes the user,
//! so nothing that stops in between loses it. [`Erasing`] finds the notes, from whichever
//! way the user was deleted, has the user put out of every game server, and once their last
//! save on leaving is written has a thread of its own erase the data store. It goes through
//! the store again later, for what was written after all: see
//! [`Erasure::done`](placewright_roles::Erasure::done).
//!
//! The design is in `.claude/docs/design/account-deletion.md`.

use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use placewright_native::worker::ask_and_wait;
use placewright_roles::{
    erase_user, Coordinator, DataStore, Erasure, GameId, InProcessCoordinator, PlayerKeys, UserId,
    UserRecords,
};
use placewright_ticket::unix_ms;

/// How often it is looked who was deleted.
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// How long after the user has left every game server its store is erased: what scripts save
/// as a player leaves is on its way for a moment.
const SAVED_AFTER: Duration = Duration::from_secs(3);
/// How often a user who is still in a game server is put out again, and for how long that is
/// waited for. The store is gone through again later in any case.
const PUT_OUT_EVERY: Duration = Duration::from_secs(1);
const LEFT_WITHIN: Duration = Duration::from_secs(60);
/// How long after it failed it is tried again.
const TRIED_AGAIN: Duration = Duration::from_secs(60);
/// The most deleted users that other machines are told of when they come.
const MOST_KNOWN: u32 = 1000;

/// What a deleted user who still plays is told as they are put out.
const TOLD: &str = "Your account was deleted.";

/// Opens a handle, on the thread that is to have it.
pub type Opens<T> = Arc<dyn Fn() -> Result<Box<T>, String> + Send + Sync>;

/// Has other machines erase a user from the stores they keep themselves.
pub type Elsewhere = Box<dyn Fn(UserId)>;

/// The records and the store of one game.
pub struct Stores {
    pub game: GameId,
    pub people: Opens<dyn UserRecords>,
    /// Nothing where each host machine keeps its own, which [`Elsewhere`] is told.
    pub data: Option<Opens<dyn DataStore>>,
    /// Which keys are about one player.
    pub keys: Vec<PlayerKeys>,
}

enum Word {
    /// One whose stores are to be erased of.
    Due(Erasure),
    /// One whose stores were, which a machine that comes later may not have heard.
    Known(UserId),
}

/// The coordinator's side, which waits for nothing.
pub struct Erasing {
    game: GameId,
    words: mpsc::Receiver<Word>,
    /// Who has left, for the thread to go on with. It ends when this is dropped, after the
    /// user it is on.
    left: mpsc::Sender<Erasure>,
    leaving: Vec<Leaving>,
    elsewhere: Option<Elsewhere>,
}

/// A deleted user whose stores wait for them to leave.
struct Leaving {
    erasure: Erasure,
    since: Instant,
    put_out: Option<Instant>,
    /// Since when they are in no game server.
    gone: Option<Instant>,
}

impl Erasing {
    pub fn start(stores: Stores, elsewhere: Option<Elsewhere>) -> Result<Erasing, String> {
        let (say, words) = mpsc::channel();
        let (left, to_erase) = mpsc::channel();
        let game = stores.game;
        std::thread::Builder::new()
            .name("placewright-erasing".to_owned())
            .spawn(move || Eraser::new(stores).run(&say, &to_erase))
            .map_err(|error| format!("cannot start the erasing thread: {error}"))?;
        Ok(Erasing {
            game,
            words,
            left,
            leaving: Vec::new(),
            elsewhere,
        })
    }

    /// Puts out who was deleted, and hands on who has left. `coordinator` is the game's, or
    /// none where nobody but the one player of this machine can play.
    pub fn turn(&mut self, mut coordinator: Option<&mut InProcessCoordinator>) {
        for word in self.words.try_iter() {
            match word {
                Word::Due(erasure) => self.leaving.push(Leaving {
                    erasure,
                    since: Instant::now(),
                    put_out: None,
                    gone: None,
                }),
                Word::Known(user) => {
                    if let Some(elsewhere) = &self.elsewhere {
                        elsewhere(user);
                    }
                }
            }
        }
        let (game, left, elsewhere) = (self.game, &self.left, &self.elsewhere);
        self.leaving.retain_mut(|one| {
            let user = one.erasure.user;
            let plays = coordinator.as_ref().is_some_and(|coordinator| {
                let servers = coordinator.servers(game);
                servers.iter().any(|server| server.players.contains(&user))
            });
            if plays {
                one.gone = None;
                let again = one.put_out.is_none_or(|at| at.elapsed() >= PUT_OUT_EVERY);
                if let Some(coordinator) = coordinator.as_mut().filter(|_| again) {
                    coordinator.kick(game, user, TOLD);
                    one.put_out = Some(Instant::now());
                }
            } else {
                one.gone.get_or_insert_with(Instant::now);
            }
            let saved = one.gone.is_some_and(|gone| gone.elapsed() >= SAVED_AFTER);
            if !saved && one.since.elapsed() < LEFT_WITHIN {
                return true;
            }
            if let Some(elsewhere) = elsewhere {
                elsewhere(user);
            }
            let _ = left.send(one.erasure);
            false
        });
    }
}

/// The thread's side.
struct Eraser {
    stores: Stores,
    people: Option<Box<dyn UserRecords>>,
    data: Option<Box<dyn DataStore>>,
    /// Who was told of and is not done, and until when one that failed is left alone.
    busy: HashMap<UserId, Option<Instant>>,
    /// Whether it was said that the records cannot be read.
    warned: bool,
}

impl Eraser {
    fn new(stores: Stores) -> Eraser {
        Eraser {
            stores,
            people: None,
            data: None,
            busy: HashMap::new(),
            warned: false,
        }
    }

    fn run(&mut self, say: &mpsc::Sender<Word>, left: &mpsc::Receiver<Erasure>) {
        let mut told = false;
        let mut look_at = Instant::now();
        loop {
            if Instant::now() >= look_at {
                match self.look(say, told) {
                    Ok(()) => (told, self.warned) = (true, false),
                    Err(why) => {
                        if !std::mem::replace(&mut self.warned, true) {
                            eprintln!("warning: cannot look which players were deleted: {why}");
                        }
                        self.people = None;
                    }
                }
                look_at = Instant::now() + LOOK_EVERY;
            }
            let wait = look_at.saturating_duration_since(Instant::now());
            match left.recv_timeout(wait) {
                Ok(erasure) => {
                    let user = erasure.user;
                    match self.erase(&erasure) {
                        Ok(()) => {
                            self.busy.remove(&user);
                        }
                        Err(why) => {
                            eprintln!(
                                "warning: what the game keeps of user {user}, who was deleted, \
                                 is not erased yet, and is tried again: {why}"
                            );
                            (self.data, self.people) = (None, None);
                            let again = Instant::now() + TRIED_AGAIN;
                            self.busy.insert(user, Some(again));
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn people(&mut self) -> Result<&mut Box<dyn UserRecords>, String> {
        if self.people.is_none() {
            self.people = Some((self.stores.people)()?);
        }
        self.people.as_mut().ok_or_else(String::new)
    }

    /// Says who is to be erased, and the first time who was.
    fn look(&mut self, say: &mpsc::Sender<Word>, told: bool) -> Result<(), String> {
        let game = self.stores.game;
        if !told && self.stores.data.is_none() {
            for known in self.people()?.deleted(game, MOST_KNOWN)? {
                if known.passes > 0 {
                    let _ = say.send(Word::Known(known.user));
                }
            }
        }
        let due = self.people()?.due(game, unix_ms())?;
        for erasure in due {
            let now = Instant::now();
            let waits = self.busy.get(&erasure.user);
            if waits.is_some_and(|until| until.is_none_or(|until| until > now)) {
                continue;
            }
            self.busy.insert(erasure.user, None);
            let _ = say.send(Word::Due(erasure));
        }
        Ok(())
    }

    fn erase(&mut self, erasure: &Erasure) -> Result<(), String> {
        let Stores { game, keys, .. } = &self.stores;
        let (game, user) = (*game, erasure.user);
        let left = match &self.stores.data {
            None => 0,
            Some(opens) => {
                let data = match &mut self.data {
                    Some(data) => data,
                    none => none.insert(opens()?),
                };
                erase_from(&mut **data, game, user, keys)?
            }
        };
        let done = erasure.done(game, left, unix_ms());
        self.people()?.erased(done)
    }
}

/// Erases a user from a store, and says so.
fn erase_from(
    store: &mut dyn DataStore,
    game: GameId,
    user: UserId,
    keys: &[PlayerKeys],
) -> Result<u64, String> {
    let ask = |request| ask_and_wait(store, request);
    let left = erase_user(ask, game, user, keys, unix_ms()).map_err(|error| error.to_string())?;
    let more = match left {
        0 => String::new(),
        1 => ". 1 key that may be about them is left: look at it in the admin panel, under \
              Player data"
            .to_owned(),
        _ => format!(
            ". {left} keys that may be about them are left: look at them in the admin panel, \
             under Player data"
        ),
    };
    eprintln!(
        "placewright-server: what the game kept of user {user}, who was deleted, is erased{more}"
    );
    Ok(left)
}

/// Erases users from the store of a host machine, as its coordinator orders. An order that
/// cannot be carried out is said and dropped: the coordinator gives it again.
#[derive(Clone)]
pub struct HostEraser(mpsc::Sender<(GameId, UserId)>);

impl HostEraser {
    pub fn start(data: Opens<dyn DataStore>, keys: Vec<PlayerKeys>) -> Result<HostEraser, String> {
        let (say, heard) = mpsc::channel::<(GameId, UserId)>();
        std::thread::Builder::new()
            .name("placewright-erasing".to_owned())
            .spawn(move || {
                while let Ok((game, user)) = heard.recv() {
                    let erased =
                        data().and_then(|mut data| erase_from(&mut *data, game, user, &keys));
                    if let Err(why) = erased {
                        eprintln!(
                            "warning: what this machine keeps of user {user}, who was deleted, \
                             is not erased yet: {why}"
                        );
                    }
                }
            })
            .map_err(|error| format!("cannot start the erasing thread: {error}"))?;
        Ok(HostEraser(say))
    }

    /// Has a user erased. It waits for nothing.
    pub fn erase(&self, game: GameId, user: UserId) {
        let _ = self.0.send((game, user));
    }
}
