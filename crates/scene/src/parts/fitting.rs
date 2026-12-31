//! Makes the meshes that [fitted parts](super::worn) are drawn as, once what each is made
//! of has come. The [feed](crate::images::ImageFeed) fetches that and gives the renderer
//! what comes of it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use placewright_core::made::{Made as GameMeshes, SCHEME};
use placewright_core::value::CFrame;
use placewright_mesh::{
    fit, is_plain, AutoSkin, Cage, FitMap, Frame, Garment, Keeps, Layer, Limb, Mesh,
};
use placewright_mesh::{Reshape, Stretch, Transfer};

use super::recipe::{CageOf, Outfit, Recipe, Shape};
use super::worn::Worn;

/// Something a fitted mesh is made of, as it came.
#[derive(Clone)]
pub(crate) enum Piece {
    Mesh(Arc<Mesh>),
    /// How wide and high an image is, and the red of its pixels.
    Red(usize, usize, Arc<Vec<u8>>),
    /// It cannot be had.
    Gone,
    /// The [helpers](crate::helpers) hold it.
    Away,
}

/// Something to fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Fetch {
    Mesh,
    Image,
}

/// Work that makes a mesh, to be done anywhere. `None` for one that cannot be made.
pub(crate) type Work = Box<dyn FnOnce() -> Option<Mesh> + Send>;

/// How many meshes that nothing shows any more are kept, with what they are made of, for
/// when the same look is wanted again: a player goes back and forth between a few.
const MOST_IDLE: usize = 32;

/// How far one fitted mesh is.
struct Making {
    recipe: Rc<Recipe>,
    is_due: bool,
    /// Whether the renderer has it, or was told that it cannot be made.
    given: Option<bool>,
    /// Whether nothing shows it now.
    is_idle: bool,
    /// The meshes of the running game it was made of, and which putting of each.
    of_game: Vec<(Arc<str>, Option<u64>)>,
}

#[derive(Default)]
pub(crate) struct Fitting {
    worn: Rc<Worn>,
    revision: Option<u64>,
    recipes: HashMap<Arc<str>, Rc<Recipe>>,
    pieces: HashMap<Arc<str>, Piece>,
    making: HashMap<Arc<str>, Making>,
    /// The idle ones, from the one longest so.
    idle: VecDeque<Arc<str>>,
    /// What the helpers hold and nothing needs any more.
    let_go: Vec<Arc<str>>,
}

impl Fitting {
    /// Takes what is fitted now from the tree. Gives the names of the meshes let go of, or
    /// `None` if all is as it was.
    pub fn follow(&mut self, worn: Rc<Worn>) -> Option<Vec<Arc<str>>> {
        if Rc::ptr_eq(&worn, &self.worn) && self.revision == Some(worn.revision()) {
            return None;
        }
        self.revision = Some(worn.revision());
        self.recipes = worn.recipes();
        self.worn = worn;
        let (recipes, idle) = (&self.recipes, &mut self.idle);
        let mut gone = Vec::new();
        self.making.retain(|name, making| {
            let is_idle = !recipes.contains_key(name);
            if is_idle && making.given != Some(true) {
                gone.push(name.clone());
                return false;
            }
            if is_idle != making.is_idle {
                making.is_idle = is_idle;
                if is_idle {
                    idle.push_back(name.clone());
                } else {
                    idle.retain(|one| one != name);
                    // The tree has forgotten it.
                    self.worn.made(name, true);
                }
            }
            true
        });
        while self.idle.len() > MOST_IDLE {
            let Some(name) = self.idle.pop_front() else {
                break;
            };
            self.making.remove(&name);
            gone.push(name);
        }
        let kept = self.making.values().map(|making| &making.recipe);
        let needed: HashSet<&Arc<str>> = recipes
            .values()
            .chain(kept)
            .flat_map(|recipe| recipe.meshes().into_iter().chain(recipe.images()))
            .collect();
        let let_go = &mut self.let_go;
        self.pieces.retain(|name, piece| {
            let keeps = needed.contains(name);
            if !keeps && matches!(piece, Piece::Away) {
                let_go.push(name.clone());
            }
            keeps
        });
        Some(gone)
    }

