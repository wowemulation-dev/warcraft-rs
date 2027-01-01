use crate::chunk_discovery::ChunkDiscovery;
use crate::chunks::{
    GfidEntry, MavdEntry, MbvdEntry, McvpEntry, MfedEntry, MfobEntry, MfogEntry, ModdEntry,
    ModiEntry, ModsEntry, MogiEntry, MoltEntry, MolvEntry, Mom3Entry, MomtEntry, MopeEntry,
    MoprEntry, MoptEntry, MopvEntry, Mosb, Motx, MouvEntry, MovbEntry, MovvEntry, MpvdEntry,
    WmoNodeLayerRecord, WMO_MNLD_RECORD_SIZE, WMO_MPVD_RECORD_SIZE,
};
use binrw::{BinRead, BinReaderExt};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};

/// WMO Root file structure with extended chunk support
/// Raw text chunk data with the parsed snapshot used to detect edits.
#[derive(Clone, Default)]
pub struct RawNamesChunk {
    /// Original chunk payload bytes.
    pub data: Vec<u8>,
    /// Parsed names at parse time.
    pub names: Vec<String>,
    /// Parsed name offsets at parse time.
    pub offsets: Vec<u32>,
}

impl std::fmt::Debug for RawNamesChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawNamesChunk")
            .field("bytes", &self.data.len())
            .field("names", &self.names.len())
            .field("offsets", &self.offsets.len())
            .finish()
    }
}

/// Raw single-string chunk data with its parsed snapshot.
#[derive(Clone, Default)]
pub struct RawValueChunk {
    /// Original chunk payload bytes.
    pub data: Vec<u8>,
    /// Parsed value at parse time.
    pub value: Option<String>,
}

impl std::fmt::Debug for RawValueChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawValueChunk")
            .field("bytes", &self.data.len())
            .field("value", &self.value)
            .finish()
    }
}

/// Original text chunk payloads preserved for byte-identical round trips.
#[derive(Debug, Clone, Default)]
pub struct RawStringChunks {
    pub motx: Option<RawNamesChunk>,
    pub mogn: Option<RawNamesChunk>,
    pub modn: Option<RawNamesChunk>,
    pub mosb: Option<RawValueChunk>,
}

/// Texture coordinate mapping used by a resolved WMO material layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoTextureMapping {
    /// Primary vertex texture coordinates.
    Uv0,
    /// Environment-map projection using the surface normal.
    EnvironmentMap,
}

/// One resolved texture layer of a WMO material shader.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedWmoMaterialLayer {
    /// Texture filename, if resolved from MOTX.
    pub texture_name: Option<String>,
    /// Texture FileDataID for modern roots whose MOMT texture fields are
    /// FileDataIDs instead of MOTX byte offsets.
    pub texture_file_data_id: Option<u32>,
    /// Coordinate mapping for this layer.
    pub mapping: WmoTextureMapping,
    /// MOUV translation offset for this layer.
    pub uv_offset: [f32; 2],
    /// Clamp texture addressing on S.
    pub clamp_s: bool,
    /// Clamp texture addressing on T.
    pub clamp_t: bool,
}

/// Render-ready WMO material state resolved from root tables.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedWmoMaterial {
    /// Raw material shader id from `MOMT`.
    pub shader: u32,
    /// Effective shader id after the pinned missing-texture fallback to `4`.
    pub effective_shader: u32,
    /// Number of referenced textures that triggered the pinned fallback.
    pub missing_texture_references: usize,
    /// Whether the client-style missing-texture fallback changed the shader.
    pub shader_fallback_applied: bool,
    /// First texture filename, if resolved from MOTX.
    pub texture_name: Option<String>,
    /// Raw MOMT texture fields when the root has no MOTX and stores
    /// FileDataIDs instead of string-table offsets.
    pub texture_file_data_ids: [u32; 3],
    /// Second texture filename for multi-layer shaders.
    pub texture2_name: Option<String>,
    /// Third texture filename for multi-layer shaders.
    pub texture3_name: Option<String>,
    /// All nine pinned 1.60.1 `MOMT` texture reference dwords.
    pub texture_references: [u32; crate::chunks::WMO_MOMT_TEXTURE_SLOT_COUNT],
    /// Raw three-dword shader-table row from `0x1448dc4d0` (`None` for
    /// shader ids outside `0..=25`).
    pub shader_combination: Option<[u32; 3]>,
    /// Number of texture references consumed by the shader (pinned table
    /// dword 0; `1` for unknown shader ids).
    pub shader_texture_count: usize,
    /// Material blend mode.
    pub blend_mode: crate::wmo_types::WmoBlendMode,
    /// Lighting is disabled.
    pub unlit: bool,
    /// Material is two-sided.
    pub two_sided: bool,
    /// Raw MOMT material flags.
    pub flags: u32,
    /// Material diffuse color as normalized RGBA.
    ///
    /// MOMT stores colors as BGRA bytes; this field converts them to
    /// engine-neutral RGBA order.
    pub diffuse_color: [f32; 4],
    /// Material emissive color as normalized RGBA.
    pub emissive_color: [f32; 4],
    /// Window/SIDN color (`frame_emissive_color` in MOMT) as normalized RGBA.
    pub sidn_color: [f32; 4],
    /// MOUV translation offsets for both texture layers.
    pub uv_offsets: [[f32; 2]; 2],
    /// Resolved texture layers selected by the material shader.
    pub layers: Vec<ResolvedWmoMaterialLayer>,
}

