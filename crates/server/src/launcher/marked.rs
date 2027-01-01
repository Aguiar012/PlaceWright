//! What a game server writes to standard error while its launcher keeps a log, which is
//! when it is started with [`FLAG`]: what a script wrote is one line however many it has,
//! with a mark before it that says how it was written. So a script's words are never taken
//! for the server's own, nor a second line of them for another message.
//!
//! What the server itself writes is not marked.

use placewright_script::OutputLevel;

/// The flag that has a launched server mark what its scripts write.
pub const FLAG: &str = "--marked-output";

/// A control character that separates records; the letter after it is how it was written.
const MARK: u8 = 0x1e;
/// A line that is for nobody, by which a server finds whether its launcher is still there.
pub const NOTHING: &[u8] = b"\x1e.\n";

/// The line for what a script wrote.
pub fn line(level: OutputLevel, text: &str) -> Vec<u8> {
    let letter = match level {
        OutputLevel::Print => b'p',
        OutputLevel::Warn => b'w',
        OutputLevel::Error => b'e',
    };
    let mut line = Vec::with_capacity(text.len() + 3);
    line.extend([MARK, letter]);
    for byte in text.bytes() {
        match byte {
            b'\n' => line.extend(b"\\n"),
            b'\\' => line.extend(b"\\\\"),
            byte => line.push(byte),
        }
    }
    line.push(b'\n');
    line
}

/// How a line that begins so was written; None for one that is the server's own. The bytes
/// after the mark are the text, for [`Unmark`].
pub fn read(line: &[u8]) -> Option<(Mark, &[u8])> {
    let [MARK, letter, text @ ..] = line else {
        return None;
    };
    let mark = match letter {
        b'p' => Mark::Script(OutputLevel::Print),
        b'w' => Mark::Script(OutputLevel::Warn),
        b'e' => Mark::Script(OutputLevel::Error),
        _ => Mark::Nothing,
    };
    Some((mark, text))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Script(OutputLevel),
    /// A line for nobody.
    Nothing,
}

/// Puts a text back as it was written, a piece at a time.
#[derive(Default)]
pub struct Unmark {
    /// Whether the last piece ended in the middle of a pair.
    half: bool,
}

impl Unmark {
    pub fn piece(&mut self, piece: &[u8]) -> Vec<u8> {
        let mut text = Vec::with_capacity(piece.len());
        for byte in piece {
            match byte {
                b'\\' if !self.half => {
                    self.half = true;
                    continue;
                }
                b'n' if self.half => text.push(b'\n'),
                byte => text.push(*byte),
            }
            self.half = false;
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_script_wrote_is_one_line_and_reads_back() {
        let text = "a\\n\n\\\\b\u{1e}e not an error\n";
        let line = line(OutputLevel::Warn, text);
        assert_eq!(line.iter().filter(|b| **b == b'\n').count(), 1);
        let (mark, rest) = read(&line).unwrap();
        assert_eq!(mark, Mark::Script(OutputLevel::Warn));
        // Whatever it is cut into.
        for cut in 0..rest.len() {
            let mut unmark = Unmark::default();
            let mut back = unmark.piece(&rest[..cut]);
            back.extend(unmark.piece(&rest[cut..]));
            assert_eq!(back, format!("{text}\n").as_bytes());
        }
        assert_eq!(read(NOTHING).unwrap().0, Mark::Nothing);
        assert!(read(b"warning: x\n").is_none());
    }
}
