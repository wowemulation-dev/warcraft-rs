//! Chunked `.phys` file parser and writer (Mists of Pandaria+)
//!
//! `.phys` files describe the Domino rigid-body physics attached to an M2
//! model (ragdolls and vegetation push volumes). The file is a chunk stream
//! that starts with a `PHYS` chunk holding a `u16` version. Chunk tags are
//! stored with reversed FourCC bytes on disk, like WMO and ADT chunks.
//!
//! This module models the version 0 layouts used through 5.4.8 (`PHYS`,
//! `BOXS`, `SPHS`, `CAPS`, `SHAP`, `BODY`, `WELJ`, `JOIN`). Unrecognized
//! chunks are preserved verbatim so a parse/write round-trip keeps the
//! complete file.

use std::io::{Cursor, Read, Write};

use crate::common::C3Vector;
use crate::error::{M2Error, Result};
use crate::io_ext::{ReadExt, WriteExt};

const PHYS_BODY_SIZE: usize = 28;
const PHYS_BOX_SIZE: usize = 60;
const PHYS_CAPSULE_SIZE: usize = 28;
const PHYS_SHAPE_SIZE: usize = 20;
const PHYS_SPHERE_SIZE: usize = 16;
const PHYS_JOINT_SIZE: usize = 16;
const PHYS_WELD_JOINT_SIZE: usize = 104;

const MAX_SUPPORTED_VERSION: u16 = 6;

fn canonical_magic(raw: [u8; 4]) -> [u8; 4] {
    [raw[3], raw[2], raw[1], raw[0]]
}

const fn raw_magic(canonical: [u8; 4]) -> [u8; 4] {
    [canonical[3], canonical[2], canonical[1], canonical[0]]
}

/// A 3x3 rotation frame plus origin stored in `.phys` files.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsFrame {
    /// First rotation axis
    pub axis_x: C3Vector,
    /// Second rotation axis
    pub axis_y: C3Vector,
    /// Third rotation axis
    pub axis_z: C3Vector,
    /// Frame origin
    pub origin: C3Vector,
}

impl PhysicsFrame {
    /// On-disk size of a frame record in bytes.
    pub const SIZE: usize = 48;

    /// Parse a frame from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            axis_x: C3Vector::parse(reader)?,
            axis_y: C3Vector::parse(reader)?,
            axis_z: C3Vector::parse(reader)?,
            origin: C3Vector::parse(reader)?,
        })
    }

    /// Write a frame to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.axis_x.write(writer)?;
        self.axis_y.write(writer)?;
        self.axis_z.write(writer)?;
        self.origin.write(writer)?;
        Ok(())
    }
}

/// A rigid body (`BODY` chunk, version 0/1 layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsBody {
    /// Body type: 0 = kinematic, 1 = dynamic
    pub body_type: u16,
    /// On-disk padding
    pub padding: u16,
    /// Body position in model space
    pub position: C3Vector,
    /// M2 bone index (low 16 bits are used by the client)
    pub bone_index: u32,
    /// First shape index in the shape array
    pub shape_index: u32,
    /// Number of shapes used by this body
    pub shape_count: u32,
}

impl PhysicsBody {
    /// Parse a `BODY` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            body_type: reader.read_u16_le()?,
            padding: reader.read_u16_le()?,
            position: C3Vector::parse(reader)?,
            bone_index: reader.read_u32_le()?,
            shape_index: reader.read_u32_le()?,
            shape_count: reader.read_u32_le()?,
        })
    }

    /// Write a `BODY` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_u16_le(self.body_type)?;
        writer.write_u16_le(self.padding)?;
        self.position.write(writer)?;
        writer.write_u32_le(self.bone_index)?;
        writer.write_u32_le(self.shape_index)?;
        writer.write_u32_le(self.shape_count)?;
        Ok(())
    }
}

/// A shape binding (`SHAP` chunk, version 0/1 layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsShape {
    /// Shape type: 0 = box, 1 = capsule, 2 = sphere
    pub shape_type: u16,
    /// Index into the matching shape list chunk
    pub shape_index: u16,
    /// Collision game flags
    pub game_flags: u16,
    /// On-disk padding
    pub padding: u16,
    /// Friction coefficient
    pub friction: f32,
    /// Restitution coefficient
    pub restitution: f32,
    /// Density
    pub density: f32,
}

