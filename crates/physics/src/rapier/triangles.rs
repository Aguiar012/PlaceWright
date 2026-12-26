//! The shapes of surfaces of triangles, one for all worlds of the process that hold the
//! same surface: a server and a client in one game hold the same ground.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use rapier3d::parry::shape::{Shape, SharedShape};

use super::*;

/// The shapes made that some world may still hold, by what they are made of.
struct Made {
    shapes: HashMap<u64, Weak<dyn Shape>>,
    /// How many may be kept before those no world holds are let go.
    room: usize,
}

/// The fewest [`Made::room`] is.
const ROOM: usize = 64;

static MADE: Mutex<Option<Made>> = Mutex::new(None);

fn name_of(positions: &[Vector], triangles: &[[u32; 3]]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for position in positions {
        position.to_array().map(f32::to_bits).hash(&mut hasher);
    }
    triangles.hash(&mut hasher);
    hasher.finish()
}

fn is_of(shape: &dyn Shape, positions: &[Vector], triangles: &[[u32; 3]]) -> bool {
    shape
        .as_trimesh()
        .is_some_and(|mesh| mesh.vertices() == positions && mesh.indices() == triangles)
}

/// The shape of a surface: one a world holds that is of the same triangles, or a new one.
pub(super) fn shape_of(
    mut positions: Vec<Vector>,
    mut triangles: Vec<[u32; 3]>,
) -> Option<SharedShape> {
    let name = name_of(&positions, &triangles);
    let made = || MADE.lock().unwrap_or_else(PoisonError::into_inner);
    let known = made()
        .as_ref()
        .and_then(|made| made.shapes.get(&name)?.upgrade());
    if let Some(shape) = known.filter(|shape| is_of(&**shape, &positions, &triangles)) {
        return Some(SharedShape(shape));
    }
    positions.shrink_to_fit();
    triangles.shrink_to_fit();
    let shape = SharedShape::trimesh(positions, triangles).ok()?;
    let mut made = made();
    let made = made.get_or_insert_with(|| Made {
        shapes: HashMap::new(),
        room: ROOM,
    });
    if made.shapes.len() >= made.room {
        made.shapes.retain(|_, shape| shape.strong_count() > 0);
        made.room = ROOM.max(made.shapes.len() * 2);
    }
    made.shapes.insert(name, Arc::downgrade(&shape.0));
    Some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slope(height: f32) -> (Vec<Vector>, Vec<[u32; 3]>) {
        let corners = [[0.0, 0.0, 0.0], [4.0, height, 0.0], [0.0, 0.0, 4.0]];
        (corners.map(vector).to_vec(), vec![[0, 1, 2]])
    }

    #[test]
    fn the_same_surface_is_one_shape_for_as_long_as_it_is_held() {
        let of = |height| {
            let (positions, triangles) = slope(height);
            shape_of(positions, triangles).unwrap()
        };
        let (one, same, other) = (of(1.5), of(1.5), of(2.5));
        assert!(Arc::ptr_eq(&one.0, &same.0));
        assert!(!Arc::ptr_eq(&one.0, &other.0));
        let held = Arc::downgrade(&one.0);
        drop((one, same));
        assert!(held.upgrade().is_none(), "kept with nobody to hold it");
        let (positions, triangles) = slope(1.5);
        assert!(is_of(&*of(1.5).0, &positions, &triangles));
        // Those let go do not pile up.
        for n in 0..1000 {
            drop(of(10.0 + n as f32));
        }
        let made = MADE.lock().unwrap();
        assert!(made.as_ref().unwrap().shapes.len() <= 2 * ROOM);
    }
}
