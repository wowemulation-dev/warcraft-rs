use std::collections::HashMap;

use crate::types::{BoundingBox, Color, Vec3};
use crate::version::WmoVersion;
use crate::wmo_group_types::WmoGroupFlags;
use bitflags::bitflags;

/// Represents a WMO root file
#[derive(Debug)]
pub struct WmoRoot {
    /// WMO version
    pub version: WmoVersion,

    /// List of materials
    pub materials: Vec<WmoMaterial>,

    /// List of groups
    pub groups: Vec<WmoGroupInfo>,

    /// List of portals
    pub portals: Vec<WmoPortal>,

    /// List of portal references
    pub portal_references: Vec<WmoPortalReference>,

    /// List of visible block lists
    pub visible_block_lists: Vec<Vec<u16>>,

    /// List of lights
    pub lights: Vec<WmoLight>,

    /// List of doodad definitions
    pub doodad_defs: Vec<WmoDoodadDef>,

    /// List of doodad sets
    pub doodad_sets: Vec<WmoDoodadSet>,

    /// Global bounding box
    pub bounding_box: BoundingBox,

    /// List of textures
    pub textures: Vec<String>,

    /// Map of texture offsets to indices in the textures vector
    pub texture_offset_index_map: HashMap<u32, u32>,

    /// Doodad filenames from MODN
    pub doodad_names: Vec<String>,

    /// Byte offsets of the strings in MODN, aligned with `doodad_names`
    pub doodad_name_offsets: Vec<u32>,

    /// Visible block vertices from MOVV
    pub visible_block_vertices: Vec<Vec3>,

    /// Visible block entries from MOVB
    pub visible_block_blocks: Vec<(u16, u16)>,

    /// FOG definitions from MFOG
    pub fogs: Vec<WmoFog>,

    /// Model header info
    pub header: WmoHeader,

    /// Skybox model path, if any
    pub skybox: Option<String>,

    /// Convex volume planes (Cataclysm+, transport WMOs)
    /// Contains collision geometry for advanced physics interactions
    pub convex_volume_planes: Option<WmoConvexVolumePlanes>,
}

/// WMO header information
#[derive(Debug, Clone)]
pub struct WmoHeader {
    /// Number of materials
    pub n_materials: u32,

    /// Number of groups
    pub n_groups: u32,

    /// Number of portals
    pub n_portals: u32,

    /// Number of lights
    pub n_lights: u32,

    /// Number of doodad names
    pub n_doodad_names: u32,

    /// Number of doodad defs
    pub n_doodad_defs: u32,

    /// Number of doodad sets
    pub n_doodad_sets: u32,

    /// Global WMO flags
    pub flags: WmoFlags,

    /// Ambient color
    pub ambient_color: Color,

    /// WMO area table ID
    pub wmo_id: u32,

    /// Number of LOD levels
    pub num_lod: u16,
}

bitflags! {
    /// Global WMO flags
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WmoFlags: u32 {
        /// Contains vertex colors
        const HAS_VERTEX_COLORS = 0x01;
        /// Outdoor
        const OUTDOOR = 0x02;
        /// Does not cast shadows on terrain
        const NO_TERRAIN_SHADOWS = 0x04;
        /// Contains groups with liquids
        const HAS_LIQUIDS = 0x08;
        /// Indoor map
        const INDOOR_MAP = 0x10;
        /// Contains skybox (introduced in WotLK)
        const HAS_SKYBOX = 0x20;
        /// Needs rendering during a special pass
        const SPECIAL_PASS = 0x40;
        /// Uses scene graph for rendering
        const USE_SCENE_GRAPH = 0x80;
        /// Shows minimap in outdoor
        const SHOW_MINIMAP_OUTDOOR = 0x100;
        /// Mount allowed inside this WMO
        const MOUNT_ALLOWED = 0x200;
    }
}

/// WMO blend mode mapped from the client's `EGxBlend` index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoBlendMode {
    /// Opaque
    Opaque,
    /// Alpha-key cutout
    AlphaKey,
    /// Standard alpha blending
    Alpha,
    /// Additive
    Add,
    /// Modulate
    Mod,
    /// Modulate 2x
    Mod2x,
    /// Modulate add
    ModAdd,
    /// Inverse source-alpha add
    InvSrcAlphaAdd,
    /// Inverse source-alpha opaque
    InvSrcAlphaOpaque,
    /// Source-alpha opaque
    SrcAlphaOpaque,
    /// Add without alpha weighting
    NoAlphaAdd,
    /// Constant-alpha blend
    ConstantAlpha,
    /// Screen blend
    Screen,
    /// Blend add
    BlendAdd,
}

