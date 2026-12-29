//! Typed parser for Forever `.mtl3lib` material-library containers.
//!
//! The container is a sequence of 16-byte-header chunks. The pinned 1.60.1
//! parser (`0x141a81350`) handles `m3S2` (shader/material records) and `m3M2`
//! (per-instance material overrides keyed by the `M3SI` 16-byte GUID) and
//! preserves `m3BD`, `m3LM`, and `m3SL` payloads.
//!
//! Container chunk header layout differs from `.m3` chunks:
//! `tag` at `+0x00`, `version` at `+0x04`, total size in 32-bit words
//! (including the 16-byte header) at `+0x08`, and `unknown` at `+0x0c`.
//! `m3S2` records are `0xa8` bytes on disk for versions `<= 3` (`0xb0` in
//! version `> 3` expanded layout); `m3M2` records are `0x60` bytes (`0x68`
//! expanded). All internal offsets are 32-bit word offsets relative to the
//! owning chunk start.

use crate::{Cursor, M3Error, tag_string};

/// `m3S2` shader/material record chunk tag.
pub const MTL3_CHUNK_SHADERS: u32 = u32::from_le_bytes(*b"m3S2");
/// `m3M2` per-instance material override chunk tag.
pub const MTL3_CHUNK_MATERIALS: u32 = u32::from_le_bytes(*b"m3M2");
/// `m3BD` material database chunk tag.
pub const MTL3_CHUNK_DATABASE: u32 = u32::from_le_bytes(*b"m3BD");
/// `m3LM` material list chunk tag.
pub const MTL3_CHUNK_LIST: u32 = u32::from_le_bytes(*b"m3LM");
/// `m3SL` shader library chunk tag.
pub const MTL3_CHUNK_SHADER_LIBRARY: u32 = u32::from_le_bytes(*b"m3SL");
/// Nested `m3SH` shader chunk tag inside `m3SL`.
pub const MTL3_NESTED_SHADER: u32 = u32::from_le_bytes(*b"m3SH");
/// Nested `m3SP` shader-parameter chunk tag inside `m3SH`.
pub const MTL3_NESTED_SHADER_PARAM: u32 = u32::from_le_bytes(*b"m3SP");
/// Nested material-entry chunk tag inside `m3LM` (pinned lowercase `l`).
pub const MTL3_NESTED_MATERIAL_ENTRY: u32 = u32::from_le_bytes(*b"m3Ml");
/// Nested material-definition chunk tag (`m3MD`) inside `m3Ml`/`m3SH`.
pub const MTL3_NESTED_MATERIAL_DEFINITION: u32 = u32::from_le_bytes(*b"m3MD");
/// Nested shader-stream chunk tag (`m3SS`) inside `m3SH`.
pub const MTL3_NESTED_SHADER_STREAM: u32 = u32::from_le_bytes(*b"m3SS");
/// Nested shader-table chunk tag (`m3ST`) inside `m3SH`.
pub const MTL3_NESTED_SHADER_TABLE: u32 = u32::from_le_bytes(*b"m3ST");

const M3S2_COMPACT_RECORD_WORDS: usize = 0xa8 / 4;
const M3S2_EXPANDED_RECORD_WORDS: usize = 0xb0 / 4;
const M3M2_COMPACT_RECORD_WORDS: usize = 0x60 / 4;
const M3M2_EXPANDED_RECORD_WORDS: usize = 0x68 / 4;

/// Parsed `.mtl3lib` container.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mtl3Library {
    /// Chunks in file order.
    pub chunks: Vec<Mtl3Chunk>,
}

/// One `.mtl3lib` chunk.
#[derive(Debug, Clone, PartialEq)]
pub enum Mtl3Chunk {
    /// `m3S2` shader/material record set.
    Shaders(Mtl3ShaderSet),
    /// `m3M2` per-instance material override set.
    Materials(Mtl3MaterialSet),
    /// `m3BD` material database header and payload.
    Database(Mtl3Database),
    /// `m3LM` material list with nested `m3Ml` entries.
    List(Mtl3MaterialList),
    /// `m3SL` shader library with nested `m3SH`/`m3SP` chunks.
    ShaderLibrary(Mtl3ShaderLibrary),
    /// Unknown chunk preserved for inspection.
    Unknown(Mtl3RawChunk),
}

impl Mtl3Chunk {
    /// Raw four-character tag.
    #[must_use]
    pub fn tag(&self) -> u32 {
        match self {
            Self::Shaders(_) => MTL3_CHUNK_SHADERS,
            Self::Materials(_) => MTL3_CHUNK_MATERIALS,
            Self::Database(_) => MTL3_CHUNK_DATABASE,
            Self::List(_) => MTL3_CHUNK_LIST,
            Self::ShaderLibrary(_) => MTL3_CHUNK_SHADER_LIBRARY,
            Self::Unknown(chunk) => chunk.tag,
        }
    }

    /// Four-character tag as ASCII.
    #[must_use]
    pub fn tag_string(&self) -> String {
        tag_string(self.tag())
    }
}

/// Raw `.mtl3lib` chunk payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3RawChunk {
    /// Four-character chunk tag.
    pub tag: u32,
    /// Chunk version.
    pub version: u32,
    /// Chunk header unknown word.
    pub unknown: u32,
    /// Raw payload bytes after the 16-byte chunk header.
    pub payload: Vec<u8>,
}

/// One `m3S2` shader record.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mtl3ShaderRecord {
    /// 16-byte leading record hash/prefix.
    pub prefix: [u8; 16],
    /// Primary shader file data ID (`+0x10`; 5446714 is
    /// `shaders/vertex/material3_mesh_vs.bls` in real files).
    pub shader_file_data_id: u32,
    /// Secondary shader/resource file data ID (`+0x14`).
    pub secondary_file_data_id: u32,
    /// Record flags (`+0x18`).
    pub flags: u32,
    /// Unknown record word (`+0x1c`).
    pub unknown0: u32,
    /// Texture file data ID resolved from the word offset at `+0x98`.
    pub texture_file_data_id: Option<u32>,
    /// Vertex-side sampler hashes (groups at `+0x34/+0x38` and
    /// `+0x4c/+0x50`).
    pub vertex_sampler_hashes: Vec<u64>,
    /// Pixel-side sampler hashes (groups at `+0x90/+0x94` and
    /// `+0x9c/+0xa0`).
    pub pixel_sampler_hashes: Vec<u64>,
    /// Raw record words after the 16-byte prefix.
    pub raw_words: Vec<u32>,
    /// Expanded-layout trailing float (`+0xa8`, versions `> 3` only).
    pub expanded_float: Option<f32>,
}

/// `m3S2` chunk.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mtl3ShaderSet {
    /// Chunk version.
    pub version: u32,
    /// Header unknown word.
    pub unknown: u32,
    /// Record count.
    pub record_count: u32,
    /// Record array offset in words from chunk start.
    pub records_offset_words: u32,
    /// Parsed shader records.
    pub records: Vec<Mtl3ShaderRecord>,
    /// Unknown words between the two-word record header and record array.
    pub extra_header_words: Vec<u32>,
    /// Unknown tail words after the record array.
    pub tail_words: Vec<u32>,
}

/// One `m3M2` per-instance material record.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialRecord {
    /// 16-byte GUID matching an `M3SI` instance GUID.
    pub guid: [u8; 16],
    /// Uniform override count (`+0x30`).
    pub uniform_count: u32,
    /// Uniform payload stride in words (`+0x34`).
    pub uniform_stride_words: u32,
    /// Uniform value words from the offset at `+0x3c`.
    pub uniform_data_words: Vec<u32>,
    /// Uniform hashes from the offset at `+0x38`.
    pub uniform_hashes: Vec<u64>,
    /// Sampler override count (`+0x48`).
    pub sampler_count: u32,
    /// Sampler hashes from the offset at `+0x4c`.
    pub sampler_hashes: Vec<u64>,
    /// Sampler resource/file data IDs from the offset at `+0x50`.
    pub sampler_resource_ids: Vec<u32>,
    /// Remaining raw record words after the 16-byte GUID.
    pub raw_words: Vec<u32>,
}

/// `m3M2` chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialSet {
    /// Chunk version.
    pub version: u32,
    /// Header unknown word.
    pub unknown: u32,
    /// Record count.
    pub record_count: u32,
    /// Record array offset in words from chunk start.
    pub records_offset_words: u32,
    /// Parsed material records.
    pub records: Vec<Mtl3MaterialRecord>,
    /// Unknown words between the two-word record header and record array.
    pub extra_header_words: Vec<u32>,
    /// Unknown tail words after the record array.
    pub tail_words: Vec<u32>,
}

impl Mtl3MaterialSet {
    /// Find a material record matching an `M3SI` instance GUID.
    #[must_use]
    pub fn find_by_guid(&self, guid: &[u8; 16]) -> Option<&Mtl3MaterialRecord> {
        self.records.iter().find(|record| &record.guid == guid)
    }
}

/// One nested `.mtl3lib` chunk (`m3SH`, `m3SP`, `m3Ml`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3NestedChunk {
    /// Four-character chunk tag.
    pub tag: u32,
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header (`+0x08`).
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Nested `m3SP` chunks for an `m3SH` chunk.
    pub subchunks: Vec<Self>,
}

/// `m3BD` material database chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3Database {
    /// Chunk version.
    pub version: u32,
    /// Header unknown word.
    pub unknown: u32,
    /// Payload word 0 (count/value).
    pub count: u32,
    /// Payload word offsets at `+0x14`, `+0x18`, and `+0x1c`
    /// (chunk-start word offsets).
    pub array_offsets_words: [u32; 3],
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
}

/// One `m3Ml` material-entry chunk inside an `m3LM` list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialEntry {
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header.
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// Record value copied from chunk `+0x10` (runtime record `+0x10`).
    pub value: u32,
    /// Nested `m3MD` offset in words from chunk start (`+0x14`).
    pub nested_offset_words: u32,
    /// Nested `m3MD` material-definition chunks.
    pub definitions: Vec<Mtl3MaterialDefinition>,
    /// Unrecognized nested chunks preserved in stream order.
    pub unknown_subchunks: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the last nested chunk.
    pub tail_bytes: Vec<u8>,
}

/// One `m3MD` material-definition chunk inside `m3Ml` or `m3SH`.
///
/// The pinned `0x1438e85f0` parser copies the fixed fields at `+0x10`..`+0x50`
/// into a 0x70-byte runtime record, resolving dword values as chunk-relative
/// word offsets into in-memory pointers. The typed form keeps both the raw
/// offsets and values so callers can inspect the reference graph without
/// assuming undocumented pointed-to element sizes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialDefinition {
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header.
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// 64-bit field at `+0x10` (copied to runtime `+0x20`).
    pub field_10: u64,
    /// 64-bit field at `+0x18` (copied to runtime `+0x28`).
    pub field_18: u64,
    /// Dword at `+0x20` (copied verbatim to runtime `+0x30`).
    pub field_20: u32,
    /// Dword at `+0x24` (copied verbatim to runtime `+0x34`).
    pub field_24: u32,
    /// Word offset at `+0x28` (runtime pointer at `+0x38`).
    pub offset_28_words: u32,
    /// Word offset at `+0x2c` (runtime pointer at `+0x40`).
    pub offset_2c_words: u32,
    /// Word offset at `+0x30` (runtime pointer at `+0x48`).
    pub offset_30_words: u32,
    /// Word offset at `+0x34` (runtime pointer at `+0x50`).
    pub offset_34_words: u32,
    /// Dword at `+0x38` (copied verbatim to runtime `+0x58`).
    pub field_38: u32,
    /// Word offset at `+0x3c` (runtime pointer at `+0x60`).
    pub offset_3c_words: u32,
    /// Word offset at `+0x40` (runtime pointer at `+0x68`).
    pub offset_40_words: u32,
    /// Dword at `+0x44` (copied verbatim to runtime `+0x70`).
    pub field_44: u32,
    /// Word offset at `+0x48` (runtime pointer at `+0x78`).
    pub offset_48_words: u32,
    /// Word offset at `+0x4c` (runtime pointer at `+0x80`).
    pub offset_4c_words: u32,
    /// Dword at `+0x50` (copied verbatim to runtime `+0x88`).
    pub field_50: u32,
    /// `field_20` 64-bit values from the `+0x28` offset (`0x1438e8770` copy).
    pub u64_keys_20: Vec<u64>,
    /// `field_20` 16-bit values from the `+0x2c` offset.
    pub u16_values_20: Vec<u16>,
    /// `field_20` 32-bit values from the `+0x30` offset.
    pub u32_values_20: Vec<u32>,
    /// `field_24` raw bytes from the `+0x34` offset.
    pub bytes_24: Vec<u8>,
    /// `field_38` 64-bit values from the `+0x3c` offset.
    pub u64_keys_38: Vec<u64>,
    /// `field_38` 32-bit values from the `+0x40` offset.
    pub u32_values_38: Vec<u32>,
    /// `field_44` 64-bit values from the `+0x48` offset.
    pub u64_keys_44: Vec<u64>,
    /// `field_44` 32-bit values from the `+0x4c` offset.
    pub u32_values_44: Vec<u32>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the referenced arrays.
    pub tail_bytes: Vec<u8>,
}

/// Semantic view of one `m3MD` definition using the `0x1438e8770`
/// runtime parameter groups.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialDefinitionSemantics {
    /// Primary definition hash (`field_10`, runtime `+0x00`).
    pub definition_hash_a: u64,
    /// Secondary definition hash (`field_18`, runtime `+0x08`).
    pub definition_hash_b: u64,
    /// Primary u64 keys copied from runtime `+0x18` (`field_20` count).
    pub primary_keys: Vec<u64>,
    /// Primary u16 values copied from runtime `+0x20` (`field_20` count).
    pub primary_u16_values: Vec<u16>,
    /// Primary u32 values copied from runtime `+0x28` (`field_20` count).
    pub primary_u32_values: Vec<u32>,
    /// Raw blob copied from runtime `+0x30` (`field_24` byte count).
    pub raw_blob: Vec<u8>,
    /// Secondary u64 keys copied from runtime `+0x40` (`field_38` count).
    pub secondary_keys: Vec<u64>,
    /// Secondary u32 values copied from runtime `+0x48` (`field_38` count).
    pub secondary_u32_values: Vec<u32>,
    /// Tertiary u64 keys copied from runtime `+0x58` (`field_44` count).
    pub tertiary_keys: Vec<u64>,
    /// Tertiary u32 values copied from runtime `+0x60` (`field_44` count).
    pub tertiary_u32_values: Vec<u32>,
    /// Definition flags/scalar copied from runtime `+0x68` (`field_50`).
    pub flags: u32,
}

impl Mtl3MaterialDefinitionSemantics {
    /// Look up the primary parameter entry for a u64 key.
    #[must_use]
    pub fn primary_entry(&self, key: u64) -> Option<Mtl3MaterialDefinitionPrimaryEntry> {
        let index = self.primary_keys.iter().position(|value| *value == key)?;
        Some(Mtl3MaterialDefinitionPrimaryEntry {
            key,
            value_u16: self.primary_u16_values.get(index).copied(),
            value_u32: self.primary_u32_values.get(index).copied(),
        })
    }

    /// Look up the secondary u32 value for a u64 key.
    #[must_use]
    pub fn secondary_value(&self, key: u64) -> Option<u32> {
        let index = self.secondary_keys.iter().position(|value| *value == key)?;
        self.secondary_u32_values.get(index).copied()
    }

    /// Look up the tertiary u32 value for a u64 key.
    #[must_use]
    pub fn tertiary_value(&self, key: u64) -> Option<u32> {
        let index = self.tertiary_keys.iter().position(|value| *value == key)?;
        self.tertiary_u32_values.get(index).copied()
    }
}

/// One primary `m3MD` keyed parameter entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mtl3MaterialDefinitionPrimaryEntry {
    /// Primary u64 key.
    pub key: u64,
    /// Companion u16 value at the same index, when present.
    pub value_u16: Option<u16>,
    /// Companion u32 value at the same index, when present.
    pub value_u32: Option<u32>,
}

impl Mtl3MaterialDefinition {
    /// Build the named semantic view of the pinned `0x1438e8770` runtime
    /// copy layout.
    #[must_use]
    pub fn semantics(&self) -> Mtl3MaterialDefinitionSemantics {
        Mtl3MaterialDefinitionSemantics {
            definition_hash_a: self.field_10,
            definition_hash_b: self.field_18,
            primary_keys: self.u64_keys_20.clone(),
            primary_u16_values: self.u16_values_20.clone(),
            primary_u32_values: self.u32_values_20.clone(),
            raw_blob: self.bytes_24.clone(),
            secondary_keys: self.u64_keys_38.clone(),
            secondary_u32_values: self.u32_values_38.clone(),
            tertiary_keys: self.u64_keys_44.clone(),
            tertiary_u32_values: self.u32_values_44.clone(),
            flags: self.field_50,
        }
    }
}

/// One `m3SP` shader-parameter chunk inside `m3SH`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderParam {
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header.
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// Parameter entry count (`+0x10`).
    pub entry_count: u32,
    /// Word at `+0x14` (stored at runtime param `+0x18`).
    pub field_14: u16,
    /// Word at `+0x18` (stored at runtime param `+0x28`).
    pub field_18: u16,
    /// Parameter-entry array offset in words (`+0x1c`).
    pub entries_offset_words: u32,
    /// First auxiliary array offset in words (`+0x20`).
    pub aux0_offset_words: u32,
    /// Second auxiliary array offset in words (`+0x24`).
    pub aux1_offset_words: u32,
    /// Parsed 0x18-byte parameter entries.
    pub entries: Vec<Mtl3ShaderParamEntry>,
    /// First auxiliary u16 array (`field_14` values from `+0x20` offset).
    pub aux0_values: Vec<u16>,
    /// Second auxiliary u16 array (`field_18` values from `+0x24` offset).
    pub aux1_values: Vec<u16>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the parameter and auxiliary arrays.
    pub tail_bytes: Vec<u8>,
}

/// One 0x18-byte `m3SP` parameter entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderParamEntry {
    /// First verbatim dword (`+0x00`).
    pub value0: u32,
    /// Second verbatim dword (`+0x04`).
    pub value1: u32,
    /// First chunk-relative word offset (`+0x08`).
    pub offset_08_words: u32,
    /// Second chunk-relative word offset (`+0x0c`).
    pub offset_0c_words: u32,
    /// Third chunk-relative word offset (`+0x10`).
    pub offset_10_words: u32,
    /// Trailing reserved dword (`+0x14`).
    pub reserved: u32,
    /// `value0` 64-bit values copied from the `+0x08` pointer.
    pub u64_values: Vec<u64>,
    /// `value0` 16-bit values copied from the `+0x0c` pointer.
    pub u16_values: Vec<u16>,
    /// `value0` 32-bit values copied from the `+0x10` pointer.
    pub u32_values: Vec<u32>,
}

/// `m3SS` shader-stream or `m3ST` shader-table chunk inside `m3SH`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderTable {
    /// Four-character tag (`m3SS` or `m3ST`).
    pub tag: u32,
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header.
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// Dword at `+0x10` (runtime table base dword).
    pub field_10: u32,
    /// Word offset at `+0x14` (runtime table pointer).
    pub offset_14_words: u32,
    /// Dword at `+0x18`.
    pub field_18: u32,
    /// Word count at `+0x1c`.
    pub count_1c: u16,
    /// Word count at `+0x20`.
    pub count_20: u16,
    /// Word offset at `+0x24` (runtime table pointer).
    pub offset_24_words: u32,
    /// Word offset at `+0x28` (runtime table pointer).
    pub offset_28_words: u32,
    /// `field_10` 64-bit values copied from the `+0x14` pointer.
    pub u64_values_14: Vec<u64>,
    /// `count_1c` 16-bit values copied from the `+0x24` pointer.
    pub u16_values_24: Vec<u16>,
    /// `count_20` 16-bit values copied from the `+0x28` pointer.
    pub u16_values_28: Vec<u16>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the table arrays.
    pub tail_bytes: Vec<u8>,
}

/// Runtime upload-layout summary derived from an `m3SH`/`m3S2` shader record.
///
/// Mirrors pinned `0x1438e7d20` (parameter entries/aux arrays),
/// `0x1438e8250` (m3SP/m3SS/m3ST upload sizes and secondary offset), and the
/// inline threshold at `0x1438e7c38` (`count <= 1` stores the single 0x20-byte
/// parameter entry inline at record `+0x50`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderUploadLayout {
    /// Parameter count (`m3SP` `+0x10`).
    pub param_entry_count: u32,
    /// True when parameter entries are stored inline (`count <= 1`).
    pub param_inline: bool,
    /// Parameter-entry/aux-array payload bytes from `0x1438e7d20`.
    pub param_entry_bytes: usize,
    /// `sum(value0 * 8)` from `0x1438e7d20`.
    pub param_value_offset: usize,
    /// `align4(2 * field_14)` aux0 bytes.
    pub param_aux0_bytes: usize,
    /// `align4(2 * field_18)` aux1 bytes.
    pub param_aux1_bytes: usize,
    /// Sum of `entry.value1` bytes consumed by the caller after `0x1438e8250`.
    pub param_entry_value1_bytes: usize,
    /// `align4(2 * count_1c) + align4(2 * count_20)` for m3ST and m3SS.
    pub table_array_bytes: usize,
    /// Sum of m3ST/m3SS `field_10` words.
    pub table_field_words: u32,
    /// `0x1438e8250` output word 0 (`param_entry_bytes + table_array_bytes`).
    pub total_bytes: usize,
    /// `0x1438e8250` output word 1 (`param_value_offset + field_words*8`).
    pub second_offset: usize,
}

/// One repacked `m3SP` entry in the deterministic upload copy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderUploadEntry {
    /// Source `value0` dword (element count for the three referenced arrays).
    pub value0: u32,
    /// Source `value1` dword (extra byte count added by the caller).
    pub value1: u32,
    /// Offset of the u64 array inside `primary_bytes`.
    pub primary_offset: usize,
    /// Offset of the u16 array inside `secondary_bytes`.
    pub secondary_u16_offset: usize,
    /// Offset of the u32 array inside `secondary_bytes`.
    pub secondary_u32_offset: usize,
}

/// Deterministic materialization of the pinned `0x1438e7de0`/`0x1438e82f0`
/// shader upload-copy path.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderUploadCopy {
    /// Repacked parameter-entry descriptors.
    pub entries: Vec<Mtl3ShaderUploadEntry>,
    /// Primary upload region: m3SP u64 arrays followed by m3ST then m3SS
    /// u64 arrays.
    pub primary_bytes: Vec<u8>,
    /// Secondary upload region: m3SP u16/u32/aux arrays followed by m3ST
    /// and m3SS u16 count arrays.
    pub secondary_bytes: Vec<u8>,
    /// Offset of the m3ST u64 array inside `primary_bytes`.
    pub table_primary_offset: usize,
    /// Offset of the m3ST u16 arrays inside `secondary_bytes`.
    pub table_secondary_offset: usize,
    /// Offset of the m3SP aux0 u16 array inside `secondary_bytes`.
    pub aux0_offset: usize,
    /// Offset of the m3SP aux1 u16 array inside `secondary_bytes`.
    pub aux1_offset: usize,
    /// Required upload capacity from `0x1438e9ff0`.
    pub required_bytes: usize,
}

/// One `m3SH` shader chunk inside an `m3SL` shader library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3Shader {
    /// Chunk version word (`+0x04`).
    pub version: u32,
    /// Total chunk size in 32-bit words including the 16-byte header.
    pub size_words: u32,
    /// Header unknown word (`+0x0c`).
    pub unknown: u32,
    /// Dword at `+0x10` (copied to runtime record `+0x10`).
    pub field_10: u32,
    /// Dword at `+0x14` (copied to runtime record `+0x14`).
    pub field_14: u32,
    /// Qword at `+0x18` (copied to runtime record `+0x18`).
    pub field_18: u64,
    /// Nested subchunk offset in words from chunk start (`+0x20`).
    pub nested_offset_words: u32,
    /// Nested `m3SP` parameter chunks.
    pub params: Vec<Mtl3ShaderParam>,
    /// Nested `m3SS`/`m3ST` shader-stream/table chunks in stream order.
    pub tables: Vec<Mtl3ShaderTable>,
    /// Nested `m3MD` material-definition chunks.
    pub definitions: Vec<Mtl3MaterialDefinition>,
    /// Unrecognized nested chunks preserved in stream order.
    pub unknown_subchunks: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the last nested chunk.
    pub tail_bytes: Vec<u8>,
}

