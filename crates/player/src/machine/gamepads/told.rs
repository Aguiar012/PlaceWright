//! What Android says of its gamepads, by its own numbers for them, made into the engine's
//! events.

use placewright_core::input::{PadButton, Stick, PADS};
use placewright_script::InputEvent;

use super::kind;

/// What `Gamepads.java` says.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// A gamepad is there. `triggers` says that how far its triggers are pulled is among what
    /// [`Moved`](Self::Moved) brings, and not only that they are.
    Here {
        device: i32,
        vendor: u16,
        name: String,
        rumble: bool,
        triggers: bool,
    },
    Gone(i32),
    /// A button, by its `KeyEvent` code, went down or came up.
    Pressed {
        device: i32,
        key: i32,
        down: bool,
    },
    /// Where the left and the right stick are, right and down; how far the two triggers are
    /// pulled; and which way the pad of four ways is pressed, right and down.
    Moved {
        device: i32,
        axes: [f32; 8],
    },
    /// Another window has the gamepads from now on: whatever was held is let go of.
    Rest,
}

/// A gamepad, and what the game was last told of it.
struct Held {
    device: i32,
    triggers: bool,
    /// By the order of [`PadButton`].
    buttons: Vec<(PadButton, f32)>,
    sticks: [[f32; 2]; 2],
    /// The four ways as the axes say them and as keys do, since a gamepad has one or the
    /// other.
    ways: [[bool; 4]; 2],
}

const WAYS: [PadButton; 4] = [
    PadButton::Left,
    PadButton::Right,
    PadButton::Up,
    PadButton::Down,
];

/// The gamepads, each in the place it keeps while it is there.
#[derive(Default)]
pub struct Told {
    places: [Option<Held>; PADS],
}

impl Told {
    /// Which device has this place.
    pub fn device(&self, place: usize) -> Option<i32> {
        Some(self.places.get(place)?.as_ref()?.device)
    }

    fn place(&self, device: i32) -> Option<usize> {
        let is = |held: &Option<Held>| held.as_ref().is_some_and(|held| held.device == device);
        self.places.iter().position(is)
    }

    /// Takes in one thing said, and tells of what came of it.
    pub fn hear(&mut self, said: Said, tell: &mut dyn FnMut(InputEvent)) {
        match said {
            Said::Here {
                device,
                vendor,
                name,
                rumble,
                triggers,
            } => {
                // One is said again when what it can do changes, and keeps its place.
                if self.place(device).is_some() {
                    return;
                }
                let Some(place) = self.places.iter().position(Option::is_none) else {
                    return;
                };
                self.places[place] = Some(Held {
                    device,
                    triggers,
                    buttons: Vec::new(),
                    sticks: [[0.0; 2]; 2],
                    ways: [[false; 4]; 2],
                });
                tell(InputEvent::PadConnected {
                    pad: place as u8,
                    kind: kind((vendor != 0).then_some(vendor), &name),
                    rumble,
                });
            }
            Said::Gone(device) => {
                if let Some(place) = self.place(device) {
                    self.places[place] = None;
                    tell(InputEvent::PadDisconnected(place as u8));
                }
            }
            Said::Pressed { device, key, down } => {
                let Some((pad, held)) = self.held(device) else {
                    return;
                };
                let Some(button) = button(key) else {
                    return;
                };
                if let Some(way) = WAYS.iter().position(|way| *way == button) {
                    held.ways[1][way] = down;
                    return held.tell_ways(pad, tell);
                }
                // A trigger that says how far it is pulled says it twice.
                if held.triggers && matches!(button, PadButton::L2 | PadButton::R2) {
                    return;
                }
                held.press(pad, button, f32::from(u8::from(down)), tell);
            }
            Said::Moved { device, axes } => {
                let Some((pad, held)) = self.held(device) else {
                    return;
                };
                let [lx, ly, rx, ry, left, right, across, down] = axes;
                for (at, (stick, position)) in [(Stick::Left, [lx, -ly]), (Stick::Right, [rx, -ry])]
                    .into_iter()
                    .enumerate()
                {
                    if held.sticks[at] != position {
                        held.sticks[at] = position;
                        tell(InputEvent::PadStick {
                            pad,
                            stick,
                            position,
                        });
                    }
                }
                if held.triggers {
                    held.press(pad, PadButton::L2, left, tell);
                    held.press(pad, PadButton::R2, right, tell);
                }
                held.ways[0] = [across < -0.5, across > 0.5, down < -0.5, down > 0.5];
                held.tell_ways(pad, tell);
            }
            Said::Rest => {
                for (place, held) in self.places.iter_mut().enumerate() {
                    if let Some(held) = held {
                        held.rest(place as u8, tell);
                    }
                }
            }
        }
    }

    fn held(&mut self, device: i32) -> Option<(u8, &mut Held)> {
        let place = self.place(device)?;
        Some((place as u8, self.places[place].as_mut()?))
    }
}

impl Held {
    /// Tells how far a button is pressed, where that is news.
    fn press(&mut self, pad: u8, button: PadButton, value: f32, tell: &mut dyn FnMut(InputEvent)) {
        let known = self.buttons.iter_mut().find(|(of, _)| *of == button);
        let was = match known {
            Some((_, was)) => std::mem::replace(was, value),
            None => {
                self.buttons.push((button, value));
                0.0
            }
        };
        if was != value {
            tell(InputEvent::PadButton { pad, button, value });
        }
    }

