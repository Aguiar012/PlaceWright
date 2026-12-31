// The depth of each custom mesh as the sun sees it: one shadow map.
//
// `bend.wgsl` and `model_place.wgsl` are put before this file.

@group(0) @binding(0) var<uniform> to_map: mat4x4<f32>;
@group(1) @binding(0) var color_map: texture_2d<f32>;
@group(1) @binding(4) var map_sampler: sampler;

struct ShadowIn {
    @location(0) position: vec3<f32>,
    // As `model.wgsl` has them.
    @location(5) axis_x: vec4<f32>,
    @location(6) axis_y: vec4<f32>,
    @location(7) axis_z: vec4<f32>,
    @location(8) place: vec4<f32>,
    @location(14) more: vec4<f32>,
}

struct ShadowOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

fn placed(in: ShadowIn, corner: u32) -> vec4<f32> {
    let none = vec3<f32>(0.0);
    let at = bent(in.position, none, none, corner, in.more.y).position;
    return to_map * vec4<f32>(model_world(at, in.axis_x, in.axis_y, in.axis_z, in.place), 1.0);
}

@vertex
fn vertex(in: ShadowIn, @location(1) uv: vec2<f32>, @builtin(vertex_index) corner: u32) -> ShadowOut {
    return ShadowOut(placed(in, corner), uv);
}

// What is solid all over, of which nothing but the place is read.
@vertex
fn vertex_solid(in: ShadowIn, @builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    return placed(in, corner);
}

// Leaves out what the colour image cuts out.
@fragment
fn cut(in: ShadowOut) {
    if textureSample(color_map, map_sampler, in.uv).a < 0.5 {
        discard;
    }
}