impl Mtl3Shader {
    /// Compute the pinned `0x1438e8250`/`0x1438e7d20` upload layout.
    ///
    /// The last `m3SP` parameter, last `m3ST` table, and last `m3SS` table
    /// reflect the runtime record slots overwritten by the parser loop.
    #[must_use]
    pub fn upload_layout(&self) -> Mtl3ShaderUploadLayout {
        let align4 = |value: usize| value.saturating_add(3) & !3;
        let mut layout = Mtl3ShaderUploadLayout::default();
        if let Some(param) = self.params.last() {
            layout.param_entry_count = param.entry_count;
            layout.param_inline = param.entry_count <= 1;
            layout.param_aux0_bytes = align4(usize::from(param.field_14).saturating_mul(2));
            layout.param_aux1_bytes = align4(usize::from(param.field_18).saturating_mul(2));
            let mut entry_bytes = 0usize;
            let mut value_offset = 0usize;
            let mut value1_bytes = 0usize;
            for entry in &param.entries {
                let count = usize::try_from(entry.value0).unwrap_or(usize::MAX);
                let even = count.saturating_add(1) & !1;
                entry_bytes = entry_bytes
                    .saturating_add(even.saturating_mul(2))
                    .saturating_add(count.saturating_mul(4));
                value_offset = value_offset.saturating_add(count.saturating_mul(8));
                value1_bytes = value1_bytes
                    .saturating_add(usize::try_from(entry.value1).unwrap_or(usize::MAX));
            }
            layout.param_entry_bytes = entry_bytes
                .saturating_add(layout.param_aux0_bytes)
                .saturating_add(layout.param_aux1_bytes);
            layout.param_value_offset = value_offset;
            layout.param_entry_value1_bytes = value1_bytes;
        }
        for tag in [MTL3_NESTED_SHADER_STREAM, MTL3_NESTED_SHADER_TABLE] {
            if let Some(table) = self.tables.iter().rev().find(|table| table.tag == tag) {
                layout.table_array_bytes = layout
                    .table_array_bytes
                    .saturating_add(align4(usize::from(table.count_1c).saturating_mul(2)))
                    .saturating_add(align4(usize::from(table.count_20).saturating_mul(2)));
                layout.table_field_words = layout.table_field_words.wrapping_add(table.field_10);
            }
        }
        layout.total_bytes = layout
            .param_entry_bytes
            .saturating_add(layout.table_array_bytes);
        layout.second_offset = layout.param_value_offset.saturating_add(
            usize::try_from(layout.table_field_words)
                .unwrap_or(usize::MAX)
                .saturating_mul(8),
        );
        layout
    }

    /// Build the deterministic m3SP/m3ST/m3SS upload copy bytes.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn build_upload_copy(&self) -> Mtl3ShaderUploadCopy {
        fn align4(value: usize) -> usize {
            value.saturating_add(3) & !3
        }
        fn push_u16(out: &mut Vec<u8>, value: u16) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        fn pad_to(out: &mut Vec<u8>, target: usize) {
            if out.len() < target {
                out.resize(target, 0);
            }
        }
        let layout = self.upload_layout();
        let mut copy = Mtl3ShaderUploadCopy {
            entries: Vec::new(),
            primary_bytes: Vec::new(),
            secondary_bytes: Vec::new(),
            table_primary_offset: 0,
            table_secondary_offset: 0,
            aux0_offset: 0,
            aux1_offset: 0,
            required_bytes: 0,
        };
        if let Some(param) = self.params.last() {
            for entry in &param.entries {
                let primary_offset = copy.primary_bytes.len();
                for value in &entry.u64_values {
                    copy.primary_bytes.extend_from_slice(&value.to_le_bytes());
                }
                let secondary_u16_offset = copy.secondary_bytes.len();
                for value in &entry.u16_values {
                    push_u16(&mut copy.secondary_bytes, *value);
                }
                let padded_u16 = usize::try_from(entry.value0.saturating_add(1) & !1)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(2);
                pad_to(
                    &mut copy.secondary_bytes,
                    secondary_u16_offset.saturating_add(padded_u16),
                );
                let secondary_u32_offset = copy.secondary_bytes.len();
                for value in &entry.u32_values {
                    copy.secondary_bytes.extend_from_slice(&value.to_le_bytes());
                }
                copy.entries.push(Mtl3ShaderUploadEntry {
                    value0: entry.value0,
                    value1: entry.value1,
                    primary_offset,
                    secondary_u16_offset,
                    secondary_u32_offset,
                });
            }
            copy.aux0_offset = copy.secondary_bytes.len();
            for value in &param.aux0_values {
                push_u16(&mut copy.secondary_bytes, *value);
            }
            pad_to(
                &mut copy.secondary_bytes,
                copy.aux0_offset
                    .saturating_add(align4(usize::from(param.field_14).saturating_mul(2))),
            );
            copy.aux1_offset = copy.secondary_bytes.len();
            for value in &param.aux1_values {
                push_u16(&mut copy.secondary_bytes, *value);
            }
            let aux1_end = copy
                .aux1_offset
                .saturating_add(usize::from(param.field_18).saturating_mul(2));
            pad_to(&mut copy.secondary_bytes, align4(aux1_end));
        }
        pad_to(&mut copy.secondary_bytes, layout.param_entry_bytes);
        copy.table_primary_offset = copy.primary_bytes.len();
        copy.table_secondary_offset = copy.secondary_bytes.len();
        for tag in [MTL3_NESTED_SHADER_TABLE, MTL3_NESTED_SHADER_STREAM] {
            if let Some(table) = self.tables.iter().rev().find(|table| table.tag == tag) {
                for value in &table.u64_values_14 {
                    copy.primary_bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        for tag in [MTL3_NESTED_SHADER_TABLE, MTL3_NESTED_SHADER_STREAM] {
            if let Some(table) = self.tables.iter().rev().find(|table| table.tag == tag) {
                let start = copy.secondary_bytes.len();
                for value in &table.u16_values_24 {
                    push_u16(&mut copy.secondary_bytes, *value);
                }
                pad_to(
                    &mut copy.secondary_bytes,
                    start.saturating_add(align4(usize::from(table.count_1c).saturating_mul(2))),
                );
                let start = copy.secondary_bytes.len();
                for value in &table.u16_values_28 {
                    push_u16(&mut copy.secondary_bytes, *value);
                }
                pad_to(
                    &mut copy.secondary_bytes,
                    start.saturating_add(align4(usize::from(table.count_20).saturating_mul(2))),
                );
            }
        }
        let mut required_bytes = layout
            .second_offset
            .saturating_add(layout.total_bytes)
            .saturating_add(
                usize::try_from(layout.table_field_words)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(4),
            )
            .saturating_add(layout.param_entry_value1_bytes);
        if layout.param_entry_count > 1 {
            required_bytes = required_bytes.saturating_add(
                usize::try_from(layout.param_entry_count)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(8),
            );
        }
        copy.required_bytes = required_bytes;
        copy
    }
}

/// `m3LM` material list chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3MaterialList {
    /// Chunk version.
    pub version: u32,
    /// Header unknown word.
    pub unknown: u32,
    /// Record count from payload word 0.
    pub count: u32,
    /// Payload word 1.
    pub field1: u32,
    /// Nested `m3Ml` chunk offset in words from chunk start (payload word 3).
    pub nested_offset_words: u32,
    /// Nested typed `m3Ml` entry chunks.
    pub entries: Vec<Mtl3MaterialEntry>,
    /// Unrecognized nested chunks preserved in stream order.
    pub unknown_subchunks: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the last nested chunk.
    pub tail_bytes: Vec<u8>,
}

/// `m3SL` shader library chunk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mtl3ShaderLibrary {
    /// Chunk version.
    pub version: u32,
    /// Header unknown word.
    pub unknown: u32,
    /// Shader count from payload word 0.
    pub shader_count: u32,
    /// Payload word 1.
    pub field1: u32,
    /// Nested `m3SH` chunk offset in words from chunk start (payload word 2).
    pub nested_offset_words: u32,
    /// Parsed typed `m3SH` chunks with their nested records.
    pub shaders: Vec<Mtl3Shader>,
    /// Unrecognized nested chunks preserved in stream order.
    pub unknown_subchunks: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
    /// Unknown bytes after the last nested chunk.
    pub tail_bytes: Vec<u8>,
}

impl Mtl3Library {
    /// Parse a `.mtl3lib` container from bytes.
    ///
    /// # Errors
    ///
    /// Returns an error on truncated chunks, invalid offsets, or malformed
    /// `m3S2`/`m3M2` record arrays.
    pub fn parse(data: &[u8]) -> Result<Self, M3Error> {
        let mut library = Self::default();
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
            let version = cursor.read_u32()?;
            let size_words = cursor.read_u32()? as usize;
            let unknown = cursor.read_u32()?;
            let total_bytes =
                size_words
                    .checked_mul(4)
                    .ok_or_else(|| M3Error::InvalidChunkSize {
                        tag: tag_string(tag),
                        size: size_words,
                        offset,
                    })?;
            if total_bytes < 16 {
                return Err(M3Error::InvalidChunkSize {
                    tag: tag_string(tag),
                    size: total_bytes,
                    offset,
                });
            }
            let end = offset
                .checked_add(total_bytes)
                .ok_or_else(|| M3Error::InvalidChunkSize {
                    tag: tag_string(tag),
                    size: total_bytes,
                    offset,
                })?;
            if end > data.len() {
                return Err(M3Error::InvalidChunkSize {
                    tag: tag_string(tag),
                    size: total_bytes,
                    offset,
                });
            }
            let chunk_bytes = data
                .get(offset..end)
                .ok_or_else(|| M3Error::InvalidChunkSize {
                    tag: tag_string(tag),
                    size: total_bytes,
                    offset,
                })?;
            let payload = chunk_bytes.get(16..).unwrap_or_default();
            let chunk = match tag {
                MTL3_CHUNK_SHADERS => {
                    Mtl3Chunk::Shaders(parse_shader_set(version, unknown, chunk_bytes)?)
                }
                MTL3_CHUNK_MATERIALS => {
                    Mtl3Chunk::Materials(parse_material_set(version, unknown, chunk_bytes)?)
                }
                MTL3_CHUNK_LIST => {
                    Mtl3Chunk::List(parse_material_list(version, unknown, chunk_bytes)?)
                }
                MTL3_CHUNK_DATABASE => {
                    Mtl3Chunk::Database(parse_database(version, unknown, payload))
                }
                MTL3_CHUNK_SHADER_LIBRARY => {
                    Mtl3Chunk::ShaderLibrary(parse_shader_library(version, unknown, chunk_bytes)?)
                }
                _ => Mtl3Chunk::Unknown(Mtl3RawChunk {
                    tag,
                    version,
                    unknown,
                    payload: payload.to_vec(),
                }),
            };
            library.chunks.push(chunk);
            cursor.pos = end;
        }
        Ok(library)
    }

    /// First `m3S2` shader set, if present.
    #[must_use]
    pub fn shader_set(&self) -> Option<&Mtl3ShaderSet> {
        self.chunks.iter().find_map(|chunk| match chunk {
            Mtl3Chunk::Shaders(set) => Some(set),
            _ => None,
        })
    }

    /// First `m3M2` material set, if present.
    #[must_use]
    pub fn material_set(&self) -> Option<&Mtl3MaterialSet> {
        self.chunks.iter().find_map(|chunk| match chunk {
            Mtl3Chunk::Materials(set) => Some(set),
            _ => None,
        })
    }

    /// First `m3LM` material list, if present.
    #[must_use]
    pub fn material_list(&self) -> Option<&Mtl3MaterialList> {
        self.chunks.iter().find_map(|chunk| match chunk {
            Mtl3Chunk::List(list) => Some(list),
            _ => None,
        })
    }

    /// First `m3SL` shader library, if present.
    #[must_use]
    pub fn shader_library(&self) -> Option<&Mtl3ShaderLibrary> {
        self.chunks.iter().find_map(|chunk| match chunk {
            Mtl3Chunk::ShaderLibrary(library) => Some(library),
            _ => None,
        })
    }

    /// Texture file data IDs declared by `m3S2` records in record order.
    #[must_use]
    pub fn texture_file_data_ids(&self) -> Vec<Option<u32>> {
        self.shader_set().map_or_else(Vec::new, |set| {
            set.records
                .iter()
                .map(|record| record.texture_file_data_id)
                .collect()
        })
    }

    /// Serialize the full typed container back into `.mtl3lib` bytes.
    ///
    /// All known chunks are rewritten from their typed structures with
    /// recomputed offsets/sizes, unknown outer/nested chunks are preserved,
    /// and record/tail pointers are relocated for variable-size record arrays.
    ///
    /// # Errors
    ///
    /// Returns an error when a chunk field is inconsistent or a payload is not
    /// word-aligned.
    pub fn encode(&self) -> Result<Vec<u8>, M3Error> {
        let mut out = Vec::new();
        for chunk in &self.chunks {
            match chunk {
                Mtl3Chunk::Shaders(set) => out.extend_from_slice(&encode_shader_set(set)?),
                Mtl3Chunk::Materials(set) => out.extend_from_slice(&encode_material_set(set)?),
                Mtl3Chunk::Database(database) => {
                    out.extend_from_slice(&encode_database(database)?);
                }
                Mtl3Chunk::List(list) => out.extend_from_slice(&encode_material_list(list)?),
                Mtl3Chunk::ShaderLibrary(library) => {
                    out.extend_from_slice(&encode_shader_library(library)?);
                }
                Mtl3Chunk::Unknown(raw) => {
                    out.extend_from_slice(&wrap_mtl3_chunk(
                        raw.tag,
                        raw.version,
                        raw.unknown,
                        &raw.payload,
                    )?);
                }
            }
        }
        Ok(out)
    }
}

/// Editable `.mtl3lib` container that patches fixed-size binary fields in
/// place while re-validating the parsed library after each edit.
#[derive(Debug, Clone)]
pub struct Mtl3EditableLibrary {
    bytes: Vec<u8>,
    library: Mtl3Library,
}

impl Mtl3EditableLibrary {
    /// Parse a `.mtl3lib` container for binary field editing.
    ///
    /// # Errors
    ///
    /// Returns an error when the container cannot be parsed.
    pub fn parse(data: &[u8]) -> Result<Self, M3Error> {
        let library = Mtl3Library::parse(data)?;
        Ok(Self {
            bytes: data.to_vec(),
            library,
        })
    }

    /// Parsed library view.
    #[must_use]
    pub const fn library(&self) -> &Mtl3Library {
        &self.library
    }

