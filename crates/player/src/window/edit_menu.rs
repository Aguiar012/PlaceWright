//! The system's menu for editing text, over the box that is typed in: in the game or on the
//! login screen. When it is up is [`EditMenu`]'s to say.
//!
//! [`EditMenu`]: crate::machine::edit_menu::EditMenu

use placewright_core::input::TouchPhase;
use placewright_gui::{word_at, Edit, Typed};
use winit::event::Touch;

use super::app::{App, Phase};
use crate::machine::edit_menu::{About, Asked, Order};
use crate::machine::program::IN_HAND;
use crate::machine::{hand, input};

impl App {
    /// Hears of a finger on the picture, whose pixels it is told in.
    pub fn touched(&mut self, touch: &Touch) {
        let Some(view) = self.view.as_ref().filter(|_| IN_HAND) else {
            return;
        };
        let at = view
            .display
            .to_game([touch.location.x as f32, touch.location.y as f32]);
        match input::phase(touch.phase) {
            TouchPhase::Began => {
                let now = self.opened.elapsed().as_secs_f64();
                self.edit_menu.touched(touch.id, at, now);
            }
            TouchPhase::Moved => self.edit_menu.moved(touch.id, at),
            TouchPhase::Ended | TouchPhase::Cancelled => self.edit_menu.lifted(touch.id),
        }
    }

    /// After a frame: selects the word under a finger that stays, and has the menu up, or
    /// gone.
    pub fn follow_edit_menu(&mut self) {
        if !IN_HAND {
            return;
        }
        let now = self.opened.elapsed().as_secs_f64();
        if let Some(at) = self.edit_menu.take_stayed(now) {
            if self.select_word(at) {
                self.edit_menu.open();
            }
        }
        let about = self.about_typed();
        match self.edit_menu.follow(about) {
            Some(Order::Show(about)) => hand::show_edit_menu(Some(about)),
            Some(Order::Hide) => hand::show_edit_menu(None),
            None => {}
        }
    }

    /// Selects the word where a finger came down, in the box that is typed in since. Says
    /// whether it is on one.
    fn select_word(&mut self, at: [f32; 2]) -> bool {
        match &mut self.phase {
            Phase::Playing(game) if game.shown => {
                let on = (game.client.runtime.gui()).is_typed_at(at, &|_, _| None);
                if on {
                    game.edit(&self.menu, Edit::Word(at));
                }
                on
            }
            Phase::LogIn(log_in) => {
                let Some(view) = &mut self.view else {
                    return false;
                };
                // The screen is laid out from the window's corner, and the game from its own.
                let scale = view.ui.scale();
                let at = view.display.to_picture(at).map(|n| n / scale);
                let form = &mut log_in.form;
                let Some(typed) = form.typed_at(view.ui.context(), at) else {
                    return false;
                };
                // The finger, which is still down, selects no more there.
                view.ui.let_go();
                let word = match form.is_hidden(view.ui.context()) {
                    true => 0..typed.text.len(),
                    false => word_at(&typed.text, typed.caret),
                };
                if !word.is_empty() {
                    form.edit(view.ui.context(), Edit::Select(word.start, word.end));
                }
                true
            }
            _ => false,
        }
    }

    /// The box that is typed in, for the menu.
    fn about_typed(&mut self) -> Option<About> {
        let view = self.view.as_ref()?;
        let in_game = matches!(self.phase, Phase::Playing(_));
        let (typed, [x, y, wide, high], editable, hidden) = match &mut self.phase {
            Phase::Playing(game) if game.shown => {
                let gui = game.client.runtime.gui();
                let entry = gui.entry()?;
                let caret = entry.caret?;
                (gui.typed_text()?, caret, entry.editable, false)
            }
            Phase::LogIn(log_in) => {
                let (_, kind, typed) = log_in.form.typed(view.ui.context())?;
                (typed, view.ui.caret()?, true, kind.is_secret())
            }
            _ => return None,
        };
        let corner = |at: [f32; 2]| {
            let on = match in_game {
                true => view.display.to_picture(at),
                false => at.map(|n| n * view.ui.scale()),
            };
            on.map(|n| n / view.share)
        };
        let ([left, top], [right, bottom]) = (corner([x, y]), corner([x + wide, y + high]));
        Some(About {
            typed: Typed {
                composing: None,
                ..typed
            },
            caret: [left, top, right, bottom],
            editable,
            hidden,
        })
    }

    /// Does what the player asked for in a menu of the system's. Nothing else reads the
    /// clipboard.
    pub fn edit_asked(&mut self, asked: Asked) {
        if asked == Asked::Gone {
            self.edit_menu.gone();
            return;
        }
        let Some(about) = self.about_typed() else {
            return;
        };
        let typed = &about.typed;
        let selected = typed.anchor.map(|anchor| {
            let range = anchor.min(typed.caret)..anchor.max(typed.caret);
            typed.text[range].to_owned()
        });
        let secret = match &self.phase {
            Phase::Playing(game) => {
                let entry = game.client.runtime.gui().entry();
                entry.is_some_and(|entry| entry.kind.is_secret())
            }
            _ => about.hidden,
        };
        let edit = match asked {
            Asked::SelectAll => Edit::Select(0, typed.text.len()),
            Asked::Cut | Asked::Copy => {
                let (Some(text), Some(clipboard), false) =
                    (selected, &mut self.clipboard, about.hidden)
                else {
                    return;
                };
                clipboard.put(&text, secret);
                self.edit_menu.close();
                match asked {
                    Asked::Cut => Edit::Cut,
                    _ => return,
                }
            }
            Asked::Paste => {
                let text = self.clipboard.as_mut().and_then(|board| board.text());
                self.edit_menu.close();
                match text {
                    Some(text) => Edit::Paste(text),
                    None => return,
                }
            }
            Asked::Gone => return,
        };
        match &mut self.phase {
            Phase::Playing(game) if game.shown => game.edit(&self.menu, edit),
            Phase::LogIn(log_in) => {
                if let Some(view) = &self.view {
                    log_in.form.edit(view.ui.context(), edit);
                }
            }
            _ => {}
        }
    }
}
