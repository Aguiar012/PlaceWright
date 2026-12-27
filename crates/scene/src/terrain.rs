//! A place's voxel terrain, read into what the renderer draws.
//!
//! Meshing takes a while, so a [`TerrainCache`] keeps the mesh and makes again only
//! the chunks whose mesh the terrain's grid says changed, or whose detail the camera's
//! distance changed, a few at a time, nearest the camera first. A host with a clock
//! gives each read a budget instead, so a large terrain is first meshed over many
//! frames. One that can also gives the cache threads to mesh on, and then a read only
//! sends chunks away and takes in those that have come back. Everything else is read each
//! frame.
//!
//! On a client that is streamed its terrain, the chunks it does not hold are meshed
//! from their [gists](placewright_terrain::far), with the least detail.

use crate::names::{shared, Named};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use placewright_core::material::{self, find_variant};
use placewright_core::workspace::wind;
use placewright_core::{DataModel, EnumKey, InstanceId, Value};
use placewright_render::{
    Color, Detail, Grass, Runner, Terrain, TerrainChunk, TerrainImage, TerrainMaterial,
    TerrainMesh, TerrainTiling, TerrainTriangles, Water, DEFAULT_MATERIALS, DEFAULT_TILE_STUDS,
    TERRAIN_MATERIALS,
};
use placewright_terrain::far::{Drawn, FAR_LEVEL};
use placewright_terrain::{
    Grid, Live, Material, Mesh, Mesher, Slot, Slots, CHUNK_STUDS, FREED_COLOR, SLOTS,
};

/// The most chunks meshed again in one read, once a terrain has some mesh. A chunk
/// takes about a quarter of a millisecond.
pub const CHUNKS_PER_READ: usize = 16;

/// The most chunks one piece of work on another thread meshes. Few, so that a chunk that
/// changed is not long away.
const CHUNKS_A_JOB: usize = 8;

/// How far past a distance of [`Detail::coarse_terrain`] a chunk must go before its detail
/// changes, either way, so one at the boundary does not change back and forth.
pub const DETAIL_MARGIN: f32 = 32.0;

/// How far the camera moves, in studs, before each chunk's detail is looked at again.
const LOOK_AGAIN: f32 = 8.0;

/// The level of detail for a chunk at a distance from the camera, given the one it has
/// now: 0 for its full mesh, 1 to 3 for less, each past its distance in `coarse`,
/// measured to the nearest point of the chunk's box. A chunk with none yet gets the
/// plain one.
pub fn detail_level(distance: f32, now: Option<u8>, coarse: [f32; 3]) -> u8 {
    let past = |margin: f32| {
        coarse
            .iter()
            .filter(|&&from| distance > from + margin)
            .count() as u8
    };
    match now {
        None => past(0.0),
        Some(now) => now.clamp(past(DETAIL_MARGIN), past(-DETAIL_MARGIN)),
    }
}

/// How far a chunk's box is from a point, in studs: 0 inside it.
fn distance_to(at: [i32; 3], eye: [f32; 3]) -> f32 {
    (0..3)
        .map(|a| {
            let low = at[a] as f32 * CHUNK_STUDS;
            (low - eye[a])
                .max(eye[a] - low - CHUNK_STUDS)
                .max(0.0)
                .powi(2)
        })
        .sum::<f32>()
        .sqrt()
}

/// The content id of a terrain material's image in the engine's pack:
/// `placewright://terrain/` and the lower-case name of its `Enum.Material` item, such
/// as `placewright://terrain/grass`.
pub fn image_id(material: &str) -> String {
    format!("placewright://terrain/{}", material.to_ascii_lowercase())
}

/// The content id of a terrain material's normal map in the engine's pack: its
/// [`image_id`] and `-normal`.
pub fn normal_id(material: &str) -> String {
    format!("{}-normal", image_id(material))
}

/// The content id of a terrain material's roughness map in the engine's pack: its
/// [`image_id`] and `-roughness`.
pub fn roughness_id(material: &str) -> String {
    format!("{}-roughness", image_id(material))
}

