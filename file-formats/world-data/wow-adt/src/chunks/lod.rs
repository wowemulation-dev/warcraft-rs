//! Typed chunks for `_lod.adt` level-of-detail terrain files (Legion+).
//!
//! The `_lod.adt` split file stores a precomputed quadtree terrain mesh used
//! for distant terrain rendering. Known chunks are decoded into typed values;
//! unknown or version-specific chunks remain available as raw [`LodChunk`]
//! payloads on [`crate::api::LodAdt`].
//!
//! Reference: <https://wowdev.wiki/ADT/v18#MLHD_(Legion+)>

use binrw::{BinRead, BinWrite, helpers::until_eof};
use std::io::Cursor;

/// Number of outer grid vertices in `MLVH` (129 × 129).
pub const MLVH_OUTER_VERTEX_COUNT: usize = 129 * 129;
/// Number of inner grid vertices in `MLVH` (128 × 128).
pub const MLVH_INNER_VERTEX_COUNT: usize = 128 * 128;
/// Number of terrain height values before optional skirt/thickness values.
pub const MLVH_BASE_HEIGHT_COUNT: usize = MLVH_OUTER_VERTEX_COUNT + MLVH_INNER_VERTEX_COUNT;
/// Number of `MASD` liquid shore samples (132 × 132).
pub const MASD_SAMPLE_COUNT: usize = 132 * 132;

/// `MLHD` header chunk.
#[derive(Debug, Clone, Copy, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlhdChunk {
    /// Unknown header field.
    pub unknown: u32,
    /// Bounding values: terrain min/max, object Z min/max, liquid min/max.
    pub bounds: [f32; 6],
}

impl MlhdChunk {
    /// Fixed payload size in bytes.
    pub const SIZE: usize = 28;

    /// Decode an `MLHD` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        (data.len() == Self::SIZE)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this header payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(Self::SIZE));
        self.write_le(&mut cursor)
            .expect("writing MLHD to Vec cannot fail");
        cursor.into_inner()
    }
}

/// `MLVH` heightmap vertex chunk.
///
/// The first 129×129 values are the outer grid, followed by 128×128 inner
/// vertices. Optional trailing values are skirt/thickness vertices referenced
/// by `MLSI`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MlvhChunk {
    /// Global terrain heights (no MCNK Z offset).
    pub heights: Vec<f32>,
}

impl MlvhChunk {
    /// Decode an `MLVH` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        if !data.len().is_multiple_of(4) {
            return None;
        }
        let count = data.len() / 4;
        let mut heights = Vec::with_capacity(count);
        for chunk in data.as_chunks::<4>().0 {
            heights.push(f32::from_le_bytes(*chunk));
        }
        Some(Self { heights })
    }

    /// Encode this height payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.heights.len() * 4);
        for height in &self.heights {
            data.extend_from_slice(&height.to_le_bytes());
        }
        data
    }

    /// Outer 129×129 height grid, if present.
    #[must_use]
    pub fn outer_heights(&self) -> Option<&[f32]> {
        self.heights.get(..MLVH_OUTER_VERTEX_COUNT)
    }

    /// Inner 128×128 height grid, if present.
    #[must_use]
    pub fn inner_heights(&self) -> Option<&[f32]> {
        self.heights
            .get(MLVH_OUTER_VERTEX_COUNT..MLVH_BASE_HEIGHT_COUNT)
    }

    /// Additional skirt/thickness heights after the base grids.
    #[must_use]
    pub fn skirt_heights(&self) -> &[f32] {
        self.heights
            .get(MLVH_BASE_HEIGHT_COUNT..)
            .unwrap_or_default()
    }
}

/// `MLVI` terrain index chunk.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlviChunk {
    /// Triangle-list indices into `MLVH`.
    #[br(parse_with = until_eof)]
    pub indices: Vec<u16>,
}

impl MlviChunk {
    /// Decode an `MLVI` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(2)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this index payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.indices.len() * 2);
        for index in &self.indices {
            data.extend_from_slice(&index.to_le_bytes());
        }
        data
    }
}