    fn tell_ways(&mut self, pad: u8, tell: &mut dyn FnMut(InputEvent)) {
        for (at, way) in WAYS.into_iter().enumerate() {
            let pressed = self.ways[0][at] || self.ways[1][at];
            self.press(pad, way, f32::from(u8::from(pressed)), tell);
        }
    }

    fn rest(&mut self, pad: u8, tell: &mut dyn FnMut(InputEvent)) {
        self.ways = [[false; 4]; 2];
        let pressed = self.buttons.iter().filter(|(_, value)| *value != 0.0);
        for (button, _) in pressed.copied().collect::<Vec<_>>() {
            self.press(pad, button, 0.0, tell);
        }
        for (at, stick) in [Stick::Left, Stick::Right].into_iter().enumerate() {
            if std::mem::take(&mut self.sticks[at]) != [0.0; 2] {
                tell(InputEvent::PadStick {
                    pad,
                    stick,
                    position: [0.0; 2],
                });
            }
        }
    }
}

/// The button a `KeyEvent` code is of: one of `KEYCODE_BUTTON_A` and those after it, or one of
/// `KEYCODE_DPAD_UP` and those after it.
fn button(key: i32) -> Option<PadButton> {
    Some(match key {
        19 => PadButton::Up,
        20 => PadButton::Down,
        21 => PadButton::Left,
        22 => PadButton::Right,
        96 => PadButton::A,
        97 => PadButton::B,
        99 => PadButton::X,
        100 => PadButton::Y,
        102 => PadButton::L1,
        103 => PadButton::R1,
        104 => PadButton::L2,
        105 => PadButton::R2,
        106 => PadButton::L3,
        107 => PadButton::R3,
        108 => PadButton::Start,
        109 => PadButton::Select,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use placewright_core::input::PadKind;

    use super::*;

    fn here(device: i32, triggers: bool) -> Said {
        Said::Here {
            device,
            vendor: 0x045e,
            name: "a pad".to_owned(),
            rumble: false,
            triggers,
        }
    }

    fn hear(told: &mut Told, said: Said) -> Vec<InputEvent> {
        let mut events = Vec::new();
        told.hear(said, &mut |event| events.push(event));
        events
    }

    fn pressed(pad: u8, button: PadButton, value: f32) -> InputEvent {
        InputEvent::PadButton { pad, button, value }
    }

    #[test]
    fn a_gamepad_keeps_its_place_while_it_is_there() {
        let mut told = Told::default();
        let connected = |pad| InputEvent::PadConnected {
            pad,
            kind: PadKind::Xbox,
            rumble: false,
        };
        assert_eq!(hear(&mut told, here(7, true)), [connected(0)]);
        assert_eq!(hear(&mut told, here(9, true)), [connected(1)]);
        assert_eq!(hear(&mut told, here(7, true)), []);
        assert_eq!(
            hear(&mut told, Said::Gone(7)),
            [InputEvent::PadDisconnected(0)]
        );
        assert_eq!(hear(&mut told, Said::Gone(7)), []);
        assert_eq!((told.device(0), told.device(1)), (None, Some(9)));
        assert_eq!(hear(&mut told, here(12, true)), [connected(0)]);
    }

    #[test]
    fn buttons_sticks_and_triggers_are_told_once_as_they_change() {
        let mut told = Told::default();
        hear(&mut told, here(3, true));
        let key = |key, down| Said::Pressed {
            device: 3,
            key,
            down,
        };
        assert_eq!(
            hear(&mut told, key(96, true)),
            [pressed(0, PadButton::A, 1.0)]
        );
        assert_eq!(hear(&mut told, key(96, true)), []);
        // Its axis says how far; and a button of the system's is none of the game's.
        assert_eq!(hear(&mut told, key(105, true)), []);
        assert_eq!(hear(&mut told, key(110, true)), []);
        let moved = |axes| Said::Moved { device: 3, axes };
        // Android's sticks have down positive, and ours up.
        assert_eq!(
            hear(
                &mut told,
                moved([0.5, -1.0, 0.0, 0.0, 0.0, 0.25, -1.0, 0.0])
            ),
            [
                InputEvent::PadStick {
                    pad: 0,
                    stick: Stick::Left,
                    position: [0.5, 1.0],
                },
                pressed(0, PadButton::R2, 0.25),
                pressed(0, PadButton::Left, 1.0),
            ]
        );
        // Another window comes before the game.
        let let_go = hear(&mut told, Said::Rest);
        assert_eq!(let_go.len(), 4, "{let_go:?}");
        assert!(let_go.contains(&pressed(0, PadButton::A, 0.0)));
        assert_eq!(hear(&mut told, Said::Rest), []);
    }

    #[test]
    fn one_whose_triggers_and_ways_are_keys_has_them_as_well() {
        let mut told = Told::default();
        hear(&mut told, here(3, false));
        let key = |key| Said::Pressed {
            device: 3,
            key,
            down: true,
        };
        assert_eq!(hear(&mut told, key(104)), [pressed(0, PadButton::L2, 1.0)]);
        assert_eq!(hear(&mut told, key(19)), [pressed(0, PadButton::Up, 1.0)]);
        // A stick that moves lets go of neither.
        let moved = Said::Moved {
            device: 3,
            axes: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        };
        assert_eq!(hear(&mut told, moved).len(), 1);
    }
}
