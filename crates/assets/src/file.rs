//! Reading a pack's files from disk, on a thread of its own, so that a slow disk
//! never holds a frame.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};

use placewright_pack::bundle::{self, TRAILER_LEN};
use placewright_pack::{Answer, Fetch, FetchError, Reply, Span};

use crate::disk;

/// A piece of a pack: `len` bytes of a file from `start` on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub file: PathBuf,
    pub start: u64,
    pub len: u64,
}

/// A [`Fetch`] for files: a location is a path. Reads run in order on one thread,
/// which ends when this is dropped.
pub struct FileFetch {
    asks: Sender<(String, Option<Span>, Reply)>,
}

impl FileFetch {
    /// Reads files as they are.
    pub fn new() -> FileFetch {
        FileFetch::with_base(0)
    }

    /// Reads a pack attached to a file, such as an executable: every span is counted
    /// from where the pack starts, and the last bytes are the pack's own. The pack
    /// ends the file, or, in a Windows program signed after it was attached, ends
    /// where the program's headers say its signature starts. Fails if no pack is
    /// there.
    pub fn attached(path: &Path) -> Result<FileFetch, String> {
        let cannot = |error: FetchError| disk::cannot_read(path, &error);
        let mut file = File::open(path)
            .map_err(|error| format!("cannot open `{}`: {error}", path.display()))?;
        let len = file
            .metadata()
            .map_err(|error| disk::cannot_read(path, &error))?
            .len();
        let head = read_span(
            &mut file,
            Span::At {
                start: 0,
                len: bundle::HEAD_LEN.min(len),
            },
        )
        .map_err(cannot)?;
        let end = bundle::attached_end(&head, len);
        let looked = (TRAILER_LEN + bundle::MOST_PADDING).min(end);
        let tail = read_span(
            &mut file,
            Span::At {
                start: end - looked,
                len: looked,
            },
        )
        .map_err(cannot)?;
        let (trailer, padding) = bundle::find_trailer(&tail)
            .filter(|(trailer, padding)| trailer.pack_len + padding <= end)
            .ok_or_else(|| format!("`{}` holds no pack", path.display()))?;
        let end = end - padding;
        Ok(FileFetch::window(end - trailer.pack_len, end))
    }

    /// Reads a pack that is these pieces, one after another, as one stored as it is in an
    /// Android app's files: a span may cross from one to the next. It is the one thing there
    /// is to read, whatever location is asked for.
    pub fn within(pieces: Vec<Piece>) -> FileFetch {
        FileFetch::reading(move |_, span| read_pieces(&pieces, span))
    }

    fn with_base(base: u64) -> FileFetch {
        FileFetch::window(base, u64::MAX)
    }

    /// Reads files with every span counted from `base`, and the last bytes taken as
    /// those before `end`, or the file's own last bytes for `u64::MAX`.
    fn window(base: u64, end: u64) -> FileFetch {
        FileFetch::reading(move |location, span| {
            let span = span.map(|span| match span {
                Span::At { start, len } => Span::At {
                    start: start + base,
                    len,
                },
                Span::Last { len } if end != u64::MAX => Span::At {
                    start: end.saturating_sub(len).max(base),
                    len: len.min(end - base),
                },
                last => last,
            });
            read(location, span)
        })
    }

    /// Answers each ask with what `read` gives, on the thread.
    fn reading(read: impl Fn(&str, Option<Span>) -> Answer + Send + 'static) -> FileFetch {
        let (asks, taken) = channel::<(String, Option<Span>, Reply)>();
        std::thread::Builder::new()
            .name("pack files".to_owned())
            .spawn(move || {
                for (location, span, reply) in taken {
                    reply.send(read(&location, span));
                }
            })
            .expect("a thread can be started");
        FileFetch { asks }
    }
}

impl Default for FileFetch {
    fn default() -> Self {
        FileFetch::new()
    }
}

impl Fetch for FileFetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        if let Err(error) = self.asks.send((location.to_owned(), span, reply)) {
            let (_, _, reply) = error.0;
            reply.send(Err(FetchError::Failed(
                "the file reader stopped".to_owned(),
            )));
        }
    }
}

fn read(location: &str, span: Option<Span>) -> Answer {
    let mut file = File::open(location).map_err(|error| match error.kind() {
        ErrorKind::NotFound => FetchError::NotFound,
        _ => FetchError::Failed(error.to_string()),
    })?;
    match span {
        None => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| FetchError::Failed(error.to_string()))?;
            Ok(bytes)
        }
        Some(span) => read_span(&mut file, span),
    }
}

fn read_pieces(pieces: &[Piece], span: Option<Span>) -> Answer {
    let all: u64 = pieces.iter().map(|piece| piece.len).sum();
    let (mut start, want) = match span {
        None => (0, all),
        Some(Span::At { start, len }) => (start, len),
        Some(Span::Last { len }) => (all.saturating_sub(len), len.min(all)),
    };
    let mut bytes = Vec::new();
    for piece in pieces {
        let left = want - bytes.len() as u64;
        if left == 0 {
            break;
        }
        if start >= piece.len {
            start -= piece.len;
            continue;
        }
        let span = Span::At {
            start: piece.start + start,
            len: left.min(piece.len - start),
        };
        bytes.extend(read(&piece.file.to_string_lossy(), Some(span))?);
        start = 0;
    }
    let got = bytes.len() as u64;
    if got < want {
        return Err(FetchError::Truncated {
            expected: want,
            got,
        });
    }
    Ok(bytes)
}

fn read_span(file: &mut File, span: Span) -> Answer {
    let failed = |error: std::io::Error| FetchError::Failed(error.to_string());
    let len = file.metadata().map_err(failed)?.len();
    let (start, want) = match span {
        Span::At { start, len } => (start, len),
        Span::Last { len: want } => (len.saturating_sub(want), want.min(len)),
    };
    file.seek(SeekFrom::Start(start)).map_err(failed)?;
    let mut bytes = Vec::new();
    file.take(want).read_to_end(&mut bytes).map_err(failed)?;
    if (bytes.len() as u64) < want {
        return Err(FetchError::Truncated {
            expected: want,
            got: bytes.len() as u64,
        });
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_may_cross_the_pieces_of_a_pack() {
        let folder =
            std::env::temp_dir().join(format!("placewright-pieces-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let piece = |name: &str, text: &str, start, len| {
            let file = folder.join(name);
            std::fs::write(&file, text).unwrap();
            Piece { file, start, len }
        };
        let pieces = [
            piece("a", "..abcd.", 2, 4),
            piece("b", "ef", 0, 2),
            piece("c", "-ghij--", 1, 4),
        ];
        let at = |start, len| Some(Span::At { start, len });
        for (span, text) in [
            (None, "abcdefghij"),
            (at(0, 4), "abcd"),
            (at(1, 2), "bc"),
            (at(3, 5), "defgh"),
            (at(4, 2), "ef"),
            (at(9, 1), "j"),
            (at(10, 0), ""),
            (Some(Span::Last { len: 5 }), "fghij"),
            (Some(Span::Last { len: 50 }), "abcdefghij"),
        ] {
            assert_eq!(read_pieces(&pieces, span).unwrap(), text.as_bytes());
        }
        // What is after the last piece in its file is not the pack's.
        assert!(matches!(
            read_pieces(&pieces, at(8, 3)),
            Err(FetchError::Truncated { .. })
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
