//! What the client's player reads and types in the chat.

use placewright_chat::Seen;
use placewright_core::Value;
use placewright_gui::Carries;

use crate::Client;

/// How long a notification of what the game's host announced stays, in seconds.
const ANNOUNCED_FOR: f64 = 15.0;

impl Client {
    /// Shows the chat of the frame, and has the player type in it who asked to.
    pub(crate) fn chat(&mut self, passed: f64) {
        if self.player.is_none() {
            return;
        }
        let view = self.view();
        let seen = {
            let bar = self.runtime.has_top_bar();
            let gui = self.runtime.gui();
            Seen {
                size: view.size,
                camera: view.camera,
                focused: gui.focused(),
                touch: gui.surroundings.input == 2,
                taken: gui.taken_of_bar - self.chat_bar,
                bar,
            }
        };
        let asks = self.chat.frame(self.runtime.model(), &seen, passed);
        let announced = placewright_chat::take_announced(&self.runtime.model().borrow());
        for text in &announced {
            self.runtime.notify("Announcement", text, ANNOUNCED_FOR);
        }
        let mut gui = self.runtime.gui();
        gui.taken_of_bar = seen.taken + asks.takes;
        self.chat_bar = asks.takes;
        let Some(entry) = asks.focus else {
            return;
        };
        let mut model = self.runtime.model().borrow_mut();
        for fire in gui.capture(&mut model, entry) {
            let args = match fire.carries {
                Carries::Left { entered } => vec![Value::Bool(entered), Value::Nil],
                _ => Vec::new(),
            };
            model.fire_named(fire.target, fire.signal, &args);
        }
    }
}
