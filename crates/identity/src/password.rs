//! Emails, user names and passwords, and the hash kept of a password: Argon2id, in the
//! PHC form, which names its own parameters, so stronger ones can be used later and the
//! old hashes still checked.

use std::sync::OnceLock;

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use placewright_roles::{LoginRefusal, Secret};

/// The fewest and the most characters of a password. **Proposed.**
const SHORTEST: usize = 8;
const LONGEST: usize = 128;
/// The most characters of an email.
const LONGEST_EMAIL: usize = 254;

/// The bytes of a password's salt.
pub(crate) const SALT_LEN: usize = 16;

/// An email as it is looked up: with no space around it and in lower case, so that a
/// player who types a capital is the same one.
pub(crate) fn email(text: &str) -> Result<String, LoginRefusal> {
    let email = text.trim().to_lowercase();
    let fits = email.chars().count() <= LONGEST_EMAIL
        && !email.contains(|c: char| c.is_whitespace() || c.is_control());
    match email.split_once('@') {
        Some((name, host))
            if fits && !name.is_empty() && !host.is_empty() && !host.contains('@') =>
        {
            Ok(email)
        }
        _ => Err(LoginRefusal::BadEmail),
    }
}

/// Whether a user name may be registered: 3 to 20 letters, digits and underscores, as on
/// Roblox.
pub(crate) fn check_name(name: &str) -> Result<(), LoginRefusal> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if (3..=20).contains(&name.len()) && name.chars().all(plain) {
        Ok(())
    } else {
        Err(LoginRefusal::BadName)
    }
}

/// Whether a password may be registered.
pub(crate) fn check(password: &Secret) -> Result<(), LoginRefusal> {
    match password.0.chars().count() {
        0..SHORTEST => Err(LoginRefusal::ShortPassword),
        SHORTEST..=LONGEST => Ok(()),
        _ => Err(LoginRefusal::LongPassword),
    }
}

/// The hash to keep of a password. It takes tens of milliseconds and megabytes, on
/// purpose.
pub(crate) fn hash(password: &Secret, salt: &[u8; SALT_LEN]) -> Result<String, String> {
    Argon2::default()
        .hash_password_with_salt(password.0.as_bytes(), salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("cannot hash the password: {error}"))
}

/// Whether a password is the one `kept` is the hash of. With none kept it takes as long
/// and is not, so that how long it takes does not tell which emails are registered.
pub(crate) fn is_right(password: &Secret, kept: Option<&str>) -> bool {
    static NOBODYS: OnceLock<String> = OnceLock::new();
    if password.0.chars().count() > LONGEST {
        return false;
    }
    let nobodys = || hash(&Secret("nobody's".to_owned()), &[0; SALT_LEN]).unwrap_or_default();
    let against = kept.unwrap_or_else(|| NOBODYS.get_or_init(nobodys));
    // The comparison of the two hashes takes as long wherever they differ.
    let right = Argon2::default().verify_password(password.0.as_bytes(), against);
    right.is_ok() && kept.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> Secret {
        Secret(text.to_owned())
    }

    #[test]
    fn a_password_is_kept_as_an_argon2id_hash_that_only_it_fits() {
        let kept = hash(&secret("correct horse"), &[5; SALT_LEN]).unwrap();
        assert!(
            kept.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{kept}"
        );
        assert!(is_right(&secret("correct horse"), Some(&kept)));
        assert!(!is_right(&secret("correct horsf"), Some(&kept)));
        assert!(!is_right(&secret("nobody's"), None));
        assert!(!is_right(&secret("correct horse"), Some("damaged")));
        assert_eq!(check(&secret("1234567")), Err(LoginRefusal::ShortPassword));
        assert_eq!(check(&secret(&"é".repeat(LONGEST))), Ok(()));
        assert!(check(&secret(&"é".repeat(LONGEST + 1))).is_err());
    }

    #[test]
    fn emails_are_looked_up_in_one_form_and_names_are_plain() {
        assert_eq!(email(" Ada@Example.COM "), Ok("ada@example.com".to_owned()));
        for wrong in ["", "ada", "@b", "a@", "a@b@c", "a b@c", "a@b\n.c"] {
            assert_eq!(email(wrong), Err(LoginRefusal::BadEmail), "{wrong:?}");
        }
        assert!(check_name("Ada_99").is_ok());
        for wrong in ["", "ab", "a b c", "Adà99", &"a".repeat(21)] {
            assert_eq!(check_name(wrong), Err(LoginRefusal::BadName), "{wrong:?}");
        }
    }
}
