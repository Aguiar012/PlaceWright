//! A renderer on a thread of its own, so that a host's next frame is worked out while the
//! last is drawn.
//!
//! It is a [`Renderer`] like any other: what it is given goes to the renderer behind it in
//! the order it was given in. A host sees two differences. [`render`](Renderer::render)
//! returns before the frame is drawn, telling what became of the one before; and the time a
//! frame takes to draw is spent beside the host's own, so a frame costs the longer of the two
//! and not both.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::{
    Beside, BlockTexture, Clock, Detail, Families, Frame, Image, Left, LiveImage, MapKind,
    ModelMap, ModelMesh, Overlay, PassTimes, Patch, Presented, RenderError, Renderer, Runner,
};

/// The most images and meshes given that wait to be taken in before a host is told that
/// there is no [room](Renderer::has_room) for more, and before giving another waits.
const WAITING: usize = 2;

/// How often a host's budget is asked whether there is more time, while the pieces it is for
/// are readied on the other thread.
const ASKED_EVERY: Duration = Duration::from_micros(200);

/// How long the drawing's thread readies pieces at least, in seconds, in a frame whose host
/// has any time for them. The host's budget runs on while the frame before is drawn, so a
/// slow graphics device would otherwise use all of it, every frame.
const READIES_LEAST: f64 = 0.008;

/// The share of the time a display shows a picture in which the host and the drawing are to be
/// done one after the other, for the host to wait for the drawing.
const ROOM: f64 = 0.8;

/// How much of a time that was long is forgotten each frame.
const FORGOTTEN: f64 = 0.05;

/// Something for the renderer to do.
type Task = Box<dyn FnOnce(&mut dyn Renderer, &mut Spent) + Send>;

/// What the drawing's thread has spent since the last frame on what it was given.
#[derive(Default)]
struct Spent {
    given: f64,
}

/// What the two threads both look at.
#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    /// Told each time something is done.
    done: Condvar,
}

#[derive(Default)]
struct Now {
    /// Whether a frame waits to be drawn or is being drawn.
    drawing: bool,
    /// Whether that frame has the picture it is drawn to.
    begun: bool,
    /// Whether the picture for the next frame has been waited for.
    next: bool,
    /// The size the window has come to that the renderer has still to be told of.
    size: Option<(u32, u32)>,
    /// How many images and meshes wait to be taken in.
    given: usize,
    /// What became of the last frame drawn, and what it and those before cost the device.
    presented: Option<Presented>,
    device_time: Option<f64>,
    passes: Vec<PassTimes>,
    /// How many pieces of what the last frame needed wait, if that is known, or why it cannot
    /// be drawn.
    left: Option<Left>,
    fault: Option<RenderError>,
    beside: Option<Beside>,
    /// How long the drawing of a frame takes of late, in seconds.
    draws: f64,
    /// Why the drawing has stopped, if it has, which it does by itself only where the renderer
    /// panicked or its device was lost.
    stopped: Option<String>,
}

impl Shared {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes something from the drawing's thread. All it changes goes through here: what is
    /// changed without telling can leave a [wait](Shared::wait) for it waiting for ever.
    fn change<T>(&self, with: impl FnOnce(&mut Now) -> T) -> T {
        let changed = with(&mut self.now());
        self.done.notify_all();
        changed
    }

