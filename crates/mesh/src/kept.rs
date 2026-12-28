//! A mesh ready to draw, as bytes: what a game's pack holds of a mesh, so that a player
//! reads what would else be made each time one loads.
//!
//! Its corners are as a device is given them, [`CORNER_BYTES`] each: the place, three
//! `f32`; where in its images, two `f32`; the normal, three `i16` and a zero; the way the
//! images' right runs, three `i16`, and the side their up is on, an `i16`; the colour,
//! four bytes. An `i16` holds a number from -1 to 1 as so many of 32,767.
//!
//! Written whole, the corners are those bytes:
//!
//! ```text
//! "PWMESH" | 1 | low, high: 6 f32 | corners' bytes u32 | corners of triangles u32
//!   | levels u8: start u32, end u32 | strays u8: f32 | the corners | the triangles, u32 each
//! ```
//!
//! Written in [fewer](Fewer) bits, each number of every corner comes together, a byte of
//! each at a time, which packs smaller:
//!
//! ```text
//! "PWMESH" | 2 | low, high: 6 f32 | corners u32 | corners of triangles u32
//!   | levels u8: start u32, end u32 | strays u8: f32 | bits of a place u8 | of a way u8
//!   | images in bits u8 | their low, high: 4 f32
//!   | places: 3 numbers of 2 bytes | images: 2 numbers of 2 bytes, or of 4 as they were
//!   | normals: 2 numbers of 1 or 2 bytes | rights: the same | sides: a byte | colours: 4
//!   | the triangles: each less the one before, of 2 bytes, or 4 with over 65,536 corners
//! ```
//!
//! A place is so many parts of the way from `low` to `high`. A way is two numbers that
//! fold the sphere onto a square. Numbers are little-endian.

use std::ops::Range;

use crate::{Mesh, Vertex};

/// The bytes of one corner.
pub const CORNER_BYTES: usize = 40;

const HEAD: &[u8] = b"PWMESH";
const WHOLE: u8 = 1;
const FEWER: u8 = 2;

/// The widest images' numbers that are held in bits: over a wider stretch, an image laid
/// many times over, a part in 65,536 would be seen to shift it.
const WIDEST_IN_BITS: f32 = 4.0;

/// A mesh ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// The corners, [`CORNER_BYTES`] each.
    pub corners: Vec<u8>,
    /// The corners of each triangle.
    pub indices: Vec<u32>,
    /// Which of the indices are each level of detail's, the fullest first.
    pub levels: Vec<Range<u32>>,
    /// How far each lesser level's surface is from the full one's.
    pub strays: Vec<f32>,
    /// The lowest and highest corner of the box round it.
    pub low: [f32; 3],
    pub high: [f32; 3],
}

/// In how many bits a mesh's corners are written: each axis of a place, from 8 to 16, and
/// each of the two numbers of a normal, from 6 to 16.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fewer {
    pub place: u8,
    pub way: u8,
}

/// Whether bytes are a mesh ready to draw, and not a mesh's file.
pub fn is_kept(bytes: &[u8]) -> bool {
    matches!(bytes.strip_prefix(HEAD), Some([WHOLE | FEWER, ..]))
}

impl Kept {
    /// How many corners it has.
    pub fn count(&self) -> usize {
        self.corners.len() / CORNER_BYTES
    }

    /// Writes it: whole, or in fewer bits. `None` for one of more than can be counted.
    pub fn write(&self, fewer: Option<Fewer>) -> Option<Vec<u8>> {
        let mut out = HEAD.to_vec();
        out.push(if fewer.is_some() { FEWER } else { WHOLE });
        out.extend(
            self.low
                .iter()
                .chain(&self.high)
                .flat_map(|n| n.to_le_bytes()),
        );
        let corners = match fewer {
            Some(_) => self.count(),
            None => self.corners.len(),
        };
        for count in [corners, self.indices.len()] {
            out.extend(u32::try_from(count).ok()?.to_le_bytes());
        }
        out.push(u8::try_from(self.levels.len()).ok()?);
        for level in &self.levels {
            out.extend(level.start.to_le_bytes());
            out.extend(level.end.to_le_bytes());
        }
        out.push(u8::try_from(self.strays.len()).ok()?);
        out.extend(self.strays.iter().flat_map(|n| n.to_le_bytes()));
        match fewer {
            None => {
                out.extend(&self.corners);
                out.extend(self.indices.iter().flat_map(|n| n.to_le_bytes()));
            }
            Some(fewer) => self.write_fewer(&mut out, fewer),
        }
        Some(out)
    }

