//! Parser for Cataclysm+ split ADT files.
//!
//! Starting with Cataclysm (4.x), ADT files were split into specialized components:
//! - `_tex0.adt` - Texture definitions and layer data
//! - `_tex1.adt` - Additional texture data
//! - `_obj0.adt` - M2 model and WMO placement data
//! - `_obj1.adt` - Additional object data
//! - `_lod.adt` - Level-of-detail rendering data
//!
//! ## Cataclysm Chunk Support (Phase 4c)
//!
//! MCNK subchunks remain nested within MCNK structures across split files:
//!
//! **Root ADT (.adt)**:
//! - MCLV - Vertex lighting (145 ARGB entries)
//! - MCDD - Doodad disable bitmap (WoD+)
//!
//! **Texture files (_tex.adt)**:
//! - MCMT - Terrain material IDs (4 bytes per MCLY layer)
//!
//! **Object files (_obj.adt)**:
//! - MCRD - Doodad references (u32 indices into MDDF)
//! - MCRW - WMO references (u32 indices into MODF)
//!
//! These subchunks are automatically handled by the MCNK parser when processing
//! split files. No additional routing logic is needed as they are discovered
//! through chunk parsing within MCNK structures.

use std::io::{Cursor, Read, Seek, SeekFrom};

use binrw::BinRead;

use crate::api::{LodAdt, McnkChunkObject, McnkChunkTexture, Obj0Adt, Tex0Adt};
use crate::chunk_discovery::ChunkDiscovery;
use crate::chunk_header::ChunkHeader;
use crate::chunk_id::ChunkId;
use crate::chunks::mcnk::{McmtChunk, McrdChunk, McrwChunk};
use crate::chunks::{
    MampChunk, McalChunk, MclyChunk, McshChunk, MddfChunk, MmdxChunk, MmidChunk, ModfChunk,
    MtexChunk, MtxfChunk, MtxpChunk, MwidChunk, MwmoChunk,
};
use crate::error::Result;
use crate::version::AdtVersion;

fn is_known_tex_chunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MVER
            | ChunkId::MAMP
            | ChunkId::MDID
            | ChunkId::MHID
            | ChunkId::MTEX
            | ChunkId::MTXP
            | ChunkId::MTXF
            | ChunkId::MCNK
    )
}

fn parse_u32_chunk<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
    id: ChunkId,
) -> Result<Vec<u32>> {
    let Some(chunks) = discovery.get_chunks(id) else {
        return Ok(Vec::new());
    };
    let Some(chunk_info) = chunks.first() else {
        return Ok(Vec::new());
    };
    reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
    let mut data = vec![0u8; chunk_info.size as usize];
    reader.read_exact(&mut data)?;
    let (chunks, _) = data.as_chunks::<4>();
    Ok(chunks
        .iter()
        .map(|bytes| u32::from_le_bytes(*bytes))
        .collect())
}

fn is_known_obj_chunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MVER
            | ChunkId::MMDX
            | ChunkId::MMID
            | ChunkId::MWMO
            | ChunkId::MWID
            | ChunkId::MDDF
            | ChunkId::MODF
            | ChunkId::MCNK
    )
}

type ExtraChunkScan = (Vec<(ChunkId, Vec<u8>)>, Vec<ChunkId>);

fn read_extra_chunks<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
    is_known: fn(ChunkId) -> bool,
) -> Result<ExtraChunkScan> {
    let mut extra_chunks = Vec::new();
    let mut chunk_order = Vec::with_capacity(discovery.ordered_chunks.len());
    for (id, location) in &discovery.ordered_chunks {
        chunk_order.push(*id);
        if is_known(*id) {
            continue;
        }
        reader.seek(SeekFrom::Start(location.offset + 8))?;
        let mut data = vec![0u8; location.size as usize];
        reader.read_exact(&mut data)?;
        extra_chunks.push((*id, data));
    }
    Ok((extra_chunks, chunk_order))
}

