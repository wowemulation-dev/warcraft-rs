use crate::chunk_discovery::ChunkDiscovery;
use crate::chunk_header::ChunkHeader;
use crate::chunks::{
    MliqHeader, MobaEntry, MobnEntry, MobsEntry, MocvEntry, MonrEntry, MopyEntry, MopbEntry,
    MorbEntry, MotaEntry, MotvEntry, MovtEntry, Mpy2Entry, WmoGroupBvh, WmoGroupBvhNode,
    WmoTriangleMaterial, WmoTriangleMaterialSource, WmoGroupMolpRecord, WmoGroupMolsRecord,
    WmoGroupMop2Record, WmoGroupMoplRecord, WmoGroupMos2Record, WmoGroupPairRecord,
};
use crate::error::{Result, WmoError};
use crate::wmo_group_types::WmoGroup as LegacyWmoGroup;
use binrw::{BinRead, BinReaderExt};
use std::io::{Read, Seek, SeekFrom};

/// Group flags applied by the pinned antiportal group branch.
pub const WMO_ANTIPORTAL_GROUP_FLAGS: u32 = 0x0400_0080;

/// Resolved `MNLR` preload entry matching the pinned group setup/render
/// cache semantics (`0x141b35130`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedMnlrPreload {
    /// `MNLD` record index from the group `MNLR` list.
    pub index: u16,
    /// Image FileDataID read from `MNLD + 0x64` (non-zero only).
    pub file_data_id: u32,
    /// Number of times this index occurs in the group `MNLR` list.
    pub reference_count: usize,
}

/// One span inside a pinned packed WMO group data buffer
/// (`0x141bd1bb0` copy order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedPackedSpan {
    pub id: &'static str,
    pub offset: usize,
    pub length: usize,
}

/// Pinned contiguous group-chunk pack produced in the order and record
/// sizes used by `0x141bd1bb0`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinnedGroupPackedData {
    pub bytes: Vec<u8>,
    pub spans: Vec<PinnedPackedSpan>,
}

/// Apply the pinned group-name `antiportal` special path.
///
/// Returns `true` when the client skips normal batch rendering for the
/// group. Groups with flags `0x0c00_0000` set or MOGP `flags2` bit `0x100`
/// take the skip path directly. Otherwise, a group whose MOGP
/// `group_name` offset resolves to the literal `antiportal` sets
/// `0x0400_0080` on both the group flags and the matching root `MOGI`
/// flags. Normal groups return `false`.
pub fn apply_wmo_antiportal_group_path(
    group_flags: &mut u32,
    group_flags2: u32,
    group_name_offset: u32,
    root: &mut crate::root_parser::WmoRoot,
    group_index: usize,
) -> bool {
    if *group_flags & 0x0C00_0000 != 0 || group_flags2 & 0x100 != 0 {
        return true;
    }
    if root.group_name_at_offset(group_name_offset) != Some("antiportal") {
        return false;
    }
    *group_flags |= WMO_ANTIPORTAL_GROUP_FLAGS;
    if let Some(info) = root.group_info.get_mut(group_index) {
        info.flags |= WMO_ANTIPORTAL_GROUP_FLAGS;
    }
    true
}

fn read_vertex_color_stream<R: Read + Seek>(
    reader: &mut R,
    byte_size: u32,
) -> std::result::Result<Vec<MocvEntry>, Box<dyn std::error::Error>> {
    let count = byte_size as usize / 4;
    let mut colors = Vec::with_capacity(count);
    for _ in 0..count {
        colors.push(MocvEntry::read(reader)?);
    }
    Ok(colors)
}

/// WMO Group file structure with extended chunk support
#[derive(Debug, Clone)]
pub struct WmoGroup {
    /// Version (always 17 for supported versions)
    pub version: u32,
    /// Group index (calculated from MOGN)
    pub group_index: u32,
    /// Group name index (offset into MOGN)
    pub group_name_index: u32,
    /// Descriptive group name index (offset into MOGN)
    pub descriptive_name_index: u32,
    /// Group flags
    pub flags: u32,
    /// Bounding box [min_x, min_y, min_z, max_x, max_y, max_z]
    pub bounding_box: Vec<f32>,
    /// Portal information
    pub portal_start: u16,
    pub portal_count: u16,
    /// Batch counts (trans, int, ext)
    pub trans_batch_count: u16,
    pub int_batch_count: u16,
    pub ext_batch_count: u16,
    /// Unknown batch type (padding or batch_type_d)
    pub batch_type_d: u16,
    /// Fog indices (up to 4)
    pub fog_ids: Vec<u8>,
    /// Liquid group ID
    pub group_liquid: u32,
    /// WMOAreaTable ID
    pub area_table_id: u32,
    /// Additional flags (Cataclysm+)
    pub flags2: u32,
    /// Parent or first child split group index
    pub parent_split_group: i16,
    /// Next split child group index
    pub next_split_child: i16,
    /// Number of triangles in this group (calculated)
    pub n_triangles: u32,
    /// Number of vertices in this group (calculated)
    pub n_vertices: u32,

    // Extended chunk data
    /// Material info per triangle (MOPY)
    pub material_info: Vec<MopyEntry>,
    /// Pinned shared triangle-material table (`+0x298` / `+0x330`,
    /// expanded from `MOPY` or supplied directly by `MPY2`, last chunk wins).
    pub pinned_triangle_materials: Vec<WmoTriangleMaterial>,
    /// Last chunk kind that populated the shared triangle-material table.
    pub pinned_triangle_material_source: Option<WmoTriangleMaterialSource>,
    /// Pinned `MOPY` expansion marker (`+0x368`), set only by `MOPY`.
    pub mopy_expansion_marker: bool,
    /// Vertex indices (MOVI)
    pub vertex_indices: Vec<u16>,
    /// Vertex positions (MOVT)
    pub vertex_positions: Vec<MovtEntry>,
    /// Vertex normals (MONR)
    pub vertex_normals: Vec<MonrEntry>,
    /// Primary texture coordinates (first `MOTV` chunk).
    pub texture_coords: Vec<MotvEntry>,
    /// Every parsed `MOTV` stream in encounter order.
    ///
    /// The pinned dispatcher (`0x141b3751b`) appends each chunk pointer to
    /// a four-entry array, so render preparation consumes at most four UV
    /// sets while preserving all chunks for round-trip.
    pub texture_coord_streams: Vec<Vec<MotvEntry>>,
    /// Render batches (MOBA)
    pub render_batches: Vec<MobaEntry>,
    /// Primary vertex color stream (MOCV routed to client `+0x2e0`).
    pub vertex_colors: Vec<MocvEntry>,
    /// Secondary vertex color stream (MOCV routed to client `+0x2e8` when
    /// group flag `0x04` is clear or the primary stream is already set).
    pub secondary_vertex_colors: Vec<MocvEntry>,
    /// Third vertex color stream (`MOC2`, client `+0x2f0`).
    pub moc2_colors: Vec<MocvEntry>,
    /// Every parsed `MOCV` stream in encounter order. The pinned client
    /// dispatcher overwrites the secondary pointer for repeated chunks.
    pub mocv_streams: Vec<Vec<MocvEntry>>,
    /// Every parsed `MOC2` stream in encounter order (last chunk wins).
    pub moc2_chunks: Vec<Vec<MocvEntry>>,
    /// Light references (MOLR)
    pub light_refs: Vec<u16>,
    /// Doodad references (MODR)
    pub doodad_refs: Vec<u16>,
    /// BSP tree nodes (MOBN)
    pub bsp_nodes: Vec<MobnEntry>,
    /// BSP face indices (MOBR)
    pub bsp_face_indices: Vec<u16>,
    /// Liquid data (MLIQ)
    pub liquid_header: Option<MliqHeader>,
    /// Raw MLIQ chunk payload (header + vertex data) for round-trip writes.
    pub liquid_data: Option<Vec<u8>>,
    /// Query face start (MOGX - Dragonflight+)
    pub query_face_start: Option<u32>,
    /// Extended material info (MPY2 - Dragonflight+)
    pub extended_materials: Vec<Mpy2Entry>,
    /// Extended vertex indices (MOVX - Shadowlands+)
    pub extended_vertex_indices: Vec<u32>,
    /// Query faces (MOQG - Dragonflight+)
    pub query_faces: Vec<u32>,
    /// Triangle strip indices (MORI)
    pub triangle_strip_indices: Vec<u16>,
    /// Additional render batches (MORB)
    pub additional_render_batches: Vec<MorbEntry>,
    /// Pinned MOTA first-index array (`+0x2f8`, `MOBA` count `u16`s).
    pub mota_first_indices: Vec<u16>,
    /// MOTA `C4Vector` tangent entries (`+0x300`, 16 bytes each).
    pub tangent_arrays: Vec<MotaEntry>,
    /// Number of parsed `MOTA` chunks in encounter order.
    pub mota_chunk_count: usize,
    /// First parsed `MOTA` payload preserved for byte-exact duplicates.
    pub mota_first_payload: Option<Vec<u8>>,
    /// Shadow batches (MOBS)
    pub shadow_batches: Vec<MobsEntry>,
    /// `MNLR` u16 references (`+0xf0`, count `+0x164`).
    pub mnlr_refs: Vec<u16>,
    /// `MFBR` u16 references (`+0x128`, count `+0x194`).
    pub mfbr_refs: Vec<u16>,
    /// `MFVR` u16 references (`+0x120`, count `+0x190`).
    pub mfvr_refs: Vec<u16>,
    /// `MAVR` u16 references (`+0x110`, count `+0x188`).
    pub mavr_refs: Vec<u16>,
    /// `MBVR` u16 references (`+0x118`, count `+0x18c`).
    pub mbvr_refs: Vec<u16>,
    /// `MPVR` u16 references (`+0x108`, count `+0x180`).
    pub mpvr_refs: Vec<u16>,
    /// `MLSP` 8-byte records (`+0x130`, count `+0x168`).
    pub mlsp_records: Vec<WmoGroupPairRecord>,
    /// `MLSO` 8-byte records (`+0x148`, count `+0x178`).
    pub mlso_records: Vec<WmoGroupPairRecord>,
    /// `MLSS` 8-byte records (`+0x138`, count `+0x174`).
    pub mlss_records: Vec<WmoGroupPairRecord>,
    /// `MLSK` 8-byte records (`+0x140`, count `+0x170`).
    pub mlsk_records: Vec<WmoGroupPairRecord>,
    /// `MOLP` 44-byte records (`+0xd0`, count `+0x158`).
    pub molp_records: Vec<WmoGroupMolpRecord>,
    /// `MOLS` 56-byte records (`+0xe0`, count `+0x160`).
    pub mols_records: Vec<WmoGroupMolsRecord>,
    /// `MOP2` 96-byte records (`+0xd8`, count `+0x15c`).
    pub mop2_records: Vec<WmoGroupMop2Record>,
    /// `MOPB` 24-byte batches (`+0xc0`, count `+0x1a4`).
    pub mopb_batches: Vec<MopbEntry>,
    /// `MOPL` 16-byte records (`+0x308`, count `+0x350`).
    pub mopl_records: Vec<WmoGroupMoplRecord>,
    /// `MOS2` 108-byte records (`+0xe8`, count `+0x16c`).
    pub mos2_records: Vec<WmoGroupMos2Record>,
    /// `MDAL` first dword (`+0x1b0`).
    pub mdal_value: Option<u32>,
    /// Valid `MBVH` hierarchy payload, if present.
    pub bvh: Option<WmoGroupBvh>,
    /// Second `MOGX` payload dword; its low byte is stored at `+0x369`.
    pub query_face_second_word: Option<u32>,
    /// Chunk identifiers present in the source file, including empty markers.
    pub present_chunks: Vec<String>,
    /// Additional duplicate nested chunk payloads in original encounter order.
    pub raw_extra_chunks: Vec<(String, Vec<u8>)>,
    /// Trailing bytes after the pinned MOTA first-index/tangent split.
    pub mota_trailing_bytes: Vec<u8>,
}

