//! File reference chunks for M2 chunked format (MD21+)
//!
//! These chunks contain FileDataID references to external files that are
//! loaded separately from the main M2 model.

use std::io::{Cursor, Read, Seek};

use crate::chunks::animation::M2Animation;
use crate::chunks::attachment::M2Attachment;
use crate::chunks::bone::M2Bone;
use crate::chunks::infrastructure::ChunkReader;
use crate::error::{M2Error, Result};
use crate::io_ext::ReadExt;

/// SFID chunk - Skin File References
/// Contains an array of FileDataIDs for skin files (.skin files)
#[derive(Debug, Clone)]
pub struct SkinFileIds {
    /// Array of FileDataIDs for skin files
    pub ids: Vec<u32>,
}

impl SkinFileIds {
    /// Read SFID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let count = reader.chunk_size() / 4; // Each ID is 4 bytes
        let mut ids = Vec::with_capacity(count as usize);

        for _ in 0..count {
            ids.push(reader.read_u32_le()?);
        }

        Ok(SkinFileIds { ids })
    }

    /// Get the number of skin file IDs
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Check if there are no skin file IDs
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Get a skin file ID by index
    pub fn get(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied()
    }

    /// Iterate over all skin file IDs
    pub fn iter(&self) -> std::slice::Iter<'_, u32> {
        self.ids.iter()
    }
}

/// AFID chunk - Animation File References
/// Contains an array of FileDataIDs for external animation files (.anim files)
#[derive(Debug, Clone)]
pub struct AnimationFileIds {
    /// Array of FileDataIDs for animation files
    pub ids: Vec<u32>,
}

impl AnimationFileIds {
    /// Read AFID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let count = reader.chunk_size() / 4; // Each ID is 4 bytes
        let mut ids = Vec::with_capacity(count as usize);

        for _ in 0..count {
            ids.push(reader.read_u32_le()?);
        }

        Ok(AnimationFileIds { ids })
    }

    /// Get the number of animation file IDs
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Check if there are no animation file IDs
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Get an animation file ID by index
    pub fn get(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied()
    }

    /// Iterate over all animation file IDs
    pub fn iter(&self) -> std::slice::Iter<'_, u32> {
        self.ids.iter()
    }
}

/// TXID chunk - Texture File References
/// Contains an array of FileDataIDs for texture files (.blp files)
#[derive(Debug, Clone)]
pub struct TextureFileIds {
    /// Array of FileDataIDs for texture files
    pub ids: Vec<u32>,
}

/// PFID chunk - Physics File Reference
/// Contains a single FileDataID for the physics file (.phys file)
#[derive(Debug, Clone)]
pub struct PhysicsFileId {
    /// FileDataID for the physics file
    pub id: u32,
}

/// SKID chunk - Skeleton File Reference
/// Contains a single FileDataID for the skeleton file (.skel file)
#[derive(Debug, Clone)]
pub struct SkeletonFileId {
    /// FileDataID for the skeleton file
    pub id: u32,
}

/// BFID chunk - Bone File References
/// Contains an array of FileDataIDs for bone files (.bone files)
#[derive(Debug, Clone)]
pub struct BoneFileIds {
    /// Array of FileDataIDs for bone files
    pub ids: Vec<u32>,
}

/// LDV1 chunk - Level of Detail Configuration (8.0.1+)
/// A single 16-byte record, not an array of per-level entries
#[derive(Debug, Clone)]
pub struct LodData {
    /// Unknown
    pub unknown_0: u16,
    /// Number of LOD levels (`_lod*.skin` files in SFID); max LOD is `lod_count - 1`
    pub lod_count: u16,
    /// Unknown, the client uses `clamp(740.0 / unknown_2, 0.5, 5.0)`
    pub unknown_2: f32,
    /// Per-LOD flags controlling whether particle emitters animate, indexed by current LOD
    pub particle_bone_lod: [u8; 4],
    /// Unknown
    pub unknown_4: u32,
}

/// Entry from a `.skel` file's `AFID` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkeletonAnimFileId {
    /// Animation ID
    pub animation_id: u16,
    /// Sub-animation / variation ID
    pub sub_animation_id: u16,
    /// Animation FileDataID
    pub file_data_id: u32,
}

