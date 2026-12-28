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

/// How much smaller a sound must come out to be taken: one that is hardly smaller is not
/// worth what writing it again loses.
const WORTH: f64 = 0.9;

/// How many frames are given to the encoder at once.
const AT_ONCE: usize = 4096;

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
        Compression::Minimal => (192_000, 0.0),
        Compression::Medium => (96_000, 112_000.0),
        Compression::High => (64_000, 72_000.0),
    };
    let seconds = placewright_sound::seconds(bytes).ok()?;
    if seconds <= 0.0 || bytes.len() as f64 * 8.0 / seconds <= small {
        return None;
    }
    let mut clip = placewright_sound::read(bytes).ok()?;
    if compression == Compression::High {
        // Heard from a place in the world alone, its channels are heard as one.
        let placed = wants.contains(&Want::Placed) && !wants.contains(&Want::Around);
        if placed && clip.channels > 1 {
            clip = as_one(&clip);
        }
        if clip.rate > HIGH_RATE {
            clip = at_rate(&clip, HIGH_RATE);
        }
    }
    // One channel takes more than half of what two do, which share what they have alike.
    let bits = match clip.channels {
        1 => bits * 6 / 10,
        channels => bits / 2 * u32::from(channels),
    };
    let made = encode(&clip, bits)?;
    if made.len() as f64 > bytes.len() as f64 * WORTH {
        return None;
    }
    // What the engine cannot read back as the same sound is not taken.
    let read = placewright_sound::read(&made).ok()?;
    let same = (read.rate, read.channels) == (clip.rate, clip.channels)
        && (read.seconds() - seconds).abs() < 0.05;
    same.then_some(made)
}

/// A clip as an Ogg Vorbis file of about so many bits a second.
fn encode(clip: &Clip, bits: u32) -> Option<Vec<u8>> {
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
        while at < clip.frames() {
            let end = (at + AT_ONCE).min(clip.frames());
            let block: Vec<&[f32]> = apart.iter().map(|channel| &channel[at..end]).collect();
            encoder.encode_audio_block(&block).ok()?;
            at = end;
        }
        encoder.finish().ok()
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
fn at_rate(clip: &Clip, rate: u32) -> Clip {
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
        let first = (centre - reach).ceil().max(0.0) as usize;
        let last = ((centre + reach).floor() as usize).min(frames.saturating_sub(1));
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
                .map(|(frame, weight)| clip.samples[frame * count + channel] * weight)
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