/// MOGP chunk header structure (corrected based on wowdev.wiki)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MogpHeader {
    group_name: u32,             // offset into MOGN
    descriptive_group_name: u32, // offset into MOGN
    flags: u32,                  // group flags
    #[br(count = 6)]
    bounding_box: Vec<f32>, // min xyz, max xyz
    portal_start: u16,           // index into portal references
    portal_count: u16,           // number of portal items
    trans_batch_count: u16,
    int_batch_count: u16,
    ext_batch_count: u16,
    padding_or_batch_type_d: u16,
    #[br(count = 4)]
    fog_ids: Vec<u8>, // fog IDs from MFOG
    group_liquid: u32, // liquid-related
    unique_id: u32,    // WMOAreaTable reference
    flags2: u32,
    parent_or_first_child_split_group_index: i16,
    next_split_child_group_index: i16,
}

/// Lightweight WMO group header metadata from `MOGP`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoGroupHeaderInfo {
    pub group_name: u32,
    pub descriptive_group_name: u32,
    pub flags: u32,
    pub bounding_box: Vec<f32>,
    pub portal_start: u16,
    pub portal_count: u16,
    pub trans_batch_count: u16,
    pub int_batch_count: u16,
    pub ext_batch_count: u16,
    pub batch_type_d: u16,
    pub fog_ids: Vec<u8>,
    pub group_liquid: u32,
    pub area_table_id: u32,
    pub flags2: u32,
    pub parent_split_group: i16,
    pub next_split_child: i16,
}

/// Lightweight BSP/raycast metadata extracted from a WMO group file.
///
/// Contains only the chunks needed for `MOBN`/`MOBR` BSP traversal and
/// downward surface queries (`MOVT` positions and `MOVI` indices).
#[derive(Debug, Clone, Default)]
pub struct WmoGroupBspMetadata {
    pub bsp_nodes: Vec<MobnEntry>,
    pub bsp_face_indices: Vec<u16>,
    pub vertex_positions: Vec<MovtEntry>,
    pub vertex_indices: Vec<u16>,
}

fn find_mogp_chunk<R: Read + Seek>(reader: &mut R) -> Result<(u64, u32)> {
    for _ in 0..64 {
        let header = ChunkHeader::read(reader)
            .map_err(|err| WmoError::InvalidFormat(format!("group chunk header: {err}")))?;
        if header.id.as_str() == "MOGP" {
            return Ok((reader.stream_position()?, header.size));
        }
        reader.seek(SeekFrom::Current(i64::from(header.size)))?;
    }
    Err(WmoError::MissingRequiredChunk("MOGP".to_string()))
}

/// Read only the `MOGP` group header without parsing group geometry chunks.
///
/// # Errors
///
/// Returns an error when the chunk stream is invalid or `MOGP` is missing.
pub fn parse_wmo_group_header<R: Read + Seek>(reader: &mut R) -> Result<WmoGroupHeaderInfo> {
    let (mogp_data_start, mogp_size) = find_mogp_chunk(reader)?;
    if mogp_size < 68 {
        return Err(WmoError::InvalidChunkSize(mogp_size));
    }
    reader.seek(SeekFrom::Start(mogp_data_start))?;
    let header = MogpHeader::read(reader)
        .map_err(|err| WmoError::InvalidFormat(format!("MOGP header: {err}")))?;
    Ok(WmoGroupHeaderInfo {
        group_name: header.group_name,
        descriptive_group_name: header.descriptive_group_name,
        flags: header.flags,
        bounding_box: header.bounding_box,
        portal_start: header.portal_start,
        portal_count: header.portal_count,
        trans_batch_count: header.trans_batch_count,
        int_batch_count: header.int_batch_count,
        ext_batch_count: header.ext_batch_count,
        batch_type_d: header.padding_or_batch_type_d,
        fog_ids: header.fog_ids,
        group_liquid: header.group_liquid,
        area_table_id: header.unique_id,
        flags2: header.flags2,
        parent_split_group: header.parent_or_first_child_split_group_index,
        next_split_child: header.next_split_child_group_index,
    })
}

/// Read only the `MOBN`, `MOBR`, `MOVT`, and `MOVI` chunks from a WMO group.
///
/// `MOPY`, `MONR`, `MOTV`, `MOBA`, `MOCV`, `MOBN` adjacency chunks other than
/// the BSP pair, liquid, and collision chunks are skipped without decoding.
///
/// # Errors
///
/// Returns an error when the `MOGP` header/nested chunk stream is invalid.
pub fn parse_wmo_group_bsp_metadata<R: Read + Seek>(reader: &mut R) -> Result<WmoGroupBspMetadata> {
    let (mogp_data_start, mogp_size) = find_mogp_chunk(reader)?;
    if mogp_size < 68 {
        return Err(WmoError::InvalidChunkSize(mogp_size));
    }
    let mogp_end = mogp_data_start
        .checked_add(u64::from(mogp_size))
        .ok_or(WmoError::InvalidChunkSize(mogp_size))?;
    reader.seek(SeekFrom::Start(mogp_data_start + 68))?;
    let mut metadata = WmoGroupBspMetadata::default();
    while reader.stream_position()? < mogp_end {
        let chunk_header = ChunkHeader::read(reader)
            .map_err(|err| WmoError::InvalidFormat(format!("nested chunk header: {err}")))?;
        let chunk_start = reader.stream_position()?;
        let chunk_end = chunk_start
            .checked_add(u64::from(chunk_header.size))
            .ok_or(WmoError::InvalidChunkSize(chunk_header.size))?;
        if chunk_end > mogp_end {
            return Err(WmoError::InvalidChunkSize(chunk_header.size));
        }
        match chunk_header.id.as_str() {
            "MOBN" => {
                let count = chunk_header.size as usize / 16;
                metadata.bsp_nodes.reserve(count);
                for _ in 0..count {
                    metadata
                        .bsp_nodes
                        .push(MobnEntry::read(reader).map_err(|err| {
                            WmoError::InvalidFormat(format!("MOBN entry: {err}"))
                        })?);
                }
            }
            "MOBR" => {
                let count = chunk_header.size as usize / 2;
                metadata.bsp_face_indices.reserve(count);
                for _ in 0..count {
                    metadata
                        .bsp_face_indices
                        .push(BinReaderExt::read_le(reader).map_err(|err| {
                            WmoError::InvalidFormat(format!("MOBR entry: {err}"))
                        })?);
                }
            }
            "MOVT" => {
                let count = chunk_header.size as usize / 12;
                metadata.vertex_positions.reserve(count);
                for _ in 0..count {
                    metadata
                        .vertex_positions
                        .push(MovtEntry::read(reader).map_err(|err| {
                            WmoError::InvalidFormat(format!("MOVT entry: {err}"))
                        })?);
                }
            }
            "MOVI" => {
                let count = chunk_header.size as usize / 2;
                metadata.vertex_indices.reserve(count);
                for _ in 0..count {
                    metadata
                        .vertex_indices
                        .push(BinReaderExt::read_le(reader).map_err(|err| {
                            WmoError::InvalidFormat(format!("MOVI entry: {err}"))
                        })?);
                }
            }
            _ => {}
        }
        reader.seek(SeekFrom::Start(chunk_end))?;
    }
    Ok(metadata)
}

