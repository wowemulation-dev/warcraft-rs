//! M2 bounding collision mesh access.

use crate::model::M2Model;

/// Decoded M2 bounding collision mesh in model space.
#[derive(Debug, Clone, PartialEq)]
pub struct M2CollisionMesh {
    /// Collision vertices as `[x, y, z]` triples.
    pub vertices: Vec<[f32; 3]>,
    /// Triangle vertex indices, three per triangle.
    pub triangles: Vec<[u32; 3]>,
}

/// Decode the preserved bounding vertices and triangle indices.
pub fn decode_collision_mesh(vertices: &[u8], triangles_raw: &[u8]) -> Option<M2CollisionMesh> {
    if vertices.len() < 12 || !vertices.len().is_multiple_of(12) {
        return None;
    }
    if triangles_raw.len() < 6 || !triangles_raw.len().is_multiple_of(6) {
        return None;
    }
    let vertices: Vec<[f32; 3]> = vertices
        .as_chunks::<12>()
        .0
        .iter()
        .map(|chunk| {
            [
                f32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                f32::from_le_bytes(chunk[8..12].try_into().unwrap()),
            ]
        })
        .collect();
    let mut triangles = Vec::with_capacity(triangles_raw.len() / 6);
    for chunk in triangles_raw.as_chunks::<6>().0 {
        let a = u16::from_le_bytes(chunk[0..2].try_into().unwrap());
        let b = u16::from_le_bytes(chunk[2..4].try_into().unwrap());
        let c = u16::from_le_bytes(chunk[4..6].try_into().unwrap());
        if usize::from(a) >= vertices.len()
            || usize::from(b) >= vertices.len()
            || usize::from(c) >= vertices.len()
        {
            return None;
        }
        triangles.push([u32::from(a), u32::from(b), u32::from(c)]);
    }
    Some(M2CollisionMesh {
        vertices,
        triangles,
    })
}

impl M2Model {
    /// Return the bounding collision mesh stored in the M2 header, if present.
    ///
    /// The render mesh is not used for collision in World of Warcraft; the
    /// header references a separate low-detail bounding mesh.
    #[must_use]
    pub fn collision_mesh(&self) -> Option<M2CollisionMesh> {
        decode_collision_mesh(
            &self.raw_data.bounding_vertices,
            &self.raw_data.bounding_triangles,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_collision_mesh() {
        let mut vertices = Vec::new();
        for value in [0.0f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        let mut triangles = Vec::new();
        for value in [0u16, 1, 2] {
            triangles.extend_from_slice(&value.to_le_bytes());
        }
        let mesh = decode_collision_mesh(&vertices, &triangles).unwrap();
        assert_eq!(
            mesh.vertices,
            vec![[0.0, 1.0, 2.0], [3.0, 4.0, 5.0], [6.0, 7.0, 8.0]]
        );
        assert_eq!(mesh.triangles, vec![[0, 1, 2]]);
    }

    #[test]
    fn rejects_out_of_range_indices() {
        let mut vertices = Vec::new();
        for value in [0.0f32; 9] {
            vertices.extend_from_slice(&value.to_le_bytes());
        }
        let mut triangles = Vec::new();
        for value in [0u16, 1, 3] {
            triangles.extend_from_slice(&value.to_le_bytes());
        }
        assert!(decode_collision_mesh(&vertices, &triangles).is_none());
    }
}
