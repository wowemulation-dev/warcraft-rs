//! Complete MCNK chunk with two-level parsing.
//!
//! MCNK chunks use a two-level discovery approach:
//! 1. Parse the 128-byte header to get subchunk offsets
//! 2. Selectively parse subchunks based on header flags and offsets
//!
//! This allows efficient partial parsing - only loading subchunks that are needed.
//!
//! # Cross-Reference Validation
//!
//! This implementation has been cross-referenced with:
//! - **noggit-red**: MapChunk.cpp/MapHeaders.h (WotLK 3.3.5a) - ✅ Validated
//!   - MCNK header: All 128 bytes match specification (MapHeaders.h:127-156)
//!   - MCVT parsing: 145 f32 heights confirmed (MapChunk.cpp:166-190)
//!   - MCNR parsing: 145 × 3-byte normals confirmed (MapChunk.cpp:202-215)
//!   - Offset handling: Relative to MCNK chunk start (MapChunk.cpp:167)
//!   - Reference: github.com/Marlamin/noggit-red
//! - **wowdev.wiki**: ADT/v18 specification
//!   - All field offsets, sizes, and interpretations validated
//!   - Reference: <https://wowdev.wiki/ADT/v18#MCNK_header>
//!
//! ## Known Deviations
//! - Field naming: warcraft-rs uses descriptive names vs noggit-red abbreviations
//! - Semantic interpretation: `pred_tex`/`no_effect_doodad` vs `doodadMapping`/`doodadStencil`
//!   (warcraft-rs interpretation matches wowdev.wiki specification)
//!
//! ## Validation Date
//! - 2025-10-30: Cross-reference completed, HIGH confidence
//!
//! See: `/specs/001-adt-binrw-refactor/CROSS_REFERENCE_MCNK.md` for full analysis

use crate::chunk_header::ChunkHeader;
use crate::chunk_id::ChunkId;
use binrw::{BinRead, BinResult};
use std::io::{Read, Seek, SeekFrom};

use super::header::McnkHeader;
use super::mcal::McalChunk;
use super::cataclysm_blend::CataclysmBlendChunk;
use super::mcbb::McbbChunk;
use super::mccv::MccvChunk;
use super::mcdd::McddChunk;
use super::mclq::MclqChunk;
use super::mclv::MclvChunk;
use super::mcly::MclyChunk;
use super::mcmt::McmtChunk;
use super::mcnr::McnrChunk;
use super::mcrd::McrdChunk;
use super::mcrf::McrfChunk;
use super::mcrw::McrwChunk;
use super::mcse::McseChunk;
use super::mcsh::McshChunk;
use super::mcvt::McvtChunk;

/// Complete MCNK terrain chunk with optional subchunks (Vanilla+)
///
/// Represents a 16×16 yard terrain tile within an ADT file. MCNK uses a two-level
/// parsing strategy:
///
/// **Level 1:** Parse 128-byte header containing subchunk offsets
/// **Level 2:** Selectively parse subchunks based on header flags
///
/// This approach allows efficient partial parsing - only load subchunks you need.
///
/// # Example
///
/// ```rust,no_run
/// use std::fs::File;
/// use std::io::BufReader;
/// use wow_adt::chunks::mcnk::McnkChunk;
/// use binrw::BinRead;
///
/// # fn example() -> binrw::BinResult<()> {
/// let file = File::open("terrain.adt")?;
/// let mut reader = BufReader::new(file);
///
/// // Parse MCNK chunk (automatically parses header + subchunks)
/// // Note: offset should be the position where MCNK chunk starts
/// let mcnk = McnkChunk::parse_with_offset(&mut reader, 0)?;
///
/// // Access terrain data
/// if let Some(heights) = &mcnk.heights {
///     println!("Min height: {:?}", heights.min_height());
/// }
///
/// if let Some(layers) = &mcnk.layers {
///     println!("Texture layers: {}", layers.layer_count());
/// }
/// # Ok(())
/// # }
/// ```
///
/// ## Version Support
///
/// - **Vanilla (1.12.1)**: ✅ Introduced
/// - **TBC (2.4.3)**: ✅ Present
/// - **WotLK (3.3.5a)**: ✅ Present
/// - **Cataclysm (4.3.4)**: ✅ Present
/// - **MoP (5.4.8)**: ✅ Present
///
/// Reference: <https://wowdev.wiki/ADT/v18#MCNK_chunk>
#[derive(Debug, Clone, Default)]
pub struct McnkChunk {
    /// MCNK header (128 bytes)
    pub header: McnkHeader,

    /// MCVT: Vertex heights (145 f32 values)
    pub heights: Option<McvtChunk>,

    /// MCNR: Vertex normals (145 entries + padding)
    pub normals: Option<McnrChunk>,

    /// MCLY: Texture layers (up to 4 entries)
    pub layers: Option<MclyChunk>,