    /// What the helpers held of what is needed no more, since it was last asked.
    pub fn let_go(&mut self) -> Vec<Arc<str>> {
        std::mem::take(&mut self.let_go)
    }

    /// Hears that the helpers hold nothing any more. Gives what has to be fetched again.
    pub fn lose(&mut self) -> Vec<(Arc<str>, Fetch)> {
        self.pieces.retain(|_, piece| !matches!(piece, Piece::Away));
        let mut wanted: Vec<(Arc<str>, Fetch)> = Vec::new();
        for making in self.making.values() {
            for (piece, fetch) in fetched(&making.recipe) {
                if !self.pieces.contains_key(&piece) && !wanted.contains(&(piece.clone(), fetch)) {
                    wanted.push((piece, fetch));
                }
            }
        }
        wanted
    }

    /// Hears that the renderer is another, which has no mesh yet: those that show are made
    /// again, from the pieces kept of them, and the idle ones when they next show.
    pub fn renew(&mut self) {
        self.idle.clear();
        self.making.retain(|_, making| {
            making.given = None;
            making.is_due = true;
            !making.is_idle
        });
    }

    /// Has a mesh made again.
    pub fn again(&mut self, name: &str) {
        if let Some(making) = self.making.get_mut(name) {
            making.is_due = true;
        }
    }

    /// Whether a piece has come and is still of use.
    pub fn has(&self, piece: &Arc<str>) -> bool {
        self.pieces.contains_key(piece)
    }

    /// Begins on the meshes that are new since it was last asked, whether or not a
    /// picture shows them yet. Gives what has to be fetched for them.
    pub fn begin(&mut self) -> Vec<(Arc<str>, Fetch)> {
        let mut wanted = Vec::new();
        for (name, recipe) in &self.recipes {
            if self.making.contains_key(name) {
                continue;
            }
            let pieces = fetched(recipe);
            wanted.extend(pieces.filter(|(piece, _)| !self.pieces.contains_key(piece)));
            let making = Making {
                recipe: recipe.clone(),
                is_due: true,
                given: None,
                is_idle: false,
                of_game: Vec::new(),
            };
            self.making.insert(name.clone(), making);
        }
        wanted
    }

    pub fn take(&mut self, name: &str, piece: Piece) {
        self.pieces.insert(name.into(), piece);
    }

    /// Whether a picture still wants what was made.
    pub fn wants(&self, name: &str) -> bool {
        self.making.contains_key(name)
    }

    /// How many meshes are still to be made.
    pub fn due(&self) -> usize {
        self.making.values().filter(|making| making.is_due).count()
    }

    /// Hears that the renderer has a mesh, or that it cannot be made.
    pub fn given(&mut self, name: &str, is_there: bool) {
        if let Some(making) = self.making.get_mut(name) {
            making.given = Some(is_there);
            if !making.is_idle {
                self.worn.made(name, is_there);
            }
        }
    }

    /// The next mesh to make: one whose pieces are all here, or one of a mesh that a
    /// script has edited since.
    pub fn next(&mut self, game: &GameMeshes) -> Option<(Arc<str>, Rc<Recipe>)> {
        for (name, making) in self.making.iter_mut().filter(|(_, one)| !one.is_idle) {
            let edited = |(mesh, serial): &(Arc<str>, Option<u64>)| game.serial(mesh) != *serial;
            making.is_due |= making.of_game.iter().any(edited);
            let mut needed = fetched(&making.recipe);
            if !making.is_due || needed.any(|(piece, _)| !self.pieces.contains_key(&piece)) {
                continue;
            }
            making.is_due = false;
            let of_game = made_of(&making.recipe).map(|mesh| (mesh.clone(), game.serial(mesh)));
            making.of_game = of_game.collect();
            return Some((name.clone(), making.recipe.clone()));
        }
        None
    }