impl ResolvedWmoMaterial {
    /// Whether this material suppresses scene fog (`MOMT` flag `0x02`).
    #[must_use]
    pub const fn is_unfogged(&self) -> bool {
        self.flags & 0x02 != 0
    }

    /// Whether this material uses exterior lighting (`MOMT` flag `0x08`).
    #[must_use]
    pub const fn is_exterior_light(&self) -> bool {
        self.flags & 0x08 != 0
    }

    /// Whether this material uses window lighting (`MOMT` flag `0x10`).
    #[must_use]
    pub const fn is_window_light(&self) -> bool {
        self.flags & 0x10 != 0
    }

    /// Whether this material clamps U coordinates (`MOMT` flag `0x20`).
    #[must_use]
    pub const fn uses_clamp_s(&self) -> bool {
        self.flags & 0x20 != 0
    }

    /// Whether this material clamps V coordinates (`MOMT` flag `0x40`).
    #[must_use]
    pub const fn uses_clamp_t(&self) -> bool {
        self.flags & 0x40 != 0
    }
}

impl WmoRoot {
    /// Raw top-level chunk payload preserved verbatim from the source file.
    #[must_use]
    pub fn raw_chunk(&self, id: &str) -> Option<&[u8]> {
        self.raw_extra_chunks
            .iter()
            .find(|(chunk_id, _)| chunk_id == id)
            .map(|(_, data)| data.as_slice())
    }

    /// Raw 1.60.1 `MDDL` root payload when present.
    #[must_use]
    pub fn mddl_bytes(&self) -> Option<&[u8]> {
        self.raw_chunk("MDDL")
    }

    /// WMO ambient color as normalized RGBA.
    ///
    /// MOHD stores ambient color as BGRA bytes; this converts it to RGBA.
    #[must_use]
    pub fn ambient_color_rgba(&self) -> [f32; 4] {
        normalize_bgra(self.ambient_color)
    }

    /// Evaluate MOUV translation offsets for the two texture layers of a
    /// material.
    pub fn material_uv_offsets(&self, material_index: usize, time_ms: f64) -> [[f32; 2]; 2] {
        self.uv_transforms
            .get(material_index)
            .map_or([[0.0; 2]; 2], |entry| entry.offsets_at(time_ms))
    }

    fn material_texture_name(&self, texture_offset: u32) -> Option<String> {
        self.texture_offset_index_map
            .get(&texture_offset)
            .and_then(|index| self.textures.get(*index as usize))
            .cloned()
    }

    /// Whether MOMT texture fields carry FileDataIDs rather than MOTX offsets.
    ///
    /// Modern roots omit `MOTX`/`MODN` and store texture and doodad references
    /// as FileDataIDs. Legacy roots always carry a `MOTX` string table.
    #[must_use]
    pub fn uses_texture_file_data_ids(&self) -> bool {
        self.texture_offset_index_map.is_empty()
            && self
                .materials
                .iter()
                .any(|material| material.texture_1 != 0)
    }

    /// Whether this root stores doodad references as `MODI` FileDataIDs
    /// instead of `MODN` string offsets.
    #[must_use]
    pub fn uses_doodad_file_data_ids(&self) -> bool {
        self.doodad_names.is_empty() && !self.doodad_ids.is_empty()
    }

    /// Resolve a `MODD` name index against the modern `MODI` FileDataID table.
    #[must_use]
    pub fn resolve_doodad_file_id(&self, name_index: u32) -> Option<u32> {
        if name_index == 0x00FF_FFFF {
            return None;
        }
        let id = *self.doodad_ids.get(name_index as usize)?;
        (id != 0).then_some(id)
    }

    /// Resolve a MOGN string by byte offset.
    #[must_use]
    pub fn group_name_at_offset(&self, offset: u32) -> Option<&str> {
        self.group_name_offsets
            .iter()
            .position(|&candidate| candidate == offset)
            .and_then(|index| self.group_names.get(index).map(String::as_str))
    }

    /// Resolve the display name for a WMO group index from MOGN/MOGI.
    #[must_use]
    pub fn group_name(&self, group_index: usize) -> Option<&str> {
        if let Some(info) = self.group_info.get(group_index)
            && info.name_offset >= 0
        {
            let offset = info.name_offset as u32;
            if let Some(index) = self
                .group_name_offsets
                .iter()
                .position(|&candidate| candidate == offset)
                && let Some(name) = self.group_names.get(index)
            {
                return Some(name.as_str());
            }
        }
        self.group_names.get(group_index).map(String::as_str)
    }