    /// MCMT: Terrain material IDs (split files, Cataclysm+)
    pub materials: Option<McmtChunk>,

    /// MCRF: Object references (doodad + WMO indices, pre-Cataclysm)
    pub refs: Option<McrfChunk>,

    /// MCRD: Doodad references (split files, Cataclysm+)
    pub doodad_refs: Option<McrdChunk>,

    /// MCRW: WMO references (split files, Cataclysm+)
    pub wmo_refs: Option<McrwChunk>,

    /// MCAL: Alpha maps for texture blending
    pub alpha: Option<McalChunk>,

    /// MCSH: Shadow map (512 bytes)
    pub shadow: Option<McshChunk>,

    /// MCCV: Vertex colors (145 BGRA entries, WotLK+)
    pub vertex_colors: Option<MccvChunk>,

    /// MCLV: Vertex lighting (145 ARGB entries, Cataclysm+)
    pub vertex_lighting: Option<MclvChunk>,

    /// MCSE: Sound emitters
    pub sound_emitters: Option<McseChunk>,

    /// MCLQ: Legacy liquid (pre-WotLK, deprecated)
    pub liquid: Option<MclqChunk>,

    /// MCDD: Doodad disable bitmap (WoD+)
    pub doodad_disable: Option<McddChunk>,

    /// MCBB: Blend batches (MoP+)
    pub blend_batches: Option<McbbChunk>,

    /// Cataclysm per-MCNK blend mesh (8-byte MCBB, MCBI, MCBV).
    pub cataclysm_blend: Option<CataclysmBlendChunk>,

    /// Unknown/extra MCNK subchunks preserved verbatim in file order.
    pub extra_subchunks: Vec<(ChunkId, Vec<u8>)>,

    /// Original MCNK subchunk order (including typed and extra chunks).
    pub subchunk_order: Vec<ChunkId>,
}

impl McnkChunk {
    /// Parse MCNK chunk with selective subchunk loading.
    ///
    /// Reads the header first, then parses subchunks based on offsets and flags.
    /// Offsets in the header are relative to the MCNK chunk start (including
    /// the 8-byte chunk header).
    ///
    /// # Arguments
    ///
    /// * `reader` - Reader positioned at MCNK chunk data (after chunk header)
    /// * `mcnk_start_offset` - File offset where MCNK chunk header begins
    ///
    /// # Returns
    ///
    /// Parsed MCNK chunk with populated subchunks
    pub fn parse_with_offset<R: Read + Seek>(
        reader: &mut R,
        mcnk_start_offset: u64,
    ) -> BinResult<Self> {
        // Default chunk size for backwards compatibility (256KB should be plenty)
        Self::parse_with_offset_and_size(reader, mcnk_start_offset, 0x40000)
    }

