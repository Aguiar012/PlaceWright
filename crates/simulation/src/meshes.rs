//! The meshes parts collide as, fetched from the game's pack as parts that need them
//! come. Until one has come its parts collide as their boxes.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use placewright_core::made::Made;
use placewright_core::DataModel;
use placewright_pack::{Loaded, Loader};
use placewright_physics::{CutMesh, Fit, MeshShape};

use crate::World;

/// Work the feed hands its host to run away from its steps.
pub type Job = Box<dyn FnOnce() + Send>;

/// What a host runs a [`Job`] with.
pub type Runner = Box<dyn Fn(Job)>;

/// The most meshes cut at once by a [`Runner`].
const AT_ONCE: usize = 4;

/// The hulls of one mesh, or why it cannot be read.
type Cut = Result<Vec<(Fit, CutMesh)>, String>;

/// Reads a mesh and cuts it as closely as each of `fits` says.
fn cut(bytes: &[u8], fits: impl IntoIterator<Item = Fit>) -> Cut {
    let mesh = placewright_mesh::read(bytes).map_err(|error| error.to_string())?;
    let corners: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let shape = MeshShape {
        corners: &corners,
        triangles: &mesh.triangles,
    };
    let fits = fits.into_iter();
    Ok(fits.map(|fit| (fit, CutMesh::new(shape, fit))).collect())
}

/// Feeds a physics world the meshes its parts collide as.
pub struct MeshFeed {
    loader: Loader,
    /// What has not come yet, and whether a part is to collide as it.
    asked: BTreeMap<Rc<str>, bool>,
    /// What has come and is not yet cut into hulls.
    arrived: VecDeque<Loaded>,
    /// What cuts them away from the steps, if the host has something that can.
    runner: Option<Runner>,
    /// What is being cut there.
    cutting: Vec<(Rc<str>, Receiver<Cut>)>,
}

impl MeshFeed {
    /// Takes meshes from a loader over the game's pack.
    pub fn new(loader: Loader) -> MeshFeed {
        MeshFeed {
            loader,
            asked: BTreeMap::new(),
            arrived: VecDeque::new(),
            runner: None,
            cutting: Vec::new(),
        }
    }

    /// Has meshes cut into hulls by `runner`: a large one takes far longer than a step.
    pub fn with_runner(mut self, runner: Runner) -> MeshFeed {
        self.runner = Some(runner);
        self
    }

    /// Asks for the meshes first needed since the last call and hands over one that has
    /// come: cutting a large one into hulls takes a while, so with no
    /// [runner](Self::with_runner) the next waits for the next call. The host calls it between steps; `now` is its clock in seconds.
    /// Returns a warning for a mesh that cannot be had, whose parts stay boxes.
    pub fn run(&mut self, model: &DataModel, world: &World, now: f64) -> Option<String> {
        let made = Made::of(model);
        let wanted: Vec<Rc<str>> = world.borrow().wanted_meshes().collect();
        // Scripts ask for meshes too, to work on, and for images.
        let by_scripts = made.take_wanted().into_iter().map(|name| (name, false));
        for (name, collides) in wanted
            .into_iter()
            .map(|name| (name, true))
            .chain(by_scripts)
        {
            let collides_too = self.asked.entry(Rc::clone(&name)).or_insert_with(|| {
                self.loader.request(&name);
                false
            });
            *collides_too |= collides;
        }
        self.arrived.extend(self.loader.poll(now));
        if self.cutting.len() < AT_ONCE {
            if let Some(warning) = self.take_one(model, world) {
                return Some(warning);
            }
        }
        self.give_cut(model, world)
    }

    /// Gives the world a mesh that has been cut away from the steps.
    fn give_cut(&mut self, model: &DataModel, world: &World) -> Option<String> {
        let mut done = None;
        for (at, (_, coming)) in self.cutting.iter().enumerate() {
            let cut = match coming.try_recv() {
                Ok(cut) => cut,
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err("it cannot be cut into hulls".to_owned()),
            };
            done = Some((at, cut));
            break;
        }
        let (at, cut) = done?;
        let (id, _) = self.cutting.swap_remove(at);
        self.asked.remove(&id);
        give(model, world, &id, cut)
    }

    /// Takes one mesh that has come: cuts it and gives it to the world, or has it cut.
    fn take_one(&mut self, model: &DataModel, world: &World) -> Option<String> {
        let made = Made::of(model);
        let Loaded { id, result } = self.arrived.pop_front()?;
        // One changed for another and back is asked for again.
        let collides = self.asked.get(id.as_str()).copied().unwrap_or(true);
        if made.is_awaited(&id) {
            let came = result.as_ref().map(|bytes| Rc::from(&**bytes));
            made.give(&id, came.map_err(|error| error.to_string()));
        }
        if !collides {
            self.asked.remove(id.as_str());
            return None;
        }
        let fits = world.borrow().wanted_fits(&id);
        let (runner, bytes) = match (&self.runner, result) {
            (Some(runner), Ok(bytes)) => (runner, bytes),
            (_, result) => {
                self.asked.remove(id.as_str());
                let bytes = result.map_err(|error| error.to_string());
                return give(model, world, &id, bytes.and_then(|bytes| cut(&bytes, fits)));
            }
        };
        // It stays asked for until it is given, so it is not asked for again.
        let (sender, coming) = channel();
        runner(Box::new(move || {
            // A feed that is gone wants nothing.
            let _ = sender.send(cut(&bytes, fits));
        }));
        self.cutting.push((id.as_str().into(), coming));
        None
    }

    /// How many meshes are asked for and not yet handed over.
    pub fn pending(&self) -> usize {
        self.loader.pending() + self.arrived.len() + self.cutting.len()
    }
}

/// Gives the world the hulls of a mesh, or that it has none. Returns the warning to give
/// for one that cannot be had.
fn give(model: &DataModel, world: &World, id: &str, cut: Cut) -> Option<String> {
    let (cuts, warning) = match cut {
        Ok(cuts) => (Some(cuts), None),
        Err(error) => {
            let warning = format!("cannot load the mesh `{id}` to collide as: {error}");
            (None, Some(warning))
        }
    };
    (world.borrow_mut()).give_hulls(model, id, cuts.as_deref());
    warning
}
