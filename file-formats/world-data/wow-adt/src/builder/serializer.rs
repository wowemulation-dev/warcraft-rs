//! ADT file serialization with automatic offset calculation.
//!
//! This module implements the two-pass serialization strategy:
//! 1. Write all chunks with placeholder offsets, tracking positions
//! 2. Seek back and update offset tables (MHDR, MCIN) with calculated values
//!
//! This approach ensures correct offset calculation without requiring
//! pre-calculation of chunk sizes.

use std::collections::HashSet;
use std::io::{Seek, SeekFrom, Write};

use binrw::BinWrite;

use crate::chunks::mcnk::{
    MccvChunk, MclyChunk, MclyLayer, McnkChunk, McnkFlags, McnkHeader, McnrChunk, McvtChunk,
};
use crate::chunks::mh2o::Mh2oChunk;
#[cfg(test)]
use crate::chunks::mh2o::Mh2oHeader;
use crate::chunks::{
    McinChunk, McinEntry, MddfChunk, MhdrChunk, MmdxChunk, MmidChunk, ModfChunk, MtexChunk,
    MverChunk, MwidChunk, MwmoChunk,
};
use crate::error::{AdtError, Result};
use crate::{BuiltAdt, ChunkId};

/// Serialize BuiltAdt to a writer with automatic offset calculation.
///
/// Implements the two-pass serialization strategy:
/// - Pass 1: Write all chunks, track positions
/// - Pass 2: Update offset tables with calculated values
///
/// # Chunk Order
///
/// ```text
/// 1. MVER (version = 18)
/// 2. MHDR (placeholder, update later)
/// 3. MCIN (placeholder, update later)
/// 4. MTEX (texture filenames)
/// 5. MMDX (M2 model filenames)
/// 6. MMID (M2 model offsets)
/// 7. MWMO (WMO filenames)
/// 8. MWID (WMO offsets)
/// 9. MDDF (M2 placements)
/// 10. MODF (WMO placements)
/// 11. MFBO (if present, TBC+)
/// 12. MH2O (if present, WotLK+)
/// 13. MTXF (if present, WotLK+)
/// 14. MAMP (if present, Cataclysm+)
/// 15. MTXP (if present, MoP+)
/// 16-271. MCNK[0..255] (terrain chunks)
/// ```
///
/// # Arguments
///
/// * `adt` - Built ADT structure to serialize
/// * `writer` - Output writer (must support seeking)
///
/// # Errors
///
/// Returns error if:
/// - I/O operations fail
/// - Binary serialization fails
/// - Seeking fails during offset updates
fn is_known_root_chunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MVER
            | ChunkId::MHDR
            | ChunkId::MCIN
            | ChunkId::MTEX
            | ChunkId::MMDX
            | ChunkId::MMID
            | ChunkId::MWMO
            | ChunkId::MWID
            | ChunkId::MDDF
            | ChunkId::MODF
            | ChunkId::MCNK
            | ChunkId::MFBO
            | ChunkId::MH2O
            | ChunkId::MTXF
            | ChunkId::MAMP
            | ChunkId::MTXP
            | ChunkId::MBMH
            | ChunkId::MBBB
            | ChunkId::MBNV
            | ChunkId::MBMI
    )
}

fn write_raw_chunk<W: Write>(writer: &mut W, id: ChunkId, data: &[u8]) -> Result<()> {
    writer.write_all(&id.0)?;
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

struct ExtraChunkEmitter<'a> {
    order: &'a [ChunkId],
    extras: &'a [(ChunkId, Vec<u8>)],
    order_pos: usize,
    extra_pos: usize,
}

impl<'a> ExtraChunkEmitter<'a> {
    fn new(order: &'a [ChunkId], extras: &'a [(ChunkId, Vec<u8>)]) -> Self {
        Self {
            order,
            extras,
            order_pos: 0,
            extra_pos: 0,
        }
    }

    fn before<W: Write>(&mut self, writer: &mut W, expected: ChunkId) -> Result<()> {
        while self.order_pos < self.order.len() {
            let id = self.order[self.order_pos];
            if id == expected {
                self.order_pos += 1;
                return Ok(());
            }
            if is_known_root_chunk(id) {
                // Canonical sequence and original order diverged; leave
                // remaining extras for the final flush rather than risk
                // writing them at the wrong position.
                return Ok(());
            }
            if let Some((extra_id, data)) = self.extras.get(self.extra_pos)
                && *extra_id == id
            {
                write_raw_chunk(writer, *extra_id, data)?;
                self.extra_pos += 1;
                self.order_pos += 1;
                continue;
            }
            if self.extra_pos >= self.extras.len() {
                self.order_pos += 1;
            } else {
                // Unknown marker without matching payload; avoid spinning.
                self.order_pos += 1;
            }
        }
        Ok(())
    }

    fn finish<W: Write>(&mut self, writer: &mut W) -> Result<()> {
        while let Some((id, data)) = self.extras.get(self.extra_pos) {
            write_raw_chunk(writer, *id, data)?;
            self.extra_pos += 1;
        }
        Ok(())
    }
}

