//! What a player plays on, as far as it decides how they may pay.

/// What a client runs on. It is the client's own word, given as it joins: one that lies is
/// shown another way to pay, and is given nothing by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    /// A program of a computer's own.
    Desktop,
    /// A page, on a computer or on a phone.
    Browser,
    /// An app on Android.
    Android,
}

impl Platform {
    const ALL: [Platform; 3] = [Platform::Desktop, Platform::Browser, Platform::Android];

    /// The one this program was built for.
    pub const fn here() -> Platform {
        if cfg!(target_arch = "wasm32") {
            Platform::Browser
        } else if cfg!(target_os = "android") {
            Platform::Android
        } else {
            Platform::Desktop
        }
    }

    /// Its number, as a client says it.
    pub fn code(self) -> u8 {
        match self {
            Platform::Desktop => 0,
            Platform::Browser => 1,
            Platform::Android => 2,
        }
    }

    pub fn of_code(code: u8) -> Option<Platform> {
        Platform::ALL.into_iter().find(|one| one.code() == code)
    }

    /// Where a player on it is, in the words a player reads: `Nothing can be bought ...`.
    pub fn words(self) -> &'static str {
        match self {
            Platform::Desktop => "on a computer",
            Platform::Browser => "in a browser",
            Platform::Android => "on Android",
        }
    }
}