/// Parsed `.skel` file contents.
///
/// `.skel` files are chunk streams with forward FourCC tags (`SKL1`, `SKA1`,
/// `SKB1`, `SKS1`, `SKPD`, `AFID`, `BFID`). Offsets in the fixed chunk
/// headers are relative to the start of that chunk's payload.
#[derive(Debug, Clone)]
pub struct SkeletonData {
    /// `SKL1` flags (0x100 in 7.3.2+ files)
    pub flags: u32,
    /// `SKL1` model name
    pub name: String,
    /// `SKS1` global loop lengths
    pub global_loops: Vec<u32>,
    /// `SKS1` animation sequences
    pub sequences: Vec<M2Animation>,
    /// `SKS1` sequence lookup table
    pub sequence_lookups: Vec<u16>,
    /// `SKB1` bone records
    pub bones: Vec<M2Bone>,
    /// `SKB1` key bone lookup table
    pub key_bone_lookup: Vec<u16>,
    /// `SKA1` attachment records
    pub attachments: Vec<M2Attachment>,
    /// `SKA1` attachment lookup table
    pub attachment_lookup: Vec<u16>,
    /// `SKPD` parent skeleton FileDataID
    pub parent_skel_file_id: Option<u32>,
    /// `AFID` animation file references
    pub animation_file_ids: Vec<SkeletonAnimFileId>,
    /// `BFID` bone file FileDataIDs
    pub bone_file_ids: Vec<u32>,
    /// Unrecognized chunks preserved verbatim
    pub unknown_chunks: Vec<([u8; 4], Vec<u8>)>,
}

/// Parsed `.bone` file contents.
///
/// `.bone` files start with a four-byte header (normally 1) followed by
/// `BIDA` bone ID and `BOMT` bone offset matrix chunks.
#[derive(Debug, Clone)]
pub struct BoneData {
    /// Leading four-byte value (normally 1)
    pub version: u32,
    /// Bone IDs from `BIDA`
    pub bone_ids: Vec<u16>,
    /// 4x4 bone offset matrices from `BOMT`
    pub bone_offset_matrices: Vec<[[f32; 4]; 4]>,
    /// Unrecognized chunks preserved verbatim
    pub unknown_chunks: Vec<([u8; 4], Vec<u8>)>,
}

impl TextureFileIds {
    /// Read TXID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let count = reader.chunk_size() / 4; // Each ID is 4 bytes
        let mut ids = Vec::with_capacity(count as usize);

        for _ in 0..count {
            ids.push(reader.read_u32_le()?);
        }

        Ok(TextureFileIds { ids })
    }

    /// Get the number of texture file IDs
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Check if there are no texture file IDs
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Get a texture file ID by index
    pub fn get(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied()
    }

    /// Iterate over all texture file IDs
    pub fn iter(&self) -> std::slice::Iter<'_, u32> {
        self.ids.iter()
    }
}

impl PhysicsFileId {
    /// Read PFID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        if reader.chunk_size() != 4 {
            return Err(crate::error::M2Error::ParseError(format!(
                "PFID chunk should contain exactly 4 bytes, got {}",
                reader.chunk_size()
            )));
        }

        let id = reader.read_u32_le()?;
        Ok(PhysicsFileId { id })
    }
}

impl SkeletonFileId {
    /// Read SKID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        if reader.chunk_size() != 4 {
            return Err(crate::error::M2Error::ParseError(format!(
                "SKID chunk should contain exactly 4 bytes, got {}",
                reader.chunk_size()
            )));
        }

        let id = reader.read_u32_le()?;
        Ok(SkeletonFileId { id })
    }
}

impl BoneFileIds {
    /// Read BFID chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let count = reader.chunk_size() / 4; // Each ID is 4 bytes
        let mut ids = Vec::with_capacity(count as usize);

        for _ in 0..count {
            ids.push(reader.read_u32_le()?);
        }

        Ok(BoneFileIds { ids })
    }

    /// Get the number of bone file IDs
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Check if there are no bone file IDs
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Get a bone file ID by index
    pub fn get(&self, index: usize) -> Option<u32> {
        self.ids.get(index).copied()
    }

    /// Iterate over all bone file IDs
    pub fn iter(&self) -> std::slice::Iter<'_, u32> {
        self.ids.iter()
    }
}

impl LodData {
    /// Size of the LDV1 record in bytes
    pub const SIZE: u32 = 16;

    /// Read LDV1 chunk data from a chunk reader
    pub fn read<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        if reader.chunk_size() < Self::SIZE {
            return Err(crate::error::M2Error::ParseError(format!(
                "LDV1 chunk size {} is smaller than LodData size {}",
                reader.chunk_size(),
                Self::SIZE
            )));
        }

