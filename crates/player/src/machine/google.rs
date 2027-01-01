//! Google's own picker of an account, on a device whose system has one: the player picks who
//! they are over the game, with no page in a browser. Android has it, as Credential Manager,
//! which `GoogleLogin.java` asks. It gives an ID token for the game's web client, as a page
//! is given, so a player is the same user wherever they play.
//!
//! The token, the nonce and Google's words for a failure, which may name the player, go into
//! no log.

use placewright_roles::Secret;

/// Why nothing was picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The player put the picker away.
    Cancelled,
    /// There is no Google account on the device that could be picked.
    NoAccount,
    /// The device has no Google services, or ones too old or turned off.
    NoServices,
    /// Google does not know the app by its id and the key it is signed with, or the web
    /// client is none of that project's.
    NotRegistered,
    /// Anything else, with Google's number for it if it gave one.
    Failed(Option<u32>),
}

/// What `GoogleLogin.java` says where there are no Google services.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const NO_SERVICES: &str = "no-services";

impl Why {
    /// What an exception of Credential Manager's means, by its type and its words. Google
    /// says most of it in the words alone, by a number in brackets.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    fn of(kind: &str, words: &str) -> Why {
        let low = words.to_ascii_lowercase();
        let number = number_in(words);
        // Google tells of an app it does not know in several ways: by its own number for it,
        // as an account that cannot be asked again, and as a player who cancelled.
        if number == Some(28444)
            || low.contains("developer console")
            || low.contains("reauth failed")
        {
            return Why::NotRegistered;
        }
        let ends = |with: &str| kind.ends_with(with);
        if kind == NO_SERVICES
            || ends("PROVIDER_CONFIGURATION_EXCEPTION")
            || ends("UNSUPPORTED_EXCEPTION")
        {
            Why::NoServices
        } else if ends("TYPE_USER_CANCELED") {
            Why::Cancelled
        } else if ends("TYPE_NO_CREDENTIAL") {
            Why::NoAccount
        } else {
            Why::Failed(number)
        }
    }

    /// What the player is told.
    pub fn words(&self) -> String {
        match self {
            Why::Cancelled => "The sign-in was not finished.".to_owned(),
            Why::NoAccount => "There is no Google account on this device to log in with. Add \
                               one in the device's settings, or log in another way."
                .to_owned(),
            Why::NoServices => "Google Login needs Google Play services, which this device \
                                lacks or has to update. Log in another way."
                .to_owned(),
            Why::NotRegistered => "Google does not let this app log you in. Its developer has \
                                   to register it with Google. Log in another way."
                .to_owned(),
            Why::Failed(number) => {
                let number = number.map_or_else(String::new, |number| format!(" ({number})"));
                format!("Google could not log you in{number}. Try again, or log in another way.")
            }
        }
    }
}

/// The last number in brackets, which is the closest Google comes to saying why: as
/// `16: [28434] ...`.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn number_in(words: &str) -> Option<u32> {
    let inside = words
        .split('[')
        .skip(1)
        .filter_map(|part| part.split_once(']'));
    inside.filter_map(|(number, _)| number.parse().ok()).last()
}

/// The way to the picker.
pub trait Picker {
    /// Opens it for the web client of this id. What is picked is signed by Google with the
    /// `nonce` in it.
    fn ask(&mut self, client: &str, nonce: &str);
    /// What came of it, once: an ID token, or why there is none.
    fn poll(&mut self) -> Option<Result<Secret, Why>>;
    /// Closes it. What it still says is not heard.
    fn stop(&mut self);
    /// Has the system forget who was picked, as the player logs off.
    fn forget(&mut self);
}

/// The system's picker, if it has one.
pub fn picker() -> Option<Box<dyn Picker>> {
    #[cfg(target_os = "android")]
    return Some(Box::<phone::SystemPicker>::default());
    #[cfg(not(target_os = "android"))]
    None
}

