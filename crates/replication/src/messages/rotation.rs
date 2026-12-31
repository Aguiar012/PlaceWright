//! A rotation in 8 bytes: three of the four numbers of its unit quaternion, 20 bits each,
//! and which the fourth is, which the length of one gives.

use placewright_core::value::CFrame;

const BITS: u32 = 20;
/// How many steps there are from nothing to the most a number that is not the largest of
/// the four can be, the root of a half.
const STEPS: f64 = ((1 << (BITS - 1)) - 1) as f64;
const MOST: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// How much larger a number must be than one before it to be the one left out. Of two that
/// are as large, as in a quarter turn, the same is chosen whichever way they were rounded.
const LARGER_BY: f64 = 1e-4;

pub(crate) fn pack(cframe: &CFrame) -> u64 {
    let quaternion = cframe.to_quaternion();
    let mut largest = 0;
    for index in 1..4 {
        if quaternion[index].abs() > quaternion[largest].abs() + LARGER_BY {
            largest = index;
        }
    }
    // A rotation is the same with every sign turned round.
    let sign = 1.0_f64.copysign(quaternion[largest]);
    let mut packed = largest as u64;
    for (index, number) in quaternion.into_iter().enumerate() {
        if index != largest {
            let step = (number * sign / MOST * STEPS).round().clamp(-STEPS, STEPS);
            packed = packed << BITS | (step + STEPS) as u64;
        }
    }
    packed
}

pub(crate) fn unpack(packed: u64, position: [f32; 3]) -> CFrame {
    let largest = (packed >> (3 * BITS) & 3) as usize;
    let mut quaternion = [0.0; 4];
    let mut left = 1.0;
    let others = (0..4).filter(|index| *index != largest);
    for (place, index) in others.enumerate() {
        let step = packed >> ((2 - place as u32) * BITS) & ((1 << BITS) - 1);
        let number = (step as f64 - STEPS) / STEPS * MOST;
        quaternion[index] = number;
        left -= number * number;
    }
    quaternion[largest] = left.max(0.0).sqrt();
    CFrame::from_quaternion(position, quaternion)
}

/// The frame with its rotation as near as 8 bytes hold it, which is within a few
/// millionths: that of one that moves on, and is told of again.
pub fn rounded(cframe: &CFrame) -> CFrame {
    let is_finite = cframe.rotation.iter().flatten().all(|n| n.is_finite());
    if !is_finite {
        return *cframe;
    }
    unpack(pack(cframe), cframe.position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> impl Iterator<Item = CFrame> {
        let turns = (0..4000).map(|n| {
            let n = n as f32;
            [n * 0.37, n * 1.13, n * 0.71]
        });
        turns.map(|[x, y, z]| CFrame::from_orientation([x * 57.0, y * 57.0, z * 57.0]))
    }

    #[test]
    fn a_rounded_rotation_is_near_and_is_rounded_to_itself() {
        let mut most = 0.0f32;
        let mut same = 0;
        for cframe in some() {
            let near = rounded(&cframe);
            let pairs = near
                .rotation
                .iter()
                .flatten()
                .zip(cframe.rotation.iter().flatten());
            most = pairs.fold(most, |most, (a, b)| most.max((a - b).abs()));
            same += usize::from(rounded(&near) == near);
        }
        assert!(most < 5e-6, "{most}");
        // One that is not crosses whole, which only takes more bytes.
        assert!(same > 3990, "{same} of 4000");
    }

    #[test]
    fn a_rotation_along_the_axes_is_exact() {
        for x in 0..4 {
            for y in 0..4 {
                for z in 0..4 {
                    let turn = [x, y, z].map(|n| n as f32 * 90.0);
                    let exact = CFrame::from_orientation(turn);
                    let near = rounded(&exact);
                    for (a, b) in near
                        .rotation
                        .iter()
                        .flatten()
                        .zip(exact.rotation.iter().flatten())
                    {
                        assert!((a - b).abs() < 3e-6, "{turn:?}: {near:?}");
                    }
                }
            }
        }
        assert_eq!(rounded(&CFrame::IDENTITY), CFrame::IDENTITY);
    }
}