        let unknown_0 = reader.read_u16_le()?;
        let lod_count = reader.read_u16_le()?;
        let unknown_2 = reader.read_f32_le()?;
        let mut particle_bone_lod = [0u8; 4];
        reader.read_exact(&mut particle_bone_lod)?;
        let unknown_4 = reader.read_u32_le()?;

        Ok(LodData {
            unknown_0,
            lod_count,
            unknown_2,
            particle_bone_lod,
            unknown_4,
        })
    }

    /// Highest LOD index (`lod_count - 1`), or `None` if `lod_count` is 0
    pub fn max_lod(&self) -> Option<u16> {
        self.lod_count.checked_sub(1)
    }
}

fn skel_slice<'a>(
    payload: &'a [u8],
    offset: u32,
    count: u32,
    element_size: usize,
    label: &str,
) -> Result<&'a [u8]> {
    let length = (count as usize)
        .checked_mul(element_size)
        .ok_or_else(|| M2Error::ParseError(format!("{label} array size overflow")))?;
    let start = offset as usize;
    let end = start
        .checked_add(length)
        .ok_or_else(|| M2Error::ParseError(format!("{label} array offset overflow")))?;
    payload.get(start..end).ok_or_else(|| {
        M2Error::ParseError(format!(
            "{label} range {start}..{end} exceeds chunk size {}",
            payload.len()
        ))
    })
}

fn split_skel_chunks(data: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let mut chunks = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let magic: [u8; 4] = data[pos..pos + 4].try_into().unwrap();
        if magic == [0u8; 4] {
            break;
        }
        let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let start = pos + 8;
        let end = start
            .checked_add(size)
            .ok_or_else(|| M2Error::ParseError("Invalid .skel chunk size overflow".to_string()))?;
        if end > data.len() {
            return Err(M2Error::ParseError(format!(
                "Chunk {} at offset {} exceeds file size {}",
                String::from_utf8_lossy(&magic),
                pos,
                data.len()
            )));
        }
        chunks.push((magic, &data[start..end]));
        pos = end;
    }
    if pos < data.len() && data[pos..].iter().any(|&byte| byte != 0) {
        return Err(M2Error::ParseError(
            "Trailing non-zero bytes after final .skel chunk".to_string(),
        ));
    }
    Ok(chunks)
}

