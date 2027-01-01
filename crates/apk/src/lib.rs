//! Makes a game's Android outputs from a prebuilt template, in Rust alone: an APK to
//! install directly, and a bundle (AAB) to upload to Google Play. The template is the
//! player built for Android, and holds both forms of what differs between the two; the
//! game's id, name, version, icon and pack are put in, and the result is signed.
//!
//! What a template holds and how the player finds the pack are in `.claude/docs/android.md`.
//! A pack is copied a piece at a time. The same input and key give the same bytes.

mod bundle;
mod check;
mod chunks;
mod der;
mod icon;
mod key;
mod make;
mod manifest;
mod proto;
mod read;
mod signing;
mod zip;

pub use check::{check_id, check_version_code, LARGEST_VERSION_CODE};
pub use icon::SMALLEST as SMALLEST_ICON;
pub use key::{Fingerprints, SigningKey, CERTIFICATE_FILE, PRIVATE_FILE};
pub use make::{write_aab, write_apk, PACK, PIECES};
pub use read::{fits, read_bundle, BundleInfo};

/// What Android and Google Play know a game by.
#[derive(Clone, Copy, Debug)]
pub struct App<'a> {
    /// The app id, as `com.studio.mygame`. It can never change once published.
    pub id: &'a str,
    /// The name under the icon.
    pub label: &'a str,
    /// A whole number that goes up with each release.
    pub version_code: u32,
    /// The version players are shown, as `1.2.0`.
    pub version_name: &'a str,
    /// A square PNG, of 512 pixels a side or more to be sharp on every phone. Without one
    /// the template's own stays.
    pub icon: Option<&'a [u8]>,
}

/// A game to put in the template.
#[derive(Clone, Copy, Debug)]
pub struct Game<'a> {
    pub app: App<'a>,
    /// Its pack, as one file.
    pub pack: &'a std::path::Path,
    /// Small files the player reads beside the pack, as `join.toml`, by name.
    pub files: &'a [(&'a str, &'a [u8])],
}
