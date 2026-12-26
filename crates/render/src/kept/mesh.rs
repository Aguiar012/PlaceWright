//! A mesh ready for the device as bytes.
//!
//! ```text
//! "PWMESH" | version u8 | low, high: 6 f32 | corners' bytes u32 | corners of triangles u32
//!   | levels u8: start u32, end u32 | strays u8: f32 | the corners | the triangles, u32 each
//! ```
//!
//! Numbers are little-endian.

use crate::kept::{take, take_bytes, take_u32};
use crate::models::model::MODEL_VERTEX_BYTES;
use crate::ModelMesh;

const HEAD: &[u8] = b"PWMESH\x01";

impl ModelMesh {
    /// Writes it to be kept. `None` for a mesh with bones, which is bent by what its file
    /// says and so is read from that.
    pub fn write(&self) -> Option<Vec<u8>> {
        if self.bends.is_some() || self.bend.is_some() {
            return None;
        }
        let mut out = HEAD.to_vec();
        out.extend(
            self.low
                .iter()
                .chain(&self.high)
                .flat_map(|n| n.to_le_bytes()),
        );
        for count in [self.vertices.len(), self.indices.len()] {
            out.extend(u32::try_from(count).ok()?.to_le_bytes());
        }
        out.push(u8::try_from(self.levels.len()).ok()?);
        for level in &self.levels {
            out.extend(level.start.to_le_bytes());
            out.extend(level.end.to_le_bytes());
        }
        out.push(u8::try_from(self.strays.len()).ok()?);
        out.extend(self.strays.iter().flat_map(|n| n.to_le_bytes()));
        out.extend(&self.vertices);
        out.extend(self.indices.iter().flat_map(|n| n.to_le_bytes()));
        Some(out)
    }

    /// Whether bytes are what [`write`](Self::write) wrote, and not a mesh's file.
    pub fn is_kept(bytes: &[u8]) -> bool {
        bytes.starts_with(HEAD)
    }

    /// Reads what [`write`](Self::write) wrote. `None` for bytes that are not whole, or
    /// that name a corner there is none of.
    pub fn read(bytes: &[u8]) -> Option<ModelMesh> {
        let mut left = bytes.strip_prefix(HEAD)?;
        let left = &mut left;
        let mut box_round = [0.0; 6];
        for number in &mut box_round {
            *number = f32::from_le_bytes(take(left)?);
        }
        let [a, b, c, d, e, f] = box_round;
        let (corners, count) = (take_u32(left)?, take_u32(left)?);
        let [levels] = take(left)?;
        let levels: Option<Vec<_>> = (0..levels)
            .map(|_| Some(take_u32(left)?..take_u32(left)?))
            .collect();
        let levels = levels?;
        let [strays] = take(left)?;
        let strays: Option<Vec<f32>> = (0..strays)
            .map(|_| take(left).map(f32::from_le_bytes))
            .collect();
        let vertices = take_bytes(left, corners as usize)?.to_vec();
        let indices = take_bytes(left, (count as usize).checked_mul(4)?)?;
        let indices: Vec<u32> = (indices.chunks_exact(4))
            .map(|n| u32::from_le_bytes([n[0], n[1], n[2], n[3]]))
            .collect();
        let corners = vertices.len() / MODEL_VERTEX_BYTES;
        let sound = left.is_empty()
            && vertices.len() % MODEL_VERTEX_BYTES == 0
            && levels.iter().all(|l| l.start <= l.end && l.end <= count)
            && indices.iter().all(|n| (*n as usize) < corners);
        sound.then_some(ModelMesh {
            vertices,
            indices,
            levels,
            strays: strays?,
            low: [a, b, c],
            high: [d, e, f],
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
