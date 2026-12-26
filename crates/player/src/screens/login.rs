//! The login screen: the ways the game lets its players log in, over the loading
//! screen's background. The Steam and Google buttons are the ones each provider gives out
//! for this, drawn as they are; see `assets/signin/SOURCES.md`.

use egui::{Align2, Color32, CornerRadius, FontId, Id, Key, Pos2, Rect, Sense, Stroke, StrokeKind};
use egui::{TextEdit, TextureHandle, Vec2};
use placewright_pack::image::decode_png;
use placewright_pack::Logins;

use super::screen::{self, ACCENT, BACKGROUND, DETAIL, FAULT, QUIET, TEXT, TRACK};

const STEAM: &[u8] = include_bytes!("../../../../assets/signin/steam.png");
const GOOGLE: &[u8] = include_bytes!("../../../../assets/signin/google.png");

/// The size each provider's button is shown at, in points: the picture's own shape.
const STEAM_SIZE: Vec2 = Vec2::new(180.0, 35.0);
const GOOGLE_SIZE: Vec2 = Vec2::new(180.0, 40.0);

const WIDE: f32 = 300.0;
const HIGH: f32 = 36.0;
const GAP: f32 = 10.0;

/// What is typed in.
pub struct Form {
    /// Whether an account is being made, and not logged in to.
    pub registering: bool,
    pub email: String,
    pub name: String,
    pub password: String,
    /// Whether its first box is still to be given the keyboard.
    fresh: bool,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            registering: false,
            email: String::new(),
            name: String::new(),
            password: String::new(),
            fresh: true,
        }
    }
}