pub fn serialize_to_writer<W: Write + Seek>(adt: &BuiltAdt, writer: &mut W) -> Result<()> {
    if adt.is_split_root() {
        return serialize_split_root_to_writer(adt, writer);
    }

    // Track chunk positions for offset calculation
    let mut chunk_positions = ChunkPositions::default();
    let mut extras = ExtraChunkEmitter::new(adt.chunk_order(), adt.extra_chunks());

    // PASS 1: Write all chunks with placeholders

    // 1. Write MVER chunk (always version 18)
    let mver = MverChunk { version: 18 };
    extras.before(writer, ChunkId::MVER)?;
    write_chunk(writer, ChunkId::MVER, &mver)?;

    // 2. Write MHDR chunk (placeholder with all zeros)
    let mhdr_placeholder = MhdrChunk::default();
    extras.before(writer, ChunkId::MHDR)?;
    chunk_positions.mhdr_data_start = writer.stream_position()? + 8; // After chunk header
    write_chunk(writer, ChunkId::MHDR, &mhdr_placeholder)?;

    // 3. Write MCIN chunk (placeholder with all zeros)
    let mcin_placeholder = McinChunk::default();
    extras.before(writer, ChunkId::MCIN)?;
    chunk_positions.mcin_data_start = writer.stream_position()? + 8;
    write_chunk(writer, ChunkId::MCIN, &mcin_placeholder)?;

    // 4. Write MTEX chunk (texture filenames)
    let mtex = create_mtex_chunk(adt.textures());
    extras.before(writer, ChunkId::MTEX)?;
    chunk_positions.mtex = writer.stream_position()?;
    write_chunk(writer, ChunkId::MTEX, &mtex)?;

    // 5. Write MMDX chunk (M2 model filenames)
    let mmdx = create_mmdx_chunk(adt.models());
    extras.before(writer, ChunkId::MMDX)?;
    chunk_positions.mmdx = writer.stream_position()?;
    write_chunk(writer, ChunkId::MMDX, &mmdx)?;

    // 6. Write MMID chunk (M2 model offsets)
    let mmid = create_mmid_chunk(adt.models());
    extras.before(writer, ChunkId::MMID)?;
    chunk_positions.mmid = writer.stream_position()?;
    write_chunk(writer, ChunkId::MMID, &mmid)?;

    // 7. Write MWMO chunk (WMO filenames)
    let mwmo = create_mwmo_chunk(adt.wmos());
    extras.before(writer, ChunkId::MWMO)?;
    chunk_positions.mwmo = writer.stream_position()?;
    write_chunk(writer, ChunkId::MWMO, &mwmo)?;

    // 8. Write MWID chunk (WMO offsets)
    let mwid = create_mwid_chunk(adt.wmos());
    extras.before(writer, ChunkId::MWID)?;
    chunk_positions.mwid = writer.stream_position()?;
    write_chunk(writer, ChunkId::MWID, &mwid)?;

    // 9. Write MDDF chunk (M2 placements)
    let mddf = create_mddf_chunk(adt.doodad_placements());
    extras.before(writer, ChunkId::MDDF)?;
    chunk_positions.mddf = writer.stream_position()?;
    write_chunk(writer, ChunkId::MDDF, &mddf)?;

    // 10. Write MODF chunk (WMO placements)
    let modf = create_modf_chunk(adt.wmo_placements());
    extras.before(writer, ChunkId::MODF)?;
    chunk_positions.modf = writer.stream_position()?;
    write_chunk(writer, ChunkId::MODF, &modf)?;

    // 11. Write MH2O chunk (if present, WotLK+)
    if let Some(mh2o) = adt.water_data() {
        extras.before(writer, ChunkId::MH2O)?;
        chunk_positions.mh2o = Some(writer.stream_position()?);
        write_mh2o_chunk(writer, mh2o)?;
    }

    // 13. Write MTXF chunk (WotLK+), preserving absence on same-version
    // rebuilds where the source did not contain an MTXF chunk.
    if matches!(
        adt.version(),
        crate::AdtVersion::WotLK
            | crate::AdtVersion::Cataclysm
            | crate::AdtVersion::MoP
            | crate::AdtVersion::Forever
    ) && adt.emit_mtxf()
    {
        let mtxf = adt.texture_flags().cloned().unwrap_or_else(|| {
            // Generate empty MTXF with zeros for all textures
            crate::chunks::MtxfChunk {
                flags: vec![0; adt.textures().len()],
            }
        });
        extras.before(writer, ChunkId::MTXF)?;
        chunk_positions.mtxf = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MTXF, &mtxf)?;
    }

    // 14. Write MAMP chunk (if present, Cataclysm+)
    if let Some(mamp) = adt.texture_amplifier() {
        extras.before(writer, ChunkId::MAMP)?;
        chunk_positions.mamp = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MAMP, mamp)?;
    }

    // 15. Write MTXP chunk (if present, MoP+)
    if let Some(mtxp) = adt.texture_params() {
        extras.before(writer, ChunkId::MTXP)?;
        chunk_positions.mtxp = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MTXP, mtxp)?;
    }

    // 16. Write MBMH chunk (blend mesh headers, MoP+)
    if let Some(mbmh) = adt.blend_mesh_headers() {
        extras.before(writer, ChunkId::MBMH)?;
        chunk_positions.mbmh = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MBMH, mbmh)?;
    }

    // 17. Write MBBB chunk (blend mesh bounds, MoP+)
    if let Some(mbbb) = adt.blend_mesh_bounds() {
        extras.before(writer, ChunkId::MBBB)?;
        chunk_positions.mbbb = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MBBB, mbbb)?;
    }

    // 18. Write MBMI chunk (blend mesh indices, MoP+)
    if let Some(mbmi) = adt.blend_mesh_indices() {
        extras.before(writer, ChunkId::MBMI)?;
        chunk_positions.mbmi = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MBMI, mbmi)?;
    }

    // 19. Write MBNV chunk (blend mesh vertices, MoP+)
    if let Some(mbnv) = adt.blend_mesh_vertices() {
        extras.before(writer, ChunkId::MBNV)?;
        chunk_positions.mbnv = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MBNV, mbnv)?;
    }

    // 20-275. Write MCNK chunks (terrain tiles)
    // Use user-provided chunks if available, otherwise generate 256 minimal chunks
    chunk_positions.mcnk_start = writer.stream_position()?;

    if adt.mcnk_chunks().is_empty() {
        // No user chunks - generate 256 minimal MCNK chunks (16x16 grid)
        for y in 0..16 {
            for x in 0..16 {
                extras.before(writer, ChunkId::MCNK)?;
                let mcnk_start = writer.stream_position()?;
                write_minimal_mcnk_chunk(writer, x, y, adt.version())?;
                let mcnk_end = writer.stream_position()?;
                let mcnk_size = (mcnk_end - mcnk_start - 8) as u32;
                chunk_positions.mcnk_entries.push((mcnk_start, mcnk_size));
            }
        }
    } else {
        // Write user-provided MCNK chunks
        for mcnk in adt.mcnk_chunks() {
            extras.before(writer, ChunkId::MCNK)?;
            let mcnk_start = writer.stream_position()?;
            write_mcnk_chunk(
                writer,
                mcnk,
                adt.version(),
                false,
                adt.preserve_mcnk_layout(),
            )?;
            let mcnk_end = writer.stream_position()?;
            let mcnk_size = (mcnk_end - mcnk_start - 8) as u32;
            chunk_positions.mcnk_entries.push((mcnk_start, mcnk_size));
        }

        // Pad to 256 entries if fewer chunks provided
        while chunk_positions.mcnk_entries.len() < 256 {
            chunk_positions.mcnk_entries.push((0, 0));
        }
    }

    // MFBO follows the MCNK chunks in real TBC/WotLK files.
    if let Some(mfbo) = adt.flight_bounds() {
        extras.before(writer, ChunkId::MFBO)?;
        chunk_positions.mfbo = Some(writer.stream_position()?);
        write_chunk(writer, ChunkId::MFBO, mfbo)?;
    }

    extras.finish(writer)?;

    // PASS 2: Update offset tables

    // Calculate MHDR offsets (relative to MHDR data start)
    let mut mhdr = calculate_mhdr_offsets(&chunk_positions);
    if let Some(original) = adt.original_mhdr() {
        mhdr.flags = original.flags;
        mhdr.unused1 = original.unused1;
        mhdr.unused2 = original.unused2;
        mhdr.unused3 = original.unused3;
        mhdr.unused4 = original.unused4;
    }

    // Seek to MHDR data position and write calculated offsets
    writer.seek(SeekFrom::Start(chunk_positions.mhdr_data_start))?;
    mhdr.write_le(writer)?;

    // Calculate MCIN entries (absolute file offsets)
    let mcin = calculate_mcin_entries(&chunk_positions);

    // Seek to MCIN data position and write calculated entries
    writer.seek(SeekFrom::Start(chunk_positions.mcin_data_start))?;
    mcin.write_le(writer)?;

    // Flush to ensure all data is written
    writer.flush()?;

    Ok(())
}

/// Serialize a Cataclysm+ split root ADT.
///
/// Split roots contain only terrain geometry, liquids, and flight bounds:
/// MVER, MHDR, MH2O, MCNK[0..N], and MFBO. MCIN, MTEX, and object chunks live
/// in the companion `_tex0.adt` and `_obj0.adt` files instead.
fn serialize_split_root_to_writer<W: Write + Seek>(adt: &BuiltAdt, writer: &mut W) -> Result<()> {
    let mut extras = ExtraChunkEmitter::new(adt.chunk_order(), adt.extra_chunks());
    // 1. MVER
    let mver = MverChunk { version: 18 };
    extras.before(writer, ChunkId::MVER)?;
    write_chunk(writer, ChunkId::MVER, &mver)?;

    // 2. MHDR placeholder
    extras.before(writer, ChunkId::MHDR)?;
    let mhdr_data_start = writer.stream_position()? + 8;
    write_chunk(writer, ChunkId::MHDR, &MhdrChunk::default())?;

    // 3. MH2O (before MCNK chunks, matching real Cataclysm/MoP files)
    let mh2o_pos = if let Some(mh2o) = adt.water_data() {
        extras.before(writer, ChunkId::MH2O)?;
        let pos = writer.stream_position()?;
        write_mh2o_chunk(writer, mh2o)?;
        Some(pos)
    } else {
        None
    };

    // 4. MCNK chunks
    if adt.mcnk_chunks().is_empty() {
        for y in 0..16 {
            for x in 0..16 {
                extras.before(writer, ChunkId::MCNK)?;
                write_minimal_mcnk_chunk(writer, x, y, adt.version())?;
            }
        }
    } else {
        for mcnk in adt.mcnk_chunks() {
            extras.before(writer, ChunkId::MCNK)?;
            write_mcnk_chunk(
                writer,
                mcnk,
                adt.version(),
                true,
                adt.preserve_mcnk_layout(),
            )?;
        }
    }

    // 4b. Blend mesh chunks (MoP split roots place them after MCNK)
    if let Some(mbmh) = adt.blend_mesh_headers() {
        extras.before(writer, ChunkId::MBMH)?;
        write_chunk(writer, ChunkId::MBMH, mbmh)?;
    }
    if let Some(mbbb) = adt.blend_mesh_bounds() {
        extras.before(writer, ChunkId::MBBB)?;
        write_chunk(writer, ChunkId::MBBB, mbbb)?;
    }
    if let Some(mbmi) = adt.blend_mesh_indices() {
        extras.before(writer, ChunkId::MBMI)?;
        write_chunk(writer, ChunkId::MBMI, mbmi)?;
    }
    if let Some(mbnv) = adt.blend_mesh_vertices() {
        extras.before(writer, ChunkId::MBNV)?;
        write_chunk(writer, ChunkId::MBNV, mbnv)?;
    }

    // 5. MFBO (trailing in real split root files)
    let mfbo_pos = if let Some(mfbo) = adt.flight_bounds() {
        extras.before(writer, ChunkId::MFBO)?;
        let pos = writer.stream_position()?;
        write_chunk(writer, ChunkId::MFBO, mfbo)?;
        Some(pos)
    } else {
        None
    };

    extras.finish(writer)?;

    // Patch MHDR with offsets relative to MHDR data start.
    let relative_offset =
        |pos: Option<u64>| -> u32 { pos.map_or(0, |p| (p.saturating_sub(mhdr_data_start)) as u32) };
    let original_mhdr = adt.original_mhdr();
    let mhdr = MhdrChunk {
        flags: original_mhdr.map_or(if mfbo_pos.is_some() { 0x01 } else { 0 }, |h| h.flags),
        mcin_offset: 0,
        mtex_offset: 0,
        mmdx_offset: 0,
        mmid_offset: 0,
        mwmo_offset: 0,
        mwid_offset: 0,
        mddf_offset: 0,
        modf_offset: 0,
        mfbo_offset: relative_offset(mfbo_pos),
        mh2o_offset: relative_offset(mh2o_pos),
        mtxf_offset: 0,
        unused1: original_mhdr.map_or(0, |h| h.unused1),
        unused2: original_mhdr.map_or(0, |h| h.unused2),
        unused3: original_mhdr.map_or(0, |h| h.unused3),
        unused4: original_mhdr.map_or(0, |h| h.unused4),
    };
    writer.seek(SeekFrom::Start(mhdr_data_start))?;
    mhdr.write_le(writer)?;
    writer.flush()?;
    Ok(())
}

