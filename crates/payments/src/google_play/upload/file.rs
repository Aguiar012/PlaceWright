//! Sending a file in pieces, straight from the disk. After a lost connection Google is asked
//! what it has, and is sent the rest.
//!
//! <https://developers.google.com/android-publisher/upload#resumable>

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::{Duration, Instant};

use placewright_roles::hex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::service::{said, UPLOADS};
use super::{refusals, Refused, Work, TRIES};
use crate::asks::Method;
use crate::Fault;

/// Google takes pieces of a whole number of these, but for the last.
const UNIT: u64 = 256 * 1024;
/// The first piece. Those after it are made larger while they go fast and smaller while they
/// do not, so that a stop is soon heard.
const FIRST: u64 = 4 * UNIT;
const LARGEST: u64 = 64 * UNIT;
const FAST: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(10);

/// How long a piece may take, and the last, after which Google reads the whole file.
const WAIT: Duration = Duration::from_secs(90);
const LAST_WAIT: Duration = Duration::from_secs(600);

const MEGABYTE: u64 = 1_000_000;

fn unread(path: &Path, error: &std::io::Error) -> Refused {
    let why = format!("{} cannot be read: {error}.", path.display());
    Fault::new("File not read", why).into()
}

fn changed(path: &Path) -> Refused {
    let why = format!(
        "{} was changed while it was sent, so nothing was released. Send it again.",
        path.display()
    );
    Fault::new("The file changed", why).into()
}

/// A file to be sent.
pub(super) struct Source<'a> {
    pub path: &'a Path,
    /// What it is, as `the game`.
    pub what: &'a str,
    /// The part of the whole work that sending it is.
    pub share: (f32, f32),
    /// What kind of file it is, as its `Content-Type`.
    pub kind: &'static str,
}

