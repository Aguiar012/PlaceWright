//! Draws custom meshes: each mesh and each image of one is on the device once, however
//! many parts show it, and parts that show the same mesh under the same images are
//! drawn together.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use rustc_hash::{FxHashMap as HashMap, FxHasher};

use crate::device::faults::{shader, Faults};
use crate::device::images::{fits_live, live_texture, write_patches};
use crate::device::later::{Away, Later};
use crate::device::make::{group_layout, image_entry, pipeline_layout, sampler_entry};
use crate::device::shaders::{PICTURE_BEND, SHADOW_BEND};
use crate::lighting::near_lights::{ByLights, NearLights};
use crate::lighting::shadow::Those;
use crate::math::{Mat4, Sides};
use crate::models::bend::Bones;
use crate::models::held::{hold_map, hold_mesh, HeldMesh};
use crate::models::layout::{Draw, Key, Laid, Layout};
use crate::models::model_pipelines::{shadow_pipelines, Drawing, Maker, Pass, Variant};
use crate::parts::material::has_pattern;
use crate::{
    AlphaMode, Block, Blocks, LiveImage, MapKind, Material, Model, ModelMap, ModelMesh, Patch, Skin,
};

/// What becomes of a block in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stand {
    /// It is drawn as its own shape.
    Block,
    /// Its mesh is drawn in its place.
    Model,
    /// So is it, and it is seen through: it is drawn in its turn among all that is.
    Clear,
    /// Nothing is drawn until its mesh has come.
    Waits,
    /// It cannot be seen, and nor can anything on it.
    Unseen,
}

/// Which of a variant's pipelines.
#[derive(Clone, Copy)]
enum Which {
    Lit,
    Depth,
    Left,
}

/// How many corners out of view cost less to draw than one more call to the device.
const SPARE_CORNERS: usize = 6000;

/// The images bound for one look, by name; `None` where there is none to show.
pub(super) type Look = [Option<(Arc<str>, MapKind)>; 5];

type Source = fn(bool, bool, NearLights) -> String;

/// What the painter is made from.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    /// The layout of the globals, bound at 0, and of the sky, at 2.
    pub globals: &'a wgpu::BindGroupLayout,
    pub sky: &'a wgpu::BindGroupLayout,
    pub shadow: &'a wgpu::BindGroupLayout,
    pub sampler: &'a wgpu::Sampler,
    /// The shader, by whether it draws the materials' patterns, whether the device bends meshes
    /// and what of the light near a point it is built with.
    pub source: Source,
    pub shadow_source: String,
    /// Whether the device bends meshes; else they are bent on the processor.
    pub bends: bool,
    pub faults: &'a Faults,
}

pub(crate) struct ModelPainter {
    maker: Maker,
    source: Source,
    /// The shaders, without the materials' patterns and with them, by the lights' number, each
    /// made once for every pipeline of it.
    modules: [[Arc<OnceLock<wgpu::ShaderModule>>; 4]; 2],
    /// What of the light near a point the picture being drawn has.
    pub(crate) lights: NearLights,
    faults: Faults,
    /// Each made once a frame first wants it.
    pipelines: HashMap<Variant, ByLights<Drawing>>,
    /// The four pipelines that cast shadows: `[cut][double sided]`.
    shadow: Later<[[wgpu::RenderPipeline; 2]; 2]>,
    pub(super) map_layout: wgpu::BindGroupLayout,
    pub(super) sampler: wgpu::Sampler,
    /// What stands for an image there is none of: white, a level normal, and white.
    pub(super) blanks: [wgpu::TextureView; 3],
    pub(super) meshes: HashMap<Arc<str>, Option<HeldMesh>>,
    /// Where the mesh of each number is held.
    pub(super) numbered: HashMap<u32, Numbered>,
    /// What bends meshes on the device, where it can.
    pub(super) bones: Option<Bones>,
    /// What the last frame's bones were told as, kept for its room.
    pub(super) told: Vec<f32>,
    /// Meshes bent on the processor, by their mesh and a key of the pose, with the frame last drawn in.
    pub(super) bent: HashMap<(u32, u64), (HeldMesh, u64)>,
    pub(super) maps: HashMap<(Arc<str>, MapKind), Option<wgpu::TextureView>>,
    pub(super) looks: HashMap<Look, u32>,
    pub(super) groups: Vec<wgpu::BindGroup>,
    /// The numbers of the groups that are no look's any more.
    pub(super) free_groups: Vec<u32>,
    /// What is laid out of the picture being drawn: of the viewport `of`, or of the world.
    pub(super) layout: Layout,
    of: Option<Arc<str>>,
    /// What is laid out of the others.
    others: HashMap<Option<Arc<str>>, Layout>,
    /// Room to lay a block out in.
    pub(super) scratch: Vec<Laid>,
    /// Keys of the shadows cast round lights, by where they are and how far they reach, each
    /// after how many changes of the shadows it was made at.
    pub(super) round: HashMap<[u32; 4], (u64, u64)>,
    /// How many corners each level of each mesh has, by the mesh's number.
    pub(super) corners: HashMap<(u32, usize), usize>,
    pub(super) next_mesh: u32,
    pub(super) frame: u64,
}

