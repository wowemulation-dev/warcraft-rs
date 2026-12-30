use crate::chunk_discovery::ChunkDiscovery;
use crate::chunk_header::ChunkHeader;
use crate::chunks::{
    MliqHeader, MobaEntry, MobnEntry, MobsEntry, MocvEntry, MonrEntry, MopyEntry, MorbEntry,
    MotaEntry, MotvEntry, MovtEntry, Mpy2Entry,
};
use crate::error::{Result, WmoError};
use crate::wmo_group_types::WmoGroup as LegacyWmoGroup;
use binrw::{BinRead, BinReaderExt};
use std::io::{Read, Seek, SeekFrom};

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
    /// Vertex indices (MOVI)
    pub vertex_indices: Vec<u16>,
    /// Vertex positions (MOVT)
    pub vertex_positions: Vec<MovtEntry>,
    /// Vertex normals (MONR)
    pub vertex_normals: Vec<MonrEntry>,
    /// Texture coordinates (MOTV)
    pub texture_coords: Vec<MotvEntry>,
    /// Render batches (MOBA)
    pub render_batches: Vec<MobaEntry>,
    /// Primary vertex color stream (MOCV routed to client `+0x2e0`).
    pub vertex_colors: Vec<MocvEntry>,
    /// Secondary vertex color stream (MOCV routed to client `+0x2e8` when
    /// group flag `0x04` is clear or the primary stream is already set).
    pub secondary_vertex_colors: Vec<MocvEntry>,
    /// Third vertex color stream (`MOC2`, client `+0x2f0`).
    pub moc2_colors: Vec<MocvEntry>,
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
    /// Tangent arrays (MOTA)
    pub tangent_arrays: Vec<MotaEntry>,
    /// Shadow batches (MOBS)
    pub shadow_batches: Vec<MobsEntry>,
    /// Chunk identifiers present in the source file, including empty markers.
    pub present_chunks: Vec<String>,
    /// Additional duplicate nested chunk payloads in original encounter order.
    pub raw_extra_chunks: Vec<(String, Vec<u8>)>,
    /// Trailing bytes after complete 8-byte MOTA tangent entries.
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
        vertex_indices: Vec::new(),
        vertex_positions: Vec::new(),
        vertex_normals: Vec::new(),
        texture_coords: Vec::new(),
        render_batches: Vec::new(),
        vertex_colors: Vec::new(),
        secondary_vertex_colors: Vec::new(),
        moc2_colors: Vec::new(),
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
        tangent_arrays: Vec::new(),
        shadow_batches: Vec::new(),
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
                // Read material info
                let count = chunk_info.size / 2; // Each entry is 2 bytes
                for _ in 0..count {
                    group.material_info.push(MopyEntry::read(reader)?);
                }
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
                // Read texture coordinates
                let count = chunk_info.size / 8; // Each coord is 2 floats (8 bytes)
                for _ in 0..count {
                    group.texture_coords.push(MotvEntry::read(reader)?);
                }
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
                // Read extended material info (Dragonflight+)
                let count = chunk_info.size / 4; // Each entry is 4 bytes (2 u16s)
                for _ in 0..count {
                    group.extended_materials.push(Mpy2Entry::read(reader)?);
                }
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
                // Read tangent arrays
                let count = chunk_info.size / 8; // Each tangent is 8 bytes (4 i16)
                for _ in 0..count {
                    group.tangent_arrays.push(MotaEntry::read(reader)?);
                }
                let trailing = chunk_info.size - count * 8;
                if trailing > 0 {
                    let mut tail = vec![0u8; trailing as usize];
                    reader.read_exact(&mut tail)?;
                    group.mota_trailing_bytes = tail;
                }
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
}

fn collision_triangle_indices(
    material_flags: &[u8],
    vertex_indices: &[u16],
    vertex_count: usize,
) -> Vec<[u32; 3]> {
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
        triangles.push([u32::from(a), u32::from(b), u32::from(c)]);
    }
    triangles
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
        if self.vertex_positions.is_empty()
            || self.material_info.is_empty()
            || self.vertex_indices.len() < 3
        {
            return None;
        }
        let material_flags: Vec<u8> = self
            .material_info
            .iter()
            .map(|material| material.flags)
            .collect();
        let triangles = collision_triangle_indices(
            &material_flags,
            &self.vertex_indices,
            self.vertex_positions.len(),
        );
        if triangles.is_empty() {
            return None;
        }
        Some(WmoCollisionMesh {
            vertices: self
                .vertex_positions
                .iter()
                .map(|position| [position.x, position.y, position.z])
                .collect(),
            triangles,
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
        if !seen_chunks.insert(chunk_id.to_string()) {
            let allow_secondary_mocv = chunk_id == "MOCV"
                && (group.flags & 0x04) != 0
                && !group.vertex_colors.is_empty()
                && group.secondary_vertex_colors.is_empty();
            if !allow_secondary_mocv {
                let data = read_chunk_data(reader, chunk_size)?;
                group.raw_extra_chunks.push((chunk_id.to_string(), data));
                reader.seek(SeekFrom::Start(chunk_start + 8 + chunk_size as u64))?;
                continue;
            }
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
                // Read material info
                let count = chunk_size / 2; // Each entry is 2 bytes
                for _ in 0..count {
                    group.material_info.push(MopyEntry::read(reader)?);
                }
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
                // Read texture coordinates
                let count = chunk_size / 8; // Each coord is 2 floats (8 bytes)
                for _ in 0..count {
                    group.texture_coords.push(MotvEntry::read(reader)?);
                }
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
                if group.vertex_colors.is_empty() && (group.flags & 0x04) != 0 {
                    group.vertex_colors = colors;
                } else {
                    group.secondary_vertex_colors = colors;
                }
            }
            "MOC2" => {
                group.moc2_colors = read_vertex_color_stream(reader, chunk_size)?;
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
                // Read query face start (Dragonflight+)
                if chunk_size >= 4 {
                    group.query_face_start = Some(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MPY2" => {
                // Read extended material info (Dragonflight+)
                let count = chunk_size / 4; // Each entry is 4 bytes (2 u16s)
                for _ in 0..count {
                    group.extended_materials.push(Mpy2Entry::read(reader)?);
                }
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
                // Read tangent arrays
                let count = chunk_size / 8; // Each tangent is 8 bytes (4 i16)
                for _ in 0..count {
                    group.tangent_arrays.push(MotaEntry::read(reader)?);
                }
                let trailing = chunk_size - count * 8;
                if trailing > 0 {
                    let mut tail = vec![0u8; trailing as usize];
                    reader.read_exact(&mut tail)?;
                    group.mota_trailing_bytes = tail;
                }
            }
            "MOBS" => {
                // Read shadow batches
                let count = chunk_size / 24;
                for _ in 0..count {
                    group.shadow_batches.push(MobsEntry::read(reader)?);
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