/// Write a minimal MCNK chunk with required sub-chunks for valid parsing.
///
/// Creates a structurally valid MCNK chunk containing:
/// - MCNK header with proper offsets
/// - MCVT (heights): Flat terrain at height 0.0
/// - MCNR (normals): All normals pointing up [0, 0, 127]
/// - MCLY (layers): Single texture layer referencing texture ID 0
///
/// This minimal implementation allows ADT files to parse correctly without
/// requiring full terrain data. Full terrain support is deferred to Phase 5.
///
/// # Arguments
///
/// * `writer` - Output writer
/// * `x` - Tile X coordinate (0-15)
/// * `y` - Tile Y coordinate (0-15)
///
/// # Errors
///
/// Returns error if I/O or serialization fails.
fn write_minimal_mcnk_chunk<W: Write + Seek>(
    writer: &mut W,
    x: u32,
    y: u32,
    version: crate::AdtVersion,
) -> Result<()> {
    // Calculate world position for this tile
    // Each tile is 33.33333 yards, ADT origin is at (0, 0)
    let tile_size = 533.33 / 16.0;
    let pos_x = x as f32 * tile_size;
    let pos_y = y as f32 * tile_size;
    let pos_z = 0.0; // Flat terrain at sea level

    // Track sub-chunk positions (relative to MCNK start, including 8-byte header)
    let mcnk_start = writer.stream_position()?;

    // Reserve space for MCNK header (8-byte chunk header + 128-byte MCNK header)
    let header_start = writer.stream_position()?;
    let placeholder = vec![0u8; 8 + 128]; // Total 136 bytes
    writer.write_all(&placeholder)?;

    // Write MCVT sub-chunk (vertex heights)
    let mcvt_offset = (writer.stream_position()? - mcnk_start) as u32;
    let mcvt = McvtChunk {
        heights: vec![0.0; 145], // 9x9 outer + 8x8 inner vertices, all at height 0
    };
    // Write manually due to Vec serialization issues
    writer.write_all(&ChunkId::MCVT.0)?;
    let data_size = (mcvt.heights.len() * 4) as u32;
    writer.write_all(&data_size.to_le_bytes())?;
    for height in &mcvt.heights {
        writer.write_all(&height.to_le_bytes())?;
    }

    // Write MCNR sub-chunk (vertex normals). Padding is Cataclysm+ only.
    let mcnr_offset = (writer.stream_position()? - mcnk_start) as u32;
    let mcnr = McnrChunk::default(); // All normals pointing up
    let mcnr_padding: &[u8] = if matches!(
        version,
        crate::AdtVersion::Cataclysm | crate::AdtVersion::MoP | crate::AdtVersion::Forever
    ) {
        &mcnr.padding
    } else {
        &[]
    };
    // Write manually due to Vec serialization issues
    writer.write_all(&ChunkId::MCNR.0)?;
    let data_size = (mcnr.normals.len() * 3 + mcnr_padding.len()) as u32;
    writer.write_all(&data_size.to_le_bytes())?;
    for normal in &mcnr.normals {
        writer.write_all(&[normal.x as u8, normal.z as u8, normal.y as u8])?;
    }
    writer.write_all(mcnr_padding)?;

    // Write MCLY sub-chunk (texture layers)
    let mcly_offset = (writer.stream_position()? - mcnk_start) as u32;
    let mcly = MclyChunk {
        layers: vec![MclyLayer {
            texture_id: 0,             // Reference to first texture in MTEX
            flags: Default::default(), // No special flags
            offset_in_mcal: 0,         // No alpha map
            effect_id: 0,              // No effect
        }],
    };
    write_chunk(writer, ChunkId::MCLY, &mcly)?;

    // Write MCCV sub-chunk (vertex colors, WotLK+)
    let mccv_offset = if matches!(
        version,
        crate::AdtVersion::WotLK
            | crate::AdtVersion::Cataclysm
            | crate::AdtVersion::MoP
            | crate::AdtVersion::Forever
    ) {
        let offset = (writer.stream_position()? - mcnk_start) as u32;
        let mccv = MccvChunk::default(); // Neutral colors (127, 127, 127, 127)
        // Write manually due to Vec serialization issues
        writer.write_all(&ChunkId::MCCV.0)?;
        let data_size = (mccv.colors.len() * 4) as u32; // 4 bytes per BGRA color
        writer.write_all(&data_size.to_le_bytes())?;
        for color in &mccv.colors {
            writer.write_all(&[color.b, color.g, color.r, color.a])?;
        }
        offset
    } else {
        0 // VanillaEarly has no MCCV
    };

    // Calculate MCNK chunk total size (excluding 8-byte chunk header)
    let mcnk_end = writer.stream_position()?;
    let mcnk_size = (mcnk_end - mcnk_start - 8) as u32;

    // Build MCNK header with calculated offsets
    let header = McnkHeader {
        flags: McnkFlags {
            value: if mccv_offset != 0 { 0x40 } else { 0 },
        },
        index_x: x,
        index_y: y,
        n_layers: 1, // One texture layer
        n_doodad_refs: 0,
        multipurpose_field: McnkHeader::multipurpose_from_offsets(mcvt_offset, mcnr_offset),
        ofs_layer: mcly_offset,
        ofs_refs: 0,  // No MCRF
        ofs_alpha: 0, // No MCAL
        size_alpha: 0,
        ofs_shadow: 0, // No MCSH
        size_shadow: 0,
        area_id: 0,
        n_map_obj_refs: 0,
        holes_low_res: 0,
        unknown_but_used: 1, // Always 1 per spec
        pred_tex: [0; 16],
        no_effect_doodad: [0; 8],
        ofs_snd_emitters: 0, // No MCSE
        n_snd_emitters: 0,
        ofs_liquid: 0, // No MCLQ
        size_liquid: 0,
        position: [pos_x, pos_y, pos_z],
        ofs_mccv: mccv_offset,
        ofs_mclv: 0, // No MCLV
        unused: 0,
    };

    // Seek back and write the actual header
    writer.seek(SeekFrom::Start(header_start))?;

    // Write chunk header (magic + size)
    ChunkId::MCNK.write_le(writer)?;
    writer.write_all(&mcnk_size.to_le_bytes())?;

    // Write MCNK header data
    header.write_le(writer)?;

    // Seek to end of chunk
    writer.seek(SeekFrom::Start(mcnk_end))?;

    Ok(())
}

