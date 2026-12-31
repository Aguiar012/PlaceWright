//! The shaders' sources, each put together from the files beside the code it belongs
//! to.

use crate::highlight::ON_TOP;
use crate::lighting::near_lights::NearLights;
use crate::lighting::{local_lights, shadow};
use crate::models::model_plan;

/// How many studs towards the light a caster must stand before it shades a point
/// fully. Nearer casters shade less, which is why a small part resting on a face
/// hardly shades the face beside it. Fitted to Studio.
const SHADOW_GAP: f32 = 2.5;

/// Put first in a shader that takes derivatives where WGSL's uniformity analysis
/// cannot prove every pixel of a quad takes the same branch. Naga does not run that
/// analysis and a browser's WebGPU does, so without it the shader compiles natively
/// and is refused in the browser. The derivatives are taken where the quad's pixels
/// do agree, as they always have been natively.
pub(crate) const UNIFORMITY_OFF: &str = "diagnostic(off, derivative_uniformity);";

/// What the shaders that draw to the picture share: the globals, with how sRGB is turned
/// to light and back, and the sky's images.
const SHARED_SOURCE: [&str; 2] = [
    concat!(
        include_str!("../frame/srgb.wgsl"),
        "\n",
        include_str!("../frame/globals.wgsl")
    ),
    include_str!("../sky/sky_images.wgsl"),
];

/// The shader that draws blocks, with what it shares put first; with the materials'
/// patterns or without them, and with what of the light near a point.
pub(super) fn block_source(patterned: bool, lights: NearLights) -> String {
    let own = [
        include_str!("../parts/block_place.wgsl"),
        include_str!("../parts/block.wgsl"),
    ];
    shaded_source(patterned, lights) + &own.join("\n")
}

/// What the shaders of blocks and of custom meshes share.
fn shaded_source(patterned: bool, lights: NearLights) -> String {
    let told = format!(
        "{}\nconst PATTERNED: bool = {patterned};",
        light_constants(lights)
    );
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        SHARED_SOURCE[1],
        &told,
        &crate::parts::material::shader_constants(),
        include_str!("../parts/material.wgsl"),
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../lighting/shade.wgsl"),
        "",
    ]
    .join("\n")
}

/// The shader that draws custom meshes, with what it shares put first; with the
/// materials' patterns or without them, with what of the light near a point, and where the
/// device `bends` meshes with that.
pub(super) fn model_source(patterned: bool, bends: bool, lights: NearLights) -> String {
    let mut source = shaded_source(patterned, lights);
    source.push_str(&model_plan::shader_constants());
    source.push_str(&bend_source(bends, PICTURE_BEND));
    source.push_str(include_str!("../models/model_place.wgsl"));
    source.push('\n');
    source.push_str(include_str!("../models/model.wgsl"));
    source
}

/// Which bind group bends meshes: in the passes that draw the picture and the marks of
/// highlights, and in those that draw shadow maps.
pub(crate) const PICTURE_BEND: u32 = 3;
pub(crate) const SHADOW_BEND: u32 = 2;

/// What bends a custom mesh, from the bind group `at`, or what stands in its place.
fn bend_source(bends: bool, at: u32) -> String {
    if bends {
        include_str!("../models/bend.wgsl").replace("@group(BEND)", &format!("@group({at})"))
    } else {
        include_str!("../models/no_bend.wgsl").to_owned()
    }
}