impl SkeletonData {
    /// Parse `.skel` file contents.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 8 {
            return Err(M2Error::ParseError(
                "SKEL file too small for header".to_string(),
            ));
        }

        let mut flags = 0u32;
        let mut name = String::new();
        let mut global_loops = Vec::new();
        let mut sequences = Vec::new();
        let mut sequence_lookups = Vec::new();
        let mut bones = Vec::new();
        let mut key_bone_lookup = Vec::new();
        let mut attachments = Vec::new();
        let mut attachment_lookup = Vec::new();
        let mut parent_skel_file_id = None;
        let mut animation_file_ids = Vec::new();
        let mut bone_file_ids = Vec::new();
        let mut unknown_chunks = Vec::new();

        for (magic, payload) in split_skel_chunks(data)? {
            match &magic {
                b"SKL1" => {
                    if payload.len() < 16 {
                        return Err(M2Error::ParseError(
                            "SKL1 chunk too small for header".to_string(),
                        ));
                    }
                    flags = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let name_count = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                    let name_offset = u32::from_le_bytes(payload[8..12].try_into().unwrap());
                    let bytes = skel_slice(payload, name_offset, name_count, 1, "SKL1 name")?;
                    let end = bytes
                        .iter()
                        .position(|&byte| byte == 0)
                        .unwrap_or(bytes.len());
                    name = String::from_utf8_lossy(&bytes[..end]).into_owned();
                }
                b"SKS1" => {
                    if payload.len() < 32 {
                        return Err(M2Error::ParseError(
                            "SKS1 chunk too small for header".to_string(),
                        ));
                    }
                    let loops_count = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let loops_offset = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                    let animations_count = u32::from_le_bytes(payload[8..12].try_into().unwrap());
                    let animations_offset = u32::from_le_bytes(payload[12..16].try_into().unwrap());
                    let lookups_count = u32::from_le_bytes(payload[16..20].try_into().unwrap());
                    let lookups_offset = u32::from_le_bytes(payload[20..24].try_into().unwrap());

                    let loop_bytes =
                        skel_slice(payload, loops_offset, loops_count, 4, "SKS1 loops")?;
                    global_loops = loop_bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|bytes| u32::from_le_bytes(*bytes))
                        .collect();

                    let sequence_bytes = skel_slice(
                        payload,
                        animations_offset,
                        animations_count,
                        64,
                        "SKS1 sequences",
                    )?;
                    let mut cursor = Cursor::new(sequence_bytes);
                    for _ in 0..animations_count {
                        sequences.push(M2Animation::parse(&mut cursor, 264)?);
                    }

                    let lookup_bytes =
                        skel_slice(payload, lookups_offset, lookups_count, 2, "SKS1 lookups")?;
                    sequence_lookups = lookup_bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|bytes| u16::from_le_bytes(*bytes))
                        .collect();
                }
                b"SKB1" => {
                    if payload.len() < 16 {
                        return Err(M2Error::ParseError(
                            "SKB1 chunk too small for header".to_string(),
                        ));
                    }
                    let bones_count = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let bones_offset = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                    let lookup_count = u32::from_le_bytes(payload[8..12].try_into().unwrap());
                    let lookup_offset = u32::from_le_bytes(payload[12..16].try_into().unwrap());

                    let bone_bytes =
                        skel_slice(payload, bones_offset, bones_count, 88, "SKB1 bones")?;
                    let mut cursor = Cursor::new(bone_bytes);
                    for _ in 0..bones_count {
                        bones.push(M2Bone::parse(&mut cursor, 264)?);
                    }

                    let lookup_bytes = skel_slice(
                        payload,
                        lookup_offset,
                        lookup_count,
                        2,
                        "SKB1 key bone lookup",
                    )?;
                    key_bone_lookup = lookup_bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|bytes| u16::from_le_bytes(*bytes))
                        .collect();
                }
                b"SKA1" => {
                    if payload.len() < 16 {
                        return Err(M2Error::ParseError(
                            "SKA1 chunk too small for header".to_string(),
                        ));
                    }
                    let attachments_count = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                    let attachments_offset = u32::from_le_bytes(payload[4..8].try_into().unwrap());
                    let lookup_count = u32::from_le_bytes(payload[8..12].try_into().unwrap());
                    let lookup_offset = u32::from_le_bytes(payload[12..16].try_into().unwrap());

                    let attachment_bytes = skel_slice(
                        payload,
                        attachments_offset,
                        attachments_count,
                        40,
                        "SKA1 attachments",
                    )?;
                    let mut cursor = Cursor::new(attachment_bytes);
                    for _ in 0..attachments_count {
                        attachments.push(M2Attachment::parse(&mut cursor, 264)?);
                    }

                    let lookup_bytes = skel_slice(
                        payload,
                        lookup_offset,
                        lookup_count,
                        2,
                        "SKA1 attachment lookup",
                    )?;
                    attachment_lookup = lookup_bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|bytes| u16::from_le_bytes(*bytes))
                        .collect();
                }
                b"SKPD" => {
                    if payload.len() < 16 {
                        return Err(M2Error::ParseError(
                            "SKPD chunk too small for header".to_string(),
                        ));
                    }
                    parent_skel_file_id =
                        Some(u32::from_le_bytes(payload[8..12].try_into().unwrap()));
                }
                b"AFID" => {
                    if !payload.len().is_multiple_of(8) {
                        return Err(M2Error::ParseError(format!(
                            "AFID chunk size {} is not a multiple of 8",
                            payload.len()
                        )));
                    }
                    for record in payload.as_chunks::<8>().0 {
                        animation_file_ids.push(SkeletonAnimFileId {
                            animation_id: u16::from_le_bytes(record[0..2].try_into().unwrap()),
                            sub_animation_id: u16::from_le_bytes(record[2..4].try_into().unwrap()),
                            file_data_id: u32::from_le_bytes(record[4..8].try_into().unwrap()),
                        });
                    }
                }
                b"BFID" => {
                    if !payload.len().is_multiple_of(4) {
                        return Err(M2Error::ParseError(format!(
                            "BFID chunk size {} is not a multiple of 4",
                            payload.len()
                        )));
                    }
                    bone_file_ids = payload
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|bytes| u32::from_le_bytes(*bytes))
                        .collect();
                }
                _ => unknown_chunks.push((magic, payload.to_vec())),
            }
        }

        Ok(Self {
            flags,
            name,
            global_loops,
            sequences,
            sequence_lookups,
            bones,
            key_bone_lookup,
            attachments,
            attachment_lookup,
            parent_skel_file_id,
            animation_file_ids,
            bone_file_ids,
            unknown_chunks,
        })
    }
}