    /// Current edited container bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    fn chunk_header(&self, tag: u32, ordinal: usize) -> Result<(usize, usize, u32), M3Error> {
        let mut offset = 0usize;
        let mut found = 0usize;
        while offset.saturating_add(16) <= self.bytes.len() {
            let tag_word =
                u32::from_le_bytes(self.bytes[offset..offset + 4].try_into().unwrap_or([0; 4]));
            let version = u32::from_le_bytes(
                self.bytes[offset + 4..offset + 8]
                    .try_into()
                    .unwrap_or([0; 4]),
            );
            let size_words = u32::from_le_bytes(
                self.bytes[offset + 8..offset + 12]
                    .try_into()
                    .unwrap_or([0; 4]),
            ) as usize;
            let total_bytes =
                size_words
                    .checked_mul(4)
                    .ok_or_else(|| M3Error::InvalidChunkSize {
                        tag: tag_string(tag_word),
                        size: size_words,
                        offset,
                    })?;
            if total_bytes < 16 || offset.saturating_add(total_bytes) > self.bytes.len() {
                return Err(M3Error::InvalidChunkSize {
                    tag: tag_string(tag_word),
                    size: total_bytes,
                    offset,
                });
            }
            if tag_word == tag {
                if found == ordinal {
                    return Ok((offset, total_bytes, version));
                }
                found += 1;
            }
            offset = offset.saturating_add(total_bytes);
        }
        Err(M3Error::InvalidIndex {
            index: ordinal,
            kind: format!("mtl3lib {} chunk", tag_string(tag)),
            count: found,
        })
    }

    fn read_u32(&self, offset: usize) -> Result<u32, M3Error> {
        let bytes = self
            .bytes
            .get(offset..offset + 4)
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(offset).unwrap_or(i64::MAX),
                len: self.bytes.len(),
            })?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap_or([0; 4])))
    }

    fn write_u32(&mut self, offset: usize, value: u32) -> Result<(), M3Error> {
        let len = self.bytes.len();
        let bytes =
            self.bytes
                .get_mut(offset..offset + 4)
                .ok_or_else(|| M3Error::InvalidOffset {
                    offset: i64::try_from(offset).unwrap_or(i64::MAX),
                    len,
                })?;
        bytes.copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn record_layout(
        &self,
        tag: u32,
        record_index: usize,
        max_version: u32,
        compact_words: usize,
        expanded_words: usize,
    ) -> Result<(usize, usize, usize), M3Error> {
        let (chunk_offset, chunk_bytes_len, version) = self.chunk_header(tag, 0)?;
        let record_count = self.read_u32(chunk_offset + 16)? as usize;
        let records_offset_words = self.read_u32(chunk_offset + 20)? as usize;
        if record_index >= record_count {
            return Err(M3Error::InvalidIndex {
                index: record_index,
                kind: format!("mtl3lib {} record", tag_string(tag)),
                count: record_count,
            });
        }
        let record_words = if version <= max_version {
            compact_words
        } else {
            expanded_words
        };
        let record_offset = chunk_offset
            .checked_add(records_offset_words.saturating_mul(4))
            .and_then(|value| value.checked_add(record_index.saturating_mul(record_words * 4)))
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(record_index).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            })?;
        if record_offset.saturating_add(record_words * 4)
            > chunk_offset.saturating_add(chunk_bytes_len)
        {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(record_offset).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            });
        }
        Ok((chunk_offset, record_offset, chunk_bytes_len))
    }

    fn commit(&mut self) -> Result<(), M3Error> {
        let library = Mtl3Library::parse(&self.bytes)?;
        self.library = library;
        Ok(())
    }

    /// Set one `m3S2` shader record's primary shader file data ID.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record indices or malformed bytes.
    pub fn set_shader_file_data_id(
        &mut self,
        record_index: usize,
        file_data_id: u32,
    ) -> Result<(), M3Error> {
        let (_, record_offset, _) = self.record_layout(
            MTL3_CHUNK_SHADERS,
            record_index,
            3,
            M3S2_COMPACT_RECORD_WORDS,
            M3S2_EXPANDED_RECORD_WORDS,
        )?;
        self.write_u32(record_offset + 16, file_data_id)?;
        self.commit()
    }

    /// Set one `m3S2` shader record's secondary resource file data ID.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record indices or malformed bytes.
    pub fn set_shader_secondary_file_data_id(
        &mut self,
        record_index: usize,
        file_data_id: u32,
    ) -> Result<(), M3Error> {
        let (_, record_offset, _) = self.record_layout(
            MTL3_CHUNK_SHADERS,
            record_index,
            3,
            M3S2_COMPACT_RECORD_WORDS,
            M3S2_EXPANDED_RECORD_WORDS,
        )?;
        self.write_u32(record_offset + 20, file_data_id)?;
        self.commit()
    }

    /// Set one `m3S2` shader record's flags word.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record indices or malformed bytes.
    pub fn set_shader_flags(&mut self, record_index: usize, flags: u32) -> Result<(), M3Error> {
        let (_, record_offset, _) = self.record_layout(
            MTL3_CHUNK_SHADERS,
            record_index,
            3,
            M3S2_COMPACT_RECORD_WORDS,
            M3S2_EXPANDED_RECORD_WORDS,
        )?;
        self.write_u32(record_offset + 24, flags)?;
        self.commit()
    }

    /// Set one `m3S2` shader record's referenced texture file data ID.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record indices, invalid texture array
    /// offsets, or malformed bytes.
    pub fn set_shader_texture_file_data_id(
        &mut self,
        record_index: usize,
        file_data_id: u32,
    ) -> Result<(), M3Error> {
        let (chunk_offset, record_offset, chunk_bytes_len) = self.record_layout(
            MTL3_CHUNK_SHADERS,
            record_index,
            3,
            M3S2_COMPACT_RECORD_WORDS,
            M3S2_EXPANDED_RECORD_WORDS,
        )?;
        let texture_offset_words = self.read_u32(record_offset + 38 * 4)? as usize;
        let texture_offset = chunk_offset
            .checked_add(texture_offset_words.saturating_mul(4))
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(texture_offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            })?;
        if texture_offset.saturating_add(4) > chunk_offset.saturating_add(chunk_bytes_len) {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(texture_offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            });
        }
        self.write_u32(texture_offset, file_data_id)?;
        self.commit()
    }

    /// Set one `m3M2` material uniform float word (`uniform_index * stride`).
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record/uniform indices, non-finite
    /// values, invalid data offsets, or malformed bytes.
    pub fn set_material_uniform_float(
        &mut self,
        record_index: usize,
        uniform_index: usize,
        value: f32,
    ) -> Result<(), M3Error> {
        if !value.is_finite() {
            return Err(M3Error::InvalidString(
                "mtl3lib uniform float must be finite".to_string(),
            ));
        }
        let (chunk_offset, record_offset, chunk_bytes_len) = self.record_layout(
            MTL3_CHUNK_MATERIALS,
            record_index,
            3,
            M3M2_COMPACT_RECORD_WORDS,
            M3M2_EXPANDED_RECORD_WORDS,
        )?;
        let uniform_count = self.read_u32(record_offset + 0x30)? as usize;
        let stride_words = self.read_u32(record_offset + 0x34)? as usize;
        if uniform_index >= uniform_count {
            return Err(M3Error::InvalidIndex {
                index: uniform_index,
                kind: "mtl3lib m3M2 uniform".to_string(),
                count: uniform_count,
            });
        }
        if stride_words == 0 {
            return Err(M3Error::InvalidString(
                "mtl3lib m3M2 uniform stride is zero".to_string(),
            ));
        }
        if stride_words < 3 {
            return Err(M3Error::InvalidString(
                "mtl3lib m3M2 float uniform stride must be at least 3 words".to_string(),
            ));
        }
        let data_offset_words = self.read_u32(record_offset + 0x3c)? as usize;
        let data_offset = chunk_offset
            .checked_add(data_offset_words.saturating_mul(4))
            .and_then(|offset| offset.checked_add(uniform_index.saturating_mul(stride_words * 4)))
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(data_offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            })?;
        let value_offset = data_offset
            .checked_add(8)
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(data_offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            })?;
        if value_offset.saturating_add(4) > chunk_offset.saturating_add(chunk_bytes_len) {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(data_offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            });
        }
        self.write_u32(value_offset, value.to_bits())?;
        self.commit()
    }

    fn relocate_word(word: u32, old_tail_start: usize, old_chunk_words: usize, delta: i64) -> u32 {
        let value = usize::try_from(word).unwrap_or(usize::MAX);
        if value >= old_tail_start && value < old_chunk_words {
            let shifted = i64::from(word).saturating_add(delta);
            u32::try_from(shifted).unwrap_or(word)
        } else {
            word
        }
    }

    fn rebuilt_record_bytes(
        tag: u32,
        version: u32,
        unknown: u32,
        records: &[Vec<u32>],
        records_offset_words: usize,
        extra_header_words: &[u32],
        tail_words: &[u32],
    ) -> Result<Vec<u8>, M3Error> {
        let record_word_total = records
            .iter()
            .try_fold(0usize, |total, record| total.checked_add(record.len()))
            .ok_or_else(|| M3Error::InvalidString("mtl3lib record size overflow".to_string()))?;
        let total_words = 4usize
            .checked_add(2)
            .and_then(|value| value.checked_add(extra_header_words.len()))
            .and_then(|value| value.checked_add(record_word_total))
            .and_then(|value| value.checked_add(tail_words.len()))
            .ok_or_else(|| M3Error::InvalidString("mtl3lib chunk size overflow".to_string()))?;
        let total_words_u32 = u32::try_from(total_words)
            .map_err(|_| M3Error::InvalidString("mtl3lib chunk exceeds 32-bit size".to_string()))?;
        let mut out = Vec::with_capacity(total_words * 4);
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&total_words_u32.to_le_bytes());
        out.extend_from_slice(&unknown.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(records.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        out.extend_from_slice(
            &u32::try_from(records_offset_words)
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        for word in extra_header_words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for record in records {
            for word in record {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        for word in tail_words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        Ok(out)
    }

    /// Duplicate one `m3S2` shader record, preserving unknown tail data and
    /// relocating its chunk-relative word pointers.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range source/insert indices or malformed
    /// chunk bytes.
    pub fn duplicate_shader_record(
        &mut self,
        source_index: usize,
        insert_index: usize,
    ) -> Result<(), M3Error> {
        let set = self
            .library
            .shader_set()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3S2".to_string()))?;
        if source_index >= set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: source_index,
                kind: "mtl3lib m3S2 record".to_string(),
                count: set.records.len(),
            });
        }
        if insert_index > set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: insert_index,
                kind: "mtl3lib m3S2 insert".to_string(),
                count: set.records.len() + 1,
            });
        }
        let mut records = set.records;
        let duplicate = records[source_index].clone();
        records.insert(insert_index, duplicate);
        self.rebuild_shader_chunk(&records)
    }

    /// Remove one `m3S2` shader record, preserving unknown tail data and
    /// relocating its chunk-relative word pointers.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range record index or malformed chunk
    /// bytes.
    pub fn remove_shader_record(&mut self, record_index: usize) -> Result<(), M3Error> {
        let set = self
            .library
            .shader_set()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3S2".to_string()))?;
        if record_index >= set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: record_index,
                kind: "mtl3lib m3S2 record".to_string(),
                count: set.records.len(),
            });
        }
        let mut records = set.records;
        records.remove(record_index);
        self.rebuild_shader_chunk(&records)
    }

    fn rebuild_shader_chunk(&mut self, records: &[Mtl3ShaderRecord]) -> Result<(), M3Error> {
        let (chunk_offset, old_bytes_len, version) = self.chunk_header(MTL3_CHUNK_SHADERS, 0)?;
        let old_chunk_words = old_bytes_len / 4;
        let old_count = self.read_u32(chunk_offset + 16)? as usize;
        let old_records_offset = self.read_u32(chunk_offset + 20)? as usize;
        let old_record_words = if version <= 3 {
            M3S2_COMPACT_RECORD_WORDS
        } else {
            M3S2_EXPANDED_RECORD_WORDS
        };
        let record_words = old_record_words;
        let old_tail_start =
            old_records_offset.saturating_add(old_count.saturating_mul(record_words));
        if old_tail_start > old_chunk_words || old_records_offset < 6 {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(old_records_offset).unwrap_or(i64::MAX),
                len: old_bytes_len,
            });
        }
        let old_chunk = self
            .bytes
            .get(chunk_offset..chunk_offset + old_bytes_len)
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(chunk_offset).unwrap_or(i64::MAX),
                len: self.bytes.len(),
            })?;
        let chunk_u32 = |word_index: usize| -> u32 {
            let byte = word_index * 4;
            old_chunk.get(byte..byte + 4).map_or(0, |bytes| {
                u32::from_le_bytes(bytes.try_into().unwrap_or([0; 4]))
            })
        };
        let mut extra_header_words = Vec::new();
        for word_index in 6..old_records_offset {
            extra_header_words.push(chunk_u32(word_index));
        }
        let new_tail_start =
            old_records_offset.saturating_add(records.len().saturating_mul(record_words));
        let delta = i64::try_from(new_tail_start)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(old_tail_start).unwrap_or(0));
        let mut tail_words = Vec::with_capacity(old_chunk_words.saturating_sub(old_tail_start));
        for word_index in old_tail_start..old_chunk_words {
            tail_words.push(Self::relocate_word(
                chunk_u32(word_index),
                old_tail_start,
                old_chunk_words,
                delta,
            ));
        }
        let mut record_words_out = Vec::with_capacity(records.len());
        for record in records {
            let mut words = vec![0u32; record_words];
            for (index, chunk) in record.prefix.as_chunks::<4>().0.iter().enumerate() {
                words[index] = u32::from_le_bytes(*chunk);
            }
            for (index, word) in record
                .raw_words
                .iter()
                .take(record_words.saturating_sub(4))
                .enumerate()
            {
                words[4 + index] = *word;
            }
            words[4] = record.shader_file_data_id;
            words[5] = record.secondary_file_data_id;
            words[6] = record.flags;
            words[7] = record.unknown0;
            if record_words > M3S2_COMPACT_RECORD_WORDS
                && let Some(value) = record.expanded_float
            {
                words[M3S2_COMPACT_RECORD_WORDS] = value.to_bits();
            }
            for word in &mut words {
                *word = Self::relocate_word(*word, old_tail_start, old_chunk_words, delta);
            }
            record_words_out.push(words);
        }
        let new_chunk = Self::rebuilt_record_bytes(
            MTL3_CHUNK_SHADERS,
            version,
            self.read_u32(chunk_offset + 12)?,
            &record_words_out,
            old_records_offset,
            &extra_header_words,
            &tail_words,
        )?;
        self.bytes
            .splice(chunk_offset..chunk_offset + old_bytes_len, new_chunk);
        self.commit()
    }

    /// Duplicate one `m3M2` material record, preserving unknown tail data and
    /// relocating its chunk-relative word pointers.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range source/insert indices or malformed
    /// chunk bytes.
    pub fn duplicate_material_record(
        &mut self,
        source_index: usize,
        insert_index: usize,
    ) -> Result<(), M3Error> {
        let set = self
            .library
            .material_set()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3M2".to_string()))?;
        if source_index >= set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: source_index,
                kind: "mtl3lib m3M2 record".to_string(),
                count: set.records.len(),
            });
        }
        if insert_index > set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: insert_index,
                kind: "mtl3lib m3M2 insert".to_string(),
                count: set.records.len() + 1,
            });
        }
        let mut records = set.records;
        let duplicate = records[source_index].clone();
        records.insert(insert_index, duplicate);
        self.rebuild_material_chunk(&records)
    }

    /// Remove one `m3M2` material record, preserving unknown tail data and
    /// relocating its chunk-relative word pointers.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range record index or malformed chunk
    /// bytes.
    pub fn remove_material_record(&mut self, record_index: usize) -> Result<(), M3Error> {
        let set = self
            .library
            .material_set()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3M2".to_string()))?;
        if record_index >= set.records.len() {
            return Err(M3Error::InvalidIndex {
                index: record_index,
                kind: "mtl3lib m3M2 record".to_string(),
                count: set.records.len(),
            });
        }
        let mut records = set.records;
        records.remove(record_index);
        self.rebuild_material_chunk(&records)
    }

    fn rebuild_material_chunk(&mut self, records: &[Mtl3MaterialRecord]) -> Result<(), M3Error> {
        let (chunk_offset, old_bytes_len, version) = self.chunk_header(MTL3_CHUNK_MATERIALS, 0)?;
        let old_chunk_words = old_bytes_len / 4;
        let old_count = self.read_u32(chunk_offset + 16)? as usize;
        let old_records_offset = self.read_u32(chunk_offset + 20)? as usize;
        let record_words = if version <= 3 {
            M3M2_COMPACT_RECORD_WORDS
        } else {
            M3M2_EXPANDED_RECORD_WORDS
        };
        let old_tail_start =
            old_records_offset.saturating_add(old_count.saturating_mul(record_words));
        if old_tail_start > old_chunk_words || old_records_offset < 6 {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(old_records_offset).unwrap_or(i64::MAX),
                len: old_bytes_len,
            });
        }
        let old_chunk = self
            .bytes
            .get(chunk_offset..chunk_offset + old_bytes_len)
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(chunk_offset).unwrap_or(i64::MAX),
                len: self.bytes.len(),
            })?;
        let chunk_u32 = |word_index: usize| -> u32 {
            let byte = word_index * 4;
            old_chunk.get(byte..byte + 4).map_or(0, |bytes| {
                u32::from_le_bytes(bytes.try_into().unwrap_or([0; 4]))
            })
        };
        let mut extra_header_words = Vec::new();
        for word_index in 6..old_records_offset {
            extra_header_words.push(chunk_u32(word_index));
        }
        let new_tail_start =
            old_records_offset.saturating_add(records.len().saturating_mul(record_words));
        let delta = i64::try_from(new_tail_start)
            .unwrap_or(i64::MAX)
            .saturating_sub(i64::try_from(old_tail_start).unwrap_or(0));
        let mut tail_words = Vec::with_capacity(old_chunk_words.saturating_sub(old_tail_start));
        for word_index in old_tail_start..old_chunk_words {
            tail_words.push(Self::relocate_word(
                chunk_u32(word_index),
                old_tail_start,
                old_chunk_words,
                delta,
            ));
        }
        let mut record_words_out = Vec::with_capacity(records.len());
        for record in records {
            let mut words = vec![0u32; record_words];
            for (index, chunk) in record.guid.as_chunks::<4>().0.iter().enumerate() {
                words[index] = u32::from_le_bytes(*chunk);
            }
            for (index, word) in record
                .raw_words
                .iter()
                .take(record_words.saturating_sub(4))
                .enumerate()
            {
                words[4 + index] = *word;
            }
            for word in &mut words {
                *word = Self::relocate_word(*word, old_tail_start, old_chunk_words, delta);
            }
            record_words_out.push(words);
        }
        let new_chunk = Self::rebuilt_record_bytes(
            MTL3_CHUNK_MATERIALS,
            version,
            self.read_u32(chunk_offset + 12)?,
            &record_words_out,
            old_records_offset,
            &extra_header_words,
            &tail_words,
        )?;
        self.bytes
            .splice(chunk_offset..chunk_offset + old_bytes_len, new_chunk);
        self.commit()
    }

    fn replace_outer_chunk(&mut self, tag: u32, new_chunk: Vec<u8>) -> Result<(), M3Error> {
        let (offset, total_bytes, _) = self.chunk_header(tag, 0)?;
        self.bytes.splice(offset..offset + total_bytes, new_chunk);
        self.commit()
    }

    fn edit_material_list(
        &mut self,
        edit: impl FnOnce(&mut Mtl3MaterialList) -> Result<(), M3Error>,
    ) -> Result<(), M3Error> {
        let mut list = self
            .library
            .material_list()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3LM".to_string()))?;
        edit(&mut list)?;
        let bytes = encode_material_list(&list)?;
        self.replace_outer_chunk(MTL3_CHUNK_LIST, bytes)
    }

    fn edit_shader_library(
        &mut self,
        edit: impl FnOnce(&mut Mtl3ShaderLibrary) -> Result<(), M3Error>,
    ) -> Result<(), M3Error> {
        let mut library = self
            .library
            .shader_library()
            .cloned()
            .ok_or_else(|| M3Error::MissingChunk("m3SL".to_string()))?;
        edit(&mut library)?;
        let bytes = encode_shader_library(&library)?;
        self.replace_outer_chunk(MTL3_CHUNK_SHADER_LIBRARY, bytes)
    }

    fn material_list_definition_mut(
        list: &mut Mtl3MaterialList,
        entry_index: usize,
        definition_index: usize,
    ) -> Result<&mut Mtl3MaterialDefinition, M3Error> {
        let entry_count = list.entries.len();
        let entry = list
            .entries
            .get_mut(entry_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: entry_index,
                kind: "mtl3lib m3LM entry".to_string(),
                count: entry_count,
            })?;
        let count = entry.definitions.len();
        entry
            .definitions
            .get_mut(definition_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: definition_index,
                kind: "mtl3lib m3MD definition".to_string(),
                count,
            })
    }

    fn shader_library_definition_mut(
        library: &mut Mtl3ShaderLibrary,
        shader_index: usize,
        definition_index: usize,
    ) -> Result<&mut Mtl3MaterialDefinition, M3Error> {
        let shader_count = library.shaders.len();
        let shader =
            library
                .shaders
                .get_mut(shader_index)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: shader_index,
                    kind: "mtl3lib m3SL shader".to_string(),
                    count: shader_count,
                })?;
        let count = shader.definitions.len();
        shader
            .definitions
            .get_mut(definition_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: definition_index,
                kind: "mtl3lib m3MD definition".to_string(),
                count,
            })
    }

    fn edit_definition(
        &mut self,
        target: Mtl3DefinitionTarget,
        edit: impl FnOnce(&mut Mtl3MaterialDefinition) -> Result<(), M3Error>,
    ) -> Result<(), M3Error> {
        match target {
            Mtl3DefinitionTarget::MaterialList {
                entry_index,
                definition_index,
            } => self.edit_material_list(move |list| {
                let definition =
                    Self::material_list_definition_mut(list, entry_index, definition_index)?;
                edit(definition)
            }),
            Mtl3DefinitionTarget::ShaderLibrary {
                shader_index,
                definition_index,
            } => self.edit_shader_library(move |library| {
                let definition =
                    Self::shader_library_definition_mut(library, shader_index, definition_index)?;
                edit(definition)
            }),
        }
    }

    /// Add one primary keyed `m3MD` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target, malformed library bytes, or
    /// count overflow.
    pub fn add_material_definition_primary_entry(
        &mut self,
        target: Mtl3DefinitionTarget,
        key: u64,
        value_u16: u16,
        value_u32: u32,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            definition.u64_keys_20.push(key);
            definition.u16_values_20.push(value_u16);
            definition.u32_values_20.push(value_u32);
            definition.field_20 = u32::try_from(definition.u64_keys_20.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3MD primary count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Replace values for one primary keyed `m3MD` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target or entry index.
    pub fn set_material_definition_primary_values(
        &mut self,
        target: Mtl3DefinitionTarget,
        entry_index: usize,
        value_u16: u16,
        value_u32: u32,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            let count = usize::try_from(definition.field_20).unwrap_or(usize::MAX);
            if entry_index >= count
                || entry_index >= definition.u16_values_20.len()
                || entry_index >= definition.u32_values_20.len()
            {
                return Err(M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3MD primary entry".to_string(),
                    count: count.min(definition.u16_values_20.len()),
                });
            }
            definition.u16_values_20[entry_index] = value_u16;
            definition.u32_values_20[entry_index] = value_u32;
            Ok(())
        })
    }

    /// Remove one primary keyed `m3MD` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target or entry index.
    pub fn remove_material_definition_primary_entry(
        &mut self,
        target: Mtl3DefinitionTarget,
        entry_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            let count = usize::try_from(definition.field_20).unwrap_or(usize::MAX);
            if entry_index >= count
                || entry_index >= definition.u64_keys_20.len()
                || entry_index >= definition.u16_values_20.len()
                || entry_index >= definition.u32_values_20.len()
            {
                return Err(M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3MD primary entry".to_string(),
                    count: count.min(definition.u64_keys_20.len()),
                });
            }
            definition.u64_keys_20.remove(entry_index);
            definition.u16_values_20.remove(entry_index);
            definition.u32_values_20.remove(entry_index);
            definition.field_20 = u32::try_from(definition.u64_keys_20.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3MD primary count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Set an `m3MD` definition's flags/scalar word (`field_50`).
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target or malformed bytes.
    pub fn set_material_definition_flags(
        &mut self,
        target: Mtl3DefinitionTarget,
        flags: u32,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            definition.field_50 = flags;
            Ok(())
        })
    }

    /// Append one secondary keyed `m3MD` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target or count overflow.
    pub fn add_material_definition_secondary(
        &mut self,
        target: Mtl3DefinitionTarget,
        key: u64,
        value: u32,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            definition.u64_keys_38.push(key);
            definition.u32_values_38.push(value);
            definition.field_38 = u32::try_from(definition.u64_keys_38.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3MD secondary count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Append one tertiary keyed `m3MD` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target or count overflow.
    pub fn add_material_definition_tertiary(
        &mut self,
        target: Mtl3DefinitionTarget,
        key: u64,
        value: u32,
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            definition.u64_keys_44.push(key);
            definition.u32_values_44.push(value);
            definition.field_44 = u32::try_from(definition.u64_keys_44.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3MD tertiary count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Replace an `m3MD` definition's raw blob.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid target, blob length overflow, or
    /// malformed bytes.
    pub fn set_material_definition_blob(
        &mut self,
        target: Mtl3DefinitionTarget,
        blob: &[u8],
    ) -> Result<(), M3Error> {
        self.edit_definition(target, |definition| {
            definition.field_24 = u32::try_from(blob.len())
                .map_err(|_| M3Error::InvalidString("mtl3lib m3MD blob too large".to_string()))?;
            definition.bytes_24 = blob.to_vec();
            Ok(())
        })
    }

    fn validate_nested_chunk(chunk: &Mtl3NestedChunk) -> Result<(), M3Error> {
        if chunk.tag == 0 {
            return Err(M3Error::InvalidString(
                "mtl3lib nested chunk tag must be non-zero".to_string(),
            ));
        }
        Ok(())
    }

    /// Insert one arbitrary nested chunk into an `m3SH` shader's unknown
    /// subchunk list.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid shader/insert index or zero tag.
    pub fn insert_shader_unknown_subchunk(
        &mut self,
        shader_index: usize,
        insert_index: usize,
        chunk: Mtl3NestedChunk,
    ) -> Result<(), M3Error> {
        Self::validate_nested_chunk(&chunk)?;
        self.edit_shader(shader_index, move |shader| {
            if insert_index > shader.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SH unknown subchunk insert".to_string(),
                    count: shader.unknown_subchunks.len() + 1,
                });
            }
            shader.unknown_subchunks.insert(insert_index, chunk);
            Ok(())
        })
    }

    /// Remove one unknown subchunk from an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range shader/subchunk index.
    pub fn remove_shader_unknown_subchunk(
        &mut self,
        shader_index: usize,
        subchunk_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if subchunk_index >= shader.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: subchunk_index,
                    kind: "mtl3lib m3SH unknown subchunk".to_string(),
                    count: shader.unknown_subchunks.len(),
                });
            }
            shader.unknown_subchunks.remove(subchunk_index);
            Ok(())
        })
    }

    /// Insert one arbitrary nested chunk into an `m3LM` material list.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid insert index or zero tag.
    pub fn insert_material_list_unknown_subchunk(
        &mut self,
        insert_index: usize,
        chunk: Mtl3NestedChunk,
    ) -> Result<(), M3Error> {
        Self::validate_nested_chunk(&chunk)?;
        self.edit_material_list(move |list| {
            if insert_index > list.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3LM unknown subchunk insert".to_string(),
                    count: list.unknown_subchunks.len() + 1,
                });
            }
            list.unknown_subchunks.insert(insert_index, chunk);
            Ok(())
        })
    }

    /// Remove one unknown nested chunk from an `m3LM` material list.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range subchunk index.
    pub fn remove_material_list_unknown_subchunk(
        &mut self,
        subchunk_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_material_list(move |list| {
            if subchunk_index >= list.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: subchunk_index,
                    kind: "mtl3lib m3LM unknown subchunk".to_string(),
                    count: list.unknown_subchunks.len(),
                });
            }
            list.unknown_subchunks.remove(subchunk_index);
            Ok(())
        })
    }

    /// Insert one arbitrary nested chunk into an `m3Ml` material entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid entry/insert index or zero tag.
    pub fn insert_material_entry_unknown_subchunk(
        &mut self,
        entry_index: usize,
        insert_index: usize,
        chunk: Mtl3NestedChunk,
    ) -> Result<(), M3Error> {
        Self::validate_nested_chunk(&chunk)?;
        self.edit_material_list(move |list| {
            let entry_count = list.entries.len();
            let entry = list
                .entries
                .get_mut(entry_index)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3Ml entry".to_string(),
                    count: entry_count,
                })?;
            if insert_index > entry.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3Ml unknown subchunk insert".to_string(),
                    count: entry.unknown_subchunks.len() + 1,
                });
            }
            entry.unknown_subchunks.insert(insert_index, chunk);
            Ok(())
        })
    }

    /// Remove one unknown nested chunk from an `m3Ml` material entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range entry/subchunk index.
    pub fn remove_material_entry_unknown_subchunk(
        &mut self,
        entry_index: usize,
        subchunk_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_material_list(move |list| {
            let entry_count = list.entries.len();
            let entry = list
                .entries
                .get_mut(entry_index)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3Ml entry".to_string(),
                    count: entry_count,
                })?;
            if subchunk_index >= entry.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: subchunk_index,
                    kind: "mtl3lib m3Ml unknown subchunk".to_string(),
                    count: entry.unknown_subchunks.len(),
                });
            }
            entry.unknown_subchunks.remove(subchunk_index);
            Ok(())
        })
    }

    /// Rewrite the entire container from the typed library view and
    /// revalidate the resulting bytes.
    ///
    /// # Errors
    ///
    /// Returns an error when any typed chunk cannot be encoded or reparsed.
    pub fn rewrite_full(&mut self) -> Result<(), M3Error> {
        let bytes = self.library.encode()?;
        let library = Mtl3Library::parse(&bytes)?;
        self.bytes = bytes;
        self.library = library;
        Ok(())
    }

    /// Insert one arbitrary nested chunk into an `m3SL` shader library.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid insert index or zero tag.
    pub fn insert_shader_library_unknown_subchunk(
        &mut self,
        insert_index: usize,
        chunk: Mtl3NestedChunk,
    ) -> Result<(), M3Error> {
        Self::validate_nested_chunk(&chunk)?;
        self.edit_shader_library(move |library| {
            if insert_index > library.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SL unknown subchunk insert".to_string(),
                    count: library.unknown_subchunks.len() + 1,
                });
            }
            library.unknown_subchunks.insert(insert_index, chunk);
            Ok(())
        })
    }

    /// Remove one unknown nested chunk from an `m3SL` shader library.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range subchunk index.
    pub fn remove_shader_library_unknown_subchunk(
        &mut self,
        subchunk_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader_library(move |library| {
            if subchunk_index >= library.unknown_subchunks.len() {
                return Err(M3Error::InvalidIndex {
                    index: subchunk_index,
                    kind: "mtl3lib m3SL unknown subchunk".to_string(),
                    count: library.unknown_subchunks.len(),
                });
            }
            library.unknown_subchunks.remove(subchunk_index);
            Ok(())
        })
    }

    /// Insert one typed `m3SP` parameter chunk into an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid shader/insert index.
    pub fn insert_shader_param(
        &mut self,
        shader_index: usize,
        insert_index: usize,
        param: Mtl3ShaderParam,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if insert_index > shader.params.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SH param insert".to_string(),
                    count: shader.params.len() + 1,
                });
            }
            shader.params.insert(insert_index, param);
            Ok(())
        })
    }

    /// Remove one typed `m3SP` parameter chunk from an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range shader/param index.
    pub fn remove_shader_param(
        &mut self,
        shader_index: usize,
        param_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if param_index >= shader.params.len() {
                return Err(M3Error::InvalidIndex {
                    index: param_index,
                    kind: "mtl3lib m3SP parameter".to_string(),
                    count: shader.params.len(),
                });
            }
            shader.params.remove(param_index);
            Ok(())
        })
    }

    /// Insert one typed `m3SS`/`m3ST` table chunk into an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid shader/insert index or table tag.
    pub fn insert_shader_table(
        &mut self,
        shader_index: usize,
        insert_index: usize,
        table: Mtl3ShaderTable,
    ) -> Result<(), M3Error> {
        if table.tag != MTL3_NESTED_SHADER_STREAM && table.tag != MTL3_NESTED_SHADER_TABLE {
            return Err(M3Error::InvalidString(
                "mtl3lib table tag must be m3SS or m3ST".to_string(),
            ));
        }
        self.edit_shader(shader_index, move |shader| {
            if insert_index > shader.tables.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SH table insert".to_string(),
                    count: shader.tables.len() + 1,
                });
            }
            shader.tables.insert(insert_index, table);
            Ok(())
        })
    }

    /// Remove one typed `m3SS`/`m3ST` table chunk from an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range shader/table index.
    pub fn remove_shader_table(
        &mut self,
        shader_index: usize,
        table_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if table_index >= shader.tables.len() {
                return Err(M3Error::InvalidIndex {
                    index: table_index,
                    kind: "mtl3lib m3SS/m3ST table".to_string(),
                    count: shader.tables.len(),
                });
            }
            shader.tables.remove(table_index);
            Ok(())
        })
    }

    /// Insert one typed `m3MD` definition chunk into an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid shader/insert index.
    pub fn insert_shader_definition(
        &mut self,
        shader_index: usize,
        insert_index: usize,
        definition: Mtl3MaterialDefinition,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if insert_index > shader.definitions.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SH definition insert".to_string(),
                    count: shader.definitions.len() + 1,
                });
            }
            shader.definitions.insert(insert_index, definition);
            Ok(())
        })
    }

    /// Remove one typed `m3MD` definition chunk from an `m3SH` shader.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range shader/definition index.
    pub fn remove_shader_definition(
        &mut self,
        shader_index: usize,
        definition_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            if definition_index >= shader.definitions.len() {
                return Err(M3Error::InvalidIndex {
                    index: definition_index,
                    kind: "mtl3lib m3SH definition".to_string(),
                    count: shader.definitions.len(),
                });
            }
            shader.definitions.remove(definition_index);
            Ok(())
        })
    }

    /// Insert one typed `m3MD` definition chunk into an `m3LM` material
    /// entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid entry/insert index.
    pub fn insert_material_entry_definition(
        &mut self,
        entry_index: usize,
        insert_index: usize,
        definition: Mtl3MaterialDefinition,
    ) -> Result<(), M3Error> {
        self.edit_material_list(move |list| {
            let entry_count = list.entries.len();
            let entry = list
                .entries
                .get_mut(entry_index)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3LM entry".to_string(),
                    count: entry_count,
                })?;
            if insert_index > entry.definitions.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3Ml definition insert".to_string(),
                    count: entry.definitions.len() + 1,
                });
            }
            entry.definitions.insert(insert_index, definition);
            Ok(())
        })
    }

    /// Remove one typed `m3MD` definition chunk from an `m3LM` material
    /// entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range entry/definition index.
    pub fn remove_material_entry_definition(
        &mut self,
        entry_index: usize,
        definition_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_material_list(move |list| {
            let entry_count = list.entries.len();
            let entry = list
                .entries
                .get_mut(entry_index)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3LM entry".to_string(),
                    count: entry_count,
                })?;
            if definition_index >= entry.definitions.len() {
                return Err(M3Error::InvalidIndex {
                    index: definition_index,
                    kind: "mtl3lib m3Ml definition".to_string(),
                    count: entry.definitions.len(),
                });
            }
            entry.definitions.remove(definition_index);
            Ok(())
        })
    }

    fn raw_chunk_bytes(
        tag: u32,
        version: u32,
        unknown: u32,
        payload: &[u8],
    ) -> Result<Vec<u8>, M3Error> {
        if tag == 0 {
            return Err(M3Error::InvalidString(
                "mtl3lib chunk tag must be non-zero".to_string(),
            ));
        }
        let mut payload = payload.to_vec();
        align_mtl3_payload(&mut payload);
        wrap_mtl3_chunk(tag, version, unknown, &payload)
    }

    /// Append one arbitrary raw outer chunk to the container.
    ///
    /// # Errors
    ///
    /// Returns an error for a zero tag, chunk-size overflow, or malformed
    /// resulting library bytes.
    pub fn append_raw_chunk(
        &mut self,
        tag: u32,
        version: u32,
        unknown: u32,
        payload: &[u8],
    ) -> Result<(), M3Error> {
        let chunk = Self::raw_chunk_bytes(tag, version, unknown, payload)?;
        self.bytes.extend_from_slice(&chunk);
        self.commit()
    }

    /// Insert one arbitrary raw outer chunk at a chunk boundary.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range chunk index, zero tag, or malformed
    /// resulting library bytes.
    pub fn insert_raw_chunk(
        &mut self,
        chunk_index: usize,
        tag: u32,
        version: u32,
        unknown: u32,
        payload: &[u8],
    ) -> Result<(), M3Error> {
        let chunk = Self::raw_chunk_bytes(tag, version, unknown, payload)?;
        let mut offset = 0usize;
        let mut current = 0usize;
        while offset.saturating_add(16) <= self.bytes.len() {
            if current == chunk_index {
                break;
            }
            let size_words = u32::from_le_bytes(
                self.bytes
                    .get(offset + 8..offset + 12)
                    .ok_or_else(|| M3Error::Truncated {
                        offset,
                        needed: 16,
                        available: self.bytes.len().saturating_sub(offset),
                    })?
                    .try_into()
                    .unwrap_or([0; 4]),
            ) as usize;
            let total_bytes = size_words.checked_mul(4).ok_or_else(|| {
                let tag_word =
                    u32::from_le_bytes(self.bytes[offset..offset + 4].try_into().unwrap_or([0; 4]));
                M3Error::InvalidChunkSize {
                    tag: tag_string(tag_word),
                    size: size_words,
                    offset,
                }
            })?;
            if total_bytes < 16 || offset.saturating_add(total_bytes) > self.bytes.len() {
                return Err(M3Error::InvalidChunkSize {
                    tag: "chunk".to_string(),
                    size: total_bytes,
                    offset,
                });
            }
            offset = offset.saturating_add(total_bytes);
            current = current.saturating_add(1);
        }
        if current != chunk_index {
            return Err(M3Error::InvalidIndex {
                index: chunk_index,
                kind: "mtl3lib chunk insert".to_string(),
                count: current + 1,
            });
        }
        self.bytes.splice(offset..offset, chunk);
        self.commit()
    }

    /// Remove one outer chunk identified by tag and ordinal among matching
    /// chunks.
    ///
    /// # Errors
    ///
    /// Returns an error when no matching chunk exists or malformed bytes remain.
    pub fn remove_raw_chunk(&mut self, tag: u32, ordinal: usize) -> Result<(), M3Error> {
        let (offset, total_bytes, _) = self.chunk_header(tag, ordinal)?;
        self.bytes.splice(offset..offset + total_bytes, []);
        self.commit()
    }

    /// Duplicate one `m3LM` material-list entry, including nested `m3MD`
    /// definitions.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range indices or malformed bytes.
    pub fn duplicate_material_list_entry(
        &mut self,
        source_index: usize,
        insert_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_material_list(|list| {
            if source_index >= list.entries.len() {
                return Err(M3Error::InvalidIndex {
                    index: source_index,
                    kind: "mtl3lib m3LM entry".to_string(),
                    count: list.entries.len(),
                });
            }
            if insert_index > list.entries.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3LM insert".to_string(),
                    count: list.entries.len() + 1,
                });
            }
            let entry = list.entries[source_index].clone();
            list.entries.insert(insert_index, entry);
            Ok(())
        })
    }

    /// Remove one `m3LM` material-list entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index or malformed bytes.
    pub fn remove_material_list_entry(&mut self, entry_index: usize) -> Result<(), M3Error> {
        self.edit_material_list(|list| {
            if entry_index >= list.entries.len() {
                return Err(M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3LM entry".to_string(),
                    count: list.entries.len(),
                });
            }
            list.entries.remove(entry_index);
            Ok(())
        })
    }

    fn edit_shader(
        &mut self,
        shader_index: usize,
        edit: impl FnOnce(&mut Mtl3Shader) -> Result<(), M3Error>,
    ) -> Result<(), M3Error> {
        self.edit_shader_library(|library| {
            let count = library.shaders.len();
            let shader =
                library
                    .shaders
                    .get_mut(shader_index)
                    .ok_or_else(|| M3Error::InvalidIndex {
                        index: shader_index,
                        kind: "mtl3lib m3SL shader".to_string(),
                        count,
                    })?;
            edit(shader)
        })
    }

    fn shader_param_entry_mut(
        shader: &mut Mtl3Shader,
        param_index: usize,
        entry_index: usize,
    ) -> Result<&mut Mtl3ShaderParamEntry, M3Error> {
        let param_count = shader.params.len();
        let param = shader
            .params
            .get_mut(param_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: param_index,
                kind: "mtl3lib m3SP parameter".to_string(),
                count: param_count,
            })?;
        let entry_count = param.entries.len();
        param
            .entries
            .get_mut(entry_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: entry_index,
                kind: "mtl3lib m3SP parameter entry".to_string(),
                count: entry_count,
            })
    }

    fn shader_table_mut(
        shader: &mut Mtl3Shader,
        table_index: usize,
    ) -> Result<&mut Mtl3ShaderTable, M3Error> {
        let count = shader.tables.len();
        shader
            .tables
            .get_mut(table_index)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: table_index,
                kind: "mtl3lib m3SS/m3ST table".to_string(),
                count,
            })
    }

    /// Replace one `m3SH` shader's fixed scalar fields.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range shader index or malformed bytes.
    pub fn set_shader_fields(
        &mut self,
        shader_index: usize,
        field_10: u32,
        field_14: u32,
        field_18: u64,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            shader.field_10 = field_10;
            shader.field_14 = field_14;
            shader.field_18 = field_18;
            Ok(())
        })
    }

    /// Replace one `m3SP` parameter entry's three arrays and count word.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range indices, mismatched array lengths, or
    /// malformed bytes.
    pub fn set_shader_param_entry_arrays(
        &mut self,
        shader_index: usize,
        param_index: usize,
        entry_index: usize,
        u64_values: &[u64],
        u16_values: &[u16],
        u32_values: &[u32],
    ) -> Result<(), M3Error> {
        if u64_values.len() != u16_values.len() || u64_values.len() != u32_values.len() {
            return Err(M3Error::InvalidBufferLength {
                field: "m3SP entry arrays".to_string(),
                format: "equal lengths".to_string(),
                len: u64_values.len(),
            });
        }
        let value0 = u32::try_from(u64_values.len())
            .map_err(|_| M3Error::InvalidString("mtl3lib m3SP entry array too long".to_string()))?;
        let u64_values = u64_values.to_vec();
        let u16_values = u16_values.to_vec();
        let u32_values = u32_values.to_vec();
        self.edit_shader(shader_index, move |shader| {
            let entry = Self::shader_param_entry_mut(shader, param_index, entry_index)?;
            entry.value0 = value0;
            entry.u64_values = u64_values;
            entry.u16_values = u16_values;
            entry.u32_values = u32_values;
            Ok(())
        })
    }

    /// Replace one `m3SP` parameter entry's scalar words and resize its arrays
    /// to `value0`.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range indices, excessive counts, or
    /// malformed bytes.
    pub fn set_shader_param_entry_scalars(
        &mut self,
        shader_index: usize,
        param_index: usize,
        entry_index: usize,
        value0: u32,
        value1: u32,
        reserved: u32,
    ) -> Result<(), M3Error> {
        let count = usize::try_from(value0)
            .ok()
            .filter(|count| *count <= 1_000_000)
            .ok_or_else(|| {
                M3Error::InvalidString("mtl3lib m3SP entry count too large".to_string())
            })?;
        self.edit_shader(shader_index, move |shader| {
            let entry = Self::shader_param_entry_mut(shader, param_index, entry_index)?;
            entry.value0 = value0;
            entry.value1 = value1;
            entry.reserved = reserved;
            entry.u64_values.resize(count, 0);
            entry.u16_values.resize(count, 0);
            entry.u32_values.resize(count, 0);
            Ok(())
        })
    }

    /// Replace one `m3SP` parameter's first auxiliary u16 array and `field_14`.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index, count overflow, or malformed
    /// bytes.
    pub fn set_shader_param_aux0_values(
        &mut self,
        shader_index: usize,
        param_index: usize,
        values: &[u16],
    ) -> Result<(), M3Error> {
        let field_14 = u16::try_from(values.len())
            .map_err(|_| M3Error::InvalidString("mtl3lib m3SP aux0 too long".to_string()))?;
        let values = values.to_vec();
        self.edit_shader(shader_index, move |shader| {
            let param_count = shader.params.len();
            let param =
                shader
                    .params
                    .get_mut(param_index)
                    .ok_or_else(|| M3Error::InvalidIndex {
                        index: param_index,
                        kind: "mtl3lib m3SP parameter".to_string(),
                        count: param_count,
                    })?;
            param.field_14 = field_14;
            param.aux0_values = values;
            Ok(())
        })
    }

    /// Replace one `m3SP` parameter's second auxiliary u16 array and
    /// `field_18`.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index, count overflow, or malformed
    /// bytes.
    pub fn set_shader_param_aux1_values(
        &mut self,
        shader_index: usize,
        param_index: usize,
        values: &[u16],
    ) -> Result<(), M3Error> {
        let field_18 = u16::try_from(values.len())
            .map_err(|_| M3Error::InvalidString("mtl3lib m3SP aux1 too long".to_string()))?;
        let values = values.to_vec();
        self.edit_shader(shader_index, move |shader| {
            let param_count = shader.params.len();
            let param =
                shader
                    .params
                    .get_mut(param_index)
                    .ok_or_else(|| M3Error::InvalidIndex {
                        index: param_index,
                        kind: "mtl3lib m3SP parameter".to_string(),
                        count: param_count,
                    })?;
            param.field_18 = field_18;
            param.aux1_values = values;
            Ok(())
        })
    }

    /// Append one `m3SP` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index, inconsistent entry array
    /// lengths, or malformed bytes.
    pub fn add_shader_param_entry(
        &mut self,
        shader_index: usize,
        param_index: usize,
        entry: Mtl3ShaderParamEntry,
    ) -> Result<(), M3Error> {
        let count = usize::try_from(entry.value0).unwrap_or(usize::MAX);
        if entry.u64_values.len() != count
            || entry.u16_values.len() != count
            || entry.u32_values.len() != count
        {
            return Err(M3Error::InvalidBufferLength {
                field: "m3SP parameter entry".to_string(),
                format: "value0".to_string(),
                len: entry.u64_values.len(),
            });
        }
        self.edit_shader(shader_index, move |shader| {
            let param_count = shader.params.len();
            let param =
                shader
                    .params
                    .get_mut(param_index)
                    .ok_or_else(|| M3Error::InvalidIndex {
                        index: param_index,
                        kind: "mtl3lib m3SP parameter".to_string(),
                        count: param_count,
                    })?;
            param.entries.push(entry);
            param.entry_count = u32::try_from(param.entries.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3SP entry count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Remove one `m3SP` parameter entry.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index or malformed bytes.
    pub fn remove_shader_param_entry(
        &mut self,
        shader_index: usize,
        param_index: usize,
        entry_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            let param_count = shader.params.len();
            let param =
                shader
                    .params
                    .get_mut(param_index)
                    .ok_or_else(|| M3Error::InvalidIndex {
                        index: param_index,
                        kind: "mtl3lib m3SP parameter".to_string(),
                        count: param_count,
                    })?;
            if entry_index >= param.entries.len() {
                return Err(M3Error::InvalidIndex {
                    index: entry_index,
                    kind: "mtl3lib m3SP parameter entry".to_string(),
                    count: param.entries.len(),
                });
            }
            param.entries.remove(entry_index);
            param.entry_count = u32::try_from(param.entries.len()).map_err(|_| {
                M3Error::InvalidString("mtl3lib m3SP entry count overflow".to_string())
            })?;
            Ok(())
        })
    }

    /// Replace one `m3SS`/`m3ST` table's arrays and count fields.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index, count overflow, or malformed
    /// bytes.
    pub fn set_shader_table_arrays(
        &mut self,
        shader_index: usize,
        table_index: usize,
        u64_values: &[u64],
        u16_values_24: &[u16],
        u16_values_28: &[u16],
    ) -> Result<(), M3Error> {
        let field_10 = u32::try_from(u64_values.len()).map_err(|_| {
            M3Error::InvalidString("mtl3lib m3SS/m3ST field_10 too long".to_string())
        })?;
        let count24 = u16::try_from(u16_values_24.len()).map_err(|_| {
            M3Error::InvalidString("mtl3lib m3SS/m3ST count_1c too long".to_string())
        })?;
        let count28 = u16::try_from(u16_values_28.len()).map_err(|_| {
            M3Error::InvalidString("mtl3lib m3SS/m3ST count_20 too long".to_string())
        })?;
        let u64_values = u64_values.to_vec();
        let u16_values_24 = u16_values_24.to_vec();
        let u16_values_28 = u16_values_28.to_vec();
        self.edit_shader(shader_index, move |shader| {
            let table = Self::shader_table_mut(shader, table_index)?;
            table.field_10 = field_10;
            table.count_1c = count24;
            table.count_20 = count28;
            table.u64_values_14 = u64_values;
            table.u16_values_24 = u16_values_24;
            table.u16_values_28 = u16_values_28;
            Ok(())
        })
    }

    /// Replace one `m3SS`/`m3ST` table's scalar `field_18`.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index or malformed bytes.
    pub fn set_shader_table_field18(
        &mut self,
        shader_index: usize,
        table_index: usize,
        field_18: u32,
    ) -> Result<(), M3Error> {
        self.edit_shader(shader_index, move |shader| {
            let table = Self::shader_table_mut(shader, table_index)?;
            table.field_18 = field_18;
            Ok(())
        })
    }

    /// Duplicate one `m3SL` shader chunk, including nested `m3SP`/`m3SS`/
    /// `m3ST`/`m3MD` chunks.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range indices or malformed bytes.
    pub fn duplicate_shader_library_shader(
        &mut self,
        source_index: usize,
        insert_index: usize,
    ) -> Result<(), M3Error> {
        self.edit_shader_library(|library| {
            if source_index >= library.shaders.len() {
                return Err(M3Error::InvalidIndex {
                    index: source_index,
                    kind: "mtl3lib m3SL shader".to_string(),
                    count: library.shaders.len(),
                });
            }
            if insert_index > library.shaders.len() {
                return Err(M3Error::InvalidIndex {
                    index: insert_index,
                    kind: "mtl3lib m3SL insert".to_string(),
                    count: library.shaders.len() + 1,
                });
            }
            let shader = library.shaders[source_index].clone();
            library.shaders.insert(insert_index, shader);
            Ok(())
        })
    }

    /// Remove one `m3SL` shader chunk.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range index or malformed bytes.
    pub fn remove_shader_library_shader(&mut self, shader_index: usize) -> Result<(), M3Error> {
        self.edit_shader_library(|library| {
            if shader_index >= library.shaders.len() {
                return Err(M3Error::InvalidIndex {
                    index: shader_index,
                    kind: "mtl3lib m3SL shader".to_string(),
                    count: library.shaders.len(),
                });
            }
            library.shaders.remove(shader_index);
            Ok(())
        })
    }

    /// Set one `m3M2` material sampler resource file data ID.
    ///
    /// # Errors
    ///
    /// Returns an error for out-of-range record/sampler indices, invalid
    /// array offsets, or malformed bytes.
    pub fn set_material_sampler_resource_id(
        &mut self,
        record_index: usize,
        sampler_index: usize,
        resource_id: u32,
    ) -> Result<(), M3Error> {
        let (chunk_offset, record_offset, chunk_bytes_len) = self.record_layout(
            MTL3_CHUNK_MATERIALS,
            record_index,
            3,
            M3M2_COMPACT_RECORD_WORDS,
            M3M2_EXPANDED_RECORD_WORDS,
        )?;
        let sampler_count = self.read_u32(record_offset + 0x48)? as usize;
        if sampler_index >= sampler_count {
            return Err(M3Error::InvalidIndex {
                index: sampler_index,
                kind: "mtl3lib m3M2 sampler".to_string(),
                count: sampler_count,
            });
        }
        let offset_words = self.read_u32(record_offset + 0x50)? as usize;
        let offset = chunk_offset
            .checked_add(offset_words.saturating_mul(4))
            .and_then(|value| value.checked_add(sampler_index.saturating_mul(4)))
            .ok_or_else(|| M3Error::InvalidOffset {
                offset: i64::try_from(offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            })?;
        if offset.saturating_add(4) > chunk_offset.saturating_add(chunk_bytes_len) {
            return Err(M3Error::InvalidOffset {
                offset: i64::try_from(offset_words).unwrap_or(i64::MAX),
                len: chunk_bytes_len,
            });
        }
        self.write_u32(offset, resource_id)?;
        self.commit()
    }
}

fn read_record_array(
    chunk_bytes: &[u8],
    record_count: u32,
    records_offset_words: u32,
    version: u32,
    max_version: u32,
    compact_words: usize,
    expanded_words: usize,
) -> Result<(Vec<u32>, usize), M3Error> {
    let words = chunk_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect::<Vec<_>>();
    let record_words = if version <= max_version {
        compact_words
    } else {
        expanded_words
    };
    let start_word = usize::try_from(records_offset_words).unwrap_or(usize::MAX);
    let count = usize::try_from(record_count).unwrap_or(usize::MAX);
    let required_words = count
        .checked_mul(record_words)
        .and_then(|value| value.checked_add(start_word))
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: "mtl3lib record array".to_string(),
            count: words.len(),
        })?;
    if required_words > words.len() {
        return Err(M3Error::InvalidIndex {
            index: required_words,
            kind: format!("mtl3lib record array for version {version}"),
            count: words.len(),
        });
    }
    Ok((words, record_words))
}

