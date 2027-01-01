//! What is made ready for the device, as bytes for another part of the program: see
//! [`Carry`].

use placewright_mesh::{carry_choices, carry_fields, Carry};

use super::texture::BlockKind;
use crate::models::bend::Bend;
use crate::{Image, MapKind, ModelMap, ModelMesh};

carry_choices!(MapKind {
    Over,
    Cut,
    Color,
    Normal,
    Grey
});
carry_choices!(BlockKind {
    Color,
    Two,
    One,
    Opaque,
    AstcColor,
    EacTwo,
    EacOne,
    AstcOpaque
});

carry_fields! {
    ModelMap { kind, levels, blocks }
    Bend { shares, boxes }
    ModelMesh { vertices, indices, levels, strays, low, high, bends, bend }
}

impl Carry for Image {
    fn put(&self, out: &mut Vec<u8>) {
        (self.width(), self.height()).put(out);
        self.rgba().len().put(out);
        out.extend_from_slice(self.rgba());
    }

    fn take(from: &mut &[u8]) -> Option<Image> {
        let (width, height) = Carry::take(from)?;
        Image::new(width, height, Carry::take(from)?)
    }
}
