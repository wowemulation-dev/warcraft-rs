use std::collections::HashMap;

use binrw::BinRead;

/// Number of texture reference dwords in a 1.60.1 `MOMT` entry.
///
/// The pinned client material loader `0x141b343e0` copies dwords at
/// `+0x0c`, `+0x18`, `+0x24`, `+0x28`, `+0x2c`, `+0x30`, `+0x34`, `+0x38`,
/// and `+0x3c`, then resolves the first `shader_texture_count` entries.
pub const WMO_MOMT_TEXTURE_SLOT_COUNT: usize = 9;

/// Byte offsets of the nine `MOMT` texture reference dwords.
pub const WMO_MOMT_TEXTURE_SLOT_OFFSETS: [usize; WMO_MOMT_TEXTURE_SLOT_COUNT] =
    [0x0c, 0x18, 0x24, 0x28, 0x2c, 0x30, 0x34, 0x38, 0x3c];

/// MOMT - Materials chunk
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MomtEntry {
    pub flags: u32,
    pub shader: u32,
    pub blend_mode: u32,
    pub texture_1: u32,
    pub emissive_color: [u8; 4],
    pub frame_emissive_color: [u8; 4],
    pub texture_2: u32,
    pub diff_color: [u8; 4],
    pub ground_type: u32,
    pub texture_3: u32,
    pub color_2: u32,
    pub flags_2: u32,
    #[br(count = 16)]
    pub runtime_data: Vec<u8>,
}

impl MomtEntry {
    /// Resolve the material's blend mode.
    pub fn blend_mode_kind(&self) -> crate::wmo_types::WmoBlendMode {
        crate::wmo_types::WmoBlendMode::from_raw_or_opaque(self.blend_mode)
    }

    /// Whether lighting is disabled for this material.
    pub fn is_unlit(&self) -> bool {
        self.flags & 0x01 != 0
    }

    /// Whether this material is two-sided.
    pub fn is_two_sided(&self) -> bool {
        self.flags & 0x04 != 0
    }

    /// Whether this material suppresses scene fog (`0x02`).
    pub fn is_unfogged(&self) -> bool {
        self.flags & 0x02 != 0
    }

    /// Whether this material uses exterior lighting (`0x08`).
    pub fn is_exterior_light(&self) -> bool {
        self.flags & 0x08 != 0
    }

    /// Whether this material uses window lighting (`0x10`).
    pub fn is_window_light(&self) -> bool {
        self.flags & 0x10 != 0
    }

    /// Whether this material clamps U coordinates (`0x20`).
    pub fn uses_clamp_s(&self) -> bool {
        self.flags & 0x20 != 0
    }

    /// Whether this material clamps V coordinates (`0x40`).
    pub fn uses_clamp_t(&self) -> bool {
        self.flags & 0x40 != 0
    }

    pub fn get_texture1_index(&self, texture_offset_index_map: &HashMap<u32, u32>) -> u32 {
        texture_offset_index_map
            .get(&self.texture_1)
            .copied()
            .unwrap()
    }

    pub fn get_texture2_index(&self, texture_offset_index_map: &HashMap<u32, u32>) -> u32 {
        texture_offset_index_map
            .get(&self.texture_2)
            .copied()
            .unwrap()
    }

    pub fn get_texture3_index(&self, texture_offset_index_map: &HashMap<u32, u32>) -> u32 {
        texture_offset_index_map
            .get(&self.texture_3)
            .copied()
            .unwrap()
    }

    /// Return the raw texture reference dword for one of the nine pinned
    /// `MOMT` texture slots (`0..=8`).
    ///
    /// Slots 3..=8 overlap the legacy `color_2`, `flags_2`, and
    /// `runtime_data` fields; the 1.60.1 client consumes those dwords as
    /// additional texture references when the material shader selects more
    /// than three textures.
    #[must_use]
    pub fn texture_reference(&self, slot: usize) -> Option<u32> {
        match slot {
            0 => Some(self.texture_1),
            1 => Some(self.texture_2),
            2 => Some(self.texture_3),
            3 => Some(self.color_2),
            4 => Some(self.flags_2),
            5..=8 => {
                let start = (slot - 5) * 4;
                let bytes = self.runtime_data.get(start..start + 4)?;
                Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            }
            _ => None,
        }
    }