/// Parse Cataclysm+ texture file (_tex0.adt or _tex1.adt).
///
/// Texture files contain:
/// - MTEX - Texture filenames
/// - MCLY - Texture layer definitions (per-chunk)
/// - MCAL - Alpha maps for texture blending
/// - MTXP - Texture parameters (MoP+)
///
/// # Arguments
///
/// * `reader` - Seekable input stream
/// * `discovery` - Chunk discovery results
/// * `version` - Detected ADT version
///
/// # Returns
///
/// Tuple of (Tex0Adt, warnings)
pub fn parse_tex_adt<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
    version: AdtVersion,
) -> Result<(Tex0Adt, Vec<String>)> {
    let warnings = Vec::new();

    // Parse MTEX chunk (texture filenames)
    let textures = if let Some(chunks) = discovery.get_chunks(ChunkId::MTEX) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent reading into next chunk
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = std::io::Cursor::new(chunk_data);
            let mtex = MtexChunk::read_le(&mut cursor)?;
            mtex.filenames
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MDID/MHID FileDataID tables (modern split texture files).
    let texture_file_data_ids = parse_u32_chunk(reader, discovery, ChunkId::MDID)?;
    let height_file_data_ids = parse_u32_chunk(reader, discovery, ChunkId::MHID)?;

    // Parse MAMP chunk (texture amplifier, Cataclysm+)
    let texture_amplifier = if let Some(chunks) = discovery.get_chunks(ChunkId::MAMP) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            Some(MampChunk::read_le(&mut cursor)?)
        } else {
            None
        }
    } else {
        None
    };

    // Parse MTXP chunk (texture parameters, MoP+)
    let texture_params = if matches!(version, AdtVersion::MoP | AdtVersion::Forever) {
        if let Some(chunks) = discovery.get_chunks(ChunkId::MTXP) {
            if let Some(chunk_info) = chunks.first() {
                reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
                // MTXP is variable-length and parses until EOF, so bound it to
                // the chunk payload instead of letting it read the next chunks.
                let mut chunk_data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut chunk_data)?;
                let mut cursor = Cursor::new(chunk_data);
                Some(MtxpChunk::read_le(&mut cursor)?)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    // Parse MTXF chunk (texture flags, Cataclysm+ split texture files)
    let texture_flags = if let Some(chunks) = discovery.get_chunks(ChunkId::MTXF) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            Some(MtxfChunk::read_le(&mut cursor)?)
        } else {
            None
        }
    } else {
        None
    };

    // Parse MCNK chunks (texture layers and alpha maps)
    let mcnk_textures = parse_mcnk_texture_chunks(reader, discovery)?;

    let (extra_chunks, chunk_order) = read_extra_chunks(reader, discovery, is_known_tex_chunk)?;

    let tex = Tex0Adt {
        version,
        textures,
        texture_file_data_ids,
        height_file_data_ids,
        texture_amplifier,
        texture_params,
        texture_flags,
        mcnk_textures,
        extra_chunks,
        chunk_order,
    };

    Ok((tex, warnings))
}

