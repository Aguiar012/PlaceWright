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
    /// A mesh's file as it came: what is fitted round a body or fits clothes to one, and
    /// what a script names, which may read any of it.
    File,
    /// A sound heard from a place in the world: a `Sound` under a part or an attachment.
    Placed,
    /// A sound heard as it is, from all round: any other use of one.
    Around,
}

/// What each asset is used as, by every way it is named.
#[derive(Clone, Debug, Default)]
pub struct Wants(HashMap<String, BTreeSet<Want>>);

/// What an image is made ready as where nothing says what it is for: an image on a face or
/// in an interface, and one over a mesh.
const UNTOLD: [Want; 2] = [Want::Image(None), Want::Image(Some(MapKind::Over))];

impl Wants {
    /// Notes one use of what `name` names. Spaces after it are no part of the name, as a
    /// pack has it.
    pub fn note(&mut self, name: &str, want: Want) {
        let name = name.trim_end_matches(' ');
        self.0.entry(name.to_owned()).or_default().insert(want);
    }

    /// Notes what scripts name, which may use it as anything they can set.
    pub fn note_scripts<'u>(&mut self, uses: impl IntoIterator<Item = &'u Use>) {
        for used in uses.into_iter().filter(|used| used.line.is_some()) {
            for want in UNTOLD.into_iter().chain([Want::File, Want::Around]) {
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
                if of.is("Sound") || of.is("AudioPlayer") {
                    self.note(name, heard(model, id));
                }
                let fitted = property.starts_with("Cage") || property.starts_with("Reference");
                if fitted || wraps(model, id) {
                    self.note(name, Want::File);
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

    /// Where a sound of these names is heard from.
    pub(super) fn of_sound(&self, names: &[&str]) -> BTreeSet<Want> {
        self.of(names, |want| matches!(want, Want::Placed | Want::Around))
    }

    /// Whether a mesh of these names is wanted as its file, and not only ready to draw
    /// and to collide.
    pub(crate) fn keeps_file(&self, names: &[&str]) -> bool {
        !self.of(names, |want| *want == Want::File).is_empty()
    }

    fn of(&self, names: &[&str], is: impl Fn(&Want) -> bool) -> BTreeSet<Want> {
        let all = names.iter().filter_map(|name| self.0.get(*name)).flatten();
        all.filter(|want| is(want)).copied().collect()
    }
}

/// Where the sound of an instance is heard from.
fn heard(model: &DataModel, id: placewright_core::InstanceId) -> Want {
    let parent = model.parent(id).ok().flatten();
    let placed = parent.is_some_and(|parent| {
        let of = model.read(parent);
        of.is("BasePart") || of.is("Attachment")
    });
    if model.read(id).is("Sound") && placed {
        Want::Placed
    } else {
        Want::Around
    }
}

/// Whether an instance is fitted round a body, or has clothes fitted to it: one that holds
/// a `WrapLayer` or a `WrapTarget`.
fn wraps(model: &DataModel, id: placewright_core::InstanceId) -> bool {
    let children = model.children(id).unwrap_or_default();
    children.into_iter().any(|child| {
        let of = model.read(child);
        of.is("WrapLayer") || of.is("WrapTarget")
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_says_where_its_sounds_are_heard_and_which_meshes_are_wanted_as_files() {
        let classes = std::rc::Rc::new(placewright_classdata::class_db());
        let mut model = DataModel::new(classes);
        let root = Some(model.root());
        let mut put = |class: &str, parent: Option<_>, property: &str, name: &str| {
            let id = model.create(class).unwrap();
            if !property.is_empty() {
                model
                    .set_unchecked(id, property, Value::string(name))
                    .unwrap();
            }
            model.set_parent(id, parent).unwrap();
            id
        };
        let part = put("Part", root, "", "");
        put("Sound", Some(part), "SoundId", "rbxassetid://1");
        put("Sound", Some(part), "SoundId", "rbxassetid://2");
        let folder = put("Folder", root, "", "");
        put("Sound", Some(folder), "SoundId", "rbxassetid://2");
        let plain = put("MeshPart", root, "MeshId", "rbxassetid://3");
        let worn = put("MeshPart", root, "MeshId", "rbxassetid://4");
        put("WrapLayer", Some(worn), "CageMeshId", "rbxassetid://5 ");
        let _ = plain;
        let mut wants = Wants::default();
        wants.note_tree(&model);
        // Heard from a part alone; from a part and from all round; and by no tree.
        assert_eq!(wants.of_sound(&["rbxassetid://1"]), [Want::Placed].into());
        let both = wants.of_sound(&["placewright://s", "rbxassetid://2"]);
        assert_eq!(both, [Want::Placed, Want::Around].into());
        assert!(wants.of_sound(&["rbxassetid://9"]).is_empty());
        // A mesh that is only drawn, one that wears clothes fitted to it, and its cage.
        assert!(!wants.keeps_file(&["rbxassetid://3"]));
        assert!(wants.keeps_file(&["rbxassetid://4"]));
        assert!(wants.keeps_file(&["rbxassetid://5"]));
    }
}
