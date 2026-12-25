//! Typed object-LOD chunks found in `_obj1.adt` split files.
//!
//! Reverse-engineering evidence (1.14.0 parser sizes plus the 1.60.1
//! Northshire `_obj1` fixture): `MLDD` is 36-byte M2 placements
//! (785 entries, matching `MDDF`), `MLMD` is 40-byte WMO placements
//! (8 entries, matching `MODF`), and `MLDX`/`MLMX` are 28-byte
//! visibility records. `MLFD` is the 48-byte three-band M2/WMO
//! placement range table; `MLDL` is one float per M2 placement carrying
//! the liquid surface height when the placement flag `0x8` is set
//! (otherwise zero).

/// Object-LOD M2 placement (`MLDD`, 36 bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Obj1M2Placement {
    pub m2_id: u32,
    pub id: u32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub scale: u16,
    pub flags: u16,
}

impl Obj1M2Placement {
    pub const SIZE: usize = 36;

    pub fn parse_all(data: &[u8]) -> Option<Vec<Self>> {
        if !data.len().is_multiple_of(Self::SIZE) {
            return None;
        }
        let mut entries = Vec::with_capacity(data.len() / Self::SIZE);
        for record in data.as_chunks::<{ Self::SIZE }>().0 {
            let f32_at = |offset: usize| {
                f32::from_le_bytes(record[offset..offset + 4].try_into().expect("4 bytes"))
            };
            let u32_at = |offset: usize| {
                u32::from_le_bytes(record[offset..offset + 4].try_into().expect("4 bytes"))
            };
            let u16_at = |offset: usize| {
                u16::from_le_bytes(record[offset..offset + 2].try_into().expect("2 bytes"))
            };
            entries.push(Self {
                m2_id: u32_at(0),
                id: u32_at(4),
                position: [f32_at(8), f32_at(12), f32_at(16)],
                rotation: [f32_at(20), f32_at(24), f32_at(28)],
                scale: u16_at(32),
                flags: u16_at(34),
            });
        }
        Some(entries)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        out.extend_from_slice(&self.m2_id.to_le_bytes());
        out.extend_from_slice(&self.id.to_le_bytes());
        for value in self.position.into_iter().chain(self.rotation) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.scale.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out
    }
}

/// Object-LOD WMO placement (`MLMD`, 40 bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Obj1WmoPlacement {
    pub wmo_id: u32,
    pub id: u32,
    pub position: [f32; 3],
    pub rotation: [f32; 3],
    pub flags: u16,
    pub doodad_set: u16,
    pub name_set: u16,
    pub scale: u16,
}

impl Obj1WmoPlacement {
    pub const SIZE: usize = 40;

    pub fn parse_all(data: &[u8]) -> Option<Vec<Self>> {
        if !data.len().is_multiple_of(Self::SIZE) {
            return None;
        }
        let mut entries = Vec::with_capacity(data.len() / Self::SIZE);
        for record in data.as_chunks::<{ Self::SIZE }>().0 {
            let f32_at = |offset: usize| {
                f32::from_le_bytes(record[offset..offset + 4].try_into().expect("4 bytes"))
            };
            let u32_at = |offset: usize| {
                u32::from_le_bytes(record[offset..offset + 4].try_into().expect("4 bytes"))
            };
            let u16_at = |offset: usize| {
                u16::from_le_bytes(record[offset..offset + 2].try_into().expect("2 bytes"))
            };
            entries.push(Self {
                wmo_id: u32_at(0),
                id: u32_at(4),
                position: [f32_at(8), f32_at(12), f32_at(16)],
                rotation: [f32_at(20), f32_at(24), f32_at(28)],
                flags: u16_at(32),
                doodad_set: u16_at(34),
                name_set: u16_at(36),
                scale: u16_at(38),
            });
        }
        Some(entries)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        out.extend_from_slice(&self.wmo_id.to_le_bytes());
        out.extend_from_slice(&self.id.to_le_bytes());
        for value in self.position.into_iter().chain(self.rotation) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.doodad_set.to_le_bytes());
        out.extend_from_slice(&self.name_set.to_le_bytes());
        out.extend_from_slice(&self.scale.to_le_bytes());
        out
    }
}

/// Object-LOD visibility record (`MLDX`/`MLMX`, 28 bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct Obj1VisibilityInfo {
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub radius: f32,
}

impl Obj1VisibilityInfo {
    pub const SIZE: usize = 28;