/// Parse Cataclysm+ object file (_obj0.adt or _obj1.adt).
///
/// Object files contain:
/// - MMDX - M2 model filenames
/// - MMID - M2 model filename offsets
/// - MWMO - WMO filenames
/// - MWID - WMO filename offsets
/// - MDDF - M2 model placements
/// - MODF - WMO placements
///
/// # Arguments
///
/// * `reader` - Seekable input stream
/// * `discovery` - Chunk discovery results
/// * `version` - Detected ADT version
///
/// # Returns
///
/// Tuple of (Obj0Adt, warnings)
pub fn parse_obj_adt<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
    version: AdtVersion,
) -> Result<(Obj0Adt, Vec<String>)> {
    let warnings = Vec::new();

    // Parse MMDX chunk (M2 model filenames)
    let models = if let Some(chunks) = discovery.get_chunks(ChunkId::MMDX) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent reading into next chunk
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let mmdx = MmdxChunk::read_le(&mut cursor)?;
            mmdx.filenames
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MMID chunk (M2 model indices)
    let model_indices = if let Some(chunks) = discovery.get_chunks(ChunkId::MMID) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent until_eof from reading past chunk boundary
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let mmid = MmidChunk::read_le(&mut cursor)?;
            mmid.offsets
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MWMO chunk (WMO filenames)
    let wmos = if let Some(chunks) = discovery.get_chunks(ChunkId::MWMO) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent reading into next chunk
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let mwmo = MwmoChunk::read_le(&mut cursor)?;
            mwmo.filenames
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MWID chunk (WMO indices)
    let wmo_indices = if let Some(chunks) = discovery.get_chunks(ChunkId::MWID) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent until_eof from reading past chunk boundary
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let mwid = MwidChunk::read_le(&mut cursor)?;
            mwid.offsets
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MDDF chunk (M2 model placements)
    let doodad_placements = if let Some(chunks) = discovery.get_chunks(ChunkId::MDDF) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent until_eof from reading past chunk boundary
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let mddf = MddfChunk::read_le(&mut cursor)?;
            mddf.placements
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MODF chunk (WMO placements)
    let wmo_placements = if let Some(chunks) = discovery.get_chunks(ChunkId::MODF) {
        if let Some(chunk_info) = chunks.first() {
            reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;
            // Read chunk data into buffer to prevent until_eof from reading past chunk boundary
            let mut chunk_data = vec![0u8; chunk_info.size as usize];
            reader.read_exact(&mut chunk_data)?;
            let mut cursor = Cursor::new(chunk_data);
            let modf = ModfChunk::read_le(&mut cursor)?;
            modf.placements
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Parse MCNK chunks (object references)
    let mcnk_objects = parse_mcnk_object_chunks(reader, discovery)?;

    let (extra_chunks, chunk_order) = read_extra_chunks(reader, discovery, is_known_obj_chunk)?;

    let obj = Obj0Adt {
        version,
        models,
        model_indices,
        wmos,
        wmo_indices,
        doodad_placements,
        wmo_placements,
        mcnk_objects,
        extra_chunks,
        chunk_order,
    };

    Ok((obj, warnings))
}

/// Parse Cataclysm+ LOD file (_lod.adt).
///
/// LOD files contain simplified geometry for distant terrain rendering. Known
/// chunks (`MLHD`, `MLVH`, `MLVI`, `MLLL`, `MLND`, `MLSI`, `MLLN`, `MLLI`,
/// `MLLV`, `MALP`, `MASD`) are decoded into typed structures. All chunks,
/// including unknown/newer ones, stay in `chunks` for lossless round-tripping.
///
/// # Arguments
///
/// * `reader` - Seekable input stream
/// * `discovery` - Chunk discovery results
/// * `version` - Detected ADT version
///
/// # Returns
///
/// Tuple of (LodAdt, warnings)
pub fn parse_lod_adt<R: Read + Seek>(
    reader: &mut R,
    _discovery: &ChunkDiscovery,
    version: AdtVersion,
) -> Result<(LodAdt, Vec<String>)> {
    use crate::api::LodChunk;
    use crate::chunks::lod::{
        MalpChunk, MasdChunk, MlllChunk, MlliChunk, MllnChunk, MllvChunk, MlhdChunk, MlndChunk,
        MlsiChunk, MlviChunk, MlvhChunk,
    };
    use crate::chunks::{
        Obj1LiquidHeights, Obj1LodLevels, Obj1M2Placement, Obj1VisibilityInfo, Obj1WmoPlacement,
    };

    reader.seek(SeekFrom::Start(0))?;
    let mut chunks = Vec::new();
    loop {
        let mut header_bytes = [0u8; 8];
        match reader.read_exact(&mut header_bytes) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(err) => return Err(err.into()),
        }
        let mut header_cursor = Cursor::new(header_bytes.as_slice());
        let header = ChunkHeader::read_le(&mut header_cursor)?;
        let mut data = vec![0u8; header.size as usize];
        reader.read_exact(&mut data)?;
        chunks.push(LodChunk {
            id: header.id,
            data,
        });
    }

    let mut warnings = Vec::new();
    let mut header = None;
    let mut heights = None;
    let mut indices = None;
    let mut lod_levels = None;
    let mut quad_tree = None;
    let mut skirt_indices = None;
    let mut liquid_headers = Vec::new();
    let mut liquid_indices = Vec::new();
    let mut liquid_vertices = Vec::new();
    let mut liquid_patches = None;
    let mut shore_distance = None;
    let mut object_lod_levels = None;
    let mut m2_liquid_heights = None;
    let mut m2_placements = Vec::new();
    let mut m2_visibility = Vec::new();
    let mut wmo_placements = Vec::new();
    let mut wmo_visibility = Vec::new();

    for chunk in &chunks {
        let data = chunk.data.as_slice();
        match chunk.id {
            ChunkId::MLHD => match MlhdChunk::parse(data) {
                Some(value) => header = Some(value),
                None => warnings.push(format!(
                    "MLHD chunk has unexpected size {} (expected 28)",
                    data.len()
                )),
            },
            ChunkId::MLVH => match MlvhChunk::parse(data) {
                Some(value) => heights = Some(value),
                None => warnings.push(format!(
                    "MLVH chunk size {} is not a multiple of 4",
                    data.len()
                )),
            },
            ChunkId::MLVI => match MlviChunk::parse(data) {
                Some(value) => indices = Some(value),
                None => warnings.push(format!(
                    "MLVI chunk size {} is not a multiple of 2",
                    data.len()
                )),
            },
            ChunkId::MLLL => match MlllChunk::parse(data) {
                Some(value) => lod_levels = Some(value),
                None => warnings.push(format!(
                    "MLLL chunk size {} is not a valid entry stride",
                    data.len()
                )),
            },
            ChunkId::MLND => match MlndChunk::parse(data) {
                Some(value) => quad_tree = Some(value),
                None => warnings.push(format!(
                    "MLND chunk size {} is not a multiple of 24",
                    data.len()
                )),
            },
            ChunkId::MLSI => match MlsiChunk::parse(data) {
                Some(value) => skirt_indices = Some(value),
                None => warnings.push(format!(
                    "MLSI chunk size {} is not a multiple of 2",
                    data.len()
                )),
            },
            ChunkId::MLLN => match MllnChunk::parse(data) {
                Some(value) => liquid_headers.push(value),
                None => warnings.push(format!(
                    "MLLN chunk has unexpected size {} (expected 24)",
                    data.len()
                )),
            },
            ChunkId::MLLI => match MlliChunk::parse(data) {
                Some(value) => liquid_indices.push(value),
                None => warnings.push(format!(
                    "MLLI chunk size {} is not a multiple of 6",
                    data.len()
                )),
            },
            ChunkId::MLLV => match MllvChunk::parse(data) {
                Some(value) => liquid_vertices.push(value),
                None => warnings.push(format!(
                    "MLLV chunk size {} is not a multiple of 12",
                    data.len()
                )),
            },
            ChunkId::MALP => match MalpChunk::parse(data) {
                Some(value) => liquid_patches = Some(value),
                None => warnings.push(format!(
                    "MALP chunk size {} is not a multiple of 32",
                    data.len()
                )),
            },
            ChunkId::MASD => match MasdChunk::parse(data) {
                Some(value) => shore_distance = Some(value),
                None => warnings.push(format!(
                    "MASD chunk size {} is not a multiple of 8",
                    data.len()
                )),
            },
            ChunkId::MLFD => match Obj1LodLevels::parse(data) {
                Some(value) => object_lod_levels = Some(Box::new(value)),
                None => warnings.push(format!(
                    "MLFD chunk has unexpected size {} (expected {})",
                    data.len(),
                    Obj1LodLevels::SIZE
                )),
            },
            ChunkId::MLDL => match Obj1LiquidHeights::parse(data) {
                Some(value) => m2_liquid_heights = Some(Box::new(value)),
                None => warnings.push(format!(
                    "MLDL chunk size {} is not a multiple of 4",
                    data.len()
                )),
            },
            ChunkId::MLDD => match Obj1M2Placement::parse_all(data) {
                Some(value) => m2_placements = value,
                None => warnings.push(format!(
                    "MLDD chunk size {} is not a multiple of {}",
                    data.len(),
                    Obj1M2Placement::SIZE
                )),
            },
            ChunkId::MLDX => match Obj1VisibilityInfo::parse_all(data) {
                Some(value) => m2_visibility = value,
                None => warnings.push(format!(
                    "MLDX chunk size {} is not a multiple of {}",
                    data.len(),
                    Obj1VisibilityInfo::SIZE
                )),
            },
            ChunkId::MLMD => match Obj1WmoPlacement::parse_all(data) {
                Some(value) => wmo_placements = value,
                None => warnings.push(format!(
                    "MLMD chunk size {} is not a multiple of {}",
                    data.len(),
                    Obj1WmoPlacement::SIZE
                )),
            },
            ChunkId::MLMX => match Obj1VisibilityInfo::parse_all(data) {
                Some(value) => wmo_visibility = value,
                None => warnings.push(format!(
                    "MLMX chunk size {} is not a multiple of {}",
                    data.len(),
                    Obj1VisibilityInfo::SIZE
                )),
            },
            _ => {}
        }
    }

    Ok((
        LodAdt {
            version,
            header,
            heights,
            indices,
            lod_levels,
            quad_tree,
            skirt_indices,
            liquid_headers,
            liquid_indices,
            liquid_vertices,
            liquid_patches,
            shore_distance,
            object_lod_levels,
            m2_liquid_heights,
            m2_placements,
            m2_visibility,
            wmo_placements,
            wmo_visibility,
            chunks,
        },
        warnings,
    ))
}

/// Parse MCNK chunks from texture file to extract texture layers and alpha maps.
///
/// In split texture files, MCNK chunks are simplified containers that only hold
/// MCLY (texture layers) and MCAL (alpha maps) subchunks. They do not have the
/// full MCNK header structure found in root files.
///
/// # Format
///
/// Each MCNK chunk contains:
/// - 8-byte chunk header (magic + size)
/// - MCLY subchunk (texture layer definitions)
/// - MCAL subchunk (alpha maps for blending)
///
/// # Arguments
///
/// * `reader` - Seekable input stream
/// * `discovery` - Chunk discovery results
///
/// # Returns
///
/// Vector of McnkChunkTexture containers (up to 256 chunks)
fn parse_mcnk_texture_chunks<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
) -> Result<Vec<McnkChunkTexture>> {
    let mut mcnk_textures = Vec::new();

    // Get MCNK chunk locations
    let mcnk_chunks = match discovery.get_chunks(ChunkId::MCNK) {
        Some(chunks) => chunks,
        None => return Ok(mcnk_textures), // No MCNK chunks in this file
    };

    // Parse each MCNK chunk
    for (index, chunk_info) in mcnk_chunks.iter().enumerate() {
        // Seek to MCNK chunk data (skip 8-byte header)
        reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;

        let mcnk_end = chunk_info.offset + 8 + u64::from(chunk_info.size);
        let mut current_pos = chunk_info.offset + 8;

        let mut layers = None;
        let mut alpha_maps = None;
        let mut materials = None;
        let mut shadow = None;

        // Parse subchunks within MCNK
        while current_pos < mcnk_end {
            reader.seek(SeekFrom::Start(current_pos))?;

            // Try to read subchunk header
            let subchunk_header = match ChunkHeader::read_le(reader) {
                Ok(header) => header,
                Err(_) => break, // End of MCNK or invalid data
            };

            current_pos += 8; // Move past header
            if current_pos + u64::from(subchunk_header.size) > mcnk_end {
                return Err(crate::error::AdtError::ChunkParseError {
                    chunk: ChunkId::MCNK,
                    offset: current_pos,
                    details: format!(
                        "subchunk '{}' extends past MCNK boundary",
                        subchunk_header.id.as_str()
                    ),
                });
            }

            // Parse subchunk based on ID
            match subchunk_header.id {
                ChunkId::MCLY => {
                    // Read chunk data into buffer to prevent reading into next chunk
                    let mut chunk_data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut chunk_data)?;
                    let mut cursor = std::io::Cursor::new(chunk_data);
                    layers = Some(MclyChunk::read_le(&mut cursor)?);
                }
                ChunkId::MCAL => {
                    // Read chunk data into buffer to prevent reading into next chunk
                    let mut chunk_data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut chunk_data)?;
                    let mut cursor = std::io::Cursor::new(chunk_data);
                    alpha_maps = Some(McalChunk::read_le(&mut cursor)?);
                }
                ChunkId::MCMT => {
                    let mut chunk_data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut chunk_data)?;
                    let mut cursor = std::io::Cursor::new(chunk_data);
                    materials = Some(McmtChunk::read_le(&mut cursor)?);
                }
                ChunkId::MCSH => {
                    let mut chunk_data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut chunk_data)?;
                    let mut cursor = std::io::Cursor::new(chunk_data);
                    shadow = Some(McshChunk::read_le(&mut cursor)?);
                }
                _ => {
                    // Skip unknown subchunk
                }
            }

            current_pos += u64::from(subchunk_header.size);
        }

        mcnk_textures.push(McnkChunkTexture {
            index,
            layers,
            alpha_maps,
            materials,
            shadow,
        });
    }

    Ok(mcnk_textures)
}