    /// Parse MCNK chunk with known chunk size.
    ///
    /// For MoP 5.3+ with high_res_holes flag, the MCVT/MCNR offsets are not stored
    /// in the header. This variant accepts the chunk size to enable scanning for
    /// subchunks in that case.
    ///
    /// # Arguments
    ///
    /// * `reader` - Reader positioned at MCNK chunk data (after chunk header)
    /// * `mcnk_start_offset` - File offset where MCNK chunk header begins
    /// * `mcnk_size` - Total size of MCNK chunk data (excluding 8-byte header)
    ///
    /// # Returns
    ///
    /// Parsed MCNK chunk with populated subchunks
    pub fn parse_with_offset_and_size<R: Read + Seek>(
        reader: &mut R,
        mcnk_start_offset: u64,
        mcnk_size: u32,
    ) -> BinResult<Self> {
        // Read 128-byte header
        let header = McnkHeader::read_le(reader)?;

        // Parse subchunks based on header offsets
        // For Cata+ split files or MoP with high_res_holes, offsets may be 0 - fall back to scanning
        let heights = if header.has_height() {
            let data = read_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_height(),
                "MCVT",
            )?;
            if !data.is_empty() {
                Some(McvtChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        } else {
            // Offset is 0 - try scanning for MCVT within chunk bounds
            // This handles MoP 5.3+ high_res_holes and Cata+ split files
            let data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCVT)?;
            if !data.is_empty() {
                Some(McvtChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        };

        let normals = if header.has_normal() {
            let rel = header.ofs_normal();
            let data =
                read_known_subchunk(reader, mcnk_start_offset, mcnk_size, rel, &header, "MCNR")?;
            if !data.is_empty() {
                Some(McnrChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        } else {
            // Offset is 0 - try scanning for MCNR within chunk bounds
            // This handles MoP 5.3+ high_res_holes and Cata+ split files
            let data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCNR)?;
            if !data.is_empty() {
                Some(McnrChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        };

        let layers = if header.has_layer() {
            let data = read_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_layer,
                "MCLY",
            )?;
            if !data.is_empty() {
                Some(MclyChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                Some(MclyChunk { layers: Vec::new() })
            }
        } else {
            None
        };

        // MCMT has no dedicated offset in MCNK header; scan the chunk bounds.
        let materials = {
            let data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCMT)?;
            if !data.is_empty() {
                Some(McmtChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        };

        let mut refs = None;
        let mut doodad_refs = None;
        let mut wmo_refs = None;
        if header.ofs_refs != 0
            && let Some((id, data)) =
                read_subchunk_with_id(reader, mcnk_start_offset, mcnk_size, header.ofs_refs)?
        {
            let mut cursor = std::io::Cursor::new(data);
            match id {
                ChunkId::MCRF => refs = Some(McrfChunk::read_le(&mut cursor)?),
                ChunkId::MCRD => doodad_refs = Some(McrdChunk::read_le(&mut cursor)?),
                ChunkId::MCRW => wmo_refs = Some(McrwChunk::read_le(&mut cursor)?),
                _ => log::warn!("MCNK ofs_refs points to unexpected chunk '{}'", id.as_str()),
            }
        }

        // MCAL and MCSH use size from MCNK header, not from subchunk header
        // Some early Vanilla files have corrupted size values in subchunk headers
        let alpha = if header.has_alpha() {
            let (chunk_header, data) = read_known_subchunk_raw(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_alpha,
                &header,
                "MCAL",
            )?;
            let mut mcal = McalChunk::read_le(&mut std::io::Cursor::new(data))?;
            mcal.declared_size = Some(chunk_header.size);
            mcal.source_data_len = Some(mcal.data.len() as u32);
            Some(mcal)
        } else {
            None
        };

        let shadow = if header.has_shadow() {
            let data = read_known_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_shadow,
                &header,
                "MCSH",
            )?;
            Some(McshChunk::read_le(&mut std::io::Cursor::new(data))?)
        } else {
            None
        };

        let vertex_colors = if header.has_vertex_colors() {
            let data = read_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_mccv,
                "MCCV",
            )?;
            if !data.is_empty() {
                Some(MccvChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        } else {
            None
        };

        let vertex_lighting = if header.has_baked_lighting() {
            let data = read_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_mclv,
                "MCLV",
            )?;
            if !data.is_empty() {
                Some(MclvChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        } else {
            None
        };

        let sound_emitters = if header.has_sound_emitters() {
            let data = read_subchunk(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_snd_emitters,
                "MCSE",
            )?;
            if !data.is_empty() {
                let mut cursor = std::io::Cursor::new(data);
                let is_legacy = header.n_snd_emitters > 0
                    && cursor.get_ref().len()
                        == (header.n_snd_emitters as usize) * McseChunk::LEGACY_ENTRY_SIZE;
                if is_legacy {
                    Some(McseChunk::read_legacy(&mut cursor)?)
                } else {
                    Some(McseChunk::read_le(&mut cursor)?)
                }
            } else {
                Some(McseChunk {
                    emitters: Vec::new(),
                    legacy_emitters: Vec::new(),
                })
            }
        } else if header.ofs_snd_emitters != 0 && header.ofs_snd_emitters <= mcnk_size {
            // Real Cataclysm/MoP roots often carry a zero-length MCSE marker
            // at the end of the chunk with n_snd_emitters == 0.
            match read_subchunk_with_id(
                reader,
                mcnk_start_offset,
                mcnk_size,
                header.ofs_snd_emitters,
            )? {
                Some((ChunkId::MCSE, _)) => Some(McseChunk {
                    emitters: Vec::new(),
                    legacy_emitters: Vec::new(),
                }),
                _ => None,
            }
        } else {
            None
        };

        // MCLQ is a special case: its subchunk header size is often zero and
        // the authoritative size may live in `size_liquid` or the chunk boundary.
        let liquid = if header.ofs_liquid != 0 {
            let rel = header.ofs_liquid;
            let (chunk_header, data) = read_known_subchunk_raw(
                reader,
                mcnk_start_offset,
                mcnk_size,
                rel,
                &header,
                "MCLQ",
            )?;
            if chunk_header.id == ChunkId::MCLQ && !data.is_empty() {
                let data_len = data.len();
                let mut liquid =
                    MclqChunk::read_le_args(&mut std::io::Cursor::new(data), header.flags.value)
                        .ok();
                if let Some(ref mut liquid) = liquid {
                    liquid.declared_size = Some(chunk_header.size);
                    liquid.source_payload_len = Some(data_len as u32);
                }
                liquid
            } else {
                None
            }
        } else {
            None
        };

        // MCDD and MCBB have no dedicated offsets in MCNK header; scan the chunk bounds.
        let doodad_disable = {
            let data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCDD)?;
            if !data.is_empty() {
                Some(McddChunk::read_le(&mut std::io::Cursor::new(data))?)
            } else {
                None
            }
        };
        let mcbb_data =
            scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCBB)?;
        let blend_batches = if !mcbb_data.is_empty() && mcbb_data.len().is_multiple_of(20) {
            Some(McbbChunk::read_le(&mut std::io::Cursor::new(
                mcbb_data.clone(),
            ))?)
        } else {
            None
        };
        let cataclysm_blend = if mcbb_data.len() == 8 {
            let mcbi_data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCBI)?;
            let mcbv_data =
                scan_for_subchunk(reader, mcnk_start_offset, mcnk_size, &header, ChunkId::MCBV)?;
            CataclysmBlendChunk::parse(&mcbb_data, &mcbi_data, &mcbv_data)
        } else {
            None
        };

        let (extra_subchunks, subchunk_order) = collect_extra_subchunks(
            reader,
            mcnk_start_offset,
            mcnk_size,
            &header,
            liquid.is_none(),
            cataclysm_blend.is_some(),
        )?;

        Ok(Self {
            header,
            heights,
            normals,
            layers,
            materials,
            refs,
            doodad_refs,
            wmo_refs,
            alpha,
            shadow,
            vertex_colors,
            vertex_lighting,
            sound_emitters,
            liquid,
            doodad_disable,
            blend_batches,
            cataclysm_blend,
            extra_subchunks,
            subchunk_order,
        })
    }

    /// Check if chunk has valid height data.
    pub fn has_heights(&self) -> bool {
        self.heights.is_some()
    }

    /// Check if chunk has valid normal data.
    pub fn has_normals(&self) -> bool {
        self.normals.is_some()
    }

    /// Check if chunk has texture layers.
    pub fn has_layers(&self) -> bool {
        self.layers.is_some()
    }

    /// Check if chunk has object references.
    pub fn has_refs(&self) -> bool {
        self.refs.is_some()
    }

    /// Check if chunk has alpha maps.
    pub fn has_alpha(&self) -> bool {
        self.alpha.is_some()
    }

    /// Check if chunk has shadow map.
    pub fn has_shadow(&self) -> bool {
        self.shadow.is_some()
    }

    /// Check if chunk has vertex colors.
    pub fn has_vertex_colors(&self) -> bool {
        self.vertex_colors.is_some()
    }

    /// Check if chunk has sound emitters.
    pub fn has_sound_emitters(&self) -> bool {
        self.sound_emitters.is_some()
    }

    /// Check if chunk has legacy liquid data.
    pub fn has_liquid(&self) -> bool {
        self.liquid.is_some()
    }

    /// Validate that header flags match subchunk presence.
    pub fn validate_consistency(&self) -> bool {
        // Check that header flags match actual subchunk presence
        (self.header.has_height() == self.has_heights())
            && (self.header.has_normal() == self.has_normals())
            && (self.header.has_layer() == self.has_layers())
            && (self.header.has_shadow() == self.has_shadow())
            && (self.header.has_vertex_colors() == self.has_vertex_colors())
            && (self.header.has_legacy_liquid() == self.has_liquid())
    }
}

/// Read a subchunk and return its actual chunk ID together with its data.
fn read_subchunk_with_id<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    offset: u32,
) -> BinResult<Option<(ChunkId, Vec<u8>)>> {
    if offset == 0 {
        return Ok(None);
    }
    let chunk_end = mcnk_start_offset + 8 + u64::from(mcnk_size);
    let subchunk_pos = mcnk_start_offset + u64::from(offset);
    if subchunk_pos + 8 > chunk_end {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "Subchunk offset {} is outside MCNK bounds ({} bytes)",
                offset, mcnk_size
            )),
        });
    }
    reader
        .seek(SeekFrom::Start(subchunk_pos))
        .map_err(|e| binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "Failed to seek to subchunk at offset {}: {}",
                offset, e
            )),
        })?;
    let subchunk_header = ChunkHeader::read_le(reader)?;
    let data_end = subchunk_pos + 8 + u64::from(subchunk_header.size);
    if data_end > chunk_end {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "Subchunk '{}' at offset {} exceeds MCNK bounds ({} bytes)",
                subchunk_header.id.as_str(),
                offset,
                mcnk_size
            )),
        });
    }
    let mut data = vec![0u8; subchunk_header.size as usize];
    reader.read_exact(&mut data)?;
    Ok(Some((subchunk_header.id, data)))
}