impl PhysicsShape {
    /// Parse a `SHAP` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            shape_type: reader.read_u16_le()?,
            shape_index: reader.read_u16_le()?,
            game_flags: reader.read_u16_le()?,
            padding: reader.read_u16_le()?,
            friction: reader.read_f32_le()?,
            restitution: reader.read_f32_le()?,
            density: reader.read_f32_le()?,
        })
    }

    /// Write a `SHAP` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_u16_le(self.shape_type)?;
        writer.write_u16_le(self.shape_index)?;
        writer.write_u16_le(self.game_flags)?;
        writer.write_u16_le(self.padding)?;
        writer.write_f32_le(self.friction)?;
        writer.write_f32_le(self.restitution)?;
        writer.write_f32_le(self.density)?;
        Ok(())
    }
}

/// A box shape (`BOXS` chunk).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsBox {
    /// Box frame
    pub transform: PhysicsFrame,
    /// Half extents of the box
    pub half_extents: C3Vector,
}

impl PhysicsBox {
    /// Parse a `BOXS` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            transform: PhysicsFrame::parse(reader)?,
            half_extents: C3Vector::parse(reader)?,
        })
    }

    /// Write a `BOXS` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.transform.write(writer)?;
        self.half_extents.write(writer)?;
        Ok(())
    }
}

/// A capsule shape (`CAPS` chunk).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsCapsule {
    /// First capsule endpoint
    pub local_position1: C3Vector,
    /// Second capsule endpoint
    pub local_position2: C3Vector,
    /// Capsule radius
    pub radius: f32,
}

impl PhysicsCapsule {
    /// Parse a `CAPS` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            local_position1: C3Vector::parse(reader)?,
            local_position2: C3Vector::parse(reader)?,
            radius: reader.read_f32_le()?,
        })
    }

    /// Write a `CAPS` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.local_position1.write(writer)?;
        self.local_position2.write(writer)?;
        writer.write_f32_le(self.radius)?;
        Ok(())
    }
}

/// A sphere shape (`SPHS` chunk).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsSphere {
    /// Sphere center in local space
    pub local_position: C3Vector,
    /// Sphere radius
    pub radius: f32,
}

impl PhysicsSphere {
    /// Parse a `SPHS` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            local_position: C3Vector::parse(reader)?,
            radius: reader.read_f32_le()?,
        })
    }

    /// Write an `SPHS` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.local_position.write(writer)?;
        writer.write_f32_le(self.radius)?;
        Ok(())
    }
}

/// A joint reference (`JOIN` chunk).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsJoint {
    /// Index of the first body
    pub body_a_index: u32,
    /// Index of the second body
    pub body_b_index: u32,
    /// Unused field, zero in shipped files
    pub unused: u32,
    /// Joint family: 0 spherical, 1 shoulder, 2 weld, 3 revolute, 4 prismatic, 5 distance
    pub joint_type: u16,
    /// Index into the corresponding joint family chunk
    pub joint_id: u16,
}

impl PhysicsJoint {
    /// Parse a `JOIN` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            body_a_index: reader.read_u32_le()?,
            body_b_index: reader.read_u32_le()?,
            unused: reader.read_u32_le()?,
            joint_type: reader.read_u16_le()?,
            joint_id: reader.read_u16_le()?,
        })
    }

    /// Write a `JOIN` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_u32_le(self.body_a_index)?;
        writer.write_u32_le(self.body_b_index)?;
        writer.write_u32_le(self.unused)?;
        writer.write_u16_le(self.joint_type)?;
        writer.write_u16_le(self.joint_id)?;
        Ok(())
    }
}

/// A weld joint (`WELJ` chunk, version 0/1 layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsWeldJoint {
    /// Frame on the first body
    pub frame_a: PhysicsFrame,
    /// Frame on the second body
    pub frame_b: PhysicsFrame,
    /// Angular spring frequency in Hz (0 locks rotation rigidly)
    pub angular_frequency_hz: f32,
    /// Angular spring damping ratio
    pub angular_damping_ratio: f32,
}

impl PhysicsWeldJoint {
    /// Parse a `WELJ` record from a reader.
    pub fn parse<R: Read>(reader: &mut R) -> Result<Self> {
        Ok(Self {
            frame_a: PhysicsFrame::parse(reader)?,
            frame_b: PhysicsFrame::parse(reader)?,
            angular_frequency_hz: reader.read_f32_le()?,
            angular_damping_ratio: reader.read_f32_le()?,
        })
    }

