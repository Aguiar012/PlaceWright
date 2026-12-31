//! Reading an Ogg Vorbis file, a stretch at a time: a long piece of music takes far
//! longer to read than a frame lasts.

use std::io::Cursor;

use lewton::inside_ogg::OggStreamReader;

use crate::Clip;

/// How many packets one step reads, each a fiftieth of a second or so.
const PACKETS: usize = 16;

/// The most samples room is made for ahead of reading them, for each byte of the file:
/// more than any sound packs into one. What a damaged file says of its length is not to be
/// trusted.
const MOST_A_BYTE: usize = 64;

/// An Ogg Vorbis file being read.
pub(crate) struct Ogg {
    stream: OggStreamReader<Cursor<Vec<u8>>>,
    clip: Clip,
    /// How many samples there are to be, as far as the file says.
    room: usize,
    /// How many frames there are up to the end of the file, and the stream that says so.
    end: Option<(u64, u32)>,
}

/// How many frames of samples a file has: its last page says how many there are up to its
/// end.
pub(crate) fn frames(bytes: &[u8]) -> Option<u64> {
    let last = bytes.windows(4).rposition(|four| four == b"OggS");
    let end = last.and_then(|at| bytes.get(at + 6..at + 14));
    let frames = end.map(|end| i64::from_le_bytes(std::array::from_fn(|i| end[i])));
    // A file whose last page ends no packet says less than nothing.
    frames
        .and_then(|frames| u64::try_from(frames).ok())
        .filter(|frames| *frames > 0)
}

/// The order a Vorbis file's channels are taken in, so that they come as every other
/// file has them: the two sides, the middle, the lowest, the back, then the surround.
pub(crate) fn order(channels: usize) -> &'static [usize] {
    match channels {
        3 => &[0, 2, 1],
        5 => &[0, 2, 1, 3, 4],
        6 => &[0, 2, 1, 5, 3, 4],
        8 => &[0, 2, 1, 7, 5, 6, 3, 4],
        _ => &[],
    }
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("it is not an Ogg Vorbis file, or it is damaged: {error}")
}

impl Ogg {
    /// Reads what the file says of itself, and none of its samples.
    pub(crate) fn open(bytes: Vec<u8>) -> Result<Ogg, String> {
        let (size, frames) = (bytes.len(), frames(&bytes));
        let stream = OggStreamReader::new(Cursor::new(bytes)).map_err(failed)?;
        let head = &stream.ident_hdr;
        if head.audio_channels == 0 || head.audio_sample_rate == 0 {
            return Err("it has no channels or no rate".to_owned());
        }
        let clip = Clip {
            rate: head.audio_sample_rate,
            channels: head.audio_channels.into(),
            samples: Vec::new(),
        };
        let room = frames.map(|frames| frames as usize * usize::from(clip.channels));
        let room = room.unwrap_or(0).min(size * MOST_A_BYTE);
        let end = frames.map(|frames| (frames, stream.stream_serial()));
        Ok(Ogg {
            stream,
            clip,
            room,
            end,
        })
    }

    pub(crate) fn rate(&self) -> u32 {
        self.clip.rate
    }

    /// Reads on, and gives the whole once there is no more.
    pub(crate) fn step(&mut self) -> Result<Option<Clip>, String> {
        // Minutes of music take some time to move when they outgrow their place.
        self.clip
            .samples
            .reserve_exact(std::mem::take(&mut self.room));
        for _ in 0..PACKETS {
            let Some(packet) = self.stream.read_dec_packet_itl().map_err(failed)? else {
                // It is kept for as long as the game runs: with no room to spare.
                let mut samples = std::mem::take(&mut self.clip.samples);
                // Its last packets go on past its end, and `lewton` leaves some of that in:
                // a loop would have a gap in it, which is heard as a thump.
                if let Some((frames, _)) = self.end {
                    let whole = usize::try_from(frames).unwrap_or(usize::MAX);
                    samples.truncate(whole.saturating_mul(self.clip.channels.into()));
                }
                samples.shrink_to_fit();
                let done = Clip {
                    samples,
                    ..self.clip
                };
                return Ok(Some(done));
            };
            // One file may hold several streams, one after another. The last of them says
            // only how long it is itself.
            let serial = self.stream.stream_serial();
            self.end = self.end.filter(|(_, first)| *first == serial);
            let head = &self.stream.ident_hdr;
            if u16::from(head.audio_channels) != self.clip.channels
                || head.audio_sample_rate != self.clip.rate
            {
                return Err("its channels or its rate change part way".to_owned());
            }
            let level = |n: i16| f32::from(n) / 32768.0;
            let order = order(self.clip.channels.into());
            if order.is_empty() {
                self.clip.samples.extend(packet.into_iter().map(level));
            } else {
                for frame in packet.chunks_exact(order.len()) {
                    self.clip
                        .samples
                        .extend(order.iter().map(|&at| level(frame[at])));
                }
            }
        }
        Ok(None)
    }
}
