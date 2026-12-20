use crate::io_ext::{ReadExt, WriteExt};
use std::io::{Read, Seek, Write};

use crate::chunks::animation::{M2AnimationBlock, M2AnimationTrack};
use crate::common::C3Vector;
use crate::error::Result;
use crate::version::M2Version;

bitflags::bitflags! {
    /// Camera flags as defined in the M2 format
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct M2CameraFlags: u16 {
        /// Camera uses custom UVs for positioning
        const CUSTOM_UV = 0x01;
        /// Auto-generated camera based on model
        const AUTO_GENERATED = 0x02;
        /// Camera is at global scene coordinates
        const GLOBAL_POSITION = 0x04;
    }
}

/// Represents a camera in an M2 model
///
/// Camera structure layout:
/// - Pre-WotLK (version < 264): 124 bytes
///   - type(4) + fov/far/near(12) + pos_track(28) + pos_base(12)
///   - + target_track(28) + target_base(12) + roll_track(28)
/// - WotLK (264..272): 100 bytes
///   - type(4) + fov/far/near(12) + pos_track(20) + pos_base(12)
///   - + target_track(20) + target_base(12) + roll_track(20)
/// - Cataclysm+ (version >= 272): 116 bytes
///   - type(4) + far/near(8) + pos_track(20) + pos_base(12)
///   - + target_track(20) + target_base(12) + roll_track(20) + fov_track(20)
#[derive(Debug, Clone)]
pub struct M2Camera {
    /// Camera type (0=portrait, 1=character info, -1=default)
    pub camera_type: u32,
    /// Field of view (in radians, pre-Cataclysm static field)
    pub fov: f32,
    /// Far clip distance
    pub far_clip: f32,
    /// Near clip distance
    pub near_clip: f32,
    /// Camera position animation
    pub position_animation: M2AnimationBlock<C3Vector>,
    /// Camera position base (default position when not animated)
    pub position_base: C3Vector,
    /// Target position animation
    pub target_position_animation: M2AnimationBlock<C3Vector>,
    /// Target position base (default target when not animated)
    pub target_position_base: C3Vector,
    /// Roll animation (rotation around the view axis)
    pub roll_animation: M2AnimationBlock<f32>,
    /// Field-of-view animation (Cataclysm+ only)
    pub fov_animation: Option<M2AnimationBlock<f32>>,
    /// Legacy camera ID field (not stored on disk)
    pub id: u32,
    /// Legacy camera flags field (not stored on disk)
    pub flags: M2CameraFlags,
}

impl M2Camera {
    /// Parse a camera from a reader based on the M2 version
    pub fn parse<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let camera_type = reader.read_u32_le()?;

        let (fov, far_clip, near_clip, fov_animation) = if version >= 272 {
            let far_clip = reader.read_f32_le()?;
            let near_clip = reader.read_f32_le()?;
            (0.0, far_clip, near_clip, None)
        } else {
            let fov = reader.read_f32_le()?;
            let far_clip = reader.read_f32_le()?;
            let near_clip = reader.read_f32_le()?;
            (fov, far_clip, near_clip, None)
        };

        // Position track followed by position base (C3Vector)
        let position_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let position_base = C3Vector::parse(reader)?;

        // Target position track followed by target base (C3Vector)
        let target_position_animation = M2AnimationBlock::parse_versioned(reader, version)?;
        let target_position_base = C3Vector::parse(reader)?;

        // Roll track (no base value - roll defaults to 0)
        let roll_animation = M2AnimationBlock::parse_versioned(reader, version)?;

        let fov_animation = if version >= 272 {
            Some(M2AnimationBlock::parse_versioned(reader, version)?)
        } else {
            fov_animation
        };