impl BoneData {
    /// Parse `.bone` file contents.
    pub fn parse(data: &[u8]) -> Result<Self> {
        if data.len() < 4 {
            return Err(M2Error::ParseError(
                "BONE file too small for header".to_string(),
            ));
        }
        let version = u32::from_le_bytes(data[0..4].try_into().unwrap());
        if version != 1 {
            return Err(M2Error::ParseError(format!(
                "Unsupported .bone version: {}, expected 1",
                version
            )));
        }

        let mut bone_ids = Vec::new();
        let mut bone_offset_matrices = Vec::new();
        let mut unknown_chunks = Vec::new();
        let mut seen_bida = false;
        let mut seen_bomt = false;
        let mut pos = 4usize;
        while pos + 8 <= data.len() {
            let magic: [u8; 4] = data[pos..pos + 4].try_into().unwrap();
            if magic == [0u8; 4] {
                break;
            }
            let size = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let start = pos + 8;
            let end = start.checked_add(size).ok_or_else(|| {
                M2Error::ParseError("Invalid .bone chunk size overflow".to_string())
            })?;
            if end > data.len() {
                return Err(M2Error::ParseError(format!(
                    "Chunk {} at offset {} exceeds file size {}",
                    String::from_utf8_lossy(&magic),
                    pos,
                    data.len()
                )));
            }
            let payload = &data[start..end];
            match &magic {
                b"BIDA" | b"ADIB" => {
                    if !payload.len().is_multiple_of(2) {
                        return Err(M2Error::ParseError(format!(
                            "BIDA chunk size {} is not a multiple of 2",
                            payload.len()
                        )));
                    }
                    bone_ids = payload
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|bytes| u16::from_le_bytes(*bytes))
                        .collect();
                    seen_bida = true;
                }
                b"BOMT" | b"TMOB" => {
                    if !payload.len().is_multiple_of(64) {
                        return Err(M2Error::ParseError(format!(
                            "BOMT chunk size {} is not a multiple of 64",
                            payload.len()
                        )));
                    }
                    bone_offset_matrices.clear();
                    for record in payload.as_chunks::<64>().0 {
                        let mut matrix = [[0.0f32; 4]; 4];
                        for (row_index, row) in matrix.iter_mut().enumerate() {
                            for (col_index, value) in row.iter_mut().enumerate() {
                                let offset = (row_index * 4 + col_index) * 4;
                                *value = f32::from_le_bytes(
                                    record[offset..offset + 4].try_into().unwrap(),
                                );
                            }
                        }
                        bone_offset_matrices.push(matrix);
                    }
                    seen_bomt = true;
                }
                _ => unknown_chunks.push((magic, payload.to_vec())),
            }
            pos = end;
        }
        if !seen_bida || !seen_bomt {
            return Err(M2Error::ParseError(
                ".bone file is missing BIDA or BOMT chunk".to_string(),
            ));
        }
        if bone_ids.len() != bone_offset_matrices.len() {
            return Err(M2Error::ParseError(format!(
                ".bone BIDA count {} does not match BOMT count {}",
                bone_ids.len(),
                bone_offset_matrices.len()
            )));
        }