/// `MLLL` LOD level descriptor.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MlllEntry {
    /// LOD band (32, 16, 8, 4, 2; lower is more detailed).
    pub lod: f32,
    /// Starting index into `MLVI`.
    pub height_index: u32,
    /// Number of `MLVI` indices for the height mesh.
    pub height_length: u32,
    /// Number of `MLVI` indices for the low-detail WDL-like layer.
    pub map_area_low_length: u32,
    /// Starting index into `MLVI` for the low-detail layer.
    pub map_area_low_index: u32,
    /// Preserved trailing bytes when a 24-byte entry stride is used.
    pub trailing: Vec<u8>,
}

impl MlllEntry {
    /// Standard 20-byte entry size described by wowdev.wiki.
    pub const SIZE: usize = 20;

    fn parse(data: &[u8], stride: usize) -> Option<Self> {
        if data.len() < Self::SIZE || data.len() != stride {
            return None;
        }
        Some(Self {
            lod: f32::from_le_bytes(data[0..4].try_into().ok()?),
            height_index: u32::from_le_bytes(data[4..8].try_into().ok()?),
            height_length: u32::from_le_bytes(data[8..12].try_into().ok()?),
            map_area_low_length: u32::from_le_bytes(data[12..16].try_into().ok()?),
            map_area_low_index: u32::from_le_bytes(data[16..20].try_into().ok()?),
            trailing: data[Self::SIZE..].to_vec(),
        })
    }

    fn write_to(&self, data: &mut Vec<u8>) {
        data.extend_from_slice(&self.lod.to_le_bytes());
        data.extend_from_slice(&self.height_index.to_le_bytes());
        data.extend_from_slice(&self.height_length.to_le_bytes());
        data.extend_from_slice(&self.map_area_low_length.to_le_bytes());
        data.extend_from_slice(&self.map_area_low_index.to_le_bytes());
        data.extend_from_slice(&self.trailing);
    }
}

/// `MLLL` LOD level array.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MlllChunk {
    /// LOD level entries in file order.
    pub entries: Vec<MlllEntry>,
}

impl MlllChunk {
    /// Decode an `MLLL` payload.
    ///
    /// Accepts the documented 20-byte stride and the 24-byte stride used by
    /// some older readers; plausible entries win when both divide the payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.is_empty() {
            return Some(Self::default());
        }
        let parse_stride = |stride: usize| -> Option<Self> {
            if !data.len().is_multiple_of(stride) {
                return None;
            }
            let entries: Option<Vec<_>> = data
                .chunks_exact(stride)
                .map(|chunk| MlllEntry::parse(chunk, stride))
                .collect();
            let entries = entries?;
            let plausible = entries
                .iter()
                .all(|entry| entry.lod.is_finite() && entry.lod > 0.0 && entry.lod <= 1024.0);
            plausible.then_some(Self { entries })
        };
        parse_stride(20).or_else(|| parse_stride(24))
    }

    /// Encode this LOD level payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let stride = self
            .entries
            .iter()
            .map(|entry| MlllEntry::SIZE + entry.trailing.len())
            .max()
            .unwrap_or(MlllEntry::SIZE);
        let mut data = Vec::with_capacity(self.entries.len() * stride);
        for entry in &self.entries {
            entry.write_to(&mut data);
        }
        data
    }
}

/// `MLND` quadtree node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlndEntry {
    /// Starting index into `MLVI`.
    pub index: u32,
    /// Number of `MLVI` indices used by this node.
    pub length: u32,
    /// Unknown field `_2`.
    pub unknown_2: u32,
    /// Unknown field `_3`.
    pub unknown_3: u32,
    /// Child node indices into `MLND`.
    pub children: [u16; 4],
}

/// `MLND` quadtree chunk.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlndChunk {
    /// Quadtree nodes in file order.
    #[br(parse_with = until_eof)]
    pub entries: Vec<MlndEntry>,
}

impl MlndChunk {
    /// Decode an `MLND` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(24)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this quadtree payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(self.entries.len() * 24));
        self.write_le(&mut cursor)
            .expect("writing MLND to Vec cannot fail");
        cursor.into_inner()
    }
}

/// `MLSI` skirt/thickness index chunk.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlsiChunk {
    /// Indices into `MLVH`.
    #[br(parse_with = until_eof)]
    pub indices: Vec<u16>,
}

impl MlsiChunk {
    /// Decode an `MLSI` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(2)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this skirt-index payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.indices.len() * 2);
        for index in &self.indices {
            data.extend_from_slice(&index.to_le_bytes());
        }
        data
    }
}

