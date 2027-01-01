//! Screens drawn over the picture: laid out with `egui`, which needs no window and no
//! graphics of its own, and drawn by the renderer as its overlay. The window's
//! pointer is handed in; what each screen shows is the caller's.

use egui::{Event, Pos2, Rect, Vec2};
use placewright_render::{Image, Overlay, OverlayMesh, OverlayVertex, Renderer};
use winit::event::{ElementState, KeyEvent, MouseButton, TouchPhase, WindowEvent};
use winit::keyboard::{Key, NamedKey};

/// The layout and the pointer's events since the last frame.
pub struct Ui {
    context: egui::Context,
    events: Vec<Event>,
    /// The window's pixels to a point of layout.
    scale: f32,
    /// Where the pointer is, in pixels.
    pointer: Option<Pos2>,
    /// The finger that is the pointer, while one is down.
    finger: Option<u64>,
    /// The keys held that change what another does.
    modifiers: egui::Modifiers,
    /// What a screen copied, for the clipboard.
    copied: Option<String>,
    /// Where the caret of the box that is typed in is: its corner and its size.
    caret: Option<[f32; 4]>,
    /// Whether a finger was the last pointer.
    touched: bool,
    /// Whether a finger was lifted since this was last asked.
    tapped: bool,
    /// The caller's time at the last frame, and the layout's own.
    given: f64,
    time: f64,
}

impl Ui {
    pub fn new(scale: f32) -> Ui {
        let context = egui::Context::default();
        context.set_visuals(egui::Visuals::dark());
        Ui {
            context,
            events: Vec::new(),
            scale: scale.max(0.5),
            pointer: None,
            finger: None,
            modifiers: egui::Modifiers::NONE,
            copied: None,
            caret: None,
            touched: false,
            tapped: false,
            given: 0.0,
            time: 0.0,
        }
    }

    /// Hears that the renderer is another, which has no images of the screens: they are given
    /// again. What a screen remembers, such as where the player types, stays.
    pub fn renew(&mut self) {
        let mut memory = self.context.memory(egui::Memory::clone);
        memory.data.remove_by_type::<Held>();
        self.context = egui::Context::default();
        self.context.memory_mut(|now| *now = memory);
    }

