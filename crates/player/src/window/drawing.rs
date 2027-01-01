//! Draws the loading and fault screens.

use placewright_render::Frame;
use placewright_view::empty_frame;
use placewright_view::join::Step;

use super::app::App;
use super::view::capture;
use crate::dev::replay::FrameClock;
use crate::screens::menu;
use crate::screens::screen::{self, Choice, Shown};
use crate::session::game::Game;
use crate::session::join::Fault;

impl App {
    /// The time to draw a screen that covers the picture at: the window's own clock's,
    /// or that of the core menu before it, where a recording's even frames took that
    /// further.
    fn screen_time(&mut self) -> f64 {
        self.over_time = self.over_time.max(self.opened.elapsed().as_secs_f64());
        self.over_time
    }

    /// Draws the loading screen on `step`, `share` of the way along if that is
    /// known, over `frame`.
    pub fn draw_loading(&mut self, step: Step, share: Option<f32>, frame: &Frame) {
        self.timings.step(step.words());
        self.draw_step(step, share);
        if let Some(view) = self.view.as_mut() {
            self.timings.part("draw", || view.renderer.render(frame));
        }
    }

    /// Lays the loading screen on `step` over the pictures from now on.
    pub fn draw_step(&mut self, step: Step, share: Option<f32>) {
        let time = self.screen_time();
        let Some(view) = self.view.as_mut() else {
            return;
        };
        let size = view.size();
        let name = &self.setup.name;
        self.timings.part("draw", || {
            view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
                screen::draw(ui, name, &Shown::Loading(step.words(), share), time)
            });
        });
    }

    /// Draws the fault screen, over the game if there is one. Returns the player's
    /// choice, if one was made.
    pub fn draw_failure(&mut self, fault: &Fault, game: Option<&mut Game>) -> Option<Choice> {
        let time = self.screen_time();
        let view = self.view.as_mut()?;
        let size = view.size();
        let name = &self.setup.name;
        let shown = Shown::Failed(fault, game.is_some());
        let choice = view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
            screen::draw(ui, name, &shown, time)
        });
        let frame = game.map_or_else(empty_frame, Game::still);
        view.renderer.render(&frame);
        if self.setup.hidden {
            if let Some(path) = &self.setup.screenshot {
                if let Err(error) = capture(view.renderer.as_mut(), &frame, path) {
                    eprintln!("placewright-player: {error}");
                }
            }
        }
        choice
    }

    /// Draws the core menu over the game, if the game has one and it looks different from
    /// when it was last drawn. Returns what the player chose in it.
    pub fn draw_menu(&mut self, clock: &FrameClock) -> Option<menu::Choice> {
        let real = self.opened.elapsed().as_secs_f64();
        self.over_time = clock.over(self.over_time, real);
        let time = self.over_time;
        let view = self.view.as_mut()?;
        let Some(menu) = &mut self.menu else {
            view.ui.forget();
            return None;
        };
        let size = view.size();
        let now = (size, menu.is_open(), menu.allowed());
        if !menu.is_open() && !view.ui.has_heard() && self.menu_drawn == Some(now) {
            return None;
        }
        self.menu_drawn = Some(now);
        let fullscreen = view.is_fullscreen();
        let corner = view.display.corner().map(|n| n / view.display.scale());
        let quality = self.automatic.chosen();
        self.timings.part("menu", || {
            view.ui.draw(view.renderer.as_mut(), size, time, |ui| {
                menu.show(ui, corner, fullscreen, quality)
            })
        })
    }

    /// Writes the loading screen as it is drawn over `frame`, if its picture was
    /// asked for and not yet taken.
    pub fn take_loading_screenshot(&mut self, frame: &Frame) {
        let (Some(path), Some(view)) = (self.setup.loading_screenshot.take(), self.view.as_mut())
        else {
            return;
        };
        if let Err(error) = capture(view.renderer.as_mut(), frame, &path) {
            eprintln!("placewright-player: {error}");
        }
    }
}
