use crate::io_ext::{ReadExt, WriteExt};
use std::io::{Read, Seek, Write};

use crate::chunks::animation::{M2AnimationBlock, M2AnimationTrack};
use crate::chunks::color_animation::M2Color;
use crate::common::{C3Vector, M2Array};
use crate::error::Result;
use crate::version::M2Version;

/// Represents a ribbon emitter in an M2 model
#[derive(Debug, Clone)]
pub struct M2RibbonEmitter {
    /// Ribbon ID (normally -1)
    pub ribbon_id: u32,
    /// Bone index that this emitter is attached to (file stores `u16` plus
    /// two bytes of padding; pinned 1.60.1 runtime reads only the low word)
    pub bone_index: u32,
    /// Position of the emitter relative to the bone
    pub position: C3Vector,
    /// Texture indices used by this ribbon
    pub texture_indices: M2Array<u16>,
    /// Material indices used by this ribbon
    pub material_indices: M2Array<u16>,
    /// Color animation data
    pub color_animation: M2AnimationBlock<M2Color>,
    /// Alpha animation data (u16 fixed-point normalized over 32767)
    pub alpha_animation: M2AnimationBlock<u16>,
    /// Height above animation data
    pub height_above_animation: M2AnimationBlock<f32>,
    /// Height below animation data
    pub height_below_animation: M2AnimationBlock<f32>,
    /// Edges per second
    pub edges_per_second: f32,
    /// Edge lifetime in seconds
    pub edge_lifetime: f32,
    /// Gravity applied to the ribbon
    pub gravity: f32,
    /// Number of texture tiles
    pub texture_rows: u16,
    /// Number of texture columns
    pub texture_cols: u16,
    /// Texture slot (flipbook) animation
    pub texture_slot_animation: M2AnimationBlock<u16>,
    /// Visibility animation
    pub visibility_animation: M2AnimationBlock<u8>,
    /// Render priority plane (WotLK+)
    pub priority_plane: Option<i16>,
    /// ParticleColor.dbc replacement color index (WotLK+)
    pub ribbon_color_index: Option<i8>,
    /// Texture transform lookup index (WotLK+)
    pub texture_transform_lookup_index: Option<i8>,
}

impl M2RibbonEmitter {
    /// Parse a ribbon emitter from a reader based on the M2 version
    pub fn parse<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let ribbon_id = reader.read_u32_le()?;
        // The on-disk field is a 16-bit bone index followed by two bytes the
        // 1.60.1 client ignores (`movzx ..., word ptr [record + 4]`).
        let bone_index = u32::from(reader.read_u16_le()?);
        let _reserved = reader.read_u16_le()?;
        let position = C3Vector::parse(reader)?;
        let texture_indices = M2Array::parse(reader)?;
        let material_indices = M2Array::parse(reader)?;

        let color_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let alpha_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let height_above_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let height_below_animation = M2AnimationBlock::parse_versioned(reader, version)?;

        let edges_per_second = reader.read_f32_le()?;
        let edge_lifetime = reader.read_f32_le()?;
        let gravity = reader.read_f32_le()?;

        let texture_rows = reader.read_u16_le()?;
        let texture_cols = reader.read_u16_le()?;

        let texture_slot_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let visibility_animation = M2AnimationBlock::parse_versioned(reader, version)?;

        let (priority_plane, ribbon_color_index, texture_transform_lookup_index) = if version >= 264
        {
            (
                Some(reader.read_i16_le()?),
                Some(reader.read_u8()? as i8),
                Some(reader.read_u8()? as i8),
            )
        } else {
            (None, None, None)
        };