/// `GoogleLogin.java` is asked through the app's activity, on the system's own thread, and
/// calls the function at the end by its name.
#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod phone {
    use std::sync::{Mutex, PoisonError};

    use jni::objects::{JClass, JObject, JString};
    use jni::strings::JNIStr;
    use jni::{jni_sig, jni_str, Env, EnvUnowned, JValue};
    use placewright_roles::Secret;

    use super::{Picker, Why};
    use crate::machine::{hand, log};

    type Answer = Result<Secret, Why>;

    /// The answers that came, each with the number of its ask.
    static ANSWERS: Mutex<Vec<(i32, Answer)>> = Mutex::new(Vec::new());

    fn tell(ask: i32, answer: Answer) {
        let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
        answers.push((ask, answer));
    }

    #[derive(Default)]
    pub struct SystemPicker {
        /// The number of the last ask.
        last: i32,
        /// Whether its answer is waited for.
        waits: bool,
    }

    /// Calls a static function of `GoogleLogin`.
    fn call(
        does: impl FnOnce(&mut Env, &JClass, &JObject) -> jni::errors::Result<()>,
    ) -> jni::errors::Result<()> {
        hand::with_activity(|env, activity| {
            // The app's own classes are found by its own loader alone.
            let name = env.new_string("dev.placewright.player.GoogleLogin")?;
            let loader = env.get_object_class(activity)?.get_class_loader(env)?;
            let class = loader.load_class(env, name)?;
            does(env, &class, activity)
        })
        .unwrap_or(Err(jni::errors::Error::NullPtr("the app")))
    }

    impl Picker for SystemPicker {
        fn ask(&mut self, client: &str, nonce: &str) {
            self.last += 1;
            self.waits = true;
            let ask = self.last;
            let asked = call(|env, class, activity| {
                let (client, nonce) = (env.new_string(client)?, env.new_string(nonce)?);
                let sig = jni_sig!(
                    (android.app.Activity, jint, java.lang.String, java.lang.String) -> void
                );
                let with: [JValue; 4] = [
                    activity.into(),
                    ask.into(),
                    (&client).into(),
                    (&nonce).into(),
                ];
                let name: &JNIStr = jni_str!("ask");
                env.call_static_method(class, name, sig, &with).map(drop)
            });
            if let Err(error) = asked {
                log::say(&format!("Google's picker cannot be opened: {error}"));
                tell(ask, Err(Why::Failed(None)));
            }
        }

        fn poll(&mut self) -> Option<Answer> {
            let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
            let (_, answer) = answers
                .drain(..)
                .find(|(ask, _)| self.waits && *ask == self.last)?;
            self.waits = false;
            Some(answer)
        }

        fn stop(&mut self) {
            if std::mem::take(&mut self.waits) {
                let asked = call(|env, class, _| {
                    env.call_static_method(class, jni_str!("stop"), jni_sig!(() -> void), &[])
                        .map(drop)
                });
                if let Err(error) = asked {
                    log::say(&format!("Google's picker cannot be closed: {error}"));
                }
            }
        }

        fn forget(&mut self) {
            let asked = call(|env, class, activity| {
                let sig = jni_sig!((android.app.Activity) -> void);
                env.call_static_method(class, jni_str!("forget"), sig, &[activity.into()])
                    .map(drop)
            });
            if let Err(error) = asked {
                log::say(&format!(
                    "Google's picker cannot forget the player: {error}"
                ));
            }
        }
    }

    // SAFETY of the name: it is made from that of the one class that has it.
    #[no_mangle]
    extern "system" fn Java_dev_placewright_player_GoogleLogin_answer<'a>(
        mut env: EnvUnowned<'a>,
        _: JClass<'a>,
        ask: i32,
        token: JString<'a>,
        wrong: JString<'a>,
        words: JString<'a>,
    ) {
        let heard = env.with_env(|env| -> jni::errors::Result<Answer> {
            if !token.is_null() {
                return Ok(Ok(Secret(token.try_to_string(env)?)));
            }
            let text = |given: &JString| match given.is_null() {
                true => Ok(String::new()),
                false => given.try_to_string(env),
            };
            let (wrong, words) = (text(&wrong)?, text(&words)?);
            let why = Why::of(&wrong, &words);
            // Its type and its number, and not its words.
            let number = super::number_in(&words);
            log::say(&format!(
                "Google Login: {why:?}, {wrong}, number {number:?}"
            ));
            Ok(Err(why))
        });
        let answer = heard.into_outcome();
        tell(
            ask,
            match answer {
                jni::Outcome::Ok(answer) => answer,
                _ => Err(Why::Failed(None)),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPE: &str = "android.credentials.GetCredentialException.TYPE_";

    #[test]
    fn what_google_says_is_told_apart() {
        let of = |kind: &str, words: &str| Why::of(&format!("{TYPE}{kind}"), words);
        let cancelled = "activity is cancelled by the user.";
        assert_eq!(of("USER_CANCELED", cancelled), Why::Cancelled);
        assert_eq!(of("USER_CANCELED", ""), Why::Cancelled);
        assert_eq!(of("NO_CREDENTIAL", "No credentials"), Why::NoAccount);
        // An app Google does not know, in each way it says so.
        for (kind, words) in [
            ("USER_CANCELED", "[16] Account reauth failed."),
            (
                "UNKNOWN",
                "[28444] Developer console is not set up correctly.",
            ),
            ("NO_CREDENTIAL", "16: [28444] something"),
        ] {
            assert_eq!(of(kind, words), Why::NotRegistered, "{words}");
        }
        assert_eq!(of("UNKNOWN", "7: [28430] no"), Why::Failed(Some(28430)));
        assert_eq!(of("INTERRUPTED", "no number"), Why::Failed(None));
        assert_eq!(Why::of(NO_SERVICES, ""), Why::NoServices);
        let without = "androidx.credentials.TYPE_GET_CREDENTIAL_PROVIDER_CONFIGURATION_EXCEPTION";
        assert_eq!(Why::of(without, "no provider"), Why::NoServices);
    }

    #[test]
    fn a_player_is_told_what_to_do_and_never_googles_own_words() {
        let all = [
            Why::Cancelled,
            Why::NoAccount,
            Why::NoServices,
            Why::NotRegistered,
            Why::Failed(Some(7)),
        ];
        let said: Vec<_> = all.iter().map(Why::words).collect();
        for (at, words) in said.iter().enumerate() {
            assert!(!said[..at].contains(words) && !words.contains("  "));
        }
        assert!(said[4].contains("(7)"));
        assert_eq!(number_in("ada@example.com [a] [12"), None);
    }
}