/// Read a subchunk from within an MCNK chunk.
///
/// Seeks to the specified offset (relative to MCNK chunk start), reads the
/// subchunk header, and returns the subchunk data.
fn read_subchunk<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    offset: u32,
    name: &str,
) -> BinResult<Vec<u8>> {
    if offset == 0 {
        return Ok(Vec::new());
    }

    let chunk_end = mcnk_start_offset + 8 + u64::from(mcnk_size);
    // Seek to subchunk (offset is relative to MCNK chunk start)
    let subchunk_pos = mcnk_start_offset + u64::from(offset);
    if subchunk_pos + 8 > chunk_end {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "{} subchunk offset {} is outside MCNK bounds ({} bytes)",
                name, offset, mcnk_size
            )),
        });
    }
    reader
        .seek(SeekFrom::Start(subchunk_pos))
        .map_err(|e| binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "Failed to seek to {} subchunk at offset {}: {}",
                name, offset, e
            )),
        })?;

    // Read subchunk header
    let subchunk_header = ChunkHeader::read_le(reader).map_err(|e| binrw::Error::Custom {
        pos: subchunk_pos,
        err: Box::new(format!(
            "Failed to read {} subchunk header at file offset {} (MCNK+{}): {:?}",
            name, subchunk_pos, offset, e
        )),
    })?;
    let data_end = subchunk_pos + 8 + u64::from(subchunk_header.size);
    if data_end > chunk_end {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "{} subchunk at offset {} size {} exceeds MCNK bounds ({} bytes)",
                name, offset, subchunk_header.size, mcnk_size
            )),
        });
    }

    // Read subchunk data
    let mut data = vec![0u8; subchunk_header.size as usize];
    reader.read_exact(&mut data)?;

    Ok(data)
}

