//! Sounds written again as Ogg Vorbis, at fewer bits a second, where that is smaller.

use std::collections::BTreeSet;
use std::num::{NonZeroU32, NonZeroU8};

use placewright_sound::Clip;
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};

use crate::bake::Want;
use crate::project::Compression;

/// The most frames a second a sound keeps with high compression: what is lost above
/// 16,000 cycles a second few hear.
const HIGH_RATE: u32 = 32_000;

/// The bits a second of two channels at each level, from the smallest.
const BITS: [u32; 3] = [64_000, 96_000, 192_000];

/// How much smaller a sound must come out to be taken: one that is hardly smaller is not
/// worth what writing it again loses.
const WORTH: f64 = 0.9;

/// How many frames are given to the encoder at once.
const AT_ONCE: usize = 4096;

/// How many frames of its start a loop is written with after its end: as many as the
/// longest stretch the encoder works on at the usual rates.
const ROUND: usize = 2048;

/// A sound file written again as small as `compression` says, or `None` for one that is
/// left as it is: a kind the level leaves alone, a file that is small already, or one that
/// would come out no smaller.
pub(super) fn smaller(
    bytes: &[u8],
    wants: &BTreeSet<Want>,
    compression: Compression,
) -> Option<Vec<u8>> {
    // The bits a second of two channels, and under how many a file is small already.
    let (bits, small) = match compression {
        Compression::None => return None,
        // Only what has lost nothing yet: nothing is lost twice.
        Compression::Minimal if !bytes.starts_with(b"RIFF") => return None,
        Compression::Minimal => (BITS[2], 0.0),
        Compression::Medium => (BITS[1], 112_000.0),
        Compression::High => (BITS[0], 72_000.0),
    };
    let seconds = placewright_sound::seconds(bytes).ok()?;
    if seconds <= 0.0 || bytes.len() as f64 * 8.0 / seconds <= small {
        return None;
    }
    let mut clip = placewright_sound::read(bytes).ok()?;
    let round = goes_round(&clip);
    if compression == Compression::High {
        // Heard from a place in the world alone, its channels are heard as one.
        let placed = wants.contains(&Want::Placed) && !wants.contains(&Want::Around);
        if placed && clip.channels > 1 {
            clip = as_one(&clip);
        }
        if clip.rate > HIGH_RATE {
            clip = at_rate(&clip, HIGH_RATE, round);
        }
    }
    // A loop that comes out with a step where it goes round has the bits of the next level.
    let mut levels = BITS.into_iter().filter(|more| *more >= bits).peekable();
    while let Some(bits) = levels.next() {
        // One channel takes more than half of what two do, which share what they have alike.
        let bits = match clip.channels {
            1 => bits * 6 / 10,
            channels => bits / 2 * u32::from(channels),
        };
        let made = encode(&clip, bits, round)?;
        if made.len() as f64 > bytes.len() as f64 * WORTH {
            return None;
        }
        // What the engine cannot read back as the same sound is not taken.
        let read = placewright_sound::read(&made).ok()?;
        if (read.rate, read.channels, read.frames()) != (clip.rate, clip.channels, clip.frames()) {
            return None;
        }
        if !round || levels.peek().is_none() || joins_as(&read, &clip) {
            return Some(made);
        }
    }
    None
}

/// Whether a loop goes from its end to its start in about the step it was made with.
fn joins_as(read: &Clip, made: &Clip) -> bool {
    let least = peak(made) * 0.05;
    (0..made.channels).all(|channel| {
        let off = (step_round(read, channel) - step_round(made, channel)).abs();
        off <= least.max(step_near_ends(made, channel))
    })
}

fn peak(clip: &Clip) -> f32 {
    let all = clip.samples.iter();
    all.fold(0.0, |most, sample| most.max(sample.abs()))
}

/// How many frames of a clip are near one end of it: a hundredth of a second of them.
fn near(clip: &Clip) -> usize {
    (clip.rate as usize / 100).min(clip.frames() / 2)
}