    /// Resolve material flags, textures, colors, shader, and UV offsets for a
    /// material index.
    pub fn resolve_material(
        &self,
        material_id: usize,
        time_ms: f64,
    ) -> Option<ResolvedWmoMaterial> {
        let material = self.materials.get(material_id)?;
        let uses_file_data_ids = self.uses_texture_file_data_ids();
        let texture_references = material.texture_references();
        let texture_file_data_ids = [
            texture_references[0],
            texture_references[1],
            texture_references[2],
        ];
        let texture_name = self.material_texture_name(texture_references[0]);
        let legacy_specular = material.shader == 8 && !uses_file_data_ids;
        let texture2_name = self
            .material_texture_name(texture_references[1])
            .map(|name| {
                if legacy_specular {
                    wmo_specular_texture_name(&name)
                } else {
                    name
                }
            });
        let texture3_name = self.material_texture_name(texture_references[2]);
        let uv_offsets = self.material_uv_offsets(material_id, time_ms);
        let clamp_s = material.flags & 0x20 != 0;
        let clamp_t = material.flags & 0x40 != 0;
        let layer_count = wmo_shader_texture_count(material.shader);
        let allows_zero_references = matches!(material.shader, 21 | 23);
        let mut missing_texture_references = 0usize;
        let mut layers = Vec::with_capacity(layer_count);
        for (slot, reference) in texture_references
            .iter()
            .copied()
            .enumerate()
            .take(layer_count.min(crate::chunks::WMO_MOMT_TEXTURE_SLOT_COUNT))
        {
            let mapping = match (slot, material.shader) {
                (1, 3 | 5 | 11 | 12 | 17) => WmoTextureMapping::EnvironmentMap,
                (2, 7) => WmoTextureMapping::EnvironmentMap,
                _ => WmoTextureMapping::Uv0,
            };
            let uv_offset = match slot {
                0 => uv_offsets[0],
                1 => uv_offsets[1],
                _ => [0.0, 0.0],
            };
            if uses_file_data_ids {
                if reference == 0 {
                    if allows_zero_references {
                        layers.push(ResolvedWmoMaterialLayer {
                            texture_name: None,
                            texture_file_data_id: None,
                            mapping,
                            uv_offset,
                            clamp_s,
                            clamp_t,
                        });
                    } else {
                        missing_texture_references += 1;
                    }
                    continue;
                }
                layers.push(ResolvedWmoMaterialLayer {
                    texture_name: None,
                    texture_file_data_id: Some(reference),
                    mapping,
                    uv_offset,
                    clamp_s,
                    clamp_t,
                });
            } else {
                let name = self.material_texture_name(reference).map(|name| {
                    if legacy_specular && slot == 1 {
                        wmo_specular_texture_name(&name)
                    } else {
                        name
                    }
                });
                if let Some(texture_name) = name {
                    layers.push(ResolvedWmoMaterialLayer {
                        texture_name: Some(texture_name),
                        texture_file_data_id: None,
                        mapping,
                        uv_offset,
                        clamp_s,
                        clamp_t,
                    });
                } else if allows_zero_references {
                    layers.push(ResolvedWmoMaterialLayer {
                        texture_name: None,
                        texture_file_data_id: None,
                        mapping,
                        uv_offset,
                        clamp_s,
                        clamp_t,
                    });
                } else {
                    missing_texture_references += 1;
                }
            }
        }
        let shader_fallback_applied = missing_texture_references > 0 && !allows_zero_references;
        let effective_shader = if shader_fallback_applied {
            4
        } else {
            material.shader
        };
        Some(ResolvedWmoMaterial {
            texture_name,
            texture_file_data_ids,
            texture2_name,
            texture3_name,
            texture_references,
            shader_combination: wmo_shader_combination(material.shader),
            shader_texture_count: layer_count,
            blend_mode: material.blend_mode_kind(),
            unlit: material.is_unlit(),
            two_sided: material.is_two_sided(),
            flags: material.flags,
            shader: material.shader,
            effective_shader,
            missing_texture_references,
            shader_fallback_applied,
            diffuse_color: normalize_bgra(material.diff_color),
            emissive_color: normalize_bgra(material.emissive_color),
            sidn_color: normalize_bgra(material.frame_emissive_color),
            uv_offsets,
            layers,
        })
    }
}

/// Pinned 1.60.1 WMO shader combination table at `0x1448dc4d0`.
///
/// Each shader id `0..=25` has three little-endian dwords. The client
/// material loader `0x141b343e0` reads dword 0 as the number of `MOMT`
/// texture references to resolve; dwords 1 and 2 are preserved verbatim.
pub const WMO_SHADER_COMBINATION_TABLE: [[u32; 3]; 26] = [
    [1, 1, 1],
    [1, 1, 1],
    [1, 1, 1],
    [2, 1, 1],
    [1, 1, 1],
    [2, 1, 1],
    [2, 2, 2],
    [3, 2, 2],
    [2, 1, 2],
    [2, 2, 2],
    [1, 1, 1],
    [3, 2, 2],
    [3, 2, 2],
    [2, 2, 2],
    [1, 1, 1],
    [2, 2, 2],
    [1, 1, 1],
    [3, 2, 2],
    [3, 3, 2],
    [2, 2, 2],
    [3, 3, 2],
    [3, 1, 1],
    [6, 3, 2],
    [9, 5, 2],
    [3, 1, 1],
    [1, 1, 1],
];

/// Raw three-dword shader-table row for a WMO material shader id.
#[must_use]
pub fn wmo_shader_combination(shader: u32) -> Option<[u32; 3]> {
    usize::try_from(shader)
        .ok()
        .and_then(|index| WMO_SHADER_COMBINATION_TABLE.get(index).copied())
}

/// Number of texture layers selected by a WMO material shader id.
#[must_use]
pub fn wmo_shader_texture_count(shader: u32) -> usize {
    wmo_shader_combination(shader).map_or(1, |row| usize::try_from(row[0]).unwrap_or(1))
}