/// The default materials whose steep faces show another image, as in Studio, by their
/// `Enum.Material` names.
const SIDES: [(&str, Side); 8] = [
    ("Grass", Side::new("grass-side", true)),
    ("LeafyGrass", Side::new("grass-side", true)),
    ("Sand", Side::new("sand-side", false)),
    ("Glacier", Side::new("glacier-side", true)),
    ("Sandstone", Side::new("sandstone-side", false)),
    ("Asphalt", Side::new("asphalt-side", false)),
    ("Ice", Side::new("ice-side", false)),
    ("Pavement", Side::new("pavement-side", false)),
];

/// The image a default material shows on its steep faces.
struct Side {
    /// Its name, in place of a material's in [`image_id`] and its maps' ids.
    image: &'static str,
    /// Whether what faces down shows it too, in place of the top's.
    under: bool,
}

impl Side {
    const fn new(image: &'static str, under: bool) -> Side {
        Side { image, under }
    }
}

/// The names of the images the default materials show on their steep faces, each once:
/// what [`image_id`], [`normal_id`] and [`roughness_id`] make their ids from.
pub fn side_names() -> impl Iterator<Item = &'static str> {
    SIDES
        .iter()
        .enumerate()
        .filter(|(i, (_, side))| SIDES[..*i].iter().all(|(_, was)| was.image != side.image))
        .map(|(_, (_, side))| side.image)
}

/// The names of the solid terrain materials, in the order of `Terrain.MaterialColors`.
pub fn material_names() -> impl Iterator<Item = &'static str> {
    Material::solids().map(Material::name)
}

/// Keeps a terrain's mesh between frames, and follows its grid.
pub struct TerrainCache {
    /// The `Terrain` followed and its grid.
    live: Option<(InstanceId, Rc<RefCell<Live>>)>,
    /// The grid's revision whose changes are in `mesh` or `waiting`.
    revision: u64,
    /// The chunks to mesh again: their mesh changed, or their detail is to.
    waiting: BTreeSet<[i32; 3]>,
    /// Every chunk that has had a mesh, with the level of detail of the one in `mesh`,
    /// or `None` for one not meshed yet.
    levels: HashMap<[i32; 3], Option<u8>>,
    /// Where the camera was when each chunk's detail was last looked at.
    looked_from: Option<[f32; 3]>,
    /// How far off chunks are meshed with less detail.
    coarse: [f32; 3],
    /// The voxels it holds and the gists of the rest, together.
    drawn: Drawn,
    mesh: Arc<TerrainMesh>,
    mesher: Mesher,
    away: Away,
    /// The materials' looks, with the slots and a key of the variants they were read from.
    looks: Option<(Slots, u64, Arc<Vec<TerrainMaterial>>)>,
    /// What went wrong reading the grid, until it is taken.
    warning: Option<String>,
    /// How many chunks have been meshed, for tests.
    made: u64,
}

/// The chunks being meshed on the host's other threads.
#[derive(Default)]
struct Away {
    /// What runs the work, and how many pieces of it may be under way at once.
    runner: Option<(Runner, usize)>,
    /// The work under way: the chunks it meshes, and where they come from.
    jobs: Vec<Job>,
    /// The chunks of all of it, each with the level of detail it is meshed at.
    levels: HashMap<[i32; 3], u8>,
}

/// The chunks of one piece of work, and where their meshes come from.
type Job = (Vec<[i32; 3]>, Receiver<Vec<Meshed>>);

/// A chunk's place and its new mesh.
type Meshed = ([i32; 3], TerrainChunk);

impl Away {
    /// Forgets the work under way: the terrain it is of is gone.
    fn clear(&mut self) {
        self.jobs.clear();
        self.levels.clear();
    }

    /// The chunks that have come back. Those of work that failed keep the mesh they had.
    fn come(&mut self) -> Vec<Meshed> {
        let (levels, mut all) = (&mut self.levels, Vec::new());
        self.jobs.retain(|(chunks, coming)| {
            match coming.try_recv() {
                Err(TryRecvError::Empty) => return true,
                Ok(come) => all.extend(come),
                Err(TryRecvError::Disconnected) => {}
            }
            for chunk in chunks {
                levels.remove(chunk);
            }
            false
        });
        all
    }