/// Write a user-provided MCNK chunk with all its subchunks.
///
/// Serializes a complete McnkChunk including:
/// - MCNK header with proper offset calculations
/// - All subchunks present in the chunk (MCVT, MCNR, MCLY, MCAL, MCRF, MCSH, MCLQ, MCCV, MCSE, etc.)
///
/// This preserves all user-provided terrain data during round-trip serialization.
///
/// # Arguments
///
/// * `writer` - Output writer (must support seeking)
/// * `mcnk` - User-provided MCNK chunk with all data
///
/// # Errors
///
/// Returns error if I/O or serialization fails.
fn canonical_mcnk_order(mcnk: &McnkChunk, split_root: bool) -> Vec<ChunkId> {
    let mut order = Vec::new();
    if mcnk.heights.is_some() {
        order.push(ChunkId::MCVT);
    }
    if mcnk.vertex_colors.is_some() {
        order.push(ChunkId::MCCV);
    }
    if mcnk.vertex_lighting.is_some() {
        order.push(ChunkId::MCLV);
    }
    if mcnk.normals.is_some() {
        order.push(ChunkId::MCNR);
    }
    if !split_root {
        if mcnk.layers.is_some() {
            order.push(ChunkId::MCLY);
        }
        if mcnk.refs.is_some() {
            order.push(ChunkId::MCRF);
        }
        if mcnk.shadow.is_some() {
            order.push(ChunkId::MCSH);
        }
        if mcnk.alpha.is_some() {
            order.push(ChunkId::MCAL);
        }
    }
    if mcnk.liquid.is_some() {
        order.push(ChunkId::MCLQ);
    }
    for (id, _) in &mcnk.extra_subchunks {
        order.push(*id);
    }
    if mcnk.sound_emitters.is_some() {
        order.push(ChunkId::MCSE);
    }
    if !split_root {
        if mcnk.doodad_refs.is_some() {
            order.push(ChunkId::MCRD);
        }
        if mcnk.wmo_refs.is_some() {
            order.push(ChunkId::MCRW);
        }
        if mcnk.materials.is_some() {
            order.push(ChunkId::MCMT);
        }
    }
    if mcnk.doodad_disable.is_some() {
        order.push(ChunkId::MCDD);
    }
    if mcnk.blend_batches.is_some() {
        order.push(ChunkId::MCBB);
    }
    if mcnk.cataclysm_blend.is_some() {
        order.push(ChunkId::MCBB);
        order.push(ChunkId::MCBI);
        order.push(ChunkId::MCBV);
    }
    order
}

fn write_extra_mcnk_subchunk<W: Write + Seek>(
    writer: &mut W,
    mcnk: &McnkChunk,
    mcnk_start: u64,
    header: &mut McnkHeader,
    id: ChunkId,
    extra_used: &mut [bool],
) -> Result<bool> {
    for (index, (extra_id, data)) in mcnk.extra_subchunks.iter().enumerate() {
        if extra_used[index] || *extra_id != id {
            continue;
        }
        extra_used[index] = true;
        if id == ChunkId::MCLQ {
            header.ofs_liquid = (writer.stream_position()? - mcnk_start) as u32;
            header.size_liquid = (8 + data.len()) as u32;
            // Legacy MCLQ chunk header size is historically zero.
            writer.write_all(&id.0)?;
            writer.write_all(&0u32.to_le_bytes())?;
            writer.write_all(data)?;
        } else {
            writer.write_all(&id.0)?;
            writer.write_all(&(data.len() as u32).to_le_bytes())?;
            writer.write_all(data)?;
        }
        return Ok(true);
    }
    Ok(false)
}