    fn write_fewer(&self, out: &mut Vec<u8>, fewer: Fewer) {
        let fewer = Fewer {
            place: fewer.place.clamp(8, 16),
            way: fewer.way.clamp(6, 16),
        };
        let corners = || self.corners.chunks_exact(CORNER_BYTES);
        let float = |corner: &[u8], at: usize| {
            f32::from_le_bytes([corner[at], corner[at + 1], corner[at + 2], corner[at + 3]])
        };
        let short = |corner: &[u8], at: usize| i16::from_le_bytes([corner[at], corner[at + 1]]);
        // Where the images' numbers run from and to.
        let mut span = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for corner in corners() {
            for axis in 0..2 {
                let n = float(corner, 12 + axis * 4);
                span[axis] = span[axis].min(n);
                span[axis + 2] = span[axis + 2].max(n);
            }
        }
        let narrow = (0..2).all(|axis| {
            let wide = span[axis + 2] - span[axis];
            wide.is_finite() && wide <= WIDEST_IN_BITS
        });
        if !narrow || self.corners.is_empty() {
            span = [0.0; 4];
        }
        out.extend([fewer.place, fewer.way, u8::from(narrow)]);
        out.extend(span.iter().flat_map(|n| n.to_le_bytes()));

        let most = f32::from((1u16 << (fewer.place - 1)) - 1) * 2.0 + 1.0;
        for axis in 0..3 {
            let (low, high) = (self.low[axis], self.high[axis]);
            let numbers = corners().map(|corner| part(float(corner, axis * 4), low, high, most));
            planes(out, numbers.map(u32::from), 2);
        }
        for axis in 0..2 {
            if narrow {
                let (low, high) = (span[axis], span[axis + 2]);
                let at = |corner: &[u8]| part(float(corner, 12 + axis * 4), low, high, 65535.0);
                planes(out, corners().map(|corner| u32::from(at(corner))), 2);
            } else {
                let at = |corner: &[u8]| float(corner, 12 + axis * 4).to_bits();
                planes(out, corners().map(at), 4);
            }
        }
        let wide = if fewer.way > 8 { 2 } else { 1 };
        for at in [20, 28] {
            let way = |corner: &[u8]| {
                let unit = [0, 2, 4].map(|n| f32::from(short(corner, at + n)) / 32767.0);
                folded(unit, fewer.way)
            };
            for half in 0..2 {
                planes(
                    out,
                    corners().map(|corner| u32::from(way(corner)[half])),
                    wide,
                );
            }
        }
        out.extend(corners().map(|corner| short(corner, 34).signum() as i8 as u8));
        for channel in 36..40 {
            out.extend(corners().map(|corner| corner[channel]));
        }
        let wide = if self.count() > 65536 { 4 } else { 2 };
        // Each less the one before, so that small steps either way are small numbers; a
        // step of a narrow index is kept to its width.
        let mut before = 0u32;
        let steps = self.indices.iter().map(|index| {
            let step = index.wrapping_sub(before);
            before = *index;
            if wide == 2 {
                let step = step as u16 as i16;
                u32::from(((step << 1) ^ (step >> 15)) as u16)
            } else {
                let step = step as i32;
                ((step << 1) ^ (step >> 31)) as u32
            }
        });
        let steps: Vec<u32> = steps.collect();
        planes(out, steps.into_iter(), wide);
    }