        Ok(Self {
            version,
            bone_ids,
            bone_offset_matrices,
            unknown_chunks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::infrastructure::ChunkHeader;
    use std::io::Cursor;

    #[test]
    fn test_sfid_parsing() {
        // Create test data: 3 FileDataIDs (12 bytes total)
        let data = vec![
            0x01, 0x00, 0x00, 0x00, // FileDataID 1
            0x02, 0x00, 0x00, 0x00, // FileDataID 2
            0x03, 0x00, 0x00, 0x00, // FileDataID 3
        ];

        let header = ChunkHeader {
            magic: *b"SFID",
            size: 12,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let sfid = SkinFileIds::read(&mut chunk_reader).unwrap();

        assert_eq!(sfid.len(), 3);
        assert_eq!(sfid.get(0), Some(1));
        assert_eq!(sfid.get(1), Some(2));
        assert_eq!(sfid.get(2), Some(3));
        assert_eq!(sfid.get(3), None);

        let ids: Vec<u32> = sfid.iter().copied().collect();
        assert_eq!(ids, vec![1, 2, 3]);
    }

    #[test]
    fn test_afid_parsing() {
        let data = vec![
            0x10, 0x00, 0x00, 0x00, // FileDataID 16
            0x20, 0x00, 0x00, 0x00, // FileDataID 32
        ];

        let header = ChunkHeader {
            magic: *b"AFID",
            size: 8,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let afid = AnimationFileIds::read(&mut chunk_reader).unwrap();

        assert_eq!(afid.len(), 2);
        assert_eq!(afid.get(0), Some(16));
        assert_eq!(afid.get(1), Some(32));
        assert!(!afid.is_empty());
    }

    #[test]
    fn test_txid_parsing() {
        let data = vec![
            0xFF, 0x00, 0x01, 0x00, // FileDataID 65791
        ];

        let header = ChunkHeader {
            magic: *b"TXID",
            size: 4,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let txid = TextureFileIds::read(&mut chunk_reader).unwrap();

        assert_eq!(txid.len(), 1);
        assert_eq!(txid.get(0), Some(65791));
        assert!(!txid.is_empty());
    }

    #[test]
    fn test_pfid_parsing() {
        let data = vec![
            0x40, 0x00, 0x05, 0x00, // FileDataID 327744
        ];

        let header = ChunkHeader {
            magic: *b"PFID",
            size: 4,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let pfid = PhysicsFileId::read(&mut chunk_reader).unwrap();

        assert_eq!(pfid.id, 327744);
    }

    #[test]
    fn test_skid_parsing() {
        let data = vec![
            0x80, 0x00, 0x02, 0x00, // FileDataID 131200
        ];

        let header = ChunkHeader {
            magic: *b"SKID",
            size: 4,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let skid = SkeletonFileId::read(&mut chunk_reader).unwrap();

        assert_eq!(skid.id, 131200);
    }

    #[test]
    fn test_bfid_parsing() {
        let data = vec![
            0x01, 0x00, 0x10, 0x00, // FileDataID 1048577
            0x02, 0x00, 0x10, 0x00, // FileDataID 1048578
            0x03, 0x00, 0x10, 0x00, // FileDataID 1048579
        ];

        let header = ChunkHeader {
            magic: *b"BFID",
            size: 12,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let bfid = BoneFileIds::read(&mut chunk_reader).unwrap();

        assert_eq!(bfid.len(), 3);
        assert_eq!(bfid.get(0), Some(1048577));
        assert_eq!(bfid.get(1), Some(1048578));
        assert_eq!(bfid.get(2), Some(1048579));
        assert!(!bfid.is_empty());
    }

    #[test]
    fn test_ldv1_parsing() {
        let data = vec![
            0x07, 0x00, // unknown_0 = 7
            0x03, 0x00, // lod_count = 3
            0x00, 0x00, 0x20, 0x41, // unknown_2 = 10.0f
            0x00, 0x01, 0x01, 0x02, // particle_bone_lod = [0, 1, 1, 2]
            0x78, 0x56, 0x34, 0x12, // unknown_4 = 0x12345678
        ];

        let header = ChunkHeader {
            magic: *b"LDV1",
            size: 16,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let ldv1 = LodData::read(&mut chunk_reader).unwrap();

        assert_eq!(ldv1.unknown_0, 7);
        assert_eq!(ldv1.lod_count, 3);
        assert_eq!(ldv1.unknown_2, 10.0);
        assert_eq!(ldv1.particle_bone_lod, [0, 1, 1, 2]);
        assert_eq!(ldv1.unknown_4, 0x12345678);
        assert_eq!(ldv1.max_lod(), Some(2));
    }

    #[test]
    fn test_pfid_invalid_size() {
        let data = vec![0x01, 0x02]; // Only 2 bytes instead of 4

        let header = ChunkHeader {
            magic: *b"PFID",
            size: 2,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let result = PhysicsFileId::read(&mut chunk_reader);
        assert!(result.is_err());
    }

    #[test]
    fn test_ldv1_invalid_size() {
        let data = vec![0x01, 0x02, 0x03]; // Shorter than 16 bytes

        let header = ChunkHeader {
            magic: *b"LDV1",
            size: 3,
        };
        let cursor = Cursor::new(data);
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let result = LodData::read(&mut chunk_reader);
        assert!(result.is_err());
    }

    #[test]
    fn test_empty_chunks() {
        // Test empty chunks
        let header = ChunkHeader {
            magic: *b"SFID",
            size: 0,
        };
        let cursor = Cursor::new(Vec::new());
        let mut chunk_reader = ChunkReader::new(cursor, header).unwrap();

        let sfid = SkinFileIds::read(&mut chunk_reader).unwrap();
        assert!(sfid.is_empty());
        assert_eq!(sfid.len(), 0);
    }

    fn chunk(magic: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(magic);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn test_skeleton_data_parses_skb1_and_other_chunks() {
        let mut data = Vec::new();

        // SKL1: flags 0x100, name "Test\0" at offset 16.
        let mut skl1 = vec![0u8; 16];
        skl1[0..4].copy_from_slice(&0x100u32.to_le_bytes());
        skl1[4..8].copy_from_slice(&5u32.to_le_bytes());
        skl1[8..12].copy_from_slice(&16u32.to_le_bytes());
        skl1.extend_from_slice(b"Test\0");
        data.extend(chunk(b"SKL1", &skl1));

        // SKS1: one loop, one sequence, one lookup.
        let mut sks1 = vec![0u8; 32];
        sks1[0..4].copy_from_slice(&1u32.to_le_bytes());
        sks1[4..8].copy_from_slice(&32u32.to_le_bytes());
        sks1[8..12].copy_from_slice(&0u32.to_le_bytes());
        sks1[16..20].copy_from_slice(&1u32.to_le_bytes());
        sks1[20..24].copy_from_slice(&36u32.to_le_bytes());
        sks1.extend_from_slice(&1500u32.to_le_bytes());
        sks1.extend_from_slice(&7u16.to_le_bytes());
        data.extend(chunk(b"SKS1", &sks1));

        // SKB1: one 88-byte bone record and one key-bone lookup entry.
        let mut skb1 = vec![0u8; 16];
        skb1[0..4].copy_from_slice(&1u32.to_le_bytes());
        skb1[4..8].copy_from_slice(&16u32.to_le_bytes());
        skb1[8..12].copy_from_slice(&1u32.to_le_bytes());
        skb1[12..16].copy_from_slice(&104u32.to_le_bytes());
        let mut bone = [0u8; 88];
        bone[0..4].copy_from_slice(&3i32.to_le_bytes());
        bone[4..8].copy_from_slice(&0x200u32.to_le_bytes());
        bone[8..10].copy_from_slice(&(-1i16).to_le_bytes());
        bone[12..16].copy_from_slice(&0x12345678u32.to_le_bytes());
        bone[76..80].copy_from_slice(&1.0f32.to_le_bytes());
        bone[80..84].copy_from_slice(&2.0f32.to_le_bytes());
        bone[84..88].copy_from_slice(&3.0f32.to_le_bytes());
        skb1.extend_from_slice(&bone);
        skb1.extend_from_slice(&9u16.to_le_bytes());
        data.extend(chunk(b"SKB1", &skb1));

        // SKA1: one 40-byte attachment and lookup.
        let mut ska1 = vec![0u8; 16];
        ska1[0..4].copy_from_slice(&1u32.to_le_bytes());
        ska1[4..8].copy_from_slice(&16u32.to_le_bytes());
        ska1[8..12].copy_from_slice(&1u32.to_le_bytes());
        ska1[12..16].copy_from_slice(&56u32.to_le_bytes());
        let mut attachment = [0u8; 40];
        attachment[0..4].copy_from_slice(&5u32.to_le_bytes());
        attachment[4..6].copy_from_slice(&7u16.to_le_bytes());
        attachment[8..12].copy_from_slice(&0.5f32.to_le_bytes());
        attachment[12..16].copy_from_slice(&1.5f32.to_le_bytes());
        attachment[16..20].copy_from_slice(&2.5f32.to_le_bytes());
        ska1.extend_from_slice(&attachment);
        ska1.extend_from_slice(&2u16.to_le_bytes());
        data.extend(chunk(b"SKA1", &ska1));

        // SKPD: parent skeleton ID at offset 8.
        let mut skpd = [0u8; 16];
        skpd[8..12].copy_from_slice(&0xAABBCCDDu32.to_le_bytes());
        data.extend(chunk(b"SKPD", &skpd));

        // AFID: one 8-byte animation file reference.
        let mut afid = Vec::new();
        afid.extend_from_slice(&4u16.to_le_bytes());
        afid.extend_from_slice(&2u16.to_le_bytes());
        afid.extend_from_slice(&0x11223344u32.to_le_bytes());
        data.extend(chunk(b"AFID", &afid));

        // BFID: two FileDataIDs.
        let mut bfid = Vec::new();
        bfid.extend_from_slice(&111u32.to_le_bytes());
        bfid.extend_from_slice(&222u32.to_le_bytes());
        data.extend(chunk(b"BFID", &bfid));

        let parsed = SkeletonData::parse(&data).unwrap();
        assert_eq!(parsed.flags, 0x100);
        assert_eq!(parsed.name, "Test");
        assert_eq!(parsed.global_loops, vec![1500]);
        assert_eq!(parsed.sequence_lookups, vec![7]);
        assert_eq!(parsed.bones.len(), 1);
        assert_eq!(parsed.bones[0].bone_id, 3);
        assert_eq!(parsed.bones[0].flags.bits(), 0x200);
        assert_eq!(parsed.bones[0].parent_bone, -1);
        assert_eq!(parsed.bones[0].bone_name_crc, Some(0x12345678));
        assert_eq!(parsed.bones[0].pivot.x, 1.0);
        assert_eq!(parsed.bones[0].pivot.z, 3.0);
        assert_eq!(parsed.key_bone_lookup, vec![9]);
        assert_eq!(parsed.attachments.len(), 1);
        assert_eq!(parsed.attachments[0].id, 5);
        assert_eq!(parsed.attachments[0].bone_index, 7);
        assert_eq!(parsed.attachment_lookup, vec![2]);
        assert_eq!(parsed.parent_skel_file_id, Some(0xAABBCCDD));
        assert_eq!(parsed.animation_file_ids.len(), 1);
        assert_eq!(parsed.animation_file_ids[0].animation_id, 4);
        assert_eq!(parsed.animation_file_ids[0].sub_animation_id, 2);
        assert_eq!(parsed.animation_file_ids[0].file_data_id, 0x11223344);
        assert_eq!(parsed.bone_file_ids, vec![111, 222]);
    }

    #[test]
    fn test_skeleton_data_rejects_out_of_bounds_chunk_offsets() {
        let mut skb1 = vec![0u8; 16];
        skb1[0..4].copy_from_slice(&1u32.to_le_bytes());
        skb1[4..8].copy_from_slice(&16u32.to_le_bytes());
        skb1[8..12].copy_from_slice(&0u32.to_le_bytes());
        skb1[12..16].copy_from_slice(&0u32.to_le_bytes());
        let data = chunk(b"SKB1", &skb1);
        assert!(SkeletonData::parse(&data).is_err());
    }

    #[test]
    fn test_bone_data_parses_bida_and_bomt() {
        let mut data = 1u32.to_le_bytes().to_vec();
        let mut bida = Vec::new();
        bida.extend_from_slice(&3u16.to_le_bytes());
        bida.extend_from_slice(&7u16.to_le_bytes());
        data.extend(chunk(b"BIDA", &bida));

        let mut bomt = Vec::new();
        for i in 0..2 {
            let mut matrix = [0.0f32; 16];
            matrix[0] = 1.0;
            matrix[5] = 1.0;
            matrix[10] = 1.0;
            matrix[15] = 1.0;
            matrix[12] = i as f32;
            for value in matrix {
                bomt.extend_from_slice(&value.to_le_bytes());
            }
        }
        data.extend(chunk(b"BOMT", &bomt));

        let parsed = BoneData::parse(&data).unwrap();
        assert_eq!(parsed.version, 1);
        assert_eq!(parsed.bone_ids, vec![3, 7]);
        assert_eq!(parsed.bone_offset_matrices.len(), 2);
        assert_eq!(parsed.bone_offset_matrices[1][0][0], 1.0);
        assert_eq!(parsed.bone_offset_matrices[1][3][0], 1.0);

        // Reversed chunk tags are accepted for generic WoW chunk tooling.
        let mut reversed = 1u32.to_le_bytes().to_vec();
        let mut bida_rev = b"ADIB".to_vec();
        bida_rev.extend_from_slice(&(bida.len() as u32).to_le_bytes());
        bida_rev.extend_from_slice(&bida);
        reversed.extend_from_slice(&bida_rev);
        let mut bomt_rev = b"TMOB".to_vec();
        bomt_rev.extend_from_slice(&(bomt.len() as u32).to_le_bytes());
        bomt_rev.extend_from_slice(&bomt);
        reversed.extend_from_slice(&bomt_rev);
        assert_eq!(BoneData::parse(&reversed).unwrap().bone_ids, vec![3, 7]);
    }

    #[test]
    fn test_bone_data_rejects_mismatched_and_unsupported() {
        assert!(BoneData::parse(&[0u8; 3]).is_err());
        let bad_version = 2u32.to_le_bytes().to_vec();
        assert!(
            BoneData::parse(&bad_version)
                .unwrap_err()
                .to_string()
                .contains("Unsupported .bone version")
        );

        let mut data = 1u32.to_le_bytes().to_vec();
        data.extend(chunk(b"BIDA", &3u16.to_le_bytes()));
        data.extend(chunk(b"BOMT", &[0u8; 64]));
        data.extend(chunk(b"BIDA", &[]));
        let result = BoneData::parse(&data);
        assert!(result.is_err());
    }
}