fn write_mcnk_chunk<W: Write + Seek>(
    writer: &mut W,
    mcnk: &McnkChunk,
    version: crate::AdtVersion,
    split_root: bool,
    preserve_layout: bool,
) -> Result<()> {
    let mcnk_start = writer.stream_position()?;

    // Reserve space for MCNK header (8-byte chunk header + 128-byte MCNK header)
    let header_start = writer.stream_position()?;
    let placeholder = vec![0u8; 8 + 128];
    writer.write_all(&placeholder)?;

    // Track offsets for header
    let mut header = mcnk.header.clone();

    if preserve_layout {
        // Preserve original optional offsets/flags for fields whose chunk is
        // absent: real client files often carry stale nonzero offsets or
        // zero-sized markers that must round-trip verbatim.
    } else {
        // Canonicalize optional fields for new files and cross-version conversions.
        header.ofs_layer = 0;
        header.n_layers = 0;
        header.ofs_refs = 0;
        header.ofs_alpha = 0;
        header.size_alpha = 0;
        header.ofs_shadow = 0;
        header.size_shadow = 0;
        header.ofs_liquid = 0;
        header.size_liquid = 0;
        header.ofs_mccv = 0;
        header.ofs_mclv = 0;
        header.ofs_snd_emitters = 0;
        header.n_snd_emitters = 0;
        header.flags.value &= !(0x01 | 0x40);
    }
    if !preserve_layout && !header.flags.high_res_holes() {
        header.multipurpose_field = [0u8; 8]; // ofs_height and ofs_normal will be set when written
    }
    if split_root {
        // In Cataclysm+ split roots the texture and object subchunks live in
        // _tex0/_obj0; keep the root MCNK header focused on terrain.
        header.n_layers = 0;
        header.n_doodad_refs = 0;
        header.n_map_obj_refs = 0;
        if mcnk.shadow.is_some() {
            header.flags.value |= 0x01;
        }
    }

    let canonical = canonical_mcnk_order(mcnk, split_root);
    let mut order = if preserve_layout && !mcnk.subchunk_order.is_empty() {
        mcnk.subchunk_order.clone()
    } else {
        canonical.clone()
    };
    // Append any chunks present in typed/extra state but absent from the
    // original order (new or edited data), including duplicate extra IDs.
    for id in &canonical {
        let needed = canonical.iter().filter(|&&entry| entry == *id).count();
        let present = order.iter().filter(|&&entry| entry == *id).count();
        for _ in present..needed {
            order.push(*id);
        }
    }

    let mut emitted: HashSet<ChunkId> = HashSet::new();
    let mut extra_used = vec![false; mcnk.extra_subchunks.len()];

    for id in order {
        match id {
            ChunkId::MCVT => {
                if let Some(mcvt) = &mcnk.heights
                    && emitted.insert(id)
                {
                    let offset = (writer.stream_position()? - mcnk_start) as u32;
                    if !header.flags.high_res_holes() {
                        header.multipurpose_field[0..4].copy_from_slice(&offset.to_le_bytes());
                    }
                    writer.write_all(&ChunkId::MCVT.0)?;
                    let data_size = (mcvt.heights.len() * 4) as u32;
                    writer.write_all(&data_size.to_le_bytes())?;
                    for height in &mcvt.heights {
                        writer.write_all(&height.to_le_bytes())?;
                    }
                }
            }
            ChunkId::MCCV => {
                if let Some(mccv) = &mcnk.vertex_colors
                    && emitted.insert(id)
                {
                    if !preserve_layout {
                        header.flags.value |= 0x40;
                    }
                    header.ofs_mccv = (writer.stream_position()? - mcnk_start) as u32;
                    writer.write_all(&ChunkId::MCCV.0)?;
                    let data_size = (mccv.colors.len() * 4) as u32;
                    writer.write_all(&data_size.to_le_bytes())?;
                    for color in &mccv.colors {
                        writer.write_all(&[color.b, color.g, color.r, color.a])?;
                    }
                }
            }
            ChunkId::MCLV => {
                if let Some(mclv) = &mcnk.vertex_lighting
                    && emitted.insert(id)
                {
                    header.ofs_mclv = (writer.stream_position()? - mcnk_start) as u32;
                    write_chunk(writer, ChunkId::MCLV, mclv)?;
                }
            }
            ChunkId::MCNR => {
                if let Some(mcnr) = &mcnk.normals
                    && emitted.insert(id)
                {
                    let offset = (writer.stream_position()? - mcnk_start) as u32;
                    if !header.flags.high_res_holes() {
                        header.multipurpose_field[4..8].copy_from_slice(&offset.to_le_bytes());
                    }
                    let mcnr_padding: &[u8] = &mcnr.padding;
                    let padding_in_size = version >= crate::AdtVersion::Cataclysm;
                    writer.write_all(&ChunkId::MCNR.0)?;
                    let declared_size =
                        mcnr.normals.len() * 3 + usize::from(padding_in_size) * mcnr_padding.len();
                    writer.write_all(&(declared_size as u32).to_le_bytes())?;
                    for normal in &mcnr.normals {
                        writer.write_all(&[normal.x as u8, normal.z as u8, normal.y as u8])?;
                    }
                    writer.write_all(mcnr_padding)?;
                }
            }
            ChunkId::MCLY if !split_root => {
                if let Some(mcly) = &mcnk.layers
                    && emitted.insert(id)
                {
                    header.ofs_layer = (writer.stream_position()? - mcnk_start) as u32;
                    header.n_layers = mcly.layers.len() as u32;
                    write_chunk(writer, ChunkId::MCLY, mcly)?;
                }
            }
            ChunkId::MCRF if !split_root => {
                if let Some(mcrf) = &mcnk.refs
                    && emitted.insert(id)
                {
                    header.ofs_refs = (writer.stream_position()? - mcnk_start) as u32;
                    write_chunk(writer, ChunkId::MCRF, mcrf)?;
                }
            }
            ChunkId::MCSH if !split_root => {
                if let Some(mcsh) = &mcnk.shadow
                    && emitted.insert(id)
                {
                    if !preserve_layout {
                        header.flags.value |= 0x01;
                    }
                    header.ofs_shadow = (writer.stream_position()? - mcnk_start) as u32;
                    let shadow_start = writer.stream_position()?;
                    write_chunk(writer, ChunkId::MCSH, mcsh)?;
                    let shadow_end = writer.stream_position()?;
                    header.size_shadow = (shadow_end - shadow_start - 8) as u32;
                }
            }
            ChunkId::MCAL if !split_root => {
                if let Some(mcal) = &mcnk.alpha
                    && emitted.insert(id)
                {
                    header.ofs_alpha = (writer.stream_position()? - mcnk_start) as u32;
                    let alpha_start = writer.stream_position()?;
                    let data_len = mcal.data.len() as u32;
                    let declared_size = if preserve_layout {
                        match mcal.declared_size {
                            Some(0) => 0,
                            Some(declared) if mcal.source_data_len == Some(data_len) => declared,
                            Some(_) => data_len,
                            None if version == crate::AdtVersion::WotLK => 0,
                            None => data_len,
                        }
                    } else if version == crate::AdtVersion::WotLK {
                        0
                    } else {
                        data_len
                    };
                    writer.write_all(&ChunkId::MCAL.0)?;
                    writer.write_all(&declared_size.to_le_bytes())?;
                    writer.write_all(&mcal.data)?;
                    let alpha_end = writer.stream_position()?;
                    header.size_alpha = (alpha_end - alpha_start) as u32;
                }
            }
            ChunkId::MCLQ => {
                if let Some(mclq) = &mcnk.liquid
                    && emitted.insert(id)
                {
                    header.ofs_liquid = (writer.stream_position()? - mcnk_start) as u32;
                    let liquid_start = writer.stream_position()?;
                    let payload_len =
                        (8 + mclq.vertices.len() * 8 + mclq.tile_flags.len() + mclq.extra.len())
                            as u32;
                    let declared_size = if preserve_layout {
                        match mclq.declared_size {
                            Some(0) | None => 0,
                            Some(declared) if mclq.source_payload_len == Some(payload_len) => {
                                declared
                            }
                            Some(_) => payload_len,
                        }
                    } else {
                        0
                    };
                    writer.write_all(&ChunkId::MCLQ.0)?;
                    writer.write_all(&declared_size.to_le_bytes())?;
                    mclq.write_options(writer, binrw::Endian::Little, ())
                        .map_err(|e| {
                            crate::error::AdtError::BinrwError(format!(
                                "Failed to serialize MCLQ: {e}"
                            ))
                        })?;
                    let liquid_end = writer.stream_position()?;
                    if !preserve_layout || header.size_liquid != 0 || declared_size == 0 {
                        header.size_liquid = (liquid_end - liquid_start) as u32;
                    }
                } else {
                    write_extra_mcnk_subchunk(
                        writer,
                        mcnk,
                        mcnk_start,
                        &mut header,
                        id,
                        &mut extra_used,
                    )?;
                }
            }
            ChunkId::MCSE => {
                if let Some(mcse) = &mcnk.sound_emitters
                    && emitted.insert(id)
                {
                    header.ofs_snd_emitters = (writer.stream_position()? - mcnk_start) as u32;
                    header.n_snd_emitters = mcse.count() as u32;
                    write_chunk(writer, ChunkId::MCSE, mcse)?;
                }
            }
            ChunkId::MCRD if !split_root => {
                if let Some(mcrd) = &mcnk.doodad_refs
                    && emitted.insert(id)
                {
                    if header.ofs_refs == 0 {
                        header.ofs_refs = (writer.stream_position()? - mcnk_start) as u32;
                    }
                    write_chunk(writer, ChunkId::MCRD, mcrd)?;
                }
            }
            ChunkId::MCRW if !split_root => {
                if let Some(mcrw) = &mcnk.wmo_refs
                    && emitted.insert(id)
                {
                    if header.ofs_refs == 0 {
                        header.ofs_refs = (writer.stream_position()? - mcnk_start) as u32;
                    }
                    write_chunk(writer, ChunkId::MCRW, mcrw)?;
                }
            }
            ChunkId::MCMT if !split_root => {
                if let Some(mcmt) = &mcnk.materials
                    && emitted.insert(id)
                {
                    write_chunk(writer, ChunkId::MCMT, mcmt)?;
                }
            }
            ChunkId::MCDD => {
                if let Some(mcdd) = &mcnk.doodad_disable
                    && emitted.insert(id)
                {
                    write_chunk(writer, ChunkId::MCDD, mcdd)?;
                }
            }
            ChunkId::MCBB => {
                if let Some(mcbb) = &mcnk.blend_batches
                    && emitted.insert(id)
                {
                    write_chunk(writer, ChunkId::MCBB, mcbb)?;
                } else if let Some(blend) = &mcnk.cataclysm_blend
                    && emitted.insert(id)
                {
                    write_chunk(writer, ChunkId::MCBB, &blend.batch)?;
                } else {
                    write_extra_mcnk_subchunk(
                        writer,
                        mcnk,
                        mcnk_start,
                        &mut header,
                        id,
                        &mut extra_used,
                    )?;
                }
            }
            ChunkId::MCBI => {
                if let Some(blend) = &mcnk.cataclysm_blend
                    && emitted.insert(id)
                {
                    write_chunk_bytes(writer, ChunkId::MCBI, &blend.mcbi_bytes())?;
                } else {
                    write_extra_mcnk_subchunk(
                        writer,
                        mcnk,
                        mcnk_start,
                        &mut header,
                        id,
                        &mut extra_used,
                    )?;
                }
            }
            ChunkId::MCBV => {
                if let Some(blend) = &mcnk.cataclysm_blend
                    && emitted.insert(id)
                {
                    write_chunk_bytes(writer, ChunkId::MCBV, &blend.mcbv_bytes())?;
                } else {
                    write_extra_mcnk_subchunk(
                        writer,
                        mcnk,
                        mcnk_start,
                        &mut header,
                        id,
                        &mut extra_used,
                    )?;
                }
            }
            other => {
                write_extra_mcnk_subchunk(
                    writer,
                    mcnk,
                    mcnk_start,
                    &mut header,
                    other,
                    &mut extra_used,
                )?;
            }
        }
    }

    // Calculate total MCNK size
    let mcnk_end = writer.stream_position()?;
    let mcnk_size = (mcnk_end - mcnk_start - 8) as u32;

    // Seek back and write header
    writer.seek(SeekFrom::Start(header_start))?;
    ChunkId::MCNK.write_le(writer)?;
    writer.write_all(&mcnk_size.to_le_bytes())?;
    header.write_le(writer)?;

    // Seek to end
    writer.seek(SeekFrom::Start(mcnk_end))?;

    Ok(())
}

