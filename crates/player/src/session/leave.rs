//! Leaving a game: the seat is given up once the client's connection has closed.

use std::time::{Duration, Instant};

use placewright_roles::{CoordinatorLink, GameId, ServerId, UserId};

use crate::host::CLOSING_TIME;

/// How often the run asks the coordinator, once the client has gone, whether it is done
/// with the seat.
const LEAVE_TURN: Duration = Duration::from_millis(5);

/// How long the run asks at most: the server's own limit for what the game does as it
/// closes, which a game that saves on a busy machine can use up, and as long again for
/// the server to hear that the player left and to end its last turn. A server begun for a
/// teleport hears nothing before its place is loaded, which takes a large one many seconds.
pub const LEAVE_TIME: Duration = CLOSING_TIME.saturating_mul(2);

/// Waits, once the client's connection has closed, until the coordinator is done
/// with the user's seat, as far as the player can see: with a coordinator in this
/// process, until it has heard from the server that the user left, and then until
/// that server, if it was asked to stop for it, has stopped.
pub fn leave(
    coordinator: &mut dyn CoordinatorLink,
    game: GameId,
    server: ServerId,
    user: UserId,
) -> Result<(), String> {
    let began = Instant::now();
    wait(
        || coordinator.poll_left(game, server, user),
        || began.elapsed(),
        || std::thread::sleep(LEAVE_TURN),
    )
}

/// Waits until `left`, a `turn` at a time, for [`LEAVE_TIME`] at most by `clock`.
fn wait(
    mut left: impl FnMut() -> bool,
    clock: impl Fn() -> Duration,
    turn: impl Fn(),
) -> Result<(), String> {
    while !left() {
        let waited = clock();
        if waited >= LEAVE_TIME {
            return Err(format!(
                "the game server had not finished {} seconds after the player left",
                waited.as_secs()
            ));
        }
        turn();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// Waits for a server that is done with the player after `takes`.
    fn waited(takes: Duration) -> Result<(), String> {
        let now = Cell::new(Duration::ZERO);
        let turn = || now.set(now.get() + Duration::from_millis(500));
        wait(|| now.get() >= takes, || now.get(), turn)
    }

    #[test]
    fn a_server_may_use_all_the_time_it_has_to_close() {
        // It hears of the leave late, closes for as long as it may, and its last turn is
        // a slow one.
        let slow = Duration::from_secs(10) + CLOSING_TIME + Duration::from_secs(5);
        assert_eq!(waited(slow), Ok(()));
        let words = waited(Duration::MAX).unwrap_err();
        assert!(words.contains("60 seconds"), "{words}");
    }
}