    /// Waits while `busy` says so and there is still a thread to wait for.
    fn wait(&self, busy: impl Fn(&Now) -> bool) -> MutexGuard<'_, Now> {
        let still = |now: &mut Now| busy(now) && now.stopped.is_none();
        self.done
            .wait_while(self.now(), still)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tells that the drawing has stopped, however it does.
struct Stops(Arc<Shared>);

impl Drop for Stops {
    fn drop(&mut self) {
        self.0.change(|now| {
            now.stopped.get_or_insert_with(|| STOPPED.to_owned());
        });
    }
}

/// `was`, or `now` where that is more; a time that was long is forgotten bit by bit.
fn of_late(was: f64, now: f64) -> f64 {
    now.max(was + (now - was) * FORGOTTEN)
}

/// What is asked of the device about the frames drawn.
#[derive(Default)]
struct Asked {
    times: AtomicBool,
    passes: AtomicBool,
}

/// A renderer that draws on a thread of its own.
pub struct Threaded {
    /// `None` only while this is dropped.
    tasks: Option<Sender<Task>>,
    shared: Arc<Shared>,
    description: String,
    blocks: Families,
    asked: Arc<Asked>,
    clock: Clock,
    /// How long a frame may spend readying beside the host, in seconds, if it does it there.
    readies: Option<f64>,
    /// Whether the next frame is to be readied as it is drawn, and if so whether any piece of
    /// that may be.
    ready: Option<bool>,
    /// How long the display shows a picture, in seconds.
    display: Option<f64>,
    /// When the host last began on a frame, and how long it takes over one of late.
    began: Option<f64>,
    works: f64,
}

impl Threaded {
    /// Moves `renderer` to a thread that `runner` starts, or gives it back where there can be
    /// none. A [`Runner`] runs each job on a thread of its own, and where it cannot start one,
    /// at once and here.
    pub fn new<R: Renderer + Send + 'static>(
        renderer: R,
        runner: &Runner,
        clock: Clock,
    ) -> Result<Threaded, R> {
        let (tasks, todo): (Sender<Task>, Receiver<Task>) = channel();
        let shared = Arc::new(Shared::default());
        let (description, blocks) = (renderer.description(), renderer.takes_blocks());
        let (stops, here) = (Stops(Arc::clone(&shared)), std::thread::current().id());
        let back = Arc::new(Mutex::new(None));
        let given_back = Arc::clone(&back);
        let shared_here = Arc::clone(&shared);
        runner(Box::new(move || {
            // Let go of last, once the renderer is no more.
            let _stops = stops;
            let mut renderer = renderer;
            if std::thread::current().id() == here {
                if let Ok(mut back) = given_back.lock() {
                    *back = Some(renderer);
                }
                return;
            }
            let mut spent = Spent::default();
            for task in todo {
                // What it panicked with is all that tells why, and what the device said before
                // that is often the cause.
                let done = AssertUnwindSafe(|| task(&mut renderer, &mut spent));
                let panic = catch_unwind(done).err().map(|panic| words_of(&*panic));
                let lost = renderer.stopped();
                if panic.is_none() && lost.is_none() {
                    continue;
                }
                let why: Vec<String> = lost.into_iter().chain(panic).collect();
                // Nothing of a device that failed is to be trusted to be let go of cleanly.
                let gone = AssertUnwindSafe(|| drop(renderer));
                let _ = catch_unwind(gone);
                // The host is told once the window is free to be drawn to by another.
                shared_here.change(|now| now.stopped = Some(why.join("; ")));
                return;
            }
        }));
        if let Some(renderer) = back.lock().ok().and_then(|mut back| back.take()) {
            return Err(renderer);
        }
        Ok(Threaded {
            tasks: Some(tasks),
            shared,
            description,
            blocks,
            asked: Arc::default(),
            clock,
            readies: None,
            ready: None,
            display: None,
            began: None,
            works: 0.0,
        })
    }

    fn send(&self, task: impl FnOnce(&mut dyn Renderer, &mut Spent) + Send + 'static) {
        // Where the thread has stopped, `stopped` says so.
        let _ = self.tasks.as_ref().map(|tasks| tasks.send(Box::new(task)));
    }

    fn tell(&self, task: impl FnOnce(&mut dyn Renderer) + Send + 'static) {
        let clock = Arc::clone(&self.clock);
        self.send(move |renderer, spent| {
            let from = clock();
            task(renderer);
            spent.given += clock() - from;
        });
    }

