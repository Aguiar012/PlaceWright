//! The machine the player runs on: its sound, its graphics device, its keys, its browser
//! and what it has for typing.

pub(crate) mod audio;
pub(crate) mod clipboard;
pub(crate) mod edit_menu;
pub(crate) mod emoji;
pub(crate) mod gamepads;
pub(crate) mod google;
pub(crate) mod graphics;
pub(crate) mod hand;
pub(crate) mod haste;
pub(crate) mod input;
pub(crate) mod life;
pub(crate) mod log;
pub(crate) mod memory;
pub(crate) mod pages;
pub(crate) mod program;
// Elsewhere than on Android there is no store, and only the tests reach what it does.
#[cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]
pub(crate) mod store;
pub(crate) mod typing;