impl WmoBlendMode {
    /// Decode the raw `MOMT.blend_mode` value.
    pub fn from_raw(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Opaque),
            1 => Some(Self::AlphaKey),
            2 => Some(Self::Alpha),
            3 => Some(Self::Add),
            4 => Some(Self::Mod),
            5 => Some(Self::Mod2x),
            6 => Some(Self::ModAdd),
            7 => Some(Self::InvSrcAlphaAdd),
            8 => Some(Self::InvSrcAlphaOpaque),
            9 => Some(Self::SrcAlphaOpaque),
            10 => Some(Self::NoAlphaAdd),
            11 => Some(Self::ConstantAlpha),
            12 => Some(Self::Screen),
            13 => Some(Self::BlendAdd),
            _ => None,
        }
    }

    /// Decode the raw value, falling back to opaque for unknown indices.
    pub fn from_raw_or_opaque(value: u32) -> Self {
        Self::from_raw(value).unwrap_or(Self::Opaque)
    }

    /// Whether this blend mode requires the transparent render pass.
    pub fn is_transparent(self) -> bool {
        !matches!(self, Self::Opaque | Self::AlphaKey)
    }

    /// Raw `EGxBlend` index for this blend mode.
    pub fn egx_index(self) -> u32 {
        match self {
            Self::Opaque => 0,
            Self::AlphaKey => 1,
            Self::Alpha => 2,
            Self::Add => 3,
            Self::Mod => 4,
            Self::Mod2x => 5,
            Self::ModAdd => 6,
            Self::InvSrcAlphaAdd => 7,
            Self::InvSrcAlphaOpaque => 8,
            Self::SrcAlphaOpaque => 9,
            Self::NoAlphaAdd => 10,
            Self::ConstantAlpha => 11,
            Self::Screen => 12,
            Self::BlendAdd => 13,
        }
    }
}

/// Represents a WMO material
#[derive(Debug, Clone)]
pub struct WmoMaterial {
    /// Material flags
    pub flags: WmoMaterialFlags,

    /// Texture 1 index in MOTX chunk
    pub shader: u32,

    /// Blend mode
    pub blend_mode: u32,

    /// Texture 1 offset in MOTX chunk
    pub texture1: u32,

    /// Emissive color
    pub emissive_color: Color,

    /// Sidn color
    pub sidn_color: Color,

    /// Framebuffer blend
    pub framebuffer_blend: Color,

    /// Texture 2 offset in MOTX chunk
    pub texture2: u32,

    /// Diffuse color
    pub diffuse_color: Color,

    /// Ground type
    pub ground_type: u32,

    /// Texture 3 offset in MOTX chunk
    pub texture3: u32,

    /// Additional color field
    pub color2: u32,

    /// Additional material flags
    pub flags2: u32,

    /// Runtime data (16 bytes on disk)
    pub runtime_data: [u8; 16],
}

bitflags! {
    /// WMO material flags
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct WmoMaterialFlags: u32 {
        /// Unlit
        const UNLIT = 0x01;
        /// Unfogged
        const UNFOGGED = 0x02;
        /// Two-sided
        const TWO_SIDED = 0x04;
        /// Exterior light
        const EXTERIOR_LIGHT = 0x08;
        /// Window light
        const WINDOW_LIGHT = 0x10;
        /// Use clamp s addressing
        const CLAMP_S = 0x20;
        /// Use clamp t addressing
        const CLAMP_T = 0x40;
        /// Unused 1
        const UNUSED1 = 0x80;
        /// Shadow batch 1
        const SHADOW_BATCH_1 = 0x100;
        /// Shadow batch 2
        const SHADOW_BATCH_2 = 0x200;
        /// Unused 2
        const UNUSED2 = 0x400;
        /// Unused 3
        const UNUSED3 = 0x800;
    }
}

impl WmoMaterial {
    /// Resolve the material's blend mode.
    pub fn blend_mode_kind(&self) -> WmoBlendMode {
        WmoBlendMode::from_raw_or_opaque(self.blend_mode)
    }