    /// Has `chunks` meshed as `grid` has them now, each at its level of detail.
    fn send(&mut self, grid: &Grid, chunks: &[([i32; 3], u8)]) {
        let Some((runner, _)) = &self.runner else {
            return;
        };
        let places: Vec<_> = chunks.iter().map(|(at, _)| *at).collect();
        let near = grid.around(&places);
        let (sender, coming) = channel();
        let theirs = chunks.to_vec();
        runner(Box::new(move || {
            let mut mesher = Mesher::new();
            let made = theirs
                .into_iter()
                .map(|(at, level)| (at, chunk(&mut mesher, &near, at, level)));
            // A terrain that is gone wants nothing.
            let _ = sender.send(made.collect());
        }));
        self.levels.extend(chunks.iter().copied());
        self.jobs.push((places, coming));
    }
}

/// One chunk's mesh, as the renderer takes it.
fn chunk(mesher: &mut Mesher, grid: &Grid, at: [i32; 3], level: u8) -> TerrainChunk {
    let made = mesher.mesh_coarse(grid, at, level);
    TerrainChunk {
        solid: triangles(made.solid),
        water: triangles(made.water),
        level,
    }
}

impl Default for TerrainCache {
    fn default() -> TerrainCache {
        TerrainCache {
            live: None,
            revision: 0,
            waiting: BTreeSet::new(),
            levels: HashMap::new(),
            looked_from: None,
            coarse: Detail::FULL.coarse_terrain,
            drawn: Drawn::default(),
            mesh: Default::default(),
            mesher: Mesher::default(),
            away: Away::default(),
            looks: None,
            warning: None,
            made: 0,
        }
    }
}

impl TerrainCache {
    pub fn new() -> TerrainCache {
        TerrainCache::default()
    }

    /// Has [`read_within`](Self::read_within) mesh its chunks with `runner`, in at most
    /// `at_once` pieces of work at a time, and not where it is called. A chunk is then drawn
    /// as it was until a read after its new mesh has come.
    pub fn set_runner(&mut self, runner: Runner, at_once: usize) {
        self.away.runner = Some((runner, at_once.max(1)));
    }

    /// Meshes far chunks with less detail as `detail` says, from the next read on. The
    /// chunks a change asks to mesh again wait their turn as any others do.
    pub fn set_detail(&mut self, detail: &Detail) {
        if self.coarse != detail.coarse_terrain {
            self.coarse = detail.coarse_terrain;
            self.looked_from = None;
        }
    }

    /// The terrain under `Workspace`, if there is any to draw: its mesh, its materials'
    /// images and `MaterialColors`, and its water's look.
    ///
    /// The first read meshes the whole grid, as does a read while there is no mesh at
    /// all, each chunk at the detail its distance from the camera asks for. After that
    /// a read meshes again at most [`CHUNKS_PER_READ`] of the chunks whose mesh changed
    /// or whose detail is to change, those nearest the camera first, and leaves the
    /// rest to the reads after it. A chunk's old mesh is drawn until then.
    pub fn read(&mut self, model: &DataModel) -> Option<Terrain> {
        self.read_as(model, None)
    }

    /// As [`read`](Self::read), but meshing the chunks that wait, the first read's
    /// too, nearest the camera first, for as long as `more` says so, asked before each
    /// chunk; the rest wait for the reads after it, and [`waiting`](Self::waiting)
    /// counts them. A chunk not meshed yet is not drawn. A host spreads a large
    /// terrain over its frames this way, under a budget of its own clock.
    pub fn read_within(
        &mut self,
        model: &DataModel,
        more: &mut dyn FnMut() -> bool,
    ) -> Option<Terrain> {
        self.read_as(model, Some(more))
    }