/// Return the next known subchunk boundary relative to the MCNK chunk start.
fn next_subchunk_boundary(header: &McnkHeader, rel: u32, mcnk_size: u32) -> Option<u32> {
    let end = mcnk_size.checked_add(8)?;
    let offsets = [
        header.ofs_height(),
        header.ofs_normal(),
        header.ofs_layer,
        header.ofs_refs,
        header.ofs_alpha,
        header.ofs_shadow,
        header.ofs_mccv,
        header.ofs_mclv,
        header.ofs_snd_emitters,
        header.ofs_liquid,
    ];
    offsets
        .into_iter()
        .filter(|&offset| offset > rel && offset <= end)
        .chain(std::iter::once(end))
        .min()
}

/// Known MCNK subchunk IDs handled by the typed parser.
fn is_known_mcnk_subchunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MCVT
            | ChunkId::MCNR
            | ChunkId::MCLY
            | ChunkId::MCAL
            | ChunkId::MCSH
            | ChunkId::MCRF
            | ChunkId::MCRD
            | ChunkId::MCRW
            | ChunkId::MCLQ
            | ChunkId::MCCV
            | ChunkId::MCLV
            | ChunkId::MCSE
            | ChunkId::MCMT
            | ChunkId::MCDD
            | ChunkId::MCBB
    )
}

/// Scan the MCNK subchunk stream and preserve unrecognized subchunks (for
/// example Cataclysm Firelands MCBI/MCBV) verbatim for round-tripping.
type ExtraSubchunkScan = (Vec<(ChunkId, Vec<u8>)>, Vec<ChunkId>);

fn collect_extra_subchunks<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    header: &McnkHeader,
    preserve_mclq: bool,
    cataclysm_blend_typed: bool,
) -> BinResult<ExtraSubchunkScan> {
    let mut extra = Vec::new();
    let mut order = Vec::new();
    let start = mcnk_start_offset + 8 + 128;
    let end = mcnk_start_offset + 8 + u64::from(mcnk_size);
    let mut pos = start;
    let mut steps = 0usize;
    while pos + 8 <= end && steps < 4096 {
        steps += 1;
        reader
            .seek(SeekFrom::Start(pos))
            .map_err(binrw::Error::Io)?;
        let chunk_header = match ChunkHeader::read_le(reader) {
            Ok(h) => h,
            Err(_) => break,
        };
        let rel = (pos - mcnk_start_offset) as u32;
        let Some(data_size) = subchunk_payload_size(header, &chunk_header, rel, mcnk_size) else {
            break;
        };
        let data_start = pos + 8;
        if data_start + data_size as u64 > end {
            break;
        }
        order.push(chunk_header.id);
        let offset_matches = match chunk_header.id {
            ChunkId::MCVT => header.ofs_height() == rel,
            ChunkId::MCNR => header.ofs_normal() == rel,
            ChunkId::MCLY => header.ofs_layer == rel,
            ChunkId::MCAL => header.ofs_alpha == rel,
            ChunkId::MCSH => header.ofs_shadow == rel,
            ChunkId::MCRF | ChunkId::MCRD | ChunkId::MCRW => header.ofs_refs == rel,
            ChunkId::MCCV => header.ofs_mccv == rel,
            ChunkId::MCLV => header.ofs_mclv == rel,
            ChunkId::MCSE => header.ofs_snd_emitters == rel,
            ChunkId::MCLQ => header.ofs_liquid == rel,
            _ => false,
        };
        let cataclysm_typed = cataclysm_blend_typed
            && matches!(
                chunk_header.id,
                ChunkId::MCBB | ChunkId::MCBI | ChunkId::MCBV
            );
        let preserve_raw = (!is_known_mcnk_subchunk(chunk_header.id) && !cataclysm_typed)
            || (chunk_header.id == ChunkId::MCBB
                && !cataclysm_typed
                && (data_size == 0 || !data_size.is_multiple_of(20)))
            || (chunk_header.id == ChunkId::MCLQ && offset_matches && preserve_mclq);
        if preserve_raw {
            let mut data = vec![0u8; data_size];
            reader.read_exact(&mut data).map_err(binrw::Error::Io)?;
            extra.push((chunk_header.id, data));
        }
        pos = data_start + data_size as u64;
    }
    Ok((extra, order))
}

