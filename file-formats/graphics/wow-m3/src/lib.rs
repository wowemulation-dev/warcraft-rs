//! Parser and writer for World of Warcraft M3/Model3 container files.
//!
//! The format is a little-endian chunk stream. Every outer chunk and every
//! nested `MES3` subchunk has a 16-byte header (`tag`, `size`, `property_a`,
//! `property_b`) followed by `size` payload bytes. The parser keeps data in
//! typed form and validates ranges, formats, and chunk bounds. The writer
//! serializes the typed model back into the same chunk layout, recomputing
//! `M3SI` shader-data word offsets.

use std::fmt;

use thiserror::Error;

pub mod anim3;
pub mod mtl3lib;
pub use anim3::*;
pub use mtl3lib::*;

/// `M3DT` outer header chunk tag.
pub const M3_CHUNK_HEADER: u32 = u32::from_le_bytes(*b"M3DT");
/// `MES3` mesh chunk tag.
pub const M3_CHUNK_MESH: u32 = u32::from_le_bytes(*b"MES3");
/// `M3SI` material/instance chunk tag.
pub const M3_CHUNK_INSTANCES: u32 = u32::from_le_bytes(*b"M3SI");
/// `M3XF` model transform chunk tag.
pub const M3_CHUNK_TRANSFORM: u32 = u32::from_le_bytes(*b"M3XF");
/// `M3CL` collision chunk tag.
pub const M3_CHUNK_COLLISION: u32 = u32::from_le_bytes(*b"M3CL");
/// `M3ST` string table chunk tag.
pub const M3_CHUNK_STRING_TABLE: u32 = u32::from_le_bytes(*b"M3ST");
/// `M3VS` vertex shader chunk tag.
pub const M3_CHUNK_VERTEX_SHADER: u32 = u32::from_le_bytes(*b"M3VS");
/// `M3PT` particle template chunk tag.
pub const M3_CHUNK_PARTICLES: u32 = u32::from_le_bytes(*b"M3PT");
/// `M3EP` extra property chunk tag.
pub const M3_CHUNK_EXTRA_PROPERTIES: u32 = u32::from_le_bytes(*b"M3EP");
/// `M3AN` binary Anim3 graph chunk tag (synthetic/editor extension).
pub const M3_CHUNK_ANIM3: u32 = u32::from_le_bytes(*b"M3AN");

/// `M3PT` nested subchunk tags. The pinned 1.60.1 client compares
/// byte-reversed `FourCC` values; the constants keep the on-disk tag values.
pub const M3_PT_TD3P: u32 = u32::from_le_bytes(*b"TD3P");
/// `M3PT` nested material/hash slot `+0x08`.
pub const M3_PT_ILAM: u32 = u32::from_le_bytes(*b"ILAM");
/// `M3PT` nested shader slot `+0x10`.
pub const M3_PT_SLAM: u32 = u32::from_le_bytes(*b"SLAM");
/// `M3PT` nested main slot `+0x18`.
pub const M3_PT_NIAM: u32 = u32::from_le_bytes(*b"NIAM");
/// `M3PT` nested shader slot `+0x20`.
pub const M3_PT_RDHS: u32 = u32::from_le_bytes(*b"RDHS");
/// `M3PT` nested emission slot `+0x28`.
pub const M3_PT_SIME: u32 = u32::from_le_bytes(*b"SIME");
/// `M3PT` nested slot `+0x30`.
pub const M3_PT_SRUB: u32 = u32::from_le_bytes(*b"SRUB");
/// Runtime template record stride (`0x90` bytes at `CM3Model+0x1368`).
pub const M3_PT_RUNTIME_RECORD_BYTES: usize = 0x90;
/// Runtime word initialized at template record `+0x88` (`0x1419c3050`).
pub const M3_PT_RUNTIME_DEFAULT_WORD: u16 = 0x0604;

/// Nested mesh version chunk tag.
pub const M3_MESH_VERSION: u32 = u32::from_le_bytes(*b"M3VR");
/// Vertex positions buffer tag.
pub const M3_MESH_POSITIONS: u32 = u32::from_le_bytes(*b"VPOS");
/// Vertex normals buffer tag.
pub const M3_MESH_NORMALS: u32 = u32::from_le_bytes(*b"VNML");
/// Primary UV buffer tag.
pub const M3_MESH_UV0: u32 = u32::from_le_bytes(*b"VUV0");
/// Secondary UV buffer tag.
pub const M3_MESH_UV1: u32 = u32::from_le_bytes(*b"VUV1");
/// Third UV buffer tag.
pub const M3_MESH_UV2: u32 = u32::from_le_bytes(*b"VUV2");
/// Fourth UV buffer tag.
pub const M3_MESH_UV3: u32 = u32::from_le_bytes(*b"VUV3");
/// Fifth UV buffer tag.
pub const M3_MESH_UV4: u32 = u32::from_le_bytes(*b"VUV4");
/// Sixth UV buffer tag.
pub const M3_MESH_UV5: u32 = u32::from_le_bytes(*b"VUV5");
/// Tangent buffer tag.
pub const M3_MESH_TANGENTS: u32 = u32::from_le_bytes(*b"VTAN");
/// Index buffer tag.
pub const M3_MESH_INDICES: u32 = u32::from_le_bytes(*b"VINX");
/// Geoset descriptor tag.
pub const M3_MESH_GEOSETS: u32 = u32::from_le_bytes(*b"VGEO");
/// LOD descriptor tag.
pub const M3_MESH_LODS: u32 = u32::from_le_bytes(*b"LODS");
/// Render batch descriptor tag.
pub const M3_MESH_BATCHES: u32 = u32::from_le_bytes(*b"RBAT");
/// String table tag.
pub const M3_MESH_NAMES: u32 = u32::from_le_bytes(*b"VSTR");
/// Bone weight stream tag.
pub const M3_MESH_BONE_WEIGHTS: u32 = u32::from_le_bytes(*b"VWTS");
/// Inverse bind pose stream tag.
pub const M3_MESH_INVERSE_BIND: u32 = u32::from_le_bytes(*b"VIBP");
/// Vertex color stream 0 tag.
pub const M3_MESH_COLOR0: u32 = u32::from_le_bytes(*b"VCL0");
/// Vertex color stream 1 tag.
pub const M3_MESH_COLOR1: u32 = u32::from_le_bytes(*b"VCL1");

/// Collision position stream tag.
pub const M3_COLLISION_POSITIONS: u32 = u32::from_le_bytes(*b"CPOS");
/// Collision normal stream tag.
pub const M3_COLLISION_NORMALS: u32 = u32::from_le_bytes(*b"CNML");
/// Collision index stream tag.
pub const M3_COLLISION_INDICES: u32 = u32::from_le_bytes(*b"CINX");

const FORMAT_1U16: u32 = u32::from_le_bytes(*b"1U16");
const FORMAT_2F32: u32 = u32::from_le_bytes(*b"2F32");
const FORMAT_3F32: u32 = u32::from_le_bytes(*b"3F32");
const FORMAT_4F32: u32 = u32::from_le_bytes(*b"4F32");
const FORMAT_4U8N: u32 = u32::from_le_bytes(*b"4U8N");
const FORMAT_4U8: u32 = u32::from_le_bytes(*b"4U8\0");

/// M3 parse or write error.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum M3Error {
    /// A chunk header or payload was truncated.
    #[error("truncated M3 data at offset {offset} (needed {needed} bytes, have {available})")]
    Truncated {
        /// Requested offset.
        offset: usize,
        /// Requested byte count.
        needed: usize,
        /// Remaining byte count.
        available: usize,
    },
    /// A chunk size overflowed or exceeded the input.
    #[error("invalid M3 chunk size {size} for tag {tag} at offset {offset}")]
    InvalidChunkSize {
        /// Chunk tag as four bytes.
        tag: String,
        /// Declared size.
        size: usize,
        /// Chunk header offset.
        offset: usize,
    },
    /// Required chunk was missing.
    #[error("missing M3 chunk {0}")]
    MissingChunk(String),
    /// Unsupported mesh, instance, or collision version.
    #[error("unsupported M3 version {version} in {kind}")]
    UnsupportedVersion {
        /// Version value.
        version: u32,
        /// Chunk or structure name.
        kind: String,
    },
    /// Unsupported buffer format code.
    #[error("unsupported M3 buffer format '{format}' for {field}")]
    UnsupportedFormat {
        /// Four-character format code.
        format: String,
        /// Field/stream name.
        field: String,
    },
    /// Buffer byte length did not match its element size.
    #[error("invalid M3 buffer length {len} for {field} format '{format}'")]
    InvalidBufferLength {
        /// Field/stream name.
        field: String,
        /// Four-character format code.
        format: String,
        /// Byte length.
        len: usize,
    },
    /// Invalid instance/geoset/batch reference.
    #[error("invalid M3 index {index} for {kind} count {count}")]
    InvalidIndex {
        /// Index value.
        index: usize,
        /// Kind of index.
        kind: String,
        /// Available count.
        count: usize,
    },
    /// Invalid UTF-8 or string content.
    #[error("invalid M3 string data: {0}")]
    InvalidString(String),
    /// A shader-data word offset was negative or out of bounds.
    #[error("invalid M3 shader byte offset {offset} for payload length {len}")]
    InvalidOffset {
        /// Offset in 32-bit words.
        offset: i64,
        /// Payload byte length.
        len: usize,
    },
    /// Invalid Anim3 chunk payload.
    #[error("invalid Anim3 chunk: {0}")]
    InvalidAnim3(String),
}

pub(crate) fn tag_string(tag: u32) -> String {
    tag.to_le_bytes()
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() {
                char::from(*byte)
            } else {
                '?'
            }
        })
        .collect()
}

