//! The renderer interface, and the renderer behind it built on `wgpu`.
//!
//! The rest of the engine draws through [`Renderer`] and never sees `wgpu`. A frame is
//! described by a [`Frame`]: plain data, filled in by whoever owns the scene. The
//! renderer knows nothing of instances or properties.
//!
//! Space is right-handed with Y up, in studs. A camera looks along its own -Z.
//!
//! This crate is client-safe: it does not open windows, read files or keep time. The
//! host makes the window or canvas and hands it over as a surface target.

mod adorn;
mod device;
mod effects;
mod frame;
mod gui;
mod highlight;
mod image;
mod kept;
mod lighting;
mod live;
pub mod math;
mod models;
mod parts;
mod post;
pub mod sky;
mod terrain;

pub use frame::quality;
pub use lighting::shadow;

pub use adorn::{Adorn, AdornCorner, AdornDepth};
pub use device::graphics::{Attached, Gpu, Graphics, Instance, Present, WindowSurface};
pub use device::later::{Job, Runner};
#[cfg(not(target_arch = "wasm32"))]
pub use device::threaded::Threaded;
pub use device::wgpu_renderer::WgpuRenderer;
pub use effects::{
    EffectBatch, EffectKind, Effects, LightShape, LocalLight, Ribbon, RibbonEnd, Sprite,
};
pub use frame::automatic::{Automatic, FrameTimes};
pub use frame::done_watch::Clock;
pub use frame::plan::uv_rows;
pub use frame::quality::{Detail, Level, Quality};
pub use frame::{
    AlphaMode, Atmosphere, Block, Blocks, Camera, Color, Face, Fidelity, Finish, Fit, Fog, Frame,
    Highlight, Lay, Lighting, Maps, Material, Model, Placing, PlainLight, Pointer, Shade, Shape,
    Skin, Sky, Surface, Tail, Tiling, Transform, Viewport, Vignette,
};
pub use gui::overlay::{Overlay, OverlayMesh, OverlayVertex};
pub use gui::{
    GuiCast, GuiGradient, GuiGradientShape, GuiGradientTile, GuiGroup, GuiJoin, GuiLayer, GuiPaint,
    GuiPlace, GuiQuad, GuiShadow, GuiShape, GuiShapes,
};
pub use highlight::MOST_HIGHLIGHTS;
pub use image::Image;
pub use kept::{
    family_of, is_texture, BlockKind, BlockTexture, Chooser, Encoder, Families, Family, Packing,
    Texture, SMALLER_OVER,
};
pub use live::{LiveImage, Patch};
pub use models::model::ModelMesh;
pub use models::model_map::{MapKind, ModelMap};
pub use parts::mesh::shape_mesh;
pub use post::{Bloom, Clouds, Focus, Post, SunRays, NO_GRADE};
pub use terrain::grass::Grass;
pub use terrain::{
    Terrain, TerrainChunk, TerrainImage, TerrainMaterial, TerrainMesh, TerrainTiling,
    TerrainTriangles, Water, DEFAULT_MATERIALS, DEFAULT_TERRAIN_COLORS, DEFAULT_TILE_STUDS,
    TERRAIN_MATERIALS,
};