    /// Return all nine pinned `MOMT` texture reference dwords in client order.
    #[must_use]
    pub fn texture_references(&self) -> [u32; WMO_MOMT_TEXTURE_SLOT_COUNT] {
        let mut references = [0u32; WMO_MOMT_TEXTURE_SLOT_COUNT];
        for (slot, reference) in references.iter_mut().enumerate() {
            *reference = self.texture_reference(slot).unwrap_or(0);
        }
        references
    }

    /// Set one of the nine pinned `MOMT` texture reference dwords.
    ///
    /// Returns `false` when `slot` is out of range.
    pub fn set_texture_reference(&mut self, slot: usize, value: u32) -> bool {
        match slot {
            0 => self.texture_1 = value,
            1 => self.texture_2 = value,
            2 => self.texture_3 = value,
            3 => self.color_2 = value,
            4 => self.flags_2 = value,
            5..=8 => {
                if self.runtime_data.len() < 16 {
                    self.runtime_data.resize(16, 0);
                }
                let start = (slot - 5) * 4;
                self.runtime_data[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
            _ => return false,
        }
        true
    }
}

/// MOGN - Group names chunk
#[derive(Debug, Clone)]
pub struct Mogn {
    pub names: Vec<String>,
}

impl Mogn {
    pub fn parse(data: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        let mut names = Vec::new();
        let mut start = 0;

        for i in 0..data.len() {
            if data[i] == 0 {
                if i > start {
                    let name = String::from_utf8_lossy(&data[start..i]).into_owned();
                    names.push(name);
                }
                start = i + 1;
            }
        }

        Ok(Self { names })
    }
}

/// MOGI - Group information chunk
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MogiEntry {
    pub flags: u32,
    pub bounding_box_min: [f32; 3],
    pub bounding_box_max: [f32; 3],
    pub name_offset: i32,
}

/// MOLT - Lights chunk (48 bytes per entry)
///
/// On-disk layout matches SMOLight from BN/wiki:
///   +0x00 type (u8), +0x01 atten (u8), +0x02 pad (u8\[2\]),
///   +0x04 color (CImVector), +0x08 position (C3Vector),
///   +0x14 intensity (f32), +0x18 rotation (C4Quaternion),
///   +0x28 attenStart (f32), +0x2C attenEnd (f32)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MoltEntry {
    pub light_type: u8,
    pub use_attenuation: u8,
    pub padding: [u8; 2],
    pub color: [u8; 4],
    pub position: [f32; 3],
    pub intensity: f32,
    pub rotation: [f32; 4],
    pub attenuation_start: f32,
    pub attenuation_end: f32,
}

/// MODS - Doodad sets chunk
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct ModsEntry {
    pub name: [u8; 20],
    pub start_index: u32,
    pub count: u32,
    pub padding: u32,
}

/// MODD - Doodad definitions chunk
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct ModdEntry {
    pub name_index_and_flags: u32, // nameIndex is bits 0-23, flags are bits 24-31
    pub position: [f32; 3],        // (X, Z, -Y)
    pub orientation: [f32; 4],     // Quaternion (X, Y, Z, W)
    pub scale: f32,
    pub color: [u8; 4], // (B, G, R, A)
}

impl ModdEntry {
    /// Extract the name index (bits 0-23)
    pub fn name_index(&self) -> u32 {
        self.name_index_and_flags & 0x00FFFFFF
    }

    /// Check if accepts projected textures (bit 24)
    pub fn accepts_proj_tex(&self) -> bool {
        (self.name_index_and_flags & 0x01000000) != 0
    }

