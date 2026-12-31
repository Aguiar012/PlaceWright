//! The pipelines that draw custom meshes, and the buffers they read.

use crate::device::faults::{shader, Faults};
use crate::device::make::vertex_buffer;
use crate::device::pipeline::{
    depth, each_corner, each_instance, picture_samples, shadow_depth, target, triangles,
    world_depth, Recipe,
};
use crate::models::model::{MODEL_VERTEX_BYTES, PLACE_BYTES};

/// Floats in one instance: ten groups of four.
pub(super) const INSTANCE_FLOATS: usize = 40;

/// How a mesh is drawn, which decides its pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Pass {
    Solid,
    /// Solid where the colour image's alpha does not cut it out.
    Cut,
    /// An image on a face of what is solid.
    Over,
    /// Over what is there, hiding nothing.
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Variant {
    pub(super) pass: Pass,
    /// Whether the shader draws the materials' patterns.
    pub(super) patterned: bool,
    pub(super) double_sided: bool,
}

/// What making a pipeline takes.
#[derive(Clone)]
pub(super) struct Maker {
    pub(super) format: wgpu::TextureFormat,
    pub(super) layout: wgpu::PipelineLayout,
}

/// Where a corner is, and in a buffer of its own what else is told of it: a device that draws in
/// tiles, and the shadow maps, read the places of many corners of which they read nothing more.
const PLACE: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];

const REST: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
    1 => Float32x2, 2 => Snorm16x4, 3 => Snorm16x4, 4 => Unorm8x4
];

const INSTANCE: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
    5 => Float32x4, 6 => Float32x4, 7 => Float32x4, 8 => Float32x4,
    9 => Float32x4, 10 => Float32x4, 11 => Float32x4, 12 => Float32x4,
    13 => Float32x4, 14 => Float32x4
];

pub(crate) type Buffers = [Option<wgpu::VertexBufferLayout<'static>>; 3];

/// The vertex buffers, the last with its first so many attributes.
fn buffers(rest: usize) -> Buffers {
    [
        each_corner(PLACE_BYTES, &PLACE),
        each_instance(INSTANCE_FLOATS * 4, &INSTANCE),
        each_corner(MODEL_VERTEX_BYTES - PLACE_BYTES, &REST[..rest]),
    ]
}

/// A buffer with room for so many instances.
pub(super) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    vertex_buffer(
        device,
        "model instances",
        (room * INSTANCE_FLOATS * 4) as u64,
    )
}

/// The vertex buffers as the pass that marks what is highlighted reads them.
pub(crate) fn mark_buffers() -> Buffers {
    buffers(1)
}

/// What draws the meshes of one variant.
#[derive(Clone)]
pub(super) struct Drawing {
    pub(super) lit: wgpu::RenderPipeline,
    /// What is cut out and large: its depth alone, then its light.
    pub(super) twice: Option<[wgpu::RenderPipeline; 2]>,
}

impl Maker {
    /// The pipelines of a variant. What an image cuts out, as leaves, is drawn twice where it is
    /// large: its depth first, and then the light of what is nearest alone. Leaves lie many deep,
    /// and the light of one costs far more than its depth.
    pub(super) fn make(
        &self,
        device: &wgpu::Device,
        variant: Variant,
        shader: &wgpu::ShaderModule,
    ) -> Drawing {
        let clear = matches!(variant.pass, Pass::Clear | Pass::Over);
        let cut = variant.pass == Pass::Cut;
        let buffers = buffers(REST.len());
        let one = |label, fragment| Recipe {
            fragment: Some(fragment),
            buffers: &buffers,
            primitive: triangles(variant.double_sided),
            depth: world_depth(!clear),
            multisample: wgpu::MultisampleState {
                // The edge of what is cut out is as smooth as a mesh's own edge.
                alpha_to_coverage_enabled: cut,
                ..picture_samples()
            },
            target: target(
                self.format,
                clear.then_some(wgpu::BlendState::ALPHA_BLENDING),
            ),
            ..Recipe::new(label, &self.layout, shader)
        };
        let twice = || {
            let first = Recipe {
                target: Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                }),
                ..one("model depth", "depth_cut")
            };
            let then = Recipe {
                depth: Some(depth(false, wgpu::CompareFunction::Equal)),
                multisample: picture_samples(),
                ..one("model light", "fragment_left")
            };
            [first.make(device), then.make(device)]
        };
        let lit = match variant.pass {
            Pass::Cut => "fragment_cut",
            Pass::Solid => "fragment_solid",
            Pass::Over | Pass::Clear => "fragment",
        };
        Drawing {
            lit: one("model", lit).make(device),
            twice: cut.then(twice),
        }
    }
}

pub(super) fn shadow_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    faults: &Faults,
) -> [[wgpu::RenderPipeline; 2]; 2] {
    let shader = shader(device, "model shadow", source, faults);
    let buffers = buffers(1);
    [false, true].map(|cut| {
        [false, true].map(|double_sided| {
            Recipe {
                vertex: if cut { "vertex" } else { "vertex_solid" },
                fragment: cut.then_some("cut"),
                buffers: if cut { &buffers } else { &buffers[..2] },
                primitive: triangles(double_sided),
                depth: shadow_depth(),
                ..Recipe::new("model shadow", layout, &shader)
            }
            .make(device)
        })
    })
}