/// Tracked positions of chunks during serialization.
#[derive(Default)]
struct ChunkPositions {
    /// Position of MHDR data (after 8-byte header)
    mhdr_data_start: u64,
    /// Position of MCIN data (after 8-byte header)
    mcin_data_start: u64,
    /// Position of MTEX chunk
    mtex: u64,
    /// Position of MMDX chunk
    mmdx: u64,
    /// Position of MMID chunk
    mmid: u64,
    /// Position of MWMO chunk
    mwmo: u64,
    /// Position of MWID chunk
    mwid: u64,
    /// Position of MDDF chunk
    mddf: u64,
    /// Position of MODF chunk
    modf: u64,
    /// Position of MFBO chunk (if present)
    mfbo: Option<u64>,
    /// Position of MH2O chunk (if present)
    mh2o: Option<u64>,
    /// Position of MTXF chunk (if present)
    mtxf: Option<u64>,
    /// Position of MAMP chunk (if present)
    mamp: Option<u64>,
    /// Position of MTXP chunk (if present)
    mtxp: Option<u64>,
    /// Position of MBMH chunk (blend mesh headers, if present)
    mbmh: Option<u64>,
    /// Position of MBBB chunk (blend mesh bounds, if present)
    mbbb: Option<u64>,
    /// Position of MBNV chunk (blend mesh vertices, if present)
    mbnv: Option<u64>,
    /// Position of MBMI chunk (blend mesh indices, if present)
    mbmi: Option<u64>,
    /// Position of first MCNK chunk
    mcnk_start: u64,
    /// MCNK entries: (absolute offset, size)
    mcnk_entries: Vec<(u64, u32)>,
}

/// Calculate MHDR offsets relative to MHDR data start.
fn calculate_mhdr_offsets(positions: &ChunkPositions) -> MhdrChunk {
    let base = positions.mhdr_data_start;

    // Helper to calculate relative offset
    let relative_offset = |pos: u64| -> u32 { if pos == 0 { 0 } else { (pos - base) as u32 } };

    MhdrChunk {
        flags: calculate_mhdr_flags(positions),
        mcin_offset: relative_offset(positions.mcin_data_start - 8), // Offset to chunk start
        mtex_offset: relative_offset(positions.mtex),
        mmdx_offset: relative_offset(positions.mmdx),
        mmid_offset: relative_offset(positions.mmid),
        mwmo_offset: relative_offset(positions.mwmo),
        mwid_offset: relative_offset(positions.mwid),
        mddf_offset: relative_offset(positions.mddf),
        modf_offset: relative_offset(positions.modf),
        mfbo_offset: positions.mfbo.map_or(0, relative_offset),
        mh2o_offset: positions.mh2o.map_or(0, relative_offset),
        mtxf_offset: positions.mtxf.map_or(0, relative_offset),
        unused1: 0,
        unused2: 0,
        unused3: 0,
        unused4: 0,
    }
}

/// Calculate MHDR flags based on present optional chunks.
fn calculate_mhdr_flags(positions: &ChunkPositions) -> u32 {
    let mut flags = 0u32;

    // 0x01: MFBO present (flight bounds)
    if positions.mfbo.is_some() {
        flags |= 0x01;
    }

    flags
}

/// Calculate MCIN entries with absolute file offsets.
fn calculate_mcin_entries(positions: &ChunkPositions) -> McinChunk {
    let mut entries = Vec::with_capacity(256);

    // Add actual MCNK entries. Real files store the full MCNK chunk span
    // (8-byte chunk header plus payload) in the MCIN size field.
    for &(offset, size) in &positions.mcnk_entries {
        entries.push(McinEntry {
            offset: offset as u32,
            size: size + 8,
            flags: 0,
            async_id: 0,
        });
    }

    // Pad to 256 entries with zeros
    while entries.len() < 256 {
        entries.push(McinEntry::default());
    }

    McinChunk { entries }
}

/// Write chunk header and data.
///
/// Writes 8-byte header (4-byte magic + 4-byte size) followed by chunk data.
fn write_chunk_bytes<W: Write + Seek>(
    writer: &mut W,
    chunk_id: ChunkId,
    data: &[u8],
) -> Result<()> {
    writer.write_all(&chunk_id.0)?;
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

fn write_chunk<W: Write + Seek, T: BinWrite>(
    writer: &mut W,
    chunk_id: ChunkId,
    data: &T,
) -> Result<()>
where
    for<'a> <T as BinWrite>::Args<'a>: Default,
{
    // Write chunk header
    writer.write_all(&chunk_id.0)?;

    // Write chunk data directly (size calculated by seeking)
    let data_start = writer.stream_position()?;
    writer.write_all(&[0u8; 4])?; // Placeholder for size

    // Write data
    data.write_le(writer)
        .map_err(|e| AdtError::BinrwError(format!("Failed to serialize {chunk_id}: {e}")))?;

    let data_end = writer.stream_position()?;
    let size = (data_end - data_start - 4) as u32;

    // Seek back and write size
    writer.seek(SeekFrom::Start(data_start))?;
    writer.write_all(&size.to_le_bytes())?;
    writer.seek(SeekFrom::Start(data_end))?;

    Ok(())
}

/// Write MH2O chunk with multi-level offset structure.
///
/// MH2O has a complex structure:
/// 1. Chunk header (8 bytes: magic + size)
/// 2. 256 MH2O headers (12 bytes each = 3072 bytes)
/// 3. Variable data (instances, attributes) with offsets relative to data start
///
/// All offsets in headers are relative to the start of chunk data (after the 8-byte header).
fn write_mh2o_chunk<W: Write + Seek>(writer: &mut W, mh2o: &Mh2oChunk) -> Result<()> {
    use crate::chunks::mh2o::{Mh2oInstance, VertexDataArray};
    use binrw::BinWrite;

    writer.write_all(&ChunkId::MH2O.0)?;
    let size_pos = writer.stream_position()?;
    writer.write_all(&[0u8; 4])?;
    let data_start = writer.stream_position()?;

    const HEADER_SIZE: usize = 12;
    const HEADER_COUNT: usize = 256;
    const ATTRIBUTES_SIZE: u64 = 16;

    // Real client MH2O layout:
    //   256 headers
    //   all Mh2oInstance records for all entries, in entry order
    //   then per entry: attributes, exists bitmap(s), vertex data
    let mut headers: Vec<crate::chunks::mh2o::Mh2oHeader> = Vec::with_capacity(HEADER_COUNT);
    let mut cursor = (HEADER_SIZE * HEADER_COUNT) as u64;
    for entry in &mh2o.entries {
        let mut header = entry.header;
        header.offset_attributes = 0;
        if entry.instances.is_empty() {
            header.offset_instances = 0;
            header.layer_count = 0;
        } else {
            header.offset_instances = cursor as u32;
            header.layer_count = entry.instances.len() as u32;
            cursor += (entry.instances.len() * Mh2oInstance::SIZE) as u64;
        }
        headers.push(header);
    }

    let mut instance_records: Vec<Vec<Mh2oInstance>> = Vec::with_capacity(mh2o.entries.len());
    for (index, entry) in mh2o.entries.iter().enumerate() {
        if let Some(_attrs) = &entry.attributes {
            if let Some(header) = headers.get_mut(index) {
                header.offset_attributes = cursor as u32;
            }
            cursor += ATTRIBUTES_SIZE;
        }

        let mut instances = entry.instances.clone();
        for (instance_index, instance) in instances.iter_mut().enumerate() {
            if entry
                .exists_bitmaps
                .get(instance_index)
                .and_then(|bitmap| bitmap.as_ref())
                .is_some()
            {
                instance.offset_exists_bitmap = cursor as u32;
                cursor += instance.bitmap_size() as u64;
            } else {
                instance.offset_exists_bitmap = 0;
            }

            if let Some(vertex_data) = entry
                .vertex_data
                .get(instance_index)
                .and_then(|data| data.as_ref())
            {
                instance.offset_vertex_data = cursor as u32;
                let (_, _, width, height) = instance.effective_dimensions();
                let vertex_count = (width as usize + 1) * (height as usize + 1);
                cursor += (vertex_count * vertex_data.format().bytes_per_vertex()) as u64;
            } else {
                instance.offset_vertex_data = 0;
            }
        }
        instance_records.push(instances);
    }

    while headers.len() < HEADER_COUNT {
        headers.push(crate::chunks::mh2o::Mh2oHeader::default());
    }

    for header in &headers {
        header
            .write_le(writer)
            .map_err(|e| AdtError::BinrwError(format!("Failed to write MH2O header: {e}")))?;
    }
    for instances in &instance_records {
        for instance in instances {
            instance
                .write_le(writer)
                .map_err(|e| AdtError::BinrwError(format!("Failed to write MH2O instance: {e}")))?;
        }
    }

    for entry in &mh2o.entries {
        if let Some(attrs) = &entry.attributes {
            attrs.write_le(writer).map_err(|e| {
                AdtError::BinrwError(format!("Failed to write MH2O attributes: {e}"))
            })?;
        }
        for (instance_index, instance) in entry.instances.iter().enumerate() {
            if let Some(bitmap) = entry
                .exists_bitmaps
                .get(instance_index)
                .and_then(|bitmap| bitmap.as_ref())
            {
                let bytes = bitmap.to_le_bytes();
                let byte_count = instance.bitmap_size().min(bytes.len());
                writer.write_all(&bytes[..byte_count])?;
            }
            if let Some(vertex_data) = entry
                .vertex_data
                .get(instance_index)
                .and_then(|data| data.as_ref())
            {
                let (x_offset, y_offset, width, height) = instance.effective_dimensions();
                let mut indices = Vec::with_capacity((width as usize + 1) * (height as usize + 1));
                for gy in 0..=height as usize {
                    for gx in 0..=width as usize {
                        let x = x_offset as usize + gx;
                        let y = y_offset as usize + gy;
                        indices.push((x <= 8 && y <= 8).then_some(y * 9 + x));
                    }
                }
                match vertex_data {
                    VertexDataArray::HeightDepth(vertices) => {
                        for index in &indices {
                            let height = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0.0, |v| v.height);
                            writer.write_all(&height.to_le_bytes())?;
                        }
                        for index in &indices {
                            let depth = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0, |v| v.depth);
                            writer.write_all(&[depth])?;
                        }
                    }
                    VertexDataArray::HeightUv(vertices) => {
                        for index in &indices {
                            let height = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0.0, |v| v.height);
                            writer.write_all(&height.to_le_bytes())?;
                        }
                        for index in &indices {
                            let uv = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(crate::chunks::mh2o::UvMapEntry::default(), |v| v.uv);
                            uv.write_le(writer).map_err(|e| {
                                AdtError::BinrwError(format!(
                                    "Failed to write HeightUv uv entry: {e}"
                                ))
                            })?;
                        }
                    }
                    VertexDataArray::DepthOnly(vertices) => {
                        for index in &indices {
                            let depth = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0, |v| v.depth);
                            writer.write_all(&[depth])?;
                        }
                    }
                    VertexDataArray::HeightUvDepth(vertices) => {
                        for index in &indices {
                            let height = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0.0, |v| v.height);
                            writer.write_all(&height.to_le_bytes())?;
                        }
                        for index in &indices {
                            let uv = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(crate::chunks::mh2o::UvMapEntry::default(), |v| v.uv);
                            uv.write_le(writer).map_err(|e| {
                                AdtError::BinrwError(format!(
                                    "Failed to write HeightUvDepth uv entry: {e}"
                                ))
                            })?;
                        }
                        for index in &indices {
                            let depth = index
                                .and_then(|i| vertices[i].as_ref())
                                .map_or(0, |v| v.depth);
                            writer.write_all(&[depth])?;
                        }
                    }
                }
            }
        }
    }

    let data_end = writer.stream_position()?;
    let chunk_size = (data_end - data_start) as u32;
    let _ = cursor;
    writer.seek(SeekFrom::Start(size_pos))?;
    writer.write_all(&chunk_size.to_le_bytes())?;
    writer.seek(SeekFrom::Start(data_end))?;
    Ok(())
}