    /// Write a `WELJ` record to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.frame_a.write(writer)?;
        self.frame_b.write(writer)?;
        writer.write_f32_le(self.angular_frequency_hz)?;
        writer.write_f32_le(self.angular_damping_ratio)?;
        Ok(())
    }
}

/// A chunk in a `.phys` file other than the leading `PHYS` header.
#[derive(Debug, Clone, PartialEq)]
pub enum PhysicsChunk {
    /// `BOXS` box shapes
    Boxes(Vec<PhysicsBox>),
    /// `SPHS` sphere shapes
    Spheres(Vec<PhysicsSphere>),
    /// `CAPS` capsule shapes
    Capsules(Vec<PhysicsCapsule>),
    /// `SHAP` shape bindings
    Shapes(Vec<PhysicsShape>),
    /// `BODY` rigid bodies
    Bodies(Vec<PhysicsBody>),
    /// `JOIN` joint references
    Joints(Vec<PhysicsJoint>),
    /// `WELJ` weld joints
    WeldJoints(Vec<PhysicsWeldJoint>),
    /// Unrecognized chunk preserved verbatim. `magic` is the canonical
    /// (unreversed) FourCC from the format documentation.
    Unknown { magic: [u8; 4], data: Vec<u8> },
}

trait PhysRecord: Sized {
    fn parse_record<R: Read>(reader: &mut R) -> Result<Self>;
    fn write_record<W: Write>(&self, writer: &mut W) -> Result<()>;
}

macro_rules! impl_phys_record {
    ($($ty:ty),* $(,)?) => {
        $(impl PhysRecord for $ty {
            fn parse_record<R: Read>(reader: &mut R) -> Result<Self> {
                Self::parse(reader)
            }

            fn write_record<W: Write>(&self, writer: &mut W) -> Result<()> {
                self.write(writer)
            }
        })*
    };
}

impl_phys_record!(
    PhysicsBody,
    PhysicsShape,
    PhysicsBox,
    PhysicsCapsule,
    PhysicsSphere,
    PhysicsJoint,
    PhysicsWeldJoint,
);

fn parse_records<T: PhysRecord>(payload: &[u8], stride: usize, name: &str) -> Result<Vec<T>> {
    if !payload.len().is_multiple_of(stride) {
        return Err(M2Error::ParseError(format!(
            "{} chunk size {} is not a multiple of record size {}",
            name,
            payload.len(),
            stride
        )));
    }
    let count = payload.len() / stride;
    let mut cursor = Cursor::new(payload);
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        records.push(T::parse_record(&mut cursor)?);
    }
    Ok(records)
}

/// Parsed `.phys` file contents.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsData {
    /// `.phys` format version from the `PHYS` chunk
    pub version: u16,
    /// Data chunks in file order (excluding the leading `PHYS` chunk)
    pub chunks: Vec<PhysicsChunk>,
}

impl PhysicsData {
    /// Parse `.phys` file contents.
    pub fn parse(data: &[u8]) -> Result<Self> {
        Ok(Self::parse_with_trailing_padding(data)?.0)
    }

