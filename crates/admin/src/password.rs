//! The admin's user name and password: what they may be, and the hash kept of the
//! password, which is Argon2id in the PHC form.

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;

/// The fewest characters of a password, and the most bytes.
const SHORTEST: usize = 14;
const LONGEST: usize = 1024;
/// The most characters of a user name.
const LONGEST_NAME: usize = 64;

/// Common passwords that are long enough, in lower case, and lines everybody knows.
const COMMON: &[&str] = &[
    "allyourbasearebelongtous",
    "areyousureaboutthat",
    "correcthorsebatterystaple",
    "donttellanyone",
    "everythingisawesome",
    "ihavenopassword",
    "illbebackillbeback",
    "iloveyouforever",
    "iloveyousomuch",
    "incorrectpassword",
    "itsasecrettoeverybody",
    "jesuslovesyou",
    "keepcalmandcarryon",
    "maytheforcebewithyou",
    "mypasswordispassword",
    "neverforgetthis",
    "nevergonnagiveyouup",
    "onceuponatime",
    "onetwothreefourfive",
    "opensesameopensesame",
    "passwordmustbechanged",
    "pleaseletmein",
    "rememberthispassword",
    "thequickbrownfox",
    "thequickbrownfoxjumpsoverthelazydog",
    "thisisapassword",
    "thisismypassword",
    "thisisnotapassword",
    "tobeornottobe",
    "trustno1trustno1",
    "twinkletwinklelittlestar",
    "whatismypassword",
    "yourpasswordhere",
];

/// Words common passwords are made of.
const WORDS: &[&str] = &[
    "administrator",
    "placewright",
    "password",
    "passwort",
    "iloveyou",
    "sunshine",
    "princess",
    "football",
    "baseball",
    "superman",
    "starwars",
    "computer",
    "whatever",
    "trustno",
    "welcome",
    "letmein",
    "charlie",
    "michael",
    "jessica",
    "pokemon",
    "default",
    "changeme",
    "minecraft",
    "master",
    "monkey",
    "dragon",
    "shadow",
    "batman",
    "secret",
    "server",
    "summer",
    "winter",
    "spring",
    "autumn",
    "access",
    "passwd",
    "qwerty",
    "qwertz",
    "azerty",
    "asdfgh",
    "zxcvbn",
    "system",
    "admin",
    "login",
    "hello",
    "super",
    "guest",
    "temp",
    "test",
    "user",
    "root",
    "pass",
    "game",
    "love",
    "host",
    "panel",
    "my",
    "the",
    "is",
];

/// Keys and letters in a row.
const ROWS: &[&str] = &[
    "01234567890123456789",
    "abcdefghijklmnopqrstuvwxyz",
    "qwertyuiopasdfghjklzxcvbnm",
    "qwertzuiopasdfghjklyxcvbnm",
    "azertyuiopqsdfghjklmwxcvbn",
    "1qaz2wsx3edc4rfv5tgb6yhn7ujm8ik9ol0p",
    "1q2w3e4r5t6y7u8i9o0p",
    "!@#$%^&*()",
];

/// A user name with no space around it, if it may be one.
pub(crate) fn name(text: &str) -> Result<String, String> {
    let name = text.trim();
    let count = name.chars().count();
    if count == 0 || count > LONGEST_NAME || name.chars().any(char::is_control) {
        return Err(format!(
            "A user name has 1 to {LONGEST_NAME} characters, on one line."
        ));
    }
    Ok(name.to_owned())
}

/// Whether `password` may be the admin's, whose user name is `name`.
pub(crate) fn check(password: &str, name: &str) -> Result<(), String> {
    if password.chars().count() < SHORTEST {
        return Err(format!("A password has at least {SHORTEST} characters."));
    }
    if password.len() > LONGEST {
        return Err("That password is too long.".to_owned());
    }
    if is_common(password, name) {
        return Err(
            "That password is a common one, or made of common ones, which are tried first. \
             Three or four words that have nothing to do with each other are good."
                .to_owned(),
        );
    }
    Ok(())
}