/// Create MTEX chunk from texture filenames.
fn create_mtex_chunk(textures: &[String]) -> MtexChunk {
    MtexChunk {
        filenames: textures.to_vec(),
    }
}

/// Create MMDX chunk from M2 model filenames.
fn create_mmdx_chunk(models: &[String]) -> MmdxChunk {
    MmdxChunk {
        filenames: models.to_vec(),
    }
}

/// Create MMID chunk from M2 model filenames.
///
/// Calculates byte offsets for each filename in the MMDX chunk.
fn create_mmid_chunk(models: &[String]) -> MmidChunk {
    let mut offsets = Vec::new();
    let mut current_offset = 0u32;

    for model in models {
        offsets.push(current_offset);
        current_offset += model.len() as u32 + 1; // +1 for null terminator
    }

    MmidChunk { offsets }
}

/// Create MWMO chunk from WMO filenames.
fn create_mwmo_chunk(wmos: &[String]) -> MwmoChunk {
    MwmoChunk {
        filenames: wmos.to_vec(),
    }
}

/// Create MWID chunk from WMO filenames.
///
/// Calculates byte offsets for each filename in the MWMO chunk.
fn create_mwid_chunk(wmos: &[String]) -> MwidChunk {
    let mut offsets = Vec::new();
    let mut current_offset = 0u32;

    for wmo in wmos {
        offsets.push(current_offset);
        current_offset += wmo.len() as u32 + 1; // +1 for null terminator
    }

    MwidChunk { offsets }
}

/// Create MDDF chunk from doodad placements.
fn create_mddf_chunk(placements: &[crate::chunks::DoodadPlacement]) -> MddfChunk {
    MddfChunk {
        placements: placements.to_vec(),
    }
}

