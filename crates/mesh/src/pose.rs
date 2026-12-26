//! Bending a skinned mesh to where its bones are.

use rustc_hash::FxHashMap;

use crate::face::steps;
use crate::math::unit;
use crate::Mesh;

/// A place and a turn: a row-major rotation, whose columns are the thing's own axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub position: [f32; 3],
    pub rotation: [[f32; 3]; 3],
}

impl Frame {
    pub const IDENTITY: Frame = Frame {
        position: [0.0; 3],
        rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    pub(crate) fn turn(&self, v: [f32; 3]) -> [f32; 3] {
        self.rotation
            .map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    }

    pub(crate) fn place(&self, v: [f32; 3]) -> [f32; 3] {
        let turned = self.turn(v);
        [0, 1, 2].map(|axis| turned[axis] + self.position[axis])
    }

    /// `inner`, given in this frame, in the space this frame is given in.
    pub fn then(&self, inner: &Frame) -> Frame {
        let (a, b) = (&self.rotation, &inner.rotation);
        Frame {
            position: self.place(inner.position),
            rotation: [0, 1, 2].map(|row| {
                [0, 1, 2].map(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum::<f32>())
            }),
        }
    }

    /// The frame that undoes this one, whose turn is a pure one.
    pub fn inverse(&self) -> Frame {
        let r = &self.rotation;
        let back = Frame {
            position: [0.0; 3],
            rotation: [0, 1, 2].map(|row| [0, 1, 2].map(|column| r[column][row])),
        };
        Frame {
            position: back.turn(self.position.map(|n| -n)),
            rotation: back.rotation,
        }
    }

    pub(crate) fn is_finite(&self) -> bool {
        let numbers = self.rotation.iter().flatten().chain(&self.position);
        numbers.copied().all(f32::is_finite)
    }
}

/// Where a mesh's bones are, by name, in the part's own space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    pub bones: Vec<(std::sync::Arc<str>, Frame)>,
    /// How the bones that are parts of a body have moved from where they rest, by name, in
    /// the part's own space. `bones` counts before these.
    pub limbs: Vec<(std::sync::Arc<str>, Frame)>,
    /// What of the mesh is at the middle of the part.
    pub middle: [f32; 3],
    /// How much larger the part is than its mesh, along each axis.
    pub scale: [f32; 3],
    /// How far each of a face's [controls](crate::FACE_CONTROLS) is, by its number, 0
    /// to 1. One not named is 0.
    pub face: Vec<(u8, f32)>,
}

impl Pose {
    /// A step given in the part's space as one of the points of the mesh.
    fn on_mesh(&self, step: &Frame) -> Frame {
        let scale = self.scale.map(|n| if n.is_normal() { n } else { 1.0 });
        let rotation = [0, 1, 2]
            .map(|row| [0, 1, 2].map(|axis| step.rotation[row][axis] * scale[axis] / scale[row]));
        let turn = Frame {
            position: [0.0; 3],
            rotation,
        };
        let middle = turn.turn(self.middle);
        Frame {
            position: [0, 1, 2]
                .map(|axis| step.position[axis] / scale[axis] + self.middle[axis] - middle[axis]),
            rotation,
        }
    }
}

impl Mesh {
    /// For each bone, what takes a point of the mesh from where it rests to where `pose`
    /// has the bone, still at the mesh's own scale. A bone the pose does not name keeps
    /// its place on its parent, moved as the poses of the face have it.
    pub fn moved(&self, pose: &Pose) -> Vec<Frame> {
        let mut named: FxHashMap<&str, &Frame> = FxHashMap::default();
        for (name, frame) in &pose.bones {
            named.entry(name).or_insert(frame);
        }
        let limbs: FxHashMap<&str, Frame> = pose
            .limbs
            .iter()
            .map(|(name, step)| (&**name, pose.on_mesh(step)))
            .collect();
        let face = if self.face.is_empty() || pose.face.is_empty() {
            Vec::new()
        } else {
            steps(&self.face, &pose.face, self.bones.len())
        };
        let mut moved: Vec<Frame> = Vec::with_capacity(self.bones.len());
        for (at, bone) in self.bones.iter().enumerate() {
            let found = named.get(bone.name.as_str()).map(|now| {
                let mut now = **now;
                for axis in 0..3 {
                    if pose.scale[axis].is_normal() {
                        now.position[axis] /= pose.scale[axis];
                    }
                }
                now.then(&bone.rest.inverse())
            });
            let from_parent = bone.parent.and_then(|parent| moved.get(parent).copied());
            let on_parent = || {
                let on_parent = from_parent.unwrap_or(Frame::IDENTITY);
                match face.get(at).copied().flatten() {
                    Some(step) => {
                        let stepped = bone.rest.then(&step).then(&bone.rest.inverse());
                        on_parent.then(&stepped)
                    }
                    None => on_parent,
                }
            };
            let limb = || limbs.get(bone.name.as_str()).copied();
            moved.push(found.or_else(limb).unwrap_or_else(on_parent));
        }
        moved
    }

    /// The mesh with its vertices [moved](Self::moved) to where `pose` puts its bones.
    pub fn posed(&self, pose: &Pose) -> Mesh {
        let moved = self.moved(pose);
        let mut out = self.clone();
        for (vertex, weights) in out.vertices.iter_mut().zip(&self.weights) {
            let (mut position, mut normal) = ([0.0; 3], [0.0; 3]);
            for (bone, share) in weights.iter().filter(|(_, share)| *share > 0.0) {
                let Some(moved) = moved.get(usize::from(*bone)) else {
                    continue;
                };
                let (p, n) = (moved.place(vertex.position), moved.turn(vertex.normal));
                for axis in 0..3 {
                    position[axis] += p[axis] * share;
                    normal[axis] += n[axis] * share;
                }
            }
            vertex.position = position;
            vertex.normal = unit(normal);
        }
        out
    }
}
