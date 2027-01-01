//! Emoji drawn by the system, where it draws them for an app: on Android, through the app's
//! activity.

use placewright_text::DrawEmoji;

/// What draws emoji with the system's font, if it can be asked to.
pub fn drawn() -> Option<Box<dyn DrawEmoji>> {
    #[cfg(target_os = "android")]
    return Some(Box::new(phone::SystemEmoji));
    #[cfg(not(target_os = "android"))]
    None
}

#[cfg(target_os = "android")]
mod phone {
    use jni::objects::JIntArray;
    use jni::{jni_sig, jni_str};
    use placewright_text::DrawEmoji;

    use crate::machine::hand;

    pub struct SystemEmoji;

    impl DrawEmoji for SystemEmoji {
        fn has(&mut self, emoji: &str) -> bool {
            let has = hand::with_activity(|env, activity| {
                let emoji = env.new_string(emoji)?;
                let of = jni_sig!((java.lang.String) -> jboolean);
                env.call_method(activity, jni_str!("hasEmoji"), of, &[(&emoji).into()])?
                    .z()
            });
            matches!(has, Some(Ok(true)))
        }

        fn draw(&mut self, emoji: &str, side: u32) -> Option<Vec<u8>> {
            let drawn = hand::with_activity(|env, activity| {
                let emoji = env.new_string(emoji)?;
                let of = jni_sig!((java.lang.String, jint) -> [jint]);
                let with = [(&emoji).into(), (side as i32).into()];
                let drawn = env
                    .call_method(activity, jni_str!("drawEmoji"), of, &with)?
                    .l()?;
                let drawn = env.cast_local::<JIntArray>(drawn)?;
                let mut colours = vec![0; drawn.len(env)?];
                drawn.get_region(env, 0, &mut colours)?;
                Ok(colours)
            });
            let rgba = |colour: i32| {
                let [alpha, red, green, blue] = colour.to_be_bytes();
                [red, green, blue, alpha]
            };
            Some(drawn?.ok()?.into_iter().flat_map(rgba).collect())
        }
    }
}
