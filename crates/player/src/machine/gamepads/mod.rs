//! The gamepads that are plugged in or come by radio: what they say as the engine's own
//! input, and their motors. A computer's are read through `gilrs`, and a phone's through the
//! app's activity.

#[cfg(not(target_os = "android"))]
mod computer;
#[cfg(target_os = "android")]
mod phone;
// What a phone says of them is made into events apart from it, which the tests reach.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod told;

#[cfg(not(target_os = "android"))]
pub use computer::Gamepads;
#[cfg(target_os = "android")]
pub use phone::Gamepads;

use placewright_core::input::PadKind;

/// What prints a gamepad has on its buttons, by who made it or by its name.
fn kind(vendor: Option<u16>, name: &str) -> PadKind {
    const MICROSOFT: u16 = 0x045e;
    const SONY: u16 = 0x054c;
    let name = name.to_lowercase();
    let named = |words: &[&str]| words.iter().any(|word| name.contains(word));
    match vendor {
        Some(MICROSOFT) => PadKind::Xbox,
        Some(SONY) => PadKind::PlayStation,
        _ if named(&["xbox", "xinput"]) => PadKind::Xbox,
        _ if named(&["playstation", "dualshock", "dualsense"]) => PadKind::PlayStation,
        _ => PadKind::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gamepad_is_known_by_its_maker_or_its_name() {
        assert_eq!(
            kind(Some(0x054c), "Wireless Controller"),
            PadKind::PlayStation
        );
        assert_eq!(kind(None, "Xbox 360 Controller"), PadKind::Xbox);
        assert_eq!(kind(Some(0x2dc8), "Pro 2"), PadKind::Plain);
    }
}
