use crate::io_ext::{ReadExt, WriteExt};
use std::io::{Read, Seek, Write};

use crate::chunks::animation::{M2AnimationBlock, M2AnimationTrack};
use crate::chunks::color_animation::M2Color;
use crate::common::C3Vector;
use crate::error::Result;
use crate::version::M2Version;

bitflags::bitflags! {
    /// Light flags as defined in the M2 format
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct M2LightFlags: u16 {
        /// Light is directional (otherwise it's a point light)
        const DIRECTIONAL = 0x01;
        /// Unknown flag from Blood Elf "BE_hairSynthesizer.m2"
        const UNKNOWN_BE_HAIR = 0x02;
    }
}

/// Light type enum
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M2LightType {
    /// Directional light (like the sun)
    Directional = 0,
    /// Point light (emits light in all directions)
    Point = 1,
    /// Spot light (emits light in a cone)
    Spot = 2,
    /// Ambient light (global illumination)
    Ambient = 3,
}

impl M2LightType {
    /// Parse from integer value
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Directional),
            1 => Some(Self::Point),
            2 => Some(Self::Spot),
            3 => Some(Self::Ambient),
            _ => None,
        }
    }
}

/// Represents a light in an M2 model
#[derive(Debug, Clone)]
pub struct M2Light {
    /// Light type
    pub light_type: M2LightType,
    /// Bone to attach the light to
    pub bone_index: u16,
    /// Light position
    pub position: C3Vector,
    /// Ambient color animation
    pub ambient_color_animation: M2AnimationBlock<M2Color>,
    /// Ambient intensity animation
    pub ambient_intensity_animation: M2AnimationBlock<f32>,
    /// Diffuse color animation
    pub diffuse_color_animation: M2AnimationBlock<M2Color>,
    /// Diffuse intensity animation
    pub diffuse_intensity_animation: M2AnimationBlock<f32>,
    /// Attenuation start animation (where light begins to fade)
    pub attenuation_start_animation: M2AnimationBlock<f32>,
    /// Attenuation end animation (where light fully fades)
    pub attenuation_end_animation: M2AnimationBlock<f32>,
    /// Visibility animation
    pub visibility_animation: M2AnimationBlock<f32>,
    /// Legacy light ID field (not stored on disk)
    pub id: u32,
    /// Legacy light flags field (not stored on disk)
    pub flags: M2LightFlags,
}

impl M2Light {
    /// Parse a light from a reader based on the M2 version
    pub fn parse<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let light_type_raw = reader.read_u16_le()?;
        let light_type = M2LightType::from_u8(light_type_raw as u8).unwrap_or(M2LightType::Point);

        let bone_index = reader.read_i16_le()? as u16;
        let position = C3Vector::parse(reader)?;

        let ambient_color_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let ambient_intensity_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let diffuse_color_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let diffuse_intensity_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let attenuation_start_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let attenuation_end_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let visibility_animation = M2AnimationBlock::parse_versioned(reader, version)?;

        let flags = if light_type == M2LightType::Directional {
            M2LightFlags::DIRECTIONAL
        } else {
            M2LightFlags::empty()
        };

        Ok(Self {
            light_type,
            bone_index,
            position,
            ambient_color_animation,
            ambient_intensity_animation,
            diffuse_color_animation,
            diffuse_intensity_animation,
            attenuation_start_animation,
            attenuation_end_animation,
            visibility_animation,
            id: 0,
            flags,
        })
    }

    /// Write a light to a writer based on the M2 version
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        writer.write_u16_le(self.light_type as u16)?;
        writer.write_i16_le(self.bone_index as i16)?;

        self.position.write(writer)?;

        self.ambient_color_animation
            .write_versioned(writer, version)?;
        self.ambient_intensity_animation
            .write_versioned(writer, version)?;
        self.diffuse_color_animation
            .write_versioned(writer, version)?;
        self.diffuse_intensity_animation
            .write_versioned(writer, version)?;
        self.attenuation_start_animation
            .write_versioned(writer, version)?;
        self.attenuation_end_animation
            .write_versioned(writer, version)?;
        self.visibility_animation.write_versioned(writer, version)?;

        Ok(())
    }

    /// Convert this light to a different version (no version differences for lights)
    pub fn convert(&self, _target_version: M2Version) -> Self {
        self.clone()
    }

    /// Create a new light with default values
    pub fn new(light_type: M2LightType, bone_index: u16, id: u32) -> Self {
        Self {
            light_type,
            bone_index,
            position: C3Vector {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            ambient_color_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            ambient_intensity_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            diffuse_color_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            diffuse_intensity_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            attenuation_start_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            attenuation_end_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            visibility_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            id,
            flags: match light_type {
                M2LightType::Directional => M2LightFlags::DIRECTIONAL,
                _ => M2LightFlags::empty(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_light_parse_write() {
        let light = M2Light::new(M2LightType::Point, 1, 0);

        // Test write
        let mut data = Vec::new();
        light
            .write(&mut data, M2Version::Vanilla.to_header_version())
            .unwrap();

        // Test parse
        let mut cursor = Cursor::new(data);
        let parsed = M2Light::parse(&mut cursor, M2Version::Vanilla.to_header_version()).unwrap();

        assert_eq!(parsed.light_type, M2LightType::Point);
        assert_eq!(parsed.bone_index, 1);
        assert_eq!(parsed.id, 0);
        assert_eq!(parsed.flags, M2LightFlags::empty());
    }

    #[test]
    fn test_light_types() {
        assert_eq!(M2LightType::from_u8(0), Some(M2LightType::Directional));
        assert_eq!(M2LightType::from_u8(1), Some(M2LightType::Point));
        assert_eq!(M2LightType::from_u8(2), Some(M2LightType::Spot));
        assert_eq!(M2LightType::from_u8(3), Some(M2LightType::Ambient));
        assert_eq!(M2LightType::from_u8(4), None);
    }

    #[test]
    fn test_light_flags() {
        let flags = M2LightFlags::DIRECTIONAL;
        assert!(flags.contains(M2LightFlags::DIRECTIONAL));
        assert!(!flags.contains(M2LightFlags::UNKNOWN_BE_HAIR));
    }
}
