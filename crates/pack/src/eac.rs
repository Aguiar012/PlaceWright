//! Blocks of EAC, which phones read: eleven bits for one number of each of sixteen pixels,
//! in eight bytes. Written from the public description of the format.

/// How far from a block's own number each of the eight steps of a table is.
const TABLES: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// The largest number of eleven bits.
const MOST: i32 = 2047;

/// The eight numbers a block can give a pixel.
fn steps(base: i32, multiplier: i32, table: usize) -> [i32; 8] {
    let step = if multiplier == 0 { 1 } else { multiplier * 8 };
    TABLES[table].map(|off| (base * 8 + 4 + off * step).clamp(0, MOST))
}

/// Where in a block, whose pixels go row by row, the one its `n`th three bits are for is:
/// those go column by column.
fn place(n: usize) -> usize {
    n % 4 * 4 + n / 4
}

/// Packs the numbers of sixteen pixels, row by row.
fn pack(pixels: [u8; 16]) -> [u8; 8] {
    let want = pixels.map(|pixel| (i32::from(pixel) * MOST + 127) / 255);
    let (low, high) = want
        .iter()
        .fold((MOST, 0), |(low, high), n| (low.min(*n), high.max(*n)));
    let mut best = (i32::MAX, 0, 0, 0);
    for (table, offs) in TABLES.iter().enumerate() {
        let (down, up) = (offs[3], offs[7]);
        let near = (high - low) / ((up - down) * 8);
        for multiplier in (near - 1).max(0)..=(near + 1).min(15) {
            let step = if multiplier == 0 { 1 } else { multiplier * 8 };
            // The middle of what the steps reach lies on the middle of what is there.
            let base = (low + high - (up + down) * step) / 16;
            for base in (base - 1).max(0)..=(base + 1).min(255) {
                let at = steps(base, multiplier, table);
                let mut off = 0;
                for want in want {
                    let nearest = at.iter().map(|at| (at - want) * (at - want)).min();
                    off += nearest.unwrap_or_default();
                    if off >= best.0 {
                        break;
                    }
                }
                if off < best.0 {
                    best = (off, base, multiplier, table);
                }
            }
        }
    }
    let (_, base, multiplier, table) = best;
    let at = steps(base, multiplier, table);
    let mut bits = (base as u64) << 56 | (multiplier as u64) << 52 | (table as u64) << 48;
    for n in 0..16 {
        let want = want[place(n)];
        let step = (0..8).min_by_key(|step: &usize| (at[*step] - want).abs());
        bits |= (step.unwrap_or_default() as u64) << (45 - 3 * n);
    }
    bits.to_be_bytes()
}

/// Packs pixels of `each` bytes, one or two, into as many blocks for each sixteen. The
/// width and the height are multiples of four.
pub fn blocks(pixels: &[u8], width: u32, height: u32, each: usize) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let mut out = Vec::with_capacity(width * height / 2 * each);
    for y in (0..height).step_by(4) {
        for x in (0..width).step_by(4) {
            for channel in 0..each {
                let at = |n: usize| ((y + n / 4) * width + x + n % 4) * each + channel;
                out.extend(pack(std::array::from_fn(|n| pixels[at(n)])));
            }
        }
    }
    out
}

/// Reads a block to the numbers of its sixteen pixels, row by row.
pub(crate) fn unpack(block: [u8; 8]) -> [u8; 16] {
    let bits = u64::from_be_bytes(block);
    let at = steps(
        (bits >> 56) as i32,
        (bits >> 52 & 15) as i32,
        (bits >> 48 & 15) as usize,
    );
    let mut out = [0; 16];
    for n in 0..16 {
        let number = at[(bits >> (45 - 3 * n) & 7) as usize];
        out[place(n)] = ((number * 255 + MOST / 2) / MOST) as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_come_back_near_to_what_they_were() {
        // A block of the format worked out by hand: a base of 16, a multiplier of one, the
        // first table, and the eight steps down the first two columns.
        let bits = 16u64 << 56 | 1 << 52 | 0o0123_4567_0000_0000;
        let read = unpack(bits.to_be_bytes());
        let eighth = |off: i32| (((132 + off * 8).max(0) * 255 + 1023) / 2047) as u8;
        assert_eq!(read[0], eighth(-3));
        assert_eq!((read[4], read[12]), (eighth(-6), eighth(-15)));
        assert_eq!((read[1], read[13]), (eighth(2), eighth(14)));
        for flat in [0, 1, 77, 128, 254, 255] {
            assert_eq!(unpack(pack([flat; 16])), [flat; 16]);
        }
        let slope: [u8; 16] = std::array::from_fn(|n| (40 + n % 4 * 9 + n / 4 * 3) as u8);
        for (was, is) in slope.iter().zip(unpack(pack(slope))) {
            assert!(was.abs_diff(is) <= 3, "{was} {is}");
        }
        // Two numbers a pixel are two blocks, and each block is one of its own pixels.
        let two: Vec<u8> = (0..8 * 4).flat_map(|n| [n % 8 / 4 * 200, 9]).collect();
        let blocks = blocks(&two, 8, 4, 2);
        let read: Vec<_> = (blocks.chunks_exact(8))
            .map(|block| unpack(block.try_into().unwrap())[5])
            .collect();
        assert_eq!(read, [0, 9, 200, 9]);
    }
}
