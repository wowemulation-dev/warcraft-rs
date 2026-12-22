//! Cataclysm per-MCNK blend mesh chunks (`MCBB`, `MCBI`, `MCBV`).
//!
//! Cataclysm 4.3.4 root MCNKs can carry a per-chunk blend mesh made of three
//! subchunks:
//!
//! - `MCBB` (8 bytes): `map_object_id: u32`, `count: u32`
//! - `MCBI`: `count` little-endian `u16` indices
//! - `MCBV`: `count` 36-byte vertices
//!
//! The `map_object_id` matches a `MODF` WMO placement unique ID. Vertex
//! positions and normals use the same YZX component order relative to the
//! linked WMO local frame as the MoP `MBNV` blend mesh vertices. The trailing
//! 12 bytes of each vertex are laid out as one `f32` in `[0.0, 1.0]` and two
//! four-byte color records. Observed values are preserved verbatim; their
//! exact engine meaning is not documented by the 4.3.4 client.
//!
//! Verified against `wowdecomp15595` (4.3.4 build 15595):
//! `CMapChunk::ProcessIffChunks` (`MapChunk.cpp`, offset `0x0073B0B0`) has no
//! `MCBB`/`MCBI`/`MCBV` cases, `CMapChunk` stores no blend-mesh fields, and
//! neither 4.3.4 executable contains the chunk-ID constants. The 4.3.4 client
//! skips these subchunks, so they are likely editor or prototype data. The
//! parser exposes them typed for inspection and round-tripping.

use binrw::{BinRead, BinWrite};
use std::io::Cursor;

/// Cataclysm 8-byte `MCBB` payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct CataclysmBlendBatch {
    /// `MODF` unique ID of the linked WMO placement.
    pub map_object_id: u32,

    /// Number of `MCBI` indices and `MCBV` vertices.
    pub count: u32,
}

/// Cataclysm 36-byte `MCBV` vertex.
#[derive(Debug, Clone, Copy, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct CataclysmBlendVertex {
    /// Position in YZX order relative to the linked WMO local frame.
    pub position: [f32; 3],

    /// Normal in YZX order relative to the linked WMO local frame.
    pub normal: [f32; 3],

    /// Scalar observed in `[0.0, 1.0]`; likely a blend weight.
    pub weight: f32,

    /// First color record (stored as four raw bytes, observed RGBX).
    pub color: [u8; 4],

    /// Second color record (stored as four raw bytes, observed RGBX).
    pub lighting: [u8; 4],
}

impl CataclysmBlendVertex {
    /// On-disk vertex size in bytes.
    pub const SIZE: usize = 36;

    /// Position converted to WMO local `(X, Y, Z)` order.
    #[must_use]
    pub fn wmo_local_position(&self) -> [f32; 3] {
        [self.position[2], self.position[0], self.position[1]]
    }

    /// Normal converted to WMO local `(X, Y, Z)` order.
    #[must_use]
    pub fn wmo_local_normal(&self) -> [f32; 3] {
        [self.normal[2], self.normal[0], self.normal[1]]
    }
}

/// Combined Cataclysm per-MCNK blend mesh payload.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CataclysmBlendChunk {
    /// Decoded 8-byte `MCBB` header.
    pub batch: CataclysmBlendBatch,

    /// `MCBI` vertex indices.
    pub indices: Vec<u16>,

    /// `MCBV` vertices.
    pub vertices: Vec<CataclysmBlendVertex>,
}

impl CataclysmBlendChunk {
    /// Parse the three Cataclysm blend subchunk payloads.
    ///
    /// Returns `None` when the payload sizes do not agree with the 8-byte
    /// `MCBB` count, so malformed or partial subchunks stay in
    /// `extra_subchunks` as raw bytes.
    #[must_use]
    pub fn parse(mcbb: &[u8], mcbi: &[u8], mcbv: &[u8]) -> Option<Self> {
        if mcbb.len() != 8 {
            return None;
        }
        let mut cursor = Cursor::new(mcbb);
        let batch = CataclysmBlendBatch::read_le(&mut cursor).ok()?;
        let count = usize::try_from(batch.count).ok()?;
        if count == 0
            || mcbi.len() != count.checked_mul(2)?
            || mcbv.len() != count.checked_mul(CataclysmBlendVertex::SIZE)?
        {
            return None;
        }

        let mut cursor = Cursor::new(mcbi);
        let mut indices = Vec::with_capacity(count);
        for _ in 0..count {
            indices.push(u16::read_le(&mut cursor).ok()?);
        }

        let mut cursor = Cursor::new(mcbv);
        let mut vertices = Vec::with_capacity(count);
        for _ in 0..count {
            vertices.push(CataclysmBlendVertex::read_le(&mut cursor).ok()?);
        }

        Some(Self {
            batch,
            indices,
            vertices,
        })
    }