    /// Reads what [`write`](Self::write) wrote. `None` for bytes that are not whole, or
    /// that name a corner there is none of.
    pub fn read(bytes: &[u8]) -> Option<Kept> {
        let mut left = bytes.strip_prefix(HEAD)?;
        let left = &mut left;
        let [version] = take(left)?;
        let mut box_round = [0.0; 6];
        for number in &mut box_round {
            *number = f32::from_le_bytes(take(left)?);
        }
        let [a, b, c, d, e, f] = box_round;
        let (low, high) = ([a, b, c], [d, e, f]);
        let (corners, count) = (take_u32(left)? as usize, take_u32(left)? as usize);
        let [levels] = take(left)?;
        let levels: Option<Vec<_>> = (0..levels)
            .map(|_| Some(take_u32(left)?..take_u32(left)?))
            .collect();
        let levels = levels?;
        let [strays] = take(left)?;
        let strays: Option<Vec<f32>> = (0..strays)
            .map(|_| take(left).map(f32::from_le_bytes))
            .collect();
        let strays = strays?;
        let (corners, indices) = match version {
            WHOLE => {
                let corners = take_bytes(left, corners)?.to_vec();
                let indices = take_bytes(left, count.checked_mul(4)?)?;
                let indices = (indices.chunks_exact(4))
                    .map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]))
                    .collect();
                (corners, indices)
            }
            FEWER => read_fewer(left, corners, count, low, high)?,
            _ => return None,
        };
        let kept = Kept {
            corners,
            indices,
            levels,
            strays,
            low,
            high,
        };
        let of = kept.count();
        let count = kept.indices.len() as u32;
        let sound = left.is_empty()
            && kept.corners.len().is_multiple_of(CORNER_BYTES)
            && (kept.levels.iter()).all(|l| l.start <= l.end && l.end <= count)
            && kept.indices.iter().all(|n| (*n as usize) < of);
        sound.then_some(kept)
    }

    /// The mesh it draws: its corners as vertices, and its levels of detail. A vertex
    /// whose corners differ is there once for each.
    pub fn mesh(&self) -> Mesh {
        let float = |corner: &[u8], at: usize| {
            f32::from_le_bytes([corner[at], corner[at + 1], corner[at + 2], corner[at + 3]])
        };
        let short = |corner: &[u8], at: usize| {
            f32::from(i16::from_le_bytes([corner[at], corner[at + 1]])) / 32767.0
        };
        let vertices = (self.corners.chunks_exact(CORNER_BYTES))
            .map(|corner| Vertex {
                position: [0, 4, 8].map(|at| float(corner, at)),
                uv: [12, 16].map(|at| float(corner, at)),
                normal: [20, 22, 24].map(|at| short(corner, at)),
                color: [corner[36], corner[37], corner[38], corner[39]],
            })
            .collect();
        let triangles = |level: &Range<u32>| -> Vec<[u32; 3]> {
            let own = self.indices.get(level.start as usize..level.end as usize);
            let own = own.unwrap_or_default().chunks_exact(3);
            own.map(|three| [three[0], three[1], three[2]]).collect()
        };
        let mut levels = self.levels.iter().map(triangles);
        Mesh {
            vertices,
            triangles: levels.next().unwrap_or_default(),
            lesser: levels.collect(),
            ..Default::default()
        }
    }
}

/// How many parts of `most` a number is of the way from `low` to `high`.
fn part(number: f32, low: f32, high: f32, most: f32) -> u16 {
    let wide = high - low;
    if wide.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return 0;
    }
    (((number - low) / wide).clamp(0.0, 1.0) * most).round() as u16
}

/// A way folded onto a square, each of its two numbers in so many bits.
fn folded([x, y, z]: [f32; 3], bits: u8) -> [u16; 2] {
    let most = f32::from((1u16 << (bits - 1)) - 1) * 2.0 + 1.0;
    let long = x.abs() + y.abs() + z.abs();
    if long.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return [(most / 2.0).round() as u16; 2];
    }
    let (mut x, mut y) = (x / long, y / long);
    if z < 0.0 {
        let sign = |n: f32| if n < 0.0 { -1.0 } else { 1.0 };
        (x, y) = ((1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y));
    }
    [x, y].map(|n| ((n * 0.5 + 0.5).clamp(0.0, 1.0) * most).round() as u16)
}