    /// The work of a mesh whose pieces are all here.
    pub fn work(&self, recipe: &Recipe, game: &GameMeshes) -> Work {
        let find = |piece: &Arc<str>| {
            let of_game = || {
                let bytes = game.file(piece)?;
                let mesh = placewright_mesh::read(&bytes).ok()?;
                Some(Piece::Mesh(Arc::new(mesh)))
            };
            let here = self.pieces.get(piece).cloned();
            Some(here.or_else(of_game).unwrap_or(Piece::Gone))
        };
        work(recipe, &find).unwrap_or_else(|| Box::new(|| None))
    }
}

/// The meshes of the running game that a recipe names.
pub(crate) fn made_of(recipe: &Recipe) -> impl Iterator<Item = &Arc<str>> {
    let meshes = recipe.meshes().into_iter();
    meshes.filter(|mesh| mesh.starts_with(SCHEME))
}

/// What has to be fetched for a recipe. A mesh the running game made is in its tree.
fn fetched(recipe: &Recipe) -> impl Iterator<Item = (Arc<str>, Fetch)> + '_ {
    let meshes = recipe.meshes().into_iter();
    let meshes = meshes.filter(|mesh| !mesh.starts_with(SCHEME));
    let meshes = meshes.map(|mesh| (mesh.clone(), Fetch::Mesh));
    meshes.chain(recipe.images().map(|image| (image.clone(), Fetch::Image)))
}

fn frame(at: &CFrame) -> Frame {
    Frame {
        position: at.position,
        rotation: at.rotation,
    }
}

/// Finds a piece. `None` while it has still to come.
pub(crate) type Find<'a> = &'a dyn Fn(&Arc<str>) -> Option<Piece>;

/// A mesh, or `None` inside for one that cannot be had.
fn mesh(find: Find<'_>, name: &Arc<str>) -> Option<Option<Arc<Mesh>>> {
    Some(match find(name)? {
        Piece::Mesh(mesh) => Some(mesh),
        _ => None,
    })
}

fn stretch(mesh: &Mesh, shape: &Shape) -> Stretch {
    match shape.edited {
        Some((size, middle)) => Stretch {
            by: [0, 1, 2].map(|axis| {
                if size[axis] > 0.0 {
                    shape.size[axis] / size[axis]
                } else {
                    1.0
                }
            }),
            middle,
        },
        None => Stretch::to_fill(mesh, shape.size),
    }
}

fn cage(mesh: Arc<Mesh>, of: &CageOf, by: [f32; 3]) -> Cage {
    Cage {
        mesh,
        origin: frame(&of.origin),
        by,
    }
}

/// The work of a recipe, or `None` while a piece of it has still to come.
pub(crate) fn work(recipe: &Recipe, find: Find<'_>) -> Option<Work> {
    match recipe {
        Recipe::Worn(outfit) => dressing(outfit, find),
        Recipe::Reshaped { shape, from, to } => {
            let own = mesh(find, &shape.mesh)?;
            let cages = [(from, mesh(find, &from.mesh)?), (to, mesh(find, &to.mesh)?)];
            let Some(own) = own else {
                return Some(Box::new(|| None));
            };
            let stretch = stretch(&own, shape);
            let [Some(from), Some(to)] = cages.map(|(of, mesh)| Some(cage(mesh?, of, stretch.by)))
            else {
                return Some(Box::new(|| None));
            };
            Some(Box::new(move || {
                Some(Reshape::new(&from, &to)?.mesh(&own, stretch))
            }))
        }
        Recipe::Transferred {
            shape,
            cage: of,
            reference,
            bounds,
            lift,
        } => {
            let own = mesh(find, &shape.mesh)?;
            let round = mesh(find, &of.mesh)?;
            let drawn_for = match reference {
                Some(name) => Some(mesh(find, name)?),
                None => None,
            };
            let (Some(own), Some(round), None | Some(Some(_))) = (own, round, &drawn_for) else {
                return Some(Box::new(|| None));
            };
            let stretch = stretch(&own, shape);
            let round = cage(round, of, stretch.by);
            let (bounds, lift) = (*bounds, *lift);
            Some(Box::new(move || {
                let drawn_for = drawn_for.flatten();
                let made = Transfer::new(&own, stretch, &round, drawn_for.as_deref(), bounds);
                Some(made.ok()?.lifted(lift))
            }))
        }
    }
}