/// Parse MCNK chunks from object file to extract object references.
///
/// In split object files, MCNK chunks are simplified containers that only hold
/// MCRD (doodad references) and MCRW (WMO references) subchunks. They do not
/// have the full MCNK header structure found in root files.
///
/// # Format
///
/// Each MCNK chunk contains:
/// - 8-byte chunk header (magic + size)
/// - MCRD subchunk (M2 doodad reference indices)
/// - MCRW subchunk (WMO reference indices)
///
/// # Arguments
///
/// * `reader` - Seekable input stream
/// * `discovery` - Chunk discovery results
///
/// # Returns
///
/// Vector of McnkChunkObject containers (up to 256 chunks)
fn parse_mcnk_object_chunks<R: Read + Seek>(
    reader: &mut R,
    discovery: &ChunkDiscovery,
) -> Result<Vec<McnkChunkObject>> {
    let mut mcnk_objects = Vec::new();

    // Get MCNK chunk locations
    let mcnk_chunks = match discovery.get_chunks(ChunkId::MCNK) {
        Some(chunks) => chunks,
        None => return Ok(mcnk_objects), // No MCNK chunks in this file
    };

    // Parse each MCNK chunk
    for (index, chunk_info) in mcnk_chunks.iter().enumerate() {
        // Seek to MCNK chunk data (skip 8-byte header)
        reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;

        let mcnk_end = chunk_info.offset + 8 + u64::from(chunk_info.size);
        let mut current_pos = chunk_info.offset + 8;

        let mut doodad_refs = Vec::new();
        let mut wmo_refs = Vec::new();

        // Parse subchunks within MCNK
        while current_pos < mcnk_end {
            reader.seek(SeekFrom::Start(current_pos))?;

            // Try to read subchunk header
            let subchunk_header = match ChunkHeader::read_le(reader) {
                Ok(header) => header,
                Err(_) => break, // End of MCNK or invalid data
            };

            current_pos += 8; // Move past header
            if current_pos + u64::from(subchunk_header.size) > mcnk_end {
                return Err(crate::error::AdtError::ChunkParseError {
                    chunk: ChunkId::MCNK,
                    offset: current_pos,
                    details: format!(
                        "subchunk '{}' extends past MCNK boundary",
                        subchunk_header.id.as_str()
                    ),
                });
            }

            // Parse subchunk based on ID
            match subchunk_header.id {
                ChunkId::MCRD => {
                    let mut data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut data)?;
                    let mcrd = McrdChunk::read_le(&mut Cursor::new(data))?;
                    doodad_refs = mcrd.doodad_refs;
                }
                ChunkId::MCRW => {
                    let mut data = vec![0u8; subchunk_header.size as usize];
                    reader.seek(SeekFrom::Start(current_pos))?;
                    reader.read_exact(&mut data)?;
                    let mcrw = McrwChunk::read_le(&mut Cursor::new(data))?;
                    wmo_refs = mcrw.wmo_refs;
                }
                _ => {
                    // Skip unknown subchunk
                }
            }

            current_pos += u64::from(subchunk_header.size);
        }

        mcnk_objects.push(McnkChunkObject {
            index,
            doodad_refs,
            wmo_refs,
        });
    }

    Ok(mcnk_objects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk_discovery::discover_chunks;
    use std::io::Cursor;

    /// Create minimal tex0 ADT data for testing.
    fn create_minimal_tex_adt() -> Vec<u8> {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MTEX chunk (one texture)
        data.extend_from_slice(&ChunkId::MTEX.0);
        let texture = b"Tileset\\Terrain.blp\0";
        data.extend_from_slice(&(texture.len() as u32).to_le_bytes());
        data.extend_from_slice(texture);

        data
    }

    /// Create minimal obj0 ADT data for testing.
    fn create_minimal_obj_adt() -> Vec<u8> {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MMDX chunk (one model)
        data.extend_from_slice(&ChunkId::MMDX.0);
        let model = b"World\\Doodad\\Model.m2\0";
        data.extend_from_slice(&(model.len() as u32).to_le_bytes());
        data.extend_from_slice(model);

        // MMID chunk (one index)
        data.extend_from_slice(&ChunkId::MMID.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        // MDDF chunk (empty - marks as object file for detection)
        data.extend_from_slice(&ChunkId::MDDF.0);
        data.extend_from_slice(&0u32.to_le_bytes());

        data
    }

    #[test]
    fn test_parse_modern_tex_adt_mdid_mhid() {
        let mut data = Vec::new();
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        data.extend_from_slice(&ChunkId::MAMP.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        data.extend_from_slice(&ChunkId::MDID.0);
        data.extend_from_slice(&12u32.to_le_bytes());
        for id in [187138u32, 187115, 187127] {
            data.extend_from_slice(&id.to_le_bytes());
        }

        data.extend_from_slice(&ChunkId::MHID.0);
        data.extend_from_slice(&8u32.to_le_bytes());
        for id in [0u32, 0] {
            data.extend_from_slice(&id.to_le_bytes());
        }

        let mut cursor = Cursor::new(data.clone());
        let (parsed, metadata) = crate::api::parse_adt_with_metadata(&mut cursor).unwrap();
        assert_eq!(metadata.file_type, crate::file_type::AdtFileType::Tex0);
        let crate::api::ParsedAdt::Tex0(tex) = parsed else {
            panic!("expected tex0");
        };
        assert!(tex.textures.is_empty());
        assert_eq!(tex.texture_file_data_ids, vec![187138, 187115, 187127]);
        assert_eq!(tex.height_file_data_ids, vec![0, 0]);
        assert!(tex.extra_chunks.is_empty());
        assert_eq!(tex.to_bytes().unwrap(), data);
    }

    #[test]
    fn test_parse_tex_adt_with_mtxf() {
        let mut data = Vec::new();
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        data.extend_from_slice(&ChunkId::MTEX.0);
        let texture = b"Tileset\\Terrain.blp\0";
        data.extend_from_slice(&(texture.len() as u32).to_le_bytes());
        data.extend_from_slice(texture);

        data.extend_from_slice(&ChunkId::MTXF.0);
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&0x30u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        let mut cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut cursor).unwrap();
        cursor.set_position(0);
        let (tex, warnings) =
            parse_tex_adt(&mut cursor, &discovery, AdtVersion::Cataclysm).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(tex.texture_flags.as_ref().unwrap().flags, vec![0x30, 0]);
        assert!(
            !tex.extra_chunks.iter().any(|(id, _)| *id == ChunkId::MTXF),
            "MTXF must be typed, not raw"
        );
        let bytes = tex.to_bytes().unwrap();
        let crate::api::ParsedAdt::Tex0(reparsed) =
            crate::api::parse_adt(&mut Cursor::new(bytes)).unwrap()
        else {
            panic!("expected tex0");
        };
        assert_eq!(reparsed.texture_flags.unwrap().flags, vec![0x30u32, 0]);
    }

    #[test]
    fn test_parse_tex_adt() {
        let data = create_minimal_tex_adt();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_tex_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (tex, warnings) = result.unwrap();

        assert_eq!(tex.version, AdtVersion::VanillaEarly);
        assert_eq!(tex.textures.len(), 1);
        assert_eq!(tex.textures[0], "Tileset\\Terrain.blp");
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_parse_obj_adt() {
        let data = create_minimal_obj_adt();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_obj_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (obj, warnings) = result.unwrap();

        assert_eq!(obj.version, AdtVersion::VanillaEarly);
        // MMDX chunk contains one model
        assert_eq!(obj.models.len(), 1);
        assert_eq!(obj.models[0], "World\\Doodad\\Model.m2");
        assert_eq!(obj.model_indices.len(), 1);
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_parse_lod_adt() {
        let mut data = Vec::new();
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());
        data.extend_from_slice(b"DHLL"); // placeholder raw chunk id
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&[1, 2, 3, 4]);
        let mut cursor = Cursor::new(data);

        let discovery = crate::chunk_discovery::ChunkDiscovery::new(0);
        let version = AdtVersion::Cataclysm;

        let result = parse_lod_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (lod, warnings) = result.unwrap();

        assert_eq!(lod.version, AdtVersion::Cataclysm);
        assert!(warnings.is_empty());
        assert_eq!(lod.chunks.len(), 2);
        assert_eq!(lod.chunks[0].id, ChunkId::MVER);
        assert_eq!(lod.chunks[0].data, 18u32.to_le_bytes());
        assert_eq!(lod.chunks[1].data, vec![1, 2, 3, 4]);
    }

    /// Create object ADT with MCNK chunks for testing.
    fn create_obj_adt_with_mcnk() -> Vec<u8> {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MMDX chunk (two models)
        data.extend_from_slice(&ChunkId::MMDX.0);
        let model1 = b"World\\Doodad\\Tree.m2\0";
        let model2 = b"World\\Doodad\\Rock.m2\0";
        let mmdx_size = model1.len() + model2.len();
        data.extend_from_slice(&(mmdx_size as u32).to_le_bytes());
        data.extend_from_slice(model1);
        data.extend_from_slice(model2);

        // MMID chunk (two indices)
        data.extend_from_slice(&ChunkId::MMID.0);
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(model1.len() as u32).to_le_bytes());

        // MDDF chunk (empty - just marks this as object file for detection)
        data.extend_from_slice(&ChunkId::MDDF.0);
        data.extend_from_slice(&0u32.to_le_bytes());

        // MCNK chunk with MCRD subchunk (doodad references)
        data.extend_from_slice(&ChunkId::MCNK.0);
        let mcnk_start = data.len();
        data.extend_from_slice(&0u32.to_le_bytes()); // Placeholder for size

        // MCRD subchunk (2 doodad references)
        data.extend_from_slice(&ChunkId::MCRD.0);
        data.extend_from_slice(&8u32.to_le_bytes()); // Size: 2 × 4 bytes
        data.extend_from_slice(&0u32.to_le_bytes()); // First doodad ref
        data.extend_from_slice(&1u32.to_le_bytes()); // Second doodad ref

        // Calculate and update MCNK size
        let mcnk_size = data.len() - mcnk_start - 4;
        let size_bytes = (mcnk_size as u32).to_le_bytes();
        data[mcnk_start..mcnk_start + 4].copy_from_slice(&size_bytes);

        data
    }

    #[test]
    fn test_parse_obj_adt_with_mcnk() {
        let data = create_obj_adt_with_mcnk();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_obj_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (obj, warnings) = result.unwrap();

        assert_eq!(obj.models.len(), 2);
        assert_eq!(obj.model_indices.len(), 2);
        assert_eq!(obj.mcnk_objects.len(), 1);
        assert_eq!(obj.mcnk_objects[0].index, 0);
        assert_eq!(obj.mcnk_objects[0].doodad_refs.len(), 2);
        assert_eq!(obj.mcnk_objects[0].doodad_refs[0], 0);
        assert_eq!(obj.mcnk_objects[0].doodad_refs[1], 1);
        assert!(obj.mcnk_objects[0].wmo_refs.is_empty());
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_parse_obj_adt_file_type_detection() {
        let data = create_minimal_obj_adt();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();

        // Should detect as object file
        assert_eq!(
            crate::file_type::AdtFileType::from_discovery(&discovery),
            crate::file_type::AdtFileType::Obj0
        );
    }

    #[test]
    fn test_parse_obj_adt_empty_mcnk() {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MMDX chunk
        data.extend_from_slice(&ChunkId::MMDX.0);
        let model = b"World\\Doodad\\Tree.m2\0";
        data.extend_from_slice(&(model.len() as u32).to_le_bytes());
        data.extend_from_slice(model);

        // MMID chunk
        data.extend_from_slice(&ChunkId::MMID.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        // MDDF chunk (empty - marks as object file for detection)
        data.extend_from_slice(&ChunkId::MDDF.0);
        data.extend_from_slice(&0u32.to_le_bytes());

        // MCNK chunk with no subchunks
        data.extend_from_slice(&ChunkId::MCNK.0);
        data.extend_from_slice(&0u32.to_le_bytes()); // Empty MCNK

        let mut cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_obj_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (obj, _) = result.unwrap();

        assert_eq!(obj.mcnk_objects.len(), 1);
        assert_eq!(obj.mcnk_objects[0].index, 0);
        assert!(obj.mcnk_objects[0].doodad_refs.is_empty());
        assert!(obj.mcnk_objects[0].wmo_refs.is_empty());
    }

    /// Create texture ADT with MCNK chunks for testing.
    fn create_tex_adt_with_mcnk() -> Vec<u8> {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MTEX chunk (two textures)
        data.extend_from_slice(&ChunkId::MTEX.0);
        let texture1 = b"Tileset\\Ground.blp\0";
        let texture2 = b"Tileset\\Grass.blp\0";
        let mtex_size = texture1.len() + texture2.len();
        data.extend_from_slice(&(mtex_size as u32).to_le_bytes());
        data.extend_from_slice(texture1);
        data.extend_from_slice(texture2);

        // MCNK chunk with MCLY subchunk
        data.extend_from_slice(&ChunkId::MCNK.0);
        let mcnk_start = data.len();
        data.extend_from_slice(&0u32.to_le_bytes()); // Placeholder for size

        // MCLY subchunk (2 layers)
        data.extend_from_slice(&ChunkId::MCLY.0);
        data.extend_from_slice(&32u32.to_le_bytes()); // Size: 2 layers × 16 bytes
        // Layer 1
        data.extend_from_slice(&0u32.to_le_bytes()); // texture_id
        data.extend_from_slice(&0u32.to_le_bytes()); // flags
        data.extend_from_slice(&0u32.to_le_bytes()); // offset_in_mcal
        data.extend_from_slice(&0u32.to_le_bytes()); // effect_id
        // Layer 2
        data.extend_from_slice(&1u32.to_le_bytes()); // texture_id
        data.extend_from_slice(&0u32.to_le_bytes()); // flags
        data.extend_from_slice(&2048u32.to_le_bytes()); // offset_in_mcal
        data.extend_from_slice(&0u32.to_le_bytes()); // effect_id

        // Calculate and update MCNK size
        let mcnk_size = data.len() - mcnk_start - 4;
        let size_bytes = (mcnk_size as u32).to_le_bytes();
        data[mcnk_start..mcnk_start + 4].copy_from_slice(&size_bytes);

        data
    }

    #[test]
    fn test_parse_tex_adt_with_mcnk() {
        let data = create_tex_adt_with_mcnk();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_tex_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (tex, warnings) = result.unwrap();

        assert_eq!(tex.textures.len(), 2);
        assert_eq!(tex.mcnk_textures.len(), 1);
        assert_eq!(tex.mcnk_textures[0].index, 0);
        assert!(tex.mcnk_textures[0].layers.is_some());

        let layers = tex.mcnk_textures[0].layers.as_ref().unwrap();
        assert_eq!(layers.layers.len(), 2);
        assert_eq!(layers.layers[0].texture_id, 0);
        assert_eq!(layers.layers[1].texture_id, 1);
        assert!(warnings.is_empty());
    }

    #[test]
    fn test_parse_tex_adt_file_type_detection() {
        let data = create_minimal_tex_adt();
        let mut cursor = Cursor::new(data);

        let discovery = discover_chunks(&mut cursor).unwrap();

        // Should detect as texture file
        assert_eq!(
            crate::file_type::AdtFileType::from_discovery(&discovery),
            crate::file_type::AdtFileType::Tex0
        );
    }

    #[test]
    fn test_parse_tex_adt_empty_mcnk() {
        let mut data = Vec::new();

        // MVER chunk
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        // MTEX chunk
        data.extend_from_slice(&ChunkId::MTEX.0);
        let texture = b"Tileset\\Terrain.blp\0";
        data.extend_from_slice(&(texture.len() as u32).to_le_bytes());
        data.extend_from_slice(texture);

        // MCNK chunk with no subchunks
        data.extend_from_slice(&ChunkId::MCNK.0);
        data.extend_from_slice(&0u32.to_le_bytes()); // Empty MCNK

        let mut cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut cursor).unwrap();
        let version = AdtVersion::from_discovery(&discovery);

        cursor.set_position(0);
        let result = parse_tex_adt(&mut cursor, &discovery, version);

        assert!(result.is_ok());
        let (tex, _) = result.unwrap();

        assert_eq!(tex.mcnk_textures.len(), 1);
        assert_eq!(tex.mcnk_textures[0].index, 0);
        assert!(tex.mcnk_textures[0].layers.is_none());
        assert!(tex.mcnk_textures[0].alpha_maps.is_none());
    }

    #[test]
    fn test_parse_obj1_typed_object_lod_chunks() {
        use crate::chunks::{
            Obj1LiquidHeights, Obj1LodLevels, Obj1M2Placement, Obj1VisibilityInfo, Obj1WmoPlacement,
        };
        let mut data = Vec::new();
        data.extend_from_slice(&ChunkId::MVER.0);
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());

        let levels_value = Obj1LodLevels {
            m2_lod_offset: [0, 0, 0],
            m2_lod_length: [1, 0, 0],
            wmo_lod_offset: [0, 0, 1],
            wmo_lod_length: [1, 0, 1],
        };
        let levels = levels_value.to_bytes();
        data.extend_from_slice(&ChunkId::MLFD.0);
        data.extend_from_slice(&(levels.len() as u32).to_le_bytes());
        data.extend_from_slice(&levels);

        let liquid_value = Obj1LiquidHeights {
            heights: vec![70.201_01],
        };
        let liquid = liquid_value.to_bytes();
        data.extend_from_slice(&ChunkId::MLDL.0);
        data.extend_from_slice(&(liquid.len() as u32).to_le_bytes());
        data.extend_from_slice(&liquid);

        let m2 = Obj1M2Placement {
            m2_id: 7549691,
            id: 10508,
            position: [17241.5, 78.15, 26078.11],
            rotation: [0.0, 232.0, 0.0],
            scale: 1244,
            flags: 608,
        }
        .to_bytes();
        data.extend_from_slice(&ChunkId::MLDD.0);
        data.extend_from_slice(&(m2.len() as u32).to_le_bytes());
        data.extend_from_slice(&m2);

        let visibility = Obj1VisibilityInfo {
            bounds_min: [1.0, 2.0, 3.0],
            bounds_max: [4.0, 5.0, 6.0],
            radius: 7.0,
        }
        .to_bytes();
        data.extend_from_slice(&ChunkId::MLDX.0);
        data.extend_from_slice(&(visibility.len() as u32).to_le_bytes());
        data.extend_from_slice(&visibility);

        let wmo = Obj1WmoPlacement {
            wmo_id: 108104,
            id: 10544,
            position: [17110.6, 87.93, 26123.3],
            rotation: [0.0, 352.0, 0.0],
            flags: 12,
            doodad_set: 0,
            name_set: 0,
            scale: 1024,
        }
        .to_bytes();
        data.extend_from_slice(&ChunkId::MLMD.0);
        data.extend_from_slice(&(wmo.len() as u32).to_le_bytes());
        data.extend_from_slice(&wmo);

        data.extend_from_slice(&ChunkId::MLMX.0);
        data.extend_from_slice(&(visibility.len() as u32).to_le_bytes());
        data.extend_from_slice(&visibility);

        let original = data.clone();
        let parsed = crate::parse_adt(&mut Cursor::new(data)).unwrap();
        let crate::ParsedAdt::Lod(lod) = parsed else {
            panic!("expected object-LOD file to classify as Lod");
        };
        assert_eq!(lod.object_lod_levels.as_deref(), Some(&levels_value));
        assert_eq!(lod.m2_liquid_heights.as_deref(), Some(&liquid_value));
        assert_eq!(lod.m2_placements.len(), 1);
        assert_eq!(lod.m2_visibility.len(), 1);
        assert_eq!(lod.wmo_placements.len(), 1);
        assert_eq!(lod.wmo_visibility.len(), 1);
        assert_eq!(lod.m2_placements[0].m2_id, 7549691);
        assert_eq!(lod.wmo_placements[0].wmo_id, 108104);
        assert_eq!(lod.to_bytes().unwrap(), original);
    }
}
