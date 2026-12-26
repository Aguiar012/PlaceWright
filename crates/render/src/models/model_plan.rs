//! Laying out a frame's meshes: which are drawn, bent and bound how, and what they
//! cast shadows into.

use std::collections::hash_map::Entry;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rustc_hash::FxHasher;

use placewright_mesh::Mesh;

use crate::device::make::bind;
use crate::frame::plan::drawable;
use crate::lighting::keys;
use crate::lighting::shadow::{self, Cascade, Cast};
use crate::math;
use crate::models::bend::{pose_of, tell, BONE_FLOATS};
use crate::models::held::hold_mesh;
use crate::models::layout::{Item, Key, Laid, Reach};
use crate::models::level::{off, Sight, Steps};
use crate::models::model_painter::{shows_pattern, wanted, Look, ModelPainter, Numbered, Stand};
use crate::models::model_pipelines::{Pass, INSTANCE_FLOATS};
use crate::{
    AlphaMode, Block, Blocks, Color, Fit, Lay, MapKind, Material, Model, ModelMesh, Shade, Skin,
};

/// The flags told to the shader beside the material, which takes the low six bits.
const HAS_COLOR: u32 = 1 << 6;

const HAS_NORMAL: u32 = 1 << 7;

const HAS_ROUGH: u32 = 1 << 8;

const HAS_METAL: u32 = 1 << 9;

/// Whether the part's material's pattern shows.
const HAS_PATTERN: u32 = 1 << 10;

/// What the alpha mode's number is multiplied by.
const ALPHA_MODE: u32 = 1 << 11;

const HAS_GLOW: u32 = 1 << 13;

/// What the number of how the images lie is multiplied by: 0 where the mesh says.
const LAY: u32 = 1 << 14;
/// On one face of the part's box.
const LAY_FACE: u32 = 1;
/// Repeated over every side.
const LAY_TILED: u32 = 2;

/// Whether repeated images are mixed so that no repeat is seen.
const ORGANIC: u32 = 1 << 16;

/// Whether the images' pixels keep their edges.
const PIXELATED: u32 = 1 << 17;

/// Whether the vertices' colours are what the mesh is painted, and whether they are
/// passed over.
const PAINTED: u32 = 1 << 18;
const UNSHADED: u32 = 1 << 19;

/// The flags as WGSL.
pub(crate) fn shader_constants() -> String {
    [
        ("HAS_COLOR", HAS_COLOR),
        ("HAS_NORMAL", HAS_NORMAL),
        ("HAS_ROUGH", HAS_ROUGH),
        ("HAS_METAL", HAS_METAL),
        ("HAS_PATTERN", HAS_PATTERN),
        ("ALPHA_MODE", ALPHA_MODE),
        ("HAS_GLOW", HAS_GLOW),
        ("LAY", LAY),
        ("LAY_FACE", LAY_FACE),
        ("LAY_TILED", LAY_TILED),
        ("ORGANIC", ORGANIC),
        ("PIXELATED", PIXELATED),
        ("PAINTED", PAINTED),
        ("UNSHADED", UNSHADED),
    ]
    .map(|(name, number)| format!("const {name}: u32 = {number}u;\n"))
    .concat()
}

/// For how many frames a bent mesh that no frame draws is kept.
const KEPT_BENT: u64 = 120;

