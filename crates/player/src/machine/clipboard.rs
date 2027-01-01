//! The clipboard, for text.

#[cfg(not(target_os = "android"))]
use arboard::Clipboard as Text;
use placewright_gui::Clipboard;

/// The system's clipboard, and one of our own while the system gives none.
#[derive(Default)]
pub struct SystemClipboard {
    /// Opened when it is first used. A connection to the system that fails once is not
    /// tried again.
    system: Option<Option<Text>>,
    kept: String,
}

impl SystemClipboard {
    fn system(&mut self) -> Option<&mut Text> {
        self.system.get_or_insert_with(|| Text::new().ok()).as_mut()
    }
}

impl Clipboard for SystemClipboard {
    fn put(&mut self, text: &str) {
        let put = self.system().map(|system| system.set_text(text));
        if !matches!(put, Some(Ok(()))) {
            text.clone_into(&mut self.kept);
        }
    }

    fn text(&mut self) -> Option<String> {
        match self.system() {
            // One that holds a picture has no text to give.
            Some(system) => system.get_text().ok(),
            None => Some(self.kept.clone()),
        }
    }
}

/// Android's is not reached yet, so what is copied stays in the game.
#[cfg(target_os = "android")]
struct Text;

#[cfg(target_os = "android")]
impl Text {
    fn new() -> Result<Text, ()> {
        Err(())
    }

    fn set_text(&mut self, _: &str) -> Result<(), ()> {
        Err(())
    }

    fn get_text(&mut self) -> Result<String, ()> {
        Err(())
    }
}
