//! The graphics device, made on a thread of its own from the start of the run so the
//! window's first frame does not wait for it, and the threads the renderer makes its
//! pipelines on.
//!
//! The window's surface is made on the thread that runs the window's events, where
//! its handle is to be had; the device is readied to draw to it on the graphics
//! thread.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use placewright_render::{
    Attached, Frame, Gpu, Graphics, Image, Instance, Left, Present, Presented, RenderError,
    Renderer, Runner, WindowSurface,
};
use winit::window::Window;

/// Which device is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Asked {
    /// Which adapter's.
    pub gpu: Gpu,
    pub present: Present,
    /// Whether it is to measure each part of a frame.
    pub timed: bool,
}

/// What the graphics thread sends.
enum Sent {
    /// What the window's surface is made with, as soon as there is one.
    Instance(Instance),
    /// The device, readied to draw to the window; and when the device was made.
    Attached(Box<Attached>, Instant),
}

/// The graphics device, coming from its thread.
pub struct Coming {
    /// What the window's surface is made with, once the thread has sent it.
    instance: Option<Instance>,
    /// Where the window's surface is sent, until it is.
    surface: Option<Sender<(WindowSurface, [u32; 2])>>,
    sent: Receiver<Result<Sent, String>>,
    thread: JoinHandle<()>,
}

/// The device as [`Coming::take`] finds it.
pub enum Taken {
    /// Not yet made.
    Waiting,
    /// Made and readied to draw to the window, and when the device was made.
    Attached(Box<Attached>, Instant),
}

impl Coming {
    /// Starts making the device.
    pub fn start(asked: Asked) -> Result<Coming, String> {
        let Asked {
            gpu,
            present,
            timed,
        } = asked;
        let (surface, given) = mpsc::channel::<(WindowSurface, [u32; 2])>();
        let (send, sent) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("graphics".to_owned())
            .spawn(move || {
                let instance = Instance::new();
                let _ = send.send(Ok(Sent::Instance(instance.clone())));
                let graphics = if timed {
                    pollster::block_on(Graphics::request_timed(&instance, gpu))
                } else {
                    pollster::block_on(Graphics::request(&instance, gpu))
                };
                let at = Instant::now();
                let graphics = match graphics {
                    Ok(graphics) => graphics,
                    Err(error) => {
                        let _ = send.send(Err(error.to_string()));
                        return;
                    }
                };
                // The run may end before a window opens.
                let Ok((surface, [width, height])) = given.recv() else {
                    return;
                };
                let attached = pollster::block_on(graphics.attach(surface, width, height, present));
                let _ = send.send(
                    attached
                        .map(|attached| Sent::Attached(Box::new(attached), at))
                        .map_err(|error| error.to_string()),
                );
            })
            .map_err(|error| format!("cannot start making the graphics device: {error}"))?;
        Ok(Coming {
            instance: None,
            surface: Some(surface),
            sent,
            thread,
        })
    }

    /// Wants no device any more, and waits until the thread has let go of the window's surface.
    pub fn stop(self) {
        let Coming {
            surface,
            sent,
            thread,
            ..
        } = self;
        drop(surface);
        // One that panicked holds nothing either.
        let _ = thread.join();
        drop(sent);
    }

    /// Takes what the thread has sent, making the surface of `window`, for a picture of this
    /// size, once it can.
    pub fn take(&mut self, window: &Arc<Window>, size: [u32; 2]) -> Result<Taken, String> {
        loop {
            match self.sent.try_recv() {
                Ok(Ok(Sent::Instance(instance))) => self.instance = Some(instance),
                Ok(Ok(Sent::Attached(attached, at))) => return Ok(Taken::Attached(attached, at)),
                Ok(Err(error)) => return Err(error),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err("the graphics device could not be made".to_owned())
                }
            }
        }
        if let (Some(instance), Some(_)) = (&self.instance, &self.surface) {
            let surface = instance
                .surface(Arc::clone(window))
                .map_err(|error| error.to_string())?;
            if let Some(sender) = self.surface.take() {
                // A thread that has stopped has sent why.
                let _ = sender.send((surface, size));
            }
        }
        Ok(Taken::Waiting)
    }
}

/// What stands in for the renderer while there is no device: it draws nothing and keeps
/// nothing of what it is given.
pub struct Nowhere;

impl Renderer for Nowhere {
    fn resize(&mut self, _: u32, _: u32) {}

    fn set_image(&mut self, _: &str, _: &Image) {}

    fn render(&mut self, _: &Frame) -> Presented {
        Presented::Skipped
    }

    fn has_room(&self) -> bool {
        false
    }

    fn prepare(&mut self, _: &Frame, _: &mut dyn FnMut() -> bool) -> Result<Left, RenderError> {
        Ok(Left::UNKNOWN)
    }

    fn capture(&mut self, _: &Frame) -> Result<Image, RenderError> {
        Err(RenderError::Capture(
            "the graphics device is being made again".to_owned(),
        ))
    }

    fn description(&self) -> String {
        "nothing".to_owned()
    }
}

/// Runs each of the renderer's jobs on a thread of its own, so pipelines whose
/// shaders the driver compiles are made side by side and away from the frames. A job
/// whose thread cannot be started is run where it is given.
pub fn runner() -> Runner {
    placewright_native::work::runner("graphics work")
}