/// `MLLN` LOD liquid header (paired with following `MLLI` and `MLLV`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MllnChunk {
    /// Unknown field `_0`.
    pub unknown_0: u32,
    /// Number of indices in the following `MLLI`.
    pub num_indices: u32,
    /// Unknown field `_2`.
    pub unknown_2: u32,
    /// Unknown field `_3a`.
    pub unknown_3a: u16,
    /// Unknown field `_3b`.
    pub unknown_3b: u16,
    /// Unknown field `_4`.
    pub unknown_4: u32,
    /// Unknown field `_5`.
    pub unknown_5: u32,
}

impl MllnChunk {
    /// Fixed payload size in bytes.
    pub const SIZE: usize = 24;

    /// Decode an `MLLN` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        (data.len() == Self::SIZE)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this liquid header payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(Self::SIZE));
        self.write_le(&mut cursor)
            .expect("writing MLLN to Vec cannot fail");
        cursor.into_inner()
    }
}

/// `MLLI` LOD liquid index chunk.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MlliChunk {
    /// Triangle indices into the following `MLLV`.
    #[br(parse_with = until_eof)]
    pub indices: Vec<[i16; 3]>,
}

impl MlliChunk {
    /// Decode an `MLLI` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(6)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this liquid index payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(self.indices.len() * 6));
        self.write_le(&mut cursor)
            .expect("writing MLLI to Vec cannot fail");
        cursor.into_inner()
    }
}

/// `MLLV` LOD liquid vertex chunk.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MllvChunk {
    /// Liquid vertex positions.
    #[br(parse_with = until_eof)]
    pub vertices: Vec<[f32; 3]>,
}

impl MllvChunk {
    /// Decode an `MLLV` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(12)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this liquid vertex payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(self.vertices.len() * 12));
        self.write_le(&mut cursor)
            .expect("writing MLLV to Vec cannot fail");
        cursor.into_inner()
    }
}

/// One `MASD` shoreline distance-field sample (four half-float values).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MasdSample(pub [u16; 4]);

/// `MASD` shoreline distance-field chunk (WoW Forever+).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MasdChunk {
    /// 132 × 132 samples of four `f16` values.
    pub samples: Vec<MasdSample>,
}

impl MasdChunk {
    /// Decode a `MASD` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        if !data.len().is_multiple_of(8) {
            return None;
        }
        let mut samples = Vec::with_capacity(data.len() / 8);
        for chunk in data.as_chunks::<8>().0 {
            let mut values = [0u16; 4];
            for (index, value) in values.iter_mut().enumerate() {
                *value = u16::from_le_bytes([chunk[index * 2], chunk[index * 2 + 1]]);
            }
            samples.push(MasdSample(values));
        }
        Some(Self { samples })
    }

    /// Total byte size for a complete 132×132 field.
    pub const SIZE: usize = MASD_SAMPLE_COUNT * 8;

    /// True when this chunk has the documented 132×132 sample count.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.samples.len() == MASD_SAMPLE_COUNT
    }

    /// Encode this shoreline field payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(self.samples.len() * 8);
        for sample in &self.samples {
            for value in sample.0 {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        data
    }
}

/// One `MALP` LOD liquid patch record.
#[derive(Debug, Clone, Copy, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MalpEntry {
    /// Half-open liquid cell box: minimum X.
    pub x0: u8,
    /// Half-open liquid cell box: minimum Y.
    pub y0: u8,
    /// Half-open liquid cell box: maximum X.
    pub x1: u8,
    /// Half-open liquid cell box: maximum Y.
    pub y1: u8,
    /// LiquidType.dbc reference.
    pub liquid_type: u16,
    /// LiquidObject reference.
    pub liquid_object: u16,
    /// Per-edge/corner tessellation levels.
    pub lod: [u8; 8],
    /// Minimum liquid height.
    pub min_height: f32,
    /// Maximum liquid height.
    pub max_height: f32,
    /// Reserved zero bytes.
    pub zero: [u8; 8],
}

impl MalpEntry {
    /// Fixed record size in bytes.
    pub const SIZE: usize = 32;
}

/// `MALP` LOD liquid patch table.
#[derive(Debug, Clone, PartialEq, Default, BinRead, BinWrite)]
#[brw(little)]
pub struct MalpChunk {
    /// Liquid patch entries in file order.
    #[br(parse_with = until_eof)]
    pub entries: Vec<MalpEntry>,
}