        Ok(Self {
            ribbon_id,
            bone_index,
            position,
            texture_indices,
            material_indices,
            color_animation,
            alpha_animation,
            height_above_animation,
            height_below_animation,
            edges_per_second,
            edge_lifetime,
            gravity,
            texture_rows,
            texture_cols,
            texture_slot_animation,
            visibility_animation,
            priority_plane,
            ribbon_color_index,
            texture_transform_lookup_index,
        })
    }

    /// Write a ribbon emitter to a writer based on the M2 version
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        writer.write_u32_le(self.ribbon_id)?;
        writer.write_u16_le(u16::try_from(self.bone_index).unwrap_or(u16::MAX))?;
        writer.write_u16_le(0)?;
        self.position.write(writer)?;
        self.texture_indices.write(writer)?;
        self.material_indices.write(writer)?;

        self.color_animation.write_versioned(writer, version)?;
        self.alpha_animation.write_versioned(writer, version)?;
        self.height_above_animation
            .write_versioned(writer, version)?;
        self.height_below_animation
            .write_versioned(writer, version)?;

        writer.write_f32_le(self.edges_per_second)?;
        writer.write_f32_le(self.edge_lifetime)?;
        writer.write_f32_le(self.gravity)?;

        writer.write_u16_le(self.texture_rows)?;
        writer.write_u16_le(self.texture_cols)?;

        self.texture_slot_animation
            .write_versioned(writer, version)?;
        self.visibility_animation.write_versioned(writer, version)?;

        if version >= 264 {
            writer.write_i16_le(self.priority_plane.unwrap_or(0))?;
            writer.write_u8(self.ribbon_color_index.unwrap_or(0) as u8)?;
            writer.write_u8(self.texture_transform_lookup_index.unwrap_or(0) as u8)?;
        }

        Ok(())
    }

    /// Convert this ribbon emitter to a different version
    pub fn convert(&self, target_version: M2Version) -> Self {
        let mut new_emitter = self.clone();
        let target_version_num = target_version.to_header_version();

        if target_version_num >= 264 {
            new_emitter.priority_plane.get_or_insert(0);
            new_emitter.ribbon_color_index.get_or_insert(0);
            new_emitter.texture_transform_lookup_index.get_or_insert(0);
        } else {
            new_emitter.priority_plane = None;
            new_emitter.ribbon_color_index = None;
            new_emitter.texture_transform_lookup_index = None;
        }

        new_emitter
    }

    /// Calculate the size of this ribbon emitter in bytes for a specific version
    pub fn size_in_bytes(version: M2Version) -> usize {
        let track_size = if version.to_header_version() >= 264 {
            20
        } else {
            28
        };
        // ribbon_id(4)+bone(4)+position(12)+textures(8)+materials(8)
        // +6 tracks +3 floats(12)+rows/cols(4)
        let base = 4 + 4 + 12 + 8 + 8 + 6 * track_size + 12 + 4;
        if version.to_header_version() >= 264 {
            base + 4 // priorityPlane + ribbonColorIndex + textureTransformLookupIndex
        } else {
            base
        }
    }

    /// Create a new ribbon emitter with default values
    pub fn new() -> Self {
        Self {
            ribbon_id: u32::MAX,
            bone_index: 0,
            position: C3Vector::default(),
            texture_indices: M2Array::new(0, 0),
            material_indices: M2Array::new(0, 0),
            color_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            alpha_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            height_above_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            height_below_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            edges_per_second: 0.0,
            edge_lifetime: 0.0,
            gravity: 0.0,
            texture_rows: 0,
            texture_cols: 0,
            texture_slot_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            visibility_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            priority_plane: Some(0),
            ribbon_color_index: Some(0),
            texture_transform_lookup_index: Some(0),
        }
    }
}

impl Default for M2RibbonEmitter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_ribbon_emitter_parse_write_classic() {
        let ribbon = M2RibbonEmitter {
            ribbon_id: u32::MAX,
            bone_index: 1,
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            texture_indices: M2Array::new(1, 0x100),
            material_indices: M2Array::new(1, 0x200),
            color_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            alpha_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            height_above_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            height_below_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            edges_per_second: 30.0,
            edge_lifetime: 1.0,
            gravity: 9.8,
            texture_rows: 1,
            texture_cols: 1,
            texture_slot_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            visibility_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            priority_plane: None,
            ribbon_color_index: None,
            texture_transform_lookup_index: None,
        };

        let mut data = Vec::new();
        ribbon
            .write(&mut data, M2Version::Vanilla.to_header_version())
            .unwrap();

        let mut cursor = Cursor::new(data);
        let parsed =
            M2RibbonEmitter::parse(&mut cursor, M2Version::Vanilla.to_header_version()).unwrap();

        assert_eq!(parsed.ribbon_id, u32::MAX);
        assert_eq!(parsed.bone_index, 1);
        assert_eq!(parsed.position.x, 1.0);
        assert_eq!(parsed.texture_indices.count, 1);
        assert_eq!(parsed.material_indices.offset, 0x200);
        assert_eq!(parsed.edges_per_second, 30.0);
        assert_eq!(parsed.priority_plane, None);
    }

    #[test]
    fn test_ribbon_emitter_parse_write_wotlk() {
        let ribbon = M2RibbonEmitter {
            priority_plane: Some(5),
            ribbon_color_index: Some(2),
            texture_transform_lookup_index: Some(1),
            ..M2RibbonEmitter::new()
        };

        let mut data = Vec::new();
        ribbon
            .write(&mut data, M2Version::WotLK.to_header_version())
            .unwrap();

        let mut cursor = Cursor::new(data);
        let parsed =
            M2RibbonEmitter::parse(&mut cursor, M2Version::WotLK.to_header_version()).unwrap();

        assert_eq!(parsed.priority_plane, Some(5));
        assert_eq!(parsed.ribbon_color_index, Some(2));
        assert_eq!(parsed.texture_transform_lookup_index, Some(1));
    }

    #[test]
    fn test_ribbon_emitter_convert() {
        let classic_ribbon = M2RibbonEmitter::new();
        let wotlk_ribbon = classic_ribbon.convert(M2Version::WotLK);
        assert!(wotlk_ribbon.priority_plane.is_some());

        let classic_again = wotlk_ribbon.convert(M2Version::Vanilla);
        assert!(classic_again.priority_plane.is_none());
    }
}