    fn read_as(
        &mut self,
        model: &DataModel,
        more: Option<&mut dyn FnMut() -> bool>,
    ) -> Option<Terrain> {
        let workspace = model.service("Workspace")?;
        let id = model
            .find_first_child_of_class(workspace, "Terrain")
            .ok()??;
        let live = model.attached::<RefCell<Live>>(id).ok()?;
        if !matches!(&self.live, Some((was, kept)) if *was == id && Rc::ptr_eq(kept, &live)) {
            self.live = Some((id, Rc::clone(&live)));
            self.revision = 0;
            self.waiting.clear();
            self.levels.clear();
            self.away.clear();
            self.looked_from = None;
            self.drawn = Drawn::default();
            self.mesh = Arc::new(TerrainMesh::new());
        }
        let bytes = model.read(id).bytes("SmoothGrid").unwrap_or_default();
        let stored_slots = model.read(id).bytes("Materials").unwrap_or_default();
        {
            let mut live = live.borrow_mut();
            live.sync(&bytes);
            if let Some(error) = live.take_error() {
                self.warning = Some(format!("cannot read the terrain: {error}"));
            }
            live.sync_slots(&stored_slots, || material_colors(model, id));
            if let Some(error) = live.take_slots_error() {
                self.warning = Some(format!("cannot read the terrain's material slots: {error}"));
            }
        }
        let camera = crate::camera(model).map_or([0.0; 3], |camera| camera.transform.position);
        let mut drawn = std::mem::take(&mut self.drawn);
        self.follow(&live.borrow(), &mut drawn, camera, more);
        self.drawn = drawn;
        if self.mesh.is_empty() {
            return None;
        }
        let materials = self.materials(model, live.borrow().slots());
        Some(Terrain {
            mesh: Arc::clone(&self.mesh),
            materials,
            water: water(model, id),
            grass: grass(model, id),
        })
    }

    /// How each slot is drawn, read again only when the slots or the variants change.
    fn materials(&mut self, model: &DataModel, slots: &Slots) -> Arc<Vec<TerrainMaterial>> {
        let key = variants_key(model);
        if let Some((of, was, looks)) = &self.looks {
            if *was == key && of == slots {
                return Arc::clone(looks);
            }
        }
        let looks = Arc::new(materials(model, slots));
        self.looks = Some((slots.clone(), key, Arc::clone(&looks)));
        looks
    }

