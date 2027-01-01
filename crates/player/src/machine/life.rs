//! Whether the player has the game in front of them, as the system says. On a computer a
//! game that is not looked at plays on; Android says when the player leaves the app, comes
//! back to it and is done with it, and waits a moment for the game to have taken that in.

/// What the system last said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Said {
    /// The app is in front, or was never anywhere else.
    Here,
    /// The player has left it. It may be ended from now on with no word.
    Away,
    /// It is being closed for good.
    Over,
}

#[cfg(not(target_os = "android"))]
pub use computer::{said, took};
#[cfg(target_os = "android")]
pub use phone::{said, took};

#[cfg(not(target_os = "android"))]
mod computer {
    use super::Said;

    pub fn said() -> Said {
        Said::Here
    }

    /// Says that all is saved for a player who is away.
    pub fn took() {}
}

/// `PlayerActivity` calls the functions at the end by their names, on the thread of the
/// system's own events. Each says it before the event itself goes to the game's thread,
/// whose loop that wakes.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod phone {
    use std::ffi::c_void;
    use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
    use std::time::Duration;

    use super::Said;

    /// How long the system's thread waits at most for the game to have saved. Android takes
    /// an app whose thread does not answer for some 5 seconds for one that hangs.
    const WAITS: Duration = Duration::from_secs(4);

    struct Life {
        said: Said,
        /// Whether the game has taken in that the player is away.
        took: bool,
    }

    static LIFE: Mutex<Life> = Mutex::new(Life {
        said: Said::Here,
        took: false,
    });
    static TOOK: Condvar = Condvar::new();

    fn life() -> MutexGuard<'static, Life> {
        LIFE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn say(said: Said) {
        let mut life = life();
        // Nothing comes after the end.
        if life.said != Said::Over {
            *life = Life { said, took: false };
        }
    }

    pub fn said() -> Said {
        life().said
    }

    /// Says that all is saved for a player who is away.
    pub fn took() {
        life().took = true;
        TOOK.notify_all();
    }

    // SAFETY of the names: they are made from that of the one class that has them.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_sayHere(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        say(Said::Here);
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_sayAway(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        say(Said::Away);
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_sayOver(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        say(Said::Over);
    }

    /// Waits until the game has saved what it had, once the player is away.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_waitUntilSaved(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        let busy = |life: &mut Life| life.said == Said::Away && !life.took;
        drop(TOOK.wait_timeout_while(life(), WAITS, busy));
    }
}