    /// A point of layout is this many of the window's pixels from now on.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.max(0.5);
    }

    /// The pointer is at a place in the layout, in points, which are the game's pixels.
    pub fn pointer_moved_to_point(&mut self, at: [f32; 2]) {
        self.pointer_moved(at.map(|n| n * self.scale));
    }

    /// The pointer is at a place in the picture, in pixels.
    pub fn pointer_moved(&mut self, at: [f32; 2]) {
        self.pointer = Some(at.into());
        let at = Pos2::from(at) / self.scale;
        self.events.push(Event::PointerMoved(at));
    }

    /// The pointer moves this far, in points, from where it is, or from the corner.
    pub fn pointer_moved_by(&mut self, by: [f32; 2]) {
        let at = self.pointer.unwrap_or_default() / self.scale;
        self.pointer_moved_to_point([at.x + by[0], at.y + by[1]]);
    }

    /// Whether a box of the screen last drawn is typed in.
    pub fn is_typed_in(&self) -> bool {
        self.context.egui_wants_keyboard_input()
    }

    /// What the screens are laid out with, for one whose boxes the system types in itself.
    pub fn context(&self) -> &egui::Context {
        &self.context
    }

    /// How many of the picture's pixels a point of layout is.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Whether the player last pointed with a finger.
    pub fn is_touched(&self) -> bool {
        self.touched
    }

    /// Whether the player lifted a finger since this was last asked.
    pub fn take_tapped(&mut self) -> bool {
        std::mem::take(&mut self.tapped)
    }

    /// Where the caret was in the screen last drawn, in points.
    pub fn caret(&self) -> Option<[f32; 4]> {
        self.caret
    }

    /// Has the finger that is the pointer be none of the screen's until it comes down again.
    pub fn let_go(&mut self) {
        if self.finger.is_some() {
            self.pointer_button(false);
            self.pointer_gone();
            // No finger has this number, and the next one down is the pointer again.
            self.finger = None;
        }
    }

    /// The pointer's first button went down or came up where the pointer is.
    pub fn pointer_button(&mut self, pressed: bool) {
        if let Some(pixels) = self.pointer {
            self.events.push(Event::PointerButton {
                pos: pixels / self.scale,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
    }

    /// These characters are typed.
    pub fn text(&mut self, text: &str) {
        self.events.push(Event::Text(text.to_owned()));
    }

    /// These characters are put in from the clipboard.
    pub fn paste(&mut self, text: String) {
        self.events.push(Event::Paste(text));
    }

    /// A key that writes nothing of its own went down.
    pub fn key(&mut self, key: egui::Key) {
        self.events.push(Event::ModifiersChanged(self.modifiers));
        self.events.push(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: self.modifiers,
        });
    }

    /// What a screen asked to have copied since it was last asked.
    pub fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    /// Takes in a key for a screen that is typed in. `clipboard` gives what is to be put in.
    pub fn key_event(&mut self, event: &KeyEvent, clipboard: impl FnOnce() -> Option<String>) {
        if event.state != ElementState::Pressed {
            return;
        }
        let commands = self.modifiers.command && !self.modifiers.alt;
        match &event.logical_key {
            Key::Named(named) => {
                if let Some(key) = named_key(*named) {
                    return self.key(key);
                }
            }
            Key::Character(letter) if commands => match letter.to_lowercase().as_str() {
                "a" => return self.key(egui::Key::A),
                "z" => return self.key(egui::Key::Z),
                "c" => return self.events.push(Event::Copy),
                "x" => return self.events.push(Event::Cut),
                "v" => return clipboard().into_iter().for_each(|text| self.paste(text)),
                _ => return,
            },
            _ => {}
        }
        let typed = event.text.as_ref().filter(|_| !commands);
        if let Some(text) = typed.filter(|text| !text.chars().any(char::is_control)) {
            self.text(text);
        }
    }

    fn pointer_gone(&mut self) {
        self.pointer = None;
        self.events.push(Event::PointerGone);
    }

    /// Whether anything was heard that no screen has been drawn with.
    pub fn has_heard(&self) -> bool {
        !self.events.is_empty()
    }

    /// Forgets what was heard, while no screen is drawn.
    pub fn forget(&mut self) {
        self.events.clear();
    }

    /// Takes in what the window says of the pointer.
    pub fn window_event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.touched = false;
                self.pointer_moved([position.x as f32, position.y as f32]);
            }
            WindowEvent::CursorLeft { .. } => self.pointer_gone(),
            WindowEvent::ModifiersChanged(now) => {
                let now = now.state();
                let command = match cfg!(target_os = "macos") {
                    true => now.super_key(),
                    false => now.control_key(),
                };
                self.modifiers = egui::Modifiers {
                    alt: now.alt_key(),
                    ctrl: now.control_key(),
                    shift: now.shift_key(),
                    mac_cmd: cfg!(target_os = "macos") && command,
                    command,
                };
            }
            WindowEvent::Touch(touch) if self.finger.is_none_or(|id| id == touch.id) => {
                // The first finger down is the pointer, its button down with it.
                self.touched = true;
                match touch.phase {
                    TouchPhase::Started | TouchPhase::Moved => {
                        self.pointer_moved([touch.location.x as f32, touch.location.y as f32]);
                        if touch.phase == TouchPhase::Started {
                            self.finger = Some(touch.id);
                            self.pointer_button(true);
                        }
                    }
                    TouchPhase::Ended | TouchPhase::Cancelled => {
                        if touch.phase == TouchPhase::Ended {
                            self.pointer_button(false);
                            self.tapped = true;
                        }
                        self.finger = None;
                        self.pointer_gone();
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => self.pointer_button(*state == ElementState::Pressed),
            _ => {}
        }
    }

    /// Lays out one frame of a screen over a picture of `size` pixels, at `time`
    /// seconds, and hands it to `renderer` as its overlay. Returns what `screen`
    /// returned.
    pub fn draw<T>(
        &mut self,
        renderer: &mut dyn Renderer,
        size: [u32; 2],
        time: f64,
        mut screen: impl FnMut(&mut egui::Ui) -> T,
    ) -> T {
        let scale = self.scale;
        // Each screen has a clock of its own, and the layout's never goes back.
        self.time += (time - self.given).max(0.0);
        self.given = time;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::new(size[0] as f32 / scale, size[1] as f32 / scale),
            )),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            focused: true,
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);
        let mut out = None;
        let mut full = self.context.run_ui(input, |ui| out = Some(screen(ui)));
        for command in std::mem::take(&mut full.platform_output.commands) {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied = Some(text);
            }
        }
        self.caret = (full.platform_output.ime).map(|ime| {
            let Rect { min, max } = ime.cursor_rect;
            [min.x, min.y, max.x - min.x, max.y - min.y]
        });
        let mut textures = std::mem::take(&mut full.textures_delta);
        for (id, deltas) in &textures.set {
            for delta in deltas {
                let egui::ImageData::Color(image) = &delta.image;
                let rgba = image
                    .pixels()
                    .iter()
                    .flat_map(|pixel| pixel.to_array())
                    .collect();
                let [width, height] = image.resolution();
                if let Some(image) = Image::new(width as u32, height as u32, rgba) {
                    let at = delta.pos.map(|[x, y]| [x as u32, y as u32]);
                    renderer.set_overlay_image(image_id(*id), at, &image);
                }
            }
        }
        // Every change is applied; the renderer keeps what was freed until it is
        // replaced, which costs only memory.
        textures.clear();
        let ppp = full.pixels_per_point;
        let primitives = self.context.tessellate(full.shapes, ppp);
        renderer.set_overlay(overlay(primitives, ppp));
        out.expect("egui runs the screen at least once")
    }
}

