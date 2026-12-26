//! What a script reads from an instance that the tree does not keep as it is read: what
//! follows from other properties, and the services the root and the workspace name.

use std::sync::LazyLock;

use rustc_hash::FxHashSet;

use placewright_core::{constraint, effects, model, DataModel, InstanceId, Value};

use crate::runtime::Shared;

/// Every name [`read`] gives something for, but those the interface and the sensors know
/// by functions of their own. One that is missing here reads as the tree has it.
const NAMES: &[&str] = &[
    // The root, the workspace and models.
    "Workspace",
    "workspace",
    "RunService",
    "lighting",
    model::WORLD_PIVOT,
    "FrameNumber",
    "Terrain",
    "DistributedGameTime",
    // Attachments and constraints.
    "WorldCFrame",
    "WorldPosition",
    "WorldOrientation",
    "WorldRotation",
    "WorldAxis",
    "WorldSecondaryAxis",
    "TransformedCFrame",
    "TransformedWorldCFrame",
    "Active",
    "CurrentAngle",
    "CurrentPosition",
    "CurrentDistance",
    "CurrentLength",
    "WorldRotationAxis",
    // Effects, animation and sound.
    "VelocitySpread",
    "Length",
    "ValueType",
    "Looped",
    "Priority",
    "EvaluationThrottled",
    "RootMotion",
    "RootMotionWeight",
    "TimePosition",
    "IsPlaying",
    "IsPaused",
    "PlaybackLoudness",
    "PeakLevel",
    "RmsLevel",
    "Connected",
    // Players and characters.
    "RootPart",
    "NumPlayers",
    "numPlayers",
    "localPlayer",
    "Torso",
    "LeftLeg",
    "RightLeg",
    "CageOriginWorld",
    "ImportOriginWorld",
    "ReferenceOriginWorld",
    // Parts, solids and regions.
    "MeshSize",
    "ExtentsCFrame",
    "AreHingesDetected",
    "AssemblyMass",
    "AssemblyCenterOfMass",
    "AssemblyRootPart",
    "AssemblyLinearVelocity",
    "AssemblyAngularVelocity",
    "Velocity",
    "RotVelocity",
    "Mass",
    "CenterOfMass",
    "CurrentPhysicalProperties",
    "SpecificGravity",
    "Friction",
    "Elasticity",
    "ExtentsSize",
    "ResizeIncrement",
    "ResizeableFaces",
    "CollisionGroupId",
    "SizeInCells",
    "IsSmooth",
    // Devices and the mouse.
    "TouchEnabled",
    "TouchScreenEnabled",
    "KeyboardEnabled",
    "MouseEnabled",
    "GamepadEnabled",
    "AccelerometerEnabled",
    "GyroscopeEnabled",
    "VREnabled",
    "PreferredInput",
    "OnScreenKeyboardVisible",
    "OnScreenKeyboardPosition",
    "OnScreenKeyboardSize",
    "UserHeadCFrame",
    "X",
    "Y",
    "ViewSizeX",
    "ViewSizeY",
    "UnitRay",
    "Origin",
    "Hit",
    "Target",
    "TargetSurface",
    // The interface, the camera and the language.
    "MenuIsOpen",
    "IsModalDialog",
    "ReducedMotionEnabled",
    "IsWindows",
    "PreferredTransparency",
    "PreferredTextSize",
    "ViewportDisplaySize",
    "TopbarInset",
    "PreferredBinding",
    "ScreenOrientation",
    "CurrentScreenOrientation",
    "DiagonalFieldOfView",
    "MaxAxisFieldOfView",
    "NearPlaneZ",
    "SystemLocaleId",
    "RobloxLocaleId",
];

/// Whether [`read`] may give something for a name, or it must first be brought up to
/// date. Both ways a script's read may take ask this, so a name that is missing from
/// [`NAMES`] is missing in every test of what it names.
pub(super) fn is_one(key: &str) -> bool {
    static ALL: LazyLock<FxHashSet<&str>> = LazyLock::new(|| NAMES.iter().copied().collect());
    ALL.contains(key)
        || crate::interface::gui::is_worked_out(key)
        || placewright_core::sensor::is_output(key)
}

/// The value, or `None` for a property that reads as the tree keeps it.
pub(crate) fn read(shared: &Shared, model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    is_one(key).then(|| found(shared, model, id, key)).flatten()
}

fn found(shared: &Shared, model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    let service = |class: &str| Some(Value::Instance(model.service(class)));
    if id == model.root() {
        match key {
            "Workspace" | "workspace" => return service("Workspace"),
            "RunService" => return service("RunService"),
            "lighting" => return service("Lighting"),
            _ => {}
        }
    }
    match key {
        model::WORLD_PIVOT if model.is_a(id, model::CLASS) == Ok(true) => {
            Some(Value::CFrame(match model.read(id).cframe(key) {
                Some(own) => own,
                None => model::pivot(model, id),
            }))
        }
        "FrameNumber" if model.is_a(id, "RunService") == Ok(true) => {
            Some(Value::Int(shared.frames.get()))
        }
        // A file does not store `Workspace.Terrain`: it is the workspace's one `Terrain`,
        // wherever that is among its children.
        "Terrain" if model.is_a(id, "Workspace") == Ok(true) => {
            match model.read(id).instance(key) {
                Some(_) => None,
                None => {
                    let found = model.find_first_child_of_class(id, key).ok().flatten();
                    Some(Value::Instance(found))
                }
            }
        }
        _ => constraint::worked_out(model, id, key)
            .or_else(|| effects::worked_out(model, id, key))
            .or_else(|| crate::playback::animation::worked_out(model, id, key))
            .or_else(|| crate::playback::sound::worked_out(shared, model, id, key))
            .or_else(|| crate::characters::worked_out(model, id, key))
            .or_else(|| crate::solid::worked_out(model, id, key))
            .or_else(|| crate::world::parts::worked_out(shared, id, key))
            .or_else(|| crate::world::cells::worked_out(model, id, key))
            .or_else(|| crate::interface::worked_out(shared, model, id, key))
            .or_else(|| crate::camera::worked_out(model, id, key))
            .or_else(|| crate::localization::worked_out(shared, model, id, key)),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    use placewright_core::DataModel;

    use super::{found, is_one};
    use crate::{OutputLevel, Runtime};

    #[test]
    fn every_name_that_is_worked_out_is_listed() {
        let classes = Rc::new(placewright_classdata::class_db());
        let model = Rc::new(RefCell::new(DataModel::new(classes.clone())));
        let runtime = Runtime::new(model.clone(), |_: OutputLevel, _: &str| {}).unwrap();
        let shared = &runtime.shared;
        let names: BTreeSet<Rc<str>> = classes
            .classes()
            .flat_map(|class| class.own_properties().map(|property| property.name.clone()))
            .collect();
        let mut missing = Vec::new();
        for class in classes.classes() {
            let made = model.borrow_mut().create_unchecked(class.name());
            let Ok(id) = made else { continue };
            let model = model.borrow();
            for name in &names {
                let has = classes.property(class.name(), name).is_some();
                if has && !is_one(name) && found(shared, &model, id, name).is_some() {
                    missing.push(format!("{}.{name}", class.name()));
                }
            }
        }
        assert_eq!(missing, Vec::<String>::new());
    }
}
