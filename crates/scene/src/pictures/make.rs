//! What the renderer is given of a file, made of its bytes.

use std::sync::Arc;

use placewright_pack::image;
use placewright_render::{is_texture, BlockTexture, Image, MapKind, ModelMap, ModelMesh, Texture};

use crate::parts::fitting::{Fetch, Piece};
use crate::parts::models;

/// What something in the pack is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Use {
    /// An image on a face, in the sky or of the ground.
    Image,
    Mesh,
    /// A mesh with its faces smoothed where they meet within this many degrees.
    Smoothed(u8),
    /// An image over a custom mesh.
    Map(MapKind),
    /// Something a garment is fitted by.
    Piece(Fetch),
}

/// Something the renderer is given, or `None` where it is told it cannot be had.
pub(super) enum Made {
    Image(Image),
    /// An image in blocks, from the pack.
    Blocks(BlockTexture),
    Mesh(Option<ModelMesh>),
    Map(MapKind, Option<ModelMap>),
    /// The running game let go of it.
    Gone,
    /// It is for the fitting of garments, and not for the renderer.
    Piece(Piece),
    /// What the pack has made of it is not for this, so it is to be made from the file.
    Again(Use),
}

/// What became of one thing that came: what was made of it, each under its name, and what
/// went wrong.
pub(super) type Done = (Vec<(String, Made)>, Option<String>);

/// What the pack holds ready of an image or a mesh, for each thing it is wanted as, or
/// `None` for the file itself.
pub(super) fn kept(id: &str, bytes: &[u8], uses: &[Use]) -> Option<Vec<(String, Made)>> {
    let made: Vec<Option<Made>> = if ModelMesh::is_kept(bytes) {
        let mesh = ModelMesh::read(bytes);
        let of =
            |used: &Use| (mesh.clone().filter(|_| *used == Use::Mesh)).map(|m| Made::Mesh(Some(m)));
        uses.iter().map(of).collect()
    } else if is_texture(bytes) {
        let texture = Texture::read(bytes);
        let of = |used: &Use| match *used {
            Use::Image => texture.as_ref()?.whole().map(Made::Blocks),
            Use::Map(kind) => Some(Made::Map(kind, Some(texture.as_ref()?.map(kind)?))),
            Use::Mesh | Use::Smoothed(_) | Use::Piece(_) => None,
        };
        uses.iter().map(of).collect()
    } else {
        return None;
    };
    let made = made.into_iter().zip(uses);
    let made = made.map(|(made, used)| (id.to_owned(), made.unwrap_or(Made::Again(*used))));
    Some(made.collect())
}

pub(super) fn is_shape(used: &Use) -> bool {
    matches!(used, Use::Mesh | Use::Smoothed(_) | Use::Piece(Fetch::Mesh))
}

/// Makes of what came each thing it is wanted as. `away` is whether it is done away from
/// the frames, where there is time to make a mesh lesser levels of detail. `file` is
/// whether it was asked for as its file, and not as what the pack made ready of it.
pub(super) fn make(
    id: &str,
    result: Result<Vec<u8>, String>,
    uses: &[Use],
    away: bool,
    file: bool,
) -> Done {
    if let Ok(bytes) = &result {
        // Blocks that come for a file are all the pack has of the image: what they hold
        // ready is not what is wanted, or the device takes none, so their pixels are read.
        // So with a mesh: what is ready to draw comes for its file, and the mesh is read
        // from that.
        let pixels_alone = file && (is_texture(bytes) || ModelMesh::is_kept(bytes));
        if let Some(kept) = kept(id, bytes, uses).filter(|_| !pixels_alone) {
            return (kept, None);
        }
    }
    let mut made = Vec::new();
    let mut wrong = None;
    let mut told = |what: &str, why: String| {
        wrong.get_or_insert_with(|| format!("cannot load the {what} `{id}`: {why}"));
    };
    let ready = if away {
        ModelMesh::with_levels
    } else {
        ModelMesh::new
    };
    if uses.iter().any(is_shape) {
        let read = result
            .clone()
            .and_then(|bytes| placewright_mesh::read(&bytes).map_err(|why| why.to_string()));
        let read = read.map_err(|why| told("mesh", why)).ok();
        for used in uses.iter().filter(|used| is_shape(used)) {
            if matches!(used, Use::Piece(_)) {
                let mesh = read.clone().map(|mesh| Piece::Mesh(Arc::new(mesh)));
                let piece = Made::Piece(mesh.unwrap_or(Piece::Gone));
                made.push((id.to_owned(), piece));
                continue;
            }
            let (name, mesh) = match (used, &read) {
                (Use::Smoothed(degrees), mesh) => (
                    models::smoothed_name(id, *degrees),
                    mesh.as_ref().map(|mesh| mesh.smoothed(f32::from(*degrees))),
                ),
                (_, mesh) => (id.to_owned(), mesh.clone()),
            };
            made.push((name, Made::Mesh(mesh.map(ready))));
        }
    }
    if !uses.iter().all(is_shape) {
        let decoded = result
            .and_then(|bytes| image::decode(&bytes))
            .and_then(|image| {
                Image::new(image.width, image.height, image.rgba)
                    .ok_or_else(|| "its pixels do not fill it".to_owned())
            })
            .map_err(|why| told("image", why))
            .ok();
        for used in uses {
            match (*used, &decoded) {
                (Use::Image, Some(image)) => {
                    made.push((id.to_owned(), Made::Image(image.clone())));
                }
                (Use::Map(kind), image) => {
                    let map = image.clone().map(|image| ModelMap::new(kind, image));
                    made.push((id.to_owned(), Made::Map(kind, map)));
                }
                (Use::Piece(Fetch::Image), image) => {
                    let piece = image.as_ref().map_or(Piece::Gone, |image| {
                        let red = image.rgba().chunks(4).map(|pixel| pixel[0]).collect();
                        let [width, height] = [image.width(), image.height()];
                        Piece::Red(width as usize, height as usize, Arc::new(red))
                    });
                    made.push((id.to_owned(), Made::Piece(piece)));
                }
                _ => {}
            }
        }
    }
    (made, wrong)
}
