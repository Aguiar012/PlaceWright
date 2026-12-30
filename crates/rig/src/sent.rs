//! A clip as bytes: what a pack holds beside the instances an animation was read from, so
//! that a game that plays it makes no instances. A long one of many joints is thousands of
//! them, more than a frame has time for.
//!
//! Numbers are little-endian, and counts are `u32`. A pose is kept in single numbers, as a
//! file keeps it. Whoever reads a clip was built with whoever wrote it, so nothing says
//! which form it is in.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::channel::{Channel, JointCurves, NumberChannel, NumberKey, Turn};
use crate::clip::{Clip, Easing, Key, Marker, Priority};
use crate::curve::{CurveKey, Interpolation, RotationOrder};
use crate::pose::JointPose;

/// Something written to bytes and read from the front of them, or `None` from bytes that
/// end too soon or are of something else.
trait Sent: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(from: &mut &[u8]) -> Option<Self>;
}

impl Clip {
    /// The clip as bytes, for [`from_bytes`](Self::from_bytes).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.put(&mut out);
        out
    }

    /// Reads a clip from the bytes [`to_bytes`](Self::to_bytes) gave.
    pub fn from_bytes(mut bytes: &[u8]) -> Option<Clip> {
        let clip = Clip::take(&mut bytes)?;
        bytes.is_empty().then_some(clip)
    }
}

/// What a packed animation starts with.
const PACKED: &[u8] = b"placewright-clip:";

/// An animation as a pack holds it: its clip, and the instances it was read from as the
/// bytes they are kept as.
pub fn pack_clip(clip: &Clip, instances: &[u8]) -> Vec<u8> {
    let clip = clip.to_bytes();
    let count = (clip.len() as u32).to_le_bytes();
    [PACKED, &count, &clip, instances].concat()
}

/// The clip and the instances of what [`pack_clip`] gave, or `None` from anything else.
pub fn unpack_clip(bytes: &[u8]) -> Option<(Clip, &[u8])> {
    let mut rest = bytes.strip_prefix(PACKED)?;
    let count = u32::take(&mut rest)? as usize;
    let (clip, instances) = rest.split_at_checked(count)?;
    Some((Clip::from_bytes(clip)?, instances))
}

macro_rules! numbers {
    ($($number:ty)+) => {$(
        impl Sent for $number {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let (first, rest) = from.split_first_chunk()?;
                *from = rest;
                Some(Self::from_le_bytes(*first))
            }
        }
    )+};
}
numbers!(u8 u32 f32 f64);

macro_rules! fields {
    ($($of:ty { $($field:ident),+ })+) => {$(
        impl Sent for $of {
            fn put(&self, out: &mut Vec<u8>) {
                $(self.$field.put(out);)+
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(Self { $($field: Sent::take(from)?),+ })
            }
        }
    )+};
}
fields! {
    Clip {
        name, length, looped, priority, authored_speed, authored_hip_height, markers,
        channels, numbers
    }
    Marker { time, name, value }
    Key { time, pose, easing }
    NumberKey { time, value, easing }
    JointCurves { position, rotation }
}

/// Has the choices of an enumeration written as their place in the list of them all.
macro_rules! choices {
    ($($of:ty: $all:expr;)+) => {$(
        impl Sent for $of {
            fn put(&self, out: &mut Vec<u8>) {
                let at = $all.iter().position(|one| one == self);
                out.push(at.unwrap_or_default() as u8);
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                $all.get(usize::from(u8::take(from)?)).copied()
            }
        }
    )+};
}
choices! {
    bool: [false, true];
    Priority: Priority::ALL;
    Easing: Easing::ALL;
    Interpolation: Interpolation::ALL;
}

impl Sent for RotationOrder {
    fn put(&self, out: &mut Vec<u8>) {
        self.number().put(out);
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(RotationOrder::from_number(u32::take(from)?))
    }
}

impl Sent for JointPose {
    fn put(&self, out: &mut Vec<u8>) {
        let all = self.rotation.iter().chain(&self.translation);
        all.for_each(|number| (*number as f32).put(out));
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut all = [0.0; 7];
        for number in &mut all {
            *number = f64::from(f32::take(from)?);
        }
        let [x, y, z, w, translation @ ..] = all;
        Some(JointPose::new([x, y, z, w], translation))
    }
}

impl Sent for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend_from_slice(self.as_bytes());
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        let count = u32::take(from)? as usize;
        let (text, rest) = from.split_at_checked(count)?;
        *from = rest;
        std::str::from_utf8(text).ok().map(str::to_owned)
    }
}

impl<T: Sent> Sent for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(one) = self {
            one.put(out);
        }
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(from)? {
            Some(T::take(from)?)
        } else {
            None
        })
    }
}

impl<T: Sent> Sent for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        self.iter().for_each(|one| one.put(out));
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        let count = u32::take(from)? as usize;
        // Each takes a byte at least, so a wrong count takes no more than there is.
        let mut all = Vec::with_capacity(count.min(from.len()));
        for _ in 0..count {
            all.push(T::take(from)?);
        }
        Some(all)
    }
}