/// Why a renderer could not be made, or could not do what was asked.
#[derive(Debug)]
pub enum RenderError {
    /// The window or canvas could not be drawn to.
    Surface(String),
    /// No graphics adapter fits the surface.
    NoAdapter(String),
    /// The adapter would not give a device.
    Device(String),
    /// The picture could not be read back.
    Capture(String),
    /// The device could not draw the picture, as when a shader does not compile.
    Graphics(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Surface(why) => write!(f, "cannot draw to the window: {why}"),
            RenderError::NoAdapter(why) => write!(f, "no graphics adapter: {why}"),
            RenderError::Device(why) => write!(f, "cannot open the graphics device: {why}"),
            RenderError::Capture(why) => write!(f, "cannot read the picture back: {why}"),
            RenderError::Graphics(why) => write!(f, "cannot draw the picture: {why}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// How many pieces of what a frame needs are still to be readied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// The pipelines and the models: without them the picture is not as it should look.
    pub pipelines: usize,
    /// Chunks of the terrain and of its grass, which are missing from the picture.
    pub ground: usize,
}

impl Left {
    /// Before a renderer has said.
    pub const UNKNOWN: Left = Left {
        pipelines: 1,
        ground: 0,
    };

    pub fn total(self) -> usize {
        self.pipelines + self.ground
    }
}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presented {
    /// The frame is on screen.
    Yes,
    /// The surface was not ready (resized, hidden or lost) and has been set up again.
    /// Nothing was shown; draw the next frame as usual.
    Skipped,
}

/// What each part of a frame cost the device, in milliseconds, in the order drawn.
pub type PassTimes = Vec<(&'static str, f64)>;

/// What a frame took on the thread its renderer draws on, where that is not the host's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beside {
    /// What it was at work on, and how many seconds over each.
    pub work: Vec<(&'static str, f64)>,
    /// How many it waited for the display.
    pub waited: f64,
}

/// A renderer. One implementation exists, [`WgpuRenderer`]; the interface is what
/// leaves room for others.
pub trait Renderer {
    /// The picture is now this many pixels. A zero size is ignored.
    fn resize(&mut self, width: u32, height: u32);

    /// Gives the renderer the image that surfaces name as `name`, replacing any image
    /// already held under that name. A surface naming an image never given is not drawn.
    fn set_image(&mut self, name: &str, image: &Image);

    /// Which [blocks](Texture) the device takes images in. One in no such blocks is given as
    /// pixels.
    fn takes_blocks(&self) -> Families {
        Families::default()
    }

    /// Gives the renderer an image in blocks, as [`set_image`](Self::set_image) does one in
    /// pixels. Only one that [takes them](Self::takes_blocks) is given any.
    fn set_block_image(&mut self, name: &str, image: BlockTexture) {
        let _ = (name, image);
    }

    /// Gives the renderer the custom mesh that [models](Model) name as `name`, or says
    /// with `None` that it cannot be had. A renderer that draws none ignores it.
    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        let _ = (name, mesh);
    }

    /// Gives the renderer the image that the [skins](Skin) of models name as `name` and
    /// hold as `kind`, or says with `None` that it cannot be had. A renderer that draws
    /// no models ignores it.
    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        let _ = (name, kind, map);
    }

    /// Gives the renderer pixels of an image that changes, which `live` made the patches
    /// of: a surface names it as `name`, or a mesh's skin if `live` is of a kind. The
    /// first patches are of the whole image. A renderer that draws no such image ignores
    /// it.
    fn patch_image(&mut self, name: &str, live: &LiveImage, patches: &[Patch]) {
        let _ = (name, live, patches);
    }

    /// Lets go of every image and mesh held under `name`. What names it is then not
    /// drawn, as before it was given.
    fn forget(&mut self, name: &str) {
        let _ = name;
    }

    /// Waits until there is a picture to draw the next frame to, which is where a frame waits
    /// for the display, and keeps it for [`render`](Self::render), which then does not wait.
    /// A host that calls it before it takes a frame's input shows that input a frame sooner,
    /// and can tell the wait from the work. Without the call `render` waits itself. Says
    /// whether there is one.
    fn acquire(&mut self) -> bool {
        true
    }

    /// How long the display shows each picture, in seconds, or `None` where no frame waits for
    /// one. A renderer that draws beside the host goes by it to say when a frame is best
    /// [begun](Self::acquire).
    fn set_display(&mut self, period: Option<f64>) {
        let _ = period;
    }

    /// Draws a frame and shows it.
    fn render(&mut self, frame: &Frame) -> Presented;

    /// As [`render`](Self::render), of a frame the host needs no more.
    fn show(&mut self, frame: Frame) -> Presented {
        self.render(&frame)
    }

    /// Whether another image or mesh is taken now without the host waiting for it.
    fn has_room(&self) -> bool {
        true
    }

    /// From now on a renderer that draws beside the host readies there what
    /// [`prepare`](Self::prepare) is asked to, for at most `seconds` a frame, and answers with
    /// how much waited after the frame before; or with `None`, answers as any other.
    fn ready_beside(&mut self, seconds: Option<f64>) {
        let _ = seconds;
    }

    /// What the last frame drawn took on a thread of the renderer's own, told once. `None`
    /// where it draws on the host's.
    fn beside(&mut self) -> Option<Beside> {
        None
    }

    /// Why it has stopped for good, if it has: it draws nothing any more, a fault screen
    /// neither. A host may let it go and draw with another, which holds nothing of what this
    /// one was given.
    fn stopped(&self) -> Option<String> {
        None
    }

    /// Loses the device on purpose, as a driver that resets does, to try what the host makes of
    /// it: in the words of the device, or if `panics`, with a panic, as `wgpu` has it where it
    /// is the first to find the device gone.
    fn lose(&mut self, panics: bool) {
        let _ = panics;
    }

    /// Readies what drawing `frame` needs, for as long as `more` says so, asked
    /// before each piece: its pipelines, its terrain's chunks on the device and the
    /// grass near the camera. Returns what still waits. A host spreads this
    /// over its frames under a budget of its own clock.
    ///
    /// From the first call the readying is the host's: [`render`](Self::render)
    /// draws only what is ready, and a frame that leaves something out is not
    /// [whole](crate::WgpuRenderer::whole). A host that never calls it has each
    /// render ready everything its frame needs first.
    ///
    /// An error is a fault the picture cannot be drawn past, such as a shader that
    /// does not compile: the host ends the game with it. That the drawing has
    /// [stopped](Self::stopped) is none: then all is left to ready.
    fn prepare(
        &mut self,
        frame: &Frame,
        more: &mut dyn FnMut() -> bool,
    ) -> Result<Left, RenderError> {
        let _ = (frame, more);
        Ok(Left::default())
    }

    /// Draws frames with this much detail from now on; until told, with all there is.
    /// Nothing is compiled for it, and the grass a change asks for is grown under
    /// [`prepare`](Self::prepare)'s budget. The terrain's own detail is the scene's to
    /// set.
    fn set_detail(&mut self, detail: Detail) {
        let _ = detail;
    }

    /// How long the device took over the last frame it has told of, in seconds,
    /// without waiting for it: a frame or more ago. Frames are measured from the first
    /// call. `None` until one has been, and for ever where the device cannot measure.
    fn device_time(&mut self) -> Option<f64> {
        None
    }

    /// How long the device took over the passes of each name in a frame, in seconds, on
    /// average since this was last asked, in the order they are first drawn.
    /// Passes are measured from the first call on. A device that draws in tiles works at
    /// more than one at once, so they may come to more than the [whole](Self::device_time).
    fn passes_took(&mut self) -> Vec<(&'static str, f64)> {
        Vec::new()
    }

    /// Within how long the device was done with the last frame known to be done, in seconds: the
    /// most it can have taken, where it does not tell its own
    /// [time](Self::device_time). `None` where nobody watches.
    fn done_within(&mut self) -> Option<f64> {
        None
    }

    /// How many frames were handed to the device that it is not done with, by how long it
    /// [takes](Self::device_time) where it tells, else that it is not known to be done with. 0
    /// where nobody watches.
    fn not_done(&mut self) -> usize {
        0
    }

    /// Waits until the device has done all the drawing handed to it, so a host can
    /// measure what a frame costs the device. A renderer that cannot wait returns at
    /// once.
    fn finish(&mut self) {}

    /// What each part cost the device, in milliseconds, in the order drawn, of each frame it
    /// has told of since the last call, without waiting; for a host that measures. Empty
    /// unless the device was asked for with [`Graphics::request_timed`] and offers
    /// what that needs.
    fn pass_times(&mut self) -> Vec<PassTimes> {
        Vec::new()
    }

    /// Draws a frame off screen, at the size of the picture, and returns its pixels.
    /// Nothing is shown. A renderer that cannot wait for the pixels returns an error.
    fn capture(&mut self, frame: &Frame) -> Result<Image, RenderError>;

    /// The adapter and backend in use, for logs.
    fn description(&self) -> String;

    /// Gives the renderer a patch of the glyph atlas that a frame's interfaces read:
    /// `width` by `height` bytes, rows from the top, each how much of its texel a glyph
    /// covers. The atlas is `size` texels and the patch's top left is `at`; a patch
    /// that does not fit is left out. The atlas is made, empty, when `size` is first
    /// given or changes, so it must then be given anew. A renderer that draws no
    /// interface ignores it.
    fn set_gui_glyphs(
        &mut self,
        size: [u32; 2],
        at: [u32; 2],
        width: u32,
        height: u32,
        coverage: &[u8],
    ) {
        let _ = (size, at, width, height, coverage);
    }

    /// Gives the renderer overlay image `id`, whose colour is sRGB with alpha
    /// premultiplied: the whole image, replacing any held under that id, or with `at`,
    /// a patch of the one held, whose top left is there. A renderer that draws no
    /// overlay ignores it.
    fn set_overlay_image(&mut self, id: u64, at: Option<[u32; 2]>, image: &Image) {
        let _ = (id, at, image);
    }

    /// Draws `overlay` over every frame from now on, the pointer included, until it is
    /// replaced. A renderer that draws no overlay ignores it.
    fn set_overlay(&mut self, overlay: Overlay) {
        let _ = overlay;
    }
}