/// Derive the legacy shader-8 specular texture name from a MOTX name.
///
/// The pinned 1.60.1 helper `0x1439945b0` replaces the extension after the
/// last path separator with `_s.blp` (the literal at `0x1441c0e40`). It
/// applies only to legacy roots with a `MOTX` table; modern FileDataID
/// roots store the specular FileDataID directly in the second slot.
#[must_use]
pub fn wmo_specular_texture_name(name: &str) -> String {
    let bytes = name.as_bytes();
    let mut dot = None;
    for (index, &byte) in bytes.iter().enumerate() {
        match byte {
            b'.' => dot = Some(index),
            b'/' | b'\\' => dot = None,
            _ => {}
        }
    }
    let prefix_end = dot.unwrap_or(bytes.len());
    let mut result = String::from_utf8_lossy(&bytes[..prefix_end]).into_owned();
    result.push_str("_s.blp");
    result
}

/// Apply the pinned 1.60.1 primary-MOCV color adjustment
/// (`0x141b37780`) in place.
///
/// `mohd_flags` is the `MOHD` flags word at `+0x3c`, `ambient_color` is the
/// `MOHD` BGRA ambient color at `+0x1c`, `group_flags` is the `MOGP` flags
/// word at `+0x48`, and `split_count` is the optional first-segment vertex
/// count from the client `+0x19c` path (`0` when not selected).
///
/// The client applies this only to the primary `MOCV` stream (`+0x2e0`);
/// secondary MOCV and MOC2 streams are not modified.
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
pub fn apply_wmo_mocv_color_adjustment(
    colors: &mut [crate::chunks::MocvEntry],
    mohd_flags: u16,
    ambient_color: [u8; 4],
    group_flags: u32,
    split_count: usize,
) {
    if colors.is_empty() {
        return;
    }
    if (mohd_flags & 0x08) != 0 {
        let alpha = if (group_flags & 0x08) != 0 {
            0xFF
        } else {
            0x00
        };
        for color in colors {
            color.a = alpha;
        }
        return;
    }
    let ambient = if (mohd_flags & 0x02) != 0 {
        [0u8, 0, 0]
    } else {
        [ambient_color[0], ambient_color[1], ambient_color[2]]
    };
    let split = split_count.min(colors.len());
    let one_over_255 = f32::from_bits(0x3B80_8081);
    for color in &mut colors[..split] {
        let factor = 1.0f32 - f32::from(color.a) * one_over_255;
        let adjust = |channel: u8, offset: u8| -> u8 {
            let diff = i32::from(channel) - i32::from(offset);
            if diff <= 0 {
                return 0;
            }
            let scaled = (diff as f32 * factor).round_ties_even() as i32;
            (scaled >> 1) as u8
        };
        color.b = adjust(color.b, ambient[0]);
        color.g = adjust(color.g, ambient[1]);
        color.r = adjust(color.r, ambient[2]);
    }
    let alpha_out = if (group_flags & 0x08) != 0 {
        0xFF
    } else {
        0x00
    };
    for color in &mut colors[split..] {
        let source_a = i32::from(color.a);
        let adjust = |channel: u8, offset: u8| -> u8 {
            let raw =
                ((i32::from(channel) * source_a) >> 6) - i32::from(offset) + i32::from(channel);
            let clamped = (raw.max(0) >> 1).min(255);
            clamped as u8
        };
        color.b = adjust(color.b, ambient[0]);
        color.g = adjust(color.g, ambient[1]);
        color.r = adjust(color.r, ambient[2]);
        color.a = alpha_out;
    }
}

fn normalize_bgra(raw: [u8; 4]) -> [f32; 4] {
    [
        f32::from(raw[2]) / 255.0,
        f32::from(raw[1]) / 255.0,
        f32::from(raw[0]) / 255.0,
        f32::from(raw[3]) / 255.0,
    ]
}

#[derive(Debug, Clone)]
pub struct WmoRoot {
    /// Version (always 17 for supported versions)
    pub version: u32,
    /// Number of materials (from MOHD)
    pub n_materials: u32,
    /// Number of groups (from MOHD)
    pub n_groups: u32,
    /// Number of portals (from MOHD)
    pub n_portals: u32,
    /// Number of lights (from MOHD)
    pub n_lights: u32,
    /// Number of doodad names (from MOHD)
    pub n_doodad_names: u32,
    /// Number of doodad definitions (from MOHD)
    pub n_doodad_defs: u32,
    /// Number of doodad sets (from MOHD)
    pub n_doodad_sets: u32,
    /// Ambient color as BGRA (from MOHD) - base/ambient lighting color
    pub ambient_color: [u8; 4],
    /// WMO ID (foreign key to WMOAreaTable.dbc)
    pub wmo_id: u32,
    /// Bounding box minimum corner
    pub bounding_box_min: [f32; 3],
    /// Bounding box maximum corner
    pub bounding_box_max: [f32; 3],
    /// WMO flags
    pub flags: u16,
    /// Number of LOD levels
    pub num_lod: u16,

