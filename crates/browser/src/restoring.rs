//! A graphics device the browser took from the page: the drawing made again on the same
//! canvas while the game goes on, as the native player does it in its window. A phone short
//! of memory takes one, and a browser whose graphics process fell over. When it is made
//! again, and when it is given up, is [`placewright_view::Restoring`]'s.

use placewright_render::{Renderer, WgpuRenderer};
use placewright_view::join::Step;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use super::{console, log, BrowserClient};
use placewright_script::OutputLevel;

/// A renderer on its way: the browser gives a device only between frames.
pub type Coming = Rc<RefCell<Option<Result<WgpuRenderer, String>>>>;

/// A renderer that draws to `canvas`.
pub async fn renderer_of(canvas: HtmlCanvasElement) -> Result<WgpuRenderer, String> {
    let (width, height) = (canvas.width().max(1), canvas.height().max(1));
    let mut renderer = WgpuRenderer::new(wgpu::SurfaceTarget::Canvas(canvas), width, height)
        .await
        .map_err(|error| error.to_string())?;
    // Not every browser tells how long the graphics took.
    renderer.watch(Arc::new(|| {
        let page = web_sys::window().and_then(|window| window.performance());
        page.map_or(0.0, |clock| clock.now() / 1000.0)
    }));
    Ok(renderer)
}

#[wasm_bindgen]
impl BrowserClient {
    /// What to show in place of the picture while it is not whole, after the graphics device
    /// was lost: nothing while all is well.
    pub fn restoring(&self) -> Option<String> {
        let words = Step::RestoringGraphics.words();
        self.restoring.is_going_on().then(|| words.to_owned())
    }

    /// Loses the graphics device as if the browser had taken it. For checks of what follows.
    pub fn lose_graphics(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.lose(false);
        }
    }
}

impl BrowserClient {
    /// Looks before a frame, at `now` on the page's clock, whether the drawing has stopped,
    /// and takes making it again a step on. It is an error once that is given up.
    pub(super) fn restore(&mut self, now: f64) -> Result<(), JsError> {
        let stopped = self.renderer.as_ref().and_then(Renderer::stopped);
        let gives_up = match stopped {
            Some(why) => self.lost(why, now),
            None if self.restoring.is_making() => self.remake(now),
            None => None,
        };
        let Some(why) = gives_up else {
            return Ok(());
        };
        // Nobody plays what cannot be seen: the server hears the player leave.
        self.leave();
        Err(JsError::new(&format!(
            "The game can no longer be drawn: {why}. Load the page again to play on."
        )))
    }

    /// Lets go of a renderer that has stopped. Gives why the drawing is given up, if it is.
    fn lost(&mut self, why: String, now: f64) -> Option<String> {
        self.renderer = None;
        self.coming = None;
        if !self.restoring.lost(now) {
            return Some(format!("{why}, again and again"));
        }
        log(&format!(
            "placewright-browser: the drawing stopped and is made again: {why}"
        ));
        self.ready = false;
        self.last_shown = None;
        None
    }

    /// Asks for a device again, and draws with it once it is there. Gives why the drawing is
    /// given up, if it is.
    fn remake(&mut self, now: f64) -> Option<String> {
        let Some(coming) = &self.coming else {
            if self.restoring.is_due(now) {
                let coming = Coming::default();
                self.coming = Some(coming.clone());
                let canvas = self.canvas.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let made = renderer_of(canvas).await;
                    *coming.borrow_mut() = Some(made);
                });
            }
            return None;
        };
        let made = coming.borrow_mut().take()?;
        self.coming = None;
        match made {
            Ok(mut renderer) => {
                // The canvas may have come to another size meanwhile.
                renderer.resize(self.size[0], self.size[1]);
                renderer.set_detail(self.quality.detail());
                self.world.renew(&renderer);
                self.renderer = Some(renderer);
                self.restoring.made();
                None
            }
            Err(why) => {
                console(
                    OutputLevel::Warn,
                    &format!(
                        "placewright-browser: the graphics device cannot be made again: {why}"
                    ),
                );
                (!self.restoring.failed(now)).then_some(why)
            }
        }
    }

    /// Looks after a frame whether the picture is whole again.
    pub(super) fn restored(&mut self, now: f64) {
        if let Some(took) = self.restoring.look(Some(&self.world), now) {
            log(&format!(
                "placewright-browser: the drawing was made again in {took:.2} s"
            ));
        }
    }
}
