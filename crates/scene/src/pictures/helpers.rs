//! The slow work of the [feed](super::images::ImageFeed) done where nothing is shared with
//! it but messages, as beside a page in a browser: images decoded, meshes read and garments
//! fitted. The feed's side sends [tasks](Task), and a [`Bench`] on the other does them.

use std::sync::Arc;

use placewright_mesh::{carry_choices, carry_fields, Carry};
use placewright_render::{MapKind, ModelMesh};
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use super::images::Putting;
use super::make::{make, Done, Made, Use};
use crate::parts::fitting::{work, Fetch, Piece};
use crate::parts::recipe::{CageOf, LayerOf, LimbOf, Outfit, Recipe, Shape};
use placewright_core::value::CFrame;

/// What runs a [`Bench`] or several and carries messages to and from them.
pub trait Helpers {
    /// How many there are. It stays the same.
    fn count(&self) -> usize;

    /// Sends one of them a task, to do after those it was sent before, and gives a number
    /// that the answer has. No two tasks have the same.
    fn send(&mut self, which: usize, task: Vec<u8>) -> u64;

    /// The answers that have come. An error where one of them can work no more; none of
    /// them is asked for anything after that.
    fn answers(&mut self) -> Result<Vec<(u64, Vec<u8>)>, String>;
}

/// Something for a bench to do.
#[derive(Clone)]
pub(super) enum Task {
    /// A file to make things of. `file` is as [`make`] takes it.
    Make {
        id: String,
        bytes: Vec<u8>,
        uses: Vec<Use>,
        file: bool,
    },
    /// Something garments are fitted by, to hold until it is let go of.
    Hold {
        id: String,
        bytes: Vec<u8>,
        fetch: Fetch,
    },
    LetGo(Vec<Arc<str>>),
    /// A mesh to make of what the bench holds and of the running game's own meshes.
    Fit {
        name: Arc<str>,
        recipe: Recipe,
        made: Vec<(Arc<str>, Vec<u8>)>,
    },
    /// Another game is begun on, so what was held is let go of.
    Clear,
}

/// How many tasks a helper is given before it has answered, so that it has the next at
/// hand; and how many where they are waited for.
const MOST_OUT: usize = 2;
const MOST_URGENT: usize = 6;

/// The feed's side: which tasks are out.
pub(super) struct Help {
    helpers: Box<dyn Helpers>,
    out: HashMap<u64, Out>,
    /// How many each has to answer.
    busy: Vec<usize>,
    /// What all of them were told, by the numbers the first has it under: what went wrong
    /// with it is said once.
    told: HashSet<u64>,
}

pub(super) struct Out {
    which: usize,
    /// What is done here if the helper never answers.
    pub task: Task,
    pub putting: Putting,
}

impl Help {
    pub fn new(helpers: Box<dyn Helpers>) -> Option<Help> {
        let count = helpers.count();
        let mut help = Help {
            helpers,
            out: HashMap::default(),
            busy: vec![0; count],
            told: HashSet::default(),
        };
        help.tell(&Task::Clear);
        (count > 0).then_some(help)
    }

    /// The helper to give the next task, if one has room. The first is kept for what is
    /// waited for, as an image may hold one for several frames.
    pub fn free(&self, is_urgent: bool) -> Option<usize> {
        let first = usize::from(!is_urgent && self.busy.len() > 1);
        let which = (first..self.busy.len()).min_by_key(|which| self.busy[*which])?;
        let most = if is_urgent { MOST_URGENT } else { MOST_OUT };
        (self.busy[which] < most).then_some(which)
    }

    pub fn give(&mut self, which: usize, task: Task, putting: Putting) {
        let number = self.helpers.send(which, bytes_of(&task));
        self.busy[which] += 1;
        let out = Out {
            which,
            task,
            putting,
        };
        self.out.insert(number, out);
    }

    /// Sends all of them something that is not waited for.
    pub fn tell(&mut self, task: &Task) {
        let bytes = bytes_of(task);
        for which in 0..self.busy.len() {
            let number = self.helpers.send(which, bytes.clone());
            if which == 0 {
                self.told.insert(number);
            }
        }
    }

    pub fn out(&self) -> usize {
        self.out.len()
    }