fn read_u64_array(chunk_words: &[u32], offset_words: u32, count: u32) -> Result<Vec<u64>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(offset_words).unwrap_or(usize::MAX);
    let required = count
        .checked_mul(2)
        .and_then(|value| value.checked_add(start))
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: "mtl3lib u64 array".to_string(),
            count: chunk_words.len(),
        })?;
    if required > chunk_words.len() {
        return Err(M3Error::InvalidIndex {
            index: required,
            kind: "mtl3lib u64 array".to_string(),
            count: chunk_words.len(),
        });
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let low = u64::from(chunk_words[start + index * 2]);
        let high = u64::from(chunk_words[start + index * 2 + 1]);
        out.push(low | (high << 32));
    }
    Ok(out)
}

fn read_u32_array(chunk_words: &[u32], offset_words: u32, count: u32) -> Result<Vec<u32>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(offset_words).unwrap_or(usize::MAX);
    let end = start
        .checked_add(count)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: "mtl3lib u32 array".to_string(),
            count: chunk_words.len(),
        })?;
    if end > chunk_words.len() {
        return Err(M3Error::InvalidIndex {
            index: end,
            kind: "mtl3lib u32 array".to_string(),
            count: chunk_words.len(),
        });
    }
    Ok(chunk_words[start..end].to_vec())
}

fn payload_word(payload: &[u8], index: usize) -> u32 {
    payload.get(index * 4..index * 4 + 4).map_or(0, |bytes| {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    })
}

fn parse_database(version: u32, unknown: u32, payload: &[u8]) -> Mtl3Database {
    Mtl3Database {
        version,
        unknown,
        count: payload_word(payload, 0),
        array_offsets_words: [
            payload_word(payload, 1),
            payload_word(payload, 2),
            payload_word(payload, 3),
        ],
        payload: payload.to_vec(),
    }
}

#[derive(Debug, Clone, Copy)]
struct NestedChunkHeader {
    tag: u32,
    version: u32,
    size_words: usize,
    unknown: u32,
}

fn payload_u16(payload: &[u8], byte_offset: usize) -> u16 {
    payload
        .get(byte_offset..byte_offset + 2)
        .map_or(0, |bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn payload_u32(payload: &[u8], byte_offset: usize) -> u32 {
    payload
        .get(byte_offset..byte_offset + 4)
        .map_or(0, |bytes| {
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
        })
}

fn payload_u64(payload: &[u8], byte_offset: usize) -> u64 {
    payload
        .get(byte_offset..byte_offset + 8)
        .map_or(0, |bytes| {
            u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])
        })
}

fn split_nested_chunks(
    chunk_bytes: &[u8],
    start_word: usize,
    end_word: usize,
) -> Result<(Vec<(NestedChunkHeader, &[u8])>, usize), M3Error> {
    let total_words = chunk_bytes.len() / 4;
    let limit = end_word.min(total_words);
    let mut chunks = Vec::new();
    let mut word = start_word;
    while word < limit {
        let base = word.checked_mul(4).ok_or_else(|| M3Error::InvalidIndex {
            index: word,
            kind: "mtl3lib nested chunk".to_string(),
            count: chunk_bytes.len(),
        })?;
        let header = chunk_bytes
            .get(base..base + 16)
            .ok_or_else(|| M3Error::Truncated {
                offset: base,
                needed: 16,
                available: chunk_bytes.len().saturating_sub(base),
            })?;
        let tag = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        if tag == 0 {
            break;
        }
        let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
        let size_words_usize = usize::try_from(size_words).unwrap_or(usize::MAX);
        if size_words_usize < 4 {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size: size_words_usize.saturating_mul(4),
                offset: base,
            });
        }
        let next_word =
            word.checked_add(size_words_usize)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: word,
                    kind: "mtl3lib nested chunk".to_string(),
                    count: total_words,
                })?;
        if next_word > limit || next_word > total_words {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size: size_words_usize.saturating_mul(4),
                offset: base,
            });
        }
        let sub = chunk_bytes
            .get(base..next_word * 4)
            .ok_or_else(|| M3Error::Truncated {
                offset: base,
                needed: next_word * 4 - base,
                available: chunk_bytes.len().saturating_sub(base),
            })?;
        chunks.push((
            NestedChunkHeader {
                tag,
                version,
                size_words: size_words_usize,
                unknown,
            },
            sub,
        ));
        word = next_word;
    }
    Ok((chunks, word))
}

fn raw_nested_chunk(header: NestedChunkHeader, sub: &[u8]) -> Mtl3NestedChunk {
    Mtl3NestedChunk {
        tag: header.tag,
        version: header.version,
        size_words: u32::try_from(header.size_words).unwrap_or(u32::MAX),
        unknown: header.unknown,
        payload: sub.get(16..).unwrap_or_default().to_vec(),
        subchunks: Vec::new(),
    }
}

fn read_chunk_u64_array(
    sub: &[u8],
    offset_words: u32,
    count: u32,
    kind: &str,
) -> Result<Vec<u64>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start_word = usize::try_from(offset_words).unwrap_or(usize::MAX);
    let total_bytes = sub.len();
    let start = start_word
        .checked_mul(4)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: total_bytes,
        })?;
    let end = count
        .checked_mul(8)
        .and_then(|bytes| start.checked_add(bytes))
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: total_bytes,
        })?;
    if end > total_bytes {
        return Err(M3Error::InvalidIndex {
            index: end,
            kind: kind.to_string(),
            count: total_bytes,
        });
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let base = start + index * 8;
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&sub[base..base + 8]);
        out.push(u64::from_le_bytes(bytes));
    }
    Ok(out)
}

