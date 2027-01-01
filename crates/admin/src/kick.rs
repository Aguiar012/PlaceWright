//! Making a player leave before their saved data is changed, so that the game does not save
//! over the change.

use std::future::Future;
use std::time::Duration;

use placewright_native::worker::ask_and_wait;
use placewright_roles::{DataKey, DataReply, DataRequest, UserId, Version};
use tokio::time::{sleep, Instant};

use crate::ask::{Ask, Order};
use crate::guard::Admin;
use crate::panel::Shared;
use crate::refusal::Refusal;
use crate::tasks;

/// What the player is told.
const TOLD: &str = "The host is changing your saved data. You can join again in a minute.";

/// Has the player's game server kick them, and writes it down. Nobody is kicked who has left
/// by then, and that is as well.
async fn kick(panel: &Shared, admin: &Admin, user: UserId) -> Result<(), Refusal> {
    let message = TOLD.to_owned();
    let words = format!("Kicked user {user} to change their saved data");
    let kicked = tasks::run(panel, admin, Order::Kick { user, message }, words).await;
    match kicked {
        Err(why) if plays(panel, user).await? => Err(why),
        _ => Ok(()),
    }
}

async fn plays(panel: &Shared, user: UserId) -> Result<bool, Refusal> {
    let users = vec![user];
    let found = panel.ask(|reply| Ask::Playing { users, reply }).await?;
    Ok(!found.is_empty())
}

/// How long is waited, and how often it is looked.
struct Waits {
    every: Duration,
    /// For the player to be gone.
    gone: Duration,
    /// For as long as this the entry must stay as it is, for what the game saves as a player
    /// leaves to be in.
    quiet: Duration,
    /// For it to be quiet at all.
    saved: Duration,
}

const WAITS: Waits = Waits {
    every: Duration::from_millis(250),
    gone: Duration::from_secs(20),
    quiet: Duration::from_secs(3),
    saved: Duration::from_secs(20),
};

/// Kicks a player, and waits until they have left and the game has saved the entry, if it
/// does as they leave.
pub(crate) async fn kick_and_wait(
    panel: &Shared,
    admin: &Admin,
    user: UserId,
    key: &DataKey,
) -> Result<(), Refusal> {
    kick(panel, admin, user).await?;
    let plays = || plays(panel, user);
    let version = || async move {
        let request = DataRequest::Get(key.clone());
        let read = panel.desk().data()?;
        let read = read.ask(|store| ask_and_wait(store, request).map_err(|e| e.to_string()));
        Ok(match read.await? {
            DataReply::Got(entry) => entry.map(|entry| entry.version),
            _ => None,
        })
    };
    until_saved(plays, version, &WAITS).await
}

async fn until_saved<P, V>(
    plays: impl Fn() -> P,
    version: impl Fn() -> V,
    waits: &Waits,
) -> Result<(), Refusal>
where
    P: Future<Output = Result<bool, Refusal>>,
    V: Future<Output = Result<Option<Version>, Refusal>>,
{
    let began = Instant::now();
    while plays().await? {
        if began.elapsed() > waits.gone {
            return Err(Refusal::busy(
                "The player was told to leave and is still there, so nothing was saved.",
            ));
        }
        sleep(waits.every).await;
    }
    let left = Instant::now();
    let (mut last, mut since) = (version().await?, Instant::now());
    while since.elapsed() < waits.quiet {
        if left.elapsed() > waits.saved {
            return Err(Refusal::busy(
                "The player has left and the game goes on saving this entry, so nothing was \
                 saved here.",
            ));
        }
        sleep(waits.every).await;
        let now = version().await?;
        if now != last {
            (last, since) = (now, Instant::now());
        }
    }
    match plays().await? {
        true => Err(Refusal::busy(
            "The player left and has joined again, so nothing was saved.",
        )),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// Waits for a player who is there for the first looks `there`, and comes back at look
    /// `back`, with a game that saves for the first `saves` looks after.
    fn waited(there: usize, back: usize, saves: u64) -> (Result<(), Refusal>, u64) {
        let (looks, reads) = (Cell::new(0), Cell::new(0));
        let plays = || {
            looks.set(looks.get() + 1);
            let look = looks.get();
            async move { Ok(look <= there || look >= back) }
        };
        let version = || {
            reads.set(reads.get() + 1);
            let read = reads.get();
            async move { Ok(Some(Version(read.min(saves)))) }
        };
        let ms = Duration::from_millis;
        let waits = Waits {
            every: ms(2),
            gone: ms(200),
            quiet: ms(40),
            saved: ms(400),
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        let done = runtime
            .unwrap()
            .block_on(until_saved(plays, version, &waits));
        (done, reads.get())
    }

    #[test]
    fn a_change_waits_for_the_player_to_go_and_for_what_the_game_saves_then() {
        let (done, reads) = waited(3, usize::MAX, 5);
        assert_eq!(done, Ok(()));
        assert!(reads > 5, "{reads}");
        let why = |given: (Result<(), Refusal>, u64)| format!("{:?}", given.0.unwrap_err());
        assert!(why(waited(usize::MAX, usize::MAX, 1)).contains("still there"));
        assert!(why(waited(1, 3, 1)).contains("joined again"));
        assert!(why(waited(1, usize::MAX, u64::MAX)).contains("goes on saving"));
    }
}
