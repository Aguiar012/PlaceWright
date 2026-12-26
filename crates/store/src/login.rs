//! A native client's login, kept in a file between runs and protected as the guest key
//! is: see [`crate::key`]. Two lines: `placewright login 1 dpapi-user` or `placewright
//! login 1 plain`, then what is kept in hexadecimal digits.

use std::path::{Path, PathBuf};

use placewright_login::{from_text, to_text, LoginStore};
use placewright_native::files::make_folder;
use placewright_roles::{hex, EnterAs};

use crate::key::{line, replace_secret, Protection, WRITTEN};

/// The start of the file's first line: the form and its version.
const HEADER: &str = "placewright login 1";

/// The login kept in one file. One that cannot be read is as none: the player logs in
/// again, and it is written over.
#[derive(Clone, Debug)]
pub struct LoginFile {
    path: PathBuf,
}

impl LoginFile {
    pub fn new(path: impl Into<PathBuf>) -> LoginFile {
        LoginFile { path: path.into() }
    }
}

fn encode(text: &str) -> Result<Vec<u8>, String> {
    let payload = match WRITTEN {
        Protection::Plain => text.as_bytes().to_vec(),
        Protection::DpapiUser => wrap(text.as_bytes())?,
    };
    let name = WRITTEN.name();
    Ok(format!("{HEADER} {name}\n{}\n", hex::encode(&payload)).into_bytes())
}

fn decode(text: &str) -> Option<String> {
    let (first, rest) = text.split_once('\n')?;
    let name = line(first).strip_prefix(HEADER)?.strip_prefix(' ')?;
    let payload = hex::decode(line(rest))?;
    let kept = match Protection::named(name)? {
        Protection::Plain => payload,
        Protection::DpapiUser => unwrap(&payload)?,
    };
    String::from_utf8(kept).ok()
}

#[cfg(windows)]
fn wrap(text: &[u8]) -> Result<Vec<u8>, String> {
    crate::dpapi::protect(&crate::dpapi::LOGIN, text)
        .map_err(|error| format!("Windows' data protection: {error}"))
}

#[cfg(windows)]
fn unwrap(payload: &[u8]) -> Option<Vec<u8>> {
    crate::dpapi::unprotect(&crate::dpapi::LOGIN, payload).ok()
}

#[cfg(not(windows))]
fn wrap(_: &[u8]) -> Result<Vec<u8>, String> {
    unreachable!("only Windows writes a login wrapped with DPAPI")
}

#[cfg(not(windows))]
fn unwrap(_: &[u8]) -> Option<Vec<u8>> {
    None
}

impl LoginStore for LoginFile {
    fn load(&mut self) -> Option<EnterAs> {
        from_text(&decode(&std::fs::read_to_string(&self.path).ok()?)?)
    }

    fn keep(&mut self, entry: &EnterAs) -> Result<(), String> {
        let wrong =
            |why: String| format!("cannot keep the login in `{}`: {why}", self.path.display());
        make_folder(self.path.parent().unwrap_or(Path::new("")))?;
        let bytes = encode(&to_text(entry)).map_err(wrong)?;
        replace_secret(&self.path, &bytes).map_err(|error| wrong(error.to_string()))
    }

    fn forget(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use placewright_roles::SessionToken;

    use super::*;

    #[test]
    fn a_login_is_kept_replaced_and_forgotten() {
        let group = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/tmp");
        let folder = Path::new(group).join(format!("login-{}", std::process::id()));
        let path = folder.join("login.key");
        let mut file = LoginFile::new(&path);
        assert_eq!(file.load(), None);
        let session = EnterAs::Session(SessionToken([0x5a; 32]));
        for entry in [EnterAs::Guest, session] {
            file.keep(&entry).unwrap();
            assert_eq!(LoginFile::new(&path).load(), Some(entry));
        }
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(&format!("{HEADER} {}\n", WRITTEN.name())));
        if WRITTEN == Protection::DpapiUser {
            let token = hex::encode(hex::encode(&[0x5a; 32]).as_bytes());
            assert!(!text.contains(&token), "the token can be read");
        }
        for wrong in [
            "",
            "placewright login 2 plain\n00\n",
            "placewright login 1 plain\nzz\n",
        ] {
            std::fs::write(&path, wrong).unwrap();
            assert_eq!(file.load(), None, "{wrong}");
        }
        file.forget();
        file.forget();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