fn read_chunk_u16_array(
    sub: &[u8],
    offset_words: u32,
    count: u32,
    kind: &str,
) -> Result<Vec<u16>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(offset_words)
        .unwrap_or(usize::MAX)
        .checked_mul(4)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: sub.len(),
        })?;
    let end = count
        .checked_mul(2)
        .and_then(|bytes| start.checked_add(bytes))
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: sub.len(),
        })?;
    if end > sub.len() {
        return Err(M3Error::InvalidIndex {
            index: end,
            kind: kind.to_string(),
            count: sub.len(),
        });
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let base = start + index * 2;
        out.push(u16::from_le_bytes([sub[base], sub[base + 1]]));
    }
    Ok(out)
}

fn read_chunk_u8_array(
    sub: &[u8],
    offset_words: u32,
    count: u32,
    kind: &str,
) -> Result<Vec<u8>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(offset_words)
        .unwrap_or(usize::MAX)
        .checked_mul(4)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: sub.len(),
        })?;
    let end = start
        .checked_add(count)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: sub.len(),
        })?;
    if end > sub.len() {
        return Err(M3Error::InvalidIndex {
            index: end,
            kind: kind.to_string(),
            count: sub.len(),
        });
    }
    Ok(sub[start..end].to_vec())
}

fn mtl3_array_end_payload(offset_words: u32, byte_len: usize) -> Option<usize> {
    if offset_words < 4 || byte_len == 0 {
        return None;
    }
    let start = usize::try_from(offset_words)
        .ok()?
        .checked_mul(4)?
        .checked_sub(16)?;
    Some(start.saturating_add(byte_len).saturating_add(3) & !3)
}

fn mtl3_tail_bytes(payload: &[u8], fixed: usize, ends: &[Option<usize>]) -> Vec<u8> {
    let Some(end) = ends.iter().flatten().copied().max() else {
        return Vec::new();
    };
    let start = fixed.max(end);
    payload.get(start..).map_or_else(Vec::new, <[u8]>::to_vec)
}

