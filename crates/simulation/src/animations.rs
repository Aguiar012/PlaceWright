//! The animations of a game's own, by asset id: read from its pack as something first
//! names each, on a game server and on a client alike.
//!
//! A pack holds an animation as a clip's text, which the engine's own are, or as the
//! instances of a `KeyframeSequence`, a `CurveAnimation` or an
//! `AnimationGraphDefinition` in a tree of their own, which
//! `placewright_place::pack_animation` writes.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_pack::{Loaded, Loader};
use placewright_replication::snapshot;
use placewright_rig::graph::GRAPH_CLASS;
use placewright_rig::{find_animation, read_clip, Clip, SentClip};
use placewright_script::{AnimationAsset, ClipTree, Runtime};

use crate::meshes::Runner;

/// What a clip's text starts with.
const CLIP_TEXT: &[u8] = b"placewright-animation";

/// Reads an animation as a pack holds it.
pub fn read(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<AnimationAsset, String> {
    if bytes.starts_with(CLIP_TEXT) {
        return Ok(read_text(bytes)?.into());
    }
    let (model, instance) = read_tree(bytes, classes)?;
    AnimationAsset::read(&model, instance, Some(tree_of(bytes, classes)))
}

fn read_text(bytes: &[u8]) -> Result<Clip, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
    Clip::parse(text).map_err(|error| error.to_string())
}

/// What makes an animation's instances again each time a script asks for them, which few
/// do.
fn tree_of(bytes: &[u8], classes: &Rc<ClassDb>) -> ClipTree {
    let (bytes, classes) = (Rc::<[u8]>::from(bytes), Rc::clone(classes));
    Rc::new(move || read_tree(&bytes, &classes).ok())
}

/// What a thread of the host's makes of an animation a pack holds.
enum Away {
    /// A clip's text.
    Text(SentClip),
    /// A clip from its instances, and the bytes they were read from.
    Tree(SentClip, Vec<u8>),
    /// A graph, whose values are one thread's own: it is read where it is played.
    Graph(Vec<u8>),
}

type ReadAway = Vec<(String, Result<Away, String>)>;

fn read_away(bytes: Vec<u8>, classes: &Rc<ClassDb>) -> Result<Away, String> {
    if bytes.starts_with(CLIP_TEXT) {
        return Ok(Away::Text(read_text(&bytes)?.into()));
    }
    let (model, instance) = read_tree(&bytes, classes)?;
    Ok(if model.read(instance).is(GRAPH_CLASS) {
        Away::Graph(bytes)
    } else {
        Away::Tree(read_clip(&model, instance).0.into(), bytes)
    })
}

impl Away {
    fn finish(self, classes: &Rc<ClassDb>) -> Result<AnimationAsset, String> {
        match self {
            Away::Text(clip) => Ok(Clip::from(clip).into()),
            Away::Tree(clip, bytes) => Ok(AnimationAsset {
                clip: clip.into(),
                graph: None,
                tree: Some(tree_of(&bytes, classes)),
            }),
            Away::Graph(bytes) => read(&bytes, classes),
        }
    }
}

fn read_tree(bytes: &[u8], classes: &Rc<ClassDb>) -> Result<(DataModel, InstanceId), String> {
    let decode_other = Some(placewright_classdata::wire::decode_other as _);
    let model = snapshot::read_place(bytes, classes, decode_other)?;
    let instance =
        find_animation(&model, model.root()).ok_or("it holds no animation".to_owned())?;
    Ok((model, instance))
}

/// Brings a runtime the animations its scripts name.
#[derive(Default)]
pub struct AnimationFeed {
    loader: Option<Loader>,
    /// Those that have come and are not read yet, the first first.
    come: VecDeque<Loaded>,
    /// What reads them away from the steps, if the host has something that can.
    runner: Option<Runner>,
    /// What is being read there.
    reading: Option<Receiver<ReadAway>>,
}

impl AnimationFeed {
    /// Takes animations from a loader over the game's pack.
    pub fn new(loader: Loader) -> AnimationFeed {
        AnimationFeed {
            loader: Some(loader),
            ..AnimationFeed::default()
        }
    }

    /// Has animations read by `runner`: a long one of many joints takes as long as a frame.
    pub fn with_runner(mut self, runner: Runner) -> AnimationFeed {
        self.runner = Some(runner);
        self
    }

    /// Asks for the animations first named since the last call and hands over those
    /// that have come. `now` is the host's clock in seconds. Reading one takes some
    /// milliseconds, and a game may name fifty at once: with no
    /// [runner](Self::with_runner) it reads one, and another for as long as `more` says so,
    /// and leaves the rest for the next call. With no pack, there are none but the engine's
    /// own.
    pub fn run(&mut self, runtime: &Runtime, now: f64, more: &dyn Fn() -> bool) {
        let wanted = runtime.take_wanted_animations();
        let Some(loader) = &mut self.loader else {
            for id in wanted {
                let none = "the game has no file for it".to_owned();
                runtime.animation_loaded(&id, Err(none));
            }
            return;
        };
        for id in wanted {
            loader.request(&id);
        }
        self.come.extend(loader.poll(now));
        if let Some(runner) = &self.runner {
            let come = &mut self.come;
            return run_away(runtime, runner, &mut self.reading, come);
        }
        while let Some(loaded) = self.come.pop_front() {
            let classes = Rc::clone(runtime.model().borrow().class_db());
            let animation = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| read(&bytes, &classes));
            runtime.animation_loaded(&loaded.id, animation);
            if !more() {
                break;
            }
        }
    }
}

/// Hands over the animations that were read away from the steps, and has those that have
/// come since read there, all of them in one piece of work.
fn run_away(
    runtime: &Runtime,
    runner: &Runner,
    reading: &mut Option<Receiver<ReadAway>>,
    come: &mut VecDeque<Loaded>,
) {
    match reading.as_ref().map(Receiver::try_recv) {
        Some(Err(TryRecvError::Empty)) => return,
        Some(Ok(read)) => {
            let classes = Rc::clone(runtime.model().borrow().class_db());
            for (id, away) in read {
                let animation = away.and_then(|away| away.finish(&classes));
                runtime.animation_loaded(&id, animation);
            }
        }
        Some(Err(TryRecvError::Disconnected)) | None => {}
    }
    *reading = None;
    if come.is_empty() {
        return;
    }
    let come = std::mem::take(come);
    let (sender, coming) = channel();
    runner(Box::new(move || {
        thread_local! {
            /// Kept by the thread for the next that come.
            static CLASSES: Rc<ClassDb> = Rc::new(placewright_classdata::class_db());
        }
        let read = come.into_iter().map(|loaded| {
            let bytes = loaded.result.map_err(|error| error.to_string());
            let away = bytes.and_then(|bytes| CLASSES.with(|classes| read_away(bytes, classes)));
            (loaded.id, away)
        });
        // A feed that is gone wants nothing.
        let _ = sender.send(read.collect());
    }));
    *reading = Some(coming);
}