    /// Check if uses interior lighting (bit 25)
    pub fn uses_interior_lighting(&self) -> bool {
        (self.name_index_and_flags & 0x02000000) != 0
    }
}

/// MFOG - Fog chunk
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MfogEntry {
    pub flags: u32,
    pub position: [f32; 3],
    pub smaller_radius: f32,
    pub larger_radius: f32,
    pub fog_end: f32,
    pub fog_start_scalar: f32,
    pub fog_color: [u8; 4],
    pub uw_fog_end: f32,
    pub uw_fog_start_scalar: f32,
    pub uw_fog_color: [u8; 4],
}

/// MFOB - 140-byte 1.60.1 fog volume record.
///
/// The first 96 bytes hold six clipping planes; `range` is the value at
/// `+0x60`. A 24-byte fog parameter block begins at `+0x64` (the offset
/// passed by the client callback `0x141bb5470`), and the fog filter index
/// is the `u16` at `+0x80`. The remaining bytes are preserved verbatim.
#[derive(Debug, Clone, PartialEq, BinRead)]
#[br(little)]
pub struct MfobEntry {
    pub planes: [[f32; 4]; 6],
    pub range: f32,
    pub fog_end: f32,
    pub fog_start_scalar: f32,
    pub fog_color: [u8; 4],
    pub uw_fog_end: f32,
    pub uw_fog_start_scalar: f32,
    pub uw_fog_color: [u8; 4],
    pub reserved_7c: [u8; 4],
    pub fog_filter_id: u16,
    pub reserved_82: [u8; 10],
}

/// MFED - 16-byte 1.60.1 fog filter record.
///
/// The client reads the `u16` at `+0x00` as a bit index into the scene mask
/// (`scene + 0x1f0`, `bit = id & 0x3f`, `word = id >> 6`). The remaining
/// bytes are preserved verbatim.
#[derive(Debug, Clone, PartialEq, BinRead)]
#[br(little)]
pub struct MfedEntry {
    pub fog_filter_id: u16,
    pub reserved: [u8; 14],
}

/// MCVP - Convex volume planes (Cataclysm+)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct McvpEntry {
    pub plane: [f32; 4], // Ax + By + Cz + D = 0
}

// Group file chunks

/// MOPY - Material info for triangles
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MopyEntry {
    pub flags: u8,
    pub material_id: u8,
}

/// Shared pinned triangle-material table entry (`+0x298`).
///
/// The client expands each 2-byte `MOPY` record into `(material_or_ffff
/// << 16) | flags`, and accepts 4-byte `MPY2` records directly as
/// `{flags: u16, material_id: u16}`. The low 16 bits are flags and the
/// high 16 bits are the material index (or `0xffff` sentinel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoTriangleMaterial {
    pub flags: u16,
    pub material_id: u16,
}

impl WmoTriangleMaterial {
    /// Sentinel material id for collision-only/unspecified triangles.
    pub const NO_MATERIAL: u16 = 0xffff;

    /// Expand a 2-byte `MOPY` record using the pinned `0x141b373f0`
    /// transformation.
    #[must_use]
    pub const fn from_mopy(flags: u8, material_id: u8) -> Self {
        Self {
            flags: flags as u16,
            material_id: if material_id == 0xff {
                Self::NO_MATERIAL
            } else {
                material_id as u16
            },
        }
    }

    /// Expand a 4-byte `MPY2` record directly.
    #[must_use]
    pub const fn from_mpy2(flags: u16, material_id: u16) -> Self {
        Self { flags, material_id }
    }

    /// Material index, or `None` for the `0xffff` sentinel.
    #[must_use]
    pub const fn material_index(self) -> Option<usize> {
        if self.material_id == Self::NO_MATERIAL {
            None
        } else {
            Some(self.material_id as usize)
        }
    }
}

/// Source of the current pinned shared triangle-material table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoTriangleMaterialSource {
    Mopy,
    Mpy2,
}

impl WmoTriangleMaterialSource {
    /// Stable lowercase label for reports and tests.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mopy => "mopy",
            Self::Mpy2 => "mpy2",
        }
    }
}

/// MOVI - Vertex indices for triangles
pub type MoviEntry = u16; // Each index is a u16