    /// Whether lighting is disabled for this material.
    pub fn is_unlit(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::UNLIT)
    }

    /// Whether this material is two-sided.
    pub fn is_two_sided(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::TWO_SIDED)
    }

    /// Whether this material suppresses scene fog (`0x02`).
    pub fn is_unfogged(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::UNFOGGED)
    }

    /// Whether this material uses exterior lighting (`0x08`).
    pub fn is_exterior_light(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::EXTERIOR_LIGHT)
    }

    /// Whether this material uses window lighting (`0x10`).
    pub fn is_window_light(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::WINDOW_LIGHT)
    }

    /// Whether this material clamps U coordinates (`0x20`).
    pub fn uses_clamp_s(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::CLAMP_S)
    }

    /// Whether this material clamps V coordinates (`0x40`).
    pub fn uses_clamp_t(&self) -> bool {
        self.flags.contains(WmoMaterialFlags::CLAMP_T)
    }

    pub fn get_texture1_index(&self, texture_offset_index_map: &HashMap<u32, u32>) -> u32 {
        texture_offset_index_map
            .get(&self.texture1)
            .copied()
            .unwrap()
    }

    pub fn get_texture2_index(&self, texture_offset_index_map: &HashMap<u32, u32>) -> u32 {
        texture_offset_index_map
            .get(&self.texture2)
            .copied()
            .unwrap()
    }

    /// Return the raw texture reference dword for one of the nine pinned
    /// `MOMT` texture slots (`0..=8`).
    ///
    /// Slots 3..=8 overlap `color2`, `flags2`, and `runtime_data`; the pinned
    /// 1.60.1 client reads those dwords as texture references for shaders
    /// whose texture count exceeds three.
    #[must_use]
    pub fn texture_reference(&self, slot: usize) -> Option<u32> {
        match slot {
            0 => Some(self.texture1),
            1 => Some(self.texture2),
            2 => Some(self.texture3),
            3 => Some(self.color2),
            4 => Some(self.flags2),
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
    pub fn texture_references(&self) -> [u32; crate::chunks::WMO_MOMT_TEXTURE_SLOT_COUNT] {
        let mut references = [0u32; crate::chunks::WMO_MOMT_TEXTURE_SLOT_COUNT];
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
            0 => self.texture1 = value,
            1 => self.texture2 = value,
            2 => self.texture3 = value,
            3 => self.color2 = value,
            4 => self.flags2 = value,
            5..=8 => {
                let start = (slot - 5) * 4;
                self.runtime_data[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
            _ => return false,
        }
        true
    }
}

/// Represents information about a WMO group
#[derive(Debug, Clone)]
pub struct WmoGroupInfo {
    /// Group flags
    pub flags: WmoGroupFlags,

    /// Bounding box
    pub bounding_box: BoundingBox,

    /// Group name (often contains a numeric index)
    pub name: String,
}

/// Represents a WMO portal
#[derive(Debug, Clone)]
pub struct WmoPortal {
    /// Portal vertices
    pub vertices: Vec<Vec3>,

    /// Normal vector
    pub normal: Vec3,
}

/// Represents a WMO portal reference
#[derive(Debug, Clone)]
pub struct WmoPortalReference {
    /// Portal index
    pub portal_index: u16,

    /// Group index
    pub group_index: u16,

    /// Side (0 or 1)
    pub side: u16,
}

/// Represents a WMO light
#[derive(Debug, Clone)]
pub struct WmoLight {
    /// Light type
    pub light_type: WmoLightType,

    /// Light position
    pub position: Vec3,

    /// Light color
    pub color: Color,

    /// Light intensity
    pub intensity: f32,

    /// Rotation quaternion (x, y, z, w) from on-disk C4Quaternion at +0x18.
    /// Used by spot and directional lights for orientation.
    pub rotation: [f32; 4],

    /// Attenuation start distance (at +0x28 on disk)
    pub attenuation_start: f32,

    /// Attenuation end distance (at +0x2C on disk)
    pub attenuation_end: f32,

    /// Use attenuation
    pub use_attenuation: bool,

    /// Additional properties based on light type
    pub properties: WmoLightProperties,
}

/// Type of WMO light
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoLightType {
    /// Omnidirectional point light
    Omni = 0,

    /// Spotlight
    Spot = 1,

    /// Directional light
    Directional = 2,

    /// Ambient light
    Ambient = 3,
}

impl WmoLightType {
    /// Convert a raw value to a WmoLightType
    pub fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Omni),
            1 => Some(Self::Spot),
            2 => Some(Self::Directional),
            3 => Some(Self::Ambient),
            // Unknown light types default to Omni
            _ => {
                // Log warning but continue with default
                tracing::warn!("Unknown light type {}, defaulting to Omni", raw);
                Some(Self::Omni)
            }
        }
    }
}