/// Where a mesh on the device is held.
pub(super) enum Numbered {
    /// As it was made, by its name.
    Made(Arc<str>),
    /// Bent on the processor, by the mesh and a key of the pose.
    Bent((u32, u64)),
}

/// The images of a block's mesh, each with what it is held as.
pub(super) fn wanted<'a>(model: &'a Model, block: &Block) -> [Option<(&'a Arc<str>, MapKind)>; 5] {
    model
        .skin
        .as_ref()
        .map_or([None; 5], |skin| skin.maps(block.transparency))
}

/// Whether what is behind a block shows through it.
fn seen_through(block: &Block) -> bool {
    block.transparency > 0.0 || block.material == Material::ForceField
}

/// Whether a mesh shows its block's material's pattern: where no image is over it.
pub(super) fn shows_pattern(model: &Model, block: &Block) -> bool {
    model.skin.is_none() && has_pattern(block.material)
}

impl ModelPainter {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, setup: Setup<'_>) -> ModelPainter {
        let entries = [
            image_entry(0),
            image_entry(1),
            image_entry(2),
            image_entry(3),
            sampler_entry(4),
            image_entry(5),
        ];
        let map_layout = group_layout(device, "model images", &entries);
        let bones = setup.bends.then(|| Bones::new(device));
        let bend = bones.as_ref().map(|bones| &bones.layout);
        let layout = |label, groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<_> = groups.iter().copied().chain(bend).collect();
            pipeline_layout(device, label, &groups)
        };
        let shadow = {
            let layout = layout("model shadow", &[setup.shadow, &map_layout]);
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let source = setup.shadow_source;
            Later::new(Box::new(move || {
                shadow_pipelines(&device, &layout, &source, &faults)
            }))
        };
        let blank = |kind, pixel: &[u8]| {
            let map = ModelMap {
                kind,
                blocks: None,
                levels: vec![(1, 1, pixel.to_vec())],
            };
            hold_map(device, queue, &map)
        };
        ModelPainter {
            maker: Maker {
                format: setup.format,
                layout: layout("model", &[setup.globals, &map_layout, setup.sky]),
            },
            source: setup.source,
            modules: Default::default(),
            lights: NearLights::NONE,
            faults: std::sync::Arc::clone(setup.faults),
            pipelines: HashMap::default(),
            shadow,
            map_layout,
            bones,
            told: Vec::new(),
            sampler: setup.sampler.clone(),
            blanks: [
                blank(MapKind::Color, &[255; 4]),
                blank(MapKind::Normal, &[128; 2]),
                blank(MapKind::Grey, &[255]),
            ],
            meshes: HashMap::default(),
            numbered: HashMap::default(),
            bent: HashMap::default(),
            maps: HashMap::default(),
            looks: HashMap::default(),
            groups: Vec::new(),
            free_groups: Vec::new(),
            layout: Layout::default(),
            of: None,
            others: HashMap::default(),
            scratch: Vec::new(),
            round: Default::default(),
            corners: HashMap::default(),
            next_mesh: 0,
            frame: 0,
        }
    }

    pub fn set_mesh(&mut self, device: &wgpu::Device, name: &str, mesh: Option<ModelMesh>) {
        self.next_mesh += 1;
        let held =
            mesh.and_then(|mesh| hold_mesh(device, self.next_mesh, mesh, self.bones.is_some()));
        if let Some(Some(old)) = self.meshes.get(name) {
            let old = old.id;
            self.corners.retain(|(id, _), _| *id != old);
            self.numbered.remove(&old);
        }
        for (level, corners) in held.iter().flat_map(|held| held.levels.iter().enumerate()) {
            let count = corners.len();
            self.corners.insert((self.next_mesh, level), count);
        }
        let name: Arc<str> = name.into();
        if held.is_some() {
            let made = Numbered::Made(Arc::clone(&name));
            self.numbered.insert(self.next_mesh, made);
        }
        self.meshes.insert(Arc::clone(&name), held);
        self.touch(&name);
    }

    /// Turns to a viewport of this name, or to the world: what is asked after it is of
    /// that one's blocks.
    pub fn turn_to(&mut self, view: Option<&Arc<str>>) {
        if self.of.as_ref() == view {
            return;
        }
        let next = self.others.remove(&view.cloned()).unwrap_or_default();
        let last = std::mem::replace(&mut self.layout, next);
        let of = std::mem::replace(&mut self.of, view.cloned());
        self.others.insert(of, last);
    }

    /// Lets go of what was laid out of a viewport that is no more.
    pub fn forget_view(&mut self, view: &Arc<str>) {
        self.turn_to(None);
        self.others.remove(&Some(Arc::clone(view)));
    }

    /// Has what is drawn by a mesh or an image looked at again.
    fn touch(&mut self, name: &str) {
        for layout in std::iter::once(&mut self.layout).chain(self.others.values_mut()) {
            layout.touch(name);
        }
    }

    /// Lets go of what is bound with an image, or was bound without it.
    fn unbind(&mut self, name: &str) {
        let free = &mut self.free_groups;
        self.looks.retain(|look, number| {
            let kept = !look.iter().flatten().any(|(of, _)| **of == *name);
            if !kept {
                free.push(*number);
            }
            kept
        });
        self.touch(name);
    }

    pub fn set_map(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        kind: MapKind,
        map: Option<ModelMap>,
    ) {
        let held = map.map(|map| hold_map(device, queue, &map));
        self.maps.insert((name.into(), kind), held);
        self.unbind(name);
    }

    /// Changes pixels of an image that changes, making room for it first if need be.
    pub fn patch_map(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        live: &LiveImage,
        patches: &[Patch],
    ) {
        let Some(kind) = live.kind() else {
            return;
        };
        let key = (Arc::from(name), kind);
        let held = self.maps.get(&key).and_then(Option::as_ref);
        if let Some(view) = held.filter(|view| fits_live(view.texture(), live)) {
            return write_patches(queue, view.texture(), patches);
        }
        let texture = live_texture(device, live);
        write_patches(queue, &texture, patches);
        let view = texture.create_view(&Default::default());
        self.maps.insert(key, Some(view));
        self.unbind(name);
    }

    /// Lets go of the mesh and the images of a name.
    pub fn forget(&mut self, name: &str) {
        if let Some(Some(old)) = self.meshes.remove(name) {
            self.corners.retain(|(id, _), _| *id != old.id);
            self.numbered.remove(&old.id);
        }
        let before = self.maps.len();
        self.maps.retain(|(of, _), _| &**of != name);
        if self.maps.len() < before {
            self.unbind(name);
        } else {
            self.touch(name);
        }
    }

    /// What becomes of a block, by what has been given so far. A mesh cut out by an
    /// image waits for that too, or leaves would first show as the cards they are on.
    fn find_stand(&self, block: &Block) -> Stand {
        if !block.shows() {
            return Stand::Unseen;
        }
        let Some(model) = &block.model else {
            return Stand::Block;
        };
        match self.meshes.get(&model.mesh) {
            None => return Stand::Waits,
            Some(None) => return Stand::Block,
            Some(Some(_)) => {}
        }
        let cuts = matches!(
            &model.skin,
            Some(Skin {
                alpha: AlphaMode::Transparency,
                ..
            })
        );
        match wanted(model, block)[0] {
            Some((name, kind)) if cuts && !self.maps.contains_key(&(name.clone(), kind)) => {
                Stand::Waits
            }
            _ if seen_through(block) => Stand::Clear,
            _ => Stand::Model,
        }
    }

    /// How a block's mesh is drawn.
    pub(super) fn variant(&self, model: &Model, block: &Block) -> Variant {
        let shows = |map: Option<(&Arc<str>, MapKind)>| {
            map.is_some_and(|(name, kind)| {
                matches!(self.maps.get(&(name.clone(), kind)), Some(Some(_)))
            })
        };
        let cuts = matches!(&model.skin, Some(skin) if skin.alpha == AlphaMode::Transparency);
        Variant {
            pass: if seen_through(block) {
                Pass::Clear
            } else if cuts && shows(wanted(model, block)[0]) {
                Pass::Cut
            } else {
                Pass::Solid
            },
            patterned: shows_pattern(model, block),
            double_sided: model.double_sided,
        }
    }

    /// How an image on a face of a block's mesh is drawn.
    pub(super) fn variant_over(&self, model: &Model, block: &Block) -> Variant {
        Variant {
            pass: if seen_through(block) {
                Pass::Clear
            } else {
                Pass::Over
            },
            patterned: shows_pattern(model, block),
            double_sided: model.double_sided,
        }
    }

    /// What becomes of the block at a place, by what had been given when the blocks were
    /// last [followed](Self::follow).
    pub fn stand(&self, at: usize) -> Stand {
        self.layout.stand(at)
    }

    /// A number that changes whenever what [`standing`](Self::standing) gives does, or any of
    /// those blocks.
    pub fn standing_changes(&self) -> u64 {
        self.layout.plain_changes()
    }

    /// The places of the blocks drawn as they are or seen through, in order, and which of the
    /// two each is.
    pub fn standing(&self) -> impl Iterator<Item = (usize, Stand)> + Clone + '_ {
        let layout = &self.layout;
        layout.plain.iter().map(|at| (*at, layout.stand(*at)))
    }

    /// Looks at those of the blocks that changed since the last time.
    pub fn follow(&mut self, blocks: &Blocks) {
        for at in self.layout.follow(blocks.stamps()) {
            let block = &blocks[at];
            let stand = self.find_stand(block);
            self.layout.stands(at, stand);
            let Some(model) = &block.model else {
                continue;
            };
            if matches!(stand, Stand::Model | Stand::Clear) {
                let variant = self.variant(model, block);
                self.layout.variants.insert(variant);
                if !block.surfaces.is_empty() {
                    let over = self.variant_over(model, block);
                    self.layout.variants.insert(over);
                }
            }
            let over = block.surfaces.iter().flat_map(|surface| surface.maps());
            // As it is drawn, and as its shadow is where it is faded.
            let own = model.skin.iter().flat_map(|skin| {
                let faded = skin.maps(block.transparency);
                faded.into_iter().chain(skin.maps(0.0))
            });
            let named = own.chain(over).flatten().map(|(name, _)| name);
            let names = std::iter::once(&model.mesh).chain(named);
            let mut hasher = FxHasher::default();
            for name in names.clone() {
                name.hash(&mut hasher);
            }
            self.layout.note(at, hasher.finish(), names);
        }
    }

    /// Asks for the pipelines `blocks` are drawn with: each not yet there is started
    /// elsewhere if there is somewhere, else made here while `more` says so. Says how many
    /// still wait.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        blocks: &Blocks,
        lights: NearLights,
        away: Option<&Away>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        self.follow(blocks);
        let variants: Vec<Variant> = self.layout.variants.iter().copied().collect();
        if variants.is_empty() {
            return 0;
        }
        let mut waiting = 0;
        for variant in variants {
            if !self.pipelines.contains_key(&variant) {
                let made = self.pipeline(device, variant);
                self.pipelines.insert(variant, made);
            }
            let Some(pipeline) = self.pipelines.get_mut(&variant) else {
                continue;
            };
            pipeline.want(lights);
            match away {
                Some(away) => pipeline.start(away),
                None if pipeline.waits() && more() => {
                    pipeline.now();
                }
                None => {}
            }
            waiting += usize::from(!pipeline.poll());
        }
        match away {
            Some(away) => self.shadow.start(away),
            None if self.shadow.waits() && more() => {
                self.shadow.now();
            }
            None => {}
        }
        waiting += usize::from(!self.shadow.poll());
        if let (0, Some(away)) = (waiting, away) {
            for pipeline in self.pipelines.values_mut() {
                pipeline.start_all(away);
            }
        }
        waiting
    }

    /// As [`prepare`](Self::prepare), waiting for each.
    pub fn prepare_all(&mut self, device: &wgpu::Device, blocks: &Blocks, lights: NearLights) {
        self.prepare(device, blocks, lights, None, &mut || true);
        // Those a runner had been given are waited for.
        for pipeline in self.pipelines.values_mut() {
            if pipeline.waits() {
                pipeline.now();
            }
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, variant: Variant) -> ByLights<Drawing> {
        let modules = &self.modules[usize::from(variant.patterned)];
        ByLights::new(|lights| {
            let module = Arc::clone(&modules[lights.number()]);
            let (source, faults) = (self.source, Arc::clone(&self.faults));
            let (maker, device, bends) = (self.maker.clone(), device.clone(), self.bones.is_some());
            Box::new(move || {
                let module = module.get_or_init(|| {
                    let source = source(variant.patterned, bends, lights);
                    shader(&device, "model", &source, &faults)
                });
                maker.make(&device, variant, module)
            })
        })
    }

    /// Why a pipeline could not be made, if one could not.
    pub fn failed(&self) -> Option<&str> {
        let mut made = self.pipelines.values();
        self.shadow
            .failed()
            .or_else(|| made.find_map(ByLights::failed))
    }

    /// The layout of the images of one mesh, and of what bends one if the device does.
    pub fn layouts(&self) -> (&wgpu::BindGroupLayout, Option<&wgpu::BindGroupLayout>) {
        let bend = self.bones.as_ref().map(|bones| &bones.layout);
        (&self.map_layout, bend)
    }

    /// The mesh of a number, as it was made or bent.
    fn by_number(&self, number: u32) -> Option<&HeldMesh> {
        match self.numbered.get(&number)? {
            Numbered::Made(name) => self.meshes.get(name)?.as_ref(),
            Numbered::Bent(of) => self.bent.get(of).map(|(held, _)| held),
        }
    }

    /// How many meshes of a key that are out of view may be drawn between two in view, to
    /// draw all with one call.
    fn spare(&self, key: &Key) -> usize {
        let corners = self.corners.get(&(key.mesh, key.level));
        SPARE_CORNERS / corners.map_or(SPARE_CORNERS, |corners| (*corners).max(1))
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: &wgpu::Buffer,
        draws: &[Draw],
        bend: u32,
        finest: f32,
        pipeline: impl Fn(&Draw) -> Option<(wgpu::RenderPipeline, bool)>,
    ) -> bool {
        if draws.is_empty() {
            return true;
        }
        let mut whole = true;
        // The variant and whether it is large, which choose the pipeline.
        let mut set: Option<((Variant, bool), bool)> = None;
        let mut bound = (None, None);
        let mut held = None;
        pass.set_vertex_buffer(1, instances.slice(..));
        for one in draws {
            let Draw {
                key: draw,
                instances,
                scale,
                large,
            } = one;
            let kind = (draw.variant, *large);
            if set.map(|(kind, _)| kind) != Some(kind) {
                let made = pipeline(one);
                whole &= matches!(made, Some((_, true)));
                if let Some((made, _)) = &made {
                    pass.set_pipeline(made);
                }
                set = Some((kind, made.is_some()));
            }
            let new = bound.0 != Some(draw.mesh);
            if new {
                held = self.by_number(draw.mesh);
            }
            let (Some((_, true)), Some(mesh), Some(group)) =
                (set, held, self.groups.get(draw.look as usize))
            else {
                bound.0 = None;
                continue;
            };
            if new {
                bound.0 = Some(draw.mesh);
                pass.set_vertex_buffer(0, mesh.vertices.slice(..mesh.rest));
                pass.set_vertex_buffer(2, mesh.vertices.slice(mesh.rest..));
                pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
                if let Some(bones) = &self.bones {
                    pass.set_bind_group(bend, bones.bound(mesh), &[]);
                }
            }
            if bound.1 != Some(draw.look) {
                bound.1 = Some(draw.look);
                pass.set_bind_group(1, group, &[]);
            }
            let least = |strays: &&f32| **strays * scale <= finest;
            let least = mesh.strays.iter().take_while(least).count();
            if let Some(level) = mesh.levels.get(draw.level.max(least)) {
                pass.draw_indexed(level.clone(), 0, instances.clone());
            }
        }
        whole
    }

    /// Whether what draws meshes into shadow maps is made.
    pub fn casts(&self) -> bool {
        self.shadow.get().is_some()
    }

    /// Draws into a shadow map the meshes of `those` that can cast into what `to_map` maps to its
    /// clip space, each by the least of its levels of detail that strays by less than
    /// `finest` studs. The pass has the map's group bound at 0.
    pub fn cast(&self, pass: &mut wgpu::RenderPass<'_>, to_map: &Mat4, finest: f32, those: Those) {
        let Some(shadow) = self.shadow.get() else {
            return;
        };
        let sides = Sides::new(to_map);
        let draws = self.layout.casts_in(
            those,
            |low, high| sides.hold(low, high),
            |key| self.spare(key),
        );
        let Some(instances) = self.layout.buffer() else {
            return;
        };
        self.draw(pass, instances, &draws, SHADOW_BEND, finest, |draw| {
            let variant = draw.key.variant;
            let cut = usize::from(variant.pass == Pass::Cut);
            Some((shadow[cut][usize::from(variant.double_sided)].clone(), true))
        });
    }

    /// Draws the solid meshes in view and the images on them, and says whether each there was a
    /// pipeline for. The pass has the globals bound at 0 and the sky at 2; this binds its own
    /// images at 1.
    pub fn draw_solid(
        &mut self,
        (device, queue): (&wgpu::Device, &wgpu::Queue),
        pass: &mut wgpu::RenderPass<'_>,
        view: &Mat4,
    ) -> bool {
        let Some(sight) = self.layout.going.seen() else {
            return true;
        };
        let sides = Sides::new(view);
        let mut seen = std::mem::take(&mut self.layout.view);
        self.layout.look(
            &mut seen,
            view,
            &sight,
            |key| key.variant.pass != Pass::Clear,
            |item| sides.hold(item.low, item.high),
        );
        let instances = seen.send(device, queue);
        let whole = instances.is_none_or(|instances| self.draw_seen(pass, &instances, &seen.draws));
        self.layout.view = seen;
        whole
    }

    fn draw_seen(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        instances: &wgpu::Buffer,
        draws: &[Draw],
    ) -> bool {
        // The depth of what is cut out and large before the light of anything, which then falls
        // only on what is nearest.
        let twice = |draw: &Draw| draw.large && draw.key.variant.pass == Pass::Cut;
        let large: Vec<Draw> = draws.iter().filter(|draw| twice(draw)).cloned().collect();
        let of = |variant, which: Which| {
            let (made, right) = self.pipelines.get(&variant)?.get(self.lights)?;
            let one = match (&made.twice, which) {
                (Some(twice), Which::Depth) => twice[0].clone(),
                (Some(twice), Which::Left) => twice[1].clone(),
                _ => made.lit.clone(),
            };
            Some((one, right))
        };
        self.draw(pass, instances, &large, PICTURE_BEND, 0.0, |draw| {
            of(draw.key.variant, Which::Depth)
        });
        self.draw(pass, instances, draws, PICTURE_BEND, 0.0, |draw| {
            let which = if twice(draw) { Which::Left } else { Which::Lit };
            of(draw.key.variant, which)
        })
    }

    /// The boxes round the marked meshes that can be in view.
    pub fn marked(&self, sides: &Sides) -> Vec<([f32; 3], [f32; 3])> {
        self.layout
            .marked()
            .filter(|item| sides.hold(item.low, item.high))
            .map(|item| (item.low, item.high))
            .collect()
    }

    /// Draws the marked meshes in view with `pipelines`, one sided and both, which read
    /// [`mark_buffers`]. The pass has what they need bound but the images, at 1.
    pub fn draw_marked(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        view: &Mat4,
        pipelines: &[wgpu::RenderPipeline; 2],
    ) {
        let sides = Sides::new(view);
        let draws = self.layout.draws(
            |key| key.order == 0,
            |item| item.mark != 0,
            |item| sides.hold(item.low, item.high),
            |key| self.spare(key),
        );
        let Some(instances) = self.layout.buffer() else {
            return;
        };
        self.draw(pass, instances, &draws, PICTURE_BEND, 0.0, |draw| {
            let pipeline = &pipelines[usize::from(draw.key.variant.double_sided)];
            Some((pipeline.clone(), true))
        });
    }

    /// Draws the mesh of one block of the frame that can be seen through, and the images
    /// on it.
    pub fn draw_clear(&self, pass: &mut wgpu::RenderPass<'_>, block: usize) -> bool {
        let draws = self.layout.draws_of(block);
        let Some(instances) = self.layout.buffer() else {
            return true;
        };
        self.draw(pass, instances, &draws, PICTURE_BEND, 0.0, |draw| {
            let (made, right) = self.pipelines.get(&draw.key.variant)?.get(self.lights)?;
            Some((made.lit.clone(), right))
        })
    }
}