fn parse_fourcc(text: &str) -> Result<u32, M3Error> {
    let bytes = text.as_bytes();
    if bytes.len() != 4 && bytes.len() != 3 {
        return Err(M3Error::InvalidString(format!(
            "expected four-character M3 code, got '{text}'"
        )));
    }
    if bytes.len() == 3 {
        return Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0]));
    }
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Cursor for bounds-checked little-endian reads.
pub(crate) struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub(crate) fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub(crate) fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], M3Error> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| M3Error::Truncated {
                offset: self.pos,
                needed: len,
                available: self.remaining(),
            })?;
        let slice = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| M3Error::Truncated {
                offset: self.pos,
                needed: len,
                available: self.remaining(),
            })?;
        self.pos = end;
        Ok(slice)
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8, M3Error> {
        Ok(self.read_bytes(1)?[0])
    }

    pub(crate) fn read_u16(&mut self) -> Result<u16, M3Error> {
        let bytes = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub(crate) fn read_u32(&mut self) -> Result<u32, M3Error> {
        let bytes = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(crate) fn read_i32(&mut self) -> Result<i32, M3Error> {
        let bytes = self.read_bytes(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(crate) fn read_u64(&mut self) -> Result<u64, M3Error> {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(self.read_bytes(8)?);
        Ok(u64::from_le_bytes(bytes))
    }

    pub(crate) fn read_f32(&mut self) -> Result<f32, M3Error> {
        let bytes = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// One outer or nested M3 chunk header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct M3ChunkHeader {
    /// Four-character chunk tag as a little-endian integer.
    pub tag: u32,
    /// Payload byte length.
    pub size: usize,
    /// First property word.
    pub property_a: u32,
    /// Second property word.
    pub property_b: u32,
}

impl M3ChunkHeader {
    /// Four-character tag rendered as ASCII.
    #[must_use]
    pub fn tag_str(&self) -> String {
        tag_string(self.tag)
    }
}

/// Raw unknown chunk preserved for round-trip writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M3RawChunk {
    /// Chunk header.
    pub header: M3ChunkHeader,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
}

/// M3DT model header.
#[derive(Debug, Clone, PartialEq)]
pub struct M3Header {
    /// Header version from `M3DT` properties.
    pub version: u32,
    /// Header property B.
    pub property_b: u32,
    /// Unknown word 0.
    pub unknown0: u32,
    /// Unknown halfword A.
    pub unknown1_a: u16,
    /// Unknown halfword B.
    pub unknown1_b: u16,
    /// Unknown word 2.
    pub unknown2: u32,
    /// Unknown word 3.
    pub unknown3: u32,
    /// Unknown word 4.
    pub unknown4: u32,
    /// Unknown word 5.
    pub unknown5: u32,
    /// Header flags.
    pub flags: i32,
    /// Primary bounding box minimum.
    pub bounding_box_min: [f32; 3],
    /// Primary bounding box maximum.
    pub bounding_box_max: [f32; 3],
    /// Primary bounding radius.
    pub radius: f32,
    /// Secondary bounding box minimum.
    pub bounding_box2_min: [f32; 3],
    /// Secondary bounding box maximum.
    pub bounding_box2_max: [f32; 3],
    /// Secondary bounding radius.
    pub radius2: f32,
    /// Particle count byte.
    pub particle_count: u8,
    /// Unknown trailing byte 0.
    pub unknown_byte0: u8,
    /// Unknown trailing byte 1.
    pub unknown_byte1: u8,
    /// Unknown trailing byte 2.
    pub unknown_byte2: u8,
}

/// M3 mesh subchunk version metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct M3MeshVersion {
    /// Mesh data version (2, 3, or 4).
    pub version: u32,
    /// Unknown word.
    pub unknown: u32,
}

/// Generic typed buffer stream metadata.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3BufferStream {
    /// Four-character format code.
    pub format: String,
    /// Unknown property word.
    pub unknown: u32,
    /// Raw payload bytes.
    pub data: Vec<u8>,
}

impl M3BufferStream {
    /// Byte length of the payload.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }
}

/// M3 geoset descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct M3Geoset {
    /// Unknown geoset value.
    pub unknown0: u32,
    /// Name start in the `VSTR` string table.
    pub name_char_start: u32,
    /// Name length in the `VSTR` string table.
    pub name_char_count: u32,
    /// First global index.
    pub index_start: u32,
    /// Number of indices.
    pub index_count: u32,
    /// First global vertex.
    pub vertex_start: u32,
    /// Number of vertices.
    pub vertex_count: u32,
    /// Unknown value 1.
    pub unknown1: u32,
    /// Unknown value 2.
    pub unknown2: u32,
    /// Version-4 extra fields.
    pub v4_unknown: [u32; 10],
}

/// One LOD level descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct M3LodLevel {
    /// Vertex count for this LOD.
    pub vertex_count: u32,
    /// Index count for this LOD.
    pub index_count: u32,
}

/// One mesh render batch mapping a geoset to a material/instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct M3RenderBatch {
    /// Unknown word 0.
    pub unknown0: u16,
    /// Unknown word 1.
    pub unknown1: u16,
    /// Geoset index.
    pub geoset_index: u16,
    /// Material/instance index.
    pub material_index: u16,
}

/// Parsed M3 mesh (`MES3` payload).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Mesh {
    /// Mesh version.
    pub mesh_version: M3MeshVersion,
    /// Vertex positions.
    pub vertices: Vec<[f32; 3]>,
    /// Vertex normals.
    pub normals: Vec<[f32; 3]>,
    /// Primary UVs.
    pub uv0: Vec<[f32; 2]>,
    /// Secondary UVs.
    pub uv1: Vec<[f32; 2]>,
    /// Additional UV sets 2..5.
    pub uv2: Vec<[f32; 2]>,
    /// Additional UV set 3.
    pub uv3: Vec<[f32; 2]>,
    /// Additional UV set 4.
    pub uv4: Vec<[f32; 2]>,
    /// Additional UV set 5.
    pub uv5: Vec<[f32; 2]>,
    /// Tangent vectors (`VTAN`).
    pub tangents: Vec<[f32; 4]>,
    /// Indices.
    pub indices: Vec<u16>,
    /// Geoset descriptors.
    pub geosets: Vec<M3Geoset>,
    /// LOD level descriptors.
    pub lods: Vec<M3LodLevel>,
    /// LOD count field (`lods` contains `lod_count + 1` entries).
    pub lod_count: u32,
    /// Geoset count per LOD.
    pub geoset_count: u32,
    /// Render batches.
    pub batches: Vec<M3RenderBatch>,
    /// String table bytes decoded as UTF-8 with NULs removed.
    pub names: String,
    /// `VSTR` property A.
    pub names_property_a: u32,
    /// `VSTR` property B.
    pub names_property_b: u32,
    /// Bone weight streams (`VWTS`).
    pub bone_weights: Option<M3BoneWeights>,
    /// Inverse bind pose buffer (`VIBP`).
    pub inverse_bind_poses: Option<M3BufferStream>,
    /// Vertex color stream 0 (`VCL0`).
    pub colors0: Vec<[u8; 4]>,
    /// Vertex color stream 1 (`VCL1`).
    pub colors1: Vec<[u8; 4]>,
    /// Raw color streams when the format is not `4U8`.
    pub raw_color0: Option<M3BufferStream>,
    /// Raw color stream 1 when the format is not `4U8`.
    pub raw_color1: Option<M3BufferStream>,
    /// Typed buffer format metadata for occupied streams.
    pub streams: Vec<(String, M3BufferStream)>,
    /// Unknown nested chunks with payloads.
    pub unknown_chunks: Vec<M3RawChunk>,
}

/// M3 bone weight stream formats and payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3BoneWeights {
    /// Indices format code.
    pub indices_format: String,
    /// Weights format code.
    pub weights_format: String,
    /// Unknown property word.
    pub unknown: u32,
    /// Raw payload bytes.
    pub data: Vec<u8>,
}

impl M3Mesh {
    /// Return the name for a geoset, if present.
    #[must_use]
    pub fn geoset_name(&self, index: usize) -> Option<&str> {
        let geoset = self.geosets.get(index)?;
        let start = usize::try_from(geoset.name_char_start).ok()?;
        let count = usize::try_from(geoset.name_char_count).ok()?;
        self.names.get(start..start.saturating_add(count))
    }

    /// Validate vertex/index/geoset/batch ranges.
    ///
    /// # Errors
    ///
    /// Returns an error if a buffer length or reference is inconsistent.
    pub fn validate(&self) -> Result<(), M3Error> {
        if self.mesh_version.version != 0 && !(2..=4).contains(&self.mesh_version.version) {
            return Err(M3Error::UnsupportedVersion {
                version: self.mesh_version.version,
                kind: "MES3 M3VR".to_string(),
            });
        }
        for (index, geoset) in self.geosets.iter().enumerate() {
            let index_end = geoset
                .index_start
                .checked_add(geoset.index_count)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index,
                    kind: "geoset index range".to_string(),
                    count: self.indices.len(),
                })?;
            if usize::try_from(index_end).unwrap_or(usize::MAX) > self.indices.len() {
                return Err(M3Error::InvalidIndex {
                    index: usize::try_from(index_end).unwrap_or(usize::MAX),
                    kind: format!("geoset {index} index"),
                    count: self.indices.len(),
                });
            }
            let vertex_end = geoset
                .vertex_start
                .checked_add(geoset.vertex_count)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index,
                    kind: "geoset vertex range".to_string(),
                    count: self.vertices.len(),
                })?;
            if usize::try_from(vertex_end).unwrap_or(usize::MAX) > self.vertices.len() {
                return Err(M3Error::InvalidIndex {
                    index: usize::try_from(vertex_end).unwrap_or(usize::MAX),
                    kind: format!("geoset {index} vertex"),
                    count: self.vertices.len(),
                });
            }
            let start = usize::try_from(geoset.name_char_start).unwrap_or(usize::MAX);
            let count = usize::try_from(geoset.name_char_count).unwrap_or(usize::MAX);
            if start.saturating_add(count) > self.names.len() {
                return Err(M3Error::InvalidIndex {
                    index: start.saturating_add(count),
                    kind: format!("geoset {index} name"),
                    count: self.names.len(),
                });
            }
        }
        for (index, batch) in self.batches.iter().enumerate() {
            let geoset = usize::from(batch.geoset_index);
            if geoset >= self.geosets.len() {
                return Err(M3Error::InvalidIndex {
                    index: geoset,
                    kind: format!("batch {index} geoset"),
                    count: self.geosets.len(),
                });
            }
        }
        for (index, &value) in self.indices.iter().enumerate() {
            if usize::from(value) >= self.vertices.len() {
                return Err(M3Error::InvalidIndex {
                    index: usize::from(value),
                    kind: format!("index {index} vertex"),
                    count: self.vertices.len(),
                });
            }
        }
        let lod_vertex_total = self.lods.first().map_or(0, |lod| {
            usize::try_from(lod.vertex_count).unwrap_or(usize::MAX)
        });
        if lod_vertex_total > self.vertices.len() {
            return Err(M3Error::InvalidIndex {
                index: lod_vertex_total,
                kind: "LOD0 vertex".to_string(),
                count: self.vertices.len(),
            });
        }
        let lod_index_total = self.lods.first().map_or(0, |lod| {
            usize::try_from(lod.index_count).unwrap_or(usize::MAX)
        });
        if lod_index_total > self.indices.len() {
            return Err(M3Error::InvalidIndex {
                index: lod_index_total,
                kind: "LOD0 index".to_string(),
                count: self.indices.len(),
            });
        }
        Ok(())
    }
}

/// Uniform value stored in an M3SI material instance.
#[derive(Debug, Clone, PartialEq)]
pub enum M3UniformValue {
    /// Integer scalar.
    Int(i32),
    /// Float scalar.
    Float(f32),
    /// Float vector.
    Vector(Vec<f32>),
}

/// Shader/material data attached to an M3SI instance.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3ShaderData {
    /// Uniform count.
    pub uniform_count: usize,
    /// Uniform data byte size.
    pub uniform_data_size: usize,
    /// Uniform hashes.
    pub uniform_hashes: Vec<u64>,
    /// Uniform type codes.
    pub uniform_types: Vec<u16>,
    /// Uniform locations.
    pub uniform_locations: Vec<i32>,
    /// Uniform values.
    pub uniform_data: Vec<M3UniformValue>,
    /// Sampler hashes.
    pub sampler_hashes: Vec<u64>,
    /// Sampler texture file data IDs.
    pub sampler_texture_file_ids: Vec<u32>,
    /// Unknown data hashes.
    pub unknown_hashes: Vec<u64>,
    /// Unknown data records.
    pub unknown_data: Vec<(u8, u8, u16)>,
    /// Version-4 trailing words.
    pub v4_unknown: [i32; 2],
}