/// Additional light properties depending on light type
#[derive(Debug, Clone)]
pub enum WmoLightProperties {
    /// Omni light properties (none)
    Omni,

    /// Spotlight properties
    Spot {
        /// Direction
        direction: Vec3,

        /// Hotspot angle (inner cone)
        hotspot: f32,

        /// Falloff angle (outer cone)
        falloff: f32,
    },

    /// Directional light properties
    Directional {
        /// Direction
        direction: Vec3,
    },

    /// Ambient light properties (none)
    Ambient,
}

/// Represents a WMO doodad definition
#[derive(Debug, Clone)]
pub struct WmoDoodadDef {
    /// Doodad name offset in MODN chunk
    pub name_offset: u32,

    /// Doodad position
    pub position: Vec3,

    /// Doodad orientation as quaternion
    pub orientation: [f32; 4],

    /// Doodad scale factor
    pub scale: f32,

    /// Doodad color
    pub color: Color,

    /// Doodad set index
    pub set_index: u16,

    /// Upper 8 bits of the MODD name-index field
    pub flags: u8,
}

/// Represents a WMO doodad set
#[derive(Debug, Clone)]
pub struct WmoDoodadSet {
    /// Set name
    pub name: String,

    /// Start doodad index
    pub start_doodad: u32,

    /// Number of doodads in this set
    pub n_doodads: u32,
}

/// Represents a fog definition from MFOG (48 bytes on disk).
#[derive(Debug, Clone, PartialEq)]
pub struct WmoFog {
    /// Fog flags
    pub flags: u32,
    /// Fog position
    pub position: Vec3,
    /// Smaller radius
    pub smaller_radius: f32,
    /// Larger radius
    pub larger_radius: f32,
    /// Fog end
    pub fog_end: f32,
    /// Fog start scalar
    pub fog_start_scalar: f32,
    /// Primary fog color
    pub fog_color: [u8; 4],
    /// Underwater fog end
    pub uw_fog_end: f32,
    /// Underwater fog start scalar
    pub uw_fog_start_scalar: f32,
    /// Underwater fog color
    pub uw_fog_color: [u8; 4],
}

/// Represents a convex volume plane (MCVP chunk)
/// Added in Cataclysm for transport WMOs and world objects requiring collision
/// Based on empirical analysis: typically 496 bytes in transport WMOs
#[derive(Debug, Clone)]
pub struct WmoConvexVolumePlane {
    /// Plane normal vector
    pub normal: Vec3,

    /// Distance from origin along the normal
    pub distance: f32,

    /// Plane flags (usage unknown)
    pub flags: u32,
}

/// Container for MCVP chunk data
/// Found in Cataclysm+ WMOs, particularly transport objects like ships
#[derive(Debug, Clone)]
pub struct WmoConvexVolumePlanes {
    /// List of convex volume planes
    /// Each plane defines a clipping boundary for the WMO collision system
    pub planes: Vec<WmoConvexVolumePlane>,
}

#[cfg(test)]
mod tests {
    use super::{WmoMaterial, WmoMaterialFlags};

    #[test]
    fn wmo_material_flag_helpers_match_momt_bits() {
        let material = WmoMaterial {
            flags: WmoMaterialFlags::UNFOGGED
                | WmoMaterialFlags::EXTERIOR_LIGHT
                | WmoMaterialFlags::WINDOW_LIGHT
                | WmoMaterialFlags::CLAMP_S
                | WmoMaterialFlags::CLAMP_T,
            shader: 0,
            blend_mode: 0,
            texture1: 0,
            emissive_color: Default::default(),
            sidn_color: Default::default(),
            framebuffer_blend: Default::default(),
            texture2: 0,
            diffuse_color: Default::default(),
            ground_type: 0,
            texture3: 0,
            color2: 0,
            flags2: 0,
            runtime_data: [0; 16],
        };
        assert!(material.is_unfogged());
        assert!(material.is_exterior_light());
        assert!(material.is_window_light());
        assert!(material.uses_clamp_s());
        assert!(material.uses_clamp_t());
        assert!(!material.is_unlit());
    }
}