    /// Takes in the chunks of the grid `drawn` makes of `live` whose mesh changed since the last read, and those
    /// whose detail `eye` now asks to change, and meshes as many of those waiting as
    /// this read may, nearest `eye` first: while `more` says so, if it is given, else
    /// all of them with no mesh yet and [`CHUNKS_PER_READ`] after.
    fn follow(
        &mut self,
        live: &Live,
        drawn: &mut Drawn,
        eye: [f32; 3],
        more: Option<&mut dyn FnMut() -> bool>,
    ) {
        if drawn.follow(live.grid(), live.far()).1 {
            // Another grid, whose record says nothing of the last one's.
            self.revision = 0;
            self.waiting.extend(self.levels.keys().copied());
        }
        let drawn = &*drawn;
        let grid: &Grid = drawn.grid(live.grid());
        let coarse = self.coarse;
        // Ground known only by its gist has no more detail than that.
        let level_for = |at: [i32; 3], had: Option<u8>| {
            let level = detail_level(distance_to(at, eye), had, coarse);
            if level < FAR_LEVEL && drawn.is_far(live.grid(), at) {
                FAR_LEVEL
            } else {
                level
            }
        };
        let now = grid.revision();
        let mut grown = false;
        for at in grid.meshes_changed_since(self.revision) {
            if let std::collections::hash_map::Entry::Vacant(entry) = self.levels.entry(at) {
                entry.insert(None);
                grown = true;
            }
            self.waiting.insert(at);
        }
        // A mesh with less detail is made from voxels further out than the grid's
        // record of changed meshes reaches, as far as the chunks touching it.
        for changed in grid.changed_since(self.revision) {
            for slot in 0..27 {
                let near = [slot % 3 - 1, slot / 9 - 1, (slot / 3) % 3 - 1];
                let at: [i32; 3] = std::array::from_fn(|a| changed[a] + near[a]);
                let level = self.away.levels.get(&at).copied();
                if level.or(self.level(at)).is_some_and(|level| level > 0) {
                    self.waiting.insert(at);
                }
            }
        }
        self.revision = now;
        let moved = self.looked_from.is_none_or(|from| {
            (0..3).map(|a| (from[a] - eye[a]).powi(2)).sum::<f32>() > LOOK_AGAIN * LOOK_AGAIN
        });
        if moved || grown {
            self.looked_from = Some(eye);
            for (at, level) in &self.levels {
                // One that is away is to have the detail it was sent for.
                if let Some(level) = self.away.levels.get(at).copied().or(*level) {
                    if level_for(*at, Some(level)) != level {
                        self.waiting.insert(*at);
                    }
                }
            }
        }
        if more.is_some() && self.away.runner.is_some() {
            return self.follow_away(grid, eye, level_for, more);
        }
        if self.waiting.is_empty() {
            return;
        }
        let away = |at: &[i32; 3]| -> f32 {
            (0..3)
                .map(|a| ((at[a] as f32 + 0.5) * CHUNK_STUDS - eye[a]).powi(2))
                .sum()
        };
        let nearest = |a: &[i32; 3], b: &[i32; 3]| away(a).total_cmp(&away(b)).then(a.cmp(b));
        let mut waiting: Vec<_> = self.waiting.iter().copied().collect();
        let mut more: Box<dyn FnMut() -> bool + '_> = match more {
            Some(more) => {
                // Asked once before the chunks are put in order, which a read with no
                // budget left need not do; the answer stands for the first chunk.
                if !more() {
                    return;
                }
                // A distance is never below zero, so its bits are in its order.
                waiting.sort_by_cached_key(|at| (away(at).to_bits(), *at));
                let mut first = true;
                Box::new(move || std::mem::take(&mut first) || more())
            }
            None if self.mesh.is_empty() || waiting.len() <= CHUNKS_PER_READ => Box::new(|| true),
            None => {
                waiting.select_nth_unstable_by(CHUNKS_PER_READ - 1, nearest);
                waiting.truncate(CHUNKS_PER_READ);
                Box::new(|| true)
            }
        };
        // A renderer that still draws the last picture has a hold on the mesh, whose chunks
        // the copy made here shares.
        let mesh = Arc::make_mut(&mut self.mesh);
        for at in waiting {
            if !more() {
                break;
            }
            self.waiting.remove(&at);
            let had = self.levels.get(&at).copied().flatten();
            let level = level_for(at, had);
            self.levels.insert(at, Some(level));
            mesh.set(at, chunk(&mut self.mesher, grid, at, level));
            self.made += 1;
        }
    }

    /// Takes in the chunks that have come back from the host's threads, and sends away as
    /// many of those waiting as there is room for, nearest `eye` first, if `more` says this
    /// read has time to. A chunk that changed again while it was away is sent once it is
    /// back.
    fn follow_away(
        &mut self,
        grid: &Grid,
        eye: [f32; 3],
        level_for: impl Fn([i32; 3], Option<u8>) -> u8,
        more: Option<&mut dyn FnMut() -> bool>,
    ) {
        let come = self.away.come();
        if !come.is_empty() {
            let mesh = Arc::make_mut(&mut self.mesh);
            for (at, chunk) in come {
                self.levels.insert(at, Some(chunk.level));
                mesh.set(at, chunk);
                self.made += 1;
            }
        }
        let at_once = self.away.runner.as_ref().map_or(0, |(_, at_once)| *at_once);
        let room = at_once.saturating_sub(self.away.jobs.len()) * CHUNKS_A_JOB;
        if room == 0 || self.waiting.is_empty() || !more.is_some_and(|more| more()) {
            return;
        }
        let mut waiting: Vec<_> = self
            .waiting
            .iter()
            .filter(|at| !self.away.levels.contains_key(*at))
            .copied()
            .collect();
        let away = |at: &[i32; 3]| -> f32 {
            (0..3)
                .map(|a| ((at[a] as f32 + 0.5) * CHUNK_STUDS - eye[a]).powi(2))
                .sum()
        };
        // A distance is never below zero, so its bits are in its order.
        waiting.sort_by_cached_key(|at| (away(at).to_bits(), *at));
        waiting.truncate(room);
        for some in waiting.chunks(CHUNKS_A_JOB) {
            let some: Vec<_> = some
                .iter()
                .map(|at| (*at, level_for(*at, self.level(*at))))
                .collect();
            for (at, _) in &some {
                self.waiting.remove(at);
            }
            self.away.send(grid, &some);
        }
    }

    /// What went wrong reading the terrain, once.
    pub fn take_warning(&mut self) -> Option<String> {
        self.warning.take()
    }

    /// How many chunks have been meshed, in all.
    pub fn meshed(&self) -> u64 {
        self.made
    }

    /// How many chunks wait to be meshed again or are being meshed.
    pub fn waiting(&self) -> usize {
        self.waiting.len() + self.away.levels.len()
    }

    /// The level of detail of the mesh drawn for a chunk: 0 for its full mesh, 1 to 3
    /// for less. `None` for a chunk not meshed.
    pub fn level(&self, at: [i32; 3]) -> Option<u8> {
        self.levels.get(&at).copied().flatten()
    }
}