/// A picture of a screen that its layout holds, with how high it was asked for.
type Held = (usize, egui::TextureHandle);

/// The picture of this name, which `make` draws `high` pixels high the first time it is asked
/// for so. The layout holds it and no screen does, as it goes with the
/// [renderer](Ui::renew) that has it.
pub fn picture(
    context: &egui::Context,
    name: &str,
    high: usize,
    make: impl FnOnce(usize) -> Option<egui::ColorImage>,
) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(name);
    let held = context.data(|data| data.get_temp::<Held>(id));
    if let Some((_, texture)) = held.filter(|(drawn, _)| *drawn == high) {
        return Some(texture);
    }
    let texture = context.load_texture(name, make(high)?, egui::TextureOptions::LINEAR);
    context.data_mut(|data| data.insert_temp::<Held>(id, (high, texture.clone())));
    Some(texture)
}

/// A key as a screen knows it: those that move in a line of text, change it and leave it.
fn named_key(key: NamedKey) -> Option<egui::Key> {
    Some(match key {
        NamedKey::Tab => egui::Key::Tab,
        NamedKey::Enter => egui::Key::Enter,
        NamedKey::Escape => egui::Key::Escape,
        NamedKey::Backspace => egui::Key::Backspace,
        NamedKey::Delete => egui::Key::Delete,
        NamedKey::ArrowLeft => egui::Key::ArrowLeft,
        NamedKey::ArrowRight => egui::Key::ArrowRight,
        NamedKey::ArrowUp => egui::Key::ArrowUp,
        NamedKey::ArrowDown => egui::Key::ArrowDown,
        NamedKey::Home => egui::Key::Home,
        NamedKey::End => egui::Key::End,
        _ => return None,
    })
}

/// The overlay image an `egui` texture is drawn from.
fn image_id(id: egui::TextureId) -> u64 {
    match id {
        egui::TextureId::Managed(id) => id,
        egui::TextureId::User(id) => id | 1 << 63,
    }
}

/// `egui`'s triangles, in points, as the renderer's overlay, in pixels.
fn overlay(primitives: Vec<egui::ClippedPrimitive>, ppp: f32) -> Overlay {
    let meshes = primitives
        .into_iter()
        .filter_map(|primitive| {
            let egui::epaint::Primitive::Mesh(mesh) = primitive.primitive else {
                return None;
            };
            let clip = primitive.clip_rect;
            Some(OverlayMesh {
                image: image_id(mesh.texture_id),
                clip: [clip.min.x, clip.min.y, clip.max.x, clip.max.y].map(|edge| edge * ppp),
                vertices: mesh
                    .vertices
                    .iter()
                    .map(|vertex| OverlayVertex {
                        position: [vertex.pos.x * ppp, vertex.pos.y * ppp],
                        uv: [vertex.uv.x, vertex.uv.y],
                        colour: vertex.color.to_array(),
                    })
                    .collect(),
                indices: mesh.indices,
            })
        })
        .collect();
    Overlay { meshes }
}