    pub fn parse_all(data: &[u8]) -> Option<Vec<Self>> {
        if !data.len().is_multiple_of(Self::SIZE) {
            return None;
        }
        let mut entries = Vec::with_capacity(data.len() / Self::SIZE);
        for record in data.as_chunks::<{ Self::SIZE }>().0 {
            let f32_at = |offset: usize| {
                f32::from_le_bytes(record[offset..offset + 4].try_into().expect("4 bytes"))
            };
            entries.push(Self {
                bounds_min: [f32_at(0), f32_at(4), f32_at(8)],
                bounds_max: [f32_at(12), f32_at(16), f32_at(20)],
                radius: f32_at(24),
            });
        }
        Some(entries)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        for value in self
            .bounds_min
            .into_iter()
            .chain(self.bounds_max)
            .chain(std::iter::once(self.radius))
        {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }
}

/// Object-LOD placement band table (`MLFD`, 48 bytes).
///
/// Bands 0..2 index the `MLDD` and `MLMD` arrays independently. The
/// 1.60.1 consumer reads the M2 bands from words 0..5 and the WMO bands
/// from words 6..11.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Obj1LodLevels {
    pub m2_lod_offset: [u32; 3],
    pub m2_lod_length: [u32; 3],
    pub wmo_lod_offset: [u32; 3],
    pub wmo_lod_length: [u32; 3],
}

impl Obj1LodLevels {
    pub const SIZE: usize = 48;

    pub fn parse(data: &[u8]) -> Option<Self> {
        if data.len() != Self::SIZE {
            return None;
        }
        let word = |index: usize| {
            u32::from_le_bytes(data[index * 4..index * 4 + 4].try_into().expect("4 bytes"))
        };
        Some(Self {
            m2_lod_offset: [word(0), word(1), word(2)],
            m2_lod_length: [word(3), word(4), word(5)],
            wmo_lod_offset: [word(6), word(7), word(8)],
            wmo_lod_length: [word(9), word(10), word(11)],
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::SIZE);
        for value in self
            .m2_lod_offset
            .into_iter()
            .chain(self.m2_lod_length)
            .chain(self.wmo_lod_offset)
            .chain(self.wmo_lod_length)
        {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out
    }
}

/// Per-M2 object-LOD liquid heights (`MLDL`, 4 bytes per `MLDD`).
///
/// A non-zero value is present only when the matching `MLDD` placement
/// has flag bit `0x8` set; the value is the tile's `MH2O` liquid surface
/// height for that placement's chunk.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Obj1LiquidHeights {
    pub heights: Vec<f32>,
}

impl Obj1LiquidHeights {
    pub fn parse(data: &[u8]) -> Option<Self> {
        if !data.len().is_multiple_of(4) {
            return None;
        }
        Some(Self {
            heights: data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.heights.len() * 4);
        for height in &self.heights {
            out.extend_from_slice(&height.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_lod_records_roundtrip() {
        let placement = Obj1M2Placement {
            m2_id: 187112,
            id: 1234,
            position: [1.0, 2.0, 3.0],
            rotation: [4.0, 5.0, 6.0],
            scale: 1024,
            flags: 8,
        };
        let bytes = placement.to_bytes();
        assert_eq!(bytes.len(), Obj1M2Placement::SIZE);
        assert_eq!(Obj1M2Placement::parse_all(&bytes).unwrap(), vec![placement]);

        let wmo = Obj1WmoPlacement {
            wmo_id: 42,
            id: 7,
            position: [7.0, 8.0, 9.0],
            rotation: [10.0, 11.0, 12.0],
            flags: 1,
            doodad_set: 2,
            name_set: 3,
            scale: 1024,
        };
        let bytes = wmo.to_bytes();
        assert_eq!(bytes.len(), Obj1WmoPlacement::SIZE);
        assert_eq!(Obj1WmoPlacement::parse_all(&bytes).unwrap(), vec![wmo]);

        let visibility = Obj1VisibilityInfo {
            bounds_min: [1.0, 2.0, 3.0],
            bounds_max: [4.0, 5.0, 6.0],
            radius: 7.0,
        };
        let bytes = visibility.to_bytes();
        assert_eq!(bytes.len(), Obj1VisibilityInfo::SIZE);
        assert_eq!(
            Obj1VisibilityInfo::parse_all(&bytes).unwrap(),
            vec![visibility]
        );
        assert!(Obj1VisibilityInfo::parse_all(&bytes[..27]).is_none());
    }

    #[test]
    fn object_lod_levels_and_liquid_heights_roundtrip() {
        let levels = Obj1LodLevels {
            m2_lod_offset: [0, 0, 0],
            m2_lod_length: [785, 0, 0],
            wmo_lod_offset: [0, 0, 5],
            wmo_lod_length: [5, 0, 3],
        };
        let bytes = levels.to_bytes();
        assert_eq!(bytes.len(), Obj1LodLevels::SIZE);
        assert_eq!(Obj1LodLevels::parse(&bytes), Some(levels));
        assert!(Obj1LodLevels::parse(&bytes[..47]).is_none());

        let heights = Obj1LiquidHeights {
            heights: vec![0.0, 70.201_01, 143.960_16],
        };
        let bytes = heights.to_bytes();
        assert_eq!(bytes.len(), 12);
        assert_eq!(Obj1LiquidHeights::parse(&bytes), Some(heights));
        assert!(Obj1LiquidHeights::parse(&bytes[..11]).is_none());
    }
}