    // Extended chunk data
    /// Texture filenames (MOTX)
    pub textures: Vec<String>,
    pub texture_offset_index_map: HashMap<u32, u32>,
    /// Byte offsets of the strings in MOTX, aligned with `textures`.
    pub texture_offsets: Vec<u32>,
    /// Materials (MOMT)
    pub materials: Vec<MomtEntry>,
    /// Group names (MOGN)
    pub group_names: Vec<String>,
    /// Byte offsets of the strings in MOGN, aligned with `group_names`.
    pub group_name_offsets: Vec<u32>,
    /// Group information (MOGI)
    pub group_info: Vec<MogiEntry>,
    /// Skybox name (MOSB)
    pub skybox: Option<String>,
    /// Portal vertices (MOPV)
    pub portal_vertices: Vec<MopvEntry>,
    /// Portal information (MOPT)
    pub portals: Vec<MoptEntry>,
    /// Portal references (MOPR)
    pub portal_refs: Vec<MoprEntry>,
    /// Visible block vertices (MOVV)
    pub visible_vertices: Vec<MovvEntry>,
    /// Visible block list (MOVB)
    pub visible_blocks: Vec<MovbEntry>,
    /// Lights (MOLT)
    pub lights: Vec<MoltEntry>,
    /// Doodad sets (MODS)
    pub doodad_sets: Vec<ModsEntry>,
    /// Doodad names (MODN)
    pub doodad_names: Vec<String>,
    /// Byte offsets of the strings in MODN, aligned with `doodad_names`.
    pub doodad_name_offsets: Vec<u32>,
    /// Doodad definitions (MODD)
    pub doodad_defs: Vec<ModdEntry>,
    /// Fog definitions (MFOG)
    pub fogs: Vec<MfogEntry>,
    /// 1.60.1 fog volumes (MFOB, 140-byte records)
    pub fog_volumes: Vec<MfobEntry>,
    /// 1.60.1 fog filters (MFED, 16-byte records)
    pub fog_filters: Vec<MfedEntry>,
    /// 1.60.1 ambient volumes (MAVD, 48-byte records)
    pub ambient_volumes: Vec<MavdEntry>,
    /// 1.60.1 ambient group volumes (MAVG, 48-byte records)
    pub ambient_group_volumes: Vec<MavdEntry>,
    /// 1.60.1 box volumes (MBVD, 128-byte records)
    pub box_volumes: Vec<MbvdEntry>,
    /// 1.60.1 particulate volumes (MPVD, 0x10b0-byte records)
    pub particulate_volumes: Vec<MpvdEntry>,
    /// Convex volume planes (MCVP - Cataclysm+)
    pub convex_volume_planes: Vec<McvpEntry>,
    /// UV transformations (MOUV - Legion+)
    pub uv_transforms: Vec<MouvEntry>,
    /// Portal extra information (MOPE - WarWithin+)
    pub portal_extras: Vec<MopeEntry>,
    /// Light extensions (MOLV - Shadowlands+)
    pub light_extensions: Vec<MolvEntry>,
    /// Doodad file IDs (MODI - Battle for Azeroth+)
    pub doodad_ids: Vec<ModiEntry>,
    /// New materials (MOM3 - WarWithin+)
    pub new_materials: Vec<Mom3Entry>,
    /// Node layer records (`MNLD`, pinned record size `0xb8`).
    pub node_layers: Vec<WmoNodeLayerRecord>,
    /// Group file IDs (GFID - modern WoW versions)
    pub group_file_ids: Vec<GfidEntry>,
    /// Original string chunk payloads for lossless round-trip of legacy encodings.
    pub raw_string_chunks: Box<RawStringChunks>,
    /// Unknown/unimplemented top-level chunks preserved verbatim in file order.
    pub raw_extra_chunks: Vec<(String, Vec<u8>)>,
    /// Chunk identifiers present in the source file, including empty markers.
    pub present_chunks: Vec<String>,
}

/// MOHD chunk structure (WMO Header)
/// Reference: <https://wowdev.wiki/WMO#MOHD_chunk>
#[derive(Debug, Clone, BinRead)]
#[br(little)]
struct Mohd {
    /// Number of textures (0x00)
    n_materials: u32,
    /// Number of groups (0x04)
    n_groups: u32,
    /// Number of portals (0x08)
    n_portals: u32,
    /// Number of lights (0x0C)
    n_lights: u32,
    /// Number of doodad names (0x10)
    n_doodad_names: u32,
    /// Number of doodad definitions (0x14)
    n_doodad_defs: u32,
    /// Number of doodad sets (0x18)
    n_doodad_sets: u32,
    /// Ambient color as BGRA (0x1C) - base/ambient lighting color for the WMO
    ambient_color: [u8; 4],
    /// WMO ID (foreign key to WMOAreaTable.dbc) (0x20)
    wmo_id: u32,
    /// Bounding box min (0x24)
    bounding_box_min: [f32; 3],
    /// Bounding box max (0x30)
    bounding_box_max: [f32; 3],
    /// Flags (0x3C)
    flags: u16,
    /// Number of LOD levels (0x3E)
    num_lod: u16,
}

/// Parse non-empty NUL-terminated strings together with their byte offsets.
fn parse_names_with_offsets(
    data: &[u8],
) -> Result<(Vec<String>, Vec<u32>), Box<dyn std::error::Error>> {
    let mut names = Vec::new();
    let mut offsets = Vec::new();
    let mut start = 0;

    for (i, &byte) in data.iter().enumerate() {
        if byte == 0 {
            if i > start {
                names.push(String::from_utf8_lossy(&data[start..i]).into_owned());
                offsets.push(start as u32);
            }
            start = i + 1;
        }
    }

    Ok((names, offsets))
}

fn canonical_chunk_id(id: crate::chunk_id::ChunkId) -> String {
    let [b0, b1, b2, b3] = id.bytes;
    String::from_utf8_lossy(&[b3, b2, b1, b0]).into_owned()
}

