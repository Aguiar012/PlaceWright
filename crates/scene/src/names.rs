//! Names as a frame holds them. A frame may be drawn on another thread than the tree is on,
//! so what it names is not the tree's own text but text both may hold.

use std::sync::Arc;

use placewright_core::Reader;

/// The tree's text as a frame may hold it.
pub(crate) fn shared(name: impl AsRef<str>) -> Arc<str> {
    Arc::from(name.as_ref())
}

/// Reads what a frame is to name.
pub(crate) trait Named {
    /// The asset a content property names, if it names any.
    fn asset(&self, property: &str) -> Option<Arc<str>>;
}

impl Named for Reader<'_> {
    fn asset(&self, property: &str) -> Option<Arc<str>> {
        self.content(property).map(shared)
    }
}