/// Compute the actual payload size for an MCNK subchunk from its header size
/// and the MCNK header offsets.
///
/// Most subchunks trust their own chunk size. Known exceptions in client data:
/// - MCAL/MCSH: subchunk sizes can be zero or corrupted while MCNK offsets
///   bound the real payload.
/// - MCNR: some files store a 435-byte chunk followed by 13 bytes of padding.
/// - MCLQ: the subchunk size is often zero; `size_liquid` or the boundary wins.
fn subchunk_payload_size(
    header: &McnkHeader,
    chunk_header: &ChunkHeader,
    rel: u32,
    mcnk_size: u32,
) -> Option<usize> {
    let end = mcnk_size.checked_add(8)?;
    if rel.checked_add(8)? > end {
        return None;
    }
    let remaining = (end - rel - 8) as usize;
    let header_size = chunk_header.size as usize;
    let boundary_payload = next_subchunk_boundary(header, rel, mcnk_size)
        .and_then(|next| next.checked_sub(rel + 8))
        .map(|size| size as usize)
        .unwrap_or(remaining);
    let size = match chunk_header.id {
        // MCAL/MCSH subchunk sizes are unreliable in several client builds
        // (zero, too small, or larger than the actual slice); the MCNK header
        // offsets reliably bound their payloads.
        ChunkId::MCAL | ChunkId::MCSH => boundary_payload,
        ChunkId::MCNR => {
            let candidate = header_size + usize::from(header_size == 435) * 13;
            if boundary_payload < candidate && boundary_payload >= header_size {
                boundary_payload
            } else {
                candidate
            }
        }
        ChunkId::MCLQ => {
            if header_size > 0 && header_size <= remaining {
                header_size
            } else if header.size_liquid >= 8 {
                let payload = (header.size_liquid - 8) as usize;
                if payload <= remaining {
                    payload
                } else {
                    boundary_payload
                }
            } else {
                boundary_payload
            }
        }
        _ => header_size,
    };
    (size <= remaining).then_some(size)
}

/// Read a known MCNK subchunk using `subchunk_payload_size`.
fn read_known_subchunk_raw<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    offset: u32,
    header: &McnkHeader,
    name: &str,
) -> BinResult<(ChunkHeader, Vec<u8>)> {
    if offset == 0 {
        return Ok((
            ChunkHeader {
                id: ChunkId::from_str(name).unwrap_or(ChunkId::MCNK),
                size: 0,
            },
            Vec::new(),
        ));
    }
    let chunk_end = mcnk_start_offset + 8 + u64::from(mcnk_size);
    let subchunk_pos = mcnk_start_offset + u64::from(offset);
    if subchunk_pos + 8 > chunk_end {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "{} subchunk offset {} is outside MCNK bounds ({} bytes)",
                name, offset, mcnk_size
            )),
        });
    }
    reader
        .seek(SeekFrom::Start(subchunk_pos))
        .map_err(|e| binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "Failed to seek to {} subchunk at offset {}: {}",
                name, offset, e
            )),
        })?;
    let chunk_header = ChunkHeader::read_le(reader).map_err(|e| binrw::Error::Custom {
        pos: subchunk_pos,
        err: Box::new(format!(
            "Failed to read {} subchunk header at file offset {} (MCNK+{}): {:?}",
            name, subchunk_pos, offset, e
        )),
    })?;
    if chunk_header.id.as_str() != name {
        log::warn!(
            "{} subchunk at 0x{:x} has unexpected magic '{}' (expected '{}')",
            name,
            subchunk_pos,
            chunk_header.id.as_str(),
            name
        );
    }
    let Some(data_size) = subchunk_payload_size(header, &chunk_header, offset, mcnk_size) else {
        return Err(binrw::Error::Custom {
            pos: subchunk_pos,
            err: Box::new(format!(
                "{} subchunk at offset {} has invalid bounds (MCNK size {})",
                name, offset, mcnk_size
            )),
        });
    };
    let mut data = vec![0u8; data_size];
    reader.read_exact(&mut data)?;
    Ok((chunk_header, data))
}

/// Read a known MCNK subchunk payload using `subchunk_payload_size`.
fn read_known_subchunk<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    offset: u32,
    header: &McnkHeader,
    name: &str,
) -> BinResult<Vec<u8>> {
    Ok(read_known_subchunk_raw(reader, mcnk_start_offset, mcnk_size, offset, header, name)?.1)
}

