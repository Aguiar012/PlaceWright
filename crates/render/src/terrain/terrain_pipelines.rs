//! The pipelines that draw terrain.

use crate::device::faults::{shader, Faults};
use crate::device::make::pipeline_layout;
use crate::device::pipeline::{
    depth, each_corner, each_instance, picture_samples, shadow_depth, strip, target, triangles,
    world_depth, Recipe,
};
use crate::lighting::near_lights::NearLights;
use crate::terrain::fitter::Fitter;
use crate::terrain::grass::BLADE_BYTES;
use crate::terrain::vertices::TERRAIN_VERTEX_BYTES;

/// The pipelines that draw terrain in the picture, made from its shader.
pub(crate) struct Shown {
    pub(super) ground: wgpu::RenderPipeline,
    /// The ground of one image of one material, and that of it which is nearly level: drawn by
    /// `ground` it looks the same, but takes a phone up to twice as long. See
    /// [`Simple`](crate::terrain::vertices::Simple).
    pub(super) one: wgpu::RenderPipeline,
    pub(super) level: wgpu::RenderPipeline,
    pub(super) grass: wgpu::RenderPipeline,
    pub(super) water: wgpu::RenderPipeline,
}

/// The other pipelines terrain takes.
pub(crate) struct Pipelines {
    pub(super) shadow: wgpu::RenderPipeline,
    /// What draws an image at a layer's size.
    pub(super) fitter: Fitter,
}

/// What the terrain's pipelines are made from.
#[derive(Clone)]
pub(super) struct PipelineMaker {
    /// Where a shader that does not compile is told.
    pub(super) faults: Faults,
    pub(super) format: wgpu::TextureFormat,
    pub(super) globals: wgpu::BindGroupLayout,
    pub(super) shadow_layout: wgpu::BindGroupLayout,
    pub(super) sky_layout: wgpu::BindGroupLayout,
    pub(super) layout: wgpu::BindGroupLayout,
    pub(super) depth_layout: wgpu::BindGroupLayout,
    pub(super) source: fn(NearLights) -> String,
    pub(super) shadow_source: &'static str,
}

const CORNER: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm8x4, 2 => Uint8x4];

impl PipelineMaker {
    pub(super) fn show(&self, device: &wgpu::Device, lights: NearLights) -> Shown {
        let shader = shader(device, "terrain", &(self.source)(lights), &self.faults);
        const BLADE: [wgpu::VertexAttribute; 2] =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
        let corners = [each_corner(TERRAIN_VERTEX_BYTES, &CORNER)];
        let blades = [each_instance(BLADE_BYTES, &BLADE)];
        let ground_layout = pipeline_layout(device, "terrain", &[&self.globals, &self.layout]);
        let water_groups = [
            &self.globals,
            &self.layout,
            &self.sky_layout,
            &self.depth_layout,
        ];
        let water_layout = pipeline_layout(device, "water", &water_groups);
        // Drawn after what stands on it, which shows where the two are at one depth.
        let behind = Some(depth(true, wgpu::CompareFunction::Greater));
        let ground = |label, constants| {
            Recipe {
                fragment: Some("ground"),
                constants,
                buffers: &corners,
                primitive: triangles(false),
                depth: behind.clone(),
                multisample: picture_samples(),
                target: target(self.format, None),
                ..Recipe::new(label, &ground_layout, &shader)
            }
            .make(device)
        };
        let grass = Recipe {
            vertex: "grass_vertex",
            fragment: Some("grass"),
            buffers: &blades,
            // A blade is seen from both sides.
            primitive: strip(),
            depth: behind.clone(),
            multisample: picture_samples(),
            target: target(self.format, None),
            ..Recipe::new("grass", &ground_layout, &shader)
        }
        .make(device);
        let water = Recipe {
            vertex: "water_vertex",
            fragment: Some("water"),
            buffers: &corners,
            // Water is seen from below too.
            primitive: triangles(true),
            depth: world_depth(false),
            multisample: picture_samples(),
            target: target(self.format, Some(wgpu::BlendState::ALPHA_BLENDING)),
            ..Recipe::new("water", &water_layout, &shader)
        }
        .make(device);
        Shown {
            ground: ground("terrain", &[]),
            one: ground("terrain of one", &[("ONE", 1.0)]),
            level: ground("level terrain", &[("ONE", 1.0), ("LEVEL", 1.0)]),
            grass,
            water,
        }
    }

    pub(super) fn make(&self, device: &wgpu::Device) -> Pipelines {
        let shadow_shader = shader(device, "terrain shadow", self.shadow_source, &self.faults);
        let corners = [each_corner(TERRAIN_VERTEX_BYTES, &CORNER)];
        let shadow_layout = pipeline_layout(device, "terrain shadow", &[&self.shadow_layout]);
        let shadow = Recipe {
            buffers: &corners,
            // The faces turned to the sun, as for blocks.
            primitive: triangles(false),
            depth: shadow_depth(),
            ..Recipe::new("terrain shadow", &shadow_layout, &shadow_shader)
        }
        .make(device);
        Pipelines {
            shadow,
            fitter: Fitter::new(device, &self.faults),
        }
    }
}