/// The shader that draws terrain's ground and water, with what it shares put first and what
/// of the light near a point.
pub(super) fn terrain_source(lights: NearLights) -> String {
    let told = format!(
        "{}\nconst GRASS_THINS: f32 = {:?};\nconst BLADE_STUDS: f32 = {:?};",
        light_constants(lights),
        crate::terrain::grass::GRASS_THINS,
        crate::terrain::grass::BLADE_STUDS
    );
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        SHARED_SOURCE[1],
        &told,
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../terrain/terrain.wgsl"),
        include_str!("../terrain/grass.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws particles, beams and trails, with what it shares put first.
pub(super) fn effect_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
        include_str!("../effects/effects.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws adornments, with what it shares put first.
pub(super) fn adorn_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        include_str!("../adorn/adorn.wgsl"),
    ]
    .join("\n")
}

/// The shader that changes the finished picture, whole.
pub(super) fn post_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        include_str!("../post/cover.wgsl"),
        include_str!("../post/post.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws the clouds, whole.
pub(super) fn clouds_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        include_str!("../sky/cover.wgsl"),
        include_str!("../sky/clouds.wgsl"),
    ]
    .join("\n")
}

/// How far towards the light a shadow map sees beyond the view, which `lit.wgsl` needs
/// to turn studs into a map's depths, and with what of the light near a point the shader is
/// built.
fn light_constants(lights: NearLights) -> String {
    format!(
        "{}const SHADOW_BEHIND: f32 = {:?};\nconst SHADOW_GAP: f32 = {:?};",
        lights.constants(),
        shadow::BEHIND,
        SHADOW_GAP
    )
}

/// The shader that draws the sky, with what it shares put first.
pub(super) fn sky_source() -> String {
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        SHARED_SOURCE[1],
        include_str!("../sky/cover.wgsl"),
        include_str!("../sky/sky.wgsl"),
    ]
    .join("\n")
}

/// The shader that draws a shadow map.
pub(crate) const SHADOW_SOURCE: &str = concat!(
    include_str!("../parts/block_place.wgsl"),
    "\n",
    include_str!("../lighting/shadow.wgsl")
);
/// The shader that draws the terrain's ground into a shadow map.
pub(super) const TERRAIN_SHADOW_SOURCE: &str = include_str!("../terrain/terrain_shadow.wgsl");
/// The shader that draws custom meshes into a shadow map.
pub(super) fn model_shadow_source(bends: bool) -> String {
    [
        &bend_source(bends, SHADOW_BEND),
        include_str!("../models/model_place.wgsl"),
        include_str!("../models/model_shadow.wgsl"),
    ]
    .join("\n")
}
pub(super) const POINTER_SOURCE: &str = concat!(
    include_str!("../frame/srgb.wgsl"),
    "\n",
    include_str!("../gui/pointer.wgsl")
);
/// The shader that draws the overlay.
pub(crate) const OVERLAY_SOURCE: &str = concat!(
    include_str!("../frame/srgb.wgsl"),
    "\n",
    include_str!("../gui/overlay.wgsl")
);
/// The shader that draws interfaces.
pub(crate) const GUI_SOURCE: &str = concat!(
    include_str!("../frame/srgb.wgsl"),
    "\n",
    include_str!("../gui/gui.wgsl")
);
/// The shader that draws interfaces in the world, with what it shares put first. The
/// interface's own bind groups are 0 to 2, so what every shader is told is in 3.
pub(crate) fn gui_world_source() -> String {
    let shared = [
        SHARED_SOURCE[0],
        &light_constants(NearLights::ALL),
        include_str!("../lighting/lit.wgsl"),
        &local_lights::source(),
    ]
    .join("\n");
    [
        UNIFORMITY_OFF,
        &shared.replace("@group(0)", "@group(3)"),
        include_str!("../gui/gui.wgsl"),
        include_str!("../gui/gui_world.wgsl"),
    ]
    .join("\n")
}

/// The shader that numbers what highlights mark.
pub(crate) fn mark_source(bends: bool) -> String {
    let told = format!("const ON_TOP: u32 = {ON_TOP}u;");
    [
        UNIFORMITY_OFF,
        SHARED_SOURCE[0],
        &told,
        &model_plan::shader_constants(),
        &bend_source(bends, PICTURE_BEND),
        include_str!("../parts/block_place.wgsl"),
        include_str!("../models/model_place.wgsl"),
        include_str!("../highlight/highlight_mark.wgsl"),
    ]
    .join("\n")
}
/// The shader that lays the highlights over the picture.
pub(crate) const HIGHLIGHT_SOURCE: &str = include_str!("../highlight/highlight.wgsl");