fn dressing(outfit: &Outfit, find: Find<'_>) -> Option<Work> {
    // Everything is asked after before anything is given up.
    for name in outfit
        .layers
        .iter()
        .flat_map(|layer| [&layer.shape.mesh, &layer.inner.mesh, &layer.outer.mesh])
    {
        find(name)?;
    }
    let mut limbs = Vec::new();
    for limb in &outfit.limbs {
        let own = match &limb.shape {
            Some(shape) => mesh(find, &shape.mesh)?.map(|mesh| {
                let stretch = stretch(&mesh, shape);
                (mesh, stretch)
            }),
            None => None,
        };
        let by = own.as_ref().map_or([1.0; 3], |(_, stretch)| stretch.by);
        let surface = match &limb.cage {
            Some(of) => mesh(find, &of.mesh)?.map(|mesh| {
                let fills = own.is_none() && is_plain(&mesh);
                cage(mesh, of, if fills { limb.size } else { by })
            }),
            None => None,
        };
        limbs.push(Limb {
            name: limb.name.to_string(),
            rest: frame(&limb.rest),
            size: limb.size,
            cage: surface,
            mesh: own,
            bones: limb.bones.iter().map(|name| name.to_string()).collect(),
        });
    }
    let mut layers = Vec::new();
    let mut garment = None;
    let mut maps = Vec::new();
    for (map, keeps) in outfit.maps.iter().zip([
        Keeps::RotateUniformScale,
        Keeps::UniformScale,
        Keeps::NonUniformScale,
    ]) {
        let Some(name) = map else {
            continue;
        };
        if let Piece::Red(width, height, red) = find(name)? {
            maps.push(FitMap {
                keeps,
                width,
                height,
                red: red.to_vec(),
                axes: outfit.axes,
            });
        }
    }
    for (number, layer) in outfit.layers.iter().enumerate() {
        let own = mesh(find, &layer.shape.mesh)?;
        let inner = mesh(find, &layer.inner.mesh)?;
        let outer = mesh(find, &layer.outer.mesh)?;
        let (Some(own), Some(inner), Some(outer)) = (own, inner, outer) else {
            if number == outfit.own {
                return Some(Box::new(|| None));
            }
            // One that hangs unfitted lifts nothing.
            continue;
        };
        let stretch = stretch(&own, &layer.shape);
        if number == outfit.own {
            garment = Some(Garment {
                mesh: own,
                stretch,
                layer: layers.len(),
                bind: frame(&outfit.bind),
                shrink: outfit.shrink,
                auto_skin: match outfit.auto_skin {
                    1 => AutoSkin::Preserve,
                    2 => AutoSkin::Override,
                    _ => AutoSkin::Off,
                },
                bones: outfit.bones.iter().map(|name| name.to_string()).collect(),
                maps: std::mem::take(&mut maps),
                shaping: outfit.shaping,
            });
        }
        layers.push(Layer {
            at: frame(&layer.at),
            inner: cage(inner, &layer.inner, stretch.by),
            outer: cage(outer, &layer.outer, stretch.by),
            puffiness: layer.puffiness,
        });
    }
    let garment = garment?;
    Some(Box::new(move || fit(&limbs, &layers, &garment)))
}
