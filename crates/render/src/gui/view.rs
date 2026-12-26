//! What the interface's shader is told of the plane a layer lies in.

use crate::device::targets::is_srgb;
use crate::gui::quads::Lies;
use crate::math::{self, Mat4};

/// The floats a view's shader is told, and the bytes from one to the next, which the
/// device asks to be a multiple of 256.
pub(super) const VIEW_FLOATS: usize = 36;

pub(super) const VIEW_STRIDE: usize = 256;

/// A view as the shader is told it.
pub(super) struct View {
    matrix: Mat4,
    /// What a colour is multiplied by, and how much of it takes the world's light.
    light: [f32; 3],
    influence: f32,
    /// What a layer not in the world gives its target: 0 sRGB numbers, 1 linear light.
    takes: f32,
    /// How many pixels wider a quad is drawn for each unit of clip w.
    margin: f32,
    /// Whether it is shown over the world, out of reach of its haze and tone curve.
    over: bool,
    /// Where its first pixel is in the world, and one pixel right and down.
    plane: [[f32; 3]; 3],
}

pub(super) fn push_view(out: &mut Vec<u8>, view: &View) {
    let start = out.len();
    let [r, g, b] = view.light;
    let over = if view.over { 1.0 } else { 0.0 };
    let rest = [r, g, b, view.influence, view.takes, view.margin, over, 0.0];
    let plane = view.plane.map(|[x, y, z]| [x, y, z, 0.0]);
    let floats = view.matrix.iter().flatten().chain(&rest);
    let floats = floats.chain(plane.iter().flatten());
    out.extend(floats.flat_map(|value| value.to_le_bytes()));
    debug_assert_eq!(out.len() - start, VIEW_FLOATS * 4);
    out.resize(start + VIEW_STRIDE, 0);
}

/// The matrix that maps a rectangle of a layer, from `origin` for `size` pixels, over
/// a whole target.
fn flat(origin: [f32; 2], size: [f32; 2]) -> Mat4 {
    let [x, y] = [2.0 / size[0], -2.0 / size[1]];
    [
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-origin[0] * x - 1.0, -origin[1] * y + 1.0, 0.0, 1.0],
    ]
}

pub(super) fn screen_view(
    offset: [f32; 2],
    picture: [u32; 2],
    format: wgpu::TextureFormat,
) -> View {
    View {
        matrix: flat(offset.map(|by| -by), picture.map(|side| side as f32)),
        light: [1.0; 3],
        influence: 0.0,
        takes: if is_srgb(format) { 1.0 } else { 0.0 },
        margin: 1.0,
        over: true,
        plane: [[0.0; 3]; 3],
    }
}

pub(super) fn group_view(lies: &Lies, canvas: [u32; 2]) -> View {
    View {
        matrix: flat(lies.origin, canvas.map(|side| side as f32 / lies.scale)),
        light: [1.0; 3],
        influence: 0.0,
        takes: 0.0,
        margin: 1.0 / lies.scale,
        over: true,
        plane: [[0.0; 3]; 3],
    }
}

/// `from_eye` maps studs from the `eye` to clip space. `pixel` is how many studs a pixel of the picture covers one stud from the eye.
pub(super) fn world_view(
    from_eye: &Mat4,
    eye: [f32; 3],
    pixel: f32,
    [origin, right, down]: [[f32; 3]; 3],
    light: [f32; 3],
    influence: f32,
    on_top: bool,
) -> View {
    let four = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let plane = [
        four(right, 0.0),
        four(down, 0.0),
        [0.0; 4],
        four(std::array::from_fn(|a| origin[a] - eye[a]), 1.0),
    ];
    let studs = math::length(right).min(math::length(down));
    View {
        matrix: math::multiply(from_eye, &plane),
        light,
        influence,
        takes: 0.0,
        // A little more than a pixel, for a layer seen at a slant.
        margin: if studs > 0.0 {
            1.5 * pixel / studs
        } else {
            0.0
        },
        over: on_top,
        plane: [origin, right, down],
    }
}