/// Parse a WMO group file using discovered chunks
pub fn parse_group_file<R: Read + Seek>(
    reader: &mut R,
    discovery: ChunkDiscovery,
) -> std::result::Result<WmoGroup, Box<dyn std::error::Error>> {
    let mut group = WmoGroup {
        version: 0,
        group_index: 0,
        group_name_index: 0,
        descriptive_name_index: 0,
        flags: 0,
        bounding_box: Vec::new(),
        portal_start: 0,
        portal_count: 0,
        trans_batch_count: 0,
        int_batch_count: 0,
        ext_batch_count: 0,
        batch_type_d: 0,
        fog_ids: Vec::new(),
        group_liquid: 0,
        area_table_id: 0,
        flags2: 0,
        parent_split_group: 0,
        next_split_child: 0,
        n_triangles: 0,
        n_vertices: 0,
        material_info: Vec::new(),
        pinned_triangle_materials: Vec::new(),
        pinned_triangle_material_source: None,
        mopy_expansion_marker: false,
        vertex_indices: Vec::new(),
        vertex_positions: Vec::new(),
        vertex_normals: Vec::new(),
        texture_coords: Vec::new(),
        texture_coord_streams: Vec::new(),
        render_batches: Vec::new(),
        vertex_colors: Vec::new(),
        secondary_vertex_colors: Vec::new(),
        moc2_colors: Vec::new(),
        mocv_streams: Vec::new(),
        moc2_chunks: Vec::new(),
        light_refs: Vec::new(),
        doodad_refs: Vec::new(),
        bsp_nodes: Vec::new(),
        bsp_face_indices: Vec::new(),
        liquid_header: None,
        liquid_data: None,
        query_face_start: None,
        extended_materials: Vec::new(),
        extended_vertex_indices: Vec::new(),
        query_faces: Vec::new(),
        triangle_strip_indices: Vec::new(),
        additional_render_batches: Vec::new(),
        mota_first_indices: Vec::new(),
        tangent_arrays: Vec::new(),
        mota_chunk_count: 0,
        mota_first_payload: None,
        shadow_batches: Vec::new(),
        mnlr_refs: Vec::new(),
        mfbr_refs: Vec::new(),
        mfvr_refs: Vec::new(),
        mavr_refs: Vec::new(),
        mbvr_refs: Vec::new(),
        mpvr_refs: Vec::new(),
        mlsp_records: Vec::new(),
        mlso_records: Vec::new(),
        mlss_records: Vec::new(),
        mlsk_records: Vec::new(),
        molp_records: Vec::new(),
        mols_records: Vec::new(),
        mop2_records: Vec::new(),
        mopb_batches: Vec::new(),
        mopl_records: Vec::new(),
        mos2_records: Vec::new(),
        mdal_value: None,
        bvh: None,
        query_face_second_word: None,
        present_chunks: discovery
            .chunks
            .iter()
            .map(|chunk| chunk.id.as_str().to_string())
            .collect(),
        raw_extra_chunks: Vec::new(),
        mota_trailing_bytes: Vec::new(),
    };

    // Process chunks in order
    for chunk_info in &discovery.chunks {
        // Seek to chunk data (skip header)
        reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;

        match chunk_info.id.as_str() {
            "MVER" => {
                // Read version
                group.version = BinReaderExt::read_le(&mut *reader)?;
            }
            "MOGP" => {
                // Read group header
                let header = MogpHeader::read(reader)?;

                // Populate all header fields into the group structure
                group.group_index = 0; // Will be set from filename or external context
                group.group_name_index = header.group_name;
                group.descriptive_name_index = header.descriptive_group_name;
                group.flags = header.flags;
                group.bounding_box = header.bounding_box;
                group.portal_start = header.portal_start;
                group.portal_count = header.portal_count;
                group.trans_batch_count = header.trans_batch_count;
                group.int_batch_count = header.int_batch_count;
                group.ext_batch_count = header.ext_batch_count;
                group.batch_type_d = header.padding_or_batch_type_d;
                group.fog_ids = header.fog_ids;
                group.group_liquid = header.group_liquid;
                group.area_table_id = header.unique_id;
                group.flags2 = header.flags2;
                group.parent_split_group = header.parent_or_first_child_split_group_index;
                group.next_split_child = header.next_split_child_group_index;

                // MOGP contains sub-chunks - we need to parse them
                // The remaining chunk data contains nested chunks
                // MogpHeader is 68 bytes when serialized (not std::mem::size_of due to Vec fields)
                let data_size = chunk_info.size - 68;
                let mut data_reader = std::io::Cursor::new(read_chunk_data(reader, data_size)?);

                // Parse nested chunks within MOGP
                parse_nested_chunks(&mut data_reader, &mut group)?;
            }
            "MOPY" => {
                // Read material info and expand the pinned shared table.
                let count = chunk_info.size / 2; // Each entry is 2 bytes
                let mut entries = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entries.push(MopyEntry::read(reader)?);
                }
                apply_pinned_mopy(&entries, &mut group);
                group.material_info.extend(entries);
            }
            "MOVI" => {
                // Read vertex indices
                let count = chunk_info.size / 2; // Each index is 2 bytes
                for _ in 0..count {
                    group
                        .vertex_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOVT" => {
                // Read vertex positions
                let count = chunk_info.size / 12; // Each position is 3 floats (12 bytes)
                for _ in 0..count {
                    group.vertex_positions.push(MovtEntry::read(reader)?);
                }
            }
            "MONR" => {
                // Read vertex normals
                let count = chunk_info.size / 12; // Each normal is 3 floats (12 bytes)
                for _ in 0..count {
                    group.vertex_normals.push(MonrEntry::read(reader)?);
                }
            }
            "MOTV" => {
                // Read each texture-coordinate stream separately.
                let count = chunk_info.size / 8; // Each coord is 2 floats (8 bytes)
                let mut stream = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    stream.push(MotvEntry::read(reader)?);
                }
                if group.texture_coords.is_empty() {
                    group.texture_coords = stream.clone();
                }
                group.texture_coord_streams.push(stream);
            }
            "MOBA" => {
                // Read render batches
                let count = chunk_info.size / 24; // Each batch is 24 bytes
                for _ in 0..count {
                    group.render_batches.push(MobaEntry::read(reader)?);
                }
            }
            "MOCV" => {
                let colors = read_vertex_color_stream(reader, chunk_info.size)?;
                if group.vertex_colors.is_empty() && (group.flags & 0x04) != 0 {
                    group.vertex_colors = colors;
                } else {
                    group.secondary_vertex_colors = colors;
                }
            }
            "MOC2" => {
                group.moc2_colors = read_vertex_color_stream(reader, chunk_info.size)?;
            }
            "MOLR" => {
                // Read light references
                let count = chunk_info.size / 2; // Each ref is 2 bytes
                for _ in 0..count {
                    group.light_refs.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MODR" => {
                // Read doodad references
                let count = chunk_info.size / 2; // Each ref is 2 bytes
                for _ in 0..count {
                    group.doodad_refs.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOBN" => {
                // Read BSP tree nodes
                let count = chunk_info.size / 16; // Each node is 16 bytes
                for _ in 0..count {
                    group.bsp_nodes.push(MobnEntry::read(reader)?);
                }
            }
            "MOBR" => {
                // Read BSP face indices
                let count = chunk_info.size / 2; // Each index is 2 bytes
                for _ in 0..count {
                    group
                        .bsp_face_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MLIQ" => {
                let data = read_chunk_data(reader, chunk_info.size)?;
                if data.len() >= 30 {
                    group.liquid_header = MliqHeader::parse_bytes(&data);
                }
                group.liquid_data = Some(data);
            }
            "MOGX" => {
                // Read query face start (Dragonflight+)
                if chunk_info.size >= 4 {
                    group.query_face_start = Some(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MPY2" => {
                // Read extended material info (Dragonflight+) and replace
                // the pinned shared triangle-material table.
                let count = chunk_info.size / 4; // Each entry is 4 bytes (2 u16s)
                let mut entries = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entries.push(Mpy2Entry::read(reader)?);
                }
                apply_pinned_mpy2(&entries, &mut group);
                group.extended_materials.extend(entries);
            }
            "MOVX" => {
                // Read extended vertex indices (Shadowlands+)
                let count = chunk_info.size / 4; // Each index is 4 bytes (u32)
                for _ in 0..count {
                    group
                        .extended_vertex_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOQG" => {
                // Read query faces (Dragonflight+)
                let count = chunk_info.size / 4; // Each face is 4 bytes (u32)
                for _ in 0..count {
                    group.query_faces.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MORI" => {
                // Read triangle strip indices
                let count = chunk_info.size / 2; // Each index is 2 bytes (u16)
                for _ in 0..count {
                    group
                        .triangle_strip_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MORB" => {
                // Read additional render batches
                let count = chunk_info.size / 10; // Each batch is 10 bytes
                for _ in 0..count {
                    group
                        .additional_render_batches
                        .push(MorbEntry::read(reader)?);
                }
            }
            "MOTA" => {
                let data = read_chunk_data(reader, chunk_info.size)?;
                if group.mota_first_payload.is_none() {
                    group.mota_first_payload = Some(data.clone());
                }
                parse_mota_payload(&data, group.render_batches.len(), &mut group);
            }
            "MOBS" => {
                // Read shadow batches
                let count = chunk_info.size / 24;
                for _ in 0..count {
                    group.shadow_batches.push(MobsEntry::read(reader)?);
                }
            }
            _ => {
                // Skip unknown/unimplemented chunks
            }
        }
    }

    // Calculate triangle and vertex counts from actual data
    group.n_triangles = (group.vertex_indices.len() / 3) as u32;
    group.n_vertices = group.vertex_positions.len() as u32;

    Ok(group)
}

/// Decoded WMO group collision geometry in group-local space.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoCollisionMesh {
    /// Collision vertices as `[x, y, z]` triples.
    pub vertices: Vec<[f32; 3]>,
    /// Triangle vertex indices, three per triangle.
    pub triangles: Vec<[u32; 3]>,
    /// Source `MOPY`/shared-table triangle index for each collision triangle.
    pub triangle_indices: Vec<usize>,
    /// High-16-bit shared-table material id for each collision triangle.
    pub material_ids: Vec<u16>,
}

fn collision_triangle_records(
    material_flags: &[u16],
    material_ids: &[u16],
    vertex_indices: &[u16],
    vertex_count: usize,
) -> Vec<(usize, [u32; 3], u16)> {
    let triangles_in_group = vertex_indices.len() / 3;
    let mut triangles = Vec::new();
    for triangle_index in 0..triangles_in_group {
        let Some(&flags) = material_flags.get(triangle_index) else {
            break;
        };
        let is_render = (flags & 0x20) != 0 && (flags & 0x04) == 0;
        let is_collision = (flags & 0x08) != 0 || is_render;
        if !is_collision {
            continue;
        }
        let base = triangle_index * 3;
        let Some(&a) = vertex_indices.get(base) else {
            break;
        };
        let Some(&b) = vertex_indices.get(base + 1) else {
            break;
        };
        let Some(&c) = vertex_indices.get(base + 2) else {
            break;
        };
        if usize::from(a) >= vertex_count
            || usize::from(b) >= vertex_count
            || usize::from(c) >= vertex_count
        {
            continue;
        }
        let material_id = material_ids.get(triangle_index).copied().unwrap_or(0xffff);
        triangles.push((
            triangle_index,
            [u32::from(a), u32::from(b), u32::from(c)],
            material_id,
        ));
    }
    triangles
}

#[cfg(test)]
fn collision_triangle_indices(
    material_flags: &[u16],
    vertex_indices: &[u16],
    vertex_count: usize,
) -> Vec<[u32; 3]> {
    let material_ids = vec![0xffffu16; material_flags.len()];
    collision_triangle_records(material_flags, &material_ids, vertex_indices, vertex_count)
        .into_iter()
        .map(|(_, triangle, _)| triangle)
        .collect()
}

impl WmoGroup {
    /// Group flag `0x04`: MOCV vertex colors are present.
    #[must_use]
    pub fn has_vertex_colors(&self) -> bool {
        self.flags & 0x04 != 0
    }

    /// Compute the pinned primary-MOCV split count (`0x141b37700`).
    ///
    /// Normal groups store `MOGP.trans_batch_count` at `+0x19c`; groups
    /// with flag `0x400` use all vertices, and otherwise the maximum
    /// `MOBA.max_index + 1` over the first `trans_batch_count` batches is
    /// used. A batch with flag `0x04` extends `max_index` with the high
    /// byte at `MOBA + 0x01` (`bounding_box_min[0]` high byte).
    #[must_use]
    pub fn mocv_split_count(&self) -> usize {
        if self.flags & 0x400 != 0 {
            return self.vertex_positions.len();
        }
        let batch_count = usize::from(self.trans_batch_count);
        if batch_count == 0 {
            return 0;
        }
        let mut max_index = 0usize;
        for batch in self.render_batches.iter().take(batch_count) {
            let mut value = u32::from(batch.max_index);
            if batch.flags & 0x04 != 0 {
                let high = u32::from((batch.bounding_box_min[0] as u16) >> 8);
                value |= high << 16;
            }
            max_index = max_index.max(value as usize);
        }
        max_index + 1
    }

    /// Pinned `MDAL` replacement ambient color (`+0x1b0`).
    ///
    /// The client initializes `+0x1b0` to `0xffffffff` and treats that
    /// value as absent; otherwise `0x141bbe95e` extracts red
    /// `(value >> 16) & 0xff`, green `(value >> 8) & 0xff`, and blue
    /// `value & 0xff` from the first `MDAL` dword.
    #[must_use]
    pub fn mdal_replacement_rgb(&self) -> Option<[u8; 3]> {
        let value = self.mdal_value?;
        if value == u32::MAX {
            return None;
        }
        Some([
            ((value >> 16) & 0xFF) as u8,
            ((value >> 8) & 0xFF) as u8,
            (value & 0xFF) as u8,
        ])
    }

    /// Number of MOTV streams consumed by pinned render preparation
    /// (`0x141b35a30` loops over at most four pointers at `+0x2c0`).
    #[must_use]
    pub fn pinned_texture_coord_stream_count(&self) -> usize {
        self.texture_coord_streams.len().min(4)
    }

    /// Return one UV stream in encounter order.
    #[must_use]
    pub fn texture_coord_stream(&self, index: usize) -> Option<&[MotvEntry]> {
        self.texture_coord_streams.get(index).map(Vec::as_slice)
    }

    /// Number of entries in the current pinned shared triangle-material
    /// table (`+0x330`).
    #[must_use]
    pub fn pinned_triangle_material_count(&self) -> usize {
        self.pinned_triangle_materials.len()
    }

    /// Return one entry from the current pinned shared triangle-material
    /// table.
    #[must_use]
    pub fn pinned_triangle_material(&self, index: usize) -> Option<WmoTriangleMaterial> {
        self.pinned_triangle_materials.get(index).copied()
    }

    /// Whether the pinned render prep selects the `MOVX` 32-bit index stream
    /// (`+0x2a8` non-null) instead of `MOVI` (`+0x2a0`).
    #[must_use]
    pub fn pinned_index_stream_is_extended(&self) -> bool {
        self.present_chunks.iter().any(|chunk| chunk == "MOVX")
            || !self.extended_vertex_indices.is_empty()
    }

    /// Return the render index stream selected by pinned prep (`MOVX` when
    /// present, otherwise widened `MOVI` `u16` indices).
    #[must_use]
    pub fn pinned_render_indices(&self) -> Vec<u32> {
        if self.pinned_index_stream_is_extended() {
            self.extended_vertex_indices.clone()
        } else {
            self.vertex_indices
                .iter()
                .map(|&index| u32::from(index))
                .collect()
        }
    }

    /// Decode up to the pinned consumer limit of 32 `MOPL` cutting planes
    /// (`+0x308` pointer, `+0x350` count clamped to `0x20`).
    #[must_use]
    pub fn pinned_mopl_planes(&self) -> Vec<crate::chunks::WmoCutPlane> {
        self.mopl_records
            .iter()
            .take(32)
            .map(crate::chunks::WmoCutPlane::from_record)
            .collect()
    }

    /// Compute the pinned `MOPL` terrain hole mask (`0x143a4ee70`) for one
    /// 145-vertex MCNK chunk in the group's placement space.
    #[must_use]
    pub fn pinned_mopl_terrain_hole_mask(
        &self,
        terrain_vertices: &[[f32; 3]; crate::chunks::MOPL_TERRAIN_VERTEX_COUNT],
        transform: &[[f32; 4]; 4],
    ) -> u64 {
        let planes = self.pinned_mopl_planes();
        crate::chunks::pinned_mopl_terrain_hole_mask(&planes, terrain_vertices, transform)
    }

    /// Whether a `MOTA` chunk was present in the source group.
    #[must_use]
    pub fn has_pinned_mota(&self) -> bool {
        self.present_chunks.iter().any(|chunk| chunk == "MOTA")
            || !self.mota_first_indices.is_empty()
            || !self.tangent_arrays.is_empty()
            || !self.mota_trailing_bytes.is_empty()
    }

    /// Resolve the pinned `MOTA` first-index range for a `MOBA` batch.
    ///
    /// `first_index == 0xffff` marks no tangent assignment. The pinned
    /// client treats the value as the starting offset into the 16-byte
    /// `C4Vector` tangent array for `batch.count` indices.
    #[must_use]
    pub fn pinned_mota_batch_span(&self, batch_index: usize) -> Option<(usize, usize)> {
        let first = *self.mota_first_indices.get(batch_index)?;
        if first == 0xFFFF {
            return None;
        }
        let batch = self.render_batches.get(batch_index)?;
        let start = usize::from(first);
        let end = start.checked_add(usize::from(batch.count))?;
        if end > self.tangent_arrays.len() {
            return None;
        }
        Some((start, end))
    }

    /// Resolve the pinned `MOTA` tangent slice for a `MOBA` batch.
    #[must_use]
    pub fn pinned_mota_batch_tangents(&self, batch_index: usize) -> Option<&[MotaEntry]> {
        let (start, end) = self.pinned_mota_batch_span(batch_index)?;
        self.tangent_arrays.get(start..end)
    }

    /// Resolve `MOTA` tangents for an arbitrary index range in the group
    /// `MOVI` stream by overlaying the source `MOBA` batch spans.
    ///
    /// This lets `MOPB`/`MOBS` batches (including merged synthesized
    /// batches) reuse the original per-`MOBA` tangent slots when their
    /// index range is fully covered by tangent-bearing `MOBA` batches.
    #[must_use]
    pub fn pinned_mota_range_tangents(
        &self,
        start_index: u32,
        count: u16,
    ) -> Option<Vec<MotaEntry>> {
        if count == 0 {
            return Some(Vec::new());
        }
        let query_start = start_index;
        let query_end = query_start.checked_add(u32::from(count))?;
        let mut segments = Vec::new();
        for (batch_index, batch) in self.render_batches.iter().enumerate() {
            if batch.count == 0 {
                continue;
            }
            let batch_start = batch.start_index;
            let batch_end = batch_start.checked_add(u32::from(batch.count))?;
            let overlap_start = query_start.max(batch_start);
            let overlap_end = query_end.min(batch_end);
            if overlap_start < overlap_end {
                segments.push((overlap_start, overlap_end, batch_index));
            }
        }
        if segments.is_empty() {
            return None;
        }
        segments.sort_by_key(|(start, _, _)| *start);
        let mut output = Vec::with_capacity(usize::from(count));
        let mut cursor = query_start;
        for (overlap_start, overlap_end, batch_index) in segments {
            if overlap_start != cursor {
                return None;
            }
            let batch = self.render_batches.get(batch_index)?;
            let tangents = self.pinned_mota_batch_tangents(batch_index)?;
            let local_start = usize::try_from(overlap_start - batch.start_index).ok()?;
            let local_end = usize::try_from(overlap_end - batch.start_index).ok()?;
            let slice = tangents.get(local_start..local_end)?;
            output.extend_from_slice(slice);
            cursor = overlap_end;
        }
        if cursor != query_end || output.len() != usize::from(count) {
            return None;
        }
        Some(output)
    }

    /// Whether a secondary MOCV color stream is present (`+0x2e8`).
    #[must_use]
    pub fn has_secondary_vertex_colors(&self) -> bool {
        !self.secondary_vertex_colors.is_empty()
    }

    /// Whether the third `MOC2` color stream is present (`+0x2f0`).
    #[must_use]
    pub fn has_moc2_colors(&self) -> bool {
        !self.moc2_colors.is_empty()
    }

    /// Effective `MOPB` batches using the pinned group preparation rule
    /// (`0x141b36550`).
    ///
    /// An explicit `MOPB` chunk is used verbatim. When it is absent, the
    /// client merges adjacent `MOBA` batches that share material state:
    /// source materials with shader `10`, `14`, `16` or blend mode `> 1`
    /// are omitted and flush the current merged batch; blend mode `1`
    /// forces a unique key per batch; otherwise flag byte `0x04` and blend
    /// mode form the merge key. Merged batches use flags `0x06`, store the
    /// `u16` material index at `+0x0a`, preserve the first start index,
    /// sum index counts while below `0x10000`, and union the extended
    /// min/max vertex indices.
    #[must_use]
    pub fn pinned_mopb_batches(&self, root: &crate::root_parser::WmoRoot) -> Vec<MobaEntry> {
        if !self.mopb_batches.is_empty() {
            return self.mopb_batches.clone();
        }
        let mut output = Vec::new();
        let mut current: Option<MobaEntry> = None;
        let mut current_key: Option<u32> = None;
        for (batch_index, batch) in self.render_batches.iter().enumerate() {
            let material_index = batch.pinned_material_id() as usize;
            let Some(material) = root.materials.get(material_index) else {
                if let Some(existing) = current.take()
                    && existing.count != 0
                {
                    output.push(existing);
                }
                current_key = None;
                continue;
            };
            let shader = material.shader;
            let blend = material.blend_mode;
            if shader == 10 || shader == 14 || shader == 16 || blend > 1 {
                if let Some(existing) = current.take()
                    && existing.count != 0
                {
                    output.push(existing);
                }
                current_key = None;
                continue;
            }
            let mut key = ((material.flags & 0x04) << 8) | (blend & 0xFF);
            if blend == 1 {
                key |= u32::try_from(batch_index).unwrap_or(u32::MAX) << 16;
            }
            if let Some(existing) = current.as_mut()
                && current_key == Some(key)
            {
                let merged_count = u32::from(existing.count) + u32::from(batch.count);
                if merged_count < 0x10000 {
                    existing.count = merged_count as u16;
                    let min_index = existing.pinned_min_index().min(batch.pinned_min_index());
                    let max_index = existing.pinned_max_index().max(batch.pinned_max_index());
                    existing.min_index = (min_index & 0xFFFF) as u16;
                    existing.max_index = (max_index & 0xFFFF) as u16;
                    let packed = ((min_index >> 16) & 0xFF) as u16
                        | (((max_index >> 16) & 0xFF) as u16) << 8;
                    existing.bounding_box_min[0] = packed as i16;
                    continue;
                }
            }
            if let Some(existing) = current.take()
                && existing.count != 0
            {
                output.push(existing);
            }
            let min_index = batch.pinned_min_index();
            let max_index = batch.pinned_max_index();
            let packed =
                ((min_index >> 16) & 0xFF) as u16 | (((max_index >> 16) & 0xFF) as u16) << 8;
            current = Some(MobaEntry {
                bounding_box_min: [packed as i16, 0, 0],
                bounding_box_max: [0, 0, material_index as u16 as i16],
                start_index: batch.start_index,
                count: batch.count,
                min_index: (min_index & 0xFFFF) as u16,
                max_index: (max_index & 0xFFFF) as u16,
                flags: 0x06,
                material_id: 0,
            });
            current_key = Some(key);
        }
        if let Some(existing) = current.take()
            && existing.count != 0
        {
            output.push(existing);
        }
        output
    }

    /// Whether the pinned `MOBS` synthesis (`0x141b35ec0`) runs for this
    /// group.
    ///
    /// `root_flags` is the client root state byte at `+0x430`: synthesis
    /// is enabled when (`root_flags & 8 == 0` or group flag `0x400 == 0`)
    /// and group `flags2 & 0x20 == 0`.
    #[must_use]
    pub fn pinned_mobs_synthesis_enabled(&self, root_flags: u8) -> bool {
        ((root_flags & 0x08) == 0 || (self.flags & 0x0400) == 0) && (self.flags2 & 0x20) == 0
    }

    /// Effective `MOBS` shadow batches using the pinned group preparation
    /// rule (`0x141b35ec0`).
    ///
    /// When synthesis is disabled, explicit `MOBS` batches are preserved.
    /// When enabled, `MOBA` batches are merged with the pinned key and
    /// omitted at the first material with flag `0x100` or blend mode `> 1`
    /// (stopping the loop), producing synthetic flags `0x86` for blend
    /// mode `0` and `0x06` for blend mode `1`, with the `u16` material at
    /// `+0x0a` and extended min/max high bytes.
    #[must_use]
    pub fn pinned_mobs_batches(
        &self,
        root: &crate::root_parser::WmoRoot,
        root_flags: u8,
    ) -> Vec<MobaEntry> {
        if !self.pinned_mobs_synthesis_enabled(root_flags) {
            return self.shadow_batches.iter().map(mobs_to_moba).collect();
        }
        let mut output = Vec::new();
        let mut current: Option<MobaEntry> = None;
        let mut current_key: Option<u32> = None;
        for (batch_index, batch) in self.render_batches.iter().enumerate() {
            let material_index = batch.pinned_material_id() as usize;
            let Some(material) = root.materials.get(material_index) else {
                break;
            };
            let blend = material.blend_mode;
            if (material.flags & 0x0100) != 0 || blend > 1 {
                break;
            }
            let mut key = ((material.flags & 0x04) << 8) | (blend & 0xFF);
            if blend == 1 {
                key |= u32::try_from(batch_index).unwrap_or(u32::MAX) << 16;
            }
            if let Some(existing) = current.as_mut()
                && current_key == Some(key)
            {
                let merged_count = u32::from(existing.count) + u32::from(batch.count);
                if merged_count <= 0xFFFF {
                    existing.count = merged_count as u16;
                    let min_index = existing.pinned_min_index().min(batch.pinned_min_index());
                    let max_index = existing.pinned_max_index().max(batch.pinned_max_index());
                    existing.min_index = (min_index & 0xFFFF) as u16;
                    existing.max_index = (max_index & 0xFFFF) as u16;
                    let packed = ((min_index >> 16) & 0xFF) as u16
                        | (((max_index >> 16) & 0xFF) as u16) << 8;
                    existing.bounding_box_min[0] = packed as i16;
                    continue;
                }
            }
            if let Some(existing) = current.take()
                && existing.count != 0
            {
                output.push(existing);
            }
            let min_index = batch.pinned_min_index();
            let max_index = batch.pinned_max_index();
            let packed =
                ((min_index >> 16) & 0xFF) as u16 | (((max_index >> 16) & 0xFF) as u16) << 8;
            current = Some(MobaEntry {
                bounding_box_min: [packed as i16, 0, 0],
                bounding_box_max: [0, 0, material_index as u16 as i16],
                start_index: batch.start_index,
                count: batch.count,
                min_index: (min_index & 0xFFFF) as u16,
                max_index: (max_index & 0xFFFF) as u16,
                flags: if blend == 1 { 0x06 } else { 0x86 },
                material_id: 0,
            });
            current_key = Some(key);
        }
        if let Some(existing) = current.take()
            && existing.count != 0
        {
            output.push(existing);
        }
        output
    }

    /// Pack parsed group chunks into the contiguous layout produced by
    /// `0x141bd1bb0`.
    ///
    /// Copies non-empty spans in the pinned order: `MOLP`, `MOP2`, `MOLS`,
    /// `MOS2`, `MNLR`, `MLSP`, `MLSK`, `MLSS`, `MLSO`, `MOLR`, `MBVR`,
    /// `MAVR`, `MPVR`, `MFVR`, `MFBR`, `MOPL`, `MOBA`, `MOBS`, `MOPB`.
    /// `MBVH` is stored outside this packed block in the pinned group state.
    #[must_use]
    pub fn pinned_packed_data(&self) -> PinnedGroupPackedData {
        let mut packed = PinnedGroupPackedData::default();
        let mut push = |id: &'static str, bytes: &[u8]| {
            if bytes.is_empty() {
                return;
            }
            let offset = packed.bytes.len();
            packed.bytes.extend_from_slice(bytes);
            packed.spans.push(PinnedPackedSpan {
                id,
                offset,
                length: bytes.len(),
            });
        };
        let fixed = |records: &[Vec<u8>]| -> Vec<u8> {
            let mut out = Vec::new();
            for record in records {
                out.extend_from_slice(record);
            }
            out
        };
        let u16_bytes = |values: &[u16]| -> Vec<u8> {
            let mut out = Vec::with_capacity(values.len() * 2);
            for value in values {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out
        };
        push(
            "MOLP",
            &fixed(
                &self
                    .molp_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MOP2",
            &fixed(
                &self
                    .mop2_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MOLS",
            &fixed(
                &self
                    .mols_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MOS2",
            &fixed(
                &self
                    .mos2_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push("MNLR", &u16_bytes(&self.mnlr_refs));
        push(
            "MLSP",
            &fixed(
                &self
                    .mlsp_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MLSK",
            &fixed(
                &self
                    .mlsk_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MLSS",
            &fixed(
                &self
                    .mlss_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push(
            "MLSO",
            &fixed(
                &self
                    .mlso_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push("MOLR", &u16_bytes(&self.light_refs));
        push("MBVR", &u16_bytes(&self.mbvr_refs));
        push("MAVR", &u16_bytes(&self.mavr_refs));
        push("MPVR", &u16_bytes(&self.mpvr_refs));
        push("MFVR", &u16_bytes(&self.mfvr_refs));
        push("MFBR", &u16_bytes(&self.mfbr_refs));
        push(
            "MOPL",
            &fixed(
                &self
                    .mopl_records
                    .iter()
                    .map(|r| r.to_vec())
                    .collect::<Vec<_>>(),
            ),
        );
        push("MOBA", &encode_moba_batches(&self.render_batches));
        push(
            "MOBS",
            &encode_moba_batches(
                &self
                    .shadow_batches
                    .iter()
                    .map(mobs_to_moba)
                    .collect::<Vec<_>>(),
            ),
        );
        push("MOPB", &encode_moba_batches(&self.mopb_batches));
        packed
    }

    /// Resolve `MNLR` references through the root `MNLD` table using the
    /// pinned preload cache key (`0x141b35130`): each `MNLR` `u16` indexes
    /// `MNLD`; records with image FileDataID `!= 0` at `+0x64` load once
    /// and increment the per-index reference count. Out-of-range or
    /// zero-FileDataID references are skipped.
    #[must_use]
    pub fn pinned_mnlr_preloads(
        &self,
        root: &crate::root_parser::WmoRoot,
    ) -> Vec<PinnedMnlrPreload> {
        let mut result: Vec<PinnedMnlrPreload> = Vec::new();
        for &index in &self.mnlr_refs {
            let Some(record) = root.node_layers.get(usize::from(index)) else {
                continue;
            };
            let file_data_id = record.image_file_data_id();
            if file_data_id == 0 {
                continue;
            }
            if let Some(entry) = result.iter_mut().find(|entry| entry.index == index) {
                entry.reference_count += 1;
            } else {
                result.push(PinnedMnlrPreload {
                    index,
                    file_data_id,
                    reference_count: 1,
                });
            }
        }
        result
    }

    /// Group flag `0x08`: exterior group.
    #[must_use]
    pub fn is_exterior(&self) -> bool {
        self.flags & 0x08 != 0
    }

    /// Group flag `0x40`: group uses exterior lighting.
    #[must_use]
    pub fn uses_exterior_lighting(&self) -> bool {
        self.flags & 0x40 != 0
    }

    /// Group flag `0x2000`: indoor group.
    #[must_use]
    pub fn is_indoor(&self) -> bool {
        self.flags & 0x2000 != 0
    }

    /// Group flag `0x1000`: group has liquid data.
    #[must_use]
    pub fn has_liquid(&self) -> bool {
        self.flags & 0x1000 != 0
    }

    /// Return collision triangles filtered with the WMO MOPY rules.
    ///
    /// Matches the TrinityCore vmap extractor: a triangle participates in
    /// collision when its MOPY flags mark collision (`0x08`) or render
    /// (`0x20`) without detail (`0x04`). Groups flagged unreachable (`0x80`)
    /// or antiportal (`0x0400_0000`) are skipped.
    #[must_use]
    pub fn collision_mesh(&self) -> Option<WmoCollisionMesh> {
        if self.flags & 0x80 != 0 || self.flags & 0x0400_0000 != 0 {
            return None;
        }
        if self.vertex_positions.is_empty() || self.vertex_indices.len() < 3 {
            return None;
        }
        let (material_flags, material_ids) = if !self.pinned_triangle_materials.is_empty() {
            (
                self.pinned_triangle_materials
                    .iter()
                    .map(|material| material.flags)
                    .collect::<Vec<_>>(),
                self.pinned_triangle_materials
                    .iter()
                    .map(|material| material.material_id)
                    .collect::<Vec<_>>(),
            )
        } else {
            (
                self.material_info
                    .iter()
                    .map(|material| u16::from(material.flags))
                    .collect::<Vec<_>>(),
                self.material_info
                    .iter()
                    .map(|material| {
                        if material.material_id == 0xff {
                            0xffff
                        } else {
                            u16::from(material.material_id)
                        }
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let records = collision_triangle_records(
            &material_flags,
            &material_ids,
            &self.vertex_indices,
            self.vertex_positions.len(),
        );
        if records.is_empty() {
            return None;
        }
        let mut triangles = Vec::with_capacity(records.len());
        let mut triangle_indices = Vec::with_capacity(records.len());
        let mut collision_materials = Vec::with_capacity(records.len());
        for (triangle_index, triangle, material_id) in records {
            triangles.push(triangle);
            triangle_indices.push(triangle_index);
            collision_materials.push(material_id);
        }
        Some(WmoCollisionMesh {
            vertices: self
                .vertex_positions
                .iter()
                .map(|position| [position.x, position.y, position.z])
                .collect(),
            triangles,
            triangle_indices,
            material_ids: collision_materials,
        })
    }

    /// Pinned collision mesh using the shared `MOPY`/`MPY2` table, the
    /// caller-derived filter mask (`0x141b3ccb0`) plus group `flags2` bit
    /// `0x04`, and the material-shader `0x10` exclusion at
    /// `0x141bd07b1`.
    #[must_use]
    pub fn collision_mesh_with_root(
        &self,
        root: &crate::root_parser::WmoRoot,
        caller_flags: u64,
    ) -> Option<WmoCollisionMesh> {
        if self.flags & 0x80 != 0 || self.flags & 0x0400_0000 != 0 {
            return None;
        }
        if self.vertex_positions.is_empty() || self.vertex_indices.len() < 3 {
            return None;
        }
        let (material_flags, material_ids) = if !self.pinned_triangle_materials.is_empty() {
            (
                self.pinned_triangle_materials
                    .iter()
                    .map(|material| material.flags)
                    .collect::<Vec<_>>(),
                self.pinned_triangle_materials
                    .iter()
                    .map(|material| material.material_id)
                    .collect::<Vec<_>>(),
            )
        } else {
            (
                self.material_info
                    .iter()
                    .map(|material| u16::from(material.flags))
                    .collect::<Vec<_>>(),
                self.material_info
                    .iter()
                    .map(|material| {
                        if material.material_id == 0xff {
                            0xffff
                        } else {
                            u16::from(material.material_id)
                        }
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let mut filter_mask = pinned_collision_filter_mask(caller_flags) & 0xffff;
        if self.flags2 & 0x04 != 0 {
            filter_mask |= 0x04;
        }
        let triangles_in_group = self.vertex_indices.len() / 3;
        let mut records = Vec::new();
        for triangle_index in 0..triangles_in_group {
            let Some(&flags) = material_flags.get(triangle_index) else {
                break;
            };
            if ((flags & filter_mask as u16) & 0xff7f) != 0 {
                continue;
            }
            let material_id = material_ids.get(triangle_index).copied().unwrap_or(0xffff);
            if material_id != 0xffff
                && root
                    .materials
                    .get(usize::from(material_id))
                    .is_some_and(|material| material.shader == 0x10)
            {
                continue;
            }
            let base = triangle_index * 3;
            let Some(&a) = self.vertex_indices.get(base) else {
                break;
            };
            let Some(&b) = self.vertex_indices.get(base + 1) else {
                break;
            };
            let Some(&c) = self.vertex_indices.get(base + 2) else {
                break;
            };
            let vertex_count = self.vertex_positions.len();
            if usize::from(a) >= vertex_count
                || usize::from(b) >= vertex_count
                || usize::from(c) >= vertex_count
            {
                continue;
            }
            records.push((
                triangle_index,
                [u32::from(a), u32::from(b), u32::from(c)],
                material_id,
            ));
        }
        if records.is_empty() {
            return None;
        }
        let mut triangles = Vec::with_capacity(records.len());
        let mut triangle_indices = Vec::with_capacity(records.len());
        let mut material_ids = Vec::with_capacity(records.len());
        for (triangle_index, triangle, material_id) in records {
            triangles.push(triangle);
            triangle_indices.push(triangle_index);
            material_ids.push(material_id);
        }
        Some(WmoCollisionMesh {
            vertices: self
                .vertex_positions
                .iter()
                .map(|position| [position.x, position.y, position.z])
                .collect(),
            triangles,
            triangle_indices,
            material_ids,
        })
    }
}

/// Legacy parser for compatibility
pub struct WmoGroupParser;

impl Default for WmoGroupParser {
    fn default() -> Self {
        Self
    }
}

impl WmoGroupParser {
    /// Create a new WMO group parser
    pub fn new() -> Self {
        Self
    }

    /// Parse a WMO group file (legacy interface)
    pub fn parse_group<R: Read + Seek>(
        &self,
        _reader: &mut R,
        _group_index: u32,
    ) -> Result<LegacyWmoGroup> {
        // This is a stub for now - the real implementation will use binrw
        Err(WmoError::InvalidFormat(
            "Legacy parser not yet migrated".into(),
        ))
    }
}

/// Read chunk data as bytes
fn read_chunk_data<R: Read>(
    reader: &mut R,
    size: u32,
) -> std::result::Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut data = vec![0u8; size as usize];
    reader.read_exact(&mut data)?;
    Ok(data)
}

fn canonical_chunk_id(id: crate::chunk_id::ChunkId) -> String {
    let [b0, b1, b2, b3] = id.bytes;
    String::from_utf8_lossy(&[b3, b2, b1, b0]).into_owned()
}

fn mobs_to_moba(batch: &MobsEntry) -> MobaEntry {
    MobaEntry {
        bounding_box_min: batch.bounding_box_min,
        bounding_box_max: batch.bounding_box_max,
        start_index: batch.start_index,
        count: batch.count,
        min_index: batch.min_index,
        max_index: batch.max_index,
        flags: batch.flags,
        material_id: batch.material_id,
    }
}

fn encode_moba_batches(batches: &[MobaEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(batches.len() * 24);
    for batch in batches {
        for value in batch.bounding_box_min {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in batch.bounding_box_max {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&batch.start_index.to_le_bytes());
        out.extend_from_slice(&batch.count.to_le_bytes());
        out.extend_from_slice(&batch.min_index.to_le_bytes());
        out.extend_from_slice(&batch.max_index.to_le_bytes());
        out.push(batch.flags);
        out.push(batch.material_id);
    }
    out
}

fn read_u16_list<R: Read>(
    reader: &mut R,
    byte_size: u32,
    target: &mut Vec<u16>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let count = byte_size as usize / 2;
    for _ in 0..count {
        let mut bytes = [0u8; 2];
        reader.read_exact(&mut bytes)?;
        target.push(u16::from_le_bytes(bytes));
    }
    Ok(())
}

fn read_fixed_records<R: Read, const N: usize>(
    reader: &mut R,
    byte_size: u32,
) -> std::result::Result<Vec<[u8; N]>, Box<dyn std::error::Error>> {
    let count = byte_size as usize / N;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        let mut record = [0u8; N];
        reader.read_exact(&mut record)?;
        records.push(record);
    }
    Ok(records)
}

/// Pinned collision query caller filter mask (`0x141b3ccb0`, rdx/r8 zero
/// path, followed by `bts bit 7` in the MapMem caller `0x141b78576`).
#[must_use]
pub fn pinned_collision_filter_mask(caller_flags: u64) -> u32 {
    let mut r9 = (((caller_flags << 3) & 0x40_0000) as u32) | 0x80016e;
    if (caller_flags as u8 & 0x80) != 0 {
        r9 &= 0xffff_ffdb;
        r9 |= 1 << 0x15;
        return r9 | 0x80;
    }
    let mut ecx = r9 & 0xffff_ffd7;
    if (caller_flags & 0x8000_0010) == 0 {
        ecx = r9;
    }
    let mut r8d = ecx & 0xffff_ffdb;
    if (caller_flags as u8 & 0x20) == 0 {
        r8d = ecx;
    }
    let mut ecx2 = r8d & 0xffff_fffd;
    if (caller_flags as u8 & 0x40) != 0 {
        ecx2 = r8d;
    }
    let mut r8d2 = ecx2 & 0xffff_ffbf;
    if (caller_flags & 0x4000) != 0 {
        r8d2 = ecx2;
    }
    if (caller_flags & 0x1000) != 0 {
        r8d2 |= 1 << 0x14;
        if (caller_flags & (1 << 0x1a)) != 0 {
            r8d2 = 0xff4fffdb;
        }
    }
    let mut ecx3 = r8d2 & !(1 << 0x17);
    if (caller_flags & 0x800) == 0 {
        ecx3 = r8d2;
    }
    ecx3 | 0x80
}

fn parse_mopy_entries(data: &[u8]) -> Vec<MopyEntry> {
    data.as_chunks::<2>()
        .0
        .iter()
        .map(|record| MopyEntry {
            flags: record[0],
            material_id: record[1],
        })
        .collect()
}

fn parse_mpy2_entries(data: &[u8]) -> Vec<Mpy2Entry> {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|record| Mpy2Entry {
            flags: u16::from_le_bytes([record[0], record[1]]),
            material_id: u16::from_le_bytes([record[2], record[3]]),
        })
        .collect()
}

fn apply_pinned_mopy(entries: &[MopyEntry], group: &mut WmoGroup) {
    group.pinned_triangle_materials = entries
        .iter()
        .map(|entry| WmoTriangleMaterial::from_mopy(entry.flags, entry.material_id))
        .collect();
    group.pinned_triangle_material_source = Some(WmoTriangleMaterialSource::Mopy);
    group.mopy_expansion_marker = true;
}

fn apply_pinned_mpy2(entries: &[Mpy2Entry], group: &mut WmoGroup) {
    group.pinned_triangle_materials = entries
        .iter()
        .map(|entry| WmoTriangleMaterial::from_mpy2(entry.flags, entry.material_id))
        .collect();
    group.pinned_triangle_material_source = Some(WmoTriangleMaterialSource::Mpy2);
}

fn parse_mota_payload(data: &[u8], moba_count: usize, group: &mut WmoGroup) {
    group.mota_chunk_count += 1;
    group.mota_first_indices.clear();
    group.tangent_arrays.clear();
    group.mota_trailing_bytes.clear();

    let header_len = moba_count.saturating_mul(2);
    if data.len() < header_len {
        // Preserve an undersized payload; the pinned client would still
        // advance +0x300 past the chunk, yielding no readable tangents.
        let count = data.len() / 2;
        for index in 0..count {
            let offset = index * 2;
            group
                .mota_first_indices
                .push(u16::from_le_bytes([data[offset], data[offset + 1]]));
        }
        group
            .mota_trailing_bytes
            .extend_from_slice(&data[count * 2..]);
        return;
    }

    for index in 0..moba_count {
        let offset = index * 2;
        group
            .mota_first_indices
            .push(u16::from_le_bytes([data[offset], data[offset + 1]]));
    }
    let rest = &data[header_len..];
    let tangent_count = rest.len() / 16;
    for index in 0..tangent_count {
        let offset = index * 16;
        let mut tangent = [0.0f32; 4];
        for (component, value) in tangent.iter_mut().enumerate() {
            let at = offset + component * 4;
            *value = f32::from_le_bytes([rest[at], rest[at + 1], rest[at + 2], rest[at + 3]]);
        }
        group.tangent_arrays.push(MotaEntry { tangent });
    }
    group
        .mota_trailing_bytes
        .extend_from_slice(&rest[tangent_count * 16..]);
}

fn parse_pinned_bvh(data: &[u8]) -> Option<WmoGroupBvh> {
    if data.len() < 0x28 {
        return None;
    }
    let word = |offset: usize| -> u32 {
        u32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ])
    };
    let float = |offset: usize| -> f32 {
        f32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ])
    };
    let magic = word(0);
    let version = word(4);
    let count = word(8);
    if magic != 0x3148_4243 || version != 4 {
        return None;
    }
    let expected = usize::try_from(count)
        .ok()?
        .checked_mul(32)?
        .checked_add(0x28)?;
    if data.len() != expected {
        return None;
    }
    let mut nodes: Vec<WmoGroupBvhNode> = Vec::with_capacity(count as usize);
    for index in 0..count as usize {
        let start = 0x28 + index * 32;
        let node: WmoGroupBvhNode = data[start..start + 32].try_into().ok()?;
        nodes.push(node);
    }
    Some(WmoGroupBvh {
        magic,
        version,
        count,
        reserved: word(0x0c),
        bounds_min: [float(0x10), float(0x14), float(0x18)],
        bounds_extent: [float(0x1c), float(0x20), float(0x24)],
        nodes,
    })
}

/// Parse nested chunks within MOGP data
fn parse_nested_chunks<R: Read + Seek>(
    reader: &mut R,
    group: &mut WmoGroup,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let end_pos = reader.seek(SeekFrom::End(0))?;
    reader.seek(SeekFrom::Start(0))?;
    let mut seen_chunks = std::collections::BTreeSet::new();

    // Parse chunks within the MOGP data
    while reader.stream_position()? < end_pos {
        let chunk_start = reader.stream_position()?;
        let remaining = end_pos - chunk_start;

        if remaining < 8 {
            break; // Not enough bytes for chunk header
        }

        let header = match ChunkHeader::read(reader) {
            Ok(h) => h,
            Err(_) => break, // Malformed chunk
        };

        let chunk_id_owned = canonical_chunk_id(header.id);
        let chunk_id = chunk_id_owned.as_str();
        let chunk_size = header.size;
        group.present_chunks.push(chunk_id.to_string());
        if !seen_chunks.insert(chunk_id.to_string())
            && !matches!(chunk_id, "MOCV" | "MOC2" | "MOTV")
        {
            let data = read_chunk_data(reader, chunk_size)?;
            if chunk_id == "MOPY" {
                let entries = parse_mopy_entries(&data);
                apply_pinned_mopy(&entries, group);
            } else if chunk_id == "MPY2" {
                let entries = parse_mpy2_entries(&data);
                apply_pinned_mpy2(&entries, group);
            } else if chunk_id == "MOTA" {
                parse_mota_payload(&data, group.render_batches.len(), group);
            }
            group.raw_extra_chunks.push((chunk_id.to_string(), data));
            reader.seek(SeekFrom::Start(chunk_start + 8 + chunk_size as u64))?;
            continue;
        }

        // Check if we have enough remaining data for this chunk
        let remaining_data = end_pos - reader.stream_position()?;
        if chunk_size as u64 > remaining_data {
            // Chunk claims more data than available - truncated file or corrupted chunk
            // Skip parsing this chunk and stop
            break;
        }
        match chunk_id {
            "MOPY" => {
                // Read material info and expand the pinned shared table.
                let count = chunk_size / 2; // Each entry is 2 bytes
                let mut entries = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entries.push(MopyEntry::read(reader)?);
                }
                apply_pinned_mopy(&entries, group);
                group.material_info.extend(entries);
            }
            "MOVI" => {
                // Read vertex indices
                let count = chunk_size / 2; // Each index is 2 bytes
                for _ in 0..count {
                    group
                        .vertex_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOVT" => {
                // Read vertex positions
                let count = chunk_size / 12; // Each position is 3 floats (12 bytes)
                for _ in 0..count {
                    group.vertex_positions.push(MovtEntry::read(reader)?);
                }
            }
            "MONR" => {
                // Read vertex normals
                let count = chunk_size / 12; // Each normal is 3 floats (12 bytes)
                for _ in 0..count {
                    group.vertex_normals.push(MonrEntry::read(reader)?);
                }
            }
            "MOTV" => {
                // Every MOTV is retained as a UV stream; the first one also
                // populates the legacy texture_coords field.
                let count = chunk_size / 8; // Each coord is 2 floats (8 bytes)
                let mut stream = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    stream.push(MotvEntry::read(reader)?);
                }
                if group.texture_coords.is_empty() {
                    group.texture_coords = stream.clone();
                }
                group.texture_coord_streams.push(stream);
            }
            "MOBA" => {
                // Read render batches
                let count = chunk_size / 24; // Each batch is 24 bytes
                for _ in 0..count {
                    group.render_batches.push(MobaEntry::read(reader)?);
                }
            }
            "MOCV" => {
                let colors = read_vertex_color_stream(reader, chunk_size)?;
                // Pinned dispatcher: the first MOCV becomes primary only when
                // the 0x04 flag is set; every other MOCV overwrites secondary.
                if group.vertex_colors.is_empty() && (group.flags & 0x04) != 0 {
                    group.vertex_colors = colors.clone();
                } else {
                    group.secondary_vertex_colors = colors.clone();
                }
                group.mocv_streams.push(colors);
            }
            "MOC2" => {
                let colors = read_vertex_color_stream(reader, chunk_size)?;
                // Every MOC2 overwrites the third stream; the last chunk wins.
                group.moc2_colors = colors.clone();
                group.moc2_chunks.push(colors);
            }
            "MOLR" => {
                // Read light references
                let count = chunk_size / 2; // Each ref is 2 bytes
                for _ in 0..count {
                    group.light_refs.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MODR" => {
                // Read doodad references
                let count = chunk_size / 2; // Each ref is 2 bytes
                for _ in 0..count {
                    group.doodad_refs.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOBN" => {
                // Read BSP tree nodes
                let count = chunk_size / 16; // Each node is 16 bytes
                for _ in 0..count {
                    group.bsp_nodes.push(MobnEntry::read(reader)?);
                }
            }
            "MOBR" => {
                // Read BSP face indices
                let count = chunk_size / 2; // Each index is 2 bytes
                for _ in 0..count {
                    group
                        .bsp_face_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MLIQ" => {
                let data = read_chunk_data(reader, chunk_size)?;
                if data.len() >= 30 {
                    group.liquid_header = MliqHeader::parse_bytes(&data);
                }
                group.liquid_data = Some(data);
            }
            "MOGX" => {
                // Read query face start (Dragonflight+). The pinned dispatcher
                // stores the first dword at `+0x320` and the low byte of the
                // second dword at `+0x369`.
                if chunk_size >= 4 {
                    group.query_face_start = Some(BinReaderExt::read_le(&mut *reader)?);
                }
                if chunk_size >= 8 {
                    group.query_face_second_word = Some(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MPY2" => {
                // Read extended material info (Dragonflight+) and replace
                // the pinned shared triangle-material table.
                let count = chunk_size / 4; // Each entry is 4 bytes (2 u16s)
                let mut entries = Vec::with_capacity(count as usize);
                for _ in 0..count {
                    entries.push(Mpy2Entry::read(reader)?);
                }
                apply_pinned_mpy2(&entries, group);
                group.extended_materials.extend(entries);
            }
            "MOVX" => {
                // Read extended vertex indices (Shadowlands+)
                let count = chunk_size / 4; // Each index is 4 bytes (u32)
                for _ in 0..count {
                    group
                        .extended_vertex_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOQG" => {
                // Read query faces (Dragonflight+)
                let count = chunk_size / 4; // Each face is 4 bytes (u32)
                for _ in 0..count {
                    group.query_faces.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MORI" => {
                // Read triangle strip indices
                let count = chunk_size / 2; // Each index is 2 bytes (u16)
                for _ in 0..count {
                    group
                        .triangle_strip_indices
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MORB" => {
                // Read additional render batches
                let count = chunk_size / 10; // Each batch is 10 bytes
                for _ in 0..count {
                    group
                        .additional_render_batches
                        .push(MorbEntry::read(reader)?);
                }
            }
            "MOTA" => {
                let data = read_chunk_data(reader, chunk_size)?;
                if group.mota_first_payload.is_none() {
                    group.mota_first_payload = Some(data.clone());
                }
                parse_mota_payload(&data, group.render_batches.len(), group);
            }
            "MOBS" => {
                // Read shadow batches
                let count = chunk_size / 24;
                for _ in 0..count {
                    group.shadow_batches.push(MobsEntry::read(reader)?);
                }
            }
            "MNLR" => read_u16_list(reader, chunk_size, &mut group.mnlr_refs)?,
            "MFBR" => read_u16_list(reader, chunk_size, &mut group.mfbr_refs)?,
            "MFVR" => read_u16_list(reader, chunk_size, &mut group.mfvr_refs)?,
            "MAVR" => read_u16_list(reader, chunk_size, &mut group.mavr_refs)?,
            "MBVR" => read_u16_list(reader, chunk_size, &mut group.mbvr_refs)?,
            "MPVR" => read_u16_list(reader, chunk_size, &mut group.mpvr_refs)?,
            "MLSP" => group.mlsp_records = read_fixed_records(reader, chunk_size)?,
            "MLSO" => group.mlso_records = read_fixed_records(reader, chunk_size)?,
            "MLSS" => group.mlss_records = read_fixed_records(reader, chunk_size)?,
            "MLSK" => group.mlsk_records = read_fixed_records(reader, chunk_size)?,
            "MOLP" => group.molp_records = read_fixed_records(reader, chunk_size)?,
            "MOLS" => group.mols_records = read_fixed_records(reader, chunk_size)?,
            "MOP2" => group.mop2_records = read_fixed_records(reader, chunk_size)?,
            "MOPL" => group.mopl_records = read_fixed_records(reader, chunk_size)?,
            "MOS2" => group.mos2_records = read_fixed_records(reader, chunk_size)?,
            "MOPB" => {
                let count = chunk_size as usize / 24;
                for _ in 0..count {
                    group.mopb_batches.push(MopbEntry::read(reader)?);
                }
            }
            "MDAL" => {
                if chunk_size >= 4 {
                    group.mdal_value = Some(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MBVH" => {
                let data = read_chunk_data(reader, chunk_size)?;
                match parse_pinned_bvh(&data) {
                    Some(bvh) => group.bvh = Some(bvh),
                    None => group.raw_extra_chunks.push(("MBVH".to_string(), data)),
                }
            }
            _ => {
                // Preserve unknown/unimplemented chunks verbatim.
                let data = read_chunk_data(reader, chunk_size)?;
                group.raw_extra_chunks.push((chunk_id.to_string(), data));
            }
        }

        // Always advance to the next chunk, even if the parsed entry count
        // did not consume the full declared chunk size.
        reader.seek(SeekFrom::Start(chunk_start + 8 + chunk_size as u64))?;
    }

    Ok(())
}

#[cfg(test)]
mod collision_tests {
    use super::collision_triangle_indices;

    #[test]
    fn filters_by_mopy_collision_and_render_flags() {
        // collision, render, render+detail, detail-only
        let material_flags = [0x08, 0x20, 0x24, 0x04];
        let indices = [0u16, 1, 2, 1, 2, 3, 2, 3, 0, 3, 0, 1];
        let triangles = collision_triangle_indices(&material_flags, &indices, 4);
        assert_eq!(triangles, vec![[0, 1, 2], [1, 2, 3]]);
    }

    #[test]
    fn skips_out_of_range_indices() {
        let triangles = collision_triangle_indices(&[0x08], &[0, 1, 9], 4);
        assert!(triangles.is_empty());
    }
}