/// MOVT - Vertex positions
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MovtEntry {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// MONR - Normals
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MonrEntry {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// MOTV - Texture coordinates
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MotvEntry {
    pub u: f32,
    pub v: f32,
}

/// MOBA - Render batches
/// Structure for WoW versions ≥ Vanilla (our supported range: 1.12.1 to 5.4.8)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MobaEntry {
    /// Bounding box for culling (bx, by, bz)
    pub bounding_box_min: [i16; 3],
    /// Bounding box for culling (tx, ty, tz)
    pub bounding_box_max: [i16; 3],
    /// Index of the first face index used in MOVI
    pub start_index: u32,
    /// Number of MOVI indices used
    pub count: u16,
    /// Index of the first vertex used in MOVT
    pub min_index: u16,
    /// Index of the last vertex used (batch includes this one)
    pub max_index: u16,
    /// Batch flags
    pub flags: u8,
    /// Material index in MOMT
    pub material_id: u8,
}

impl MobaEntry {
    /// Material index selected by the pinned dispatcher/batch rule.
    ///
    /// Batch flag `0x02` stores the material index as a `u16` at offset
    /// `+0x0a` (overlapping `bounding_box_max[2]`); otherwise byte `+0x17`
    /// (`material_id`) is used. Synthesized `MOPB` batches use flag
    /// `0x06` and the `u16` material slot.
    #[must_use]
    pub fn pinned_material_id(&self) -> u32 {
        if self.flags & 0x02 != 0 {
            u32::from(self.bounding_box_max[2] as u16)
        } else {
            u32::from(self.material_id)
        }
    }

    /// Minimum vertex index with the pinned batch flag-`0x04` high byte.
    ///
    /// The high byte is stored at record byte `0x00` (low byte of
    /// `bounding_box_min[0]`).
    #[must_use]
    pub fn pinned_min_index(&self) -> u32 {
        let low = u32::from(self.min_index);
        if self.flags & 0x04 != 0 {
            low | (u32::from((self.bounding_box_min[0] as u16) & 0x00FF) << 16)
        } else {
            low
        }
    }

    /// Maximum vertex index with the pinned batch flag-`0x04` high byte.
    ///
    /// The high byte is stored at record byte `0x01` (high byte of
    /// `bounding_box_min[0]`).
    #[must_use]
    pub fn pinned_max_index(&self) -> u32 {
        let low = u32::from(self.max_index);
        if self.flags & 0x04 != 0 {
            low | (u32::from((self.bounding_box_min[0] as u16) >> 8) << 16)
        } else {
            low
        }
    }
}

/// MOLR - Light references
pub type MolrEntry = u16; // Light index reference

/// MODR - Doodad references
pub type ModrEntry = u16; // Doodad index reference

/// MOBN - BSP tree nodes
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MobnEntry {
    pub flags: u16,
    pub neg_child: i16,
    pub pos_child: i16,
    pub n_faces: u16,
    pub face_start: u32,
    pub plane_distance: f32,
}

/// MOBR - BSP tree face indices
pub type MobrEntry = u16; // Face index

/// MOCV - Vertex colors
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MocvEntry {
    pub b: u8,
    pub g: u8,
    pub r: u8,
    pub a: u8,
}

/// MLIQ - Liquid data header (30 bytes).
#[derive(Debug, Clone, PartialEq, BinRead)]
#[br(little)]
pub struct MliqHeader {
    pub x_verts: u32,
    pub y_verts: u32,
    pub x_tiles: u32,
    pub y_tiles: u32,
    pub x_corner: f32,
    pub y_corner: f32,
    pub z_corner: f32,
    pub material_id: u16,
}

impl MliqHeader {
    /// Parse an MLIQ header from a chunk payload.
    #[must_use]
    pub fn parse_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < 30 {
            return None;
        }
        Self::read(&mut std::io::Cursor::new(&data[..30])).ok()
    }
}

/// MLIQ vertex entry
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MliqVertex {
    pub position: [f32; 3],
    pub texture_coord: [f32; 2],
}

/// MOTX - Texture names (parsed as string list)
#[derive(Debug, Clone)]
pub struct Motx {
    pub textures: Vec<String>,
    pub texture_offset_index_map: HashMap<u32, u32>,
}

impl Motx {
    pub fn parse(data: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        let mut textures = Vec::new();
        let mut start = 0;
        let mut texture_offset_index_map = HashMap::new();

        for i in 0..data.len() {
            if data[i] == 0 {
                if i > start {
                    let texture = String::from_utf8_lossy(&data[start..i]).into_owned();
                    textures.push(texture);
                    texture_offset_index_map.insert(start as u32, textures.len() as u32 - 1);
                }
                start = i + 1;
            }
        }

        Ok(Self {
            textures,
            texture_offset_index_map,
        })
    }
}

/// MOSB - Skybox name
#[derive(Debug, Clone)]
pub struct Mosb {
    pub skybox: Option<String>,
}

impl Mosb {
    pub fn parse(data: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        if data.is_empty() {
            return Ok(Self { skybox: None });
        }

        // Find null terminator
        let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
        if end > 0 {
            let skybox = String::from_utf8_lossy(&data[..end]).into_owned();
            Ok(Self {
                skybox: Some(skybox),
            })
        } else {
            Ok(Self { skybox: None })
        }
    }
}