fn parse_material_definition(sub: &[u8]) -> Result<Mtl3MaterialDefinition, M3Error> {
    let header = sub.get(0..16).ok_or(M3Error::Truncated {
        offset: 0,
        needed: 16,
        available: sub.len(),
    })?;
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let payload = sub.get(16..).unwrap_or_default();
    let field_10 = payload_u64(payload, 0);
    let field_18 = payload_u64(payload, 8);
    let field_20 = payload_u32(payload, 16);
    let field_24 = payload_u32(payload, 20);
    let offsets = [
        payload_u32(payload, 24),
        payload_u32(payload, 28),
        payload_u32(payload, 32),
        payload_u32(payload, 36),
        payload_u32(payload, 44),
        payload_u32(payload, 48),
        payload_u32(payload, 56),
        payload_u32(payload, 60),
    ];
    let field_38 = payload_u32(payload, 40);
    let field_44 = payload_u32(payload, 52);
    let field_50 = payload_u32(payload, 64);
    let count_20 = usize::try_from(field_20).unwrap_or(usize::MAX);
    let count_38 = usize::try_from(field_38).unwrap_or(usize::MAX);
    let count_44 = usize::try_from(field_44).unwrap_or(usize::MAX);
    let tail_bytes = mtl3_tail_bytes(
        payload,
        68,
        &[
            mtl3_array_end_payload(offsets[0], count_20.saturating_mul(8)),
            mtl3_array_end_payload(offsets[1], count_20.saturating_mul(2)),
            mtl3_array_end_payload(offsets[2], count_20.saturating_mul(4)),
            mtl3_array_end_payload(offsets[3], usize::try_from(field_24).unwrap_or(usize::MAX)),
            mtl3_array_end_payload(offsets[4], count_38.saturating_mul(8)),
            mtl3_array_end_payload(offsets[5], count_38.saturating_mul(4)),
            mtl3_array_end_payload(offsets[6], count_44.saturating_mul(8)),
            mtl3_array_end_payload(offsets[7], count_44.saturating_mul(4)),
        ],
    );
    Ok(Mtl3MaterialDefinition {
        version,
        size_words,
        unknown,
        field_10,
        field_18,
        field_20,
        field_24,
        offset_28_words: offsets[0],
        offset_2c_words: offsets[1],
        offset_30_words: offsets[2],
        offset_34_words: offsets[3],
        field_38,
        offset_3c_words: offsets[4],
        offset_40_words: offsets[5],
        field_44,
        offset_48_words: offsets[6],
        offset_4c_words: offsets[7],
        field_50,
        u64_keys_20: read_chunk_u64_array(
            sub,
            offsets[0],
            field_20,
            "mtl3lib m3MD u64 keys array",
        )?,
        u16_values_20: read_chunk_u16_array(
            sub,
            offsets[1],
            field_20,
            "mtl3lib m3MD u16 values array",
        )?,
        u32_values_20: read_chunk_u32_array(
            sub,
            offsets[2],
            field_20,
            "mtl3lib m3MD u32 values array",
        )?,
        bytes_24: read_chunk_u8_array(sub, offsets[3], field_24, "mtl3lib m3MD byte array")?,
        u64_keys_38: read_chunk_u64_array(
            sub,
            offsets[4],
            field_38,
            "mtl3lib m3MD u64 keys 38 array",
        )?,
        u32_values_38: read_chunk_u32_array(
            sub,
            offsets[5],
            field_38,
            "mtl3lib m3MD u32 values 38 array",
        )?,
        u64_keys_44: read_chunk_u64_array(
            sub,
            offsets[6],
            field_44,
            "mtl3lib m3MD u64 keys 44 array",
        )?,
        u32_values_44: read_chunk_u32_array(
            sub,
            offsets[7],
            field_44,
            "mtl3lib m3MD u32 values 44 array",
        )?,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_material_entry(sub: &[u8]) -> Result<Mtl3MaterialEntry, M3Error> {
    let header = sub.get(0..16).ok_or(M3Error::Truncated {
        offset: 0,
        needed: 16,
        available: sub.len(),
    })?;
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let payload = sub.get(16..).unwrap_or_default();
    let value = payload_word(payload, 0);
    let nested_offset_words = payload_word(payload, 1);
    let total_words = sub.len() / 4;
    let mut definitions = Vec::new();
    let mut unknown_subchunks = Vec::new();
    let mut tail_bytes = Vec::new();
    if nested_offset_words >= 4 {
        let start_word = usize::try_from(nested_offset_words).unwrap_or(usize::MAX);
        if start_word < total_words {
            let (nested_chunks, end_word) = split_nested_chunks(sub, start_word, total_words)?;
            for (nested, nested_sub) in nested_chunks {
                if nested.tag == MTL3_NESTED_MATERIAL_DEFINITION {
                    definitions.push(parse_material_definition(nested_sub)?);
                } else {
                    unknown_subchunks.push(raw_nested_chunk(nested, nested_sub));
                }
            }
            tail_bytes = sub
                .get(end_word.saturating_mul(4)..)
                .map_or_else(Vec::new, <[u8]>::to_vec);
        }
    }
    Ok(Mtl3MaterialEntry {
        version,
        size_words,
        unknown,
        value,
        nested_offset_words,
        definitions,
        unknown_subchunks,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn read_chunk_u32_array(
    sub: &[u8],
    offset_words: u32,
    count: u32,
    kind: &str,
) -> Result<Vec<u32>, M3Error> {
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    if count == 0 {
        return Ok(Vec::new());
    }
    let start = usize::try_from(offset_words).unwrap_or(usize::MAX);
    let total_words = sub.len() / 4;
    let end = start
        .checked_add(count)
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: kind.to_string(),
            count: total_words,
        })?;
    if end > total_words {
        return Err(M3Error::InvalidIndex {
            index: end,
            kind: kind.to_string(),
            count: total_words,
        });
    }
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let byte = (start + index) * 4;
        let word = u32::from_le_bytes([sub[byte], sub[byte + 1], sub[byte + 2], sub[byte + 3]]);
        out.push(word);
    }
    Ok(out)
}

fn parse_shader_param(sub: &[u8]) -> Result<Mtl3ShaderParam, M3Error> {
    let header = sub.get(0..16).ok_or(M3Error::Truncated {
        offset: 0,
        needed: 16,
        available: sub.len(),
    })?;
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let payload = sub.get(16..).unwrap_or_default();
    let entry_count = payload_u32(payload, 0);
    let field_14 = payload_u16(payload, 4);
    let field_18 = payload_u16(payload, 8);
    let entries_offset_words = payload_u32(payload, 12);
    let aux0_offset_words = payload_u32(payload, 16);
    let aux1_offset_words = payload_u32(payload, 20);
    let total_words = sub.len() / 4;
    let count = usize::try_from(entry_count).unwrap_or(usize::MAX);
    let start_word = usize::try_from(entries_offset_words).unwrap_or(usize::MAX);
    let required_words = count
        .checked_mul(6)
        .and_then(|words| words.checked_add(start_word))
        .ok_or_else(|| M3Error::InvalidIndex {
            index: count,
            kind: "mtl3lib m3SP entry array".to_string(),
            count: total_words,
        })?;
    if count > 0 && required_words > total_words {
        return Err(M3Error::InvalidIndex {
            index: required_words,
            kind: "mtl3lib m3SP entry array".to_string(),
            count: total_words,
        });
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let base = (start_word + index * 6) * 4;
        let word = |offset: usize| -> u32 {
            sub.get(base + offset..base + offset + 4)
                .map_or(0, |bytes| {
                    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                })
        };
        let value0 = word(0);
        let value1 = word(4);
        let offsets = [word(8), word(12), word(16)];
        entries.push(Mtl3ShaderParamEntry {
            value0,
            value1,
            offset_08_words: offsets[0],
            offset_0c_words: offsets[1],
            offset_10_words: offsets[2],
            reserved: word(20),
            u64_values: read_chunk_u64_array(
                sub,
                offsets[0],
                value0,
                "mtl3lib m3SP entry u64 array",
            )?,
            u16_values: read_chunk_u16_array(
                sub,
                offsets[1],
                value0,
                "mtl3lib m3SP entry u16 array",
            )?,
            u32_values: read_chunk_u32_array(
                sub,
                offsets[2],
                value0,
                "mtl3lib m3SP entry u32 array",
            )?,
        });
    }
    let aux0_values = read_chunk_u16_array(
        sub,
        aux0_offset_words,
        u32::from(field_14),
        "mtl3lib m3SP aux0 array",
    )?;
    let aux1_values = read_chunk_u16_array(
        sub,
        aux1_offset_words,
        u32::from(field_18),
        "mtl3lib m3SP aux1 array",
    )?;
    let mut ends = vec![
        mtl3_array_end_payload(entries_offset_words, entries.len().saturating_mul(24)),
        mtl3_array_end_payload(aux0_offset_words, usize::from(field_14).saturating_mul(2)),
        mtl3_array_end_payload(aux1_offset_words, usize::from(field_18).saturating_mul(2)),
    ];
    for entry in &entries {
        let count = usize::try_from(entry.value0).unwrap_or(usize::MAX);
        ends.push(mtl3_array_end_payload(
            entry.offset_08_words,
            count.saturating_mul(8),
        ));
        ends.push(mtl3_array_end_payload(
            entry.offset_0c_words,
            count.saturating_mul(2),
        ));
        ends.push(mtl3_array_end_payload(
            entry.offset_10_words,
            count.saturating_mul(4),
        ));
    }
    let tail_bytes = mtl3_tail_bytes(payload, 24, &ends);
    Ok(Mtl3ShaderParam {
        version,
        size_words,
        unknown,
        entry_count,
        field_14,
        field_18,
        entries_offset_words,
        aux0_offset_words,
        aux1_offset_words,
        entries,
        aux0_values,
        aux1_values,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_shader_table(sub: &[u8], tag: u32) -> Result<Mtl3ShaderTable, M3Error> {
    let header = sub.get(0..16).ok_or(M3Error::Truncated {
        offset: 0,
        needed: 16,
        available: sub.len(),
    })?;
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let payload = sub.get(16..).unwrap_or_default();
    let field_10 = payload_u32(payload, 0);
    let offset_14_words = payload_u32(payload, 4);
    let field_18 = payload_u32(payload, 8);
    let counts = [payload_u16(payload, 12), payload_u16(payload, 16)];
    let offsets = [payload_u32(payload, 20), payload_u32(payload, 24)];
    let tail_bytes = mtl3_tail_bytes(
        payload,
        28,
        &[
            mtl3_array_end_payload(
                offset_14_words,
                usize::try_from(field_10)
                    .unwrap_or(usize::MAX)
                    .saturating_mul(8),
            ),
            mtl3_array_end_payload(offsets[0], usize::from(counts[0]).saturating_mul(2)),
            mtl3_array_end_payload(offsets[1], usize::from(counts[1]).saturating_mul(2)),
        ],
    );
    Ok(Mtl3ShaderTable {
        tag,
        version,
        size_words,
        unknown,
        field_10,
        offset_14_words,
        field_18,
        count_1c: counts[0],
        count_20: counts[1],
        offset_24_words: offsets[0],
        offset_28_words: offsets[1],
        u64_values_14: read_chunk_u64_array(
            sub,
            offset_14_words,
            field_10,
            "mtl3lib table u64 array",
        )?,
        u16_values_24: read_chunk_u16_array(
            sub,
            offsets[0],
            u32::from(counts[0]),
            "mtl3lib table u16 count1 array",
        )?,
        u16_values_28: read_chunk_u16_array(
            sub,
            offsets[1],
            u32::from(counts[1]),
            "mtl3lib table u16 count2 array",
        )?,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_shader(sub: &[u8]) -> Result<Mtl3Shader, M3Error> {
    let header = sub.get(0..16).ok_or(M3Error::Truncated {
        offset: 0,
        needed: 16,
        available: sub.len(),
    })?;
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    let size_words = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
    let unknown = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
    let payload = sub.get(16..).unwrap_or_default();
    let field_10 = payload_u32(payload, 0);
    let field_14 = payload_u32(payload, 4);
    let field_18 = payload_u64(payload, 8);
    let nested_offset_words = payload_u32(payload, 16);
    let total_words = sub.len() / 4;
    let mut params = Vec::new();
    let mut tables = Vec::new();
    let mut definitions = Vec::new();
    let mut unknown_subchunks = Vec::new();
    let mut tail_bytes = Vec::new();
    if nested_offset_words >= 4 {
        let start_word = usize::try_from(nested_offset_words).unwrap_or(usize::MAX);
        if start_word < total_words {
            let (nested_chunks, end_word) = split_nested_chunks(sub, start_word, total_words)?;
            for (nested, nested_sub) in nested_chunks {
                match nested.tag {
                    MTL3_NESTED_SHADER_PARAM => params.push(parse_shader_param(nested_sub)?),
                    MTL3_NESTED_SHADER_STREAM | MTL3_NESTED_SHADER_TABLE => {
                        tables.push(parse_shader_table(nested_sub, nested.tag)?);
                    }
                    MTL3_NESTED_MATERIAL_DEFINITION => {
                        definitions.push(parse_material_definition(nested_sub)?);
                    }
                    _ => unknown_subchunks.push(raw_nested_chunk(nested, nested_sub)),
                }
            }
            tail_bytes = sub
                .get(end_word.saturating_mul(4)..)
                .map_or_else(Vec::new, <[u8]>::to_vec);
        }
    }
    Ok(Mtl3Shader {
        version,
        size_words,
        unknown,
        field_10,
        field_14,
        field_18,
        nested_offset_words,
        params,
        tables,
        definitions,
        unknown_subchunks,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_material_list(
    version: u32,
    unknown: u32,
    chunk_bytes: &[u8],
) -> Result<Mtl3MaterialList, M3Error> {
    let payload = chunk_bytes.get(16..).unwrap_or_default();
    let count = payload_word(payload, 0);
    let field1 = payload_word(payload, 1);
    let nested_offset_words = payload_word(payload, 2);
    let total_words = chunk_bytes.len() / 4;
    let nested_start = nested_offset_words as usize;
    let mut entries = Vec::new();
    let mut unknown_subchunks = Vec::new();
    let tail_bytes = if nested_start >= 4 && nested_start < total_words {
        let (nested_chunks, end_word) =
            split_nested_chunks(chunk_bytes, nested_start, total_words)?;
        for (nested, nested_sub) in nested_chunks {
            if nested.tag == MTL3_NESTED_MATERIAL_ENTRY {
                entries.push(parse_material_entry(nested_sub)?);
            } else {
                unknown_subchunks.push(raw_nested_chunk(nested, nested_sub));
            }
        }
        chunk_bytes
            .get(end_word.saturating_mul(4)..)
            .map_or_else(Vec::new, <[u8]>::to_vec)
    } else {
        Vec::new()
    };
    Ok(Mtl3MaterialList {
        version,
        unknown,
        count,
        field1,
        nested_offset_words,
        entries,
        unknown_subchunks,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_shader_library(
    version: u32,
    unknown: u32,
    chunk_bytes: &[u8],
) -> Result<Mtl3ShaderLibrary, M3Error> {
    let payload = chunk_bytes.get(16..).unwrap_or_default();
    let shader_count = payload_word(payload, 0);
    let field1 = payload_word(payload, 1);
    let nested_offset_words = payload_word(payload, 2);
    let total_words = chunk_bytes.len() / 4;
    let nested_start = nested_offset_words as usize;
    let mut shaders = Vec::new();
    let mut unknown_subchunks = Vec::new();
    let tail_bytes = if nested_start >= 4 && nested_start < total_words {
        let (nested_chunks, end_word) =
            split_nested_chunks(chunk_bytes, nested_start, total_words)?;
        for (nested, nested_sub) in nested_chunks {
            if nested.tag == MTL3_NESTED_SHADER {
                shaders.push(parse_shader(nested_sub)?);
            } else {
                unknown_subchunks.push(raw_nested_chunk(nested, nested_sub));
            }
        }
        chunk_bytes
            .get(end_word.saturating_mul(4)..)
            .map_or_else(Vec::new, <[u8]>::to_vec)
    } else {
        Vec::new()
    };
    Ok(Mtl3ShaderLibrary {
        version,
        unknown,
        shader_count,
        field1,
        nested_offset_words,
        shaders,
        unknown_subchunks,
        payload: payload.to_vec(),
        tail_bytes,
    })
}

fn parse_shader_set(
    version: u32,
    unknown: u32,
    chunk_bytes: &[u8],
) -> Result<Mtl3ShaderSet, M3Error> {
    let payload_words = chunk_bytes.get(16..).unwrap_or_default().as_chunks::<4>().0;
    let record_count = payload_words
        .first()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes));
    let records_offset_words = payload_words
        .get(1)
        .map_or(0, |bytes| u32::from_le_bytes(*bytes));
    let (words, record_words) = read_record_array(
        chunk_bytes,
        record_count,
        records_offset_words,
        version,
        3,
        M3S2_COMPACT_RECORD_WORDS,
        M3S2_EXPANDED_RECORD_WORDS,
    )?;
    let start_word = usize::try_from(records_offset_words).unwrap_or(usize::MAX);
    let count = usize::try_from(record_count).unwrap_or(usize::MAX);
    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let base = start_word + index * record_words;
        let record = words
            .get(base..base + record_words)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: base,
                kind: "mtl3lib m3S2 record".to_string(),
                count: words.len(),
            })?;
        let mut prefix = [0u8; 16];
        for (word_index, word) in record.iter().take(4).enumerate() {
            prefix[word_index * 4..word_index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        let field = |word_index: usize| record.get(word_index).copied().unwrap_or(0);
        let vertex_sampler_hashes = [
            read_u64_array(&words, field(14), field(13))?,
            read_u64_array(&words, field(20), field(19))?,
        ]
        .concat();
        let pixel_sampler_hashes = [
            read_u64_array(&words, field(37), field(36))?,
            read_u64_array(&words, field(40), field(39))?,
        ]
        .concat();
        let texture_offset_words = field(38);
        let texture_file_data_id = usize::try_from(texture_offset_words)
            .ok()
            .and_then(|offset| words.get(offset).copied())
            .filter(|value| *value != 0);
        let expanded_float = if record_words > M3S2_COMPACT_RECORD_WORDS {
            record
                .get(M3S2_COMPACT_RECORD_WORDS)
                .map(|value| f32::from_bits(*value))
        } else {
            None
        };
        records.push(Mtl3ShaderRecord {
            prefix,
            shader_file_data_id: field(4),
            secondary_file_data_id: field(5),
            flags: field(6),
            unknown0: field(7),
            texture_file_data_id,
            vertex_sampler_hashes,
            pixel_sampler_hashes,
            raw_words: record
                .get(4..M3S2_COMPACT_RECORD_WORDS.min(record.len()))
                .map_or_else(Vec::new, <[u32]>::to_vec),
            expanded_float,
        });
    }
    let records_start_word = usize::try_from(records_offset_words).unwrap_or(usize::MAX);
    let extra_header_words = if records_start_word >= 6 && records_start_word <= words.len() {
        words[6..records_start_word].to_vec()
    } else {
        Vec::new()
    };
    let old_tail_start = records_start_word.saturating_add(count.saturating_mul(record_words));
    let tail_words = words
        .get(old_tail_start..)
        .map_or_else(Vec::new, <[u32]>::to_vec);
    Ok(Mtl3ShaderSet {
        version,
        unknown,
        record_count,
        records_offset_words,
        records,
        extra_header_words,
        tail_words,
    })
}

fn parse_material_set(
    version: u32,
    unknown: u32,
    chunk_bytes: &[u8],
) -> Result<Mtl3MaterialSet, M3Error> {
    let payload_words = chunk_bytes.get(16..).unwrap_or_default().as_chunks::<4>().0;
    let record_count = payload_words
        .first()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes));
    let records_offset_words = payload_words
        .get(1)
        .map_or(0, |bytes| u32::from_le_bytes(*bytes));
    let (words, record_words) = read_record_array(
        chunk_bytes,
        record_count,
        records_offset_words,
        version,
        3,
        M3M2_COMPACT_RECORD_WORDS,
        M3M2_EXPANDED_RECORD_WORDS,
    )?;
    let start_word = usize::try_from(records_offset_words).unwrap_or(usize::MAX);
    let count = usize::try_from(record_count).unwrap_or(usize::MAX);
    let mut records = Vec::with_capacity(count);
    for index in 0..count {
        let base = start_word + index * record_words;
        let record = words
            .get(base..base + record_words)
            .ok_or_else(|| M3Error::InvalidIndex {
                index: base,
                kind: "mtl3lib m3M2 record".to_string(),
                count: words.len(),
            })?;
        let mut guid = [0u8; 16];
        for (word_index, word) in record.iter().take(4).enumerate() {
            guid[word_index * 4..word_index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        let field = |offset_bytes: usize| -> u32 {
            let word_index = offset_bytes / 4;
            record.get(word_index).copied().unwrap_or(0)
        };
        let uniform_count = field(0x30);
        let uniform_stride = field(0x34);
        let uniform_hashes = read_u64_array(&words, field(0x38), uniform_count)?;
        let uniform_data_words = read_u32_array(
            &words,
            field(0x3c),
            uniform_count.saturating_mul(uniform_stride),
        )?;
        let sampler_count = field(0x48);
        let sampler_hashes = read_u64_array(&words, field(0x4c), sampler_count)?;
        let sampler_resource_ids = read_u32_array(&words, field(0x50), sampler_count)?;
        records.push(Mtl3MaterialRecord {
            guid,
            uniform_count,
            uniform_stride_words: uniform_stride,
            uniform_data_words,
            uniform_hashes,
            sampler_count,
            sampler_hashes,
            sampler_resource_ids,
            raw_words: record
                .get(4..M3M2_COMPACT_RECORD_WORDS.min(record.len()))
                .map_or_else(Vec::new, <[u32]>::to_vec),
        });
    }
    let records_start_word = usize::try_from(records_offset_words).unwrap_or(usize::MAX);
    let extra_header_words = if records_start_word >= 6 && records_start_word <= words.len() {
        words[6..records_start_word].to_vec()
    } else {
        Vec::new()
    };
    let old_tail_start = records_start_word.saturating_add(count.saturating_mul(record_words));
    let tail_words = words
        .get(old_tail_start..)
        .map_or_else(Vec::new, <[u32]>::to_vec);
    Ok(Mtl3MaterialSet {
        version,
        unknown,
        record_count,
        records_offset_words,
        records,
        extra_header_words,
        tail_words,
    })
}

fn align_mtl3_payload(payload: &mut Vec<u8>) {
    while payload.len() % 4 != 0 {
        payload.push(0);
    }
}

fn mtl3_payload_word_offset(payload: &[u8]) -> Result<u32, M3Error> {
    u32::try_from(4 + payload.len() / 4)
        .map_err(|_| M3Error::InvalidString("mtl3lib payload offset overflow".to_string()))
}

fn mtl3_write_u16(payload: &mut [u8], offset: usize, value: u16) {
    if let Some(bytes) = payload.get_mut(offset..offset + 2) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
}

fn mtl3_write_u32(payload: &mut [u8], offset: usize, value: u32) {
    if let Some(bytes) = payload.get_mut(offset..offset + 4) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
}

fn mtl3_write_u64(payload: &mut [u8], offset: usize, value: u64) {
    if let Some(bytes) = payload.get_mut(offset..offset + 8) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
}

fn append_mtl3_u64_array(payload: &mut Vec<u8>, values: &[u64]) -> Result<u32, M3Error> {
    if values.is_empty() {
        return Ok(0);
    }
    align_mtl3_payload(payload);
    let offset = mtl3_payload_word_offset(payload)?;
    for value in values {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    Ok(offset)
}

fn append_mtl3_u32_array(payload: &mut Vec<u8>, values: &[u32]) -> Result<u32, M3Error> {
    if values.is_empty() {
        return Ok(0);
    }
    align_mtl3_payload(payload);
    let offset = mtl3_payload_word_offset(payload)?;
    for value in values {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    Ok(offset)
}

fn append_mtl3_u16_array(payload: &mut Vec<u8>, values: &[u16]) -> Result<u32, M3Error> {
    if values.is_empty() {
        return Ok(0);
    }
    align_mtl3_payload(payload);
    let offset = mtl3_payload_word_offset(payload)?;
    for value in values {
        payload.extend_from_slice(&value.to_le_bytes());
    }
    align_mtl3_payload(payload);
    Ok(offset)
}

fn append_mtl3_byte_array(payload: &mut Vec<u8>, values: &[u8]) -> Result<u32, M3Error> {
    if values.is_empty() {
        return Ok(0);
    }
    align_mtl3_payload(payload);
    let offset = mtl3_payload_word_offset(payload)?;
    payload.extend_from_slice(values);
    align_mtl3_payload(payload);
    Ok(offset)
}

fn append_mtl3_tail(payload: &mut Vec<u8>, tail: &[u8], field: &str) -> Result<(), M3Error> {
    if tail.len() % 4 != 0 {
        return Err(M3Error::InvalidBufferLength {
            field: field.to_string(),
            format: "4-byte words".to_string(),
            len: tail.len(),
        });
    }
    payload.extend_from_slice(tail);
    Ok(())
}

fn wrap_mtl3_chunk(
    tag: u32,
    version: u32,
    unknown: u32,
    payload: &[u8],
) -> Result<Vec<u8>, M3Error> {
    if payload.len() % 4 != 0 {
        return Err(M3Error::InvalidBufferLength {
            field: "mtl3lib payload".to_string(),
            format: "4-byte words".to_string(),
            len: payload.len(),
        });
    }
    let total_words = u32::try_from(4 + payload.len() / 4)
        .map_err(|_| M3Error::InvalidString("mtl3lib chunk size overflow".to_string()))?;
    let mut out = Vec::with_capacity(payload.len() + 16);
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&total_words.to_le_bytes());
    out.extend_from_slice(&unknown.to_le_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

fn mtl3_extra_payload(
    payload: &[u8],
    fixed_bytes: usize,
    old_offset_words: u32,
    minimum_offset_words: u32,
) -> Result<Vec<u8>, M3Error> {
    if old_offset_words < minimum_offset_words {
        return Ok(Vec::new());
    }
    let prefix_payload_bytes = usize::try_from(old_offset_words)
        .unwrap_or(usize::MAX)
        .saturating_sub(4)
        .saturating_mul(4);
    if prefix_payload_bytes <= fixed_bytes || payload.len() < prefix_payload_bytes {
        return Ok(Vec::new());
    }
    let extra = payload[fixed_bytes..prefix_payload_bytes].to_vec();
    if extra.len() % 4 != 0 {
        return Err(M3Error::InvalidBufferLength {
            field: "mtl3lib extra payload".to_string(),
            format: "4-byte words".to_string(),
            len: extra.len(),
        });
    }
    Ok(extra)
}

fn encode_nested_subchunk(unknown: &Mtl3NestedChunk) -> Result<Vec<u8>, M3Error> {
    if unknown.tag == 0 {
        return Err(M3Error::InvalidString(
            "mtl3lib nested chunk tag must be non-zero".to_string(),
        ));
    }
    let mut sub_payload = unknown.payload.clone();
    align_mtl3_payload(&mut sub_payload);
    let words = u32::try_from(4 + sub_payload.len() / 4)
        .map_err(|_| M3Error::InvalidString("mtl3lib nested chunk size overflow".to_string()))?;
    let mut bytes = Vec::with_capacity(16 + sub_payload.len());
    bytes.extend_from_slice(&unknown.tag.to_le_bytes());
    bytes.extend_from_slice(&unknown.version.to_le_bytes());
    bytes.extend_from_slice(&words.to_le_bytes());
    bytes.extend_from_slice(&unknown.unknown.to_le_bytes());
    bytes.extend_from_slice(&sub_payload);
    Ok(bytes)
}

fn encode_material_definition(def: &Mtl3MaterialDefinition) -> Result<Vec<u8>, M3Error> {
    let count_20 = usize::try_from(def.field_20).unwrap_or(usize::MAX);
    if def.u64_keys_20.len() != count_20
        || def.u16_values_20.len() != count_20
        || def.u32_values_20.len() != count_20
    {
        return Err(M3Error::InvalidBufferLength {
            field: "m3MD primary arrays".to_string(),
            format: "field_20".to_string(),
            len: def.u64_keys_20.len(),
        });
    }
    let count_24 = usize::try_from(def.field_24).unwrap_or(usize::MAX);
    if def.bytes_24.len() != count_24 {
        return Err(M3Error::InvalidBufferLength {
            field: "m3MD byte array".to_string(),
            format: "field_24".to_string(),
            len: def.bytes_24.len(),
        });
    }
    let count_38 = usize::try_from(def.field_38).unwrap_or(usize::MAX);
    if def.u64_keys_38.len() != count_38 || def.u32_values_38.len() != count_38 {
        return Err(M3Error::InvalidBufferLength {
            field: "m3MD secondary arrays".to_string(),
            format: "field_38".to_string(),
            len: def.u64_keys_38.len(),
        });
    }
    let count_44 = usize::try_from(def.field_44).unwrap_or(usize::MAX);
    if def.u64_keys_44.len() != count_44 || def.u32_values_44.len() != count_44 {
        return Err(M3Error::InvalidBufferLength {
            field: "m3MD tertiary arrays".to_string(),
            format: "field_44".to_string(),
            len: def.u64_keys_44.len(),
        });
    }
    let first_offset = [
        def.offset_28_words,
        def.offset_2c_words,
        def.offset_30_words,
        def.offset_34_words,
        def.offset_3c_words,
        def.offset_40_words,
        def.offset_48_words,
        def.offset_4c_words,
    ]
    .into_iter()
    .filter(|offset| *offset >= 4)
    .min()
    .unwrap_or(0);
    let fixed = 68usize;
    let extra = if first_offset == 0 {
        def.payload
            .get(fixed..)
            .map_or_else(Vec::new, <[u8]>::to_vec)
    } else {
        mtl3_extra_payload(&def.payload, fixed, first_offset, 4)?
    };
    let mut payload = vec![0u8; fixed];
    mtl3_write_u64(&mut payload, 0, def.field_10);
    mtl3_write_u64(&mut payload, 8, def.field_18);
    mtl3_write_u32(&mut payload, 16, def.field_20);
    mtl3_write_u32(&mut payload, 20, def.field_24);
    mtl3_write_u32(&mut payload, 40, def.field_38);
    mtl3_write_u32(&mut payload, 52, def.field_44);
    mtl3_write_u32(&mut payload, 64, def.field_50);
    payload.extend_from_slice(&extra);
    let offset = append_mtl3_u64_array(&mut payload, &def.u64_keys_20)?;
    mtl3_write_u32(&mut payload, 24, offset);
    let offset = append_mtl3_u16_array(&mut payload, &def.u16_values_20)?;
    mtl3_write_u32(&mut payload, 28, offset);
    let offset = append_mtl3_u32_array(&mut payload, &def.u32_values_20)?;
    mtl3_write_u32(&mut payload, 32, offset);
    let offset = append_mtl3_byte_array(&mut payload, &def.bytes_24)?;
    mtl3_write_u32(&mut payload, 36, offset);
    let offset = append_mtl3_u64_array(&mut payload, &def.u64_keys_38)?;
    mtl3_write_u32(&mut payload, 44, offset);
    let offset = append_mtl3_u32_array(&mut payload, &def.u32_values_38)?;
    mtl3_write_u32(&mut payload, 48, offset);
    let offset = append_mtl3_u64_array(&mut payload, &def.u64_keys_44)?;
    mtl3_write_u32(&mut payload, 56, offset);
    let offset = append_mtl3_u32_array(&mut payload, &def.u32_values_44)?;
    mtl3_write_u32(&mut payload, 60, offset);
    append_mtl3_tail(&mut payload, &def.tail_bytes, "m3MD tail")?;
    wrap_mtl3_chunk(
        MTL3_NESTED_MATERIAL_DEFINITION,
        def.version,
        def.unknown,
        &payload,
    )
}

fn encode_shader_param(param: &Mtl3ShaderParam) -> Result<Vec<u8>, M3Error> {
    if usize::try_from(param.entry_count).unwrap_or(usize::MAX) != param.entries.len() {
        return Err(M3Error::InvalidBufferLength {
            field: "m3SP entries".to_string(),
            format: "entry_count".to_string(),
            len: param.entries.len(),
        });
    }
    let fixed = 24usize;
    let extra = if param.entries_offset_words == 0 {
        Vec::new()
    } else {
        mtl3_extra_payload(&param.payload, fixed, param.entries_offset_words, 10)?
    };
    let mut payload = vec![0u8; fixed];
    if param.payload.len() >= 12 {
        payload[6..8].copy_from_slice(&param.payload[6..8]);
        payload[10..12].copy_from_slice(&param.payload[10..12]);
    }
    mtl3_write_u32(&mut payload, 0, param.entry_count);
    mtl3_write_u16(&mut payload, 4, param.field_14);
    mtl3_write_u16(&mut payload, 8, param.field_18);
    payload.extend_from_slice(&extra);
    let entries_offset = mtl3_payload_word_offset(&payload)?;
    mtl3_write_u32(&mut payload, 12, entries_offset);
    let entries_byte_start = payload.len();
    payload.resize(entries_byte_start + param.entries.len() * 24, 0);
    for (index, entry) in param.entries.iter().enumerate() {
        let base = entries_byte_start + index * 24;
        let count = usize::try_from(entry.value0).unwrap_or(usize::MAX);
        if entry.u64_values.len() != count
            || entry.u16_values.len() != count
            || entry.u32_values.len() != count
        {
            return Err(M3Error::InvalidBufferLength {
                field: "m3SP entry arrays".to_string(),
                format: "value0".to_string(),
                len: entry.u64_values.len(),
            });
        }
        mtl3_write_u32(&mut payload, base, entry.value0);
        mtl3_write_u32(&mut payload, base + 4, entry.value1);
        mtl3_write_u32(&mut payload, base + 20, entry.reserved);
        let offset = append_mtl3_u64_array(&mut payload, &entry.u64_values)?;
        mtl3_write_u32(&mut payload, base + 8, offset);
        let offset = append_mtl3_u16_array(&mut payload, &entry.u16_values)?;
        mtl3_write_u32(&mut payload, base + 12, offset);
        let offset = append_mtl3_u32_array(&mut payload, &entry.u32_values)?;
        mtl3_write_u32(&mut payload, base + 16, offset);
    }
    if param.aux0_values.len() != usize::from(param.field_14)
        || param.aux1_values.len() != usize::from(param.field_18)
    {
        return Err(M3Error::InvalidBufferLength {
            field: "m3SP aux arrays".to_string(),
            format: "field_14/field_18".to_string(),
            len: param.aux0_values.len(),
        });
    }
    let offset = append_mtl3_u16_array(&mut payload, &param.aux0_values)?;
    mtl3_write_u32(&mut payload, 16, offset);
    let offset = append_mtl3_u16_array(&mut payload, &param.aux1_values)?;
    mtl3_write_u32(&mut payload, 20, offset);
    append_mtl3_tail(&mut payload, &param.tail_bytes, "m3SP tail")?;
    wrap_mtl3_chunk(
        MTL3_NESTED_SHADER_PARAM,
        param.version,
        param.unknown,
        &payload,
    )
}

fn encode_shader_table(table: &Mtl3ShaderTable) -> Result<Vec<u8>, M3Error> {
    if usize::try_from(table.field_10).unwrap_or(usize::MAX) != table.u64_values_14.len()
        || usize::from(table.count_1c) != table.u16_values_24.len()
        || usize::from(table.count_20) != table.u16_values_28.len()
    {
        return Err(M3Error::InvalidBufferLength {
            field: "m3SS/m3ST arrays".to_string(),
            format: "counts".to_string(),
            len: table.u64_values_14.len(),
        });
    }
    let fixed = 28usize;
    let first_offset = [
        table.offset_14_words,
        table.offset_24_words,
        table.offset_28_words,
    ]
    .into_iter()
    .filter(|offset| *offset >= 4)
    .min()
    .unwrap_or(0);
    let extra = if first_offset == 0 {
        table
            .payload
            .get(fixed..)
            .map_or_else(Vec::new, <[u8]>::to_vec)
    } else {
        mtl3_extra_payload(&table.payload, fixed, first_offset, 4)?
    };
    let mut payload = vec![0u8; fixed];
    if table.payload.len() >= 20 {
        payload[14..16].copy_from_slice(&table.payload[14..16]);
        payload[18..20].copy_from_slice(&table.payload[18..20]);
    }
    mtl3_write_u32(&mut payload, 0, table.field_10);
    mtl3_write_u32(&mut payload, 8, table.field_18);
    mtl3_write_u16(&mut payload, 12, table.count_1c);
    mtl3_write_u16(&mut payload, 16, table.count_20);
    payload.extend_from_slice(&extra);
    let offset = append_mtl3_u64_array(&mut payload, &table.u64_values_14)?;
    mtl3_write_u32(&mut payload, 4, offset);
    let offset = append_mtl3_u16_array(&mut payload, &table.u16_values_24)?;
    mtl3_write_u32(&mut payload, 20, offset);
    let offset = append_mtl3_u16_array(&mut payload, &table.u16_values_28)?;
    mtl3_write_u32(&mut payload, 24, offset);
    append_mtl3_tail(&mut payload, &table.tail_bytes, "m3SS/m3ST tail")?;
    wrap_mtl3_chunk(table.tag, table.version, table.unknown, &payload)
}

fn encode_shader(shader: &Mtl3Shader) -> Result<Vec<u8>, M3Error> {
    let fixed = 20usize;
    let extra = mtl3_extra_payload(&shader.payload, fixed, shader.nested_offset_words, 9)?;
    let mut payload = vec![0u8; fixed];
    mtl3_write_u32(&mut payload, 0, shader.field_10);
    mtl3_write_u32(&mut payload, 4, shader.field_14);
    mtl3_write_u64(&mut payload, 8, shader.field_18);
    payload.extend_from_slice(&extra);
    let nested_offset = mtl3_payload_word_offset(&payload)?;
    mtl3_write_u32(&mut payload, 16, nested_offset);
    for param in &shader.params {
        payload.extend_from_slice(&encode_shader_param(param)?);
    }
    for table in &shader.tables {
        payload.extend_from_slice(&encode_shader_table(table)?);
    }
    for definition in &shader.definitions {
        payload.extend_from_slice(&encode_material_definition(definition)?);
    }
    for unknown in &shader.unknown_subchunks {
        payload.extend_from_slice(&encode_nested_subchunk(unknown)?);
    }
    append_mtl3_tail(&mut payload, &shader.tail_bytes, "m3SH tail")?;
    wrap_mtl3_chunk(MTL3_NESTED_SHADER, shader.version, shader.unknown, &payload)
}

fn encode_material_entry(entry: &Mtl3MaterialEntry) -> Result<Vec<u8>, M3Error> {
    let fixed = 8usize;
    let extra = mtl3_extra_payload(&entry.payload, fixed, entry.nested_offset_words, 6)?;
    let mut payload = vec![0u8; fixed];
    mtl3_write_u32(&mut payload, 0, entry.value);
    payload.extend_from_slice(&extra);
    let nested_offset = mtl3_payload_word_offset(&payload)?;
    mtl3_write_u32(&mut payload, 4, nested_offset);
    for definition in &entry.definitions {
        payload.extend_from_slice(&encode_material_definition(definition)?);
    }
    for unknown in &entry.unknown_subchunks {
        payload.extend_from_slice(&encode_nested_subchunk(unknown)?);
    }
    append_mtl3_tail(&mut payload, &entry.tail_bytes, "m3Ml tail")?;
    wrap_mtl3_chunk(
        MTL3_NESTED_MATERIAL_ENTRY,
        entry.version,
        entry.unknown,
        &payload,
    )
}

fn encode_material_list(list: &Mtl3MaterialList) -> Result<Vec<u8>, M3Error> {
    let fixed = 12usize;
    let extra = mtl3_extra_payload(&list.payload, fixed, list.nested_offset_words, 7)?;
    let mut payload = vec![0u8; fixed];
    mtl3_write_u32(
        &mut payload,
        0,
        u32::try_from(list.entries.len()).unwrap_or(u32::MAX),
    );
    mtl3_write_u32(&mut payload, 4, list.field1);
    payload.extend_from_slice(&extra);
    let nested_offset = mtl3_payload_word_offset(&payload)?;
    mtl3_write_u32(&mut payload, 8, nested_offset);
    for entry in &list.entries {
        payload.extend_from_slice(&encode_material_entry(entry)?);
    }
    for unknown in &list.unknown_subchunks {
        payload.extend_from_slice(&encode_nested_subchunk(unknown)?);
    }
    append_mtl3_tail(&mut payload, &list.tail_bytes, "m3LM tail")?;
    wrap_mtl3_chunk(MTL3_CHUNK_LIST, list.version, list.unknown, &payload)
}

fn encode_shader_library(library: &Mtl3ShaderLibrary) -> Result<Vec<u8>, M3Error> {
    let fixed = 12usize;
    let extra = mtl3_extra_payload(&library.payload, fixed, library.nested_offset_words, 7)?;
    let mut payload = vec![0u8; fixed];
    mtl3_write_u32(
        &mut payload,
        0,
        u32::try_from(library.shaders.len()).unwrap_or(u32::MAX),
    );
    mtl3_write_u32(&mut payload, 4, library.field1);
    payload.extend_from_slice(&extra);
    let nested_offset = mtl3_payload_word_offset(&payload)?;
    mtl3_write_u32(&mut payload, 8, nested_offset);
    for shader in &library.shaders {
        payload.extend_from_slice(&encode_shader(shader)?);
    }
    for unknown in &library.unknown_subchunks {
        payload.extend_from_slice(&encode_nested_subchunk(unknown)?);
    }
    append_mtl3_tail(&mut payload, &library.tail_bytes, "m3SL tail")?;
    wrap_mtl3_chunk(
        MTL3_CHUNK_SHADER_LIBRARY,
        library.version,
        library.unknown,
        &payload,
    )
}

fn encode_shader_set(set: &Mtl3ShaderSet) -> Result<Vec<u8>, M3Error> {
    let record_words = if set.version <= 3 {
        M3S2_COMPACT_RECORD_WORDS
    } else {
        M3S2_EXPANDED_RECORD_WORDS
    };
    let records_offset = usize::try_from(set.records_offset_words)
        .unwrap_or(6)
        .max(6);
    let old_count = usize::try_from(set.record_count).unwrap_or(usize::MAX);
    let old_tail_start = records_offset.saturating_add(old_count.saturating_mul(record_words));
    let old_chunk_words = old_tail_start.saturating_add(set.tail_words.len());
    let new_tail_start =
        records_offset.saturating_add(set.records.len().saturating_mul(record_words));
    let delta = i64::try_from(new_tail_start)
        .unwrap_or(i64::MAX)
        .saturating_sub(i64::try_from(old_tail_start).unwrap_or(0));
    let tail_words: Vec<u32> = set
        .tail_words
        .iter()
        .map(|word| {
            Mtl3EditableLibrary::relocate_word(*word, old_tail_start, old_chunk_words, delta)
        })
        .collect();
    let mut record_words_out = Vec::with_capacity(set.records.len());
    for record in &set.records {
        let mut words = vec![0u32; record_words];
        for (index, chunk) in record.prefix.as_chunks::<4>().0.iter().enumerate() {
            words[index] = u32::from_le_bytes(*chunk);
        }
        for (index, word) in record
            .raw_words
            .iter()
            .take(record_words.saturating_sub(4))
            .enumerate()
        {
            words[4 + index] = *word;
        }
        words[4] = record.shader_file_data_id;
        words[5] = record.secondary_file_data_id;
        words[6] = record.flags;
        words[7] = record.unknown0;
        if record_words > M3S2_COMPACT_RECORD_WORDS
            && let Some(value) = record.expanded_float
        {
            words[M3S2_COMPACT_RECORD_WORDS] = value.to_bits();
        }
        for word in &mut words {
            *word =
                Mtl3EditableLibrary::relocate_word(*word, old_tail_start, old_chunk_words, delta);
        }
        record_words_out.push(words);
    }
    let records_offset_u32 = u32::try_from(records_offset)
        .map_err(|_| M3Error::InvalidString("mtl3lib records offset overflow".to_string()))?;
    Mtl3EditableLibrary::rebuilt_record_bytes(
        MTL3_CHUNK_SHADERS,
        set.version,
        set.unknown,
        &record_words_out,
        records_offset_u32 as usize,
        &set.extra_header_words,
        &tail_words,
    )
}

fn encode_material_set(set: &Mtl3MaterialSet) -> Result<Vec<u8>, M3Error> {
    let record_words = if set.version <= 3 {
        M3M2_COMPACT_RECORD_WORDS
    } else {
        M3M2_EXPANDED_RECORD_WORDS
    };
    let records_offset = usize::try_from(set.records_offset_words)
        .unwrap_or(6)
        .max(6);
    let old_count = usize::try_from(set.record_count).unwrap_or(usize::MAX);
    let old_tail_start = records_offset.saturating_add(old_count.saturating_mul(record_words));
    let old_chunk_words = old_tail_start.saturating_add(set.tail_words.len());
    let new_tail_start =
        records_offset.saturating_add(set.records.len().saturating_mul(record_words));
    let delta = i64::try_from(new_tail_start)
        .unwrap_or(i64::MAX)
        .saturating_sub(i64::try_from(old_tail_start).unwrap_or(0));
    let tail_words: Vec<u32> = set
        .tail_words
        .iter()
        .map(|word| {
            Mtl3EditableLibrary::relocate_word(*word, old_tail_start, old_chunk_words, delta)
        })
        .collect();
    let mut record_words_out = Vec::with_capacity(set.records.len());
    for record in &set.records {
        let mut words = vec![0u32; record_words];
        for (index, chunk) in record.guid.as_chunks::<4>().0.iter().enumerate() {
            words[index] = u32::from_le_bytes(*chunk);
        }
        for (index, word) in record
            .raw_words
            .iter()
            .take(record_words.saturating_sub(4))
            .enumerate()
        {
            words[4 + index] = *word;
        }
        for word in &mut words {
            *word =
                Mtl3EditableLibrary::relocate_word(*word, old_tail_start, old_chunk_words, delta);
        }
        record_words_out.push(words);
    }
    Mtl3EditableLibrary::rebuilt_record_bytes(
        MTL3_CHUNK_MATERIALS,
        set.version,
        set.unknown,
        &record_words_out,
        records_offset,
        &set.extra_header_words,
        &tail_words,
    )
}

fn encode_database(database: &Mtl3Database) -> Result<Vec<u8>, M3Error> {
    let mut payload = database.payload.clone();
    if payload.len() < 16 {
        payload.resize(16, 0);
    }
    mtl3_write_u32(&mut payload, 0, database.count);
    for (index, offset) in database.array_offsets_words.iter().enumerate() {
        mtl3_write_u32(&mut payload, 4 + index * 4, *offset);
    }
    wrap_mtl3_chunk(
        MTL3_CHUNK_DATABASE,
        database.version,
        database.unknown,
        &payload,
    )
}

/// Selector for an `m3MD` material definition in an `.mtl3lib`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mtl3DefinitionTarget {
    /// Definition inside an `m3LM` material-list `m3Ml` entry.
    MaterialList {
        entry_index: usize,
        definition_index: usize,
    },
    /// Definition inside an `m3SL` shader-library `m3SH` shader.
    ShaderLibrary {
        shader_index: usize,
        definition_index: usize,
    },
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::trivially_copy_pass_by_ref
)]
mod tests {
    use super::*;

    fn words_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn chunk_words(tag: &[u8; 4], version: u32, unknown: u32, words: &[u32]) -> Vec<u8> {
        let total_words = 4 + words.len();
        let mut out = Vec::with_capacity(total_words * 4);
        out.extend_from_slice(tag);
        out.extend_from_slice(&version.to_le_bytes());
        out.extend_from_slice(&u32::try_from(total_words).expect("words").to_le_bytes());
        out.extend_from_slice(&unknown.to_le_bytes());
        out.extend_from_slice(&words_bytes(words));
        out
    }

    #[test]
    fn parses_m3s2_and_m3m2_records() {
        // m3S2: payload word 0 = count 1, word 1 = records at chunk word 6.
        // Record fields and offsets are chunk-relative words.
        let mut s2 = vec![0u32; 60];
        s2[0] = 1;
        s2[1] = 6;
        let rec = 2;
        s2[rec + 4] = 5_446_714;
        s2[rec + 5] = 9_999_999;
        s2[rec + 6] = 0x1000;
        s2[rec + 13] = 1;
        s2[rec + 14] = 50;
        s2[rec + 19] = 1;
        s2[rec + 20] = 52;
        s2[rec + 36] = 1;
        s2[rec + 37] = 50;
        s2[rec + 39] = 1;
        s2[rec + 40] = 52;
        s2[rec + 38] = 54;
        // Chunk word offsets include the 4-word header; payload index is
        // chunk_word - 4.
        s2[50 - 4] = 0x1111_2222;
        s2[51 - 4] = 0x3333_4444;
        s2[52 - 4] = 0x5555_6666;
        s2[53 - 4] = 0x7777_8888;
        s2[54 - 4] = 3_922_869;
        let s2_chunk = chunk_words(b"m3S2", 2, 0, &s2);

        // m3M2: payload word 0 = count 1, word 1 = records at chunk word 6.
        let mut m2 = vec![0u32; 40];
        m2[0] = 1;
        m2[1] = 6;
        let mrec = 2;
        for (index, word) in [0x1111_1111u32, 0x2222_2222, 0x3333_3333, 0x4444_4444]
            .into_iter()
            .enumerate()
        {
            m2[mrec + index] = word;
        }
        m2[mrec + 12] = 1; // uniform count
        m2[mrec + 13] = 4; // uniform stride words
        m2[mrec + 14] = 34; // uniform hashes offset (chunk word)
        m2[mrec + 15] = 30; // uniform data offset (chunk word)
        m2[mrec + 18] = 1; // sampler count
        m2[mrec + 19] = 36; // sampler hash offset (chunk word)
        m2[mrec + 20] = 38; // sampler resource offset (chunk word)
        // record ends at chunk word 30; tail starts at word 30
        m2[26] = 14;
        m2[27] = 0;
        m2[28] = 1.0f32.to_bits();
        m2[29] = 0;
        m2[30] = 0xAAAA_BBBB;
        m2[31] = 0xCCCC_DDDD;
        m2[32] = 0x1234_5678;
        m2[33] = 0x9ABC_DEF0;
        m2[34] = 547_9732;
        let m2_chunk = chunk_words(b"m3M2", 2, 0, &m2);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&s2_chunk);
        bytes.extend_from_slice(&m2_chunk);
        bytes.extend_from_slice(&chunk_words(b"m3BD", 2, 7, &[1, 2, 3, 4]));
        let library = Mtl3Library::parse(&bytes).expect("parse library");
        assert_eq!(library.chunks.len(), 3);
        assert_eq!(library.chunks[0].tag_string(), "m3S2");
        let shaders = library.shader_set().expect("shader set");
        assert_eq!(shaders.record_count, 1);
        assert_eq!(shaders.records.len(), 1);
        let shader = &shaders.records[0];
        assert_eq!(shader.shader_file_data_id, 5_446_714);
        assert_eq!(shader.secondary_file_data_id, 9_999_999);
        assert_eq!(shader.flags, 0x1000);
        assert_eq!(shader.texture_file_data_id, Some(3_922_869));
        assert_eq!(
            shader.vertex_sampler_hashes,
            vec![0x3333_4444_1111_2222, 0x7777_8888_5555_6666]
        );
        assert_eq!(shader.pixel_sampler_hashes, shader.vertex_sampler_hashes);
        let materials = library.material_set().expect("material set");
        let material = &materials.records[0];
        assert_eq!(
            material.guid,
            [
                0x11, 0x11, 0x11, 0x11, 0x22, 0x22, 0x22, 0x22, 0x33, 0x33, 0x33, 0x33, 0x44, 0x44,
                0x44, 0x44
            ]
        );
        assert_eq!(material.uniform_count, 1);
        assert_eq!(material.uniform_stride_words, 4);
        assert_eq!(material.uniform_hashes, vec![0xCCCC_DDDD_AAAA_BBBB]);
        assert_eq!(
            material.uniform_data_words,
            vec![14, 0, 1.0f32.to_bits(), 0]
        );
        assert_eq!(material.sampler_count, 1);
        assert_eq!(material.sampler_hashes, vec![0x9ABC_DEF0_1234_5678]);
        assert_eq!(material.sampler_resource_ids, vec![547_9732]);
        assert!(materials.find_by_guid(&material.guid).is_some());
        assert_eq!(library.texture_file_data_ids(), vec![Some(3_922_869)]);
        assert!(matches!(&library.chunks[2], Mtl3Chunk::Database(raw) if raw.unknown == 7));
    }

    #[test]
    fn parses_database_material_list_and_shader_library() {
        // m3BD: count + three chunk-relative word offsets.
        let mut db = vec![0u32; 8];
        db[0] = 3;
        db[1] = 5;
        db[2] = 6;
        db[3] = 7;
        let db_chunk = chunk_words(b"m3BD", 2, 4, &db);

        // m3LM: count, field1, nested offset (chunk word 8), nested m3Ml chunk.
        let mut lm = vec![0u32; 16];
        lm[0] = 1;
        lm[1] = 2;
        lm[2] = 8;
        // nested m3Ml at chunk word 8 => payload index 4 (header 4 words)
        lm[4] = u32::from_le_bytes(*b"m3Ml");
        lm[5] = 2;
        lm[6] = 8; // total words: header 4 + payload 4
        lm[7] = 0;
        lm[8] = 0x1234_5678;
        lm[9] = 0x9ABC_DEF0;
        lm[10] = 0;
        lm[11] = 0;
        let lm_chunk = chunk_words(b"m3LM", 2, 0, &lm);

        // m3SL: shader count/field1/nested offset at chunk word 8; m3SH at word 8
        // with its m3SP offset at m3SH+0x20 (chunk word 16) ; m3SP at word 16.
        let mut sl = vec![0u32; 26];
        sl[0] = 1;
        sl[1] = 9;
        sl[2] = 8;
        // m3SH at chunk word 8 => payload index 4
        sl[4] = u32::from_le_bytes(*b"m3SH");
        sl[5] = 2;
        sl[6] = 22; // m3SH total words: header + payload through word 30
        sl[7] = 0;
        sl[8] = 0;
        sl[9] = 0;
        sl[10] = 0;
        sl[11] = 0;
        // payload word 4 at chunk word 16 (payload index 12): nested m3SP
        // starts 12 words after the m3SH start (chunk word 20).
        sl[12] = 12;
        // m3SP at chunk word 20 => payload index 16
        sl[16] = u32::from_le_bytes(*b"m3SP");
        sl[17] = 2;
        sl[18] = 10;
        sl[19] = 0;
        let sl_chunk = chunk_words(b"m3SL", 2, 0, &sl);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&db_chunk);
        bytes.extend_from_slice(&lm_chunk);
        bytes.extend_from_slice(&sl_chunk);
        let library = Mtl3Library::parse(&bytes).expect("parse library");
        let Mtl3Chunk::Database(database) = &library.chunks[0] else {
            panic!("expected database");
        };
        assert_eq!(database.count, 3);
        assert_eq!(database.array_offsets_words, [5, 6, 7]);
        let Mtl3Chunk::List(list) = &library.chunks[1] else {
            panic!("expected list");
        };
        assert_eq!(list.count, 1);
        assert_eq!(list.field1, 2);
        assert_eq!(list.nested_offset_words, 8);
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].value, 0x1234_5678);
        assert_eq!(list.entries[0].nested_offset_words, 0x9ABC_DEF0);
        assert_eq!(
            list.entries[0].definitions,
            Vec::<Mtl3MaterialDefinition>::new()
        );
        assert_eq!(list.entries[0].payload.len(), 16);
        let Mtl3Chunk::ShaderLibrary(shader_library) = &library.chunks[2] else {
            panic!("expected shader library");
        };
        assert_eq!(shader_library.shader_count, 1);
        assert_eq!(shader_library.field1, 9);
        assert_eq!(shader_library.nested_offset_words, 8);
        assert_eq!(shader_library.shaders.len(), 1);
        assert_eq!(shader_library.shaders[0].nested_offset_words, 12);
        assert_eq!(shader_library.shaders[0].params.len(), 1);
        assert_eq!(shader_library.shaders[0].params[0].entry_count, 0);
    }

    fn chunk_with_nested(tag: &[u8; 4], payload: &[u32], nested: &[u8]) -> Vec<u8> {
        let total_words = 4 + payload.len() + nested.len() / 4;
        let mut out = Vec::with_capacity(total_words * 4);
        out.extend_from_slice(tag);
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&u32::try_from(total_words).expect("words").to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&words_bytes(payload));
        out.extend_from_slice(nested);
        out
    }

    #[test]
    fn parses_typed_mtl3_inner_chunks() {
        // m3MD: fixed header fields plus resolved referenced arrays.
        let mut definition_words = vec![0u32; 34];
        definition_words[0] = 0x1122_3344;
        definition_words[1] = 0x5566_7788;
        definition_words[2] = 0x99AA_BBCC;
        definition_words[3] = 0xDDEE_FF00;
        definition_words[4] = 2; // field_20 count
        definition_words[5] = 3; // field_24 byte count
        definition_words[6] = 24; // offset_28_words -> u64[2]
        definition_words[7] = 28; // offset_2c_words -> u16[2]
        definition_words[8] = 29; // offset_30_words -> u32[2]
        definition_words[9] = 31; // offset_34_words -> 3 bytes
        definition_words[10] = 1; // field_38 count
        definition_words[11] = 32; // offset_3c_words -> u64[1]
        definition_words[12] = 34; // offset_40_words -> u32[1]
        definition_words[13] = 1; // field_44 count
        definition_words[14] = 35; // offset_48_words -> u64[1]
        definition_words[15] = 37; // offset_4c_words -> u32[1]
        definition_words[16] = 0x0BAD_C0DE;
        definition_words[20] = 0x5566_7788;
        definition_words[21] = 0x1122_3344;
        definition_words[22] = 0xDDEE_FF00;
        definition_words[23] = 0x99AA_BBCC;
        definition_words[24] = 0x5678_1234;
        definition_words[25] = 0x1111_2222;
        definition_words[26] = 0x3333_4444;
        definition_words[27] = 0x00CC_BBAA;
        definition_words[28] = 0x0506_0708;
        definition_words[29] = 0x0102_0304;
        definition_words[30] = 0x0A0B_0C0D;
        definition_words[31] = 0x1516_1718;
        definition_words[32] = 0x1112_1314;
        definition_words[33] = 0x191A_1B1C;
        let definition_chunk = chunk_words(b"m3MD", 2, 0, &definition_words);

        // m3Ml: value at +0x10, nested m3MD offset at +0x14 (chunk word 8).
        let entry_chunk = chunk_with_nested(b"m3Ml", &[0x1234_5678, 8, 0, 0], &definition_chunk);

        // m3SP: one inline entry with referenced u64/u16/u32 arrays and
        // two aux u16 arrays.
        let mut parameter_words = vec![0u32; 21];
        parameter_words[0] = 1; // entry_count
        parameter_words[1] = 1; // field_14 (aux0 count)
        parameter_words[2] = 2; // field_18 (aux1 count)
        parameter_words[3] = 10; // entries offset words
        parameter_words[4] = 23; // aux0 offset words
        parameter_words[5] = 24; // aux1 offset words
        parameter_words[6] = 2; // value0
        parameter_words[7] = 4; // value1
        parameter_words[8] = 16; // u64 array offset words
        parameter_words[9] = 20; // u16 array offset words
        parameter_words[10] = 21; // u32 array offset words
        parameter_words[11] = 0;
        parameter_words[12] = 0x5566_7788;
        parameter_words[13] = 0x1122_3344;
        parameter_words[14] = 0xDDEE_FF00;
        parameter_words[15] = 0x99AA_BBCC;
        parameter_words[16] = 0xBBBB_AAAA;
        parameter_words[17] = 0x1234_5678;
        parameter_words[18] = 0x9ABC_DEF0;
        parameter_words[19] = 0x0000_7777;
        parameter_words[20] = 0x9999_8888;
        let parameter_chunk = chunk_words(b"m3SP", 2, 0, &parameter_words);

        let mut stream_words = vec![0u32; 16];
        stream_words[0] = 3;
        stream_words[1] = 11;
        stream_words[2] = 0;
        stream_words[3] = 3;
        stream_words[4] = 1;
        stream_words[5] = 17;
        stream_words[6] = 19;
        stream_words[7] = 0x0506_0708;
        stream_words[8] = 0x0102_0304;
        stream_words[9] = 0x1516_1718;
        stream_words[10] = 0x1112_1314;
        stream_words[11] = 0x2526_2728;
        stream_words[12] = 0x2122_2324;
        stream_words[13] = 0xBBBB_AAAA;
        stream_words[14] = 0x0000_CCCC;
        stream_words[15] = 0x0000_DDDD;
        let stream_chunk = chunk_words(b"m3SS", 2, 0, &stream_words);

        let mut table_words = vec![0u32; 13];
        table_words[0] = 2;
        table_words[1] = 11;
        table_words[2] = 0;
        table_words[3] = 2;
        table_words[4] = 1;
        table_words[5] = 15;
        table_words[6] = 16;
        table_words[7] = 0x3536_3738;
        table_words[8] = 0x3132_3334;
        table_words[9] = 0x4546_4748;
        table_words[10] = 0x4142_4344;
        table_words[11] = 0xE2E2_E1E1;
        table_words[12] = 0x0000_E3E3;
        let table_chunk = chunk_words(b"m3ST", 2, 0, &table_words);

        let nested = [parameter_chunk, stream_chunk, table_chunk, definition_chunk].concat();
        // m3SH fixed fields +0x10..+0x20 occupy words 4..8; nested starts at word 9.
        let shader_chunk = chunk_with_nested(
            b"m3SH",
            &[0x0000_0007, 0x0000_0008, 0x0000_0009, 0x0000_000A, 9],
            &nested,
        );

        // m3SL: count/field1/nested offset; m3SH starts at chunk word 8.
        let library_chunk = chunk_with_nested(b"m3SL", &[1, 4, 8, 0], &shader_chunk);
        // m3LM: count/field1/nested offset; m3Ml starts at chunk word 8.
        let list_chunk = chunk_with_nested(b"m3LM", &[1, 2, 8, 0], &entry_chunk);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&list_chunk);
        bytes.extend_from_slice(&library_chunk);
        let library = Mtl3Library::parse(&bytes).expect("parse inner chunks");

        let list = library.material_list().expect("material list");
        assert_eq!(list.entries.len(), 1);
        let entry = &list.entries[0];
        assert_eq!(entry.value, 0x1234_5678);
        assert_eq!(entry.nested_offset_words, 8);
        assert_eq!(entry.definitions.len(), 1);
        let definition = &entry.definitions[0];
        assert_eq!(definition.field_10, 0x5566_7788_1122_3344);
        assert_eq!(definition.field_18, 0xDDEE_FF00_99AA_BBCC);
        assert_eq!(definition.field_20, 2);
        assert_eq!(definition.field_24, 3);
        assert_eq!(definition.offset_28_words, 24);
        assert_eq!(definition.offset_2c_words, 28);
        assert_eq!(definition.offset_30_words, 29);
        assert_eq!(definition.offset_34_words, 31);
        assert_eq!(definition.field_38, 1);
        assert_eq!(definition.offset_3c_words, 32);
        assert_eq!(definition.offset_40_words, 34);
        assert_eq!(definition.field_44, 1);
        assert_eq!(definition.offset_48_words, 35);
        assert_eq!(definition.offset_4c_words, 37);
        assert_eq!(definition.field_50, 0x0BAD_C0DE);
        assert_eq!(
            definition.u64_keys_20,
            vec![0x1122_3344_5566_7788, 0x99AA_BBCC_DDEE_FF00]
        );
        assert_eq!(definition.u16_values_20, vec![0x1234, 0x5678]);
        assert_eq!(definition.u32_values_20, vec![0x1111_2222, 0x3333_4444]);
        assert_eq!(definition.bytes_24, vec![0xAA, 0xBB, 0xCC]);
        assert_eq!(definition.u64_keys_38, vec![0x0102_0304_0506_0708]);
        assert_eq!(definition.u32_values_38, vec![0x0A0B_0C0D]);
        assert_eq!(definition.u64_keys_44, vec![0x1112_1314_1516_1718]);
        assert_eq!(definition.u32_values_44, vec![0x191A_1B1C]);
        let semantics = definition.semantics();
        assert_eq!(semantics.definition_hash_a, 0x5566_7788_1122_3344);
        assert_eq!(semantics.definition_hash_b, 0xDDEE_FF00_99AA_BBCC);
        assert_eq!(semantics.raw_blob, vec![0xAA, 0xBB, 0xCC]);
        assert_eq!(semantics.flags, 0x0BAD_C0DE);
        let primary = semantics
            .primary_entry(0x1122_3344_5566_7788)
            .expect("primary entry");
        assert_eq!(primary.value_u16, Some(0x1234));
        assert_eq!(primary.value_u32, Some(0x1111_2222));
        assert!(semantics.primary_entry(0xFFFF).is_none());
        assert_eq!(
            semantics.secondary_value(0x0102_0304_0506_0708),
            Some(0x0A0B_0C0D)
        );
        assert_eq!(
            semantics.tertiary_value(0x1112_1314_1516_1718),
            Some(0x191A_1B1C)
        );

        let shader_library = library.shader_library().expect("shader library");
        assert_eq!(shader_library.shaders.len(), 1);
        let shader = &shader_library.shaders[0];
        assert_eq!(shader.field_10, 7);
        assert_eq!(shader.field_14, 8);
        assert_eq!(shader.field_18, (0x0000_000A_u64 << 32) | 9);
        assert_eq!(shader.nested_offset_words, 9);
        assert_eq!(shader.params.len(), 1);
        let param = &shader.params[0];
        assert_eq!(param.entry_count, 1);
        assert_eq!(param.field_14, 1);
        assert_eq!(param.field_18, 2);
        assert_eq!(param.entries.len(), 1);
        assert_eq!(param.entries[0].value0, 2);
        assert_eq!(param.entries[0].value1, 4);
        assert_eq!(param.entries[0].offset_08_words, 16);
        assert_eq!(param.entries[0].offset_0c_words, 20);
        assert_eq!(param.entries[0].offset_10_words, 21);
        assert_eq!(
            param.entries[0].u64_values,
            vec![0x1122_3344_5566_7788, 0x99AA_BBCC_DDEE_FF00]
        );
        assert_eq!(param.entries[0].u16_values, vec![0xAAAA, 0xBBBB]);
        assert_eq!(param.entries[0].u32_values, vec![0x1234_5678, 0x9ABC_DEF0]);
        assert_eq!(param.aux0_values, vec![0x7777]);
        assert_eq!(param.aux1_values, vec![0x8888, 0x9999]);
        assert_eq!(shader.tables.len(), 2);
        assert_eq!(shader.tables[0].tag, MTL3_NESTED_SHADER_STREAM);
        assert_eq!(shader.tables[0].field_10, 3);
        assert_eq!(shader.tables[0].count_1c, 3);
        assert_eq!(shader.tables[0].offset_24_words, 17);
        assert_eq!(
            shader.tables[0].u64_values_14,
            vec![
                0x0102_0304_0506_0708,
                0x1112_1314_1516_1718,
                0x2122_2324_2526_2728
            ]
        );
        assert_eq!(shader.tables[0].u16_values_24, vec![0xAAAA, 0xBBBB, 0xCCCC]);
        assert_eq!(shader.tables[0].u16_values_28, vec![0xDDDD]);
        assert_eq!(shader.tables[1].tag, MTL3_NESTED_SHADER_TABLE);
        assert_eq!(shader.tables[1].field_10, 2);
        assert_eq!(shader.tables[1].count_1c, 2);
        assert_eq!(shader.tables[1].offset_28_words, 16);
        assert_eq!(
            shader.tables[1].u64_values_14,
            vec![0x3132_3334_3536_3738, 0x4142_4344_4546_4748]
        );
        assert_eq!(shader.tables[1].u16_values_24, vec![0xE1E1, 0xE2E2]);
        assert_eq!(shader.tables[1].u16_values_28, vec![0xE3E3]);
        assert_eq!(shader.definitions.len(), 1);
        assert_eq!(shader.definitions[0].field_10, 0x5566_7788_1122_3344);
        let layout = shader.upload_layout();
        assert_eq!(layout.param_entry_count, 1);
        assert!(layout.param_inline);
        assert_eq!(layout.param_aux0_bytes, 4);
        assert_eq!(layout.param_aux1_bytes, 4);
        assert_eq!(layout.param_entry_bytes, 20);
        assert_eq!(layout.param_value_offset, 16);
        assert_eq!(layout.param_entry_value1_bytes, 4);
        assert_eq!(layout.table_array_bytes, 20);
        assert_eq!(layout.table_field_words, 5);
        assert_eq!(layout.total_bytes, 40);
        assert_eq!(layout.second_offset, 56);
        let copy = shader.build_upload_copy();
        assert_eq!(copy.entries.len(), 1);
        assert_eq!(copy.entries[0].value0, 2);
        assert_eq!(copy.entries[0].value1, 4);
        assert_eq!(copy.entries[0].primary_offset, 0);
        assert_eq!(copy.entries[0].secondary_u16_offset, 0);
        assert_eq!(copy.entries[0].secondary_u32_offset, 4);
        assert_eq!(copy.aux0_offset, 12);
        assert_eq!(copy.aux1_offset, 16);
        assert_eq!(copy.table_primary_offset, 16);
        assert_eq!(copy.table_secondary_offset, 20);
        assert_eq!(copy.primary_bytes.len(), 56);
        assert_eq!(copy.secondary_bytes.len(), 40);
        assert_eq!(copy.required_bytes, 120);
        assert_eq!(
            &copy.primary_bytes[..16],
            [0x1122_3344_5566_7788u64, 0x99AA_BBCC_DDEE_FF00]
                .map(u64::to_le_bytes)
                .concat()
        );
        assert_eq!(
            &copy.secondary_bytes[16..20],
            [0x8888u16, 0x9999].map(u16::to_le_bytes).concat()
        );
        assert_eq!(
            &copy.secondary_bytes[36..38],
            [0xDDDDu16].map(u16::to_le_bytes).concat()
        );
    }

    #[test]
    fn rejects_invalid_mtl3_chunk_and_offsets() {
        assert!(Mtl3Library::parse(b"m3S2").is_err());
        let mut s2 = vec![0u32; 8];
        s2[0] = 2;
        s2[1] = 6;
        let bytes = chunk_words(b"m3S2", 2, 0, &s2);
        assert!(matches!(
            Mtl3Library::parse(&bytes),
            Err(M3Error::InvalidIndex { .. })
        ));
    }

    #[test]
    fn editable_library_patches_shader_and_material_fields() {
        let mut s2 = vec![0u32; 60];
        s2[0] = 1;
        s2[1] = 6;
        let rec = 2;
        s2[rec + 4] = 5_446_714;
        s2[rec + 5] = 9_999_999;
        s2[rec + 6] = 0x1000;
        s2[rec + 13] = 1;
        s2[rec + 14] = 50;
        s2[rec + 19] = 1;
        s2[rec + 20] = 52;
        s2[rec + 36] = 1;
        s2[rec + 37] = 50;
        s2[rec + 39] = 1;
        s2[rec + 40] = 52;
        s2[rec + 38] = 54;
        s2[50 - 4] = 0x1111_2222;
        s2[51 - 4] = 0x3333_4444;
        s2[52 - 4] = 0x5555_6666;
        s2[53 - 4] = 0x7777_8888;
        s2[54 - 4] = 3_922_869;
        let s2_chunk = chunk_words(b"m3S2", 2, 0, &s2);

        let mut m2 = vec![0u32; 40];
        m2[0] = 1;
        m2[1] = 6;
        let mrec = 2;
        for (index, word) in [0x1111_1111u32, 0x2222_2222, 0x3333_3333, 0x4444_4444]
            .into_iter()
            .enumerate()
        {
            m2[mrec + index] = word;
        }
        m2[mrec + 12] = 1;
        m2[mrec + 13] = 4;
        m2[mrec + 14] = 34;
        m2[mrec + 15] = 30;
        m2[mrec + 18] = 1;
        m2[mrec + 19] = 36;
        m2[mrec + 20] = 38;
        m2[26] = 14;
        m2[27] = 0;
        m2[28] = 1.0f32.to_bits();
        m2[29] = 0;
        m2[30] = 0xAAAA_BBBB;
        m2[31] = 0xCCCC_DDDD;
        m2[32] = 0x1234_5678;
        m2[33] = 0x9ABC_DEF0;
        m2[34] = 547_9732;
        let m2_chunk = chunk_words(b"m3M2", 2, 0, &m2);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&s2_chunk);
        bytes.extend_from_slice(&m2_chunk);
        let original = bytes.clone();
        let mut editable = Mtl3EditableLibrary::parse(&bytes).expect("parse editable");
        editable
            .set_shader_file_data_id(0, 5_446_715)
            .expect("shader fdid");
        editable
            .set_shader_secondary_file_data_id(0, 6_649_072)
            .expect("secondary fdid");
        editable.set_shader_flags(0, 0x2000).expect("flags");
        editable
            .set_shader_texture_file_data_id(0, 3_922_869)
            .expect("texture fdid");
        editable
            .set_material_uniform_float(0, 0, -0.25)
            .expect("uniform float");
        editable
            .set_material_sampler_resource_id(0, 0, 3_922_869)
            .expect("sampler resource");
        assert_ne!(editable.bytes(), original.as_slice());
        let library = editable.library();
        let shader = &library.shader_set().expect("shader set").records[0];
        assert_eq!(shader.shader_file_data_id, 5_446_715);
        assert_eq!(shader.secondary_file_data_id, 6_649_072);
        assert_eq!(shader.flags, 0x2000);
        assert_eq!(shader.texture_file_data_id, Some(3_922_869));
        let material = &library.material_set().expect("material set").records[0];
        assert_eq!(material.uniform_data_words[2], (-0.25_f32).to_bits());
        assert_eq!(material.sampler_resource_ids[0], 3_922_869);
        assert!(editable.set_shader_flags(9, 0).is_err());
        assert!(editable.set_material_uniform_float(0, 9, 0.5).is_err());
        assert!(editable.set_material_uniform_float(0, 0, f32::NAN).is_err());
        assert!(editable.set_material_sampler_resource_id(0, 9, 1).is_err());
        let reparsed = Mtl3Library::parse(editable.bytes()).expect("reparse edited");
        assert_eq!(reparsed, *editable.library());
    }

    #[test]
    fn editable_library_duplicates_and_removes_records_with_relocation() {
        // m3S2: one compact record (42 words at chunk word 6) plus an
        // 8-word tail at chunk word 48 with sampler hash, texture FDID, and an
        // unknown tail pointer chain.
        let mut s2 = vec![0u32; 52];
        s2[0] = 1;
        s2[1] = 6;
        let rec = 2;
        s2[rec + 4] = 5_446_714;
        s2[rec + 5] = 6_684_718;
        s2[rec + 6] = 0x1000;
        s2[rec + 8] = 52;
        s2[rec + 13] = 1;
        s2[rec + 14] = 48;
        s2[rec + 38] = 50;
        s2[44] = 0xAAAA;
        s2[45] = 0xBBBB;
        s2[46] = 3_922_869;
        s2[47] = 0;
        s2[48] = 54;
        s2[49] = 0;
        s2[50] = 0xDEAD_BEEF;
        s2[51] = 0;
        let s2_chunk = chunk_words(b"m3S2", 2, 0, &s2);
        let mut editable = Mtl3EditableLibrary::parse(&s2_chunk).expect("parse s2");
        editable
            .duplicate_shader_record(0, 0)
            .expect("duplicate shader");
        let set = editable.library().shader_set().expect("shader set").clone();
        assert_eq!(set.records.len(), 2);
        for record in &set.records {
            assert_eq!(record.shader_file_data_id, 5_446_714);
            assert_eq!(record.secondary_file_data_id, 6_684_718);
            assert_eq!(record.texture_file_data_id, Some(3_922_869));
            assert_eq!(record.vertex_sampler_hashes, vec![0xBBBB_0000_AAAAu64]);
            assert_eq!(record.raw_words[4], 94);
        }
        let duplicated_shader_bytes = editable.bytes().to_vec();
        editable
            .rewrite_full()
            .expect("full rewrite after shader duplicate");
        assert_eq!(editable.bytes(), duplicated_shader_bytes.as_slice());
        assert!(editable.duplicate_shader_record(2, 0).is_err());
        assert!(editable.duplicate_shader_record(0, 9).is_err());
        assert!(editable.remove_shader_record(9).is_err());
        editable.remove_shader_record(0).expect("remove shader");
        assert_eq!(editable.bytes(), s2_chunk.as_slice());
        let restored = editable.library().shader_set().expect("restored set");
        assert_eq!(restored.records.len(), 1);
        assert_eq!(restored.records[0].raw_words[4], 52);

        // m3M2: one compact record (24 words at chunk word 6) plus a 3-word
        // tail at chunk word 30 with sampler hash/resource data.
        let mut m2 = vec![0u32; 29];
        m2[0] = 1;
        m2[1] = 6;
        let mrec = 2;
        for index in 0..4 {
            m2[mrec + index] = 0x1111_1111;
        }
        m2[mrec + 8] = 31;
        m2[mrec + 18] = 1;
        m2[mrec + 19] = 30;
        m2[mrec + 20] = 32;
        m2[26] = 0x1234_5678;
        m2[27] = 0x9ABC_DEF0;
        m2[28] = 5_479_732;
        let m2_chunk = chunk_words(b"m3M2", 2, 0, &m2);
        let mut editable = Mtl3EditableLibrary::parse(&m2_chunk).expect("parse m2");
        editable
            .duplicate_material_record(0, 0)
            .expect("duplicate material");
        let set = editable
            .library()
            .material_set()
            .expect("material set")
            .clone();
        assert_eq!(set.records.len(), 2);
        for record in &set.records {
            assert_eq!(record.guid, [0x11; 16]);
            assert_eq!(record.sampler_hashes, vec![0x9ABC_DEF0_1234_5678]);
            assert_eq!(record.sampler_resource_ids, vec![5_479_732]);
            assert_eq!(record.raw_words[4], 55);
        }
        let duplicated_material_bytes = editable.bytes().to_vec();
        editable
            .rewrite_full()
            .expect("full rewrite after material duplicate");
        assert_eq!(editable.bytes(), duplicated_material_bytes.as_slice());
        assert!(editable.duplicate_material_record(2, 0).is_err());
        assert!(editable.remove_material_record(9).is_err());
        editable.remove_material_record(0).expect("remove material");
        assert_eq!(editable.bytes(), m2_chunk.as_slice());
        let restored = editable.library().material_set().expect("restored set");
        assert_eq!(restored.records.len(), 1);
        assert_eq!(restored.records[0].raw_words[4], 31);
    }

    #[test]
    fn typed_m3lm_m3sl_m3md_encoders_round_trip() {
        let definition = Mtl3MaterialDefinition {
            version: 2,
            field_10: 0x1111_2222_3333_4444,
            field_18: 0x5555_6666_7777_8888,
            field_20: 2,
            field_24: 3,
            field_38: 1,
            field_44: 1,
            field_50: 0x0BAD_C0DE,
            u64_keys_20: vec![0xAAAA_BBBB_CCCC_DDDD, 0x1234_5678_9ABC_DEF0],
            u16_values_20: vec![0x1111, 0x2222],
            u32_values_20: vec![0x3333_4444, 0x5555_6666],
            bytes_24: vec![0xAA, 0xBB, 0xCC],
            u64_keys_38: vec![0x9999_8888_7777_6666],
            u32_values_38: vec![0xABCD_EF01],
            u64_keys_44: vec![0xFEDC_BA98_7654_3210],
            u32_values_44: vec![0x1020_3040],
            ..Default::default()
        };
        let list = Mtl3MaterialList {
            version: 2,
            field1: 7,
            count: 1,
            entries: vec![Mtl3MaterialEntry {
                version: 2,
                value: 0xCAFE_BABE,
                definitions: vec![definition.clone()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let list_bytes = encode_material_list(&list).expect("encode m3LM");
        let parsed_list = Mtl3Library::parse(&list_bytes).expect("parse m3LM");
        let parsed_list = parsed_list.material_list().expect("m3LM");
        assert_eq!(parsed_list.entries.len(), 1);
        assert_eq!(parsed_list.entries[0].value, 0xCAFE_BABE);
        assert_eq!(
            parsed_list.entries[0].definitions[0].semantics(),
            definition.semantics()
        );

        let shader = Mtl3Shader {
            version: 2,
            field_10: 5,
            field_14: 6,
            field_18: 0xAAAA_BBBB_CCCC_DDDD,
            params: vec![Mtl3ShaderParam {
                version: 2,
                entry_count: 1,
                field_14: 2,
                field_18: 1,
                entries: vec![Mtl3ShaderParamEntry {
                    value0: 1,
                    value1: 4,
                    reserved: 9,
                    u64_values: vec![0x1122_3344_5566_7788],
                    u16_values: vec![0x99AA],
                    u32_values: vec![0xBBCC_DDEE],
                    ..Default::default()
                }],
                aux0_values: vec![0x1111, 0x2222],
                aux1_values: vec![0x3333],
                ..Default::default()
            }],
            tables: vec![Mtl3ShaderTable {
                tag: MTL3_NESTED_SHADER_STREAM,
                version: 2,
                field_10: 1,
                field_18: 2,
                count_1c: 2,
                count_20: 1,
                u64_values_14: vec![0x0102_0304_0506_0708],
                u16_values_24: vec![0x1111, 0x2222],
                u16_values_28: vec![0x3333],
                ..Default::default()
            }],
            definitions: vec![definition.clone()],
            ..Default::default()
        };
        let library = Mtl3ShaderLibrary {
            version: 2,
            field1: 4,
            shader_count: 1,
            shaders: vec![shader],
            ..Default::default()
        };
        let library_bytes = encode_shader_library(&library).expect("encode m3SL");
        let parsed_library = Mtl3Library::parse(&library_bytes).expect("parse m3SL");
        let parsed_library = parsed_library.shader_library().expect("m3SL");
        assert_eq!(parsed_library.shaders.len(), 1);
        let parsed_shader = &parsed_library.shaders[0];
        assert_eq!(parsed_shader.params.len(), 1);
        assert_eq!(
            parsed_shader.params[0].entries[0].u32_values,
            vec![0xBBCC_DDEE]
        );
        assert_eq!(parsed_shader.tables.len(), 1);
        assert_eq!(parsed_shader.tables[0].u16_values_28, vec![0x3333]);
        assert_eq!(
            parsed_shader.definitions[0].semantics(),
            definition.semantics()
        );
    }

    fn definition_chunk_with_arrays_and_tail() -> Vec<u8> {
        let mut words = vec![0u32; 23];
        // Fixed m3MD fields: field_20 = 1 primary entry, field_24 = 0 bytes,
        // field_38 = 0, field_44 = 0, field_50 = flags.
        words[4] = 1;
        words[6] = 21; // offset_28_words -> u64[1]
        words[7] = 23; // offset_2c_words -> u16[1]
        words[8] = 24; // offset_30_words -> u32[1]
        words[16] = 0x0BAD_C0DE;
        words[17] = 0x5566_7788;
        words[18] = 0x1122_3344;
        words[19] = 0x0000_1234;
        words[20] = 0x9ABC_DEF0;
        words[21] = 0xCAFE_BABE; // unknown tail word 0
        words[22] = 0xDEAD_BEEF; // unknown tail word 1
        chunk_words(b"m3MD", 2, 0, &words)
    }

    fn comprehensive_mtl3_library_bytes() -> Vec<u8> {
        // m3S2 with one extra header word and two unknown tail words.
        let mut s2_payload = vec![0u32; 47];
        s2_payload[0] = 1;
        s2_payload[1] = 7;
        s2_payload[2] = 0x1122_3344;
        let s2_record = 3;
        s2_payload[s2_record + 4] = 5_446_714;
        s2_payload[s2_record + 5] = 6_684_718;
        s2_payload[s2_record + 6] = 0x1000;
        s2_payload[s2_record + 7] = 0x77;
        s2_payload[3 + 42] = 0xAAAA_BBBB;
        s2_payload[3 + 43] = 0xCCCC_DDDD;
        let s2 = chunk_words(b"m3S2", 2, 4, &s2_payload);

        // m3M2 with one extra header word and two unknown tail words.
        let mut m2_payload = vec![0u32; 29];
        m2_payload[0] = 1;
        m2_payload[1] = 7;
        m2_payload[2] = 0x5566_7788;
        let m2_record = 3;
        for index in 0..4 {
            m2_payload[m2_record + index] = 0x1111_1111;
        }
        m2_payload[3 + 24] = 0x1234_5678;
        m2_payload[3 + 25] = 0x9ABC_DEF0;
        let m2 = chunk_words(b"m3M2", 2, 5, &m2_payload);

        let database = chunk_words(b"m3BD", 2, 7, &[3, 5, 6, 7, 0xAAAA, 0xBBBB]);

        let definition = definition_chunk_with_arrays_and_tail();
        let unknown_entry = chunk_words(b"MENT", 2, 11, &[0x1111_2222]);
        let entry_payload = [0x1234_5678u32, 8, 0, 0];
        let mut entry_nested = Vec::new();
        entry_nested.extend_from_slice(&definition);
        entry_nested.extend_from_slice(&unknown_entry);
        entry_nested.extend_from_slice(&[0u32; 4].map(u32::to_le_bytes).concat());
        let entry = chunk_with_nested(b"m3Ml", &entry_payload, &entry_nested);
        let unknown_list = chunk_words(b"NLST", 2, 12, &[0x3333_4444]);
        let mut list_nested = Vec::new();
        list_nested.extend_from_slice(&entry);
        list_nested.extend_from_slice(&unknown_list);
        list_nested.extend_from_slice(&[0u32; 4].map(u32::to_le_bytes).concat());
        let list = chunk_with_nested(b"m3LM", &[1, 2, 8, 0], &list_nested);

        // m3SP with one inline entry, aux arrays, and two unknown tail words.
        let mut param_words = vec![0u32; 23];
        param_words[0] = 1;
        param_words[1] = 1;
        param_words[2] = 2;
        param_words[3] = 10;
        param_words[4] = 23;
        param_words[5] = 24;
        param_words[6] = 2;
        param_words[7] = 4;
        param_words[8] = 16;
        param_words[9] = 20;
        param_words[10] = 21;
        param_words[12] = 0x5566_7788;
        param_words[13] = 0x1122_3344;
        param_words[14] = 0xDDEE_FF00;
        param_words[15] = 0x99AA_BBCC;
        param_words[16] = 0xBBBB_AAAA;
        param_words[17] = 0x1234_5678;
        param_words[18] = 0x9ABC_DEF0;
        param_words[19] = 0x0000_7777;
        param_words[20] = 0x9999_8888;
        param_words[21] = 0xCAFE_BABE;
        param_words[22] = 0xDEAD_BEEF;
        let param = chunk_words(b"m3SP", 2, 13, &param_words);

        let mut stream_words = vec![0u32; 16];
        stream_words[0] = 3;
        stream_words[1] = 11;
        stream_words[3] = 3;
        stream_words[4] = 1;
        stream_words[5] = 17;
        stream_words[6] = 19;
        stream_words[7] = 0x0506_0708;
        stream_words[8] = 0x0102_0304;
        stream_words[9] = 0x1516_1718;
        stream_words[10] = 0x1112_1314;
        stream_words[11] = 0x2526_2728;
        stream_words[12] = 0x2122_2324;
        stream_words[13] = 0xBBBB_AAAA;
        stream_words[14] = 0x0000_CCCC;
        stream_words[15] = 0x0000_DDDD;
        let stream = chunk_words(b"m3SS", 2, 14, &stream_words);

        let mut table_words = vec![0u32; 13];
        table_words[0] = 2;
        table_words[1] = 11;
        table_words[3] = 2;
        table_words[4] = 1;
        table_words[5] = 15;
        table_words[6] = 16;
        table_words[7] = 0x3536_3738;
        table_words[8] = 0x3132_3334;
        table_words[9] = 0x4546_4748;
        table_words[10] = 0x4142_4344;
        table_words[11] = 0xE2E2_E1E1;
        table_words[12] = 0x0000_E3E3;
        let table = chunk_words(b"m3ST", 2, 15, &table_words);

        let unknown_shader = chunk_words(b"NSHD", 2, 16, &[0x0102_0304]);
        let mut shader_nested = Vec::new();
        shader_nested.extend_from_slice(&param);
        shader_nested.extend_from_slice(&stream);
        shader_nested.extend_from_slice(&table);
        shader_nested.extend_from_slice(&definition);
        shader_nested.extend_from_slice(&unknown_shader);
        shader_nested.extend_from_slice(&[0u32; 4].map(u32::to_le_bytes).concat());
        let shader = chunk_with_nested(b"m3SH", &[7, 8, 9, 10, 9], &shader_nested);
        let unknown_shader_library = chunk_words(b"NSLB", 2, 17, &[0x0506_0708]);
        let mut library_nested = Vec::new();
        library_nested.extend_from_slice(&shader);
        library_nested.extend_from_slice(&unknown_shader_library);
        library_nested.extend_from_slice(&[0u32; 4].map(u32::to_le_bytes).concat());
        let shader_library = chunk_with_nested(b"m3SL", &[1, 4, 8, 0], &library_nested);

        let mut out = Vec::new();
        for chunk in [
            s2,
            m2,
            database,
            list,
            shader_library,
            chunk_words(b"NRAW", 2, 18, &[0x9988_7766, 0x5544_3322]),
        ] {
            out.extend_from_slice(&chunk);
        }
        out
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn full_typed_library_encode_preserves_unknowns_tails_and_nested_chunks() {
        let bytes = comprehensive_mtl3_library_bytes();
        let library = Mtl3Library::parse(&bytes).expect("parse comprehensive library");
        let encoded = library.encode().expect("full encode");
        assert_eq!(encoded, bytes);
        let reparsed = Mtl3Library::parse(&encoded).expect("reparse encoded");
        assert_eq!(reparsed, library);

        let shader_set = library.shader_set().expect("m3S2");
        assert_eq!(shader_set.extra_header_words, vec![0x1122_3344]);
        assert_eq!(shader_set.tail_words, vec![0xAAAA_BBBB, 0xCCCC_DDDD]);
        let material_set = library.material_set().expect("m3M2");
        assert_eq!(material_set.extra_header_words, vec![0x5566_7788]);
        assert_eq!(material_set.tail_words, vec![0x1234_5678, 0x9ABC_DEF0]);
        let list = library.material_list().expect("m3LM");
        assert_eq!(list.unknown_subchunks.len(), 1);
        assert_eq!(list.unknown_subchunks[0].tag, u32::from_le_bytes(*b"NLST"));
        assert_eq!(list.tail_bytes, vec![0u8; 16]);
        let entry = &list.entries[0];
        assert_eq!(entry.unknown_subchunks[0].tag, u32::from_le_bytes(*b"MENT"));
        assert_eq!(entry.tail_bytes, vec![0u8; 16]);
        assert_eq!(entry.definitions[0].tail_bytes.len(), 8);
        assert_eq!(
            &entry.definitions[0].tail_bytes[..4],
            &0xCAFE_BABEu32.to_le_bytes()
        );
        let shader_library = library.shader_library().expect("m3SL");
        assert_eq!(shader_library.unknown_subchunks.len(), 1);
        assert_eq!(
            shader_library.unknown_subchunks[0].tag,
            u32::from_le_bytes(*b"NSLB")
        );
        assert_eq!(shader_library.tail_bytes, vec![0u8; 16]);
        let shader = &shader_library.shaders[0];
        assert_eq!(shader.unknown_subchunks.len(), 1);
        assert_eq!(
            shader.unknown_subchunks[0].tag,
            u32::from_le_bytes(*b"NSHD")
        );
        assert_eq!(shader.tail_bytes, vec![0u8; 16]);
        assert_eq!(shader.params[0].tail_bytes.len(), 8);
        assert_eq!(shader.tables[0].tag, MTL3_NESTED_SHADER_STREAM);
        assert_eq!(shader.tables[1].tag, MTL3_NESTED_SHADER_TABLE);
        assert_eq!(shader.definitions[0].tail_bytes.len(), 8);

        let mut editable = Mtl3EditableLibrary::parse(&bytes).expect("editable");
        editable.rewrite_full().expect("full rewrite");
        assert_eq!(editable.bytes(), bytes.as_slice());
        assert_eq!(editable.library(), &library);
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn editable_library_inserts_and_removes_all_nested_chunk_kinds() {
        let bytes = comprehensive_mtl3_library_bytes();
        let mut editable = Mtl3EditableLibrary::parse(&bytes).expect("editable");
        let unknown = Mtl3NestedChunk {
            tag: u32::from_le_bytes(*b"NEST"),
            version: 2,
            size_words: 0,
            unknown: 9,
            payload: vec![1, 2, 3, 4],
            subchunks: Vec::new(),
        };
        editable
            .insert_shader_library_unknown_subchunk(1, unknown.clone())
            .expect("insert m3SL unknown");
        editable.rewrite_full().expect("rewrite after m3SL insert");
        assert_eq!(
            editable
                .library()
                .shader_library()
                .expect("m3SL")
                .unknown_subchunks
                .len(),
            2
        );
        editable
            .remove_shader_library_unknown_subchunk(1)
            .expect("remove m3SL unknown");
        editable.rewrite_full().expect("rewrite after m3SL remove");
        assert_eq!(editable.bytes(), bytes.as_slice());

        let param = Mtl3ShaderParam {
            version: 2,
            ..Default::default()
        };
        editable
            .insert_shader_param(0, 1, param)
            .expect("insert param");
        editable
            .insert_shader_table(
                0,
                0,
                Mtl3ShaderTable {
                    tag: MTL3_NESTED_SHADER_STREAM,
                    version: 2,
                    ..Default::default()
                },
            )
            .expect("insert table");
        editable
            .insert_shader_definition(0, 1, Mtl3MaterialDefinition::default())
            .expect("insert shader definition");
        editable
            .insert_material_entry_definition(0, 1, Mtl3MaterialDefinition::default())
            .expect("insert entry definition");
        editable
            .rewrite_full()
            .expect("rewrite with typed insertions");
        let reparsed = Mtl3Library::parse(editable.bytes()).expect("reparse inserted");
        let shader = &reparsed.shader_library().expect("m3SL").shaders[0];
        assert_eq!(shader.params.len(), 2);
        assert_eq!(shader.tables.len(), 3);
        assert_eq!(shader.definitions.len(), 2);
        let entry = &reparsed.material_list().expect("m3LM").entries[0];
        assert_eq!(entry.definitions.len(), 2);
        editable.remove_shader_param(0, 1).expect("remove param");
        editable.remove_shader_table(0, 0).expect("remove table");
        editable
            .remove_shader_definition(0, 1)
            .expect("remove shader definition");
        editable
            .remove_material_entry_definition(0, 1)
            .expect("remove entry definition");
        editable.rewrite_full().expect("rewrite restored");
        assert_eq!(editable.bytes(), bytes.as_slice());

        assert!(
            editable
                .insert_shader_table(
                    0,
                    0,
                    Mtl3ShaderTable {
                        tag: u32::from_le_bytes(*b"NOPE"),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        assert!(
            editable
                .insert_shader_param(9, 0, Mtl3ShaderParam::default())
                .is_err()
        );
        assert!(editable.remove_shader_param(0, 9).is_err());
        assert!(editable.remove_shader_table(0, 9).is_err());
        assert!(editable.remove_shader_definition(0, 9).is_err());
        assert!(editable.remove_material_entry_definition(0, 9).is_err());
        assert!(editable.remove_shader_library_unknown_subchunk(9).is_err());
        assert!(
            editable
                .insert_shader_library_unknown_subchunk(9, unknown)
                .is_err()
        );
    }
}
