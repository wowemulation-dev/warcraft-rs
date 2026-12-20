use crate::io_ext::{ReadExt, WriteExt};
use std::io::{Read, Seek, Write};

use crate::chunks::animation::{M2AnimationBlock, M2AnimationTrack};
use crate::common::{C3Vector, M2Parse};
use crate::error::Result;
use crate::version::M2Version;

/// Transform type enum (legacy helper; texture transform records are three tracks)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M2TextureTransformType {
    /// No transformation
    None = 0,
    /// Texture scrolling
    Scroll = 1,
    /// Texture rotation
    Rotate = 2,
    /// Texture scaling
    Scale = 3,
    /// Texture matrix transformation
    Matrix = 4,
}

impl M2TextureTransformType {
    /// Parse from integer value
    pub fn from_u16(value: u16) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Scroll),
            2 => Some(Self::Rotate),
            3 => Some(Self::Scale),
            4 => Some(Self::Matrix),
            _ => None,
        }
    }
}

/// Represents a texture transform in an M2 model
#[derive(Debug, Clone)]
pub struct M2TextureTransform {
    /// Legacy transform ID (not stored on disk)
    pub id: u32,
    /// Legacy transform type (not stored on disk)
    pub transform_type: M2TextureTransformType,
    /// Translation animation
    pub translation: M2AnimationBlock<C3Vector>,
    /// Rotation animation
    pub rotation: M2AnimationBlock<C4Quaternion>,
    /// Scaling animation
    pub scaling: M2AnimationBlock<C3Vector>,
}

/// A quaternion for rotations and texture transforms
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct C4Quaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for C4Quaternion {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        }
    }
}

impl M2Parse for C4Quaternion {
    fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        C4Quaternion::parse(reader)
    }

    fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.write(writer)
    }
}

impl C4Quaternion {
    /// Parse a quaternion from a reader
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        let x = reader.read_f32_le()?;
        let y = reader.read_f32_le()?;
        let z = reader.read_f32_le()?;
        let w = reader.read_f32_le()?;

        Ok(Self { x, y, z, w })
    }

    /// Write a quaternion to a writer
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_f32_le(self.x)?;
        writer.write_f32_le(self.y)?;
        writer.write_f32_le(self.z)?;
        writer.write_f32_le(self.w)?;

        Ok(())
    }
}

impl M2TextureTransform {
    /// Parse a texture transform from a reader (pre-WotLK track layout)
    pub fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        Self::parse_versioned(reader, 256)
    }

    /// Parse a texture transform using the track layout for `version`.
    pub fn parse_versioned<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let translation = M2AnimationBlock::parse_versioned(reader, version)?;
        let rotation = M2AnimationBlock::parse_versioned(reader, version)?;
        let scaling = M2AnimationBlock::parse_versioned(reader, version)?;

        Ok(Self {
            id: 0,
            transform_type: M2TextureTransformType::None,
            translation,
            rotation,
            scaling,
        })
    }

    /// Write a texture transform to a writer
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        self.translation.write_versioned(writer, version)?;
        self.rotation.write_versioned(writer, version)?;
        self.scaling.write_versioned(writer, version)?;
        Ok(())
    }

    /// Convert this texture transform to a different version
    pub fn convert(&self, _target_version: M2Version) -> Self {
        self.clone()
    }

    /// Create a new texture transform with default values
    pub fn new(id: u32, transform_type: M2TextureTransformType) -> Self {
        Self {
            id,
            transform_type,
            translation: M2AnimationBlock::new(M2AnimationTrack::default()),
            rotation: M2AnimationBlock::new(M2AnimationTrack::default()),
            scaling: M2AnimationBlock::new(M2AnimationTrack::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_c4_quaternion_parse_write() {
        let q = C4Quaternion {
            x: 0.1,
            y: 0.2,
            z: 0.3,
            w: 1.0,
        };
        let mut data = Vec::new();
        q.write(&mut data).unwrap();
        let mut cursor = Cursor::new(data);
        let parsed = C4Quaternion::parse(&mut cursor).unwrap();
        assert_eq!(parsed, q);
    }

    #[test]
    fn test_texture_transform_types() {
        assert_eq!(
            M2TextureTransformType::from_u16(0),
            Some(M2TextureTransformType::None)
        );
        assert_eq!(M2TextureTransformType::from_u16(5), None);
    }
}
