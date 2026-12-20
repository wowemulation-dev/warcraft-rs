use std::io::{Read, Seek, Write};

use crate::chunks::animation::{M2AnimationBlock, M2AnimationTrack};
use crate::chunks::texture_transform::C4Quaternion;
use crate::common::C3Vector;
use crate::error::Result;
use crate::version::M2Version;

/// Texture animation type enum (legacy helper; the on-disk record is three tracks)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M2TextureAnimationType {
    /// No animation
    None = 0,
    /// Scroll animation
    Scroll = 1,
    /// Rotate animation
    Rotate = 2,
    /// Scale animation
    Scale = 3,
    /// Key frame animation
    KeyFrame = 4,
}

impl M2TextureAnimationType {
    /// Parse from integer value
    pub fn from_u16(value: u16) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Scroll),
            2 => Some(Self::Rotate),
            3 => Some(Self::Scale),
            4 => Some(Self::KeyFrame),
            _ => None,
        }
    }
}

/// Texture transform / animation structure (3 tracks, 60 bytes in WotLK)
#[derive(Debug, Clone)]
pub struct M2TextureAnimation {
    /// Legacy animation type (not stored on disk)
    pub animation_type: M2TextureAnimationType,
    /// UV translation keyframes
    pub translation: M2AnimationBlock<C3Vector>,
    /// UV rotation keyframes
    pub rotation: M2AnimationBlock<C4Quaternion>,
    /// UV scaling keyframes
    pub scaling: M2AnimationBlock<C3Vector>,
}

impl M2TextureAnimation {
    /// Parse a texture animation from a reader (pre-WotLK track layout)
    pub fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        Self::parse_versioned(reader, 256)
    }

    /// Parse a texture animation using the track layout for `version`.
    pub fn parse_versioned<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let translation = M2AnimationBlock::parse_versioned(reader, version)?;
        let rotation = M2AnimationBlock::parse_versioned(reader, version)?;
        let scaling = M2AnimationBlock::parse_versioned(reader, version)?;

        Ok(Self {
            animation_type: M2TextureAnimationType::None,
            translation,
            rotation,
            scaling,
        })
    }

    /// Write a texture animation to a writer
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        self.translation.write_versioned(writer, version)?;
        self.rotation.write_versioned(writer, version)?;
        self.scaling.write_versioned(writer, version)?;
        Ok(())
    }

    /// Convert this texture animation to a different version
    pub fn convert(&self, _target_version: M2Version) -> Self {
        self.clone()
    }

    /// Create a new texture animation with default values
    pub fn new(animation_type: M2TextureAnimationType) -> Self {
        Self {
            animation_type,
            translation: M2AnimationBlock::new(M2AnimationTrack::default()),
            rotation: M2AnimationBlock::new(M2AnimationTrack::default()),
            scaling: M2AnimationBlock::new(M2AnimationTrack::default()),
        }
    }
}

impl Default for M2TextureAnimation {
    fn default() -> Self {
        Self::new(M2TextureAnimationType::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_texture_animation_parse_write() {
        let anim = M2TextureAnimation::default();
        let version = M2Version::WotLK.to_header_version();
        let mut data = Vec::new();
        anim.write(&mut data, version).unwrap();
        assert_eq!(data.len(), 3 * 20);

        let mut cursor = Cursor::new(data);
        let parsed = M2TextureAnimation::parse_versioned(&mut cursor, version).unwrap();
        assert_eq!(parsed.translation.track.interpolation_type as u16, 0);
    }
}