/// One M3SI material instance.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Instance {
    /// Texture/model file data ID.
    pub file_data_id: u32,
    /// 16-byte GUID.
    pub guid: [u8; 16],
    /// Unknown word 0.
    pub unknown0: u32,
    /// Blend mode code.
    pub blend_mode: u32,
    /// Unknown word 2.
    pub unknown2: u32,
    /// Unknown word 3.
    pub unknown3: u32,
    /// Unknown word 4.
    pub unknown4: u32,
    /// Shader/material data.
    pub shader_data: M3ShaderData,
}

/// M3SI material/instance collection.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Instances {
    /// Header property A.
    pub property_a: u32,
    /// Header property B.
    pub property_b: u32,
    /// Payload magic (`m3IS`).
    pub magic: String,
    /// Version (2 or 4).
    pub version: u32,
    /// Total size field converted to bytes.
    pub total_size: u32,
    /// Unknown header word.
    pub unknown1: u32,
    /// Instance offset header word.
    pub instance_offset_words: u32,
    /// Instances.
    pub instances: Vec<M3Instance>,
}

/// M3 collision geometry (`M3CL`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Collision {
    /// Header property A.
    pub property_a: u32,
    /// Header property B.
    pub property_b: u32,
    /// Collision vertices.
    pub vertices: Vec<[f32; 3]>,
    /// Collision normals.
    pub normals: Vec<[f32; 3]>,
    /// Collision indices.
    pub indices: Vec<u16>,
    /// Unknown nested chunks.
    pub unknown_chunks: Vec<M3RawChunk>,
}

/// `M3ST` string table payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3StringTable {
    /// Chunk property A.
    pub property_a: u32,
    /// Chunk property B.
    pub property_b: u32,
    /// Raw NUL-delimited string bytes.
    pub bytes: Vec<u8>,
}

impl M3StringTable {
    /// Decode the NUL-delimited string entries in order.
    #[must_use]
    pub fn strings(&self) -> Vec<String> {
        self.bytes
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .map(|entry| String::from_utf8_lossy(entry).into_owned())
            .collect()
    }
}

/// `M3VS` vertex shader payload. The pinned parser requires version 1.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3VertexShader {
    /// Chunk property A (version; pinned parser accepts only 1).
    pub version: u32,
    /// Chunk property B.
    pub property_b: u32,
    /// Raw shader payload bytes.
    pub payload: Vec<u8>,
}

/// One 8-byte-header `M3PT` nested subchunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M3ParticleSubchunk {
    /// Raw on-disk tag value (see `M3_PT_*` constants).
    pub tag: u32,
    /// Raw payload bytes after the 8-byte tag/size header.
    pub payload: Vec<u8>,
}

/// One `M3PT` particle template chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3ParticleTemplate {
    /// Chunk property A.
    pub property_a: u32,
    /// Chunk property B.
    pub property_b: u32,
    /// Nested subchunks in file order.
    pub subchunks: Vec<M3ParticleSubchunk>,
}

/// One `M3PT` nested slot with its pinned runtime pointer offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M3ParticleTemplateSlot<'a> {
    /// Raw four-character nested tag.
    pub tag: u32,
    /// Decoded tag name.
    pub name: String,
    /// Runtime record pointer offset (`+0x00..+0x30`), when pinned.
    pub runtime_offset: Option<u32>,
    /// Raw nested payload bytes.
    pub payload: &'a [u8],
}

/// Pinned runtime pointer offset for an `M3PT` nested subchunk tag.
#[must_use]
pub fn particle_template_slot_offset(tag: u32) -> Option<u32> {
    match tag {
        M3_PT_TD3P => Some(0x00),
        M3_PT_ILAM => Some(0x08),
        M3_PT_SLAM => Some(0x10),
        M3_PT_NIAM => Some(0x18),
        M3_PT_RDHS => Some(0x20),
        M3_PT_SIME => Some(0x28),
        M3_PT_SRUB => Some(0x30),
        _ => None,
    }
}

impl M3ParticleTemplate {
    /// Return the first nested subchunk payload for `tag`.
    #[must_use]
    pub fn payload(&self, tag: u32) -> Option<&[u8]> {
        self.subchunks
            .iter()
            .find(|subchunk| subchunk.tag == tag)
            .map(|subchunk| subchunk.payload.as_slice())
    }

    /// Tags of the nested subchunks in file order.
    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        self.subchunks
            .iter()
            .map(|subchunk| tag_string(subchunk.tag))
            .collect()
    }

    /// Nested slots with pinned runtime pointer offsets in file order.
    #[must_use]
    pub fn slots(&self) -> Vec<M3ParticleTemplateSlot<'_>> {
        self.subchunks
            .iter()
            .map(|subchunk| M3ParticleTemplateSlot {
                tag: subchunk.tag,
                name: tag_string(subchunk.tag),
                runtime_offset: particle_template_slot_offset(subchunk.tag),
                payload: subchunk.payload.as_slice(),
            })
            .collect()
    }
}

/// `M3EP` extra property payload preserved as typed raw bytes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3ExtraProperties {
    /// Chunk property A.
    pub property_a: u32,
    /// Chunk property B.
    pub property_b: u32,
    /// Raw payload bytes.
    pub payload: Vec<u8>,
}

/// Parsed M3 file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3File {
    /// Model header.
    pub header: Option<M3Header>,
    /// Mesh geometry.
    pub mesh: Option<M3Mesh>,
    /// Material instances.
    pub instances: Option<M3Instances>,
    /// Collision mesh.
    pub collision: Option<M3Collision>,
    /// 4x4 transform matrix.
    pub transform: Option<[[f32; 4]; 4]>,
    /// `M3ST` string table.
    pub string_table: Option<M3StringTable>,
    /// `M3VS` vertex shader payload.
    pub vertex_shader: Option<M3VertexShader>,
    /// `M3PT` particle templates in chunk order.
    pub particle_templates: Vec<M3ParticleTemplate>,
    /// `M3EP` extra properties.
    pub extra_properties: Option<M3ExtraProperties>,
    /// `M3AN` binary Anim3 graph chunk (synthetic/editor extension).
    pub animation: Option<M3Anim3Chunk>,
    /// Unknown outer chunks.
    pub unknown_chunks: Vec<M3RawChunk>,
}

fn parse_f32_vec<const N: usize>(
    field: &str,
    format: u32,
    payload: &[u8],
) -> Result<Vec<[f32; N]>, M3Error> {
    let format_str = tag_string(format);
    let expected_code = match N {
        1 => "1F32",
        2 => "2F32",
        3 => "3F32",
        4 => "4F32",
        _ => {
            return Err(M3Error::UnsupportedFormat {
                format: format_str,
                field: field.to_string(),
            });
        }
    };
    if format_str != expected_code {
        return Err(M3Error::UnsupportedFormat {
            format: format_str,
            field: field.to_string(),
        });
    }
    let stride = N * 4;
    if !payload.len().is_multiple_of(stride) {
        return Err(M3Error::InvalidBufferLength {
            field: field.to_string(),
            format: format_str,
            len: payload.len(),
        });
    }
    let count = payload.len() / stride;
    let mut out = Vec::with_capacity(count);
    let mut cursor = Cursor::new(payload);
    for _ in 0..count {
        let mut value = [0.0_f32; N];
        for item in &mut value {
            *item = cursor.read_f32()?;
        }
        out.push(value);
    }
    Ok(out)
}

fn parse_u16_vec(field: &str, format: u32, payload: &[u8]) -> Result<Vec<u16>, M3Error> {
    let format_str = tag_string(format);
    if format != FORMAT_1U16 {
        return Err(M3Error::UnsupportedFormat {
            format: format_str,
            field: field.to_string(),
        });
    }
    if !payload.len().is_multiple_of(2) {
        return Err(M3Error::InvalidBufferLength {
            field: field.to_string(),
            format: format_str,
            len: payload.len(),
        });
    }
    let mut out = Vec::with_capacity(payload.len() / 2);
    let mut cursor = Cursor::new(payload);
    while cursor.remaining() >= 2 {
        out.push(cursor.read_u16()?);
    }
    Ok(out)
}

fn parse_u8_vec4(field: &str, format: u32, payload: &[u8]) -> Result<Vec<[u8; 4]>, M3Error> {
    let format_str = tag_string(format);
    if format != FORMAT_4U8N && format != FORMAT_4U8 {
        return Err(M3Error::UnsupportedFormat {
            format: format_str,
            field: field.to_string(),
        });
    }
    if !payload.len().is_multiple_of(4) {
        return Err(M3Error::InvalidBufferLength {
            field: field.to_string(),
            format: format_str,
            len: payload.len(),
        });
    }
    Ok(payload.as_chunks::<4>().0.to_vec())
}

fn parse_header(header: M3ChunkHeader, payload: &[u8]) -> Result<M3Header, M3Error> {
    let mut cursor = Cursor::new(payload);
    Ok(M3Header {
        version: header.property_a,
        property_b: header.property_b,
        unknown0: cursor.read_u32()?,
        unknown1_a: cursor.read_u16()?,
        unknown1_b: cursor.read_u16()?,
        unknown2: cursor.read_u32()?,
        unknown3: cursor.read_u32()?,
        unknown4: cursor.read_u32()?,
        unknown5: cursor.read_u32()?,
        flags: cursor.read_i32()?,
        bounding_box_min: [cursor.read_f32()?, cursor.read_f32()?, cursor.read_f32()?],
        bounding_box_max: [cursor.read_f32()?, cursor.read_f32()?, cursor.read_f32()?],
        radius: cursor.read_f32()?,
        bounding_box2_min: [cursor.read_f32()?, cursor.read_f32()?, cursor.read_f32()?],
        bounding_box2_max: [cursor.read_f32()?, cursor.read_f32()?, cursor.read_f32()?],
        radius2: cursor.read_f32()?,
        particle_count: cursor.read_u8()?,
        unknown_byte0: cursor.read_u8()?,
        unknown_byte1: cursor.read_u8()?,
        unknown_byte2: cursor.read_u8()?,
    })
}