    /// Parse `.phys` file contents and return any trailing zero padding.
    pub fn parse_with_trailing_padding(data: &[u8]) -> Result<(Self, &[u8])> {
        if data.len() < 8 {
            return Err(M2Error::ParseError(
                "PHYS file too small for header".to_string(),
            ));
        }

        let mut reader = Cursor::new(data);
        let mut version = None;
        let mut chunks = Vec::new();
        let mut consumed = 0usize;

        while (reader.position() as usize) < data.len() {
            let remaining = data.len() - reader.position() as usize;
            if version.is_some()
                && data[reader.position() as usize..]
                    .iter()
                    .all(|&byte| byte == 0)
            {
                break;
            }
            if remaining < 8 {
                return Err(M2Error::ParseError(format!(
                    "Truncated .phys chunk header with {} bytes remaining",
                    remaining
                )));
            }

            let mut magic = [0u8; 4];
            reader.read_exact(&mut magic)?;
            let canonical = canonical_magic(magic);
            let size = reader.read_u32_le()? as usize;
            let payload_start = reader.position() as usize;
            let payload_end = payload_start.checked_add(size).ok_or_else(|| {
                M2Error::ParseError(format!(
                    "Chunk {} size {} overflows file bounds",
                    String::from_utf8_lossy(&canonical),
                    size
                ))
            })?;
            if payload_end > data.len() {
                return Err(M2Error::ParseError(format!(
                    "Chunk {} extends past end of file",
                    String::from_utf8_lossy(&canonical)
                )));
            }
            let payload = &data[payload_start..payload_end];
            reader.set_position(payload_end as u64);
            consumed = payload_end;

            if version.is_none() {
                if &canonical != b"PHYS" {
                    return Err(M2Error::ParseError(format!(
                        "Invalid PHYS magic: {:?}, expected PHYS",
                        magic
                    )));
                }
                if payload.len() != 2 {
                    return Err(M2Error::ParseError(format!(
                        "PHYS chunk should contain exactly 2 bytes, got {}",
                        payload.len()
                    )));
                }
                let parsed_version = u16::from_le_bytes([payload[0], payload[1]]);
                if parsed_version > MAX_SUPPORTED_VERSION {
                    return Err(M2Error::UnsupportedVersion(format!(
                        "PHYS version {}",
                        parsed_version
                    )));
                }
                version = Some(parsed_version);
                continue;
            }

            let chunk = match &canonical {
                b"BOXS" => PhysicsChunk::Boxes(parse_records(payload, PHYS_BOX_SIZE, "BOXS")?),
                b"SPHS" => PhysicsChunk::Spheres(parse_records(payload, PHYS_SPHERE_SIZE, "SPHS")?),
                b"CAPS" => {
                    PhysicsChunk::Capsules(parse_records(payload, PHYS_CAPSULE_SIZE, "CAPS")?)
                }
                b"SHAP" => PhysicsChunk::Shapes(parse_records(payload, PHYS_SHAPE_SIZE, "SHAP")?),
                b"BODY" => PhysicsChunk::Bodies(parse_records(payload, PHYS_BODY_SIZE, "BODY")?),
                b"JOIN" => PhysicsChunk::Joints(parse_records(payload, PHYS_JOINT_SIZE, "JOIN")?),
                b"WELJ" => {
                    PhysicsChunk::WeldJoints(parse_records(payload, PHYS_WELD_JOINT_SIZE, "WELJ")?)
                }
                b"PHYS" => {
                    return Err(M2Error::ParseError(
                        "Duplicate PHYS chunk in .phys file".to_string(),
                    ));
                }
                _ => PhysicsChunk::Unknown {
                    magic: canonical,
                    data: payload.to_vec(),
                },
            };
            chunks.push(chunk);
        }

        let version = version.ok_or_else(|| {
            M2Error::ParseError("Missing PHYS header chunk in .phys file".to_string())
        })?;

        Ok((Self { version, chunks }, &data[consumed..]))
    }

    /// Serialize to a writer.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        write_chunk(writer, *b"PHYS", &self.version.to_le_bytes())?;

        for chunk in &self.chunks {
            match chunk {
                PhysicsChunk::Boxes(boxes) => {
                    let payload = serialize_records(boxes, boxes.len() * PHYS_BOX_SIZE)?;
                    write_chunk(writer, *b"BOXS", &payload)?;
                }
                PhysicsChunk::Spheres(spheres) => {
                    let payload = serialize_records(spheres, spheres.len() * PHYS_SPHERE_SIZE)?;
                    write_chunk(writer, *b"SPHS", &payload)?;
                }
                PhysicsChunk::Capsules(capsules) => {
                    let payload = serialize_records(capsules, capsules.len() * PHYS_CAPSULE_SIZE)?;
                    write_chunk(writer, *b"CAPS", &payload)?;
                }
                PhysicsChunk::Shapes(shapes) => {
                    let payload = serialize_records(shapes, shapes.len() * PHYS_SHAPE_SIZE)?;
                    write_chunk(writer, *b"SHAP", &payload)?;
                }
                PhysicsChunk::Bodies(bodies) => {
                    let payload = serialize_records(bodies, bodies.len() * PHYS_BODY_SIZE)?;
                    write_chunk(writer, *b"BODY", &payload)?;
                }
                PhysicsChunk::Joints(joints) => {
                    let payload = serialize_records(joints, joints.len() * PHYS_JOINT_SIZE)?;
                    write_chunk(writer, *b"JOIN", &payload)?;
                }
                PhysicsChunk::WeldJoints(joints) => {
                    let payload = serialize_records(joints, joints.len() * PHYS_WELD_JOINT_SIZE)?;
                    write_chunk(writer, *b"WELJ", &payload)?;
                }
                PhysicsChunk::Unknown { magic, data } => write_chunk(writer, *magic, data)?,
            }
        }

