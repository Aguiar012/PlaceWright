//! What a game's places and models use each image and mesh as, which says what is worth
//! making of it. A use this does not find costs a player the time to make it, no more.

use std::collections::{BTreeSet, HashMap};

use placewright_core::{DataModel, Reader, Value};
use placewright_physics::Fit;
use placewright_render::MapKind;

use crate::report::Use;

/// One thing an image or a mesh is used as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Want {
    /// An image, whole or over a custom mesh.
    Image(Option<MapKind>),
    /// A mesh to collide as, cut so.
    Fit(Fit),
}

/// What each asset is used as, by every way it is named.
#[derive(Clone, Debug, Default)]
pub struct Wants(HashMap<String, BTreeSet<Want>>);

/// What an image is made ready as where nothing says what it is for: an image on a face or
/// in an interface, and one over a mesh.
const UNTOLD: [Want; 2] = [Want::Image(None), Want::Image(Some(MapKind::Over))];

impl Wants {
    /// Notes one use of what `name` names.
    pub fn note(&mut self, name: &str, want: Want) {
        self.0.entry(name.to_owned()).or_default().insert(want);
    }

    /// Notes what scripts name, which may use it as anything they can set.
    pub fn note_scripts<'u>(&mut self, uses: impl IntoIterator<Item = &'u Use>) {
        for used in uses.into_iter().filter(|used| used.line.is_some()) {
            for want in UNTOLD {
                self.note(&used.reference, want);
            }
        }
    }

    /// Notes what every instance of a place or a model names.
    pub fn note_tree(&mut self, model: &DataModel) {
        for id in model.descendants(model.root()).unwrap_or_default() {
            if let Some((mesh, fit)) = placewright_physics::collides_as(model, id) {
                self.note(&mesh, Want::Fit(fit));
            }
            let of = model.read(id);
            for (property, value) in model.properties(id).into_iter().flatten() {
                let (Value::Content(Some(name)) | Value::String(name)) = value else {
                    continue;
                };
                // A script's text, or anything else that is no name.
                if name.len() > 512 || !name.contains("://") {
                    continue;
                }
                for want in as_images(of, property) {
                    self.note(name, want);
                }
            }
        }
    }

    /// What an image of these names is used as.
    pub(super) fn of_image(&self, names: &[&str]) -> BTreeSet<Want> {
        let mut wants = self.of(names, |want| matches!(want, Want::Image(_)));
        if wants.is_empty() {
            wants.extend(UNTOLD);
        }
        wants
    }

    /// How closely parts collide as a mesh of these names.
    pub(super) fn of_mesh(&self, names: &[&str]) -> BTreeSet<Want> {
        self.of(names, |want| matches!(want, Want::Fit(_)))
    }

    fn of(&self, names: &[&str], is: impl Fn(&Want) -> bool) -> BTreeSet<Want> {
        let all = names.iter().filter_map(|name| self.0.get(*name)).flatten();
        all.filter(|want| is(want)).copied().collect()
    }
}

/// What a property of an instance has its image drawn as.
fn as_images(of: Reader<'_>, property: &str) -> Vec<Want> {
    let map = |kind| vec![Want::Image(Some(kind))];
    let is = |start: &str| property.starts_with(start);
    let mut wants = if is("NormalMap") {
        map(MapKind::Normal)
    } else if ["RoughnessMap", "MetalnessMap", "EmissiveMask"]
        .into_iter()
        .any(is)
    {
        map(MapKind::Grey)
    } else if of.is("SurfaceAppearance") || of.is("MaterialVariant") {
        match of.item_name("AlphaMode").as_deref() {
            // It is blended and not cut on a part that is seen through.
            Some("Transparency") => [map(MapKind::Cut), map(MapKind::Over)].concat(),
            Some("TintMask" | "Opaque") => map(MapKind::Color),
            _ if of.is("MaterialVariant") => map(MapKind::Color),
            _ => map(MapKind::Over),
        }
    } else if of.is("MeshPart") || of.is("DataModelMesh") {
        map(MapKind::Over)
    } else if of.is("Decal") {
        UNTOLD.to_vec()
    } else {
        vec![Want::Image(None)]
    };
    // The ground copies them whole.
    if of.is("MaterialVariant") || of.is("TerrainDetail") {
        wants.push(Want::Image(None));
    }
    wants
}