/// MOPV - Portal vertices
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MopvEntry {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// MOPT - Portal information
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MoptEntry {
    pub start_vertex: u16,
    pub n_vertices: u16,
    pub normal: MopvEntry, // Reusing Vec3 structure
    pub distance: f32,
}

/// MOPR - Portal references
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MoprEntry {
    pub portal_index: u16,
    pub group_index: u16,
    pub side: i16,
    pub padding: u16,
}

/// MOVV - Visible block vertices
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MovvEntry {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// MOVB - Visible block list
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MovbEntry {
    pub start_vertex: u16,
    pub vertex_count: u16,
}

/// MODN - Doodad names (parsed as string list)
#[derive(Debug, Clone)]
pub struct Modn {
    pub names: Vec<String>,
}

/// MOMO - Alpha version container chunk (version 14 only)
/// Container chunk that wraps other chunks in early WoW versions
#[derive(Debug, Clone)]
pub struct MomoEntry {
    // No additional data - acts as container for other chunks
}

/// MOM3 - New materials (WarWithin+)
#[derive(Debug, Clone)]
pub struct Mom3Entry {
    // m3SI structure - defines new materials
    // Structure details may vary, treated as opaque for now
    pub data: Vec<u8>,
}

/// MOUV - UV transformations (Legion+)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MouvEntry {
    pub translation_speed: [[f32; 2]; 2], // 2 C2Vectors per material
}

impl MouvEntry {
    /// Evaluate the UV translation offsets for the two WMO texture layers at
    /// `time_ms`.
    pub fn offsets_at(&self, time_ms: f64) -> [[f32; 2]; 2] {
        let mut offsets = [[0.0_f32; 2]; 2];
        for (layer, speeds) in self.translation_speed.iter().enumerate() {
            for (axis, &speed_f32) in speeds.iter().enumerate() {
                let speed = f64::from(speed_f32);
                if speed == 0.0 {
                    continue;
                }
                let period = 1000.0 / speed.abs();
                let phase = time_ms.rem_euclid(period) / period;
                offsets[layer][axis] = if speed > 0.0 {
                    phase as f32
                } else {
                    (1.0 - phase) as f32
                };
            }
        }
        offsets
    }
}

/// MOPE - Portal extra information (WarWithin+)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MopeEntry {
    pub portal_index: u32, // index into MOPT
    pub unk1: u32,
    pub unk2: u32,
    pub unk3: u32,
}

/// MOLV - Light extensions (Shadowlands+)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MolvEntry {
    pub directions: [[f32; 4]; 6], // 6 sets of C3Vector + float value
    pub unknown: [u8; 3],
    pub molt_index: u8,
}

/// MODI - Doodad file IDs (Battle for Azeroth+)
pub type ModiEntry = u32; // Doodad ID, same count as SMOHeader.nDoodadNames

/// MOGX - Query face start (Dragonflight+)
pub type MogxEntry = u32; // Query face start index

/// MPY2 - Extended material info (Dragonflight+)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct Mpy2Entry {
    pub flags: u16,
    pub material_id: u16,
}

/// MOVX - Extended vertex indices (Shadowlands+)
/// Possible replacement for MOVI chunk allowing larger indices
pub type MovxEntry = u32; // Extended vertex index (u32 instead of u16)

/// MOQG - Query faces (Dragonflight+)
pub type MoqgEntry = u32; // Ground type values

/// GFID - Group file IDs (modern WoW versions)
pub type GfidEntry = u32; // File ID for group files

/// MORI - Triangle strip indices (optimized rendering)
pub type MoriEntry = u16; // Triangle strip index

/// MORB - Additional render batches (extended batching)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MorbEntry {
    pub start_index: u16,
    pub index_count: u16,
    pub min_index: u16,
    pub max_index: u16,
    pub flags: u8,
    pub material_id: u8,
}

/// MOTA - `C4Vector` tangent entry (four little-endian `f32` values).
///
/// The pinned dispatcher (`0x141b37541`) splits the payload into
/// `moba_count` `u16` first-index values at `+0x2f8` and the 16-byte
/// tangent array at `+0x300`.
#[derive(Debug, Clone, BinRead, PartialEq)]
#[br(little)]
pub struct MotaEntry {
    pub tangent: [f32; 4],
}

impl MotaEntry {
    /// Return the tangent as a four-component float vector.
    #[must_use]
    pub const fn to_float_tangent(&self) -> [f32; 4] {
        self.tangent
    }
}