        Ok(Self {
            camera_type,
            fov,
            far_clip,
            near_clip,
            position_animation,
            position_base,
            target_position_animation,
            target_position_base,
            roll_animation,
            fov_animation,
            id: 0,
            flags: M2CameraFlags::empty(),
        })
    }

    /// Write a camera to a writer based on the M2 version
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        writer.write_u32_le(self.camera_type)?;
        if version >= 272 {
            writer.write_f32_le(self.far_clip)?;
            writer.write_f32_le(self.near_clip)?;
        } else {
            writer.write_f32_le(self.fov)?;
            writer.write_f32_le(self.far_clip)?;
            writer.write_f32_le(self.near_clip)?;
        }

        // Position track followed by position base
        self.position_animation.write_versioned(writer, version)?;
        self.position_base.write(writer)?;

        // Target position track followed by target base
        self.target_position_animation
            .write_versioned(writer, version)?;
        self.target_position_base.write(writer)?;

        // Roll track (no base value)
        self.roll_animation.write_versioned(writer, version)?;

        if version >= 272 {
            if let Some(fov_anim) = &self.fov_animation {
                fov_anim.write_versioned(writer, version)?;
            } else {
                M2AnimationBlock::<f32>::new(M2AnimationTrack::default())
                    .write_versioned(writer, version)?;
            }
        }

        Ok(())
    }

    /// Convert this camera to a different version.
    ///
    /// Cataclysm/MoP replace the static FOV field with a fourth animation
    /// track; pre-Cataclysm layouts have no such track.
    pub fn convert(&self, target_version: M2Version) -> Self {
        let mut converted = self.clone();
        let target_num = target_version.to_header_version();
        if target_num >= 272 {
            if converted.fov_animation.is_none() {
                converted.fov_animation = Some(M2AnimationBlock::new(M2AnimationTrack::default()));
            }
        } else {
            converted.fov_animation = None;
        }
        converted
    }

    /// Create a new camera with default values
    pub fn new(id: u32) -> Self {
        Self {
            camera_type: 0,
            fov: 0.8726646, // 50 degrees in radians
            far_clip: 100.0,
            near_clip: 0.1,
            position_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            position_base: C3Vector::default(),
            target_position_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            target_position_base: C3Vector::default(),
            roll_animation: M2AnimationBlock::new(M2AnimationTrack::default()),
            fov_animation: None,
            id,
            flags: M2CameraFlags::empty(),
        }
    }

    /// Returns the size of a camera in bytes for the given version
    pub fn size(version: u32) -> usize {
        if version >= 272 {
            // Cata+: type(4) + far/near(8) + 4*20 tracks + 2*12 bases
            12 + 80 + 24
        } else if version >= 264 {
            // WotLK: type+fov/far/near(16) + 3*20 tracks + 2*12 bases
            16 + 60 + 24
        } else {
            // Pre-WotLK: 28-byte tracks
            16 + 84 + 24
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_camera_parse_write_vanilla() {
        let camera = M2Camera::new(1);
        let version = M2Version::Vanilla.to_header_version();

        // Test write
        let mut data = Vec::new();
        camera.write(&mut data, version).unwrap();

        // Vanilla camera: type(4) + fov/far/near(12) + 3 tracks(28*3) + 2 bases(12*2)
        // = 16 + 84 + 24 = 124 bytes (no id/flags)
        assert_eq!(data.len(), 124);

        // Test parse
        let mut cursor = Cursor::new(data);
        let parsed = M2Camera::parse(&mut cursor, version).unwrap();

        assert_eq!(parsed.camera_type, 0);
        // id defaults to 0 for Vanilla (not stored in file)
        assert_eq!(parsed.id, 0);
        assert_eq!(parsed.flags, M2CameraFlags::empty());
    }

    #[test]
    fn test_camera_parse_write_wotlk() {
        let mut camera = M2Camera::new(5);
        camera.flags = M2CameraFlags::CUSTOM_UV;
        let version = M2Version::WotLK.to_header_version();

        // Test write
        let mut data = Vec::new();
        camera.write(&mut data, version).unwrap();
        assert_eq!(data.len(), 100);

        // Test parse
        let mut cursor = Cursor::new(data);
        let parsed = M2Camera::parse(&mut cursor, version).unwrap();

        assert_eq!(parsed.camera_type, 0);
    }

    #[test]
    fn test_camera_flags() {
        let flags = M2CameraFlags::CUSTOM_UV | M2CameraFlags::AUTO_GENERATED;
        assert!(flags.contains(M2CameraFlags::CUSTOM_UV));
        assert!(flags.contains(M2CameraFlags::AUTO_GENERATED));
        assert!(!flags.contains(M2CameraFlags::GLOBAL_POSITION));
    }

    #[test]
    fn test_camera_size() {
        // These are the expected format sizes (not current implementation sizes)
        assert_eq!(M2Camera::size(256), 124); // Vanilla (28-byte tracks)
        assert_eq!(M2Camera::size(263), 124); // TBC (28-byte tracks)
        assert_eq!(M2Camera::size(264), 100); // WotLK (20-byte tracks)
        assert_eq!(M2Camera::size(272), 116); // Cata/MoP (fov spline track)
    }
}
