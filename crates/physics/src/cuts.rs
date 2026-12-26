//! The hulls of a mesh as bytes, which a game's pack keeps so that no host has to cut the
//! mesh.
//!
//! ```text
//! "PWHULL" | version u8 | how many cuts u8 | cuts
//! cut  = fit u8 | what it is u8 | [bulk: 13 f64] | how many hulls u16 | hulls
//! hull = how many corners u16 | corners, three f32 each
//! ```
//!
//! Numbers are little-endian. A cut of a mesh that encloses nothing ends after what it is.

use rapier3d::math::Vector;

use crate::bulk::Bulk;
use crate::shape::{CutMesh, Fit, Made};

const HEAD: &[u8] = b"PWHULL\x01";

const FITS: [Fit; 4] = [Fit::Box, Fit::Hull, Fit::Cut, Fit::Close];

/// What a cut is: whether it has hulls, whether they are its box, and whether it has a
/// bulk.
const SOLID: u8 = 1;
const BOX: u8 = 2;
const BULK: u8 = 4;

/// Writes cuts of one mesh, each with how closely it was cut.
pub fn write_cuts(cuts: &[(Fit, CutMesh)]) -> Vec<u8> {
    let mut out = HEAD.to_vec();
    out.push(cuts.len() as u8);
    for (fit, CutMesh(made)) in cuts {
        out.push(FITS.iter().position(|of| of == fit).unwrap_or_default() as u8);
        let Some(made) = made else {
            out.push(0);
            continue;
        };
        let is_box = if made.is_box { BOX } else { 0 };
        let has_bulk = if made.bulk.is_some() { BULK } else { 0 };
        out.push(SOLID | is_box | has_bulk);
        for number in made.bulk.iter().flat_map(Bulk::numbers) {
            out.extend(number.to_le_bytes());
        }
        out.extend((made.hulls.len() as u16).to_le_bytes());
        for hull in &made.hulls {
            out.extend((hull.len() as u16).to_le_bytes());
            for number in hull.iter().flat_map(|corner| corner.to_array()) {
                out.extend(number.to_le_bytes());
            }
        }
    }
    out
}

/// Whether bytes are what [`write_cuts`] wrote, and not a mesh.
pub fn are_cuts(bytes: &[u8]) -> bool {
    bytes.starts_with(HEAD)
}

/// Reads what [`write_cuts`] wrote. `None` for bytes that are not whole.
pub fn read_cuts(bytes: &[u8]) -> Option<Vec<(Fit, CutMesh)>> {
    let mut left = bytes.strip_prefix(HEAD)?;
    let [count] = take(&mut left)?;
    let cuts: Option<Vec<_>> = (0..count).map(|_| read_cut(&mut left)).collect();
    cuts.filter(|_| left.is_empty())
}

fn read_cut(left: &mut &[u8]) -> Option<(Fit, CutMesh)> {
    let [fit, is] = take(left)?;
    let fit = *FITS.get(usize::from(fit))?;
    if is & SOLID == 0 {
        return Some((fit, CutMesh(None)));
    }
    let bulk = if is & BULK == 0 {
        None
    } else {
        let mut numbers = [0.0; Bulk::NUMBERS];
        for number in &mut numbers {
            *number = f64::from_le_bytes(take(left)?);
        }
        Some(Bulk::of_numbers(numbers))
    };
    let mut hulls = Vec::new();
    for _ in 0..u16::from_le_bytes(take(left)?) {
        let mut hull = Vec::new();
        for _ in 0..u16::from_le_bytes(take(left)?) {
            let mut number = || Some(f32::from_le_bytes(take(left)?)).filter(|n| n.is_finite());
            hull.push(Vector::new(number()?, number()?, number()?));
        }
        hulls.push(hull);
    }
    let made = Made {
        hulls,
        bulk,
        is_box: is & BOX != 0,
    };
    Some((fit, CutMesh(Some(made))))
}

fn take<const N: usize>(left: &mut &[u8]) -> Option<[u8; N]> {
    let (own, rest) = left.split_first_chunk()?;
    *left = rest;
    Some(*own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MeshShape;

    #[test]
    fn cuts_read_back_as_they_were_and_damaged_ones_do_not() {
        let corners: Vec<[f32; 3]> = (0..8)
            .map(|n| [n & 1, n >> 1 & 1, n >> 2].map(|n| n as f32 * 3.0))
            .collect();
        let triangles = [
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6],
            [0, 1, 4],
            [1, 5, 4],
        ];
        let mesh = MeshShape {
            corners: &corners,
            triangles: &triangles,
        };
        let mut cuts: Vec<_> = FITS.map(|fit| (fit, CutMesh::new(mesh, fit))).to_vec();
        let nothing = MeshShape {
            corners: &[],
            triangles: &[],
        };
        cuts.push((Fit::Hull, CutMesh::new(nothing, Fit::Hull)));
        let bytes = write_cuts(&cuts);
        assert!(are_cuts(&bytes));
        assert_eq!(read_cuts(&bytes), Some(cuts));
        for end in 0..bytes.len() {
            assert_eq!(read_cuts(&bytes[..end]), None, "{end}");
        }
    }
}