fn is_common(password: &str, name: &str) -> bool {
    let chars: Vec<char> = password.to_lowercase().chars().collect();
    let plain: String = chars.iter().filter(|c| c.is_alphanumeric()).collect();
    let mut seen = chars.clone();
    seen.sort_unstable();
    seen.dedup();
    // The same few characters, or the same part again and again.
    let repeats = |unit: usize| (unit..chars.len()).all(|i| chars[i] == chars[i - unit]);
    if seen.len() < 5 || (1..=chars.len() / 2).any(repeats) {
        return true;
    }
    if COMMON.contains(&plain.as_str()) || all_in_rows(&chars) {
        return true;
    }
    let name = name.to_lowercase();
    let letters = |text: &str| -> String { text.chars().filter(|c| c.is_alphabetic()).collect() };
    // Digits at either end are digits, and not letters written so.
    let lower: String = chars.iter().collect();
    let inner = lower.trim_matches(|c: char| !c.is_alphabetic());
    let spoken: String = inner.chars().map(as_letter).collect();
    [letters(&plain), letters(&spoken)]
        .into_iter()
        .any(|text| is_made_of_words(&text, &name))
}

/// A letter for what is often written for it.
fn as_letter(c: char) -> char {
    match c {
        '0' => 'o',
        '1' | '!' => 'i',
        '3' => 'e',
        '4' | '@' => 'a',
        '5' | '$' => 's',
        '7' => 't',
        other => other,
    }
}

/// Whether the letters of a password are common words, or the user name, with at most
/// three letters besides.
fn is_made_of_words(letters: &str, name: &str) -> bool {
    let mut left = letters.to_owned();
    if name.chars().count() > 2 {
        left = left.replace(name, " ");
    }
    for word in WORDS {
        left = left.replace(word, " ");
    }
    left.chars().filter(|c| *c != ' ').count() <= 3
}

/// Whether all of it is runs of four or more keys or letters in a row, either way.
fn all_in_rows(chars: &[char]) -> bool {
    let rows: Vec<Vec<char>> = ROWS
        .iter()
        .flat_map(|row| [row.chars().collect(), row.chars().rev().collect()])
        .collect();
    let mut at = 0;
    while at < chars.len() {
        let rest = &chars[at..];
        let run = (4..=rest.len()).rev().find(|n| {
            rows.iter()
                .any(|row| row.windows(*n).any(|w| w == &rest[..*n]))
        });
        match run {
            Some(n) => at += n,
            // Up to three may end it.
            None => return at > 0 && rest.len() <= 3,
        }
    }
    true
}

/// The hash to keep of a password. It takes tens of milliseconds and megabytes, on
/// purpose.
pub(crate) fn hash(password: &str) -> Result<String, String> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|error| format!("there is no randomness: {error}"))?;
    Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("cannot hash the password: {error}"))
}

/// Whether a password is the one `kept` is the hash of.
pub(crate) fn is_right(password: &str, kept: &str) -> bool {
    password.len() <= LONGEST
        && Argon2::default()
            .verify_password(password.as_bytes(), kept)
            .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_or_common_password_is_refused() {
        assert!(check("thirteen-char", "admin").unwrap_err().contains("14"));
        for common in [
            "passwordpassword",
            "Password123456!",
            "P@ssw0rd1234567",
            "12345678901234",
            "98765432109876",
            "qwertyuiopasdf",
            "aaaaaaaaaaaaaaa",
            "abcabcabcabcabc",
            "Administrator2027",
            "adminadmin12345",
            "1qaz2wsx3edc4rfv",
            "correct horse battery staple",
            "This is my password",
            "Welcome-2027-01-01",
            "gamemaster-gamemaster2",
        ] {
            assert!(check(common, "gamemaster").is_err(), "{common}");
        }
        for good in [
            "heron lantern pistachio",
            "vU7#qz!Lw92-pKd",
            "nine green kettles hum",
        ] {
            assert_eq!(check(good, "admin"), Ok(()), "{good}");
        }
    }

    #[test]
    fn a_password_is_kept_as_an_argon2id_hash_that_only_it_fits() {
        let kept = hash("heron lantern pistachio").unwrap();
        assert!(
            kept.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{kept}"
        );
        assert_ne!(kept, hash("heron lantern pistachio").unwrap());
        assert!(is_right("heron lantern pistachio", &kept));
        assert!(!is_right("heron lantern pistachia", &kept));
        assert!(!is_right("heron lantern pistachio", "damaged"));
    }

    #[test]
    fn a_user_name_is_one_line_of_text() {
        assert_eq!(name(" Ada Lovelace "), Ok("Ada Lovelace".to_owned()));
        for wrong in ["", "  ", "a\nb", &"a".repeat(65)] {
            assert!(name(wrong).is_err(), "{wrong:?}");
        }
    }
}