/// MOBS - Shadow batches (24-byte layout matching MOBA)
#[derive(Debug, Clone, BinRead)]
#[br(little)]
pub struct MobsEntry {
    /// Bounding box for culling (bx, by, bz)
    pub bounding_box_min: [i16; 3],
    /// Bounding box for culling (tx, ty, tz)
    pub bounding_box_max: [i16; 3],
    /// Index of the first face index used in MOVI
    pub start_index: u32,
    /// Number of MOVI indices used
    pub count: u16,
    /// Index of the first vertex used in MOVT
    pub min_index: u16,
    /// Index of the last vertex used (batch includes this one)
    pub max_index: u16,
    /// Batch flags
    pub flags: u8,
    /// Material index in MOMT
    pub material_id: u8,
}

/// MOPB - pinned batch list (24-byte layout matching `MOBA`).
pub type MopbEntry = MobaEntry;

/// Size of one `MNLD` root record in bytes (`size / 0xb8`).
pub const WMO_MNLD_RECORD_SIZE: usize = 0xb8;

/// `MNLD` root record (`0xb8` bytes), preserved verbatim.
///
/// The pinned group preload loop reads the image FileDataID at record
/// offset `+0x64`; the rest of the record layout is not yet decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoNodeLayerRecord {
    pub raw: [u8; WMO_MNLD_RECORD_SIZE],
}

impl WmoNodeLayerRecord {
    /// Image FileDataID at `MNLD + 0x64`.
    #[must_use]
    pub fn image_file_data_id(&self) -> u32 {
        u32::from_le_bytes([
            self.raw[0x64],
            self.raw[0x65],
            self.raw[0x66],
            self.raw[0x67],
        ])
    }
}

/// MLSP/MLSO/MLSS/MLSK - pinned 8-byte records (`size >> 3` entries).
pub type WmoGroupPairRecord = [u8; 8];

/// MOLP - pinned 44-byte records (`size / 0x2c` entries).
pub type WmoGroupMolpRecord = [u8; 44];

/// MOLS - pinned 56-byte records (`size / 56` entries).
pub type WmoGroupMolsRecord = [u8; 56];

/// MOP2 - pinned 96-byte records (`size / 0x60` entries).
pub type WmoGroupMop2Record = [u8; 96];

/// MOPL - pinned 16-byte records (`size >> 4` entries).
pub type WmoGroupMoplRecord = [u8; 16];

/// MOS2 - pinned 108-byte records (`size / 0x6c` entries).
pub type WmoGroupMos2Record = [u8; 108];

/// MBVH - pinned 32-byte bounding-volume hierarchy nodes.
pub type WmoGroupBvhNode = [u8; 32];

/// MBVH - pinned candidate bounding-volume hierarchy (`CBH1`, version 4).
///
/// Header payload layout from `0x141b36bf2`: magic at `+0x00`, version at
/// `+0x04` (`4`), node count at `+0x08`, reserved/unknown word at `+0x0c`,
/// two `f32[3]` bounds at `+0x10` and `+0x1c`, node array at `+0x28`.
/// Each node is 32 bytes and the chunk size must equal `count * 0x20 + 0x28`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoGroupBvh {
    pub magic: u32,
    pub version: u32,
    pub count: u32,
    pub reserved: u32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub nodes: Vec<WmoGroupBvhNode>,
}

impl WmoGroupBvh {
    /// Pinned `MBVH` header AABB (`+0x10` minimum, `+0x1c` maximum).
    #[must_use]
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        (self.bounds_min, self.bounds_max)
    }

    /// Number of 32-byte hierarchy nodes stored after the `0x28` header.
    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Inclusive point-in-bounds test using the pinned `MBVH` header AABB.
    #[must_use]
    pub fn contains_point(&self, point: [f32; 3]) -> bool {
        (0..3).all(|axis| {
            point[axis] >= self.bounds_min[axis] && point[axis] <= self.bounds_max[axis]
        })
    }

    /// Concatenated 32-byte hierarchy nodes in on-disk order.
    #[must_use]
    pub fn node_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.nodes.len() * 32);
        for node in &self.nodes {
            bytes.extend_from_slice(node);
        }
        bytes
    }

    /// Pinned `0x60`-byte MapMem block descriptor values derived from the
    /// `MBVH` payload (`+0x28 = 1`, `+0x2c = count`, bounds at `+0x40`/
    /// `+0x50`, node byte length `count * 0x20`).
    #[must_use]
    pub fn pinned_block_descriptor(&self) -> WmoBvhBlockDescriptor {
        WmoBvhBlockDescriptor {
            flags: 1,
            node_count: self.count,
            bounds_min: self.bounds_min,
            bounds_max: self.bounds_max,
            node_bytes_len: self.nodes.len() * 32,
        }
    }

    /// Slab ray/AABB interval against the pinned `MBVH` header bounds.
    #[must_use]
    pub fn ray_interval(&self, origin: [f32; 3], direction: [f32; 3]) -> Option<(f32, f32)> {
        ray_aabb_interval(origin, direction, self.bounds_min, self.bounds_max)
    }

    /// Whether a ray intersects the pinned `MBVH` header bounds.
    #[must_use]
    pub fn intersects_ray(&self, origin: [f32; 3], direction: [f32; 3]) -> bool {
        self.ray_interval(origin, direction).is_some()
    }
}