/// The way [`folded`] folded, as three numbers of an `i16` each.
fn unfolded(way: [u16; 2], bits: u8) -> [i16; 3] {
    let most = f32::from((1u16 << (bits - 1)) - 1) * 2.0 + 1.0;
    let [mut x, mut y] = way.map(|n| f32::from(n) / most * 2.0 - 1.0);
    let z = 1.0 - x.abs() - y.abs();
    let under = (-z).max(0.0);
    x += if x >= 0.0 { -under } else { under };
    y += if y >= 0.0 { -under } else { under };
    let long = (x * x + y * y + z * z).sqrt().max(f32::MIN_POSITIVE);
    [x, y, z].map(|n| (n / long * 32767.0).round() as i16)
}

/// Writes numbers a byte of each at a time: the lowest bytes of all, then the next.
fn planes(out: &mut Vec<u8>, numbers: impl Iterator<Item = u32>, wide: usize) {
    let numbers: Vec<u32> = numbers.collect();
    for byte in 0..wide {
        out.extend(numbers.iter().map(|n| (n >> (byte * 8)) as u8));
    }
}

/// Reads `count` numbers [`planes`] wrote.
fn read_planes(left: &mut &[u8], count: usize, wide: usize) -> Option<Vec<u32>> {
    let bytes = take_bytes(left, count.checked_mul(wide)?)?;
    let number = |at: usize| {
        (0..wide).fold(0, |n, byte| {
            n | u32::from(bytes[byte * count + at]) << (byte * 8)
        })
    };
    Some((0..count).map(number).collect())
}

/// The corners and triangles of a mesh written in fewer bits.
fn read_fewer(
    left: &mut &[u8],
    corners: usize,
    count: usize,
    low: [f32; 3],
    high: [f32; 3],
) -> Option<(Vec<u8>, Vec<u32>)> {
    let [place, way, narrow] = take(left)?;
    if !(8..=16).contains(&place) || !(6..=16).contains(&way) || narrow > 1 {
        return None;
    }
    let mut span = [0.0; 4];
    for number in &mut span {
        *number = f32::from_le_bytes(take(left)?);
    }
    // No more corners than the bytes left could hold, so damaged bytes ask for no room.
    if corners > left.len() {
        return None;
    }
    let most = f32::from((1u16 << (place - 1)) - 1) * 2.0 + 1.0;
    let mut floats: Vec<Vec<f32>> = Vec::new();
    for axis in 0..3 {
        let parts = read_planes(left, corners, 2)?;
        let (low, wide) = (low[axis], high[axis] - low[axis]);
        floats.push(
            parts
                .iter()
                .map(|n| low + *n as f32 / most * wide)
                .collect(),
        );
    }
    for axis in 0..2 {
        if narrow == 1 {
            let parts = read_planes(left, corners, 2)?;
            let (low, wide) = (span[axis], span[axis + 2] - span[axis]);
            floats.push(
                parts
                    .iter()
                    .map(|n| low + *n as f32 / 65535.0 * wide)
                    .collect(),
            );
        } else {
            let bits = read_planes(left, corners, 4)?;
            floats.push(bits.into_iter().map(f32::from_bits).collect());
        }
    }
    let wide = if way > 8 { 2 } else { 1 };
    let mut ways = Vec::new();
    for _ in 0..4 {
        ways.push(read_planes(left, corners, wide)?);
    }
    let sides = take_bytes(left, corners)?;
    let colors = take_bytes(left, corners.checked_mul(4)?)?;
    let wide = if corners > 65536 { 4 } else { 2 };
    let steps = read_planes(left, count, wide)?;
    let mut before = 0u32;
    let indices = steps.into_iter().map(|step| {
        let step = (step >> 1) ^ (step & 1).wrapping_neg();
        before = before.wrapping_add(step);
        if wide == 2 {
            before &= 0xffff;
        }
        before
    });
    let indices = indices.collect();

    let mut out = Vec::with_capacity(corners * CORNER_BYTES);
    for at in 0..corners {
        for numbers in &floats {
            out.extend(numbers[at].to_le_bytes());
        }
        let normal = unfolded([ways[0][at] as u16, ways[1][at] as u16], way);
        let right = unfolded([ways[2][at] as u16, ways[3][at] as u16], way);
        let side = i16::from(sides[at] as i8).signum() * 32767;
        let [x, y, z] = normal;
        let [rx, ry, rz] = right;
        for n in [x, y, z, 0, rx, ry, rz, side] {
            out.extend(n.to_le_bytes());
        }
        out.extend((0..4).map(|channel| colors[channel * corners + at]));
    }
    Some((out, indices))
}