/// A material's number for the renderer: its slot less two, or one past the last for
/// water and air.
fn number(material: Material) -> u8 {
    match material.0 {
        slot @ 2..=63 => slot - 2,
        _ => TERRAIN_MATERIALS as u8,
    }
}

fn triangles(mesh: Mesh) -> TerrainTriangles {
    TerrainTriangles {
        positions: mesh.positions,
        normals: mesh.normals,
        ups: mesh.ups,
        materials: mesh.materials.into_iter().map(number).collect(),
        indices: mesh.indices,
        triangle_materials: mesh.triangle_materials.into_iter().map(number).collect(),
    }
}

/// `Terrain.MaterialColors` as bytes, grass to pavement. The tree holds it as a value
/// the core does not decode, whose bytes are six nobody reads, then a red, green and
/// blue byte for each solid material from grass to pavement. `None` for a place that
/// holds none, or too few bytes.
fn material_colors(model: &DataModel, id: InstanceId) -> Option<[[u8; 3]; DEFAULT_MATERIALS]> {
    let bytes = match model.get(id, "MaterialColors") {
        Ok(Value::Other(other)) => placewright_classdata::wire::encode_other(&other)?,
        Ok(Value::Bytes(bytes)) => bytes.to_vec(),
        _ => return None,
    };
    let triples = bytes.get(6..6 + 3 * DEFAULT_MATERIALS)?;
    let mut colors = [[0; 3]; DEFAULT_MATERIALS];
    for (color, rgb) in colors.iter_mut().zip(triples.chunks_exact(3)) {
        *color = [rgb[0], rgb[1], rgb[2]];
    }
    Some(colors)
}

fn color(rgb: [u8; 3]) -> Color {
    Color::new(
        f32::from(rgb[0]) / 255.0,
        f32::from(rgb[1]) / 255.0,
        f32::from(rgb[2]) / 255.0,
    )
}