    /// What has come of the tasks, or `None` for one whose answer cannot be read.
    pub fn answers(
        &mut self,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<(Out, Option<Done>)>, String> {
        let answers = self.helpers.answers()?;
        let known = answers.into_iter().filter_map(|(number, bytes)| {
            if self.told.remove(&number) {
                warnings.extend(done_of(&bytes)?.1);
                return None;
            }
            let out = self.out.remove(&number)?;
            self.busy[out.which] -= 1;
            Some((out, done_of(&bytes)))
        });
        Ok(known.collect())
    }

    /// The tasks that will have no answer.
    pub fn lost(self) -> impl Iterator<Item = Task> {
        self.out.into_values().map(|out| out.task)
    }
}

/// Where a helper works: it does one task after another, and holds what garments are
/// fitted by between them.
#[derive(Default)]
pub struct Bench {
    held: HashMap<Arc<str>, Piece>,
}

impl Bench {
    /// Does a task, and gives the answer to send back.
    pub fn work(&mut self, task: &[u8]) -> Vec<u8> {
        let done = Task::take(&mut &*task).map(|task| self.run(task));
        let mut out = Vec::new();
        if let Some((made, wrong)) = done {
            made.len().put(&mut out);
            for (name, made) in &made {
                name.put(&mut out);
                put_made(made, &mut out);
            }
            wrong.put(&mut out);
        }
        out
    }

    fn run(&mut self, task: Task) -> Done {
        match task {
            Task::Make {
                id,
                bytes,
                uses,
                file,
            } => return make(&id, Ok(bytes), &uses, true, file),
            Task::Hold { id, bytes, fetch } => {
                let (made, wrong) = make(&id, Ok(bytes), &[Use::Piece(fetch)], true, true);
                for (_, made) in made {
                    if let Made::Piece(piece) = made {
                        self.held.insert(id.as_str().into(), piece);
                    }
                }
                return (Vec::new(), wrong);
            }
            Task::LetGo(names) => self.held.retain(|name, _| !names.contains(name)),
            Task::Fit { name, recipe, made } => {
                let of_game = |name: &Arc<str>| {
                    let (_, bytes) = made.iter().find(|(own, _)| own == name)?;
                    let mesh = placewright_mesh::read(bytes).ok()?;
                    Some(Piece::Mesh(Arc::new(mesh)))
                };
                let find = |name: &Arc<str>| {
                    let held = self.held.get(name).cloned();
                    Some(held.or_else(|| of_game(name)).unwrap_or(Piece::Gone))
                };
                let mesh = work(&recipe, &find).and_then(|work| work());
                let mesh = mesh.map(ModelMesh::new);
                return (vec![(name.to_string(), Made::Mesh(mesh))], None);
            }
            Task::Clear => self.held.clear(),
        }
        (Vec::new(), None)
    }
}

fn bytes_of(task: &Task) -> Vec<u8> {
    let mut out = Vec::new();
    task.put(&mut out);
    out
}

fn done_of(mut from: &[u8]) -> Option<Done> {
    let from = &mut from;
    let count = usize::take(from)?;
    let mut made = Vec::new();
    for _ in 0..count {
        made.push((String::take(from)?, take_made(from)?));
    }
    Some((made, Carry::take(from)?))
}

/// What a bench makes. The rest of what there is has no work in it, or stays there.
fn put_made(made: &Made, out: &mut Vec<u8>) {
    match made {
        Made::Image(image) => (0u8.put(out), image.put(out)).1,
        Made::Mesh(mesh) => (1u8.put(out), mesh.put(out)).1,
        Made::Map(kind, map) => (2u8.put(out), kind.put(out), map.put(out)).2,
        Made::Again(used) => (3u8.put(out), used.put(out)).1,
        Made::Blocks(_) | Made::Gone | Made::Piece(_) => 4u8.put(out),
    }
}

fn take_made(from: &mut &[u8]) -> Option<Made> {
    Some(match u8::take(from)? {
        0 => Made::Image(Carry::take(from)?),
        1 => Made::Mesh(Carry::take(from)?),
        2 => Made::Map(Carry::take(from)?, Carry::take(from)?),
        3 => Made::Again(Carry::take(from)?),
        _ => return None,
    })
}

carry_choices!(Fetch { Mesh, Image });

impl Carry for Use {
    fn put(&self, out: &mut Vec<u8>) {
        let (tag, of) = match self {
            Use::Image => (0, 0),
            Use::Mesh => (1, 0),
            Use::Smoothed(degrees) => (2, *degrees),
            Use::Map(kind) => (3, *kind as u8),
            Use::Piece(fetch) => (4, *fetch as u8),
        };
        out.extend([tag, of]);
    }

