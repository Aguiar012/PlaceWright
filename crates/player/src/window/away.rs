//! A player who leaves the app and comes back to it, as on a phone.
//!
//! The window's surface is the system's to take, so the drawing goes with it, and all the
//! device holds: an app that takes less memory is kept for longer. It is made again as after
//! a [lost device](super::restoring). A game played here stands still meanwhile, by its
//! [clock](placewright_native::clock::GameClock), with all it asked to have saved on the disk: the system may end the app
//! now with no word. One that goes on elsewhere without this player is stepped on unseen, so
//! that its connection is kept.

use std::time::{Duration, Instant};

use winit::event_loop::{ActiveEventLoop, ControlFlow};

use super::app::{App, Going, Phase};
use crate::machine::graphics::{Coming, Nowhere};
use crate::machine::life::{self, Said};
use crate::machine::log;

/// How long the game may take to have what it asked for saved.
const SAVING: Duration = Duration::from_secs(3);

/// A frame nobody sees lasts this long.
pub const UNSEEN_FRAME: Duration = Duration::from_millis(33);

/// How often a recorded leave looks whether it is over.
const TURN: Duration = Duration::from_millis(5);

/// Whether the player is away.
#[derive(Debug, Default)]
pub struct Away {
    /// Whether the system has taken the window's surface.
    pub window_taken: bool,
    /// When the player comes back, in recorded input that has them leave.
    pub until: Option<Instant>,
    /// Whether the window has taken in that the player is away.
    is: bool,
    /// Whether the game was made to stand still, or to be silent, and is not yet going on.
    held: bool,
}

impl Away {
    pub fn is(&self) -> bool {
        self.is
    }
}

impl App {
    /// Looks, before a turn, whether the player has left or is back. Says whether the turn
    /// has a frame.
    pub fn follow_player(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let said = life::said();
        if said == Said::Over {
            log::note("the app is closed");
            event_loop.exit();
            return false;
        }
        self.away.until = self.away.until.filter(|until| Instant::now() < *until);
        let recorded = self.away.until.is_some();
        let away = recorded || self.away.window_taken || said == Said::Away;
        if away != self.away.is {
            self.away.is = away;
            match away {
                true => self.go_away(),
                false => self.come_back(event_loop),
            }
        }
        if !away {
            if self.away.held && !self.restoring.is_going_on() {
                self.go_on();
            }
            return true;
        }
        self.hold();
        life::took();
        let stands = self.clock.stands();
        if stands && recorded {
            std::thread::sleep(TURN);
        } else if stands {
            // Nothing is left to do until the system says something.
            event_loop.set_control_flow(ControlFlow::Wait);
        }
        !stands
    }

    /// Lets go of the drawing, and of all the graphics device holds.
    fn go_away(&mut self) {
        log::note("the player left the app");
        if self.view.is_none() && self.opening.is_none() {
            // The device waits for a window.
            return;
        }
        self.let_go();
        if self.view.is_some() {
            self.restoring.away();
        }
        if let Some(game) = self.game_mut() {
            game.warmed = false;
        }
        self.last_shown = None;
    }

    /// Lets go of what draws to the window, and waits until nothing holds its surface.
    pub fn let_go(&mut self) {
        // A device on its way may hold it already.
        if let Some(coming) = self.graphics.take() {
            coming.stop();
        }
        if let Some(view) = &mut self.view {
            view.renderer = Box::new(Nowhere);
            view.beside = false;
        }
    }

    /// Has a game played here stand still with what it asked for saved, and any be silent.
    fn hold(&mut self) {
        self.away.held = true;
        if let Some(game) = self.game_mut() {
            game.client.pause_sound(true);
        }
        // A player who logs in may have left to do so elsewhere, and the login waits.
        let logs_in = matches!(self.phase, Phase::LogIn(_));
        if !self.stands_alone || logs_in || self.clock.stands() {
            return;
        }
        self.clock.stop();
        let began = Instant::now();
        match self.clock.until_at_rest(SAVING) {
            true => log::note(&format!(
                "the game stands still, all saved after {} ms",
                began.elapsed().as_millis()
            )),
            false => log::say("the player left before all the game asked for was saved"),
        }
    }

    /// Has the drawing made again. The game stands still until the picture is whole.
    fn come_back(&mut self, event_loop: &ActiveEventLoop) {
        log::note("the player is back");
        event_loop.set_control_flow(ControlFlow::Poll);
        self.going = Going::from_now();
        self.menu_drawn = None;
        let now = self.opened.elapsed().as_secs_f64();
        self.restoring.back(now);
        if self.opening.is_some() && self.graphics.is_none() {
            match Coming::start(self.setup.device) {
                Ok(coming) => self.graphics = Some(coming),
                Err(error) => {
                    self.failure = Some((error, false));
                    event_loop.exit();
                }
            }
        }
    }

    /// The player sees the game again, which goes on.
    pub fn go_on(&mut self) {
        self.away.held = false;
        self.clock.go();
        if let Some(game) = self.game_mut() {
            game.client.pause_sound(false);
        }
    }
}