/// What the screen shows.
pub enum Shown<'a> {
    /// The ways to log in, with why the last try failed, if it did.
    Choosing(&'a str),
    /// Waiting for the identity role.
    Busy,
    /// Waiting for the player to come back from this provider's page.
    Away(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Logs in with the form, or makes the account it is of.
    Email,
    Steam,
    Google,
    Guest,
    /// Gives up a provider's page.
    Cancel,
}

/// The providers' buttons, once they are drawn.
#[derive(Default)]
pub struct Pictures {
    steam: Option<TextureHandle>,
    google: Option<TextureHandle>,
}

/// A part of the screen, top to bottom.
enum Row {
    Text(std::sync::Arc<egui::Galley>),
    Gap(f32),
    Email,
    Name,
    Password,
    Submit,
    Or,
    Steam,
    Google,
    Guest,
    Cancel,
}

impl Row {
    fn height(&self) -> f32 {
        match self {
            Row::Text(galley) => galley.size().y,
            Row::Gap(gap) => *gap,
            Row::Or => 18.0,
            Row::Steam => STEAM_SIZE.y,
            Row::Google => GOOGLE_SIZE.y,
            _ => HIGH,
        }
    }
}

/// Draws the screen over the whole of `ui`; `name` is the game's. Returns what the player
/// chose.
pub fn draw(
    ui: &mut egui::Ui,
    name: &str,
    logins: &Logins,
    pictures: &mut Pictures,
    shown: &Shown,
    form: &mut Form,
) -> Option<Choice> {
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(whole, CornerRadius::ZERO, BACKGROUND);
    let text =
        |words: &str, size: f32, colour| screen::centred(&painter, whole, words, size, colour);
    let mut rows = vec![Row::Text(text(name, 28.0, TEXT)), Row::Gap(18.0)];
    match shown {
        Shown::Busy => rows.push(Row::Text(text("Logging in…", 16.0, QUIET))),
        Shown::Away(provider) => {
            let words = format!("Finish signing in to {provider} in your browser.");
            rows.push(Row::Text(text(&words, 16.0, QUIET)));
            rows.extend([Row::Gap(18.0), Row::Cancel]);
        }
        Shown::Choosing(notice) => {
            if !notice.is_empty() {
                rows.push(Row::Text(text(
                    notice,
                    15.0,
                    FAULT.lerp_to_gamma(Color32::WHITE, 0.35),
                )));
                rows.push(Row::Gap(14.0));
            }
            choices(logins, form.registering, &mut rows);
        }
    }

    let height: f32 = rows.iter().map(Row::height).sum();
    // A window with no room for it all shows its top.
    let mut top = (whole.center().y - height / 2.0).max(whole.top() + 8.0);
    let middle = whole.center().x;
    let mut choice = None;
    let mut entered = false;
    for row in rows {
        let high = row.height();
        let centre = Pos2::new(middle, top + high / 2.0);
        let line = Rect::from_center_size(centre, Vec2::new(WIDE, high));
        match row {
            Row::Gap(_) => {}
            Row::Text(galley) => painter.galley(Pos2::new(middle, top), galley, TEXT),
            Row::Email => {
                let edit = field(ui, line, "login-email", "Email", &mut form.email, false);
                if std::mem::take(&mut form.fresh) {
                    edit.request_focus();
                }
                entered |= enters(ui, &edit);
            }
            Row::Name => {
                let edit = field(ui, line, "login-name", "User name", &mut form.name, false);
                entered |= enters(ui, &edit);
            }
            Row::Password => {
                let words = &mut form.password;
                let edit = field(ui, line, "login-password", "Password", words, true);
                entered |= enters(ui, &edit);
            }
            Row::Submit => {
                let half = Vec2::new((WIDE - GAP) / 2.0, HIGH);
                let left = Rect::from_min_size(line.min, half);
                let right = left.translate(Vec2::new(half.x + GAP, 0.0));
                let (does, other) = match form.registering {
                    true => ("Register", "Back"),
                    false => ("Login", "Register"),
                };
                if button(ui, left, "login-submit", does, ACCENT) || entered {
                    choice = Some(Choice::Email);
                }
                if button(ui, right, "login-other", other, TRACK) {
                    form.registering = !form.registering;
                    form.fresh = true;
                }
            }
            Row::Or => {
                painter.text(
                    centre,
                    Align2::CENTER_CENTER,
                    "or",
                    FontId::proportional(14.0),
                    DETAIL,
                );
                for side in [-1.0, 1.0] {
                    let from = centre + Vec2::new(side * 20.0, 0.0);
                    let to = centre + Vec2::new(side * WIDE / 2.0, 0.0);
                    painter.line_segment([from, to], Stroke::new(1.0, TRACK));
                }
            }
            Row::Steam => {
                let rect = Rect::from_center_size(centre, STEAM_SIZE);
                if picture(ui, rect, "login-steam", STEAM, &mut pictures.steam) {
                    choice = Some(Choice::Steam);
                }
            }
            Row::Google => {
                let rect = Rect::from_center_size(centre, GOOGLE_SIZE);
                if picture(ui, rect, "login-google", GOOGLE, &mut pictures.google) {
                    choice = Some(Choice::Google);
                }
            }
            Row::Guest | Row::Cancel => {
                let (id, words, chosen) = match row {
                    Row::Guest => ("login-guest", "Play as guest", Choice::Guest),
                    _ => ("login-cancel", "Cancel", Choice::Cancel),
                };
                let rect = Rect::from_center_size(centre, Vec2::new(180.0, HIGH));
                if button(ui, rect, id, words, TRACK) {
                    choice = Some(chosen);
                }
            }
        }
        top += high;
    }
    choice
}

/// The rows of the ways a game has.
fn choices(logins: &Logins, registering: bool, rows: &mut Vec<Row>) {
    if logins.email {
        rows.extend([Row::Email, Row::Gap(GAP)]);
        if registering {
            rows.extend([Row::Name, Row::Gap(GAP)]);
        }
        rows.extend([Row::Password, Row::Gap(GAP), Row::Submit]);
        // The other ways are behind **Back** while an account is made.
        if registering {
            return;
        }
    }
    let others = [
        (logins.steam, Row::Steam),
        (logins.google, Row::Google),
        (logins.guest, Row::Guest),
    ];
    let mut before = logins.email;
    for (index, row) in others
        .into_iter()
        .filter_map(|(has, row)| has.then_some(row))
        .enumerate()
    {
        if index == 0 && before {
            rows.extend([Row::Gap(14.0), Row::Or, Row::Gap(14.0)]);
        } else if before {
            rows.push(Row::Gap(GAP));
        }
        rows.push(row);
        before = true;
    }
}

/// A box to type in, with `hint` in it while it is empty.
fn field(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    hint: &str,
    words: &mut String,
    hidden: bool,
) -> egui::Response {
    let edit = TextEdit::singleline(words)
        .id(Id::unique(id))
        .hint_text(egui::RichText::new(hint).size(16.0).color(DETAIL))
        .password(hidden)
        .char_limit(254)
        .font(FontId::proportional(16.0))
        .text_color(TEXT)
        .background_color(TRACK)
        .margin(egui::Margin::symmetric(10, 8));
    ui.put(rect, edit)
}

/// Whether Enter was pressed in a box.
fn enters(ui: &egui::Ui, edit: &egui::Response) -> bool {
    edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

/// One of our own buttons. Whether it was pressed.
fn button(ui: &mut egui::Ui, rect: Rect, id: &str, words: &str, fill: Color32) -> bool {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    screen::draw_button(ui, rect, words, fill, &response);
    outline(ui, rect, &response);
    response.clicked()
}

/// A provider's button, as the provider drew it. Whether it was pressed.
fn picture(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    png: &[u8],
    held: &mut Option<TextureHandle>,
) -> bool {
    let response = ui.interact(rect, Id::unique(id), Sense::click());
    if held.is_none() {
        if let Ok(image) = decode_png(png) {
            let size = [image.width as usize, image.height as usize];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &image.rgba);
            *held = Some(
                ui.ctx()
                    .load_texture(id, image, egui::TextureOptions::LINEAR),
            );
        }
    }
    if let Some(texture) = held {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    }
    outline(ui, rect, &response);
    response.clicked()
}

/// A line round what has the keyboard.
fn outline(ui: &egui::Ui, rect: Rect, response: &egui::Response) {
    if response.has_focus() {
        let round = CornerRadius::same(6);
        let stroke = Stroke::new(2.0, ACCENT.lerp_to_gamma(Color32::WHITE, 0.4));
        ui.painter()
            .rect_stroke(rect.expand(3.0), round, stroke, StrokeKind::Outside);
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, PointerButton, RawInput};

    use super::*;

    const SIZE: Vec2 = Vec2::new(1280.0, 720.0);

    /// The screen drawn once for each of `turns`, with what is heard in it.
    fn run(logins: &Logins, shown: &Shown, form: &mut Form, turns: Vec<Vec<Event>>) -> Vec<Choice> {
        let context = egui::Context::default();
        let mut pictures = Pictures::default();
        let mut chosen = Vec::new();
        for events in turns {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                events,
                focused: true,
                ..Default::default()
            };
            let mut full = context.run_ui(input, |ui| {
                chosen.extend(draw(ui, "Game", logins, &mut pictures, shown, form));
            });
            full.textures_delta.clear();
        }
        chosen
    }

    fn click(at: Pos2) -> Vec<Vec<Event>> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        vec![
            vec![Event::PointerMoved(at)],
            vec![button(true)],
            vec![button(false)],
        ]
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    fn only(change: impl Fn(&mut Logins)) -> Logins {
        let mut logins = Logins {
            guest: false,
            ..Logins::default()
        };
        change(&mut logins);
        logins
    }

    /// What is chosen by clicking down the middle of the screen, top to bottom.
    fn down_the_middle(logins: &Logins, shown: &Shown) -> Vec<Choice> {
        let mut all = Vec::new();
        for y in (0..720).step_by(6) {
            let at = Pos2::new(640.0 - 40.0, y as f32);
            all.extend(run(logins, shown, &mut Form::default(), click(at)));
        }
        all.dedup();
        all
    }

    #[test]
    fn it_has_exactly_the_ways_the_game_has() {
        let shown = Shown::Choosing("");
        let every = Logins {
            steam: true,
            google: true,
            email: true,
            ..Logins::default()
        };
        assert_eq!(
            down_the_middle(&every, &shown),
            [Choice::Email, Choice::Steam, Choice::Google, Choice::Guest]
        );
        let steam = only(|logins| logins.steam = true);
        assert_eq!(down_the_middle(&steam, &shown), [Choice::Steam]);
        let two = only(|logins| (logins.google, logins.guest) = (true, true));
        assert_eq!(
            down_the_middle(
                &two,
                &Shown::Choosing("The email or the password is wrong.")
            ),
            [Choice::Google, Choice::Guest]
        );
        assert_eq!(down_the_middle(&every, &Shown::Busy), []);
        assert_eq!(
            down_the_middle(&every, &Shown::Away("Steam")),
            [Choice::Cancel]
        );
    }

    #[test]
    fn an_email_and_a_password_are_typed_and_entered() {
        let email = only(|logins| logins.email = true);
        let mut form = Form::default();
        let typed = |text: &str| vec![Event::Text(text.to_owned())];
        let turns = vec![
            vec![],
            typed("ada@example.com"),
            vec![key(Key::Tab)],
            typed("correct horse"),
            vec![key(Key::Enter)],
        ];
        let chosen = run(&email, &Shown::Choosing(""), &mut form, turns);
        assert_eq!(chosen, [Choice::Email]);
        assert_eq!(form.email, "ada@example.com");
        assert_eq!(form.password, "correct horse");
        assert!(!form.registering);
    }

    #[test]
    fn register_asks_for_a_name_and_back_returns() {
        let logins = Logins {
            email: true,
            ..Logins::default()
        };
        let mut form = Form::default();
        let shown = Shown::Choosing("");
        // On the right half, beside the middle, is only the second button of the form.
        let other = |form: &mut Form| {
            let before = form.registering;
            for y in (0..720).step_by(6) {
                run(&logins, &shown, form, click(Pos2::new(780.0, y as f32)));
                if form.registering != before {
                    break;
                }
            }
        };
        other(&mut form);
        assert!(form.registering);
        let turns = vec![
            vec![],
            vec![Event::Text("a@b.c".to_owned()), key(Key::Tab)],
            vec![Event::Text("Ada".to_owned())],
        ];
        run(&logins, &shown, &mut form, turns);
        assert_eq!((form.email.as_str(), form.name.as_str()), ("a@b.c", "Ada"));
        other(&mut form);
        assert!(!form.registering);
    }

    #[test]
    fn the_providers_buttons_keep_their_shape() {
        for (png, size) in [(STEAM, STEAM_SIZE), (GOOGLE, GOOGLE_SIZE)] {
            let image = decode_png(png).unwrap();
            let shape = image.width as f32 / image.height as f32;
            assert!((shape - size.x / size.y).abs() < 0.01);
        }
    }
}