/// Parse a WMO root file using discovered chunks
pub fn parse_root_file<R: Read + Seek>(
    reader: &mut R,
    discovery: ChunkDiscovery,
) -> Result<WmoRoot, Box<dyn std::error::Error>> {
    let mut root = WmoRoot {
        version: 0,
        n_materials: 0,
        n_groups: 0,
        n_portals: 0,
        n_lights: 0,
        n_doodad_names: 0,
        n_doodad_defs: 0,
        n_doodad_sets: 0,
        ambient_color: [128, 128, 128, 255], // Default to mid-gray
        wmo_id: 0,
        bounding_box_min: [0.0; 3],
        bounding_box_max: [0.0; 3],
        flags: 0,
        num_lod: 0,
        textures: Vec::new(),
        texture_offset_index_map: HashMap::new(),
        texture_offsets: Vec::new(),
        materials: Vec::new(),
        group_names: Vec::new(),
        group_name_offsets: Vec::new(),
        group_info: Vec::new(),
        skybox: None,
        portal_vertices: Vec::new(),
        portals: Vec::new(),
        portal_refs: Vec::new(),
        visible_vertices: Vec::new(),
        visible_blocks: Vec::new(),
        lights: Vec::new(),
        doodad_sets: Vec::new(),
        doodad_names: Vec::new(),
        doodad_name_offsets: Vec::new(),
        doodad_defs: Vec::new(),
        fogs: Vec::new(),
        fog_volumes: Vec::new(),
        fog_filters: Vec::new(),
        ambient_volumes: Vec::new(),
        ambient_group_volumes: Vec::new(),
        box_volumes: Vec::new(),
        particulate_volumes: Vec::new(),
        convex_volume_planes: Vec::new(),
        uv_transforms: Vec::new(),
        portal_extras: Vec::new(),
        light_extensions: Vec::new(),
        doodad_ids: Vec::new(),
        new_materials: Vec::new(),
        node_layers: Vec::new(),
        group_file_ids: Vec::new(),
        raw_string_chunks: Box::default(),
        raw_extra_chunks: Vec::new(),
        present_chunks: discovery
            .chunks
            .iter()
            .map(|chunk| canonical_chunk_id(chunk.id))
            .collect(),
    };

    // Process chunks in order
    for chunk_info in &discovery.chunks {
        // Seek to chunk data (skip header)
        reader.seek(SeekFrom::Start(chunk_info.offset + 8))?;

        match chunk_info.id.as_str() {
            "MVER" => {
                // Read version
                root.version = BinReaderExt::read_le(&mut *reader)?;
            }
            "MOHD" => {
                // Read header and populate all fields
                let mohd = Mohd::read(reader)?;
                root.n_materials = mohd.n_materials;
                root.n_groups = mohd.n_groups;
                root.n_portals = mohd.n_portals;
                root.n_lights = mohd.n_lights;
                root.n_doodad_names = mohd.n_doodad_names;
                root.n_doodad_defs = mohd.n_doodad_defs;
                root.n_doodad_sets = mohd.n_doodad_sets;
                root.ambient_color = mohd.ambient_color;
                root.wmo_id = mohd.wmo_id;
                root.bounding_box_min = mohd.bounding_box_min;
                root.bounding_box_max = mohd.bounding_box_max;
                root.flags = mohd.flags;
                root.num_lod = mohd.num_lod;
            }
            "MOTX" => {
                // Read texture filenames
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                let motx = Motx::parse(&data)?;
                root.textures = motx.textures;
                root.texture_offset_index_map = motx.texture_offset_index_map;
                let mut offsets = vec![0u32; root.textures.len()];
                for (&offset, &index) in &root.texture_offset_index_map {
                    if let Some(slot) = offsets.get_mut(index as usize) {
                        *slot = offset;
                    }
                }
                root.texture_offsets = offsets;
                root.raw_string_chunks.motx = Some(RawNamesChunk {
                    data,
                    names: root.textures.clone(),
                    offsets: root.texture_offsets.clone(),
                });
            }
            "MOMT" => {
                // Read materials
                let count = chunk_info.size / 64; // Each material is 64 bytes
                for _ in 0..count {
                    root.materials.push(MomtEntry::read(reader)?);
                }
            }
            "MOGN" => {
                // Read group names
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                let (names, offsets) = parse_names_with_offsets(&data)?;
                root.group_names = names;
                root.group_name_offsets = offsets;
                root.raw_string_chunks.mogn = Some(RawNamesChunk {
                    data,
                    names: root.group_names.clone(),
                    offsets: root.group_name_offsets.clone(),
                });
            }
            "MOGI" => {
                // Read group information
                let count = chunk_info.size / 32; // Each entry is 32 bytes
                for _ in 0..count {
                    root.group_info.push(MogiEntry::read(reader)?);
                }
            }
            "MOSB" => {
                // Read skybox name
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                let mosb = Mosb::parse(&data)?;
                root.skybox = mosb.skybox;
                root.raw_string_chunks.mosb = Some(RawValueChunk {
                    data,
                    value: root.skybox.clone(),
                });
            }
            "MOPV" => {
                // Read portal vertices
                let count = chunk_info.size / 12; // Each vertex is 3 floats (12 bytes)
                for _ in 0..count {
                    root.portal_vertices.push(MopvEntry::read(reader)?);
                }
            }
            "MOPT" => {
                // Read portal information
                let count = chunk_info.size / 20; // Each portal is 20 bytes
                for _ in 0..count {
                    root.portals.push(MoptEntry::read(reader)?);
                }
            }
            "MOPR" => {
                // Read portal references
                let count = chunk_info.size / 8; // Each reference is 8 bytes
                for _ in 0..count {
                    root.portal_refs.push(MoprEntry::read(reader)?);
                }
            }
            "MOVV" => {
                // Read visible block vertices
                let count = chunk_info.size / 12; // Each vertex is 3 floats (12 bytes)
                for _ in 0..count {
                    root.visible_vertices.push(MovvEntry::read(reader)?);
                }
            }
            "MOVB" => {
                // Read visible block list
                let count = chunk_info.size / 4; // Each entry is 4 bytes
                for _ in 0..count {
                    root.visible_blocks.push(MovbEntry::read(reader)?);
                }
            }
            "MOLT" => {
                // Read lights
                let count = chunk_info.size / 48; // Each light is 48 bytes
                for _ in 0..count {
                    root.lights.push(MoltEntry::read(reader)?);
                }
            }
            "MODS" => {
                // Read doodad sets
                let count = chunk_info.size / 32; // Each set is 32 bytes
                for _ in 0..count {
                    root.doodad_sets.push(ModsEntry::read(reader)?);
                }
            }
            "MODN" => {
                // Read doodad names
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                let (names, offsets) = parse_names_with_offsets(&data)?;
                root.doodad_names = names;
                root.doodad_name_offsets = offsets;
                root.raw_string_chunks.modn = Some(RawNamesChunk {
                    data,
                    names: root.doodad_names.clone(),
                    offsets: root.doodad_name_offsets.clone(),
                });
            }
            "MODD" => {
                // Read doodad definitions
                let count = chunk_info.size / 40; // Each def is 40 bytes
                for _ in 0..count {
                    root.doodad_defs.push(ModdEntry::read(reader)?);
                }
            }
            "MFOG" => {
                // Read fog definitions
                let count = chunk_info.size / 48; // Each fog is 48 bytes
                for _ in 0..count {
                    root.fogs.push(MfogEntry::read(reader)?);
                }
            }
            "MFOB" => {
                // Read 1.60.1 fog volumes (140-byte records)
                let count = chunk_info.size / 140;
                for _ in 0..count {
                    root.fog_volumes.push(MfobEntry::read(reader)?);
                }
            }
            "MFED" => {
                // Read 1.60.1 fog filter records (16 bytes each)
                let count = chunk_info.size / 16;
                for _ in 0..count {
                    root.fog_filters.push(MfedEntry::read(reader)?);
                }
            }
            "MAVD" => {
                let count = chunk_info.size / 48;
                for _ in 0..count {
                    root.ambient_volumes.push(MavdEntry::read(reader)?);
                }
            }
            "MAVG" => {
                let count = chunk_info.size / 48;
                for _ in 0..count {
                    root.ambient_group_volumes.push(MavdEntry::read(reader)?);
                }
            }
            "MBVD" => {
                let count = chunk_info.size / 128;
                for _ in 0..count {
                    root.box_volumes.push(MbvdEntry::read(reader)?);
                }
            }
            "MPVD" => {
                let count = chunk_info.size as usize / WMO_MPVD_RECORD_SIZE;
                for _ in 0..count {
                    let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
                    reader.read_exact(&mut raw)?;
                    root.particulate_volumes.push(MpvdEntry { raw });
                }
                let remainder = chunk_info.size as usize % WMO_MPVD_RECORD_SIZE;
                if remainder != 0 {
                    let mut tail = vec![0u8; remainder];
                    reader.read_exact(&mut tail)?;
                    root.raw_extra_chunks.push(("MPVD_TAIL".to_string(), tail));
                }
            }
            "MCVP" => {
                // Read convex volume planes (Cataclysm+)
                let count = chunk_info.size / 16; // Each plane is 16 bytes (4 floats)
                for _ in 0..count {
                    root.convex_volume_planes.push(McvpEntry::read(reader)?);
                }
            }
            "MOUV" => {
                // Read UV transformations (Legion+)
                let count = chunk_info.size / 16; // Each UV transform is 16 bytes (4 floats)
                for _ in 0..count {
                    root.uv_transforms.push(MouvEntry::read(reader)?);
                }
            }
            "MOPE" => {
                // Read portal extra information (WarWithin+)
                let count = chunk_info.size / 16; // Each entry is 16 bytes (4 u32s)
                for _ in 0..count {
                    root.portal_extras.push(MopeEntry::read(reader)?);
                }
            }
            "MOLV" => {
                // Read light extensions (Shadowlands+)
                let count = chunk_info.size / 100; // Each entry is 100 bytes
                for _ in 0..count {
                    root.light_extensions.push(MolvEntry::read(reader)?);
                }
            }
            "MODI" => {
                // Read doodad file IDs (Battle for Azeroth+)
                let count = chunk_info.size / 4; // Each ID is 4 bytes (u32)
                for _ in 0..count {
                    root.doodad_ids.push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            "MOM3" => {
                // Read new materials (WarWithin+)
                // Structure is variable, read as opaque data for now
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                root.new_materials.push(Mom3Entry { data });
            }
            "MOMO" => {
                // Alpha version container chunk (version 14 only). Preserve its
                // payload verbatim; there is no typed structure for it.
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                root.raw_extra_chunks.push(("MOMO".to_string(), data));
            }
            "MNLD" => {
                // Pinned count equals size / 0xb8; each record is opaque
                // except the image FileDataID consumed at +0x64 by MNLR.
                let count = chunk_info.size as usize / WMO_MNLD_RECORD_SIZE;
                for _ in 0..count {
                    let mut raw = [0u8; WMO_MNLD_RECORD_SIZE];
                    reader.read_exact(&mut raw)?;
                    root.node_layers.push(WmoNodeLayerRecord { raw });
                }
            }
            "GFID" => {
                // Read group file IDs (modern WoW versions)
                let count = chunk_info.size / 4; // Each ID is 4 bytes (u32)
                for _ in 0..count {
                    root.group_file_ids
                        .push(BinReaderExt::read_le(&mut *reader)?);
                }
            }
            _ => {
                // Preserve unknown/unimplemented chunks verbatim for lossless round-trips.
                let mut data = vec![0u8; chunk_info.size as usize];
                reader.read_exact(&mut data)?;
                let id = canonical_chunk_id(chunk_info.id);
                root.raw_extra_chunks.push((id, data));
            }
        }
    }

    Ok(root)
}

#[cfg(test)]
mod tests {
    use super::normalize_bgra;

    #[test]
    fn converts_bgra_material_colors_to_rgba() {
        let color = normalize_bgra([0, 77, 173, 255]);
        assert!((color[0] - 173.0 / 255.0).abs() < 1e-6);
        assert!((color[1] - 77.0 / 255.0).abs() < 1e-6);
        assert_eq!(color[2], 0.0);
        assert_eq!(color[3], 1.0);
    }
}

#[cfg(test)]
mod mocv_adjustment_tests {
    use super::apply_wmo_mocv_color_adjustment;
    use crate::chunks::MocvEntry;

    #[test]
    fn applies_pinned_part2_color_and_alpha_adjustment() {
        let mut colors = [MocvEntry {
            b: 0xAD,
            g: 0xAA,
            r: 0xAC,
            a: 0x99,
        }];
        apply_wmo_mocv_color_adjustment(&mut colors, 0x01, [0x2B, 0x20, 0x20, 0xFF], 0, 0);
        assert_eq!(colors[0].b, 255);
        assert_eq!(colors[0].g, 255);
        assert_eq!(colors[0].r, 255);
        assert_eq!(colors[0].a, 0);
    }

    #[test]
    fn applies_pinned_part1_split_and_ambient_flag() {
        let mut colors = [MocvEntry {
            b: 173,
            g: 170,
            r: 172,
            a: 0,
        }];
        apply_wmo_mocv_color_adjustment(&mut colors, 0x01, [43, 32, 32, 255], 0, 1);
        assert_eq!(colors[0].b, 65);
        assert_eq!(colors[0].g, 69);
        assert_eq!(colors[0].r, 70);
        assert_eq!(colors[0].a, 0);

        let mut zero_ambient = [MocvEntry {
            b: 200,
            g: 160,
            r: 120,
            a: 0,
        }];
        apply_wmo_mocv_color_adjustment(&mut zero_ambient, 0x03, [255, 255, 255, 255], 0, 1);
        assert_eq!(zero_ambient[0].b, 100);
        assert_eq!(zero_ambient[0].g, 80);
        assert_eq!(zero_ambient[0].r, 60);
    }

    #[test]
    fn applies_pinned_alpha_only_exterior_branch() {
        let mut colors = [MocvEntry {
            b: 10,
            g: 20,
            r: 30,
            a: 40,
        }];
        apply_wmo_mocv_color_adjustment(&mut colors, 0x08, [1, 2, 3, 4], 0x08, 0);
        assert_eq!(
            [colors[0].b, colors[0].g, colors[0].r, colors[0].a],
            [10, 20, 30, 255]
        );
        let mut interior = colors;
        apply_wmo_mocv_color_adjustment(&mut interior, 0x08, [1, 2, 3, 4], 0, 0);
        assert_eq!(interior[0].a, 0);
        assert_eq!([interior[0].b, interior[0].g, interior[0].r], [10, 20, 30]);
    }
}

#[cfg(test)]
mod resolved_material_flag_tests {
    use super::ResolvedWmoMaterial;

    #[test]
    fn resolved_material_flag_helpers_match_momt_bits() {
        let mut material = ResolvedWmoMaterial {
            texture_name: None,
            texture_file_data_ids: [0; 3],
            texture2_name: None,
            texture3_name: None,
            texture_references: [0; crate::chunks::WMO_MOMT_TEXTURE_SLOT_COUNT],
            shader_combination: None,
            shader_texture_count: 1,
            blend_mode: crate::wmo_types::WmoBlendMode::Opaque,
            unlit: false,
            two_sided: false,
            flags: 0x02 | 0x08 | 0x10 | 0x20 | 0x40,
            shader: 0,
            effective_shader: 0,
            missing_texture_references: 0,
            shader_fallback_applied: false,
            diffuse_color: [1.0; 4],
            emissive_color: [0.0; 4],
            sidn_color: [0.0; 4],
            uv_offsets: [[0.0; 2]; 2],
            layers: Vec::new(),
        };
        assert!(material.is_unfogged());
        assert!(material.is_exterior_light());
        assert!(material.is_window_light());
        assert!(material.uses_clamp_s());
        assert!(material.uses_clamp_t());
        material.flags = 0;
        assert!(!material.is_unfogged());
        assert!(!material.uses_clamp_t());
    }
}