/// A number that changes whenever a `MaterialVariant` or a `TerrainDetail` does, or which of
/// them stands in for a material.
fn variants_key(model: &DataModel) -> u64 {
    let mut hasher = rustc_hash::FxHasher::default();
    if let Some(service) = model.service(material::SERVICE) {
        model.edits(service).ok().hash(&mut hasher);
        for id in model.descendants(service).unwrap_or_default() {
            let kept = (id, model.edits(id).ok(), model.parent(id).ok());
            kept.hash(&mut hasher);
            model.name(id).ok().hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// How each slot from 2 to 63 is drawn, by its number less two.
///
/// A slot set is its base material's images tinted by its colour, with another on steep
/// faces where the material has one in [`SIDES`], unless it names a
/// `MaterialVariant`, or names none and its base material is overridden in
/// `MaterialService`: then the variant's images. A freed slot, or one never set, is
/// bright purple.
fn materials(model: &DataModel, slots: &Slots) -> Vec<TerrainMaterial> {
    let purple = TerrainMaterial::colour_alone(color(FREED_COLOR), 0);
    (2..SLOTS as u8)
        .map(|slot| match slots.slot(slot) {
            Slot::Set(look) => {
                let base = look.base.color_index().unwrap_or(0) as u8;
                let number = look.base.enum_value();
                let variant = if look.variant.is_empty() {
                    base_override(model, number)
                } else {
                    find_variant(model, number, &look.variant)
                };
                let name = look.base.name();
                let image = |name: &str| {
                    TerrainImage::new(image_id(name), DEFAULT_TILE_STUDS)
                        .with_maps(normal_id(name), roughness_id(name))
                };
                let mut plain = TerrainMaterial::colour_alone(color(look.color), base);
                plain.side = Some(image(name));
                if let Some((_, side)) = SIDES.iter().find(|(of, _)| *of == name) {
                    plain.top = plain.side.replace(image(side.image));
                    if !side.under {
                        plain.bottom = plain.top.clone();
                    }
                }
                match variant {
                    Some(variant) => from_variant(model, variant, plain),
                    None => plain,
                }
            }
            _ => purple.clone(),
        })
        .collect()
}

/// A material drawn with a `MaterialVariant`'s images on every face, and those of a
/// `TerrainDetail` under it in place of them on the face it names. One that names no
/// image at all leaves the base material's as they were.
fn from_variant(model: &DataModel, variant: InstanceId, plain: TerrainMaterial) -> TerrainMaterial {
    let mut drawn = plain;
    if let Some(image) = variant_image(model, variant) {
        drawn.side = Some(image);
        drawn.top = None;
        drawn.bottom = None;
    }
    let plain = drawn.clone();
    let mut side_set = false;
    let (mut top_set, mut bottom_set) = (false, false);
    let details = model.children(variant).unwrap_or_default();
    for detail in details {
        if !model.is_a(detail, "TerrainDetail").unwrap_or(false) {
            continue;
        }
        let Some(image) = variant_image(model, detail) else {
            continue;
        };
        // Only one of several for a face is used, as in Studio: the first.
        match model.read(detail).item_name("Face").as_deref() {
            Some("Top") if !top_set => {
                drawn.top = Some(image);
                top_set = true;
            }
            Some("Bottom") if !bottom_set => {
                drawn.bottom = Some(image);
                bottom_set = true;
            }
            Some("Side") if !side_set => {
                drawn.side = Some(image);
                side_set = true;
            }
            _ => {}
        }
    }
    // A detail of the sides' own leaves the other faces as they were.
    if side_set {
        drawn.top = drawn.top.or_else(|| plain.side.clone());
        drawn.bottom = drawn.bottom.or(plain.side);
    }
    drawn
}

/// The images of a `MaterialVariant` or `TerrainDetail`, at its `StudsPerTile` and in its
/// `MaterialPattern`, if it names any. With no `ColorMap` the ground is its slot's
/// colour alone under the other maps.
fn variant_image(model: &DataModel, id: InstanceId) -> Option<TerrainImage> {
    let of = model.read(id);
    let name = of.asset("ColorMapContent").or_else(|| {
        let name = of.text("ColorMap").filter(|name| !name.is_empty());
        name.map(shared)
    });
    let maps = crate::look::maps(of);
    let any = [&maps.normal, &maps.roughness, &maps.metalness, &maps.glow];
    if name.is_none() && any.into_iter().all(Option::is_none) {
        return None;
    }
    let studs = of.number("StudsPerTile", 10.0);
    Some(TerrainImage {
        name,
        studs: if studs > 0.0 { studs } else { 10.0 },
        tiling: match of.item_name("MaterialPattern").as_deref() {
            Some("Organic") => TerrainTiling::Organic,
            _ => TerrainTiling::Regular,
        },
        normal: maps.normal,
        roughness: maps.roughness,
        metalness: maps.metalness,
        glow: maps.glow,
        light: maps.light,
    })
}

/// The `MaterialVariant` that overrides a base material, by the number of its
/// `Enum.Material` item: the one `MaterialService`'s property for the material names,
/// such as `GrassName`, if there is one of that name and base material.
pub fn base_override(model: &DataModel, base: u32) -> Option<InstanceId> {
    let service = model.service(material::SERVICE)?;
    let item = model
        .class_db()
        .enum_item("Material", EnumKey::Number(base))?;
    let name = model.read(service).text(&format!("{}Name", item.name))?;
    find_variant(model, base, &name)
}

/// The terrain's grass, or `None` where `Decoration` is off: `GrassLength`, held to
/// 0.1 to 1, and `Workspace.GlobalWind`.
pub fn grass(model: &DataModel, id: InstanceId) -> Option<Grass> {
    let of = model.read(id);
    if !of.flag("Decoration", true) {
        return None;
    }
    Some(Grass {
        length: of
            .number("GrassLength", Grass::default().length)
            .clamp(0.1, 1.0),
        wind: wind(model),
    })
}

fn water(model: &DataModel, id: InstanceId) -> Water {
    let plain = Water::default();
    let of = model.read(id);
    Water {
        color: crate::color(of, "WaterColor", plain.color),
        transparency: of.number_or_infinite("WaterTransparency", plain.transparency),
        reflectance: of.number("WaterReflectance", plain.reflectance),
        wave_size: of.number("WaterWaveSize", plain.wave_size),
        wave_speed: of.number("WaterWaveSpeed", plain.wave_speed),
    }
}