    /// Return the `MCBB` payload bytes.
    #[must_use]
    pub fn mcbb_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(8));
        self.batch
            .write_le(&mut cursor)
            .expect("writing MCBB to Vec cannot fail");
        cursor.into_inner()
    }

    /// Return the `MCBI` payload bytes.
    #[must_use]
    pub fn mcbi_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.indices.len() * 2);
        for index in &self.indices {
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        bytes
    }

    /// Return the `MCBV` payload bytes.
    #[must_use]
    pub fn mcbv_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(
            self.vertices.len() * CataclysmBlendVertex::SIZE,
        ));
        for vertex in &self.vertices {
            vertex
                .write_le(&mut cursor)
                .expect("writing MCBV to Vec cannot fail");
        }
        cursor.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CataclysmBlendChunk {
        CataclysmBlendChunk {
            batch: CataclysmBlendBatch {
                map_object_id: 5_906_737,
                count: 3,
            },
            indices: vec![0, 1, 2],
            vertices: vec![
                CataclysmBlendVertex {
                    position: [1.0, 2.0, 3.0],
                    normal: [0.0, 1.0, 0.0],
                    weight: 1.0,
                    color: [124, 125, 125, 0],
                    lighting: [0, 0, 0, 0],
                },
                CataclysmBlendVertex {
                    position: [4.0, 5.0, 6.0],
                    normal: [0.0, 1.0, 0.0],
                    weight: 0.5,
                    color: [7, 5, 12, 0],
                    lighting: [148, 148, 148, 0],
                },
                CataclysmBlendVertex {
                    position: [7.0, 8.0, 9.0],
                    normal: [0.0, 1.0, 0.0],
                    weight: 0.0,
                    color: [0, 0, 0, 0],
                    lighting: [0, 0, 0, 0],
                },
            ],
        }
    }

    #[test]
    fn vertex_and_chunk_sizes_match_observed_layout() {
        assert_eq!(std::mem::size_of::<CataclysmBlendVertex>(), 36);
        assert_eq!(CataclysmBlendVertex::default().color, [0, 0, 0, 0]);
        let chunk = sample();
        assert_eq!(chunk.mcbb_bytes().len(), 8);
        assert_eq!(chunk.mcbi_bytes().len(), 6);
        assert_eq!(chunk.mcbv_bytes().len(), 108);
    }

    #[test]
    fn round_trip_parse_and_bytes() {
        let chunk = sample();
        let parsed = CataclysmBlendChunk::parse(
            &chunk.mcbb_bytes(),
            &chunk.mcbi_bytes(),
            &chunk.mcbv_bytes(),
        )
        .expect("valid payloads");
        assert_eq!(parsed, chunk);
        assert_eq!(parsed.mcbb_bytes(), chunk.mcbb_bytes());
        assert_eq!(parsed.mcbi_bytes(), chunk.mcbi_bytes());
        assert_eq!(parsed.mcbv_bytes(), chunk.mcbv_bytes());
    }

    #[test]
    fn rejects_mismatched_or_zero_counts() {
        let chunk = sample();
        let mcbb = chunk.mcbb_bytes();
        let mcbi = chunk.mcbi_bytes();
        let mcbv = chunk.mcbv_bytes();
        assert!(CataclysmBlendChunk::parse(&mcbb, &mcbi[..4], &mcbv).is_none());
        assert!(CataclysmBlendChunk::parse(&mcbb, &mcbi, &mcbv[..35]).is_none());
        assert!(CataclysmBlendChunk::parse(&mcbb[..4], &mcbi, &mcbv).is_none());
        let zero = CataclysmBlendBatch {
            map_object_id: 1,
            count: 0,
        };
        let mut zero_bytes = Cursor::new(Vec::new());
        zero.write_le(&mut zero_bytes).unwrap();
        assert!(CataclysmBlendChunk::parse(&zero_bytes.into_inner(), &[], &[]).is_none());
    }

    #[test]
    fn wmo_local_swizzle_is_yzx_to_xyz() {
        let vertex = CataclysmBlendVertex {
            position: [-67.5, 4.25, 4.75],
            normal: [-0.04, 0.99, -0.14],
            ..Default::default()
        };
        assert_eq!(vertex.wmo_local_position(), [4.75, -67.5, 4.25]);
        assert_eq!(vertex.wmo_local_normal(), [-0.14, -0.04, 0.99]);
    }
}