    /// Gives an image or a mesh, waiting while enough others wait.
    fn give(&self, task: impl FnOnce(&mut dyn Renderer) + Send + 'static) {
        self.shared.wait(|now| now.given >= WAITING).given += 1;
        let shared = Arc::clone(&self.shared);
        self.tell(move |renderer| {
            task(renderer);
            shared.change(|now| now.given -= 1);
        });
    }

    /// Asks for something and waits for the answer, calling `meanwhile` now and then.
    /// Nothing where the thread has stopped.
    fn ask<T: Send + 'static>(
        &self,
        task: impl FnOnce(&mut dyn Renderer) -> T + Send + 'static,
        meanwhile: &mut dyn FnMut(),
    ) -> Option<T> {
        let (answer, answered) = channel();
        self.send(move |renderer, _| {
            let _ = answer.send(task(renderer));
        });
        loop {
            match answered.recv_timeout(ASKED_EVERY) {
                Ok(answer) => return Some(answer),
                Err(RecvTimeoutError::Timeout) => meanwhile(),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Why the drawing has stopped, for what waited on it in vain.
    fn why(&self) -> RenderError {
        let why = self.shared.wait(|_| true).stopped.clone();
        RenderError::Graphics(why.unwrap_or_else(|| STOPPED.to_owned()))
    }

    /// Whether the host's work and the drawing fit in the time a picture is shown, one after
    /// the other.
    fn fits(&self, draws: f64) -> bool {
        self.display
            .is_some_and(|display| self.works + draws < ROOM * display)
    }
}

impl Drop for Threaded {
    fn drop(&mut self) {
        // The drawing ends with its last task, and the window outlives what is drawn to it.
        self.tasks = None;
        drop(self.shared.wait(|_| true));
    }
}

/// What is said where the renderer's thread has stopped and nothing tells why.
const STOPPED: &str = "the drawing stopped";

/// What a panic said.
fn words_of(panic: &(dyn std::any::Any + Send)) -> String {
    let said = (panic.downcast_ref::<String>().map(String::as_str))
        .or_else(|| panic.downcast_ref::<&str>().copied());
    said.unwrap_or(STOPPED).to_owned()
}

/// What the drawing of one frame goes by.
struct Job {
    frame: Frame,
    /// Whether it is to be readied first, and if so whether any piece of that may be, and for
    /// how many seconds.
    ready: Option<(bool, f64)>,
    shared: Arc<Shared>,
    asked: Arc<Asked>,
    clock: Clock,
}

impl Job {
    /// Readies and draws the frame on the drawing's thread, and tells what came of it.
    fn run(self, renderer: &mut dyn Renderer, spent: &mut Spent) {
        let Job {
            frame,
            ready,
            shared,
            asked,
            clock,
        } = self;
        let start = clock();
        let readied = ready.map(|(any, most)| {
            // One piece at least, as a slow machine must come to the end of it too.
            let mut first = true;
            renderer.prepare(&frame, &mut || {
                any && (std::mem::take(&mut first) || clock() - start < most)
            })
        });
        let ready = clock();
        renderer.acquire();
        shared.change(|now| now.begun = true);
        let begun = clock();
        let presented = renderer.render(&frame);
        // Let go of before the host is told, which may then change what it holds of it
        // without making a copy.
        drop(frame);
        let drawn = clock();
        let device_time = (asked.times.load(Ordering::Relaxed))
            .then(|| renderer.device_time())
            .flatten();
        let passes = if asked.passes.load(Ordering::Relaxed) {
            renderer.pass_times()
        } else {
            Vec::new()
        };
        let given = std::mem::take(&mut spent.given);
        let work = vec![
            ("taking in", given),
            ("readying", ready - start),
            ("draw", drawn - begun),
        ];
        shared.change(|now| {
            now.drawing = false;
            now.presented = Some(presented);
            now.device_time = device_time;
            now.passes.extend(passes);
            now.draws = of_late(now.draws, work.iter().map(|(_, took)| took).sum());
            match readied {
                Some(Ok(left)) => now.left = Some(left),
                Some(Err(fault)) => now.fault = Some(fault),
                None => {}
            }
        });
        // The wait for the display is over with by the time the next frame comes.
        let from = clock();
        renderer.acquire();
        let waited = begun - ready + clock() - from;
        shared.change(|now| {
            now.next = true;
            now.beside = Some(Beside { work, waited });
        });
    }
}

impl Renderer for Threaded {
    /// Sizes that come while the drawing is busy are told as the last of them: making the
    /// picture anew takes a while, and a window that is dragged has many.
    fn resize(&mut self, width: u32, height: u32) {
        let waits = self.shared.now().size.replace((width, height)).is_some();
        if waits {
            return;
        }
        let shared = Arc::clone(&self.shared);
        self.tell(move |renderer| {
            let size = shared.change(|now| now.size.take());
            if let Some((width, height)) = size {
                renderer.resize(width, height);
            }
        });
    }

    fn set_image(&mut self, name: &str, image: &Image) {
        let (name, image) = (name.to_owned(), image.clone());
        self.give(move |renderer| renderer.set_image(&name, &image));
    }

    fn takes_blocks(&self) -> Families {
        self.blocks
    }

    fn set_block_image(&mut self, name: &str, image: BlockTexture) {
        let name = name.to_owned();
        self.give(move |renderer| renderer.set_block_image(&name, image));
    }

    fn set_mesh(&mut self, name: &str, mesh: Option<ModelMesh>) {
        let name = name.to_owned();
        self.give(move |renderer| renderer.set_mesh(&name, mesh));
    }

    fn set_map(&mut self, name: &str, kind: MapKind, map: Option<ModelMap>) {
        let name = name.to_owned();
        self.give(move |renderer| renderer.set_map(&name, kind, map));
    }

    fn patch_image(&mut self, name: &str, live: &LiveImage, patches: &[Patch]) {
        let (name, live, patches) = (name.to_owned(), live.outline(), patches.to_vec());
        self.tell(move |renderer| renderer.patch_image(&name, &live, &patches));
    }

    fn forget(&mut self, name: &str) {
        let name = name.to_owned();
        self.tell(move |renderer| renderer.forget(&name));
    }

    fn has_room(&self) -> bool {
        self.shared.now().given < WAITING
    }

    fn set_display(&mut self, period: Option<f64>) {
        self.display = period;
    }

    /// Waits until the last frame is being drawn, so that the host's next is worked out
    /// beside that; or, where both fit in the time the display shows a picture, until there is
    /// a picture for the next, so that what the host then reads is as new as can be.
    fn acquire(&mut self) -> bool {
        let presented = {
            let fits = self.fits(self.shared.now().draws);
            let now = self.shared.wait(|now| {
                let given = now.presented.is_some() || now.drawing;
                match fits {
                    true => given && !now.next,
                    false => now.drawing && !now.begun,
                }
            });
            now.presented
        };
        self.began = Some((self.clock)());
        presented != Some(Presented::Skipped)
    }

    fn render(&mut self, frame: &Frame) -> Presented {
        self.show(frame.clone())
    }

    /// Gives the frame to be drawn, waiting only while the last still is, and says what became
    /// of the last.
    fn show(&mut self, frame: Frame) -> Presented {
        if let Some(began) = self.began.take() {
            self.works = of_late(self.works, (self.clock)() - began);
        }
        let last = {
            let mut now = self.shared.wait(|now| now.drawing);
            now.drawing = true;
            now.begun = std::mem::take(&mut now.next);
            now.presented
        };
        let job = Job {
            frame,
            ready: self.ready.take().zip(self.readies),
            shared: Arc::clone(&self.shared),
            asked: Arc::clone(&self.asked),
            clock: Arc::clone(&self.clock),
        };
        self.send(move |renderer, spent| job.run(renderer, spent));
        last.unwrap_or(Presented::Yes)
    }

    fn ready_beside(&mut self, seconds: Option<f64>) {
        self.readies = seconds;
    }

    fn prepare(
        &mut self,
        frame: &Frame,
        more: &mut dyn FnMut() -> bool,
    ) -> Result<Left, RenderError> {
        if self.readies.is_some() {
            self.ready = Some(more());
            let mut now = self.shared.now();
            if now.stopped.is_some() {
                return Ok(Left::UNKNOWN);
            }
            return match now.fault.take() {
                Some(fault) => Err(fault),
                None => Ok(now.left.unwrap_or(Left::UNKNOWN)),
            };
        }
        let any = more();
        let enough = Arc::new(AtomicBool::new(!any));
        let (frame, told) = (frame.clone(), Arc::clone(&enough));
        let clock = Arc::clone(&self.clock);
        let answer = self.ask(
            move |renderer| {
                let start = clock();
                // One piece at least, as a slow machine must come to the end of it too.
                let mut first = true;
                renderer.prepare(&frame, &mut || {
                    any && (std::mem::take(&mut first)
                        || !told.load(Ordering::Relaxed)
                        || clock() - start < READIES_LEAST)
                })
            },
            &mut || {
                if !more() {
                    enough.store(true, Ordering::Relaxed);
                }
            },
        );
        let Some(answer) = answer else {
            return Ok(Left::UNKNOWN);
        };
        let left = answer?;
        self.shared.now().left = Some(left);
        Ok(left)
    }

    fn set_detail(&mut self, detail: Detail) {
        self.tell(move |renderer| renderer.set_detail(detail));
    }

    fn device_time(&mut self) -> Option<f64> {
        self.asked.times.store(true, Ordering::Relaxed);
        self.shared.now().device_time
    }

    fn finish(&mut self) {
        self.ask(|renderer| renderer.finish(), &mut || {});
    }

    fn pass_times(&mut self) -> Vec<PassTimes> {
        self.asked.passes.store(true, Ordering::Relaxed);
        std::mem::take(&mut self.shared.now().passes)
    }

    fn beside(&mut self) -> Option<Beside> {
        self.shared.now().beside.take()
    }

    fn stopped(&self) -> Option<String> {
        self.shared.now().stopped.clone()
    }

    fn lose(&mut self, panics: bool) {
        self.tell(move |renderer| renderer.lose(panics));
    }

    fn capture(&mut self, frame: &Frame) -> Result<Image, RenderError> {
        let frame = frame.clone();
        self.ask(move |renderer| renderer.capture(&frame), &mut || {})
            .unwrap_or_else(|| Err(self.why()))
    }

    fn description(&self) -> String {
        self.description.clone()
    }

    fn set_gui_glyphs(
        &mut self,
        size: [u32; 2],
        at: [u32; 2],
        width: u32,
        height: u32,
        coverage: &[u8],
    ) {
        let coverage = coverage.to_vec();
        self.tell(move |renderer| renderer.set_gui_glyphs(size, at, width, height, &coverage));
    }

    fn set_overlay_image(&mut self, id: u64, at: Option<[u32; 2]>, image: &Image) {
        let image = image.clone();
        self.tell(move |renderer| renderer.set_overlay_image(id, at, &image));
    }

    fn set_overlay(&mut self, overlay: Overlay) {
        self.tell(move |renderer| renderer.set_overlay(overlay));
    }
}

#[cfg(test)]
// They start threads and wait on them.
#[allow(clippy::disallowed_methods, clippy::disallowed_types)]
mod tests {
    use super::*;
    use crate::{Camera, Color, Lighting, WgpuRenderer};

    /// What moves to the thread, and what goes to it.
    #[test]
    fn the_renderer_and_a_frame_may_go_to_another_thread() {
        fn goes<T: Send>() {}
        goes::<WgpuRenderer>();
        goes::<Frame>();
    }

    /// Runs each job on a thread of its own.
    fn runner() -> Runner {
        Box::new(|job| drop(std::thread::spawn(job)))
    }

    #[allow(clippy::disallowed_types)]
    fn clock() -> Clock {
        let from = std::time::Instant::now();
        Arc::new(move || from.elapsed().as_secs_f64())
    }

    /// The longest a test may take: far more than any needs on a busy machine.
    const LONGEST: Duration = Duration::from_secs(60);

    /// Runs a test that waits on another thread, and fails it where it takes too long. The
    /// test says what it is about to wait for, for the failure to tell.
    fn bounded(test: impl FnOnce(&dyn Fn(&'static str)) + Send + 'static) {
        let waited = Arc::new(Mutex::new("the test to begin"));
        let (ends, ended) = channel::<()>();
        let told = Arc::clone(&waited);
        let thread = std::thread::spawn(move || {
            // Let go of however the test ends.
            let _ends = ends;
            test(&|what| *told.lock().unwrap() = what);
        });
        if ended.recv_timeout(LONGEST) == Err(RecvTimeoutError::Timeout) {
            panic!("waited {LONGEST:?} for {}", waited.lock().unwrap());
        }
        if let Err(panic) = thread.join() {
            std::panic::resume_unwind(panic);
        }
    }

    fn threaded(notes: &Notes) -> Threaded {
        Threaded::new(notes.clone(), &runner(), clock())
            .ok()
            .unwrap()
    }

    /// Notes what it is asked to do, and takes a while over a frame.
    #[derive(Clone, Default)]
    struct Notes(Arc<Mutex<Vec<String>>>);

    impl Notes {
        fn note(&self, what: impl Into<String>) {
            self.0.lock().unwrap().push(what.into());
        }
    }

    impl Renderer for Notes {
        fn resize(&mut self, width: u32, _: u32) {
            self.note(format!("resize {width}"));
        }
        fn set_image(&mut self, name: &str, _: &Image) {
            self.note(format!("image {name}"));
        }
        fn set_mesh(&mut self, name: &str, _: Option<ModelMesh>) {
            assert_ne!(name, "bad");
            self.note(format!("mesh {name}"));
        }
        fn forget(&mut self, name: &str) {
            self.note(format!("forget {name}"));
        }
        fn render(&mut self, frame: &Frame) -> Presented {
            std::thread::sleep(Duration::from_millis(30));
            self.note(format!("render {}", frame.time));
            Presented::Skipped
        }
        fn prepare(
            &mut self,
            _: &Frame,
            more: &mut dyn FnMut() -> bool,
        ) -> Result<Left, RenderError> {
            let mut made = 0;
            while more() {
                made += 1;
                self.note("made");
                std::thread::sleep(Duration::from_millis(1));
            }
            self.note("prepare");
            Ok(Left {
                pipelines: made,
                ground: 0,
            })
        }
        fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
            Err(RenderError::Capture("none".to_owned()))
        }
        fn description(&self) -> String {
            "notes".to_owned()
        }
    }

    fn frame(time: f64) -> Frame {
        Frame {
            clear: Color::BLACK,
            camera: Camera::default(),
            lighting: Lighting::default(),
            blocks: Vec::new().into(),
            highlights: Vec::new(),
            terrain: None,
            time,
            vignette: None,
            gui: Vec::new(),
            viewports: Vec::new(),
            pointer: None,
            effects: None,
            adorns: Vec::new(),
            post: Default::default(),
        }
    }

    fn image() -> Image {
        Image::new(1, 1, vec![255; 4]).unwrap()
    }

    #[test]
    fn all_is_done_in_the_order_it_is_given_in() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            assert_eq!(renderer.description(), "notes");
            waits_for("room for a third image");
            for at in 0..3 {
                renderer.set_image(&format!("a{at}"), &image());
            }
            renderer.forget("a0");
            renderer.resize(7, 7);
            assert_eq!(renderer.render(&frame(1.0)), Presented::Yes);
            waits_for("room for a mesh");
            renderer.set_mesh("m", None);
            // The first is still being drawn, and is waited for.
            waits_for("the first frame to be drawn");
            assert_eq!(renderer.render(&frame(2.0)), Presented::Skipped);
            waits_for("the answer to a capture");
            assert!(renderer.capture(&frame(0.0)).is_err());
            waits_for("the drawing to end");
            drop(renderer);
            let done = notes.0.lock().unwrap().join(", ");
            let wanted =
                "image a0, image a1, image a2, forget a0, resize 7, render 1, mesh m, render 2";
            assert_eq!(done, wanted);
        });
    }

    #[test]
    fn of_the_sizes_that_come_during_a_drawing_only_the_last_is_told() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            {
                // The drawing waits for the notes, so it is busy while the sizes come. They
                // are held from before it starts, or it could be over by the first size.
                let _held = notes.0.lock().unwrap();
                renderer.show(frame(1.0));
                for width in 1..9 {
                    renderer.resize(width, 1);
                }
            }
            // The last of them is told before the next frame is given, however the threads run.
            waits_for("the last size to be taken");
            drop(renderer.shared.wait(|now| now.size.is_some()));
            waits_for("the first frame to be drawn");
            renderer.show(frame(2.0));
            renderer.resize(9, 1);
            waits_for("the drawing to end");
            drop(renderer);
            let done = notes.0.lock().unwrap().join(", ");
            assert_eq!(done, "render 1, resize 8, render 2, resize 9");
        });
    }

    #[test]
    fn who_waits_for_a_size_to_be_taken_is_told_that_it_was() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            let held = std::cell::RefCell::new(Some(notes.0.lock().unwrap()));
            // Waits for the notes, and tells nobody that it is done.
            renderer.forget("a");
            renderer.resize(5, 1);
            waits_for("the size to be taken");
            drop(renderer.shared.wait(|now| {
                // The thread may go on from here, but can take the size only once this wait
                // has let go of `now`: when it is waiting to be told.
                drop(held.take());
                now.size.is_some()
            }));
            waits_for("the drawing to end");
            drop(renderer);
            assert_eq!(notes.0.lock().unwrap().join(", "), "forget a, resize 5");
        });
    }

    #[test]
    fn a_renderer_is_given_back_where_no_thread_can_be_started() {
        let here: Runner = Box::new(|job| job());
        let notes = Threaded::new(Notes::default(), &here, clock())
            .err()
            .unwrap();
        assert_eq!(notes.description(), "notes");
    }

    #[test]
    fn the_hosts_budget_stops_what_is_readied() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            // Until the first thing is made, however long that takes.
            waits_for("the first thing to be made");
            let mut more = || notes.0.lock().unwrap().is_empty();
            assert!(renderer.prepare(&frame(0.0), &mut more).unwrap().total() > 0);
            waits_for("the answer to a budget of nothing");
            assert_eq!(
                renderer
                    .prepare(&frame(0.0), &mut || false)
                    .unwrap()
                    .total(),
                0
            );
            waits_for("the drawing to end");
        });
    }

    #[test]
    fn a_slow_drawing_that_outlasts_the_hosts_budget_leaves_time_to_ready_something() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            // The budget is over long before the frame is drawn, and nothing can be
            // readied until it is.
            renderer.show(frame(1.0));
            let mut asked = 0;
            let mut more = || {
                asked += 1;
                asked == 1
            };
            waits_for("the drawing, and then something to be made");
            assert!(renderer.prepare(&frame(2.0), &mut more).unwrap().total() > 0);
            waits_for("the drawing to end");
        });
    }

    #[test]
    fn what_is_readied_beside_the_host_is_told_of_a_frame_later() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            renderer.ready_beside(Some(0.0));
            // Not known yet, and nothing done until the frame is drawn.
            assert_eq!(
                renderer.prepare(&frame(1.0), &mut || true).unwrap().total(),
                1
            );
            assert_eq!(*notes.0.lock().unwrap(), Vec::<String>::new());
            waits_for("the first frame to be finished");
            renderer.show(frame(1.0));
            renderer.finish();
            assert_eq!(
                notes.0.lock().unwrap().join(", "),
                "made, prepare, render 1"
            );
            assert_eq!(renderer.beside().unwrap().work.len(), 3);
            // Nothing of the next may be made.
            assert_eq!(
                renderer
                    .prepare(&frame(2.0), &mut || false)
                    .unwrap()
                    .total(),
                1
            );
            waits_for("the second frame to be finished");
            renderer.show(frame(2.0));
            renderer.finish();
            assert_eq!(
                renderer
                    .prepare(&frame(3.0), &mut || false)
                    .unwrap()
                    .total(),
                0
            );
            let done = notes.0.lock().unwrap().join(", ");
            assert_eq!(done, "made, prepare, render 1, prepare, render 2");
            waits_for("the drawing to end");
        });
    }

    #[test]
    fn a_host_begins_after_the_drawing_where_both_fit() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            // Longer than a busy machine takes over the two.
            renderer.set_display(Some(1000.0));
            renderer.acquire();
            renderer.show(frame(1.0));
            waits_for("the picture for the next frame");
            renderer.acquire();
            assert_eq!(*notes.0.lock().unwrap(), ["render 1"]);
            waits_for("the drawing to end");
        });
    }

    #[test]
    fn a_host_begins_beside_the_drawing_where_both_do_not_fit() {
        bounded(|waits_for| {
            let notes = Notes::default();
            let mut renderer = threaded(&notes);
            renderer.set_display(None);
            renderer.acquire();
            // The drawing cannot end while these are held, so `acquire` must not wait for that.
            let held = notes.0.lock().unwrap();
            renderer.show(frame(1.0));
            waits_for("the drawing to begin, and not to end");
            renderer.acquire();
            assert!(held.is_empty());
            drop(held);
            waits_for("the drawing to end");
        });
    }

    #[test]
    fn a_host_is_told_that_the_drawing_stopped_and_never_waits_for_it() {
        bounded(|waits_for| {
            let mut renderer = threaded(&Notes::default());
            waits_for("a drawing that has stopped");
            renderer.set_mesh("bad", None);
            for _ in 0..4 {
                renderer.set_image("a", &image());
                renderer.render(&frame(0.0));
            }
            // No fault of the picture's: another renderer may draw it.
            let left = renderer.prepare(&frame(0.0), &mut || true);
            assert_eq!(left.unwrap(), Left::UNKNOWN);
            assert!(renderer.capture(&frame(0.0)).is_err());
            renderer.finish();
            renderer.acquire();
            // In the words of what stopped it.
            assert!(renderer.stopped().unwrap().contains("bad"));
        });
    }

    /// A driver that resets, or runs out of memory, takes the device with it in the middle of
    /// a game: the host is told so, whatever the drawing then does.
    #[test]
    fn a_lost_device_is_told_in_words() {
        use crate::device::graphics::{Gpu, Graphics, Instance};
        let Ok(graphics) = pollster::block_on(Graphics::request(&Instance::new(), Gpu::Low)) else {
            assert!(
                std::env::var_os("PLACEWRIGHT_REQUIRE_GRAPHICS").is_none(),
                "no graphics adapter"
            );
            println!("SKIPPED: no graphics adapter");
            return;
        };
        let renderer = WgpuRenderer::attached(graphics.off_screen(64, 64, true));
        bounded(move |waits_for| {
            let mut renderer = Threaded::new(renderer, &runner(), clock()).ok().unwrap();
            waits_for("a frame on a device that works");
            renderer.render(&frame(0.0));
            renderer.finish();
            assert_eq!(renderer.stopped(), None);
            // One lost by the driver tells at once, and one lost by being destroyed as it is
            // next asked after.
            renderer.lose(false);
            waits_for("the drawing to stop");
            while renderer.stopped().is_none() {
                renderer.set_image("a", &image());
                renderer.render(&frame(1.0));
                renderer.acquire();
            }
            let why = renderer.stopped().unwrap();
            println!("{why}");
            assert!(why.starts_with("the graphics device was lost: "), "{why}");
        });
    }
}
