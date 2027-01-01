//! What a device held in the hand has that a computer has not: a camera in its screen, a way
//! it is held, a Back button, and a keyboard that comes up on the screen and keeps what is
//! typed itself.

use placewright_gui::{ReturnKey, TextKind, Typed};

use super::edit_menu::{About, Asked};

/// What the player pressed that no key tells of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum Press {
    /// The system's Back button, or a swipe that stands for it.
    Back,
    /// The return key of the keyboard on the screen.
    Return,
    /// Something in the system's menu for a box, or the keyboard's own.
    Edit(Asked),
}

/// What a box that is typed in is like, for the keyboard to suit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub struct Like {
    pub kind: TextKind,
    pub return_key: ReturnKey,
    pub multi_line: bool,
}

/// A place in a text counted as Java counts, in units of UTF-16, from one in bytes.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn to_units(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    text[..at].encode_utf16().count()
}

/// The other way round. A place inside a letter is before it, and one past the end at it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn to_bytes(text: &str, units: usize) -> usize {
    let mut passed = 0;
    for (at, letter) in text.char_indices() {
        passed += letter.len_utf16();
        if passed > units {
            return at;
        }
    }
    text.len()
}

/// Two texts with their carets and selections, whatever of them is still being composed.
fn is_same(one: &Typed, other: &Typed) -> bool {
    (&one.text, one.caret, one.anchor) == (&other.text, other.caret, other.anchor)
}

/// Keeps the text of the box being typed in and the system's own copy of it the same.
#[derive(Debug, Default)]
pub struct Kept {
    /// What the system has, as far as it was told or said.
    has: Option<Typed>,
    /// What it had before, which it may say again until it has that: it is told on a thread of
    /// its own.
    had: Vec<Typed>,
}

impl Kept {
    /// What the player made of the text since it was last asked, if anything.
    pub fn take(&mut self) -> Option<Typed> {
        self.has.as_ref()?;
        self.heard(typed()?)
    }

    fn heard(&mut self, now: Typed) -> Option<Typed> {
        let has = self.has.as_ref() == Some(&now);
        if !has && self.had.contains(&now) {
            return None;
        }
        self.had.clear();
        if has {
            return None;
        }
        self.has = Some(now.clone());
        Some(now)
    }

    /// Tells the system of the box as it is now, where that is not as the system has it: a
    /// box newly typed in, one a script wrote to, or one whose caret was moved by a tap.
    pub fn keep(&mut self, like: Like, now: Option<&Typed>, fresh: bool) {
        let Some(now) = now else {
            *self = Self::default();
            return;
        };
        if fresh || self.has.is_none() {
            suit(like);
        } else if self.has.as_ref().is_some_and(|has| is_same(has, now)) {
            return;
        }
        let now = Typed {
            composing: None,
            ..now.clone()
        };
        set_typed(&now);
        self.had.extend(self.has.replace(now));
    }
}

#[cfg(not(target_os = "android"))]
pub use computer::{beyond, covered, show_edit_menu, take_presses, turn};
#[cfg(not(target_os = "android"))]
use computer::{set_typed, suit, typed};
#[cfg(target_os = "android")]
pub use phone::{
    beyond, covered, hold, show_edit_menu, show_keyboard, take_presses, turn, with_activity,
};
#[cfg(target_os = "android")]
use phone::{set_typed, suit, typed};

/// A computer has none of it.
#[cfg(not(target_os = "android"))]
mod computer {
    use super::{About, Like, Press, Typed};

    pub fn beyond() -> [f32; 4] {
        [0.0; 4]
    }

    pub fn covered() -> f32 {
        0.0
    }

    pub fn take_presses() -> Vec<Press> {
        Vec::new()
    }

    pub fn turn(_: u32) {}

    pub fn typed() -> Option<Typed> {
        None
    }

    pub fn set_typed(_: &Typed) {}

    pub fn suit(_: Like) {}

    pub fn show_edit_menu(_: Option<&About>) {}
}