/// The greatest step from one frame to the next near the ends of a clip.
fn step_near_ends(clip: &Clip, channel: u16) -> f32 {
    let (frames, near) = (clip.frames(), near(clip));
    let step = |n| (clip.sample(n + 1, channel) - clip.sample(n, channel)).abs();
    let ends = (1..near).chain(frames - near + 1..frames);
    ends.map(|n| step(n - 1)).fold(0.0, f32::max)
}

/// The step a loop of a clip takes from its end to its start.
fn step_round(clip: &Clip, channel: u16) -> f32 {
    clip.sample(0, channel) - clip.sample(clip.frames().saturating_sub(1), channel)
}

/// Whether a clip is made to be looped, as far as can be heard in it: it is not quiet at
/// its end, and goes from there to its start in no greater a step than it takes near them.
fn goes_round(clip: &Clip) -> bool {
    let quiet = peak(clip) * 0.05;
    let end = (clip.frames() - near(clip)) * usize::from(clip.channels);
    clip.samples[end..]
        .iter()
        .any(|sample| sample.abs() > quiet)
        && (0..clip.channels)
            .all(|channel| step_round(clip, channel).abs() <= step_near_ends(clip, channel))
}

/// Has an Ogg file end after `frames` frames, whatever more its packets hold.
fn end_at(file: &mut [u8], frames: usize) -> Option<()> {
    let mut at = 0;
    while at < file.len() {
        let head = file.get(at..at + 27)?;
        let position = i64::from_le_bytes(head[6..14].try_into().ok()?);
        let parts = usize::from(head[26]);
        let sizes = file.get(at + 27..at + 27 + parts)?;
        let size = 27 + parts + sizes.iter().map(|size| usize::from(*size)).sum::<usize>();
        let page = file.get_mut(at..at + size)?;
        let end = i64::try_from(frames).ok()?;
        if position > end {
            page[6..14].copy_from_slice(&end.to_le_bytes());
            // The page's checksum is made with none in it.
            page[22..26].fill(0);
            let sum = page.iter().fold(0u32, |sum, byte| {
                (0..8).fold(sum ^ (u32::from(*byte) << 24), |sum, _| {
                    (sum << 1) ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 }
                })
            });
            page[22..26].copy_from_slice(&sum.to_le_bytes());
        }
        at += size;
    }
    Some(())
}

/// A clip as an Ogg Vorbis file of about so many bits a second. One that goes `round` is
/// written with its start after its end, and the file made to end before that: the encoder
/// would otherwise bend the end of it to what it guesses comes next, and a loop would tick.
fn encode(clip: &Clip, bits: u32, round: bool) -> Option<Vec<u8>> {
    let rate = NonZeroU32::new(clip.rate)?;
    let channels = NonZeroU8::new(u8::try_from(clip.channels).ok()?)?;
    let count = usize::from(clip.channels);
    // The encoder takes each channel by itself.
    let mut apart = vec![Vec::with_capacity(clip.frames()); count];
    for frame in clip.samples.chunks_exact(count) {
        for (channel, sample) in apart.iter_mut().zip(frame) {
            channel.push(*sample);
        }
    }
    if round {
        for channel in &mut apart {
            let start: Vec<f32> = channel.iter().copied().cycle().take(ROUND).collect();
            channel.extend(start);
        }
    }
    let frames = apart[0].len();
    let by_bits = VorbisBitrateManagementStrategy::Vbr {
        target_bitrate: NonZeroU32::new(bits)?,
    };
    // A sound of few frames a second has no setting for so many bits: it is given the
    // quality those bits are of at the usual rates.
    let by_quality = VorbisBitrateManagementStrategy::QualityVbr {
        target_quality: match bits {
            0..=70_000 => 0.0,
            70_001..=130_000 => 0.2,
            _ => 0.6,
        },
    };
    [by_bits, by_quality].into_iter().find_map(|strategy| {
        // The same file from the same sound, whenever it is made.
        let mut builder = VorbisEncoderBuilder::new_with_serial(rate, channels, Vec::new(), 1);
        builder.bitrate_management_strategy(strategy);
        let mut encoder = builder.build().ok()?;
        let mut at = 0;
        while at < frames {
            let end = (at + AT_ONCE).min(frames);
            let block: Vec<&[f32]> = apart.iter().map(|channel| &channel[at..end]).collect();
            encoder.encode_audio_block(&block).ok()?;
            at = end;
        }
        let mut made = encoder.finish().ok()?;
        if round {
            end_at(&mut made, clip.frames())?;
        }
        Some(made)
    })
}