/// A key of where a model's bones are.
fn pose_key(model: &Model, stretch: [f32; 3]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    stretch.map(f32::to_bits).hash(&mut hasher);
    for (control, share) in &model.face {
        (control, share.to_bits()).hash(&mut hasher);
    }
    for (name, bone) in model.pose.iter().chain(&model.limbs) {
        name.hash(&mut hasher);
        bone.position.map(f32::to_bits).hash(&mut hasher);
        for row in bone.rotation {
            row.map(f32::to_bits).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Tells an instance what covers it, with the flags already known.
fn dress(instance: &mut [f32], block: &Block, skin: Option<&Skin>, flags: u32) {
    let material = match skin {
        // A force field is one whatever is over it.
        Some(skin) if !skin.shines_as_material && block.material != Material::ForceField => {
            Material::SmoothPlastic
        }
        _ => block.material,
    };
    let mode = match skin.map(|skin| skin.alpha) {
        None | Some(AlphaMode::Overlay) => 0,
        Some(AlphaMode::Transparency) => 1,
        Some(AlphaMode::TintMask) => 2,
        Some(AlphaMode::Opaque) => 3,
    };
    let mut packed = material.number() | flags | (mode * ALPHA_MODE);
    let tint = skin.map_or(Color::WHITE, |skin| skin.tint);
    instance[20..23].copy_from_slice(&tint.linear());
    if let Some(skin) = skin {
        if skin.pixelated {
            packed |= PIXELATED;
        }
        if let Lay::Tiled { studs, organic } = skin.lay {
            packed |= LAY_TILED * LAY;
            if organic {
                packed |= ORGANIC;
            }
            instance[24] = if studs > 0.0 { studs } else { 1.0 };
        }
        instance[32..35].copy_from_slice(&skin.maps.light);
    }
    instance[15] = packed as f32;
}

impl ModelPainter {
    /// The mesh a model with a pose draws, bent on the processor, made if it is not
    /// there.
    fn bend(
        &mut self,
        device: &wgpu::Device,
        held: u32,
        model: &Model,
        pose: u64,
        (stretch, middle): ([f32; 3], [f32; 3]),
    ) -> Option<(u32, [[f32; 3]; 2])> {
        let mesh = self.meshes.get(&model.mesh)?.as_ref()?.bends.as_ref()?;
        match self.bent.entry((held, pose)) {
            Entry::Occupied(mut found) => {
                let (held, last) = found.get_mut();
                *last = self.frame;
                Some((held.id, [held.low, held.high]))
            }
            Entry::Vacant(room) => {
                let mut bent = mesh.posed(&pose_of(model, stretch, middle));
                // Bent once and drawn so, it is not bent again.
                bent.bones.clear();
                self.next_mesh += 1;
                let made = hold_mesh(device, self.next_mesh, ModelMesh::new(bent), false)?;
                let shown = (made.id, [made.low, made.high]);
                self.numbered.insert(made.id, Numbered::Bent((held, pose)));
                room.insert((made, self.frame));
                Some(shown)
            }
        }
    }

    /// The number of the bind group of so many images, made if it is not there, and the
    /// flags of those there are.
    fn look(
        &mut self,
        device: &wgpu::Device,
        maps: [Option<(&Arc<str>, MapKind)>; 5],
    ) -> (u32, u32) {
        let mut flags = 0;
        let mut look: Look = [None, None, None, None, None];
        let bits = [HAS_COLOR, HAS_NORMAL, HAS_ROUGH, HAS_METAL, HAS_GLOW];
        for ((slot, map), bit) in look.iter_mut().zip(maps).zip(bits) {
            let Some((name, kind)) = map else {
                continue;
            };
            let key = (name.clone(), kind);
            if matches!(self.maps.get(&key), Some(Some(_))) {
                flags |= bit;
                *slot = Some(key);
            }
        }
        if let Some(number) = self.looks.get(&look) {
            return (*number, flags);
        }
        let views = [0, 1, 2, 3, 4].map(|slot: usize| {
            let held = look[slot]
                .as_ref()
                .and_then(|key| self.maps.get(key)?.as_ref());
            held.unwrap_or(&self.blanks[slot.min(2)])
        });
        let [color, normal, rough, metal, glow] = views.map(wgpu::BindingResource::TextureView);
        let sampler = wgpu::BindingResource::Sampler(&self.sampler);
        let resources = [color, normal, rough, metal, sampler, glow];
        let group = bind(device, "model images", &self.map_layout, resources);
        let number = match self.free_groups.pop() {
            Some(number) => {
                self.groups[number as usize] = group;
                number
            }
            None => {
                self.groups.push(group);
                self.groups.len() as u32 - 1
            }
        };
        self.looks.insert(look, number);
        (number, flags)
    }

    /// Counts a frame, all of whose plans come after this.
    pub fn next_frame(&mut self) {
        self.frame += 1;
        self.shown.begin();
    }

    /// Lays out what changed of a frame's meshes since the last, for the draws after it.
    /// `marks` has the mark of each block's highlight, or is empty.
    pub fn plan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        blocks: &Blocks,
        sight: Sight,
        marks: &[u32],
    ) {
        self.follow(blocks);
        let mut bones = std::mem::take(&mut self.told);
        bones.clear();
        let gone = self.layout.going.on(sight);
        let going = self.layout.going;
        let another = |reach: &mut Reach| {
            if gone < reach.until {
                return false;
            }
            let (level, spare) = reach.steps.level(&sight, reach.low, reach.high);
            reach.until = going.after(spare);
            level != reach.level
        };
        let mut laid = std::mem::take(&mut self.scratch);
        for index in self.layout.due(blocks.stamps(), marks, another) {
            let block = &blocks[index];
            laid.clear();
            self.layout.keep(index, None, false);
            let sized = block
                .size
                .iter()
                .all(|side| side.is_finite() && *side > 0.0);
            let drawn = matches!(self.stand(index), Stand::Model | Stand::Clear);
            if let (true, true, Some(model)) = (sized, drawn, &block.model) {
                let mark = marks.get(index).copied().unwrap_or(0);
                let at = (index, mark, sight);
                self.lay_out(device, at, block, model, &mut bones, &mut laid);
            }
            self.layout.settle(index, &laid);
        }
        self.scratch = laid;
        let frame = self.frame;
        let numbered = &mut self.numbered;
        self.bent.retain(|_, (held, last)| {
            let keeps = *last + KEPT_BENT > frame;
            if !keeps {
                numbered.remove(&held.id);
            }
            keeps
        });
        self.layout.send(device, queue);
        if let Some(held) = &mut self.bones {
            let meshes = self.meshes.values_mut().flatten();
            held.send(device, queue, &bones, meshes);
        }
        self.told = bones;
    }

    /// Adds what draws a block's mesh, and each image on its faces.
    fn lay_out(
        &mut self,
        device: &wgpu::Device,
        (index, mark, sight): (usize, u32, Sight),
        block: &Block,
        model: &Model,
        bones: &mut Vec<f32>,
        out: &mut Vec<Laid>,
    ) {
        let Some(Some(held)) = self.meshes.get(&model.mesh) else {
            return;
        };
        let (id, low, high) = (held.id, held.low, held.high);
        let (mut levels, strays) = (held.levels.len(), Arc::clone(&held.strays));
        let whole = math::minus(high, low);
        let own_middle = [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0);
        let (stretch, middle) = match model.fit {
            Fit::Times => (block.size, [0.0; 3]),
            Fit::Fill => (
                // A mesh with no depth, as a flat card, keeps none.
                [0, 1, 2].map(|i| {
                    if whole[i] > 1e-6 {
                        block.size[i] / whole[i]
                    } else {
                        1.0
                    }
                }),
                own_middle,
            ),
        };
        let mut mesh = id;
        let mut start = 0;
        let mut pose = 0;
        // The box round what is drawn, in the mesh's own space.
        let (mut box_low, mut box_high) = (low, high);
        let bends = held.bends.as_ref();
        let is_posed = |mesh: &Mesh| {
            let moved = !(model.pose.is_empty() && model.limbs.is_empty());
            moved || !(model.face.is_empty() || mesh.face.is_empty())
        };
        if bends.is_some_and(|mesh| is_posed(mesh)) {
            pose = pose_key(model, stretch);
            let on_device = held.bend.as_ref().zip(held.bends.as_ref());
            if let Some((bend, bones_of)) = on_device {
                let moved = bones_of.moved(&pose_of(model, stretch, middle));
                start = bones.len() / BONE_FLOATS + 1;
                tell(bones, &moved);
                if let Some(round) = bend.bend.bounds(&moved) {
                    (box_low, box_high) = round;
                }
            } else if let Some((bent, round)) =
                self.bend(device, id, model, pose, (stretch, middle))
            {
                // Only the full level is bent.
                (mesh, levels) = (bent, 1);
                [box_low, box_high] = round;
            }
        }

        let at = &block.transform;
        let place = at.point_to_world([0, 1, 2].map(|i| -middle[i] * stretch[i]));
        let (mut world_low, mut world_high) = (place, place);
        for row in 0..3 {
            for axis in 0..3 {
                let ends = [box_low, box_high]
                    .map(|end| at.rotation[row][axis] * stretch[axis] * end[axis]);
                world_low[row] += ends[0].min(ends[1]);
                world_high[row] += ends[0].max(ends[1]);
            }
        }
        let mut instance = [0.0; INSTANCE_FLOATS];
        for axis in 0..3 {
            instance[axis * 4..axis * 4 + 3].copy_from_slice(&at.axis(axis));
            instance[axis * 4 + 3] = stretch[axis];
        }
        instance[12..15].copy_from_slice(&place);
        instance[23] = mark as f32;
        instance[35] = block.reflectance.clamp(0.0, 1.0);
        instance[37] = start as f32;
        instance[38] = 1.0;
        let scale = stretch.iter().fold(0.0, |most: f32, by| most.max(by.abs()));
        let steps = Steps::new(model.fidelity, levels, &strays, scale);
        let mut level = 0;
        let reach = steps.map(|steps| {
            let spare;
            (level, spare) = steps.level(&sight, world_low, world_high);
            Reach {
                low: world_low,
                high: world_high,
                steps,
                level,
                until: self.layout.going.after(spare),
            }
        });
        self.layout.keep(index, reach, pose != 0);
        let mut key = Key {
            variant: self.variant(model, block),
            order: 0,
            mesh,
            level,
            look: 0,
        };
        let item = Item {
            block: index,
            low: world_low,
            high: world_high,
            casts: None,
            unseen: false,
            scale,
            mark,
        };
        // What moves or reshapes the shadow; the look only where it cuts.
        let shadow = |key: &Key| {
            let cut = (key.variant.pass == Pass::Cut).then_some(key.look);
            let mut hasher = FxHasher::default();
            (key.mesh, key.level, pose, cut).hash(&mut hasher);
            for number in &instance[..15] {
                number.to_bits().hash(&mut hasher);
            }
            Some(hasher.finish())
        };

        let visible = 1.0 - block.transparency.clamp(0.0, 1.0);
        let pattern = if shows_pattern(model, block) {
            HAS_PATTERN
        } else {
            0
        };
        let pattern = pattern
            | match model.shade {
                Shade::Times => 0,
                Shade::Paint => PAINTED,
                Shade::None => UNSHADED,
            };
        let (look, flags) = self.look(device, wanted(model, block));
        if visible > 0.0 {
            let own = Key { look, ..key };
            let casts = block.cast_shadow && own.variant.pass != Pass::Clear;
            let mut told = instance;
            let packed = flags | pattern;
            dress(&mut told, block, model.skin.as_ref(), packed);
            told[16..19].copy_from_slice(&block.color.linear());
            told[19] = visible;
            out.push(Laid {
                key: own,
                item: Item {
                    casts: casts.then(|| shadow(&own)).flatten(),
                    ..item
                },
                instance: told,
            });
        }
        if key.variant.pass == Pass::Clear && block.casts_faded() {
            // What it is drawn as when solid, for its shadow.
            let solid = Block {
                transparency: 0.0,
                ..block.clone()
            };
            let (look, flags) = self.look(device, wanted(model, &solid));
            let shade = Key {
                variant: self.variant(model, &solid),
                look,
                ..key
            };
            let mut told = instance;
            dress(&mut told, &solid, model.skin.as_ref(), flags | pattern);
            told[19] = 1.0;
            told[23] = 0.0;
            out.push(Laid {
                key: shade,
                item: Item {
                    casts: shadow(&shade),
                    unseen: true,
                    mark: 0,
                    ..item
                },
                instance: told,
            });
        }

        // The faces of the box round the mesh as it was made, which the images on them
        // are laid over.
        let faces = [0, 1, 2].map(|i| {
            let side = (whole[i] * stretch[i]).abs();
            if side > 1e-6 {
                side
            } else {
                1e-6
            }
        });
        let off = [0, 1, 2].map(|i| own_middle[i] * stretch[i]);
        let solid = key.variant.pass != Pass::Clear;
        key.variant = self.variant_over(model, block);
        for (order, laid) in (1..).zip(drawable(block, faces, &|_| true)) {
            // On a solid mesh of one colour the lowest is mixed into that colour, as on a
            // block.
            let under = solid && flags & HAS_COLOR == 0 && laid.above == 0;
            let skin = laid.surface.skin(if under {
                AlphaMode::Overlay
            } else {
                AlphaMode::Transparency
            });
            let (look, flags) = self.look(device, laid.surface.maps());
            if flags & HAS_COLOR == 0 {
                continue;
            }
            let mut over = instance;
            let packed = flags | pattern | (LAY_FACE * LAY);
            dress(&mut over, block, Some(&skin), packed);
            let color = if under { block.color } else { Color::WHITE };
            over[16..19].copy_from_slice(&color.linear());
            over[19] = if under { 1.0 } else { laid.alpha };
            over[38] = laid.alpha;
            for (row, uv) in laid.uv.iter().enumerate() {
                let from = 24 + row * 4;
                over[from..from + 3].copy_from_slice(&uv[..3]);
                over[from + 3] = uv[3] - math::dot([uv[0], uv[1], uv[2]], off);
            }
            over[36] = laid.surface.face.index() as f32;
            out.push(Laid {
                key: Key { look, order, ..key },
                item,
                instance: over,
            });
        }
    }

    /// Whether any mesh planned casts a shadow.
    pub fn casts_any(&self) -> bool {
        self.layout.casts_any()
    }

    /// A number that changes whenever the shadows the meshes cast do.
    pub fn shadows(&self) -> u64 {
        self.layout.shadows
    }

    /// Adds to each shadow map's casts the meshes that can cast into it.
    pub fn casts(&self, maps: &[Cascade], side: u32, casts: &mut [Vec<Cast>]) {
        for item in self.layout.casters() {
            let place = [0, 1, 2].map(|i| (item.low[i] + item.high[i]) / 2.0);
            let radius = 0.5 * math::away(item.high, item.low);
            let key = item.casts.unwrap_or_default();
            shadow::cast_into(maps, side, key, place, radius, casts);
        }
    }

    /// A key of the meshes that cast a shadow within `range` of `middle`: which they
    /// are and where.
    pub fn cast_key(&mut self, middle: [f32; 3], range: f32) -> u64 {
        let (of, round) = &mut self.round;
        if *of != self.layout.shadows {
            *of = self.layout.shadows;
            round.clear();
        }
        let light = [middle[0], middle[1], middle[2], range].map(f32::to_bits);
        *round.entry(light).or_insert_with(|| {
            let casters = self.layout.casters();
            let near = casters.filter(|item| off(middle, item.low, item.high) <= range);
            // Whatever order they are in.
            near.fold(0, |key, item| {
                key.wrapping_add(keys::stir(keys::KEY, item.casts.unwrap_or_default()))
            })
        })
    }
}
