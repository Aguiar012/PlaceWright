//! The open window with what draws to it, and a picture written to a file.

use std::sync::Arc;

use placewright_pack::image::{encode_png_with, Effort};
use placewright_render::{Frame, Image, Renderer};
use placewright_view::Display;
use winit::dpi::PhysicalPosition;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorGrabMode, CustomCursor, Window};

use crate::machine::program::IN_HAND;
use crate::screens::ui::Ui;

/// The window and what draws to it. The renderer is declared first so that it is
/// dropped before the window it draws to.
pub struct View {
    pub renderer: Box<dyn Renderer>,
    /// Whether that draws on a thread of its own.
    pub beside: bool,
    pub window: Arc<Window>,
    /// How large the display is set to show things.
    pub display: Display,
    /// How many of the picture's pixels one of the window's is, across and down: fewer than
    /// one on a device held in the hand, where the system stretches the picture.
    pub share: f32,
    /// The pointers a script may ask for.
    pub cursors: Vec<Cursor>,
    /// Lays out the screens drawn over the picture.
    pub ui: Ui,
    /// Whether nobody sees the window. The pointer is then left alone: it is that of
    /// whoever is at the machine.
    pub hidden: bool,
}

/// The size of the picture of a window, at this share of its pixels across and down.
pub fn picture_size(window: &Window, share: f32) -> [u32; 2] {
    let size = window.inner_size();
    [size.width, size.height].map(|side| match share {
        1.0 => side,
        _ => (side as f32 * share).round() as u32,
    })
}

impl View {
    /// The picture's size, in its own pixels.
    pub fn size(&self) -> [u32; 2] {
        picture_size(&self.window, self.share)
    }

    /// Whether it fills the screen, as an app does on a device held in the hand.
    pub fn is_fullscreen(&self) -> bool {
        IN_HAND || self.window.fullscreen().is_some()
    }

    /// Its middle, in the game's pixels from its top left.
    pub fn middle(&self) -> [f32; 2] {
        let [width, height] = self.size();
        (self.display).to_game([width as f32 / 2.0, height as f32 / 2.0])
    }

    /// Keeps the pointer in the window, or lets it go. A platform that cannot hold it
    /// leaves it free.
    pub fn hold_pointer(&self, held: bool) {
        if !self.hidden {
            let _ = self.window.set_cursor_grab(match held {
                true => CursorGrabMode::Confined,
                false => CursorGrabMode::None,
            });
        }
    }

    /// Puts the pointer at a place in it, in the game's pixels from its top left.
    pub fn put_pointer(&self, at: [f32; 2]) {
        if self.hidden {
            return;
        }
        let at = self.display.to_picture(at);
        let _ = self
            .window
            .set_cursor_position(PhysicalPosition::new(f64::from(at[0]), f64::from(at[1])));
    }
}

/// One pointer as the window system shows it.
pub struct Cursor {
    /// Its content name.
    pub name: &'static str,
    pub system: CustomCursor,
}

impl Cursor {
    /// Every one of ours, as large as `display` shows things.
    pub fn all(event_loop: &ActiveEventLoop, display: Display) -> Vec<Cursor> {
        placewright_scene::cursors::all(display.scale())
            .into_iter()
            .filter_map(|(name, image, hot)| {
                let source = CustomCursor::from_rgba(
                    image.rgba().to_vec(),
                    u16::try_from(image.width()).ok()?,
                    u16::try_from(image.height()).ok()?,
                    u16::try_from(hot[0]).ok()?,
                    u16::try_from(hot[1]).ok()?,
                )
                .ok()?;
                Some(Cursor {
                    name,
                    system: event_loop.create_custom_cursor(source),
                })
            })
            .collect()
    }
}

/// Draws `frame` off screen, with the overlay, and writes it to `path`.
pub fn capture(renderer: &mut dyn Renderer, frame: &Frame, path: &str) -> Result<(), String> {
    renderer
        .capture(frame)
        .map_err(|error| error.to_string())
        .and_then(|picture| save_png(path, &picture))
        .map_err(|error| format!("cannot save `{path}`: {error}"))
}

/// Writes a picture as a PNG file.
fn save_png(path: &str, picture: &Image) -> Result<(), String> {
    let (width, height) = (picture.width(), picture.height());
    let png = encode_png_with(width, height, picture.rgba(), Effort::Quick)?;
    std::fs::write(path, png).map_err(|error| error.to_string())
}