/// The clip with its channels as one.
fn as_one(clip: &Clip) -> Clip {
    let count = usize::from(clip.channels.max(1));
    let frames = clip.samples.chunks_exact(count);
    let samples = frames.map(|frame| frame.iter().sum::<f32>() / count as f32);
    Clip::mono(clip.rate, samples.collect())
}

/// The clip at fewer frames a second, with what the new rate cannot hold taken out first.
/// Before the start of one that goes `round` is its end, and after its end its start.
fn at_rate(clip: &Clip, rate: u32, round: bool) -> Clip {
    /// How many frames either side of one are weighed into it, at the new rate.
    const REACH: f64 = 12.0;
    let count = usize::from(clip.channels.max(1));
    let frames = clip.frames();
    let step = f64::from(clip.rate) / f64::from(rate);
    let made = (frames as f64 / step).round() as usize;
    let reach = REACH * step;
    let mut samples = Vec::with_capacity(made * count);
    let mut weights: Vec<f32> = Vec::new();
    for n in 0..made {
        let centre = n as f64 * step;
        let (mut first, mut last) = (
            (centre - reach).ceil() as i64,
            (centre + reach).floor() as i64,
        );
        if !round {
            (first, last) = (first.max(0), last.min(frames as i64 - 1));
        }
        weights.clear();
        weights.extend((first..=last).map(|frame| {
            let x = (frame as f64 - centre) / step;
            // A sinc, windowed by a wider one.
            let sinc = |x: f64| {
                if x.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                }
            };
            (sinc(x) * sinc(x / REACH)) as f32
        }));
        let all: f32 = weights.iter().sum();
        for channel in 0..count {
            let sum: f32 = (first..=last)
                .zip(&weights)
                .map(|(frame, weight)| {
                    let frame = frame.rem_euclid(frames as i64) as usize;
                    clip.samples[frame * count + channel] * weight
                })
                .sum();
            samples.push(if all.abs() > 1e-6 { sum / all } else { 0.0 });
        }
    }
    Clip {
        rate,
        channels: clip.channels,
        samples,
    }
}

#[cfg(test)]
pub(in crate::bake) mod tests {
    use super::*;

    /// A second of an engine: low tones that end where they begin, all of them loud there.
    fn engine() -> Clip {
        let samples = (0..44_100).map(|n| {
            let t = n as f32 / 44_100.0 * std::f32::consts::TAU;
            (1..12)
                .map(|n| (t * 30.0 * n as f32 + 0.7).sin() / n as f32)
                .sum::<f32>()
                * 0.35
        });
        Clip::mono(44_100, samples.collect())
    }

    /// The greatest bend between three frames that follow each other, in a stretch.
    fn bend(frames: &[f32]) -> f32 {
        let bends = frames.windows(3).map(|n| (n[0] - 2.0 * n[1] + n[2]).abs());
        bends.fold(0.0, f32::max)
    }

    #[test]
    fn a_loop_still_goes_round_without_a_gap_or_a_step() {
        let was = engine();
        assert!(goes_round(&was));
        for compression in [Compression::Minimal, Compression::Medium, Compression::High] {
            let made = smaller(&was.to_wav(), &BTreeSet::new(), compression).unwrap();
            let read = placewright_sound::read(&made).unwrap();
            // As long as it was, to the frame.
            assert_eq!(read.frames(), read.rate as usize, "{compression:?}");
            let samples = &read.samples;
            let (start, end) = (&samples[..200], &samples[samples.len() - 200..]);
            let seam = bend(&[end, start].concat());
            assert!(seam < 0.05, "{compression:?}: {seam}");
        }
    }