impl<T: Sent, const N: usize> Sent for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        self.iter().for_each(|one| one.put(out));
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut all = Vec::with_capacity(N);
        for _ in 0..N {
            all.push(T::take(from)?);
        }
        all.try_into().ok()
    }
}

impl<T: Sent> Sent for BTreeMap<Rc<str>, T> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        for (name, one) in self {
            name.to_string().put(out);
            one.put(out);
        }
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut all = BTreeMap::new();
        for _ in 0..u32::take(from)? {
            let name = String::take(from)?;
            all.insert(name.into(), T::take(from)?);
        }
        Some(all)
    }
}

impl<V: Sent> Sent for CurveKey<V> {
    fn put(&self, out: &mut Vec<u8>) {
        self.time.put(out);
        self.value.put(out);
        self.interpolation.put(out);
        self.left.put(out);
        self.right.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(CurveKey {
            time: Sent::take(from)?,
            value: Sent::take(from)?,
            interpolation: Sent::take(from)?,
            left: Sent::take(from)?,
            right: Sent::take(from)?,
        })
    }
}

impl Sent for Turn {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Turn::None => out.push(0),
            Turn::Angles(angles, order) => {
                out.push(1);
                angles.put(out);
                order.put(out);
            }
            Turn::Turns(keys) => {
                out.push(2);
                keys.put(out);
            }
        }
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::take(from)? {
            0 => Turn::None,
            1 => Turn::Angles(Sent::take(from)?, Sent::take(from)?),
            2 => Turn::Turns(Sent::take(from)?),
            _ => return None,
        })
    }
}

impl Sent for Channel {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Channel::Keys(keys) => {
                out.push(0);
                keys.put(out);
            }
            Channel::Curves(curves) => {
                out.push(1);
                curves.put(out);
            }
        }
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::take(from)? {
            0 => Channel::Keys(Sent::take(from)?),
            1 => Channel::Curves(Box::new(Sent::take(from)?)),
            _ => return None,
        })
    }
}

impl Sent for NumberChannel {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            NumberChannel::Keys(keys) => {
                out.push(0);
                keys.put(out);
            }
            NumberChannel::Curve(keys) => {
                out.push(1);
                keys.put(out);
            }
        }
    }

    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::take(from)? {
            0 => NumberChannel::Keys(Sent::take(from)?),
            1 => NumberChannel::Curve(Sent::take(from)?),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clip with something in every field, of numbers a single number holds.
    fn full() -> Clip {
        let mut clip = Clip::empty("Wave");
        clip.length = 1.5;
        clip.looped = true;
        clip.priority = Priority::Action3;
        clip.authored_speed = Some(16.0);
        clip.authored_hip_height = Some(2.0);
        clip.markers.push(Marker {
            time: 0.1,
            name: "Hand".to_owned(),
            value: Some("up".to_owned()),
        });
        clip.markers.push(Marker {
            time: 0.2,
            name: "End".to_owned(),
            value: None,
        });
        for (at, easing) in Easing::ALL.into_iter().enumerate() {
            let pose = JointPose::new([0.0, 0.0, 0.0, 1.0], [at as f64, -0.5, 0.25]);
            let time = at as f64 / 10.0;
            clip.add_key("Arm", Key { time, pose, easing });
            let key = NumberKey {
                time,
                value: 0.1,
                easing,
            };
            clip.add_number("JawDrop", key);
        }
        let mut key = CurveKey::new(0.3, 0.7, Interpolation::Cubic);
        key.left = Some(0.1);
        let curves = JointCurves {
            position: [vec![key], Vec::new(), vec![key, key]],
            rotation: Turn::Angles(
                [Vec::new(), vec![key], Vec::new()],
                RotationOrder::from_number(4),
            ),
        };
        let turns = JointCurves {
            position: Default::default(),
            rotation: Turn::Turns(vec![CurveKey::new(
                0.0,
                [0.0, 0.0, 0.0, 1.0],
                Interpolation::Constant,
            )]),
        };
        for (name, of) in [("Leg", curves), ("Head", turns)] {
            clip.set_channel(name, Channel::Curves(Box::new(of)));
        }
        clip.set_number("Blink", NumberChannel::Curve(vec![key]));
        clip
    }

    #[test]
    fn a_clip_is_the_same_out_of_its_bytes() {
        let clip = full();
        assert_eq!(Clip::from_bytes(&clip.to_bytes()), Some(clip));
    }

    #[test]
    fn a_packed_clip_comes_apart_again() {
        let clip = full();
        let packed = pack_clip(&clip, b"instances");
        let (read, instances) = unpack_clip(&packed).unwrap();
        assert_eq!((read, instances), (clip, &b"instances"[..]));
        assert!(unpack_clip(b"instances").is_none());
        assert!(unpack_clip(&packed[..40]).is_none());
    }

    #[test]
    fn bytes_that_end_too_soon_or_too_late_are_no_clip() {
        let mut bytes = full().to_bytes();
        for end in 0..bytes.len() {
            assert_eq!(Clip::from_bytes(&bytes[..end]), None);
        }
        bytes.push(0);
        assert_eq!(Clip::from_bytes(&bytes), None);
    }
}
