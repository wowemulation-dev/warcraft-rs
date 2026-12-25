//! Typed object-LOD chunks found in `_obj1.adt` split files.
//!
//! Reverse-engineering evidence (1.14.0 parser sizes plus the 1.60.1
//! Northshire `_obj1` fixture): `MLDD` is 36-byte M2 placements
//! (785 entries, matching `MDDF`), `MLMD` is 40-byte WMO placements
//! (8 entries, matching `MODF`), and `MLDX`/`MLMX` are 28-byte
//! visibility records. `MLFD`/`MLDL` remain opaque and are preserved as
//! raw chunks by `LodAdt`.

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
}
