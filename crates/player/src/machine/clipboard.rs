//! The clipboard, for text.

#[cfg(not(target_os = "android"))]
use computer::Text;
#[cfg(target_os = "android")]
use phone::Text;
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
        self.system.get_or_insert_with(Text::open).as_mut()
    }
}

impl Clipboard for SystemClipboard {
    fn put(&mut self, text: &str, secret: bool) {
        let put = self.system().map(|system| system.put(text, secret));
        if put != Some(true) {
            text.clone_into(&mut self.kept);
        }
    }

    fn text(&mut self) -> Option<String> {
        match self.system() {
            // One that holds a picture has no text to give.
            Some(system) => system.text(),
            None => Some(self.kept.clone()),
        }
    }
}

#[cfg(not(target_os = "android"))]
mod computer {
    #[cfg(target_vendor = "apple")]
    use arboard::SetExtApple as _;
    #[cfg(target_os = "linux")]
    use arboard::SetExtLinux as _;
    #[cfg(windows)]
    use arboard::SetExtWindows as _;

    pub struct Text(arboard::Clipboard);

    impl Text {
        pub fn open() -> Option<Text> {
            arboard::Clipboard::new().ok().map(Text)
        }

        /// Whether it was put there.
        pub fn put(&mut self, text: &str, secret: bool) -> bool {
            let put = self.0.set();
            #[cfg(windows)]
            let put = match secret {
                true => put.exclude_from_cloud(),
                false => put,
            };
            let put = match secret {
                true => put.exclude_from_history(),
                false => put,
            };
            put.text(text).is_ok()
        }

        pub fn text(&mut self) -> Option<String> {
            self.0.get_text().ok()
        }
    }
}

/// Android's, through the app's activity. What is on it is never logged.
#[cfg(target_os = "android")]
mod phone {
    use jni::objects::JString;
    use jni::{jni_sig, jni_str};

    use crate::machine::{hand, log};

    pub struct Text;

    impl Text {
        pub fn open() -> Option<Text> {
            Some(Text)
        }

        /// Whether it was put there.
        pub fn put(&mut self, text: &str, secret: bool) -> bool {
            let put = hand::with_activity(|env, activity| {
                let text = env.new_string(text)?;
                let of = jni_sig!((java.lang.String, jboolean) -> void);
                let with = [(&text).into(), secret.into()];
                env.call_method(activity, jni_str!("copy"), of, &with)?;
                Ok(())
            });
            match put {
                Some(Ok(())) => true,
                _ => {
                    log::say("the text could not be copied");
                    false
                }
            }
        }

        pub fn text(&mut self) -> Option<String> {
            let text = hand::with_activity(|env, activity| {
                let of = jni_sig!(() -> java.lang.String);
                let text = env
                    .call_method(activity, jni_str!("pasted"), of, &[])?
                    .l()?;
                if text.is_null() {
                    return Ok(None);
                }
                let text = env.cast_local::<JString>(text)?;
                text.try_to_string(env).map(Some)
            });
            match text? {
                Ok(text) => text,
                Err(_) => {
                    log::say("the clipboard could not be read");
                    None
                }
            }
        }
    }
}
