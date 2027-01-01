//! Images and meshes as the renderer takes them, kept as bytes: a game's pack holds them,
//! so that a player reads what would else be made each time one loads.
//!
//! What is written is made by the same functions that make it as it loads, and only a
//! texture's pixels differ, being packed into blocks the device reads as they are.

mod carried;
mod mesh;
mod texture;

pub use texture::{
    family_of, is_texture, BlockKind, BlockTexture, Chooser, Encoder, Families, Family, Packing,
    Texture, SMALLER_OVER,
};

/// Takes a number, or anything else of so many bytes, off the front.
fn take<const N: usize>(left: &mut &[u8]) -> Option<[u8; N]> {
    let (own, rest) = left.split_first_chunk()?;
    *left = rest;
    Some(*own)
}

fn take_u32(left: &mut &[u8]) -> Option<u32> {
    take(left).map(u32::from_le_bytes)
}

/// Takes so many bytes off the front.
fn take_bytes<'a>(left: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (own, rest) = left.split_at_checked(count)?;
    *left = rest;
    Some(own)
}