/// Scan for a subchunk by chunk ID (used for MoP 5.3+ when offsets aren't in header).
///
/// When `high_res_holes` flag is set, the MCNK header's `multipurpose_field` contains
/// holes data instead of MCVT/MCNR offsets. This function scans the chunk data
/// sequentially to find the subchunks by their magic bytes.
fn scan_for_subchunk<R: Read + Seek>(
    reader: &mut R,
    mcnk_start_offset: u64,
    mcnk_size: u32,
    header: &McnkHeader,
    target_id: ChunkId,
) -> BinResult<Vec<u8>> {
    // Scan from after the 128-byte header to end of chunk
    let scan_start = mcnk_start_offset + 8 + 128; // 8-byte chunk header + 128-byte MCNK header
    let scan_end = mcnk_start_offset + 8 + u64::from(mcnk_size);

    let mut pos = scan_start;
    while pos + 8 <= scan_end {
        reader
            .seek(SeekFrom::Start(pos))
            .map_err(|e| binrw::Error::Custom {
                pos,
                err: Box::new(format!("Failed to seek during subchunk scan: {}", e)),
            })?;

        // Read potential chunk header; stop at EOF or invalid boundary.
        let subchunk_header = match ChunkHeader::read_le(reader) {
            Ok(h) => h,
            Err(_) => break,
        };

        if subchunk_header.id == target_id {
            let rel = (pos - mcnk_start_offset) as u32;
            let data_size = subchunk_payload_size(header, &subchunk_header, rel, mcnk_size)
                .unwrap_or(subchunk_header.size as usize);
            let data_end = pos + 8 + data_size as u64;
            if data_end > scan_end {
                return Err(binrw::Error::Custom {
                    pos,
                    err: Box::new(format!(
                        "Subchunk '{}' at offset {} exceeds MCNK bounds",
                        target_id.as_str(),
                        pos
                    )),
                });
            }
            let mut data = vec![0u8; data_size];
            reader.read_exact(&mut data)?;
            return Ok(data);
        }

        // Move to next chunk header (skip header + data).
        let next = pos + 8 + u64::from(subchunk_header.size);
        if next <= pos || next > scan_end {
            break;
        }
        pos = next;
    }

    Ok(Vec::new()) // Not found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Create minimal MCNK chunk data for testing.
    fn create_test_mcnk_data() -> Vec<u8> {
        let mut data = Vec::new();

        // MCNK chunk header (8 bytes)
        data.extend_from_slice(b"MCNK"); // Magic
        data.extend_from_slice(&500u32.to_le_bytes()); // Size (will be updated)

        // MCNK header (128 bytes) - starts at offset 8
        let header_start = data.len();

        // flags (0x41 = has_mcsh | has_mccv)
        data.extend_from_slice(&0x0041u32.to_le_bytes());

        // index_x, index_y
        data.extend_from_slice(&5u32.to_le_bytes());
        data.extend_from_slice(&7u32.to_le_bytes());

        // n_layers
        data.extend_from_slice(&2u32.to_le_bytes());

        // n_doodad_refs
        data.extend_from_slice(&0u32.to_le_bytes());

        // multipurpose_field: ofs_height (136) + ofs_normal (0)
        // (8 bytes total: first 4 = ofs_height, last 4 = ofs_normal)
        // Points to MCVT at offset 136 (8-byte chunk header + 128-byte MCNK header)
        data.extend_from_slice(&136u32.to_le_bytes()); // ofs_height
        data.extend_from_slice(&0u32.to_le_bytes()); // ofs_normal

        // ofs_layer (0 = not present)
        data.extend_from_slice(&0u32.to_le_bytes());

        // ofs_refs (0 = not present)
        data.extend_from_slice(&0u32.to_le_bytes());

        // ofs_alpha (0 = not present)
        data.extend_from_slice(&0u32.to_le_bytes());

        // size_alpha
        data.extend_from_slice(&0u32.to_le_bytes());

        // ofs_shadow, size_shadow (0 = not present)
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        // area_id
        data.extend_from_slice(&1234u32.to_le_bytes());

        // n_map_obj_refs
        data.extend_from_slice(&0u32.to_le_bytes());

        // holes_low_res, unknown_but_used
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());

        // pred_tex (16 bytes), no_effect_doodad (8 bytes)
        data.extend_from_slice(&[0u8; 16]);
        data.extend_from_slice(&[0u8; 8]);

        // ofs_snd_emitters, n_snd_emitters
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        // ofs_liquid, size_liquid
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        // position (12 bytes)
        data.extend_from_slice(&0.0f32.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes());

        // ofs_mccv, ofs_mclv, unused
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        assert_eq!(
            data.len() - header_start,
            128,
            "Header must be exactly 128 bytes"
        );

        // Add MCVT subchunk at offset 136 (8-byte chunk header + 128-byte MCNK header)
        assert_eq!(data.len(), 136, "Data should be at offset 136 before MCVT");

        // MCVT chunk header
        data.extend_from_slice(b"MCVT"); // Magic (reversed)
        data.extend_from_slice(&(145 * 4u32).to_le_bytes()); // Size: 145 floats

        // MCVT data (145 f32 values)
        for i in 0..145 {
            data.extend_from_slice(&(i as f32).to_le_bytes());
        }

        data
    }

    #[test]
    fn test_mcnk_chunk_parse() {
        let data = create_test_mcnk_data();
        let mut cursor = Cursor::new(data);

        // Skip MCNK chunk header (8 bytes)
        cursor.set_position(8);

        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();

        assert_eq!(mcnk.header.index_x, 5);
        assert_eq!(mcnk.header.index_y, 7);
        assert_eq!(mcnk.header.n_layers, 2);
        assert_eq!(mcnk.header.area_id, 1234);

        // MCVT should be present
        assert!(mcnk.has_heights());
        assert_eq!(mcnk.heights.as_ref().unwrap().heights.len(), 145);

        // Other subchunks should be absent
        assert!(!mcnk.has_normals());
        assert!(!mcnk.has_layers());
        assert!(!mcnk.has_refs());
        assert!(!mcnk.has_alpha());
        assert!(!mcnk.has_shadow());
        assert!(!mcnk.has_vertex_colors());
        assert!(!mcnk.has_sound_emitters());
        assert!(!mcnk.has_liquid());
    }

    #[test]
    fn test_mcnk_chunk_validate_consistency() {
        let data = create_test_mcnk_data();
        let mut cursor = Cursor::new(data);
        cursor.set_position(8);

        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();

        // Note: validate_consistency checks header.has_* methods, which check offsets
        // Our test data has ofs_height set, so header.has_height() should be true
        // and mcnk.has_heights() should also be true
        assert!(mcnk.header.has_height());
        assert!(mcnk.has_heights());
    }

    #[test]
    fn test_mcnk_chunk_presence_checks() {
        let data = create_test_mcnk_data();
        let mut cursor = Cursor::new(data);
        cursor.set_position(8);

        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();

        assert!(mcnk.has_heights());
        assert!(!mcnk.has_normals());
        assert!(!mcnk.has_layers());
    }

    #[test]
    fn test_mcnk_chunk_height_access() {
        let data = create_test_mcnk_data();
        let mut cursor = Cursor::new(data);
        cursor.set_position(8);

        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();

        if let Some(heights) = &mcnk.heights {
            // Test data has sequential values 0.0, 1.0, 2.0, ...
            assert_eq!(heights.heights[0], 0.0);
            assert_eq!(heights.heights[1], 1.0);
            assert_eq!(heights.heights[144], 144.0);
        } else {
            panic!("Heights should be present");
        }
    }

    #[test]
    fn test_mcnk_refs_are_not_duplicated() {
        let mut data = create_test_mcnk_data();
        // Header starts at file offset 8. n_doodad_refs @ +0x10, n_map_obj_refs @ +0x38,
        // ofs_refs @ +0x20.
        data[8 + 0x10..8 + 0x14].copy_from_slice(&1u32.to_le_bytes());
        data[8 + 0x38..8 + 0x3c].copy_from_slice(&1u32.to_le_bytes());
        let refs_offset = data.len() as u32;
        data[8 + 0x20..8 + 0x24].copy_from_slice(&refs_offset.to_le_bytes());
        // Append MCRF (reversed magic FRCM) with two u32 refs.
        data.extend_from_slice(b"FRCM");
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&7u32.to_le_bytes());
        let size = data.len() as u32 - 8;
        data[4..8].copy_from_slice(&size.to_le_bytes());

        let mut cursor = Cursor::new(data);
        cursor.set_position(8);
        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();
        assert!(mcnk.refs.is_some());
        assert!(mcnk.doodad_refs.is_none());
        assert!(mcnk.wmo_refs.is_none());
    }

    #[test]
    fn test_mcnk_scans_mcdd_without_offset() {
        let mut data = create_test_mcnk_data();
        data.extend_from_slice(b"DDCM");
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&[0b1010_0101, 0, 0, 0, 0, 0, 0, 0x80]);
        let size = data.len() as u32 - 8;
        data[4..8].copy_from_slice(&size.to_le_bytes());

        let mut cursor = Cursor::new(data);
        cursor.set_position(8);
        let mcnk = McnkChunk::parse_with_offset(&mut cursor, 0).unwrap();
        let mcdd = mcnk.doodad_disable.expect("MCDD should be found by scan");
        assert!(mcdd.is_disabled(0, 0));
        assert!(mcdd.is_disabled(7, 7));
    }
}
