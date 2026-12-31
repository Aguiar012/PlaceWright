//! Reading and writing on disk, with each failure in words that name the file.

pub use placewright_native::files::{
    cannot_read, cannot_write, make_folder, numbered, read, read_text, write, write_with,
};