impl MalpChunk {
    /// Decode a `MALP` payload.
    #[must_use]
    pub fn parse(data: &[u8]) -> Option<Self> {
        data.len()
            .is_multiple_of(MalpEntry::SIZE)
            .then(|| Self::read_le(&mut Cursor::new(data)).ok())
            .flatten()
    }

    /// Encode this liquid patch payload.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::with_capacity(self.entries.len() * MalpEntry::SIZE));
        self.write_le(&mut cursor)
            .expect("writing MALP to Vec cannot fail");
        cursor.into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mlhd_round_trip() {
        let header = MlhdChunk {
            unknown: 0,
            bounds: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        };
        let bytes = header.to_bytes();
        assert_eq!(bytes.len(), MlhdChunk::SIZE);
        assert_eq!(MlhdChunk::parse(&bytes), Some(header));
        assert!(MlhdChunk::parse(&bytes[..27]).is_none());
    }

    #[test]
    fn mlvh_grid_helpers() {
        let mut heights = vec![1.0_f32; MLVH_BASE_HEIGHT_COUNT + 3];
        heights[MLVH_OUTER_VERTEX_COUNT] = 2.0;
        heights[MLVH_BASE_HEIGHT_COUNT] = 9.0;
        let chunk = MlvhChunk::parse(&MlvhChunk { heights }.to_bytes()).unwrap();
        assert_eq!(
            chunk.outer_heights().unwrap().len(),
            MLVH_OUTER_VERTEX_COUNT
        );
        assert_eq!(chunk.inner_heights().unwrap()[0], 2.0);
        assert_eq!(chunk.skirt_heights(), &[9.0, 1.0, 1.0]);
    }

    #[test]
    fn mlll_supports_20_and_24_byte_strides() {
        let entry20 = MlllEntry {
            lod: 32.0,
            height_index: 1,
            height_length: 2,
            map_area_low_length: 3,
            map_area_low_index: 4,
            trailing: Vec::new(),
        };
        let chunk = MlllChunk {
            entries: vec![
                entry20.clone(),
                MlllEntry {
                    lod: 16.0,
                    ..entry20
                },
            ],
        };
        let bytes20 = chunk.to_bytes();
        assert_eq!(bytes20.len(), 40);
        assert_eq!(MlllChunk::parse(&bytes20), Some(chunk));

        let mut bytes24 = Vec::new();
        bytes24.extend_from_slice(&32.0_f32.to_le_bytes());
        bytes24.extend_from_slice(&1u32.to_le_bytes());
        bytes24.extend_from_slice(&2u32.to_le_bytes());
        bytes24.extend_from_slice(&3u32.to_le_bytes());
        bytes24.extend_from_slice(&4u32.to_le_bytes());
        bytes24.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);
        let parsed = MlllChunk::parse(&bytes24).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].trailing, vec![0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(parsed.to_bytes(), bytes24);
    }

    #[test]
    fn mlnd_round_trip() {
        let chunk = MlndChunk {
            entries: vec![MlndEntry {
                index: 10,
                length: 20,
                unknown_2: 0,
                unknown_3: 0,
                children: [1, 2, 3, 4],
            }],
        };
        let bytes = chunk.to_bytes();
        assert_eq!(bytes.len(), 24);
        assert_eq!(MlndChunk::parse(&bytes), Some(chunk));
    }

    #[test]
    fn liquid_patch_and_shore_distance_round_trip() {
        let patch = MalpEntry {
            x0: 1,
            y0: 2,
            x1: 3,
            y1: 4,
            liquid_type: 5,
            liquid_object: 6,
            lod: [7; 8],
            min_height: 8.0,
            max_height: 9.0,
            zero: [0; 8],
        };
        let bytes = MalpChunk {
            entries: vec![patch],
        }
        .to_bytes();
        assert_eq!(bytes.len(), MalpEntry::SIZE);
        assert_eq!(MalpChunk::parse(&bytes).unwrap().entries[0], patch);

        let masd = MasdChunk {
            samples: vec![MasdSample([1, 2, 3, 4]); MASD_SAMPLE_COUNT],
        };
        let bytes = masd.to_bytes();
        assert_eq!(bytes.len(), MasdChunk::SIZE);
        assert_eq!(MasdChunk::parse(&bytes), Some(masd));
    }
}