impl Work<'_> {
    /// The SHA-256 of a file, as Google says it of what it has.
    pub(super) fn sum(&self, path: &Path) -> Result<String, Refused> {
        let mut file = File::open(path).map_err(|error| unread(path, &error))?;
        let (mut sum, mut buffer) = (Sha256::new(), vec![0; UNIT as usize]);
        loop {
            self.go_on()?;
            let read = file.read(&mut buffer);
            match read.map_err(|error| unread(path, &error))? {
                0 => return Ok(hex::encode(&sum.finalize())),
                read => sum.update(&buffer[..read]),
            }
        }
    }

    /// Asks Google where a file is to be sent.
    fn begin_file(&mut self, path: &str, kind: &str, len: u64) -> Result<String, Refused> {
        let address = format!("{UPLOADS}{}/{path}?uploadType=resumable", self.app);
        let headers = [
            ("X-Upload-Content-Type", kind.to_owned()),
            ("X-Upload-Content-Length", len.to_string()),
        ];
        let mut tries = 0;
        loop {
            self.go_on()?;
            let took = self
                .google
                .send(Method::Post, &address, &headers, b"", WAIT);
            let refused = match took {
                Ok(took) if took.reply.status == 200 => {
                    // It is sent there with the token, which is for Google alone.
                    let to = took.location.filter(|to| is_googles(to));
                    return to.ok_or_else(|| {
                        let why =
                            "Google Play did not say where to send the file. Try again later.";
                        Fault::passing("Google Play takes no file now", why).into()
                    });
                }
                Ok(took) => refusals::read(&self.google, &took.reply, self.app),
                Err(fault) => fault.into(),
            };
            tries += 1;
            if !refused.fault.passes || tries >= TRIES {
                return Err(refused);
            }
            self.pause(tries, true)?;
        }
    }

    /// Sends a file, and gives what Google says of it.
    pub(super) fn put_file(&mut self, to: &str, source: &Source) -> Result<Value, Refused> {
        let path = source.path;
        let failed = |error: std::io::Error| unread(path, &error);
        let mut file = File::open(path).map_err(failed)?;
        let len = file.metadata().map_err(failed)?.len();
        let mut address = self.begin_file(to, source.kind, len)?;
        // What Google has, and whether it has to be asked.
        let (mut at, mut is_sure) = (0, true);
        let (mut size, mut tries) = (FIRST, 0);
        let mut piece = Vec::new();
        loop {
            let (from, until) = source.share;
            let done = from + (until - from) * (at as f64 / len.max(1) as f64) as f32;
            let megabytes = |bytes: u64| bytes.div_ceil(MEGABYTE);
            self.say(
                &match is_sure {
                    true => format!(
                        "Uploading {}: {} of {} MB",
                        source.what,
                        megabytes(at),
                        megabytes(len)
                    ),
                    false => "The connection was lost. Trying to go on".to_owned(),
                },
                done,
            )?;
            piece.clear();
            let mut range = format!("bytes */{len}");
            let is_last = at + size >= len;
            if is_sure && at < len {
                file.seek(SeekFrom::Start(at)).map_err(failed)?;
                let read = (&mut file).take(size).read_to_end(&mut piece);
                if read.map_err(failed)? as u64 != size.min(len - at) {
                    return Err(changed(path));
                }
                range = format!("bytes {at}-{}/{len}", at + piece.len() as u64 - 1);
            }
            let headers = [
                ("Content-Type", source.kind.to_owned()),
                ("Content-Range", range),
            ];
            let wait = if is_last { LAST_WAIT } else { WAIT };
            let began = Instant::now();
            let took = self
                .google
                .send(Method::Put, &address, &headers, &piece, wait);
            let refused = match took {
                Ok(took) => match took.reply.status {
                    200 | 201 => return Ok(said(&took.reply)),
                    308 => {
                        let has = has_until(took.range.as_deref()).filter(|has| *has <= len);
                        let has = has.unwrap_or(0);
                        let is_further = has > at;
                        if is_further {
                            tries = 0;
                        }
                        if is_further && is_sure {
                            size = match began.elapsed() {
                                took if took < FAST => (size * 2).min(LARGEST),
                                took if took > SLOW => (size / 2).max(UNIT),
                                _ => size,
                            };
                        }
                        // It took nothing of what was sent.
                        let is_stuck = is_sure && !is_further;
                        (at, is_sure) = (has, true);
                        if !is_stuck {
                            continue;
                        }
                        let why = "Google Play takes no more of the file. Try again later.";
                        Fault::passing("Upload stuck", why).into()
                    }
                    // What was being sent is kept for a week, and no longer.
                    404 | 410 if tries + 1 < TRIES => {
                        tries += 1;
                        self.pause(tries, true)?;
                        address = self.begin_file(to, source.kind, len)?;
                        (at, is_sure) = (0, true);
                        continue;
                    }
                    _ => {
                        is_sure = false;
                        refusals::read(&self.google, &took.reply, self.app)
                    }
                },
                Err(fault) => {
                    is_sure = false;
                    size = (size / 2).max(UNIT);
                    fault.into()
                }
            };
            tries += 1;
            if !refused.fault.passes || tries >= TRIES {
                return Err(refused);
            }
            self.pause(tries, true)?;
        }
    }

    /// Whether what Google took is the file it was sent.
    pub(super) fn is_whole(&self, taken: &Value, sum: &str, path: &Path) -> Result<(), Refused> {
        let theirs = taken["sha256"].as_str();
        match theirs.is_none_or(|theirs| theirs.eq_ignore_ascii_case(sum)) {
            true => Ok(()),
            false => Err(changed(path)),
        }
    }
}

/// How much of a file is there, by the header that says so, as `bytes=0-1023`.
fn has_until(range: Option<&str>) -> Option<u64> {
    let last = range?.trim().strip_prefix("bytes=0-")?;
    last.parse::<u64>().ok()?.checked_add(1)
}

/// Whether an address is one of Google's APIs'.
fn is_googles(address: &str) -> bool {
    let host = address
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next());
    host.is_some_and(|host| {
        host.ends_with(".googleapis.com")
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_goes_to_google_alone() {
        for good in [
            "https://androidpublisher.googleapis.com/upload/x?upload_id=1",
            "https://www.googleapis.com/upload/x",
        ] {
            assert!(is_googles(good), "{good}");
        }
        for bad in [
            "http://www.googleapis.com/upload",
            "https://googleapis.com.example.com/",
            "https://example.com/www.googleapis.com",
            "https://example.com#.googleapis.com/",
            "https://me@example.com:1/.googleapis.com",
            "https://example.com\\.googleapis.com/",
            "",
        ] {
            assert!(!is_googles(bad), "{bad}");
        }
    }

    #[test]
    fn what_google_has_is_read_from_its_header() {
        assert_eq!(has_until(Some("bytes=0-262143")), Some(262_144));
        for none in [None, Some(""), Some("bytes=5-9"), Some("bytes=0-x")] {
            assert_eq!(has_until(none), None);
        }
    }
}