    #[test]
    fn a_sound_of_any_length_is_as_long_as_it_was() {
        for frames in [20_000, 26_460, 30_869, 44_100, 48_510, 60_001] {
            let mut clip = engine();
            clip.samples = clip.samples.iter().copied().cycle().take(frames).collect();
            // It dies away, so it is no loop.
            for (n, sample) in clip.samples.iter_mut().enumerate() {
                *sample *= 1.0 - n as f32 / frames as f32;
            }
            assert!(!goes_round(&clip));
            for compression in [Compression::Minimal, Compression::Medium] {
                let made = smaller(&clip.to_wav(), &BTreeSet::new(), compression).unwrap();
                let read = placewright_sound::read(&made).unwrap();
                assert_eq!(read.frames(), frames, "{compression:?}");
            }
        }
    }

    /// Two channels of tones and a little noise, as a WAV file of 16 bits.
    pub(in crate::bake) fn wav(rate: u32, seconds: f32) -> Vec<u8> {
        let frames = (rate as f32 * seconds) as u32;
        let mut seed = 7u32;
        let mut data = Vec::new();
        for n in 0..frames {
            let t = n as f32 / rate as f32;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 65_536.0 - 0.5;
            let left = (t * 440.0 * std::f32::consts::TAU).sin() * 0.5 + noise * 0.05;
            let right = (t * 660.0 * std::f32::consts::TAU).sin() * 0.4 + noise * 0.05;
            for sample in [left, right] {
                data.extend(((sample * 32_767.0) as i16).to_le_bytes());
            }
        }
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt ");
        out.extend(16u32.to_le_bytes());
        out.extend(1u16.to_le_bytes());
        out.extend(2u16.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * 4).to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(16u16.to_le_bytes());
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    fn loud(clip: &Clip) -> f32 {
        let all: f32 = clip.samples.iter().map(|n| n * n).sum();
        (all / clip.samples.len() as f32).sqrt()
    }

    #[test]
    fn a_sound_is_written_again_as_small_as_the_compression_says() {
        let file = wav(44_100, 3.0);
        let was = placewright_sound::read(&file).unwrap();
        let none = BTreeSet::new();
        assert_eq!(smaller(&file, &none, Compression::None), None);
        let mut before = file.len();
        for compression in [Compression::Minimal, Compression::Medium, Compression::High] {
            let made = smaller(&file, &none, compression).unwrap();
            assert!(made.starts_with(b"OggS"));
            assert!(made.len() < before, "{compression:?}: {}", made.len());
            before = made.len();
            let read = placewright_sound::read(&made).unwrap();
            assert!((read.seconds() - was.seconds()).abs() < 0.01);
            assert_eq!(read.channels, 2);
            let high = compression == Compression::High;
            assert_eq!(read.rate, if high { 32_000 } else { 44_100 });
            assert!((loud(&read) / loud(&was) - 1.0).abs() < 0.1);
            // The same file each time, so a build is the same build again.
            assert_eq!(smaller(&file, &none, compression), Some(made.clone()));
            // What lost something already loses no more to minimal, and a file that is
            // small already none to any.
            assert_eq!(smaller(&made, &none, Compression::Minimal), None);
            assert_eq!(smaller(&made, &none, compression), None);
        }
        // Heard from a place in the world alone, it has one channel with high.
        let placed = BTreeSet::from([Want::Placed]);
        let one = smaller(&file, &placed, Compression::High).unwrap();
        assert_eq!(placewright_sound::read(&one).unwrap().channels, 1);
        assert!(one.len() < before);
        let both = BTreeSet::from([Want::Placed, Want::Around]);
        let two = smaller(&file, &both, Compression::High).unwrap();
        assert_eq!(placewright_sound::read(&two).unwrap().channels, 2);
        let two = smaller(&file, &placed, Compression::Medium).unwrap();
        assert_eq!(placewright_sound::read(&two).unwrap().channels, 2);
    }

    #[test]
    fn a_sound_too_short_to_gain_and_one_that_is_none_are_left() {
        assert_eq!(
            smaller(&wav(44_100, 0.01), &BTreeSet::new(), Compression::High),
            None
        );
        assert_eq!(
            smaller(b"RIFF nothing", &BTreeSet::new(), Compression::High),
            None
        );
        // Few frames a second are written all the same.
        let slow = wav(11_025, 2.0);
        let made = smaller(&slow, &BTreeSet::new(), Compression::Minimal).unwrap();
        assert_eq!(placewright_sound::read(&made).unwrap().rate, 11_025);
    }
}
