//! The meshes parts collide as, fetched from the game's pack as parts that need them
//! come. Until one has come its parts collide as their boxes.

use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use placewright_core::made::Made;
use placewright_core::DataModel;
use placewright_pack::ids::Form;
use placewright_pack::{Loaded, Loader};
use placewright_physics::{are_cuts, read_cuts, CutMesh, Fit, MeshShape};

use crate::World;

/// Work the feed hands its host to run away from its steps.
pub type Job = Box<dyn FnOnce() + Send>;

/// What a host runs a [`Job`] with.
pub type Runner = Box<dyn Fn(Job)>;

/// The most meshes cut at once by a [`Runner`].
const AT_ONCE: usize = 4;

/// The most meshes whose hulls the pack has that are given in one run.
const KEPT_AT_ONCE: usize = 4;

/// The hulls of one mesh, or why it cannot be read.
pub type Cut = Result<Vec<(Fit, CutMesh)>, String>;

/// Reads a mesh file and cuts it as closely as each of `fits` says.
pub fn cut_mesh(bytes: &[u8], fits: impl IntoIterator<Item = Fit>) -> Cut {
    let mesh = placewright_mesh::read(bytes).map_err(|error| error.to_string())?;
    let corners: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.position).collect();
    let shape = MeshShape {
        corners: &corners,
        triangles: &mesh.triangles,
    };
    let fits = fits.into_iter();
    Ok(fits.map(|fit| (fit, CutMesh::new(shape, fit))).collect())
}

/// A mesh that is asked for.
#[derive(Default)]
struct Asked {
    /// Whether a part is to collide as it.
    collides: bool,
    /// Whether its file is asked for, and not only the hulls the pack may have of it.
    file: bool,
    /// How many of the two have still to come.
    coming: usize,
}

/// Feeds a physics world the meshes its parts collide as.
pub struct MeshFeed {
    loader: Loader,
    /// What has not come yet, or is not yet cut.
    asked: BTreeMap<Rc<str>, Asked>,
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
            self.ask(name, collides);
        }
        self.arrived.extend(self.loader.poll(now));
        for _ in 0..KEPT_AT_ONCE {
            let kept = |came: &Loaded| came.result.as_deref().is_ok_and(are_cuts);
            let is_kept = self.arrived.front().is_some_and(kept);
            if self.cutting.len() < AT_ONCE || is_kept {
                if let Some(warning) = self.take_one(model, world) {
                    return Some(warning);
                }
            }
            if !is_kept {
                break;
            }
        }
        self.give_cut(model, world)
    }

    /// Asks for a mesh: for the hulls the pack may have of it where it is to be collided
    /// as, and for its file where a script wants that.
    fn ask(&mut self, name: Rc<str>, collides: bool) {
        let cutting = self.cutting.iter().any(|(id, _)| *id == name);
        let asked = self.asked.entry(Rc::clone(&name)).or_default();
        asked.collides |= collides;
        if collides && asked.coming == 0 && !cutting {
            asked.coming += 1;
            self.loader.request(&Form::Hulls.of(&name));
        }
        if !collides && !asked.file {
            asked.file = true;
            asked.coming += 1;
            self.loader.request(&name);
        }
    }

    /// Forgets that a mesh is asked for, once all of it has come and is cut.
    fn done(&mut self, id: &str) {
        if self.cutting.iter().any(|(cutting, _)| **cutting == *id) {
            return;
        }
        let is_done = |asked: &Asked| asked.coming == 0;
        if self.asked.get(id).is_some_and(is_done) {
            self.asked.remove(id);
        }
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
        self.done(&id);
        give(model, world, &id, cut)
    }

    /// Takes one mesh that has come: cuts it and gives it to the world, or has it cut.
    fn take_one(&mut self, model: &DataModel, world: &World) -> Option<String> {
        let made = Made::of(model);
        let Loaded { id, result } = self.arrived.pop_front()?;
        let (id, form) = Form::split(&id);
        // One changed for another and back is asked for again.
        let collides = match self.asked.get_mut(id) {
            Some(asked) => {
                asked.coming = asked.coming.saturating_sub(1);
                asked.collides
            }
            None => true,
        };
        let kept = result.as_deref().ok().filter(|bytes| are_cuts(bytes));
        if let Some(cuts) = kept.map(read_cuts) {
            return self.take_kept(model, world, id, cuts.unwrap_or_default());
        }
        if made.is_awaited(id) {
            let came = result.as_ref().map(|bytes| Rc::from(&**bytes));
            made.give(id, came.map_err(|error| error.to_string()));
        }
        let fits = world.borrow().wanted_fits(id);
        // A file a script asked for says nothing that hulls on their way do not.
        if !collides || fits.is_empty() && form.is_none() {
            self.done(id);
            return None;
        }
        let (runner, bytes) = match (&self.runner, result) {
            (Some(runner), Ok(bytes)) => (runner, bytes),
            (_, result) => {
                self.done(id);
                let bytes = result.map_err(|error| error.to_string());
                let cut = bytes.and_then(|bytes| cut_mesh(&bytes, fits));
                return give(model, world, id, cut);
            }
        };
        // It stays asked for until it is given, so it is not asked for again.
        let (sender, coming) = channel();
        runner(Box::new(move || {
            // A feed that is gone wants nothing.
            let _ = sender.send(cut_mesh(&bytes, fits));
        }));
        self.cutting.push((id.into(), coming));
        None
    }

    /// Takes the hulls the pack has of a mesh. For a fit it has none of, the mesh itself
    /// is asked for, to be cut.
    fn take_kept(
        &mut self,
        model: &DataModel,
        world: &World,
        id: &str,
        cuts: Vec<(Fit, CutMesh)>,
    ) -> Option<String> {
        let has = |fit: &Fit| cuts.iter().any(|(cut, _)| cut == fit);
        let all = world.borrow().wanted_fits(id).iter().all(has);
        if !all {
            let asked = self.asked.entry(id.into()).or_default();
            asked.collides = true;
            if !std::mem::replace(&mut asked.file, true) {
                asked.coming += 1;
                self.loader.request(id);
            }
        }
        self.done(id);
        if cuts.is_empty() {
            return None;
        }
        give(model, world, id, Ok(cuts))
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