    fn take(from: &mut &[u8]) -> Option<Use> {
        Some(match u8::take(from)? {
            0 => (Use::Image, u8::take(from)?).0,
            1 => (Use::Mesh, u8::take(from)?).0,
            2 => Use::Smoothed(Carry::take(from)?),
            3 => Use::Map(MapKind::take(from)?),
            4 => Use::Piece(Fetch::take(from)?),
            _ => return None,
        })
    }
}

impl Carry for Task {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Task::Make {
                id,
                bytes,
                uses,
                file,
            } => {
                out.push(0);
                id.put(out);
                bytes.put(out);
                uses.put(out);
                file.put(out);
            }
            Task::Hold { id, bytes, fetch } => {
                out.push(1);
                id.put(out);
                bytes.put(out);
                fetch.put(out);
            }
            Task::LetGo(names) => {
                out.push(2);
                names.put(out);
            }
            Task::Fit { name, recipe, made } => {
                out.push(3);
                name.put(out);
                recipe.put(out);
                made.put(out);
            }
            Task::Clear => out.push(4),
        }
    }

    fn take(from: &mut &[u8]) -> Option<Task> {
        Some(match u8::take(from)? {
            0 => Task::Make {
                id: Carry::take(from)?,
                bytes: Carry::take(from)?,
                uses: Carry::take(from)?,
                file: Carry::take(from)?,
            },
            1 => Task::Hold {
                id: Carry::take(from)?,
                bytes: Carry::take(from)?,
                fetch: Carry::take(from)?,
            },
            2 => Task::LetGo(Carry::take(from)?),
            3 => Task::Fit {
                name: Carry::take(from)?,
                recipe: Carry::take(from)?,
                made: Carry::take(from)?,
            },
            4 => Task::Clear,
            _ => return None,
        })
    }
}

fn put_frame(frame: &CFrame, out: &mut Vec<u8>) {
    (frame.position, frame.rotation).put(out);
}

fn take_frame(from: &mut &[u8]) -> Option<CFrame> {
    let (position, rotation) = Carry::take(from)?;
    Some(CFrame { position, rotation })
}

carry_fields!(Shape { mesh, size, edited });

impl Carry for CageOf {
    fn put(&self, out: &mut Vec<u8>) {
        self.mesh.put(out);
        put_frame(&self.origin, out);
    }

    fn take(from: &mut &[u8]) -> Option<CageOf> {
        Some(CageOf {
            mesh: Carry::take(from)?,
            origin: take_frame(from)?,
        })
    }
}

impl Carry for LimbOf {
    fn put(&self, out: &mut Vec<u8>) {
        self.name.put(out);
        put_frame(&self.rest, out);
        self.size.put(out);
        self.shape.put(out);
        self.cage.put(out);
        self.bones.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<LimbOf> {
        Some(LimbOf {
            name: Carry::take(from)?,
            rest: take_frame(from)?,
            size: Carry::take(from)?,
            shape: Carry::take(from)?,
            cage: Carry::take(from)?,
            bones: Carry::take(from)?,
        })
    }
}

impl Carry for LayerOf {
    fn put(&self, out: &mut Vec<u8>) {
        put_frame(&self.at, out);
        self.shape.put(out);
        self.inner.put(out);
        self.outer.put(out);
        self.puffiness.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<LayerOf> {
        Some(LayerOf {
            at: take_frame(from)?,
            shape: Carry::take(from)?,
            inner: Carry::take(from)?,
            outer: Carry::take(from)?,
            puffiness: Carry::take(from)?,
        })
    }
}

impl Carry for Outfit {
    fn put(&self, out: &mut Vec<u8>) {
        self.limbs.put(out);
        self.layers.put(out);
        self.own.put(out);
        put_frame(&self.bind, out);
        self.shrink.put(out);
        self.auto_skin.put(out);
        self.bones.put(out);
        self.maps.put(out);
        self.axes.put(out);
        self.shaping.put(out);
    }

    fn take(from: &mut &[u8]) -> Option<Outfit> {
        Some(Outfit {
            limbs: Carry::take(from)?,
            layers: Carry::take(from)?,
            own: Carry::take(from)?,
            bind: take_frame(from)?,
            shrink: Carry::take(from)?,
            auto_skin: Carry::take(from)?,
            bones: Carry::take(from)?,
            maps: Carry::take(from)?,
            axes: Carry::take(from)?,
            shaping: Carry::take(from)?,
        })
    }
}

impl Carry for Recipe {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Recipe::Worn(outfit) => {
                out.push(0);
                outfit.put(out);
            }
            Recipe::Reshaped { shape, from, to } => {
                out.push(1);
                shape.put(out);
                from.put(out);
                to.put(out);
            }
            Recipe::Transferred {
                shape,
                cage,
                reference,
                bounds,
                lift,
            } => {
                out.push(2);
                shape.put(out);
                cage.put(out);
                reference.put(out);
                bounds.put(out);
                lift.put(out);
            }
        }
    }

    fn take(from: &mut &[u8]) -> Option<Recipe> {
        Some(match u8::take(from)? {
            0 => Recipe::Worn(Carry::take(from)?),
            1 => Recipe::Reshaped {
                shape: Carry::take(from)?,
                from: Carry::take(from)?,
                to: Carry::take(from)?,
            },
            2 => Recipe::Transferred {
                shape: Carry::take(from)?,
                cage: Carry::take(from)?,
                reference: Carry::take(from)?,
                bounds: Carry::take(from)?,
                lift: Carry::take(from)?,
            },
            _ => return None,
        })
    }
}