/// Android has it through the app's activity. `PlayerActivity` calls the functions at the
/// end by their names, on the thread of the system's own events.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod phone {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::{Mutex, OnceLock, PoisonError};

    use jni::objects::JObject;
    use jni::{jni_sig, jni_str, Env, JValue, JavaVM};
    use placewright_gui::{ReturnKey, TextKind, Typed};
    use winit::platform::android::activity::input::{
        ImeOptions, InputType, TextInputAction, TextInputState, TextSpan,
    };
    use winit::platform::android::activity::{AndroidApp, InsetType};

    use super::{to_bytes, to_units, About, Asked, Like, Press};
    use crate::machine::log;

    static APP: OnceLock<AndroidApp> = OnceLock::new();
    static PRESSES: Mutex<Vec<Press>> = Mutex::new(Vec::new());
    /// The way the screen was last asked to be held.
    static HELD: AtomicI32 = AtomicI32::new(SENSOR_LANDSCAPE);

    // Of `ActivityInfo`. The first is what the manifest says.
    const SENSOR_LANDSCAPE: i32 = 6;
    /// With the bottom of the device on the right of the screen, and on its left.
    const LANDSCAPE: i32 = 0;
    const REVERSE_LANDSCAPE: i32 = 8;
    const PORTRAIT: i32 = 1;
    const USER: i32 = 2;

    /// Keeps the app, which all of this asks.
    pub fn hold(app: AndroidApp) {
        let _ = APP.set(app);
    }

    /// Runs `ask` with the app's activity, from any thread. None before there is one.
    pub fn with_activity<T>(
        ask: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>,
    ) -> Option<jni::errors::Result<T>> {
        let app = APP.get()?;
        // SAFETY: both are the app's own, which live as long as the process.
        let (vm, activity) = unsafe {
            let vm = JavaVM::from_raw(app.vm_as_ptr().cast());
            (vm, app.activity_as_ptr() as jni::sys::jobject)
        };
        Some(vm.attach_current_thread(|env| {
            // SAFETY: the app keeps the reference, and a cast lets go of nothing.
            let activity = unsafe { env.as_cast_raw::<JObject>(&activity)? };
            ask(env, &activity)
        }))
    }

    /// How much of the window is no place for the interface, left, above, right and below,
    /// in its pixels: beside a camera in the screen, and under a bar of the system's while
    /// one is there to stay.
    pub fn beyond() -> [f32; 4] {
        let Some(app) = APP.get() else {
            return [0.0; 4];
        };
        let mut most = [0; 4];
        for kind in [InsetType::DisplayCutout, InsetType::SystemBars] {
            if let Some(rect) = app.window_insets(kind) {
                let sides = [rect.left, rect.top, rect.right, rect.bottom];
                most = [0, 1, 2, 3].map(|side| most[side].max(sides[side]));
            }
        }
        most.map(|side| side as f32)
    }

    /// How much of the window the keyboard covers, in pixels from its bottom.
    pub fn covered() -> f32 {
        let insets = APP.get().and_then(|app| app.window_insets(InsetType::Ime));
        insets.map_or(0.0, |rect| rect.bottom.max(0) as f32)
    }

    fn presses() -> std::sync::MutexGuard<'static, Vec<Press>> {
        PRESSES.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn take_presses() -> Vec<Press> {
        std::mem::take(&mut *presses())
    }

    /// Has the screen held as a `ScreenOrientation` of this number says.
    pub fn turn(orientation: u32) {
        let way = match orientation {
            0 => REVERSE_LANDSCAPE,
            1 => LANDSCAPE,
            2 => SENSOR_LANDSCAPE,
            3 => PORTRAIT,
            // As the player holds it, and as their own lock of it says.
            _ => USER,
        };
        if HELD.swap(way, Ordering::Relaxed) == way {
            return;
        }
        let asked = with_activity(|env, activity| {
            let of = jni_sig!((jint) -> void);
            env.call_method(activity, jni_str!("turn"), of, &[way.into()])?;
            Ok(())
        });
        if let Some(Err(error)) = asked {
            log::say(&format!("the screen cannot be turned: {error}"));
        }
    }

    pub fn show_keyboard(up: bool) {
        if let Some(app) = APP.get() {
            match up {
                true => app.show_soft_input(false),
                false => app.hide_soft_input(false),
            }
        }
    }

    pub fn typed() -> Option<Typed> {
        let state = APP.get()?.text_input_state();
        let place = |units: usize| to_bytes(&state.text, units);
        let (start, end) = (place(state.selection.start), place(state.selection.end));
        let composing = state.compose_region;
        let composing = composing.map(|span| (place(span.start), place(span.end)));
        Some(Typed {
            caret: end,
            anchor: (start != end).then_some(start),
            composing: composing.filter(|(from, to)| from < to),
            text: state.text,
        })
    }

    pub fn set_typed(now: &Typed) {
        let Some(app) = APP.get() else {
            return;
        };
        let end = to_units(&now.text, now.caret);
        let start = now.anchor.map_or(end, |at| to_units(&now.text, at));
        app.set_text_input_state(TextInputState {
            text: now.text.clone(),
            selection: TextSpan { start, end },
            compose_region: None,
        });
    }

    /// Has the keyboard be one for such a box.
    pub fn suit(like: Like) {
        let Some(app) = APP.get() else {
            return;
        };
        let text = InputType::TYPE_CLASS_TEXT;
        let plain = text | InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        let secret = text | InputType::TYPE_TEXT_VARIATION_PASSWORD;
        let shown = text | InputType::TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
        let mut kind = match like.kind {
            TextKind::Default => {
                text | InputType::TYPE_TEXT_FLAG_AUTO_CORRECT
                    | InputType::TYPE_TEXT_FLAG_CAP_SENTENCES
            }
            TextKind::NoSuggestions | TextKind::Username | TextKind::AlphanumericCode => plain,
            TextKind::Number | TextKind::OneTimePassword => InputType::TYPE_CLASS_NUMBER,
            TextKind::Email => text | InputType::TYPE_TEXT_VARIATION_EMAIL_ADDRESS,
            TextKind::Phone => InputType::TYPE_CLASS_PHONE,
            TextKind::Password | TextKind::NewPassword => secret,
            TextKind::PasswordShown | TextKind::NewPasswordShown => shown,
        };
        let action = match like.return_key {
            _ if like.multi_line => TextInputAction::None,
            ReturnKey::Default | ReturnKey::Done => TextInputAction::Done,
            ReturnKey::Go => TextInputAction::Go,
            ReturnKey::Next => TextInputAction::Next,
            ReturnKey::Search => TextInputAction::Search,
            ReturnKey::Send => TextInputAction::Send,
        };
        // The keyboard leaves the game in sight, and shows no box of its own over it.
        let mut options = ImeOptions::IME_FLAG_NO_FULLSCREEN | ImeOptions::IMG_FLAG_NO_EXTRACT_UI;
        if like.multi_line {
            kind |= InputType::TYPE_TEXT_FLAG_MULTI_LINE;
            options |= ImeOptions::IME_FLAG_NO_ENTER_ACTION;
        }
        app.set_ime_editor_info(kind, action, options);
    }

    /// Has the system's menu for a box up by its caret, or gone.
    pub fn show_edit_menu(about: Option<&About>) {
        let asked = with_activity(|env, activity| {
            let Some(about) = about else {
                env.call_method(
                    activity,
                    jni_str!("hideEditMenu"),
                    jni_sig!(() -> void),
                    &[],
                )?;
                return Ok(());
            };
            let [left, top, right, bottom] = about.caret.map(|n| n.round() as i32);
            let selected = about.typed.anchor.is_some();
            let all = about
                .typed
                .anchor
                .map_or(0, |anchor| anchor.abs_diff(about.typed.caret))
                == about.typed.text.len();
            let of = jni_sig!(
                (jint, jint, jint, jint, jboolean, jboolean, jboolean, jboolean) -> void
            );
            let with: [JValue; 8] = [
                left.into(),
                top.into(),
                right.into(),
                bottom.into(),
                (!all).into(),
                (selected && about.editable && !about.hidden).into(),
                (selected && !about.hidden).into(),
                about.editable.into(),
            ];
            env.call_method(activity, jni_str!("showEditMenu"), of, &with)?;
            Ok(())
        });
        if let Some(Err(error)) = asked {
            log::say(&format!("the menu for text cannot be shown: {error}"));
        }
    }

    // SAFETY of the names: they are made from that of the one class that has them.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_pressBack(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        presses().push(Press::Back);
    }

    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_PlayerActivity_pressReturn(
        _: *mut c_void,
        _: *mut c_void,
    ) {
        presses().push(Press::Return);
    }

    /// By the numbers in `EditMenu.java`.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_EditMenu_asked(
        _: *mut c_void,
        _: *mut c_void,
        what: i32,
    ) {
        presses().push(Press::Edit(match what {
            0 => Asked::SelectAll,
            1 => Asked::Cut,
            2 => Asked::Copy,
            3 => Asked::Paste,
            _ => Asked::Gone,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_counted_as_java_counts_them_and_back() {
        // Of 1, 2, 3 and 4 bytes, and of 1, 1, 1 and 2 units.
        let text = "aé€😀b";
        for (bytes, units) in [(0, 0), (1, 1), (3, 2), (6, 3), (10, 5), (11, 6)] {
            assert_eq!(to_units(text, bytes), units);
            assert_eq!(to_bytes(text, units), bytes);
        }
        // In the middle of a letter, and past the end.
        assert_eq!(to_units(text, 8), 3);
        assert_eq!(to_bytes(text, 4), 6);
        assert_eq!(to_bytes(text, 99), 11);
        assert_eq!(to_units(text, 99), 6);
    }

    #[test]
    fn what_is_still_composed_makes_no_other_text() {
        let typed = |composing| Typed {
            text: "hello".to_owned(),
            caret: 5,
            anchor: None,
            composing,
        };
        assert!(is_same(&typed(None), &typed(Some((0, 5)))));
        let moved = Typed {
            caret: 2,
            ..typed(None)
        };
        assert!(!is_same(&typed(None), &moved));
    }

    #[test]
    fn what_the_system_had_before_it_was_told_is_not_taken_from_it() {
        let like = Like {
            kind: TextKind::Default,
            return_key: ReturnKey::Default,
            multi_line: false,
        };
        let at = |caret| Typed {
            text: "hello".to_owned(),
            caret,
            ..Typed::default()
        };
        let mut kept = Kept::default();
        for caret in [1, 2, 3] {
            kept.keep(like, Some(&at(caret)), false);
        }
        for late in [1, 2, 3] {
            assert_eq!(kept.heard(at(late)), None);
        }
        // From then on it is the player who goes back there.
        assert_eq!(kept.heard(at(1)), Some(at(1)));
        assert_eq!(kept.heard(at(1)), None);
    }
}
