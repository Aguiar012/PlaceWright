//! A graphics device that was lost: the drawing made again in the same window while the game
//! goes on. When that is, and when it is given up, is [`placewright_view::Restoring`]'s.

use placewright_view::join::Step;
use winit::event_loop::ActiveEventLoop;

use super::app::{App, Phase};
use crate::machine::graphics::{Coming, Nowhere, Taken};
use crate::machine::log;
use crate::session::game::Game;

impl App {
    /// The time on the window's own clock, in seconds.
    fn clock(&self) -> f64 {
        self.opened.elapsed().as_secs_f64()
    }

    /// Looks before a frame whether the drawing has stopped, and takes making it again a step
    /// on. Says whether the run goes on.
    pub fn restore(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let now = self.clock();
        let stopped = self.view.as_ref().and_then(|view| view.renderer.stopped());
        let gives_up = match stopped {
            Some(why) => self.lost(why, now),
            None if self.restoring.is_making() => self.remake(now),
            None => None,
        };
        let Some(why) = gives_up else {
            return true;
        };
        // Nothing can be drawn to say so: the message box does.
        let words = format!("Nothing more can be drawn, so the game had to close: {why}.");
        self.failure = Some((words, false));
        event_loop.exit();
        false
    }

    /// Lets go of a renderer that has stopped. Gives why the drawing is given up, if it is.
    fn lost(&mut self, why: String, now: f64) -> Option<String> {
        if !self.restoring.lost(now) {
            return Some(format!("{why}, again and again"));
        }
        log::say(&format!("the drawing stopped and is made again: {why}"));
        log::went_on();
        if let Some(view) = &mut self.view {
            // The window can be drawn to by another only once this one is gone.
            view.renderer = Box::new(Nowhere);
            view.beside = false;
        }
        if let Some(game) = self.game_mut() {
            game.warmed = false;
        }
        self.last_shown = None;
        None
    }

    /// Makes a device again, and draws with it once it is there. Gives why the drawing is given
    /// up, if it is.
    fn remake(&mut self, now: f64) -> Option<String> {
        let view = self.view.as_ref()?;
        let (window, size) = (view.window.clone(), view.size());
        if self.graphics.is_none() {
            if !self.restoring.is_due(now) {
                return None;
            }
            match Coming::start(self.setup.device) {
                Ok(coming) => self.graphics = Some(coming),
                Err(why) => return self.remake_failed(why, now),
            }
        }
        let attached = match self.graphics.as_mut()?.take(&window, size) {
            Ok(Taken::Waiting) => return None,
            Ok(Taken::Attached(attached, _)) => attached,
            Err(why) => return self.remake_failed(why, now),
        };
        self.graphics = None;
        let (mut renderer, beside) = self.renderer(*attached, &window);
        // The window may have come to another size meanwhile.
        let [width, height] = self.view.as_ref()?.size();
        renderer.resize(width, height);
        if let Some(game) = self.game_mut() {
            game.world.renew(renderer.as_ref());
        }
        if let Some(view) = &mut self.view {
            view.renderer = renderer;
            if self.loses_again {
                view.renderer.lose(false);
            }
            view.beside = beside;
            view.ui.renew();
        }
        self.menu_drawn = None;
        self.restoring.made();
        None
    }

    fn remake_failed(&mut self, why: String, now: f64) -> Option<String> {
        self.graphics = None;
        log::note(&format!("the graphics device cannot be made again: {why}"));
        (!self.restoring.failed(now)).then_some(why)
    }

    /// Covers the game's picture while it is not whole. Says whether it does.
    pub fn cover(&mut self) -> bool {
        let covers = self.restoring.is_going_on();
        if covers {
            self.draw_step(Step::RestoringGraphics, None);
        }
        covers
    }

    /// Looks after a frame whether the picture is whole again, and uncovers it.
    pub fn restored(&mut self) {
        let now = self.clock();
        let shown = |game: &Game| game.shown;
        let world = match &self.phase {
            Phase::Playing(game) if shown(game) => Some(&game.world),
            _ => None,
        };
        let is_playing = world.is_some();
        let Some(took) = self.restoring.look(world, now) else {
            return;
        };
        log::say(&format!("the drawing was made again in {took:.2} s"));
        if let Some(view) = self.view.as_mut().filter(|_| is_playing) {
            view.renderer.set_overlay(Default::default());
        }
        self.menu_drawn = None;
    }
}