pub(super) const STRETCH_SOURCE: &str = concat!(
    include_str!("../post/cover.wgsl"),
    "\n",
    include_str!("../post/stretch.wgsl")
);
/// The shader that draws an image at the size of a layer of terrain's images.
pub(crate) const FITTED_SOURCE: &str = concat!(
    include_str!("../frame/srgb.wgsl"),
    "\n",
    include_str!("../post/cover.wgsl"),
    "\n",
    include_str!("../terrain/fitted.wgsl")
);
pub(super) const VIGNETTE_SOURCE: &str = include_str!("../post/vignette.wgsl");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::globals::GLOBALS_FLOATS;
    use crate::terrain::group::TERRAIN_FLOATS;
    use wgpu::naga;

    /// Reads a shader and checks it as the device would, without a device.
    fn check(name: &str, source: &str) -> naga::Module {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            // The marks of highlights are written sample by sample.
            naga::valid::Capabilities::MULTISAMPLED_SHADING,
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{name}: {}", error.emit_to_string(source)));
        module
    }

    #[test]
    fn every_shader_is_valid() {
        for lights in NearLights::EACH {
            check("block", &block_source(true, lights));
            check("plain block", &block_source(false, lights));
            check("terrain", &terrain_source(lights));
            for bends in [true, false] {
                check("model", &model_source(true, bends, lights));
                check("plain model", &model_source(false, bends, lights));
            }
        }
        for bends in [true, false] {
            check("model shadow", &model_shadow_source(bends));
            check("highlight mark", &mark_source(bends));
        }
        check("sky", &sky_source());
        check("shadow", SHADOW_SOURCE);
        check("terrain shadow", TERRAIN_SHADOW_SOURCE);
        check("pointer", POINTER_SOURCE);
        check("stretch", STRETCH_SOURCE);
        check("fitted", FITTED_SOURCE);
        check("vignette", VIGNETTE_SOURCE);
        check("effects", &effect_source());
        check("adornments", &adorn_source());
        check("post", &post_source());
        check("clouds", &clouds_source());
        check("overlay", OVERLAY_SOURCE);
        check("gui", GUI_SOURCE);
        check("gui in the world", &gui_world_source());
        check("highlight", HIGHLIGHT_SOURCE);
    }

    #[test]
    fn the_globals_are_as_long_as_the_shaders_expect() {
        let module = check("block", &block_source(true, NearLights::ALL));
        check("plain block", &block_source(false, NearLights::ALL));
        let (_, globals) = module
            .global_variables
            .iter()
            .find(|(_, variable)| variable.name.as_deref() == Some("globals"))
            .unwrap();
        let size = module.types[globals.ty].inner.size(module.to_ctx());
        assert_eq!(size as usize, GLOBALS_FLOATS * 4);
    }

    #[test]
    fn the_block_shader_is_told_as_much_of_the_materials_as_it_expects() {
        let module = check("block", &block_source(true, NearLights::ALL));
        let (_, materials) = module
            .global_variables
            .iter()
            .find(|(_, variable)| variable.name.as_deref() == Some("materials"))
            .unwrap();
        let size = module.types[materials.ty].inner.size(module.to_ctx());
        assert_eq!(size as usize, crate::parts::material::told().len() * 4);
    }

    #[test]
    fn the_terrain_shader_is_told_as_much_as_it_expects() {
        let module = check("terrain", &terrain_source(NearLights::ALL));
        let size = |name: &str| {
            let (_, variable) = module
                .global_variables
                .iter()
                .find(|(_, variable)| variable.name.as_deref() == Some(name))
                .unwrap();
            module.types[variable.ty].inner.size(module.to_ctx()) as usize
        };
        assert_eq!(size("globals"), GLOBALS_FLOATS * 4);
        assert_eq!(size("terrain"), TERRAIN_FLOATS * 4);
    }
}
