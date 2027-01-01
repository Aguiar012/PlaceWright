//! A phone's gamepads. `Gamepads.java` calls the functions at the end by their names, on the
//! thread of the system's own events, and the game's thread takes in what they said before a
//! frame.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};

use jni::objects::{JClass, JString};
use jni::{jni_sig, jni_str, EnvUnowned, JValue};
use placewright_core::input::Rumble;
use placewright_script::InputEvent;

use super::told::{Said, Told};
use crate::machine::{hand, log};

static SAID: Mutex<Vec<Said>> = Mutex::new(Vec::new());

fn said() -> MutexGuard<'static, Vec<Said>> {
    SAID.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub struct Gamepads {
    told: Told,
    /// Those that are there, as they were said to be, for a game that is joined next.
    here: Vec<Said>,
}

impl Gamepads {
    pub fn open() -> Option<Gamepads> {
        Some(Gamepads::default())
    }

    /// Tells of the gamepads that are there already.
    pub fn tell_all(&mut self, tell: &mut dyn FnMut(InputEvent)) {
        // What was done with them before is of no more interest.
        self.poll(&mut |_| {});
        self.told = Told::default();
        for here in self.here.clone() {
            self.told.hear(here, tell);
        }
    }

    /// Tells what the gamepads said since this was last asked.
    pub fn poll(&mut self, tell: &mut dyn FnMut(InputEvent)) {
        let news = std::mem::take(&mut *said());
        for said in news {
            if let Said::Here { device, .. } | Said::Gone(device) = &said {
                (self.here)
                    .retain(|here| !matches!(here, Said::Here { device: of, .. } if of == device));
            }
            if matches!(said, Said::Here { .. }) {
                self.here.push(said.clone());
            }
            self.told.hear(said, tell);
        }
    }

    /// Runs a gamepad's two motors as asked. Its triggers have none that can be reached.
    pub fn rumble(&mut self, asked: Rumble) {
        let Some(device) = self.told.device(usize::from(asked.pad)) else {
            return;
        };
        let [large, small, ..] = asked.motors;
        let strength = |share: f32| (share.clamp(0.0, 1.0) * 255.0).round() as i32;
        let asked = hand::with_activity(|env, activity| {
            let of = jni_sig!((jint, jint, jint) -> void);
            let with: [JValue; 3] = [
                device.into(),
                strength(large).into(),
                strength(small).into(),
            ];
            env.call_method(activity, jni_str!("rumble"), of, &with)?;
            Ok(())
        });
        if let Some(Err(error)) = asked {
            log::note(&format!("a gamepad cannot rumble: {error}"));
        }
    }
}

// SAFETY of the names: they are made from that of the one class that has them.
#[no_mangle]
extern "system" fn Java_dev_placewright_player_Gamepads_here<'a>(
    mut env: EnvUnowned<'a>,
    _: JClass<'a>,
    device: i32,
    vendor: i32,
    name: JString<'a>,
    rumble: bool,
    triggers: bool,
) {
    let name = env.with_env(|env| name.try_to_string(env)).into_outcome();
    said().push(Said::Here {
        device,
        vendor: vendor as u16,
        name: match name {
            jni::Outcome::Ok(name) => name,
            _ => String::new(),
        },
        rumble,
        triggers,
    });
}

#[no_mangle]
extern "system" fn Java_dev_placewright_player_Gamepads_gone(
    _: *mut c_void,
    _: *mut c_void,
    device: i32,
) {
    said().push(Said::Gone(device));
}

#[no_mangle]
extern "system" fn Java_dev_placewright_player_Gamepads_pressed(
    _: *mut c_void,
    _: *mut c_void,
    device: i32,
    key: i32,
    down: bool,
) {
    said().push(Said::Pressed { device, key, down });
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
extern "system" fn Java_dev_placewright_player_Gamepads_moved(
    _: *mut c_void,
    _: *mut c_void,
    device: i32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
    left_trigger: f32,
    right_trigger: f32,
    across: f32,
    down: f32,
) {
    said().push(Said::Moved {
        device,
        axes: [
            left_x,
            left_y,
            right_x,
            right_y,
            left_trigger,
            right_trigger,
            across,
            down,
        ],
    });
}

#[no_mangle]
extern "system" fn Java_dev_placewright_player_Gamepads_rest(_: *mut c_void, _: *mut c_void) {
    said().push(Said::Rest);
}
