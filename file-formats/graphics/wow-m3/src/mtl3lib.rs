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
    /// Nested `m3Ml` entry chunks.
    pub entries: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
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
    /// Parsed `m3SH` chunks with their nested `m3SP` subchunks.
    pub shaders: Vec<Mtl3NestedChunk>,
    /// Raw payload bytes after the 16-byte header.
    pub payload: Vec<u8>,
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

fn parse_nested_chunk_stream(
    chunk_bytes: &[u8],
    start_word: usize,
    end_word: usize,
) -> Result<Vec<Mtl3NestedChunk>, M3Error> {
    let words = chunk_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect::<Vec<_>>();
    let mut chunks = Vec::new();
    let mut word = start_word;
    while word < end_word {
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
                size: size_words_usize * 4,
                offset: base,
            });
        }
        let next_word =
            word.checked_add(size_words_usize)
                .ok_or_else(|| M3Error::InvalidIndex {
                    index: word,
                    kind: "mtl3lib nested chunk".to_string(),
                    count: words.len(),
                })?;
        if next_word > end_word || next_word > words.len() {
            return Err(M3Error::InvalidChunkSize {
                tag: tag_string(tag),
                size: size_words_usize * 4,
                offset: base,
            });
        }
        let payload_start = word * 4 + 16;
        let payload_end = next_word * 4;
        let payload = chunk_bytes
            .get(payload_start..payload_end)
            .unwrap_or_default()
            .to_vec();
        let mut subchunks = Vec::new();
        if tag == MTL3_NESTED_SHADER {
            let offset = payload_word(&payload, 4) as usize;
            if offset >= 4 && offset < next_word - word {
                let nested_start = word + offset;
                subchunks = parse_nested_chunk_stream(chunk_bytes, nested_start, next_word)?;
            }
        }
        chunks.push(Mtl3NestedChunk {
            tag,
            version,
            size_words,
            unknown,
            payload,
            subchunks,
        });
        word = next_word;
    }
    Ok(chunks)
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
    let entries = if nested_start >= 4 && nested_start < total_words {
        parse_nested_chunk_stream(chunk_bytes, nested_start, total_words)?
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
        payload: payload.to_vec(),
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
    let shaders = if nested_start >= 4 && nested_start < total_words {
        parse_nested_chunk_stream(chunk_bytes, nested_start, total_words)?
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
        payload: payload.to_vec(),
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
    Ok(Mtl3ShaderSet {
        version,
        unknown,
        record_count,
        records_offset_words,
        records,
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
    Ok(Mtl3MaterialSet {
        version,
        unknown,
        record_count,
        records_offset_words,
        records,
    })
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
        sl[20] = 4;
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
        assert_eq!(list.entries[0].tag, MTL3_NESTED_MATERIAL_ENTRY);
        assert_eq!(list.entries[0].payload.len(), 16);
        let Mtl3Chunk::ShaderLibrary(shader_library) = &library.chunks[2] else {
            panic!("expected shader library");
        };
        assert_eq!(shader_library.shader_count, 1);
        assert_eq!(shader_library.field1, 9);
        assert_eq!(shader_library.nested_offset_words, 8);
        assert_eq!(shader_library.shaders.len(), 1);
        assert_eq!(shader_library.shaders[0].tag, MTL3_NESTED_SHADER);
        assert_eq!(shader_library.shaders[0].subchunks.len(), 1);
        assert_eq!(
            shader_library.shaders[0].subchunks[0].tag,
            MTL3_NESTED_SHADER_PARAM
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
}
