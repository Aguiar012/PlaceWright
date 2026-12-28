//! A mesh ready for the device as bytes, in the form [`placewright_mesh::Kept`] writes.

use placewright_mesh::{Fewer, Kept};

use crate::ModelMesh;

impl ModelMesh {
    /// Writes it whole to be kept. `None` for a mesh with bones, which is bent by what its
    /// file says and so is read from that.
    pub fn write(&self) -> Option<Vec<u8>> {
        self.write_in(None)
    }

    /// Writes it to be kept, whole or with its corners in fewer bits.
    pub fn write_in(&self, fewer: Option<Fewer>) -> Option<Vec<u8>> {
        if self.bends.is_some() || self.bend.is_some() {
            return None;
        }
        let kept = Kept {
            corners: self.vertices.clone(),
            indices: self.indices.clone(),
            levels: self.levels.clone(),
            strays: self.strays.clone(),
            low: self.low,
            high: self.high,
        };
        kept.write(fewer)
    }

    /// Whether bytes are what [`write`](Self::write) wrote, and not a mesh's file.
    pub fn is_kept(bytes: &[u8]) -> bool {
        placewright_mesh::is_kept(bytes)
    }

    /// Reads what [`write`](Self::write) wrote. `None` for bytes that are not whole, or
    /// that name a corner there is none of.
    pub fn read(bytes: &[u8]) -> Option<ModelMesh> {
        let kept = Kept::read(bytes)?;
        Some(ModelMesh {
            vertices: kept.corners,
            indices: kept.indices,
            levels: kept.levels,
            strays: kept.strays,
            low: kept.low,
            high: kept.high,
            bends: None,
            bend: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use placewright_mesh::{Bone, Frame, Mesh, Vertex};

    use super::*;

    /// A sheet of so many squares a side, a little uneven.
    fn sheet(across: u32) -> Mesh {
        let at = |x: u32, y: u32| Vertex {
            position: [x as f32, (x * y % 5) as f32 * 0.01, y as f32],
            normal: [0.0, 1.0, 0.0],
            uv: [x as f32, y as f32].map(|n| n / across as f32),
            color: [255, x as u8, y as u8, 255],
        };
        let side = across + 1;
        let vertices = (0..side * side).map(|n| at(n % side, n / side)).collect();
        let squares = (0..across * across).map(|n| (n / across) * side + n % across);
        let triangles = squares
            .flat_map(|n| [[n, n + side, n + 1], [n + 1, n + side, n + side + 1]])
            .collect();
        Mesh {
            vertices,
            triangles,
            ..Default::default()
        }
    }

    #[test]
    fn a_kept_mesh_is_the_one_made_as_it_loads() {
        let made = ModelMesh::with_levels(sheet(48));
        assert!(made.levels.len() > 1, "it has lesser levels");
        let kept = made.write().unwrap();
        assert!(ModelMesh::is_kept(&kept));
        // Made again, it is the same.
        let again = ModelMesh::with_levels(sheet(48));
        assert_eq!(again.write().as_ref(), Some(&kept));
        let read = ModelMesh::read(&kept).unwrap();
        assert_eq!(read.vertices, made.vertices);
        assert_eq!(read.indices, made.indices);
        assert_eq!((&read.levels, &read.strays), (&made.levels, &made.strays));
        assert_eq!((read.low, read.high), (made.low, made.high));
        for end in [0, 6, 7, 40, 60, kept.len() / 2, kept.len() - 1] {
            assert!(ModelMesh::read(&kept[..end]).is_none(), "{end}");
        }
        let mut wrong = kept;
        let last = wrong.len() - 1;
        wrong[last] = 255;
        assert!(ModelMesh::read(&wrong).is_none());
    }

    #[test]
    fn a_mesh_with_bones_is_not_kept() {
        let mut mesh = sheet(2);
        mesh.bones.push(Bone {
            name: "Root".to_owned(),
            parent: None,
            rest: Frame {
                rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                position: [0.0; 3],
            },
        });
        assert!(ModelMesh::with_levels(mesh).write().is_none());
    }
}