/// Create MODF chunk from WMO placements.
fn create_modf_chunk(placements: &[crate::chunks::WmoPlacement]) -> ModfChunk {
    ModfChunk {
        placements: placements.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AdtVersion;
    use crate::builder::AdtBuilder;
    use crate::chunks::{McnkChunk, McnkFlags, McnkHeader};
    use std::io::{Cursor, Read};

    /// Create minimal MCNK chunk for testing.
    fn create_minimal_mcnk() -> McnkChunk {
        McnkChunk {
            header: McnkHeader {
                flags: McnkFlags { value: 0 },
                index_x: 0,
                index_y: 0,
                n_layers: 0,
                n_doodad_refs: 0,
                multipurpose_field: McnkHeader::multipurpose_from_offsets(0, 0),
                ofs_layer: 0,
                ofs_refs: 0,
                ofs_alpha: 0,
                size_alpha: 0,
                ofs_shadow: 0,
                size_shadow: 0,
                area_id: 0,
                n_map_obj_refs: 0,
                holes_low_res: 0,
                unknown_but_used: 0,
                pred_tex: [0; 16],
                no_effect_doodad: [0; 8],
                ofs_snd_emitters: 0,
                n_snd_emitters: 0,
                ofs_liquid: 0,
                size_liquid: 0,
                position: [0.0, 0.0, 0.0],
                ofs_mccv: 0,
                ofs_mclv: 0,
                unused: 0,
            },
            heights: None,
            normals: None,
            layers: None,
            materials: None,
            refs: None,
            doodad_refs: None,
            wmo_refs: None,
            alpha: None,
            shadow: None,
            vertex_colors: None,
            vertex_lighting: None,
            sound_emitters: None,
            liquid: None,
            doodad_disable: None,
            blend_batches: None,
            cataclysm_blend: None,
            extra_subchunks: Vec::new(),
            subchunk_order: Vec::new(),
        }
    }

    #[test]
    fn test_serialize_minimal_adt() {
        let adt = AdtBuilder::new()
            .with_version(AdtVersion::VanillaEarly)
            .add_texture("terrain/grass.blp")
            .add_mcnk_chunk(create_minimal_mcnk())
            .build()
            .expect("Failed to build ADT");

        let mut buffer = Cursor::new(Vec::new());
        serialize_to_writer(&adt, &mut buffer).expect("Failed to serialize ADT");

        let data = buffer.into_inner();

        // Verify file starts with MVER chunk
        assert_eq!(&data[0..4], b"REVM"); // MVER reversed
        assert_eq!(u32::from_le_bytes([data[4], data[5], data[6], data[7]]), 4); // Size = 4
        assert_eq!(
            u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
            18
        ); // Version = 18
    }

    #[test]
    fn test_chunk_ordering() {
        let adt = AdtBuilder::new()
            .add_texture("test.blp")
            .add_mcnk_chunk(create_minimal_mcnk())
            .build()
            .expect("Failed to build ADT");

        let mut buffer = Cursor::new(Vec::new());
        serialize_to_writer(&adt, &mut buffer).expect("Failed to serialize ADT");

        let data = buffer.into_inner();
        let mut cursor = Cursor::new(&data);

        // Verify chunk order by reading magic bytes
        let mut read_magic = || {
            let mut magic = [0u8; 4];
            cursor.read_exact(&mut magic).unwrap();
            let mut size_bytes = [0u8; 4];
            cursor.read_exact(&mut size_bytes).unwrap();
            let size = u32::from_le_bytes(size_bytes);
            cursor.seek(SeekFrom::Current(size as i64)).unwrap();
            ChunkId(magic)
        };

        assert_eq!(read_magic(), ChunkId::MVER);
        assert_eq!(read_magic(), ChunkId::MHDR);
        assert_eq!(read_magic(), ChunkId::MCIN);
        assert_eq!(read_magic(), ChunkId::MTEX);
        assert_eq!(read_magic(), ChunkId::MMDX);
        assert_eq!(read_magic(), ChunkId::MMID);
        assert_eq!(read_magic(), ChunkId::MWMO);
        assert_eq!(read_magic(), ChunkId::MWID);
        assert_eq!(read_magic(), ChunkId::MDDF);
        assert_eq!(read_magic(), ChunkId::MODF);
    }

    #[test]
    fn test_offset_calculation() {
        let adt = AdtBuilder::new()
            .add_texture("test.blp")
            .add_mcnk_chunk(create_minimal_mcnk())
            .build()
            .expect("Failed to build ADT");

        let mut buffer = Cursor::new(Vec::new());
        serialize_to_writer(&adt, &mut buffer).expect("Failed to serialize ADT");

        let data = buffer.into_inner();

        // Find MHDR chunk and verify offsets are non-zero
        let mhdr_offset = 12; // After MVER (4+4+4 bytes)
        let mhdr_data_offset = mhdr_offset + 8; // After MHDR header

        // Read MHDR offsets
        let mcin_offset = u32::from_le_bytes([
            data[mhdr_data_offset + 4],
            data[mhdr_data_offset + 5],
            data[mhdr_data_offset + 6],
            data[mhdr_data_offset + 7],
        ]);
        let mtex_offset = u32::from_le_bytes([
            data[mhdr_data_offset + 8],
            data[mhdr_data_offset + 9],
            data[mhdr_data_offset + 10],
            data[mhdr_data_offset + 11],
        ]);

        // Verify offsets are non-zero
        assert!(mcin_offset > 0, "MCIN offset should be non-zero");
        assert!(mtex_offset > 0, "MTEX offset should be non-zero");
    }

    #[test]
    fn test_mmid_offset_calculation() {
        let models = vec!["model1.m2".to_string(), "model2.m2".to_string()];
        let mmid = create_mmid_chunk(&models);

        assert_eq!(mmid.offsets.len(), 2);
        assert_eq!(mmid.offsets[0], 0);
        assert_eq!(mmid.offsets[1], 10); // "model1.m2\0" = 10 bytes
    }

    #[test]
    fn test_mwid_offset_calculation() {
        let wmos = vec!["building.wmo".to_string(), "castle.wmo".to_string()];
        let mwid = create_mwid_chunk(&wmos);

        assert_eq!(mwid.offsets.len(), 2);
        assert_eq!(mwid.offsets[0], 0);
        assert_eq!(mwid.offsets[1], 13); // "building.wmo\0" = 13 bytes
    }

    #[test]
    fn test_write_chunk() {
        let mut buffer = Cursor::new(Vec::new());
        let mver = MverChunk { version: 18 };

        write_chunk(&mut buffer, ChunkId::MVER, &mver).expect("Failed to write chunk");

        let data = buffer.into_inner();

        // Verify chunk header
        assert_eq!(&data[0..4], b"REVM"); // Magic
        assert_eq!(u32::from_le_bytes([data[4], data[5], data[6], data[7]]), 4); // Size
        assert_eq!(
            u32::from_le_bytes([data[8], data[9], data[10], data[11]]),
            18
        ); // Version
    }

    #[test]
    fn test_mhdr_flags_no_optional_chunks() {
        let positions = ChunkPositions::default();
        let flags = calculate_mhdr_flags(&positions);
        assert_eq!(flags, 0);
    }

    #[test]
    fn test_mhdr_flags_with_mfbo() {
        let positions = ChunkPositions {
            mfbo: Some(1000),
            ..Default::default()
        };
        let flags = calculate_mhdr_flags(&positions);
        assert_eq!(flags, 0x01);
    }

    #[test]
    fn test_mhdr_flags_with_mh2o() {
        let positions = ChunkPositions {
            mh2o: Some(2000),
            ..Default::default()
        };
        let flags = calculate_mhdr_flags(&positions);
        // MH2O is referenced by the offset, not an MHDR flag (0x02 = northrend).
        assert_eq!(flags, 0);
    }

    #[test]
    fn test_mhdr_flags_with_both() {
        let positions = ChunkPositions {
            mfbo: Some(1000),
            mh2o: Some(2000),
            ..Default::default()
        };
        let flags = calculate_mhdr_flags(&positions);
        assert_eq!(flags, 0x01);
    }

    #[test]
    fn test_mh2o_serialization() {
        use crate::chunks::mh2o::{Mh2oAttributes, Mh2oEntry, Mh2oInstance};

        // Create MH2O chunk with water in one entry
        let mut entries = vec![Mh2oEntry::default(); 256];

        // Add water to entry 0 (first chunk)
        entries[0] = Mh2oEntry {
            header: Mh2oHeader {
                offset_instances: 0, // Will be calculated during serialization
                layer_count: 1,
                offset_attributes: 0, // Will be calculated
            },
            instances: vec![Mh2oInstance {
                liquid_type: 5,          // Water
                liquid_object_or_lvf: 0, // LVF 0
                min_height_level: 100.0,
                max_height_level: 105.0,
                x_offset: 0,
                y_offset: 0,
                width: 8,
                height: 8,
                offset_exists_bitmap: 0, // No bitmap (full coverage)
                offset_vertex_data: 0,   // No vertex data
            }],
            vertex_data: vec![None], // No vertex data (uses min/max height)
            exists_bitmaps: vec![None], // No exists bitmap (full coverage)
            attributes: Some(Mh2oAttributes {
                fishable: 0xFFFFFFFFFFFFFFFF, // All fishable
                deep: 0x0000000000000000,     // No deep water
            }),
        };

        let mh2o = Mh2oChunk { entries };

        // Serialize
        let mut buffer = Cursor::new(Vec::new());
        write_mh2o_chunk(&mut buffer, &mh2o).expect("Failed to write MH2O chunk");

        let data = buffer.into_inner();

        // Verify chunk header
        assert_eq!(&data[0..4], b"O2HM"); // Magic (reversed)
        let chunk_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);

        // Size should be: 256 headers (3072 bytes) + 1 instance (24 bytes) + 1 attributes (16 bytes) = 3112 bytes
        assert_eq!(chunk_size, 3112);

        // Verify first header has offsets
        let header_offset = 8; // After chunk header
        let offset_instances = u32::from_le_bytes([
            data[header_offset],
            data[header_offset + 1],
            data[header_offset + 2],
            data[header_offset + 3],
        ]);
        let layer_count = u32::from_le_bytes([
            data[header_offset + 4],
            data[header_offset + 5],
            data[header_offset + 6],
            data[header_offset + 7],
        ]);
        let offset_attributes = u32::from_le_bytes([
            data[header_offset + 8],
            data[header_offset + 9],
            data[header_offset + 10],
            data[header_offset + 11],
        ]);

        // First header should point to data after all 256 headers
        assert_eq!(offset_instances, 3072); // After 256 * 12 bytes of headers
        assert_eq!(layer_count, 1);
        assert_eq!(offset_attributes, 3096); // After headers + instance (3072 + 24)

        // Verify second header is empty
        let second_header_offset = header_offset + 12;
        let second_offset_instances = u32::from_le_bytes([
            data[second_header_offset],
            data[second_header_offset + 1],
            data[second_header_offset + 2],
            data[second_header_offset + 3],
        ]);
        let second_layer_count = u32::from_le_bytes([
            data[second_header_offset + 4],
            data[second_header_offset + 5],
            data[second_header_offset + 6],
            data[second_header_offset + 7],
        ]);

        assert_eq!(second_offset_instances, 0);
        assert_eq!(second_layer_count, 0);
    }
}