/// MapMem/Gx block descriptor values derived from a pinned `MBVH` payload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoBvhBlockDescriptor {
    /// Client block flag word at `+0x28` (always `1` from the dispatcher).
    pub flags: u32,
    /// Node count at `+0x2c`.
    pub node_count: u32,
    /// Header bounds minimum at `+0x40`.
    pub bounds_min: [f32; 3],
    /// Header bounds maximum at `+0x50`.
    pub bounds_max: [f32; 3],
    /// Uploaded node byte length (`node_count * 0x20`).
    pub node_bytes_len: usize,
}

/// Slab ray/AABB intersection interval over inclusive bounds.
///
/// Returns `(t_enter, t_exit)` when the ray intersects the box; parallel
/// axes miss when the origin lies outside the corresponding slab.
#[must_use]
pub fn ray_aabb_interval(
    origin: [f32; 3],
    direction: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
) -> Option<(f32, f32)> {
    let mut t_enter = f32::NEG_INFINITY;
    let mut t_exit = f32::INFINITY;
    for axis in 0..3 {
        let o = origin[axis];
        let d = direction[axis];
        if d.abs() <= f32::EPSILON {
            if o < min[axis] || o > max[axis] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t1 = (min[axis] - o) * inv;
        let mut t2 = (max[axis] - o) * inv;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_enter = t_enter.max(t1);
        t_exit = t_exit.min(t2);
        if t_enter > t_exit {
            return None;
        }
    }
    if t_exit < 0.0 {
        return None;
    }
    Some((t_enter, t_exit))
}

/// Whether a ray intersects inclusive bounds using the slab interval.
#[must_use]
pub fn ray_intersects_aabb(
    origin: [f32; 3],
    direction: [f32; 3],
    min: [f32; 3],
    max: [f32; 3],
) -> bool {
    ray_aabb_interval(origin, direction, min, max).is_some()
}

impl Modn {
    pub fn parse(data: &[u8]) -> Result<Self, Box<dyn std::error::Error>> {
        let mut names = Vec::new();
        let mut start = 0;

        for i in 0..data.len() {
            if data[i] == 0 {
                if i > start {
                    let name = String::from_utf8(data[start..i].to_vec())?;
                    names.push(name);
                }
                start = i + 1;
            }
        }

        Ok(Self { names })
    }
}

#[cfg(test)]
mod tests {
    use super::MomtEntry;

    #[test]
    fn momt_flag_helpers_decode_lighting_fog_and_clamp_bits() {
        let mut entry = MomtEntry {
            flags: 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40,
            shader: 0,
            blend_mode: 0,
            texture_1: 0,
            emissive_color: [0; 4],
            frame_emissive_color: [0; 4],
            texture_2: 0,
            diff_color: [0; 4],
            ground_type: 0,
            texture_3: 0,
            color_2: 0,
            flags_2: 0,
            runtime_data: vec![0; 16],
        };
        assert!(entry.is_unlit());
        assert!(entry.is_unfogged());
        assert!(entry.is_two_sided());
        assert!(entry.is_exterior_light());
        assert!(entry.is_window_light());
        assert!(entry.uses_clamp_s());
        assert!(entry.uses_clamp_t());
        entry.flags = 0;
        assert!(!entry.is_unfogged());
        assert!(!entry.is_exterior_light());
        assert!(!entry.is_window_light());
        assert!(!entry.uses_clamp_s());
        assert!(!entry.uses_clamp_t());
    }
}