fn parse_mesh(payload: &[u8]) -> Result<M3Mesh, M3Error> {
    let mut mesh = M3Mesh::default();
    let mut cursor = Cursor::new(payload);
    while cursor.remaining() > 0 {
        if cursor.remaining() < 16 {
            return Err(M3Error::Truncated {
                offset: cursor.pos,
                needed: 16,
                available: cursor.remaining(),
            });
        }
        let chunk_offset = cursor.pos;
        let tag = cursor.read_u32()?;
        let size = cursor.read_u32()? as usize;
        let property_a = cursor.read_u32()?;
        let property_b = cursor.read_u32()?;
        let end = chunk_offset
            .checked_add(16)
            .and_then(|value| value.checked_add(size))
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset: chunk_offset,
            })?;
        if end > payload.len() {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset: chunk_offset,
            });
        }
        let data =
            payload
                .get(chunk_offset + 16..end)
                .ok_or_else(|| M3Error::InvalidChunkSize {
                    tag: tag_string(tag),
                    size,
                    offset: chunk_offset,
                })?;
        let stream = |format: u32, unknown: u32, bytes: &[u8]| M3BufferStream {
            format: tag_string(format),
            unknown,
            data: bytes.to_vec(),
        };
        match tag {
            M3_MESH_VERSION => {
                if !(2..=4).contains(&property_a) {
                    return Err(M3Error::UnsupportedVersion {
                        version: property_a,
                        kind: "MES3 M3VR".to_string(),
                    });
                }
                mesh.mesh_version = M3MeshVersion {
                    version: property_a,
                    unknown: property_b,
                };
            }
            M3_MESH_POSITIONS => {
                mesh.vertices = parse_f32_vec("VPOS", property_a, data)?;
                mesh.streams
                    .push(("VPOS".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_NORMALS => {
                mesh.normals = parse_f32_vec("VNML", property_a, data)?;
                mesh.streams
                    .push(("VNML".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV0 => {
                mesh.uv0 = parse_f32_vec("VUV0", property_a, data)?;
                mesh.streams
                    .push(("VUV0".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV1 => {
                mesh.uv1 = parse_f32_vec("VUV1", property_a, data)?;
                mesh.streams
                    .push(("VUV1".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV2 => {
                mesh.uv2 = parse_f32_vec("VUV2", property_a, data)?;
                mesh.streams
                    .push(("VUV2".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV3 => {
                mesh.uv3 = parse_f32_vec("VUV3", property_a, data)?;
                mesh.streams
                    .push(("VUV3".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV4 => {
                mesh.uv4 = parse_f32_vec("VUV4", property_a, data)?;
                mesh.streams
                    .push(("VUV4".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_UV5 => {
                mesh.uv5 = parse_f32_vec("VUV5", property_a, data)?;
                mesh.streams
                    .push(("VUV5".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_TANGENTS => {
                mesh.tangents = parse_f32_vec("VTAN", property_a, data)?;
                mesh.streams
                    .push(("VTAN".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_INDICES => {
                mesh.indices = parse_u16_vec("VINX", property_a, data)?;
                mesh.streams
                    .push(("VINX".to_string(), stream(property_a, property_b, data)));
            }
            M3_MESH_GEOSETS => {
                let count = property_a as usize;
                let stride = if mesh.mesh_version.version == 4 {
                    19 * 4
                } else {
                    9 * 4
                };
                if data.len() != count.saturating_mul(stride) {
                    return Err(M3Error::InvalidBufferLength {
                        field: "VGEO".to_string(),
                        format: "geoset".to_string(),
                        len: data.len(),
                    });
                }
                let mut geoset_cursor = Cursor::new(data);
                let mut geosets = Vec::with_capacity(count);
                for _ in 0..count {
                    let mut geoset = M3Geoset {
                        unknown0: geoset_cursor.read_u32()?,
                        name_char_start: geoset_cursor.read_u32()?,
                        name_char_count: geoset_cursor.read_u32()?,
                        index_start: geoset_cursor.read_u32()?,
                        index_count: geoset_cursor.read_u32()?,
                        vertex_start: geoset_cursor.read_u32()?,
                        vertex_count: geoset_cursor.read_u32()?,
                        unknown1: geoset_cursor.read_u32()?,
                        unknown2: geoset_cursor.read_u32()?,
                        v4_unknown: [0; 10],
                    };
                    if mesh.mesh_version.version == 4 {
                        for item in &mut geoset.v4_unknown {
                            *item = geoset_cursor.read_u32()?;
                        }
                    }
                    geosets.push(geoset);
                }
                mesh.geosets = geosets;
            }
            M3_MESH_LODS => {
                mesh.lod_count = property_a;
                mesh.geoset_count = property_b;
                let count = usize::try_from(property_a)
                    .ok()
                    .and_then(|value| value.checked_add(1))
                    .ok_or_else(|| M3Error::InvalidBufferLength {
                        field: "LODS".to_string(),
                        format: "lod".to_string(),
                        len: data.len(),
                    })?;
                if data.len() != count.saturating_mul(8) {
                    return Err(M3Error::InvalidBufferLength {
                        field: "LODS".to_string(),
                        format: "lod".to_string(),
                        len: data.len(),
                    });
                }
                let mut lod_cursor = Cursor::new(data);
                let mut lods = Vec::with_capacity(count);
                for _ in 0..count {
                    lods.push(M3LodLevel {
                        vertex_count: lod_cursor.read_u32()?,
                        index_count: lod_cursor.read_u32()?,
                    });
                }
                mesh.lods = lods;
            }
            M3_MESH_BATCHES => {
                let count = property_a as usize;
                if data.len() != count.saturating_mul(8) {
                    return Err(M3Error::InvalidBufferLength {
                        field: "RBAT".to_string(),
                        format: "batch".to_string(),
                        len: data.len(),
                    });
                }
                let mut batch_cursor = Cursor::new(data);
                let mut batches = Vec::with_capacity(count);
                for _ in 0..count {
                    batches.push(M3RenderBatch {
                        unknown0: batch_cursor.read_u16()?,
                        unknown1: batch_cursor.read_u16()?,
                        geoset_index: batch_cursor.read_u16()?,
                        material_index: batch_cursor.read_u16()?,
                    });
                }
                mesh.batches = batches;
            }
            M3_MESH_NAMES => {
                mesh.names = String::from_utf8_lossy(data).replace('\0', "");
                mesh.names_property_a = property_a;
                mesh.names_property_b = property_b;
            }
            M3_MESH_BONE_WEIGHTS => {
                mesh.bone_weights = Some(M3BoneWeights {
                    indices_format: tag_string(property_a),
                    weights_format: tag_string(property_b),
                    unknown: 0,
                    data: data.to_vec(),
                });
            }
            M3_MESH_INVERSE_BIND => {
                mesh.inverse_bind_poses = Some(stream(property_a, property_b, data));
            }
            M3_MESH_COLOR0 => match parse_u8_vec4("VCL0", property_a, data) {
                Ok(colors) => mesh.colors0 = colors,
                Err(_) => {
                    mesh.raw_color0 = Some(stream(property_a, property_b, data));
                }
            },
            M3_MESH_COLOR1 => match parse_u8_vec4("VCL1", property_a, data) {
                Ok(colors) => mesh.colors1 = colors,
                Err(_) => {
                    mesh.raw_color1 = Some(stream(property_a, property_b, data));
                }
            },
            _ => {
                mesh.unknown_chunks.push(M3RawChunk {
                    header: M3ChunkHeader {
                        tag,
                        size,
                        property_a,
                        property_b,
                    },
                    payload: data.to_vec(),
                });
            }
        }
        cursor.pos = end;
    }
    mesh.validate()?;
    Ok(mesh)
}

fn read_words_offset(offset: i32, base_len: usize) -> Result<usize, M3Error> {
    if offset < 0 {
        return Err(M3Error::InvalidOffset {
            offset: i64::from(offset),
            len: base_len,
        });
    }
    usize::try_from(offset)
        .ok()
        .and_then(|value| value.checked_mul(4))
        .filter(|value| *value <= base_len)
        .ok_or_else(|| M3Error::InvalidOffset {
            offset: i64::from(offset),
            len: base_len,
        })
}

fn parse_instances(header: M3ChunkHeader, payload: &[u8]) -> Result<M3Instances, M3Error> {
    let mut cursor = Cursor::new(payload);
    let magic_bytes = cursor.read_bytes(4)?;
    let magic = String::from_utf8_lossy(magic_bytes)
        .trim_end_matches('\0')
        .to_string();
    if magic != "m3IS" && magic != "M3SI" {
        return Err(M3Error::InvalidString(format!(
            "unexpected M3SI magic '{magic}'"
        )));
    }
    let version = cursor.read_u32()?;
    if version != 2 && version != 4 {
        return Err(M3Error::UnsupportedVersion {
            version,
            kind: "M3SI".to_string(),
        });
    }
    let total_size =
        cursor
            .read_u32()?
            .checked_mul(4)
            .ok_or_else(|| M3Error::InvalidBufferLength {
                field: "M3SI total size".to_string(),
                format: "words".to_string(),
                len: payload.len(),
            })?;
    let unknown1 = cursor.read_u32()?;
    let instance_count = cursor.read_u32()? as usize;
    let instance_offset_words = cursor.read_u32()?;
    // Each fixed instance record is at least 56 bytes before shader arrays.
    let min_record = 60usize;
    if instance_count > payload.len() / min_record {
        return Err(M3Error::InvalidBufferLength {
            field: "M3SI instance count".to_string(),
            format: "instance".to_string(),
            len: payload.len(),
        });
    }
    let base_len = payload.len();
    let shader_header_words = if version == 4 { 14 } else { 12 };
    let mut instances = Vec::with_capacity(instance_count);
    for _ in 0..instance_count {
        let file_data_id = cursor.read_u32()?;
        let mut guid = [0u8; 16];
        guid.copy_from_slice(cursor.read_bytes(16)?);
        let unknown0 = cursor.read_u32()?;
        let blend_mode = cursor.read_u32()?;
        let unknown2 = cursor.read_u32()?;
        let unknown3 = cursor.read_u32()?;
        let unknown4 = cursor.read_u32()?;
        let shader_start = cursor.pos;
        let mut shader_words = [0_i32; 14];
        for item in shader_words.iter_mut().take(shader_header_words) {
            *item = cursor.read_i32()?;
        }
        let uniform_count =
            usize::try_from(shader_words[0]).map_err(|_| M3Error::InvalidBufferLength {
                field: "uniform count".to_string(),
                format: "i32".to_string(),
                len: base_len,
            })?;
        let uniform_data_size = shader_words[1];
        let uniform_hashes_offset = shader_words[2];
        let uniform_types_offset = shader_words[3];
        let uniform_locations_offset = shader_words[4];
        let uniform_data_offset = shader_words[5];
        let sampler_count =
            usize::try_from(shader_words[6]).map_err(|_| M3Error::InvalidBufferLength {
                field: "sampler count".to_string(),
                format: "i32".to_string(),
                len: base_len,
            })?;
        let sampler_hashes_offset = shader_words[7];
        let sampler_texture_offset = shader_words[8];
        let unknown_data_count =
            usize::try_from(shader_words[9]).map_err(|_| M3Error::InvalidBufferLength {
                field: "unknown data count".to_string(),
                format: "i32".to_string(),
                len: base_len,
            })?;
        let unknown_hashes_offset = shader_words[10];
        let unknown_data_offset = shader_words[11];
        let mut shader = M3ShaderData {
            uniform_count,
            uniform_data_size: usize::try_from(uniform_data_size).unwrap_or(0),
            v4_unknown: if version == 4 {
                [shader_words[12], shader_words[13]]
            } else {
                [0, 0]
            },
            ..M3ShaderData::default()
        };
        if uniform_count > 0 {
            let hashes_at = read_words_offset(uniform_hashes_offset, base_len)?;
            let types_at = read_words_offset(uniform_types_offset, base_len)?;
            let locations_at = read_words_offset(uniform_locations_offset, base_len)?;
            let data_at = read_words_offset(uniform_data_offset, base_len)?;
            let mut hash_cursor = Cursor::new(payload.get(hashes_at..).unwrap_or_default());
            for _ in 0..uniform_count {
                shader.uniform_hashes.push(hash_cursor.read_u64()?);
            }
            let mut type_cursor = Cursor::new(payload.get(types_at..).unwrap_or_default());
            for _ in 0..uniform_count {
                shader.uniform_types.push(type_cursor.read_u16()?);
            }
            let mut location_cursor = Cursor::new(payload.get(locations_at..).unwrap_or_default());
            for _ in 0..uniform_count {
                shader.uniform_locations.push(location_cursor.read_i32()?);
            }
            let mut data_cursor = Cursor::new(payload.get(data_at..).unwrap_or_default());
            let types = shader.uniform_types.clone();
            for &uniform_type in &types {
                let value = match uniform_type {
                    0 => M3UniformValue::Int(data_cursor.read_i32()?),
                    14 => M3UniformValue::Float(data_cursor.read_f32()?),
                    15 => M3UniformValue::Vector(vec![
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                    ]),
                    16 => M3UniformValue::Vector(vec![
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                    ]),
                    17 => M3UniformValue::Vector(vec![
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                        data_cursor.read_f32()?,
                    ]),
                    other => {
                        return Err(M3Error::UnsupportedFormat {
                            format: format!("uniform type {other}"),
                            field: "M3SI uniform".to_string(),
                        });
                    }
                };
                shader.uniform_data.push(value);
            }
        }
        if sampler_count > 0 {
            let hashes_at = read_words_offset(sampler_hashes_offset, base_len)?;
            let textures_at = read_words_offset(sampler_texture_offset, base_len)?;
            let mut hash_cursor = Cursor::new(payload.get(hashes_at..).unwrap_or_default());
            for _ in 0..sampler_count {
                shader.sampler_hashes.push(hash_cursor.read_u64()?);
            }
            let mut texture_cursor = Cursor::new(payload.get(textures_at..).unwrap_or_default());
            for _ in 0..sampler_count {
                shader
                    .sampler_texture_file_ids
                    .push(texture_cursor.read_u32()?);
            }
        }
        if unknown_data_count > 0 {
            let hashes_at = read_words_offset(unknown_hashes_offset, base_len)?;
            let data_at = read_words_offset(unknown_data_offset, base_len)?;
            let mut hash_cursor = Cursor::new(payload.get(hashes_at..).unwrap_or_default());
            for _ in 0..unknown_data_count {
                shader.unknown_hashes.push(hash_cursor.read_u64()?);
            }
            let mut data_cursor = Cursor::new(payload.get(data_at..).unwrap_or_default());
            for _ in 0..unknown_data_count {
                let first = data_cursor.read_u8()?;
                let second = data_cursor.read_u8()?;
                let third = data_cursor.read_u16()?;
                shader.unknown_data.push((first, second, third));
            }
        }
        if cursor.pos < shader_start {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(shader_start).unwrap_or(i64::MAX),
                len: base_len,
            });
        }
        instances.push(M3Instance {
            file_data_id,
            guid,
            unknown0,
            blend_mode,
            unknown2,
            unknown3,
            unknown4,
            shader_data: shader,
        });
    }
    if usize::try_from(total_size).unwrap_or(usize::MAX) > payload.len() + 3 {
        return Err(M3Error::InvalidBufferLength {
            field: "M3SI total size".to_string(),
            format: "bytes".to_string(),
            len: payload.len(),
        });
    }
    Ok(M3Instances {
        property_a: header.property_a,
        property_b: header.property_b,
        magic,
        version,
        total_size,
        unknown1,
        instance_offset_words,
        instances,
    })
}

fn parse_collision(header: M3ChunkHeader, payload: &[u8]) -> Result<M3Collision, M3Error> {
    let mut collision = M3Collision {
        property_a: header.property_a,
        property_b: header.property_b,
        ..M3Collision::default()
    };
    let mut cursor = Cursor::new(payload);
    while cursor.remaining() > 0 {
        if cursor.remaining() < 8 {
            return Err(M3Error::Truncated {
                offset: cursor.pos,
                needed: 8,
                available: cursor.remaining(),
            });
        }
        let chunk_offset = cursor.pos;
        let tag = cursor.read_u32()?;
        let size = cursor.read_u32()? as usize;
        let end = chunk_offset
            .checked_add(8)
            .and_then(|value| value.checked_add(size))
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset: chunk_offset,
            })?;
        if end > payload.len() {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset: chunk_offset,
            });
        }
        let data = payload
            .get(chunk_offset + 8..end)
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset: chunk_offset,
            })?;
        match tag {
            M3_COLLISION_POSITIONS => {
                collision.vertices = parse_f32_vec("CPOS", FORMAT_3F32, data)?;
            }
            M3_COLLISION_NORMALS => {
                collision.normals = parse_f32_vec("CNML", FORMAT_3F32, data)?;
            }
            M3_COLLISION_INDICES => {
                collision.indices = parse_u16_vec("CINX", FORMAT_1U16, data)?;
            }
            _ => collision.unknown_chunks.push(M3RawChunk {
                header: M3ChunkHeader {
                    tag,
                    size,
                    property_a: 0,
                    property_b: 0,
                },
                payload: data.to_vec(),
            }),
        }
        cursor.pos = end;
    }
    Ok(collision)
}

fn parse_particle_template(
    header: M3ChunkHeader,
    payload: &[u8],
) -> Result<M3ParticleTemplate, M3Error> {
    let mut template = M3ParticleTemplate {
        property_a: header.property_a,
        property_b: header.property_b,
        subchunks: Vec::new(),
    };
    let mut cursor = Cursor::new(payload);
    while cursor.remaining() > 0 {
        if cursor.remaining() < 8 {
            return Err(M3Error::Truncated {
                offset: cursor.pos,
                needed: 8,
                available: cursor.remaining(),
            });
        }
        let offset = cursor.pos;
        let tag = cursor.read_u32()?;
        let size = cursor.read_u32()? as usize;
        let end = offset
            .checked_add(8)
            .and_then(|value| value.checked_add(size))
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            })?;
        if end > payload.len() {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            });
        }
        let data = payload
            .get(offset + 8..end)
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            })?;
        template.subchunks.push(M3ParticleSubchunk {
            tag,
            payload: data.to_vec(),
        });
        cursor.pos = end;
    }
    Ok(template)
}

/// Parse an M3 container from bytes.
///
/// # Errors
///
/// Returns an error on malformed chunks, unsupported versions/formats, or
/// invalid geometry references.
pub fn parse_m3(data: &[u8]) -> Result<M3File, M3Error> {
    let mut file = M3File::default();
    let mut cursor = Cursor::new(data);
    while cursor.remaining() > 0 {
        if cursor.remaining() < 16 {
            return Err(M3Error::Truncated {
                offset: cursor.pos,
                needed: 16,
                available: cursor.remaining(),
            });
        }
        let offset = cursor.pos;
        let tag = cursor.read_u32()?;
        let size = cursor.read_u32()? as usize;
        let property_a = cursor.read_u32()?;
        let property_b = cursor.read_u32()?;
        if tag == 0 {
            return Err(M3Error::InvalidString(
                "M3 chunk tag 0 (likely encrypted)".to_string(),
            ));
        }
        let header = M3ChunkHeader {
            tag,
            size,
            property_a,
            property_b,
        };
        let payload_start = cursor.pos;
        let end = payload_start
            .checked_add(size)
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            })?;
        if end > data.len() {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            });
        }
        let payload = data
            .get(payload_start..end)
            .ok_or_else(|| M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size,
                offset,
            })?;
        match tag {
            M3_CHUNK_HEADER => {
                file.header = Some(parse_header(header, payload)?);
            }
            M3_CHUNK_MESH => {
                file.mesh = Some(parse_mesh(payload)?);
            }
            M3_CHUNK_INSTANCES => {
                file.instances = Some(parse_instances(header, payload)?);
            }
            M3_CHUNK_COLLISION => {
                file.collision = Some(parse_collision(header, payload)?);
            }
            M3_CHUNK_STRING_TABLE => {
                file.string_table = Some(M3StringTable {
                    property_a: header.property_a,
                    property_b: header.property_b,
                    bytes: payload.to_vec(),
                });
            }
            M3_CHUNK_VERTEX_SHADER => {
                if property_a != 1 {
                    return Err(M3Error::UnsupportedVersion {
                        version: property_a,
                        kind: "M3VS".to_string(),
                    });
                }
                file.vertex_shader = Some(M3VertexShader {
                    version: property_a,
                    property_b,
                    payload: payload.to_vec(),
                });
            }
            M3_CHUNK_PARTICLES => {
                file.particle_templates
                    .push(parse_particle_template(header, payload)?);
            }
            M3_CHUNK_EXTRA_PROPERTIES => {
                file.extra_properties = Some(M3ExtraProperties {
                    property_a,
                    property_b,
                    payload: payload.to_vec(),
                });
            }
            M3_CHUNK_ANIM3 => {
                file.animation = Some(parse_anim3_chunk(header, payload)?);
            }
            M3_CHUNK_TRANSFORM => {
                if payload.len() < 64 {
                    return Err(M3Error::InvalidBufferLength {
                        field: "M3XF".to_string(),
                        format: "4x4 matrix".to_string(),
                        len: payload.len(),
                    });
                }
                let mut matrix = [[0.0_f32; 4]; 4];
                let mut matrix_cursor = Cursor::new(payload);
                for row in &mut matrix {
                    for value in row {
                        *value = matrix_cursor.read_f32()?;
                    }
                }
                file.transform = Some(matrix);
            }
            _ => file.unknown_chunks.push(M3RawChunk {
                header,
                payload: payload.to_vec(),
            }),
        }
        cursor.pos = end;
    }
    if file.header.is_none() {
        return Err(M3Error::MissingChunk("M3DT".to_string()));
    }
    if file.mesh.is_none() {
        return Err(M3Error::MissingChunk("MES3".to_string()));
    }
    Ok(file)
}

fn push_chunk(out: &mut Vec<u8>, tag: u32, property_a: u32, property_b: u32, payload: &[u8]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&property_a.to_le_bytes());
    out.extend_from_slice(&property_b.to_le_bytes());
    out.extend_from_slice(payload);
}

fn push_f32_vec<const N: usize>(out: &mut Vec<u8>, values: &[[f32; N]]) {
    for value in values {
        for component in value {
            out.extend_from_slice(&component.to_le_bytes());
        }
    }
}

fn push_u16_vec(out: &mut Vec<u8>, values: &[u16]) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn push_u8_vec4(out: &mut Vec<u8>, values: &[[u8; 4]]) {
    for value in values {
        out.extend_from_slice(value);
    }
}

fn write_header(header: &M3Header, out: &mut Vec<u8>) {
    let mut payload = Vec::with_capacity(88);
    payload.extend_from_slice(&header.unknown0.to_le_bytes());
    payload.extend_from_slice(&header.unknown1_a.to_le_bytes());
    payload.extend_from_slice(&header.unknown1_b.to_le_bytes());
    for value in [
        header.unknown2,
        header.unknown3,
        header.unknown4,
        header.unknown5,
    ] {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    payload.extend_from_slice(&header.flags.to_le_bytes());
    push_f32_vec(&mut payload, &[header.bounding_box_min]);
    push_f32_vec(&mut payload, &[header.bounding_box_max]);
    payload.extend_from_slice(&header.radius.to_le_bytes());
    push_f32_vec(&mut payload, &[header.bounding_box2_min]);
    push_f32_vec(&mut payload, &[header.bounding_box2_max]);
    payload.extend_from_slice(&header.radius2.to_le_bytes());
    payload.extend_from_slice(&[
        header.particle_count,
        header.unknown_byte0,
        header.unknown_byte1,
        header.unknown_byte2,
    ]);
    push_chunk(
        out,
        M3_CHUNK_HEADER,
        header.version,
        header.property_b,
        &payload,
    );
}

fn write_mesh(mesh: &M3Mesh, out: &mut Vec<u8>) -> Result<(), M3Error> {
    mesh.validate()?;
    let mut payload = Vec::new();
    push_chunk(
        &mut payload,
        M3_MESH_VERSION,
        mesh.mesh_version.version,
        mesh.mesh_version.unknown,
        &[],
    );
    if !mesh.vertices.is_empty() {
        let mut data = Vec::new();
        push_f32_vec(&mut data, &mesh.vertices);
        push_chunk(&mut payload, M3_MESH_POSITIONS, FORMAT_3F32, 0, &data);
    }
    if !mesh.normals.is_empty() {
        let mut data = Vec::new();
        push_f32_vec(&mut data, &mesh.normals);
        push_chunk(&mut payload, M3_MESH_NORMALS, FORMAT_3F32, 0, &data);
    }
    for (tag, uvs) in [
        (M3_MESH_UV0, &mesh.uv0),
        (M3_MESH_UV1, &mesh.uv1),
        (M3_MESH_UV2, &mesh.uv2),
        (M3_MESH_UV3, &mesh.uv3),
        (M3_MESH_UV4, &mesh.uv4),
        (M3_MESH_UV5, &mesh.uv5),
    ] {
        if !uvs.is_empty() {
            let mut data = Vec::new();
            push_f32_vec(&mut data, uvs);
            push_chunk(&mut payload, tag, FORMAT_2F32, 0, &data);
        }
    }
    if !mesh.tangents.is_empty() {
        let mut data = Vec::new();
        push_f32_vec(&mut data, &mesh.tangents);
        push_chunk(&mut payload, M3_MESH_TANGENTS, FORMAT_4F32, 0, &data);
    }
    if !mesh.indices.is_empty() {
        let mut data = Vec::new();
        push_u16_vec(&mut data, &mesh.indices);
        push_chunk(&mut payload, M3_MESH_INDICES, FORMAT_1U16, 0, &data);
    }
    if !mesh.geosets.is_empty() {
        let mut data = Vec::new();
        let include_v4 = mesh.mesh_version.version == 4;
        for geoset in &mesh.geosets {
            for value in [
                geoset.unknown0,
                geoset.name_char_start,
                geoset.name_char_count,
                geoset.index_start,
                geoset.index_count,
                geoset.vertex_start,
                geoset.vertex_count,
                geoset.unknown1,
                geoset.unknown2,
            ] {
                data.extend_from_slice(&value.to_le_bytes());
            }
            if include_v4 {
                for value in geoset.v4_unknown {
                    data.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        push_chunk(
            &mut payload,
            M3_MESH_GEOSETS,
            u32::try_from(mesh.geosets.len()).unwrap_or(u32::MAX),
            0,
            &data,
        );
    }
    if !mesh.lods.is_empty() {
        let mut data = Vec::new();
        for lod in &mesh.lods {
            data.extend_from_slice(&lod.vertex_count.to_le_bytes());
            data.extend_from_slice(&lod.index_count.to_le_bytes());
        }
        let lod_count = mesh.lods.len().saturating_sub(1) as u32;
        push_chunk(
            &mut payload,
            M3_MESH_LODS,
            lod_count,
            mesh.geoset_count,
            &data,
        );
    }
    if !mesh.batches.is_empty() {
        let mut data = Vec::new();
        for batch in &mesh.batches {
            data.extend_from_slice(&batch.unknown0.to_le_bytes());
            data.extend_from_slice(&batch.unknown1.to_le_bytes());
            data.extend_from_slice(&batch.geoset_index.to_le_bytes());
            data.extend_from_slice(&batch.material_index.to_le_bytes());
        }
        push_chunk(
            &mut payload,
            M3_MESH_BATCHES,
            u32::try_from(mesh.batches.len()).unwrap_or(u32::MAX),
            0,
            &data,
        );
    }
    if !mesh.names.is_empty() {
        let mut data = mesh.names.as_bytes().to_vec();
        data.push(0);
        push_chunk(
            &mut payload,
            M3_MESH_NAMES,
            mesh.names_property_a,
            mesh.names_property_b,
            &data,
        );
    }
    if let Some(bone_weights) = &mesh.bone_weights {
        push_chunk(
            &mut payload,
            M3_MESH_BONE_WEIGHTS,
            parse_fourcc(&bone_weights.indices_format)?,
            parse_fourcc(&bone_weights.weights_format)?,
            &bone_weights.data,
        );
    }
    if let Some(stream) = &mesh.inverse_bind_poses {
        push_chunk(
            &mut payload,
            M3_MESH_INVERSE_BIND,
            parse_fourcc(&stream.format)?,
            stream.unknown,
            &stream.data,
        );
    }
    if !mesh.colors0.is_empty() || mesh.raw_color0.is_some() {
        let (format, unknown, data) = if let Some(raw) = &mesh.raw_color0 {
            (parse_fourcc(&raw.format)?, raw.unknown, raw.data.clone())
        } else {
            let mut data = Vec::new();
            push_u8_vec4(&mut data, &mesh.colors0);
            (FORMAT_4U8N, 0, data)
        };
        push_chunk(&mut payload, M3_MESH_COLOR0, format, unknown, &data);
    }
    if !mesh.colors1.is_empty() || mesh.raw_color1.is_some() {
        let (format, unknown, data) = if let Some(raw) = &mesh.raw_color1 {
            (parse_fourcc(&raw.format)?, raw.unknown, raw.data.clone())
        } else {
            let mut data = Vec::new();
            push_u8_vec4(&mut data, &mesh.colors1);
            (FORMAT_4U8N, 0, data)
        };
        push_chunk(&mut payload, M3_MESH_COLOR1, format, unknown, &data);
    }
    for chunk in &mesh.unknown_chunks {
        push_chunk(
            &mut payload,
            chunk.header.tag,
            chunk.header.property_a,
            chunk.header.property_b,
            &chunk.payload,
        );
    }
    push_chunk(out, M3_CHUNK_MESH, 0, 0, &payload);
    Ok(())
}

fn align_payload(payload: &mut Vec<u8>) {
    while payload.len() % 4 != 0 {
        payload.push(0);
    }
}

fn push_word_offset(payload: &mut Vec<u8>, block: &[u8]) -> i32 {
    align_payload(payload);
    let word = i32::try_from(payload.len() / 4).unwrap_or(i32::MAX);
    payload.extend_from_slice(block);
    word
}

fn write_instances(instances: &M3Instances, out: &mut Vec<u8>) -> Result<(), M3Error> {
    if instances.version != 2 && instances.version != 4 {
        return Err(M3Error::UnsupportedVersion {
            version: instances.version,
            kind: "M3SI".to_string(),
        });
    }
    let shader_header_words = if instances.version == 4 { 14 } else { 12 };
    let mut payload = Vec::new();
    payload.extend_from_slice(b"m3IS");
    payload.extend_from_slice(&instances.version.to_le_bytes());
    // Total size is filled after the payload is complete.
    let total_size_offset = payload.len();
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&instances.unknown1.to_le_bytes());
    payload.extend_from_slice(
        &u32::try_from(instances.instances.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    payload.extend_from_slice(&6u32.to_le_bytes());
    let mut shader_offset_positions = Vec::with_capacity(instances.instances.len());
    for instance in &instances.instances {
        payload.extend_from_slice(&instance.file_data_id.to_le_bytes());
        payload.extend_from_slice(&instance.guid);
        payload.extend_from_slice(&instance.unknown0.to_le_bytes());
        payload.extend_from_slice(&instance.blend_mode.to_le_bytes());
        payload.extend_from_slice(&instance.unknown2.to_le_bytes());
        payload.extend_from_slice(&instance.unknown3.to_le_bytes());
        payload.extend_from_slice(&instance.unknown4.to_le_bytes());
        let start = payload.len();
        shader_offset_positions.push(start);
        for _ in 0..shader_header_words {
            payload.extend_from_slice(&0i32.to_le_bytes());
        }
    }
    for (instance, header_start) in instances.instances.iter().zip(shader_offset_positions) {
        let shader = &instance.shader_data;
        let mut words = [0_i32; 14];
        words[0] = i32::try_from(shader.uniform_count).unwrap_or(0);
        words[1] = i32::try_from(shader.uniform_data_size).unwrap_or(0);
        words[6] = i32::try_from(shader.sampler_hashes.len()).unwrap_or(0);
        words[9] = i32::try_from(shader.unknown_hashes.len()).unwrap_or(0);
        if !shader.uniform_hashes.is_empty() {
            let mut block = Vec::new();
            for &hash in &shader.uniform_hashes {
                block.extend_from_slice(&hash.to_le_bytes());
            }
            words[2] = push_word_offset(&mut payload, &block);
        }
        if !shader.uniform_types.is_empty() {
            let mut block = Vec::new();
            for &kind in &shader.uniform_types {
                block.extend_from_slice(&kind.to_le_bytes());
            }
            words[3] = push_word_offset(&mut payload, &block);
        }
        if !shader.uniform_locations.is_empty() {
            let mut block = Vec::new();
            for &location in &shader.uniform_locations {
                block.extend_from_slice(&location.to_le_bytes());
            }
            words[4] = push_word_offset(&mut payload, &block);
        }
        if !shader.uniform_data.is_empty() {
            let mut block = Vec::new();
            for value in &shader.uniform_data {
                match value {
                    M3UniformValue::Int(value) => {
                        block.extend_from_slice(&value.to_le_bytes());
                    }
                    M3UniformValue::Float(value) => {
                        block.extend_from_slice(&value.to_le_bytes());
                    }
                    M3UniformValue::Vector(values) => {
                        for component in values {
                            block.extend_from_slice(&component.to_le_bytes());
                        }
                    }
                }
            }
            words[5] = push_word_offset(&mut payload, &block);
        }
        if !shader.sampler_hashes.is_empty() {
            let mut block = Vec::new();
            for &hash in &shader.sampler_hashes {
                block.extend_from_slice(&hash.to_le_bytes());
            }
            words[7] = push_word_offset(&mut payload, &block);
        }
        if !shader.sampler_texture_file_ids.is_empty() {
            let mut block = Vec::new();
            for &id in &shader.sampler_texture_file_ids {
                block.extend_from_slice(&id.to_le_bytes());
            }
            words[8] = push_word_offset(&mut payload, &block);
        }
        if !shader.unknown_hashes.is_empty() {
            let mut block = Vec::new();
            for &hash in &shader.unknown_hashes {
                block.extend_from_slice(&hash.to_le_bytes());
            }
            words[10] = push_word_offset(&mut payload, &block);
        }
        if !shader.unknown_data.is_empty() {
            let mut block = Vec::new();
            for &(first, second, third) in &shader.unknown_data {
                block.push(first);
                block.push(second);
                block.extend_from_slice(&third.to_le_bytes());
            }
            words[11] = push_word_offset(&mut payload, &block);
        }
        if instances.version == 4 {
            words[12] = shader.v4_unknown[0];
            words[13] = shader.v4_unknown[1];
        }
        for (index, word) in words.iter().take(shader_header_words).enumerate() {
            let at = header_start + index * 4;
            payload[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
    align_payload(&mut payload);
    let total_words = u32::try_from(payload.len() / 4).unwrap_or(u32::MAX);
    payload[total_size_offset..total_size_offset + 4].copy_from_slice(&total_words.to_le_bytes());
    push_chunk(
        out,
        M3_CHUNK_INSTANCES,
        instances.property_a,
        instances.property_b,
        &payload,
    );
    Ok(())
}

fn push_subchunk8(out: &mut Vec<u8>, tag: u32, payload: &[u8]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(payload.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(payload);
}

fn write_collision(collision: &M3Collision, out: &mut Vec<u8>) {
    let mut payload = Vec::new();
    if !collision.vertices.is_empty() {
        let mut data = Vec::new();
        push_f32_vec(&mut data, &collision.vertices);
        push_subchunk8(&mut payload, M3_COLLISION_POSITIONS, &data);
    }
    if !collision.normals.is_empty() {
        let mut data = Vec::new();
        push_f32_vec(&mut data, &collision.normals);
        push_subchunk8(&mut payload, M3_COLLISION_NORMALS, &data);
    }
    if !collision.indices.is_empty() {
        let mut data = Vec::new();
        push_u16_vec(&mut data, &collision.indices);
        push_subchunk8(&mut payload, M3_COLLISION_INDICES, &data);
    }
    for chunk in &collision.unknown_chunks {
        push_subchunk8(&mut payload, chunk.header.tag, &chunk.payload);
    }
    push_chunk(
        out,
        M3_CHUNK_COLLISION,
        collision.property_a,
        collision.property_b,
        &payload,
    );
}

/// Serialize a typed M3 file into chunk-stream bytes.
///
/// # Errors
///
/// Returns an error when a required chunk is missing, geometry references are
/// invalid, or a stored format code is not four ASCII characters.
pub fn write_m3(file: &M3File) -> Result<Vec<u8>, M3Error> {
    let header = file
        .header
        .as_ref()
        .ok_or_else(|| M3Error::MissingChunk("M3DT".to_string()))?;
    let mesh = file
        .mesh
        .as_ref()
        .ok_or_else(|| M3Error::MissingChunk("MES3".to_string()))?;
    let mut out = Vec::new();
    write_header(header, &mut out);
    write_mesh(mesh, &mut out)?;
    if let Some(instances) = &file.instances {
        write_instances(instances, &mut out)?;
    }
    if let Some(collision) = &file.collision {
        write_collision(collision, &mut out);
    }
    if let Some(matrix) = &file.transform {
        let mut payload = Vec::with_capacity(64);
        push_f32_vec(&mut payload, matrix);
        push_chunk(&mut out, M3_CHUNK_TRANSFORM, 0, 0, &payload);
    }
    if let Some(table) = &file.string_table {
        push_chunk(
            &mut out,
            M3_CHUNK_STRING_TABLE,
            table.property_a,
            table.property_b,
            &table.bytes,
        );
    }
    if let Some(shader) = &file.vertex_shader {
        if shader.version != 1 {
            return Err(M3Error::UnsupportedVersion {
                version: shader.version,
                kind: "M3VS".to_string(),
            });
        }
        push_chunk(
            &mut out,
            M3_CHUNK_VERTEX_SHADER,
            shader.version,
            shader.property_b,
            &shader.payload,
        );
    }
    for template in &file.particle_templates {
        let mut payload = Vec::new();
        for subchunk in &template.subchunks {
            payload.extend_from_slice(&subchunk.tag.to_le_bytes());
            payload.extend_from_slice(
                &u32::try_from(subchunk.payload.len())
                    .unwrap_or(u32::MAX)
                    .to_le_bytes(),
            );
            payload.extend_from_slice(&subchunk.payload);
        }
        push_chunk(
            &mut out,
            M3_CHUNK_PARTICLES,
            template.property_a,
            template.property_b,
            &payload,
        );
    }
    if let Some(extra) = &file.extra_properties {
        push_chunk(
            &mut out,
            M3_CHUNK_EXTRA_PROPERTIES,
            extra.property_a,
            extra.property_b,
            &extra.payload,
        );
    }
    if let Some(animation) = &file.animation {
        let payload = write_anim3_payload(animation)?;
        push_chunk(
            &mut out,
            M3_CHUNK_ANIM3,
            animation.property_a,
            animation.property_b,
            &payload,
        );
    }
    for chunk in &file.unknown_chunks {
        push_chunk(
            &mut out,
            chunk.header.tag,
            chunk.header.property_a,
            chunk.header.property_b,
            &chunk.payload,
        );
    }
    Ok(out)
}

impl fmt::Display for M3File {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let vertices = self.mesh.as_ref().map_or(0, |mesh| mesh.vertices.len());
        let indices = self.mesh.as_ref().map_or(0, |mesh| mesh.indices.len());
        write!(f, "M3File(vertices={vertices}, indices={indices})")
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::similar_names,
    clippy::trivially_copy_pass_by_ref
)]
mod tests {
    use super::*;

    fn chunk(tag: &[u8; 4], property_a: u32, property_b: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(tag);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&property_a.to_le_bytes());
        out.extend_from_slice(&property_b.to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn f32s(values: &[f32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect()
    }

    fn format_code(code: &[u8; 4]) -> u32 {
        u32::from_le_bytes(*code)
    }

    #[test]
    fn parses_minimal_mesh_and_instances() {
        let mut header_payload = Vec::new();
        header_payload.extend_from_slice(&[0u8; 88]);
        let mut mesh_payload = Vec::new();
        mesh_payload.extend_from_slice(&chunk(b"M3VR", 3, 0, &[]));
        let positions = f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        mesh_payload.extend_from_slice(&chunk(b"VPOS", format_code(b"3F32"), 0, &positions));
        let indices = [0u16, 1, 2]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect::<Vec<_>>();
        mesh_payload.extend_from_slice(&chunk(b"VINX", format_code(b"1U16"), 0, &indices));
        let mut geoset = Vec::new();
        for value in [0u32, 0, 4, 0, 3, 0, 3, 0, 0] {
            geoset.extend_from_slice(&value.to_le_bytes());
        }
        mesh_payload.extend_from_slice(&chunk(b"VGEO", 1, 0, &geoset));
        mesh_payload.extend_from_slice(&chunk(b"LODS", 0, 1, &[3, 0, 0, 0, 3, 0, 0, 0]));
        mesh_payload.extend_from_slice(&chunk(b"RBAT", 1, 0, &[0, 0, 0, 0, 0, 0, 0, 0]));
        mesh_payload.extend_from_slice(&chunk(b"VSTR", 0, 0, b"body\0"));

        let mut instance_payload = Vec::new();
        instance_payload.extend_from_slice(b"m3IS");
        instance_payload.extend_from_slice(&4u32.to_le_bytes());
        instance_payload.extend_from_slice(&0u32.to_le_bytes());
        instance_payload.extend_from_slice(&0u32.to_le_bytes());
        instance_payload.extend_from_slice(&1u32.to_le_bytes());
        instance_payload.extend_from_slice(&6u32.to_le_bytes());
        instance_payload.extend_from_slice(&11u32.to_le_bytes());
        instance_payload.extend_from_slice(&[0u8; 16]);
        instance_payload.extend_from_slice(&[0u8; 20]);
        let sampler_offset_bytes = instance_payload.len() + 14 * 4;
        let sampler_hashes_word = i32::try_from(sampler_offset_bytes / 4).expect("word");
        let sampler_textures_word = i32::try_from((sampler_offset_bytes + 16) / 4).expect("word");
        for value in [
            0_i32,
            0,
            0,
            0,
            0,
            0,
            1,
            sampler_hashes_word,
            sampler_textures_word,
            0,
            0,
            0,
            0,
            0,
        ] {
            instance_payload.extend_from_slice(&value.to_le_bytes());
        }
        instance_payload.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
        instance_payload.extend_from_slice(&0x99aa_bbcc_ddee_ff00u64.to_le_bytes());
        instance_payload.extend_from_slice(&12345u32.to_le_bytes());
        let total_words = u32::try_from(instance_payload.len().div_ceil(4)).expect("words");
        instance_payload[8..12].copy_from_slice(&total_words.to_le_bytes());

        let mut file = Vec::new();
        file.extend_from_slice(&chunk(b"M3DT", 1, 0, &header_payload));
        file.extend_from_slice(&chunk(b"MES3", 0, 0, &mesh_payload));
        file.extend_from_slice(&chunk(b"M3SI", 0, 0, &instance_payload));
        let parsed = parse_m3(&file).expect("parse minimal M3");
        let mesh = parsed.mesh.as_ref().expect("mesh");
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(mesh.geosets.len(), 1);
        assert_eq!(mesh.geosets[0].index_count, 3);
        assert_eq!(mesh.batches[0].geoset_index, 0);
        assert_eq!(mesh.geoset_name(0), Some("body"));
        let instances = parsed.instances.as_ref().expect("instances");
        assert_eq!(instances.instances.len(), 1);
        assert_eq!(
            instances.instances[0].shader_data.sampler_texture_file_ids,
            vec![12345]
        );
        let rewritten = write_m3(&parsed).expect("write minimal M3");
        let reparsed = parse_m3(&rewritten).expect("reparse minimal M3");
        let rewritten_again = write_m3(&reparsed).expect("rewrite minimal M3");
        let reparsed_again = parse_m3(&rewritten_again).expect("reparse rewritten minimal M3");
        assert_eq!(reparsed, reparsed_again);
    }

    #[test]
    fn parses_v4_geosets_and_writes_round_trip() {
        let mut file = M3File::default();
        let header = M3Header {
            version: 1,
            property_b: 0,
            unknown0: 2,
            unknown1_a: 3,
            unknown1_b: 4,
            unknown2: 5,
            unknown3: 6,
            unknown4: 7,
            unknown5: 8,
            flags: 9,
            bounding_box_min: [-1.0, -2.0, -3.0],
            bounding_box_max: [1.0, 2.0, 3.0],
            radius: 5.0,
            bounding_box2_min: [-2.0, -3.0, -4.0],
            bounding_box2_max: [2.0, 3.0, 4.0],
            radius2: 6.0,
            particle_count: 7,
            unknown_byte0: 1,
            unknown_byte1: 2,
            unknown_byte2: 3,
        };
        file.header = Some(header);
        let mesh = M3Mesh {
            mesh_version: M3MeshVersion {
                version: 4,
                unknown: 0,
            },
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uv0: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            uv1: vec![[0.5, 0.5]; 3],
            indices: vec![0, 1, 2],
            geosets: vec![M3Geoset {
                unknown0: 1,
                name_char_start: 0,
                name_char_count: 4,
                index_start: 0,
                index_count: 3,
                vertex_start: 0,
                vertex_count: 3,
                unknown1: 0,
                unknown2: 0,
                v4_unknown: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
            }],
            lods: vec![M3LodLevel {
                vertex_count: 3,
                index_count: 3,
            }],
            batches: vec![M3RenderBatch {
                unknown0: 0,
                unknown1: 0,
                geoset_index: 0,
                material_index: 0,
            }],
            names: "body".to_string(),
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            colors0: vec![[255, 128, 64, 255]; 3],
            bone_weights: Some(M3BoneWeights {
                indices_format: "4U8N".to_string(),
                weights_format: "4F32".to_string(),
                unknown: 0,
                data: vec![1, 2, 3, 4],
            }),
            ..M3Mesh::default()
        };
        let mut instances = M3Instances {
            property_a: 0,
            property_b: 0,
            magic: "m3IS".to_string(),
            version: 4,
            total_size: 0,
            unknown1: 0,
            instance_offset_words: 6,
            instances: vec![M3Instance {
                file_data_id: 42,
                guid: [7; 16],
                unknown0: 1,
                blend_mode: 2,
                unknown2: 3,
                unknown3: 4,
                unknown4: 5,
                shader_data: M3ShaderData {
                    uniform_count: 2,
                    uniform_data_size: 8,
                    uniform_hashes: vec![11, 22],
                    uniform_types: vec![14, 16],
                    uniform_locations: vec![0, 1],
                    uniform_data: vec![
                        M3UniformValue::Float(0.5),
                        M3UniformValue::Vector(vec![0.1, 0.2, 0.3]),
                    ],
                    sampler_hashes: vec![33],
                    sampler_texture_file_ids: vec![777],
                    unknown_hashes: vec![44],
                    unknown_data: vec![(1, 2, 3)],
                    v4_unknown: [6, 7],
                },
            }],
        };
        instances.instances[0].shader_data.uniform_data_size = 16;
        file.mesh = Some(mesh);
        file.instances = Some(instances);
        file.transform = Some([
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        file.collision = Some(M3Collision {
            property_a: 1,
            property_b: 2,
            vertices: vec![[0.0, 0.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]],
            indices: vec![0],
            unknown_chunks: Vec::new(),
        });
        let bytes = write_m3(&file).expect("write v4 M3");
        let parsed = parse_m3(&bytes).expect("parse v4 M3");
        assert_eq!(parsed.header.as_ref().expect("header").flags, 9);
        let parsed_mesh = parsed.mesh.as_ref().expect("mesh");
        assert_eq!(parsed_mesh.mesh_version.version, 4);
        assert_eq!(parsed_mesh.geosets[0].v4_unknown[9], 10);
        assert_eq!(parsed_mesh.tangents.len(), 3);
        assert_eq!(parsed_mesh.colors0.len(), 3);
        assert_eq!(parsed_mesh.geoset_name(0), Some("body"));
        let parsed_instances = parsed.instances.as_ref().expect("instances");
        assert_eq!(parsed_instances.version, 4);
        assert_eq!(
            parsed_instances.instances[0].shader_data.uniform_data[1],
            M3UniformValue::Vector(vec![0.1, 0.2, 0.3])
        );
        assert_eq!(parsed_instances.instances[0].shader_data.v4_unknown, [6, 7]);
        assert_eq!(format!("{parsed}"), "M3File(vertices=3, indices=3)");
    }

    #[test]
    fn rejects_truncated_chunk() {
        let mut data = Vec::new();
        data.extend_from_slice(&chunk(b"M3DT", 1, 0, &[0u8; 88]));
        data.extend_from_slice(b"MES3");
        data.extend_from_slice(&100u32.to_le_bytes());
        assert!(matches!(
            parse_m3(&data),
            Err(M3Error::InvalidChunkSize { .. } | M3Error::Truncated { .. })
        ));
    }

    #[test]
    fn parses_typed_string_shader_particle_and_extra_chunks() {
        let file = M3File {
            header: Some(M3Header {
                version: 1,
                property_b: 0,
                unknown0: 0,
                unknown1_a: 0,
                unknown1_b: 0,
                unknown2: 0,
                unknown3: 0,
                unknown4: 0,
                unknown5: 0,
                flags: 0,
                bounding_box_min: [0.0; 3],
                bounding_box_max: [0.0; 3],
                radius: 0.0,
                bounding_box2_min: [0.0; 3],
                bounding_box2_max: [0.0; 3],
                radius2: 0.0,
                particle_count: 0,
                unknown_byte0: 0,
                unknown_byte1: 0,
                unknown_byte2: 0,
            }),
            mesh: Some(M3Mesh {
                mesh_version: M3MeshVersion {
                    version: 3,
                    unknown: 0,
                },
                vertices: vec![[0.0, 0.0, 0.0]],
                indices: vec![0],
                geosets: vec![M3Geoset {
                    index_start: 0,
                    index_count: 1,
                    vertex_start: 0,
                    vertex_count: 1,
                    ..M3Geoset::default()
                }],
                lods: vec![M3LodLevel::default()],
                ..M3Mesh::default()
            }),
            string_table: Some(M3StringTable {
                property_a: 4,
                property_b: 5,
                bytes: b"main\0emitter\0".to_vec(),
            }),
            vertex_shader: Some(M3VertexShader {
                version: 1,
                property_b: 9,
                payload: b"vs!".to_vec(),
            }),
            particle_templates: vec![M3ParticleTemplate {
                property_a: 2,
                property_b: 3,
                subchunks: vec![
                    M3ParticleSubchunk {
                        tag: M3_PT_TD3P,
                        payload: vec![1, 2, 3, 4],
                    },
                    M3ParticleSubchunk {
                        tag: M3_PT_NIAM,
                        payload: b"main".to_vec(),
                    },
                    M3ParticleSubchunk {
                        tag: M3_PT_RDHS,
                        payload: vec![0; 16],
                    },
                ],
            }],
            extra_properties: Some(M3ExtraProperties {
                property_a: 6,
                property_b: 7,
                payload: b"extra".to_vec(),
            }),
            ..M3File::default()
        };
        let bytes = write_m3(&file).expect("write typed chunks");
        let parsed = parse_m3(&bytes).expect("parse typed chunks");
        let table = parsed.string_table.as_ref().expect("string table");
        assert_eq!(table.strings(), vec!["main", "emitter"]);
        assert_eq!(table.property_a, 4);
        let shader = parsed.vertex_shader.as_ref().expect("vertex shader");
        assert_eq!(shader.version, 1);
        assert_eq!(shader.payload, b"vs!");
        assert_eq!(parsed.particle_templates.len(), 1);
        let template = &parsed.particle_templates[0];
        assert_eq!(template.tags(), vec!["TD3P", "NIAM", "RDHS"]);
        assert_eq!(template.payload(M3_PT_NIAM), Some(b"main".as_slice()));
        assert_eq!(template.payload(M3_PT_SIME), None);
        let slots = template.slots();
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[0].name, "TD3P");
        assert_eq!(slots[0].runtime_offset, Some(0x00));
        assert_eq!(slots[1].name, "NIAM");
        assert_eq!(slots[1].runtime_offset, Some(0x18));
        assert_eq!(slots[1].payload, b"main");
        assert_eq!(slots[2].name, "RDHS");
        assert_eq!(slots[2].runtime_offset, Some(0x20));
        assert_eq!(particle_template_slot_offset(M3_PT_ILAM), Some(0x08));
        assert_eq!(particle_template_slot_offset(M3_PT_SLAM), Some(0x10));
        assert_eq!(particle_template_slot_offset(M3_PT_SIME), Some(0x28));
        assert_eq!(particle_template_slot_offset(M3_PT_SRUB), Some(0x30));
        assert_eq!(particle_template_slot_offset(0), None);
        assert_eq!(M3_PT_RUNTIME_RECORD_BYTES, 0x90);
        assert_eq!(M3_PT_RUNTIME_DEFAULT_WORD, 0x0604);
        let extra = parsed.extra_properties.as_ref().expect("extra");
        assert_eq!(extra.property_b, 7);
        assert_eq!(extra.payload, b"extra");
        assert_eq!(parsed, parse_m3(&write_m3(&parsed).unwrap()).unwrap());
    }

    #[test]
    fn rejects_invalid_vertex_shader_version_and_truncated_particle() {
        let mut data = Vec::new();
        data.extend_from_slice(&chunk(b"M3DT", 1, 0, &[0u8; 88]));
        let mut mesh_payload = Vec::new();
        mesh_payload.extend_from_slice(&chunk(b"M3VR", 3, 0, &[]));
        data.extend_from_slice(&chunk(b"MES3", 0, 0, &mesh_payload));
        data.extend_from_slice(&chunk(b"M3VS", 2, 0, &[]));
        assert!(matches!(
            parse_m3(&data),
            Err(M3Error::UnsupportedVersion { .. })
        ));
        let mut data = Vec::new();
        data.extend_from_slice(&chunk(b"M3DT", 1, 0, &[0u8; 88]));
        data.extend_from_slice(&chunk(b"MES3", 0, 0, &mesh_payload));
        data.extend_from_slice(&chunk(
            b"M3PT",
            0,
            0,
            &[b'N', b'I', b'A', b'M', 0xff, 0, 0, 0],
        ));
        assert!(matches!(
            parse_m3(&data),
            Err(M3Error::InvalidChunkSize { .. })
        ));
    }

    #[test]
    fn rejects_invalid_geoset_reference() {
        let mut mesh = M3Mesh {
            mesh_version: M3MeshVersion {
                version: 3,
                unknown: 0,
            },
            vertices: vec![[0.0, 0.0, 0.0]],
            indices: vec![0],
            geosets: vec![M3Geoset {
                index_start: 0,
                index_count: 2,
                vertex_start: 0,
                vertex_count: 1,
                ..M3Geoset::default()
            }],
            lods: vec![M3LodLevel::default()],
            ..M3Mesh::default()
        };
        assert!(matches!(mesh.validate(), Err(M3Error::InvalidIndex { .. })));
        mesh.geosets[0].index_count = 1;
        mesh.indices = vec![5];
        assert!(matches!(mesh.validate(), Err(M3Error::InvalidIndex { .. })));
    }
}