        Ok(())
    }

    /// Serialize in memory.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write(&mut bytes)?;
        Ok(bytes)
    }

    /// Serialize after checking that reparse and a second write are identical.
    pub fn write_checked<W: Write>(&self, writer: &mut W) -> Result<()> {
        let bytes = self.to_bytes()?;
        let reparsed = Self::parse(&bytes)?;
        if reparsed != *self {
            return Err(M2Error::ValidationError(
                "serialized .phys data changed after reparse".to_string(),
            ));
        }
        if reparsed.to_bytes()? != bytes {
            return Err(M2Error::ValidationError(
                "serialized .phys data is not idempotent after reparse".to_string(),
            ));
        }
        writer.write_all(&bytes)?;
        Ok(())
    }

    /// Validated in-memory serialization.
    pub fn to_bytes_checked(&self) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.write_checked(&mut bytes)?;
        Ok(bytes)
    }

    /// Iterate over all box shapes in chunk order.
    pub fn boxes(&self) -> impl Iterator<Item = &PhysicsBox> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Boxes(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all sphere shapes in chunk order.
    pub fn spheres(&self) -> impl Iterator<Item = &PhysicsSphere> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Spheres(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all capsule shapes in chunk order.
    pub fn capsules(&self) -> impl Iterator<Item = &PhysicsCapsule> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Capsules(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all shape bindings in chunk order.
    pub fn shapes(&self) -> impl Iterator<Item = &PhysicsShape> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Shapes(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all rigid bodies in chunk order.
    pub fn bodies(&self) -> impl Iterator<Item = &PhysicsBody> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Bodies(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all joint references in chunk order.
    pub fn joints(&self) -> impl Iterator<Item = &PhysicsJoint> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::Joints(values) => values.as_slice(),
            _ => &[],
        })
    }

    /// Iterate over all weld joints in chunk order.
    pub fn weld_joints(&self) -> impl Iterator<Item = &PhysicsWeldJoint> {
        self.chunks.iter().flat_map(|chunk| match chunk {
            PhysicsChunk::WeldJoints(values) => values.as_slice(),
            _ => &[],
        })
    }
}

fn serialize_records<T: PhysRecord>(records: &[T], expected_size: usize) -> Result<Vec<u8>> {
    let mut payload = Vec::with_capacity(expected_size);
    for record in records {
        record.write_record(&mut payload)?;
    }
    if payload.len() != expected_size {
        return Err(M2Error::ValidationError(format!(
            "serialized chunk size {} does not match expected size {}",
            payload.len(),
            expected_size
        )));
    }
    Ok(payload)
}

fn write_chunk<W: Write>(writer: &mut W, canonical_magic: [u8; 4], payload: &[u8]) -> Result<()> {
    let size = u32::try_from(payload.len())
        .map_err(|_| M2Error::ValidationError("chunk payload exceeds 32-bit size".to_string()))?;
    writer.write_all(&raw_magic(canonical_magic))?;
    writer.write_u32_le(size)?;
    writer.write_all(payload)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_chunk(data: &mut Vec<u8>, canonical_magic: [u8; 4], payload: &[u8]) {
        data.extend_from_slice(&raw_magic(canonical_magic));
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        data.extend_from_slice(payload);
    }

    #[test]
    fn parses_and_roundtrips_version_zero_chunks() {
        let mut data = Vec::new();
        push_chunk(&mut data, *b"PHYS", &0u16.to_le_bytes());

        let mut boxs = Vec::new();
        let transform = PhysicsFrame {
            axis_x: C3Vector {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            axis_y: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            axis_z: C3Vector {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
            origin: C3Vector::default(),
        };
        PhysicsBox {
            transform,
            half_extents: C3Vector {
                x: 0.01,
                y: 0.01,
                z: 0.01,
            },
        }
        .write(&mut boxs)
        .unwrap();
        push_chunk(&mut data, *b"BOXS", &boxs);

        let mut caps = Vec::new();
        PhysicsCapsule {
            local_position1: C3Vector::default(),
            local_position2: C3Vector {
                x: 0.02,
                y: 0.05,
                z: -0.07,
            },
            radius: 0.03,
        }
        .write(&mut caps)
        .unwrap();
        push_chunk(&mut data, *b"CAPS", &caps);

        let mut shaps = Vec::new();
        PhysicsShape {
            shape_type: 1,
            shape_index: 0,
            game_flags: 0,
            padding: 0,
            friction: 0.4,
            restitution: 0.0,
            density: 1000.0,
        }
        .write(&mut shaps)
        .unwrap();
        push_chunk(&mut data, *b"SHAP", &shaps);

        let mut bodies = Vec::new();
        PhysicsBody {
            body_type: 0,
            padding: 0,
            position: C3Vector::default(),
            bone_index: 0xFFFF,
            shape_index: 0,
            shape_count: 1,
        }
        .write(&mut bodies)
        .unwrap();
        push_chunk(&mut data, *b"BODY", &bodies);

        let mut welj = Vec::new();
        PhysicsWeldJoint {
            frame_a: transform,
            frame_b: transform,
            angular_frequency_hz: 12.0,
            angular_damping_ratio: 0.5,
        }
        .write(&mut welj)
        .unwrap();
        push_chunk(&mut data, *b"WELJ", &welj);

        let mut joins = Vec::new();
        PhysicsJoint {
            body_a_index: 0,
            body_b_index: 1,
            unused: 0,
            joint_type: 2,
            joint_id: 0,
        }
        .write(&mut joins)
        .unwrap();
        push_chunk(&mut data, *b"JOIN", &joins);

        let parsed = PhysicsData::parse(&data).unwrap();
        assert_eq!(parsed.version, 0);
        assert_eq!(parsed.boxes().count(), 1);
        assert_eq!(parsed.capsules().count(), 1);
        assert_eq!(parsed.shapes().count(), 1);
        assert_eq!(parsed.bodies().count(), 1);
        assert_eq!(parsed.weld_joints().count(), 1);
        assert_eq!(parsed.joints().count(), 1);
        assert_eq!(parsed.joints().next().unwrap().joint_type, 2);
        assert_eq!(parsed.to_bytes().unwrap(), data);
        assert_eq!(parsed.to_bytes_checked().unwrap(), data);
    }

    #[test]
    fn preserves_unknown_chunks_and_order() {
        let mut data = Vec::new();
        push_chunk(&mut data, *b"PHYS", &3u16.to_le_bytes());
        push_chunk(&mut data, *b"UNKN", &[0xDE, 0xAD, 0xBE, 0xEF]);
        push_chunk(&mut data, *b"SPHS", &[0u8; PHYS_SPHERE_SIZE]);

        let parsed = PhysicsData::parse(&data).unwrap();
        assert_eq!(parsed.version, 3);
        assert!(matches!(
            &parsed.chunks[0],
            PhysicsChunk::Unknown {
                magic,
                data,
            } if magic == b"UNKN" && data == &[0xDE, 0xAD, 0xBE, 0xEF]
        ));
        assert_eq!(parsed.spheres().count(), 1);
        assert_eq!(parsed.to_bytes().unwrap(), data);
    }

    #[test]
    fn rejects_invalid_frames_and_missing_phys() {
        let bad_magic = b"BADS\x02\x00\x00\x00\x00\x00".to_vec();
        assert!(
            PhysicsData::parse(&bad_magic)
                .unwrap_err()
                .to_string()
                .contains("Invalid PHYS magic")
        );

        let mut bad_size = Vec::new();
        push_chunk(&mut bad_size, *b"PHYS", &0u16.to_le_bytes());
        push_chunk(&mut bad_size, *b"BODY", &[0u8; 10]);
        assert!(
            PhysicsData::parse(&bad_size)
                .unwrap_err()
                .to_string()
                .contains("not a multiple of record size")
        );

        let mut unsupported = Vec::new();
        push_chunk(&mut unsupported, *b"PHYS", &7u16.to_le_bytes());
        assert!(
            PhysicsData::parse(&unsupported)
                .unwrap_err()
                .to_string()
                .contains("Unsupported version")
        );
    }
}