/// Takes a number, or anything else of so many bytes, off the front.
fn take<const N: usize>(left: &mut &[u8]) -> Option<[u8; N]> {
    let (own, rest) = left.split_first_chunk()?;
    *left = rest;
    Some(*own)
}

fn take_u32(left: &mut &[u8]) -> Option<u32> {
    take(left).map(u32::from_le_bytes)
}

/// Takes so many bytes off the front.
fn take_bytes<'a>(left: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (own, rest) = left.split_at_checked(count)?;
    *left = rest;
    Some(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dome of so many corners a side, each with a way of its own.
    fn dome(across: u32) -> Kept {
        let mut kept = Kept::default();
        let side = across + 1;
        for n in 0..side * side {
            let (x, y) = (
                (n % side) as f32 / across as f32,
                (n / side) as f32 / across as f32,
            );
            let (a, b) = (x * 2.0 - 1.0, y * 2.0 - 1.0);
            let up = (1.0 - (a * a + b * b) * 0.5).max(0.0).sqrt();
            let long = (a * a + b * b + up * up).sqrt();
            let place = [a * 30.0, up * 7.0 - 2.0, b * 11.0];
            kept.corners
                .extend(place.iter().chain(&[x, y]).flat_map(|n| n.to_le_bytes()));
            let right = [up, 0.0, -a];
            let long_right = (up * up + a * a).sqrt().max(0.001);
            let side_of = if n % 2 == 0 { 1.0 } else { -1.0 };
            let shorts = [a / long, up / long, b / long, 0.0]
                .into_iter()
                .chain(right.map(|n| n / long_right))
                .chain([side_of]);
            for n in shorts {
                kept.corners
                    .extend(((n * 32767.0).round() as i16).to_le_bytes());
            }
            kept.corners.extend([255, n as u8, (n / 3) as u8, 200]);
        }
        let squares = (0..across * across).map(|n| (n / across) * side + n % across);
        kept.indices = squares
            .flat_map(|n| [n, n + side, n + 1, n + 1, n + side, n + side + 1])
            .collect();
        let all = kept.indices.len() as u32;
        kept.levels = vec![0..all, all - 6..all];
        kept.strays = vec![0.25];
        (kept.low, kept.high) = ([-30.0, -2.0, -11.0], [30.0, 5.0, 11.0]);
        kept
    }

    fn float(corner: &[u8], at: usize) -> f32 {
        f32::from_le_bytes([corner[at], corner[at + 1], corner[at + 2], corner[at + 3]])
    }

    fn short(corner: &[u8], at: usize) -> f32 {
        f32::from(i16::from_le_bytes([corner[at], corner[at + 1]])) / 32767.0
    }

    #[test]
    fn a_mesh_written_whole_is_read_as_it_was_and_damaged_bytes_are_refused() {
        let kept = dome(12);
        let bytes = kept.write(None).unwrap();
        assert!(is_kept(&bytes) && !is_kept(b"version 2.00\n"));
        assert_eq!(Kept::read(&bytes), Some(kept));
        for end in [0, 6, 7, 40, 60, bytes.len() / 2, bytes.len() - 1] {
            assert!(Kept::read(&bytes[..end]).is_none(), "{end}");
        }
        let mut wrong = bytes;
        let last = wrong.len() - 1;
        wrong[last] = 255;
        assert!(Kept::read(&wrong).is_none());
    }

    #[test]
    fn a_mesh_written_in_fewer_bits_is_smaller_and_as_near_as_its_bits() {
        let kept = dome(40);
        let whole = kept.write(None).unwrap();
        let mut before = whole.len();
        for (place, way, off_place, off_way) in [
            (16, 12, 0.001, 0.002),
            (14, 8, 0.004, 0.02),
            (12, 8, 0.016, 0.02),
        ] {
            let bytes = kept.write(Some(Fewer { place, way })).unwrap();
            assert!(is_kept(&bytes));
            assert!(bytes.len() < whole.len() * 6 / 10, "{}", bytes.len());
            let deflated = miniz_oxide::deflate::compress_to_vec(&bytes, 9).len();
            assert!(deflated <= before, "{place}: {deflated} of {before}");
            before = deflated;
            let read = Kept::read(&bytes).unwrap();
            assert_eq!(
                (&read.indices, &read.levels, &read.strays),
                (&kept.indices, &kept.levels, &kept.strays)
            );
            assert_eq!((read.low, read.high), (kept.low, kept.high));
            let pairs = (read.corners.chunks_exact(CORNER_BYTES))
                .zip(kept.corners.chunks_exact(CORNER_BYTES));
            for (read, was) in pairs {
                for at in [0, 4, 8] {
                    let off = (float(read, at) - float(was, at)).abs();
                    assert!(off <= off_place, "{place}: a place is {off} off");
                }
                for at in [12, 16] {
                    assert!((float(read, at) - float(was, at)).abs() < 0.0001);
                }
                for at in [20, 22, 24, 28, 30, 32] {
                    let off = (short(read, at) - short(was, at)).abs();
                    assert!(off <= off_way, "{way}: a way is {off} off");
                }
                assert_eq!((&read[26..28], &read[34..]), (&was[26..28], &was[34..]));
            }
            for end in [7, 60, 90, bytes.len() / 2, bytes.len() - 1] {
                assert!(Kept::read(&bytes[..end]).is_none(), "{end}");
            }
        }
    }

    #[test]
    fn images_laid_many_times_over_keep_their_numbers_and_many_corners_their_triangles() {
        let mut kept = dome(4);
        // The first corner's image is far along.
        kept.corners[12..16].copy_from_slice(&37.5f32.to_le_bytes());
        let fewer = Some(Fewer { place: 16, way: 12 });
        let read = Kept::read(&kept.write(fewer).unwrap()).unwrap();
        let pairs =
            (read.corners.chunks_exact(CORNER_BYTES)).zip(kept.corners.chunks_exact(CORNER_BYTES));
        for (read, was) in pairs {
            assert_eq!(&read[12..20], &was[12..20]);
        }
        // More corners than two bytes count.
        let mut many = dome(300);
        many.indices.extend([90_000, 3, 70_000]);
        let read = Kept::read(&many.write(fewer).unwrap()).unwrap();
        assert_eq!(read.indices, many.indices);
    }

    #[test]
    fn the_mesh_of_one_has_its_corners_and_its_levels() {
        let kept = dome(6);
        let mesh = kept.mesh();
        assert_eq!(mesh.vertices.len(), 49);
        assert_eq!((mesh.triangles.len(), mesh.lesser.len()), (72, 1));
        assert_eq!(mesh.lesser[0], vec![[40, 47, 41], [41, 47, 48]]);
        let first = mesh.vertices[0];
        assert_eq!(first.position, [-30.0, -2.0, -11.0]);
        assert_eq!((first.uv, first.color), ([0.0, 0.0], [255, 0, 0, 200]));
    }
}
