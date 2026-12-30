//! Values as bytes, for a part of this program that shares no memory with this one: a
//! browser runs work beside the page only in a memory of its own. Both ends are the same
//! build, so nothing says what form it is in, and it is never kept.

use std::ops::Range;
use std::sync::Arc;

use crate::{Bone, FacePose, Frame, Mesh, Vertex};

pub trait Carry: Sized {
    fn put(&self, out: &mut Vec<u8>);
    /// Takes one from the front of the bytes. `None` if they end too soon or are of
    /// something else.
    fn take(from: &mut &[u8]) -> Option<Self>;

    fn put_all(all: &[Self], out: &mut Vec<u8>) {
        for one in all {
            one.put(out);
        }
    }

    fn take_all(count: usize, from: &mut &[u8]) -> Option<Vec<Self>> {
        // Each takes a byte at least, so a wrong count takes no more than there is.
        (count <= from.len()).then_some(())?;
        let mut all = Vec::with_capacity(count);
        for _ in 0..count {
            all.push(Self::take(from)?);
        }
        Some(all)
    }
}

/// Has a structure of these fields carried, each in turn.
#[macro_export]
macro_rules! carry_fields {
    ($($of:ty { $($field:ident),+ })+) => {$(
        impl $crate::Carry for $of {
            fn put(&self, out: &mut Vec<u8>) {
                $($crate::Carry::put(&self.$field, out);)+
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(Self { $($field: $crate::Carry::take(from)?),+ })
            }
        }
    )+};
}

/// Has the plain choices of an enumeration carried.
#[macro_export]
macro_rules! carry_choices {
    ($of:ty { $($choice:ident),+ }) => {
        impl $crate::Carry for $of {
            fn put(&self, out: &mut Vec<u8>) {
                out.push(*self as u8);
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let number = <u8 as $crate::Carry>::take(from)?;
                [$(Self::$choice),+].into_iter().find(|one| *one as u8 == number)
            }
        }
    };
}

fn split<'a>(from: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (first, rest) = from.split_at_checked(count)?;
    *from = rest;
    Some(first)
}

impl Carry for u8 {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }

    fn take(from: &mut &[u8]) -> Option<u8> {
        Some(split(from, 1)?[0])
    }

    fn put_all(all: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(all);
    }

    fn take_all(count: usize, from: &mut &[u8]) -> Option<Vec<u8>> {
        Some(split(from, count)?.to_vec())
    }
}

macro_rules! numbers {
    ($($number:ty)+) => {$(
        impl Carry for $number {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let bytes = split(from, size_of::<Self>())?;
                Some(Self::from_le_bytes(bytes.try_into().ok()?))
            }
        }
    )+};
}
numbers!(u16 u32 u64 f32);

impl Carry for usize {
    fn put(&self, out: &mut Vec<u8>) {
        (*self as u64).put(out);
    }

    fn take(from: &mut &[u8]) -> Option<usize> {
        u64::take(from)?.try_into().ok()
    }
}

impl Carry for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }

    fn take(from: &mut &[u8]) -> Option<bool> {
        Some(u8::take(from)? != 0)
    }
}

impl<T: Carry> Carry for Vec<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        T::put_all(self, out);
    }

    fn take(from: &mut &[u8]) -> Option<Vec<T>> {
        let count = usize::take(from)?;
        T::take_all(count, from)
    }
}

impl Carry for String {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        out.extend_from_slice(self.as_bytes());
    }

    fn take(from: &mut &[u8]) -> Option<String> {
        String::from_utf8(Vec::take(from)?).ok()
    }
}

impl Carry for Arc<str> {
    fn put(&self, out: &mut Vec<u8>) {
        self.len().put(out);
        out.extend_from_slice(self.as_bytes());
    }

    fn take(from: &mut &[u8]) -> Option<Arc<str>> {
        Some(String::take(from)?.into())
    }
}

impl<T: Carry> Carry for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(one) = self {
            one.put(out);
        }
    }

    fn take(from: &mut &[u8]) -> Option<Option<T>> {
        Some(match bool::take(from)? {
            true => Some(T::take(from)?),
            false => None,
        })
    }
}

impl<T: Carry, E: Carry> Carry for Result<T, E> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_ok().put(out);
        match self {
            Ok(one) => one.put(out),
            Err(error) => error.put(out),
        }
    }

    fn take(from: &mut &[u8]) -> Option<Result<T, E>> {
        Some(match bool::take(from)? {
            true => Ok(T::take(from)?),
            false => Err(E::take(from)?),
        })
    }
}

impl<T: Carry> Carry for Box<T> {
    fn put(&self, out: &mut Vec<u8>) {
        (**self).put(out);
    }

    fn take(from: &mut &[u8]) -> Option<Box<T>> {
        T::take(from).map(Box::new)
    }
}

impl<T: Carry + Default, const N: usize> Carry for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        T::put_all(self, out);
    }

    fn take(from: &mut &[u8]) -> Option<[T; N]> {
        let mut all = std::array::from_fn(|_| T::default());
        for one in &mut all {
            *one = T::take(from)?;
        }
        Some(all)
    }
}

impl<A: Carry, B: Carry> Carry for (A, B) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<(A, B)> {
        Some((A::take(from)?, B::take(from)?))
    }
}

impl<A: Carry, B: Carry, C: Carry> Carry for (A, B, C) {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
        self.2.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<(A, B, C)> {
        Some((A::take(from)?, B::take(from)?, C::take(from)?))
    }
}

impl Carry for Range<u32> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.start, self.end).put(out);
    }

    fn take(from: &mut &[u8]) -> Option<Range<u32>> {
        let (start, end) = Carry::take(from)?;
        Some(start..end)
    }
}

carry_fields! {
    Frame { position, rotation }
    Vertex { position, normal, uv, color }
    Bone { name, parent, rest }
    FacePose { controls, bones }
    Mesh { vertices, triangles, lesser, bones, weights, face }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mesh_is_carried_whole_and_never_in_part() {
        let mesh = Mesh {
            vertices: vec![
                Vertex {
                    position: [1.0, -2.0, 0.5],
                    color: [1, 2, 3, 4],
                    ..Default::default()
                };
                3
            ],
            triangles: vec![[0, 1, 2]],
            lesser: vec![vec![[2, 1, 0]], Vec::new()],
            bones: vec![Bone {
                name: "Root".to_owned(),
                parent: None,
                rest: Frame::IDENTITY,
            }],
            weights: vec![[(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; 3],
            face: vec![FacePose {
                controls: vec![7],
                bones: vec![(0, Frame::IDENTITY)],
            }],
        };
        let mut bytes = Vec::new();
        mesh.put(&mut bytes);
        let mut from = &bytes[..];
        assert_eq!(Mesh::take(&mut from), Some(mesh));
        assert!(from.is_empty());
        for end in 0..bytes.len() {
            assert_eq!(Mesh::take(&mut &bytes[..end]), None, "{end}");
        }
    }
}
