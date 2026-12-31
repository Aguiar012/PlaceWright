//! The pipelines that draw blocks, and the buffers they read.

use crate::device::faults::{shader, Faults};
use crate::device::make::vertex_buffer;
use crate::device::pipeline::{
    each_corner, each_instance, picture_samples, target, triangles, world_depth, Recipe,
};
use crate::frame::plan::{INSTANCE_FLOATS, VERTEX_FLOATS};
use crate::lighting::near_lights::{ByLights, NearLights};

/// The two pipelines that draw blocks.
pub(crate) struct BlockPipelines {
    /// Draws what hides the things behind it.
    pub(crate) solid: wgpu::RenderPipeline,
    /// Draws over what is there and hides nothing.
    pub(crate) overlay: wgpu::RenderPipeline,
}

/// What the block pipelines are made from.
#[derive(Clone)]
pub(crate) struct BlockMaker {
    pub(crate) layout: wgpu::PipelineLayout,
    /// Its shader, by whether it draws the materials' patterns and what of the light near a point.
    pub(crate) source: fn(bool, NearLights) -> String,
    pub(crate) faults: Faults,
    pub(crate) format: wgpu::TextureFormat,
    /// Whether the shader draws the materials' patterns.
    pub(crate) patterned: bool,
}

impl BlockMaker {
    /// A block pipeline that does or does not write depth.
    fn pipeline(
        &self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        writes_depth: bool,
    ) -> wgpu::RenderPipeline {
        Recipe {
            fragment: Some("fragment"),
            buffers: &block_buffers(),
            primitive: triangles(false),
            depth: world_depth(writes_depth),
            multisample: picture_samples(),
            target: target(self.format, Some(wgpu::BlendState::ALPHA_BLENDING)),
            ..Recipe::new(
                match (self.patterned, writes_depth) {
                    (true, true) => "solid",
                    (true, false) => "overlay",
                    (false, true) => "plain solid",
                    (false, false) => "plain overlay",
                },
                &self.layout,
                shader,
            )
        }
        .make(device)
    }

    fn make(&self, device: &wgpu::Device, lights: NearLights) -> BlockPipelines {
        let label = if self.patterned {
            "block"
        } else {
            "plain block"
        };
        let source = (self.source)(self.patterned, lights);
        let shader = shader(device, label, &source, &self.faults);
        BlockPipelines {
            solid: self.pipeline(device, &shader, true),
            overlay: self.pipeline(device, &shader, false),
        }
    }
}

/// A pair of block pipelines, made later.
pub(crate) struct Blocks {
    pub(crate) made: ByLights<BlockPipelines>,
    /// Whether frames need them: the plain ones always, the patterned ones once a
    /// frame has held a block to draw with a pattern.
    pub(crate) wanted: bool,
}

impl Blocks {
    /// Readies the pipelines to be made from `maker`.
    pub(crate) fn new(device: &wgpu::Device, maker: BlockMaker) -> Self {
        let device = device.clone();
        let wanted = !maker.patterned;
        Blocks {
            wanted,
            made: ByLights::new(|lights| {
                let (maker, device) = (maker.clone(), device.clone());
                Box::new(move || maker.make(&device, lights))
            }),
        }
    }
}

/// The block mesh's vertex buffers: the corners, then each instance.
pub(crate) fn block_buffers() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    const CORNER: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
    const INSTANCE: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
        6 => Float32x4, 7 => Float32x4, 8 => Float32x4, 9 => Float32x4,
        10 => Float32x4
    ];
    [
        each_corner(VERTEX_FLOATS * 4, &CORNER),
        each_instance(INSTANCE_FLOATS * 4, &INSTANCE),
    ]
}

pub(crate) fn instance_buffer(device: &wgpu::Device, room: usize) -> wgpu::Buffer {
    vertex_buffer(device, "instances", (room * INSTANCE_FLOATS * 4) as u64)
}
