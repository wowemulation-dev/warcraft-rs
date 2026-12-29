use crate::io_ext::{ReadExt, WriteExt};
use std::io::{Read, Seek, Write};

use crate::chunks::animation::M2AnimationBlock;
use crate::chunks::color_animation::M2Color;
use crate::common::{C2Vector, C3Vector, M2Array};
use crate::error::Result;
use crate::version::M2Version;

bitflags::bitflags! {
    /// Particle flags as defined in the M2 format
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct M2ParticleFlags: u32 {
        /// Particles are billboarded
        const BILLBOARDED = 0x00000008;
        /// Particles stretch based on their velocity
        const AFFECTED_BY_VELOCITY = 0x00000010;
        /// Particles rotate around their central point
        const ROTATING = 0x00000020;
        /// Particles use random texture coordinate generation
        const RANDOMIZED = 0x00000040;
        /// Particles use tiling
        const TILED = 0x00000080;
        /// ModelParticleEmitterType::Plane should be treated as ModelParticleEmitterType::Sphere
        const SPHERE_AS_SOURCE = 0x00000100;
        /// The center of the sphere should be used as the source of the particles
        const USE_SPHERE_CENTER = 0x00000200;
        /// Enable lighting for particles
        const LIGHTING = 0x00000400;
        /// Use a Z-buffer test for particles
        const ZBUFFER_TEST = 0x00000800;
        /// Use particle bounds for culling
        const BOUND_TO_EMITTER = 0x00001000;
        /// Particles follow their emitter
        const FOLLOW_EMITTER = 0x00002000;
        /// Unknown, used in the Deeprun Tram subway
        const UNKNOWN_0x4000 = 0x00004000;
        /// Unknown, used in the Deeprun Tram subway
        const UNKNOWN_0x8000 = 0x00008000;
        /// Unknown, used in the character display window
        const UNKNOWN_0x10000 = 0x00010000;
        /// Head-style particle: camera-facing quad (`0x0002_0000`).
        const HEAD_STYLE = 0x00020000;
        /// Tail-style particle: streak along velocity (`0x0004_0000`).
        const TAIL_STYLE = 0x00040000;
        /// Clamp tail-style streak length to particle age (`0x0000_0400`).
        const CLAMP_TAIL_TO_AGE = 0x00000400;
        /// Use XYZ rotation instead of just Z
        const XYZ_ROTATION = 0x00080000;
        /// Unknown, was added in WoD (6.x)
        const UNKNOWN_WOD = 0x00100000;
        /// Use physics settings for particles
        const PHYSICS = 0x00200000;
        /// Pinned on the Y axis instead of both XY
        const FIXED_Y = 0x00400000;
        /// Route through the multi-texture particle path; `texture_index`
        /// packs three 5-bit texture indices.
        const MULTI_TEXTURE = 0x10000000;
        /// Multi-texture combiner uses Modx4 instead of Modx2.
        const MULTITEX_USE_MODX4 = 0x20000000;
        /// Multi-texture combiner uses three colors instead of two.
        const MULTITEX_USE_3_COLORS = 0x40000000;
    }
}

/// Pinned particle flag values used by the Forever runtime init
/// (`0x14195aa89`): head/tail style, multi-texture routing, and combiner mode.
pub const M2_PARTICLE_HEAD_STYLE: u32 = 0x0002_0000;
/// Tail-style particle streak flag.
pub const M2_PARTICLE_TAIL_STYLE: u32 = 0x0004_0000;
/// Clamp tail-style streak length to particle age.
pub const M2_PARTICLE_CLAMP_TAIL_TO_AGE: u32 = 0x0000_0400;
/// Multi-texture particle flag; `texture_index` packs three 5-bit indices.
pub const M2_PARTICLE_MULTI_TEXTURE: u32 = 0x1000_0000;
/// Multi-texture combiner uses Modx4 instead of Modx2.
pub const M2_PARTICLE_MULTITEX_USE_MODX4: u32 = 0x2000_0000;
/// Multi-texture combiner uses three color layers instead of two.
pub const M2_PARTICLE_MULTITEX_USE_3_COLORS: u32 = 0x4000_0000;
/// Bone-shape spawn variant (`0x0100_0000`) that blends child and parent
/// bone pivots at the sampled geometry point (`0x141a199f0`).
pub const M2_PARTICLE_BONE_PARENT_BLEND: u32 = 0x0100_0000;

/// Resolve the three texture slots selected by an emitter record.
///
/// When [`M2_PARTICLE_MULTI_TEXTURE`] is set, `texture_index` is decoded as
/// three 5-bit texture indices (`bits 0..4`, `5..9`, `10..14`) as pinned by
/// `0x14195b8e6..0x14195b96e`; otherwise only slot `0` uses the direct
/// `texture_index`. Out-of-range indices become `None`.
#[must_use]
pub fn particle_texture_slots(
    flags: u32,
    texture_index: u16,
    texture_count: usize,
) -> [Option<usize>; 3] {
    let mut slots = [None; 3];
    let multi_texture = flags & M2_PARTICLE_MULTI_TEXTURE != 0;
    let raw = if multi_texture {
        [
            texture_index & 0x1f,
            (texture_index >> 5) & 0x1f,
            (texture_index >> 10) & 0x1f,
        ]
    } else {
        [texture_index, 0, 0]
    };
    let count = if multi_texture { 3 } else { 1 };
    for (slot, raw_index) in slots.iter_mut().zip(raw.iter()).take(count) {
        let index = usize::from(*raw_index);
        if index < texture_count {
            *slot = Some(index);
        }
    }
    slots
}

/// Particle emitter type enum
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M2ParticleEmitterType {
    /// Point emitter (particles spawn from a single point)
    Point = 0,
    /// Plane emitter (particles spawn within a 2D plane)
    Plane = 1,
    /// Sphere emitter (particles spawn within a 3D sphere)
    Sphere = 2,
    /// Spline emitter (particles follow a spline path)
    Spline = 3,
    /// Bone emitter (particles spawn from a bone)
    Bone = 4,
}

impl M2ParticleEmitterType {
    /// Parse from integer value
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Point),
            1 => Some(Self::Plane),
            2 => Some(Self::Sphere),
            3 => Some(Self::Spline),
            4 => Some(Self::Bone),
            _ => None,
        }
    }
}

/// Represents a particle emitter in an M2 model
#[derive(Debug, Clone)]
pub struct M2ParticleEmitter {
    /// ID for this emitter
    pub id: u32,
    /// Flags controlling particle behavior
    pub flags: M2ParticleFlags,
    /// Position of the emitter
    pub position: C3Vector,
    /// Bone to attach the emitter to
    pub bone_index: u16,
    /// Texture coordinate (for UV coordinate generation)
    pub texture_index: u16,
    /// Geometry model filename (for complex shaped emitters)
    pub model_filename: M2Array<u8>,
    /// ID of another emitter this one is linked to
    pub parent_emitter: u16,
    /// Unknown geometry value
    pub geometry_model_unknown: u16,
    /// Explicit fallback model if main one fails to load
    pub fallback_model_filename: Option<M2Array<u8>>,
    /// Blending type
    pub blending_type: u8,
    /// Emitter type
    pub emitter_type: M2ParticleEmitterType,
    /// Particle type
    pub particle_type: u8,
    /// Head or tail
    pub head_or_tail: u8,
    /// Texture file IDs (for multi-texture particles)
    pub texture_file_data_ids: Option<M2Array<u32>>,
    /// Tile coordinates in the texture(s)
    pub texture_tile_coordinates: M2Array<C2Vector>,
    /// Flag to enable encryption (WoD and later)
    pub enable_encryption: Option<u8>,
    /// Multi-texture particle blend operation
    pub multi_texture_param0: Option<[u8; 4]>,
    /// Multi-texture particle blend flags
    pub multi_texture_param1: Option<[u8; 4]>,
    /// Time to live (in seconds)
    pub lifetime: f32,
    /// Time between emissions (in seconds)
    pub emission_rate: f32,
    /// Initial emission range
    pub emission_area_length: f32,
    /// Initial emission width
    pub emission_area_width: f32,
    /// Initial emission velocity
    pub emission_velocity: f32,
    /// Minimum lifetime of a particle
    pub min_lifetime: f32,
    /// Maximum lifetime of a particle
    pub max_lifetime: f32,
    /// Minimum emission rate
    pub min_emission_rate: f32,
    /// Maximum emission rate
    pub max_emission_rate: f32,
    /// Minimum emission area length
    pub min_emission_area_length: f32,
    /// Maximum emission area length
    pub max_emission_area_length: f32,
    /// Minimum emission area width
    pub min_emission_area_width: f32,
    /// Maximum emission area width
    pub max_emission_area_width: f32,
    /// Minimum emission velocity
    pub min_emission_velocity: f32,
    /// Maximum emission velocity
    pub max_emission_velocity: f32,
    /// Position variation (jitter)
    pub position_variation: f32,
    /// Minimum position variation
    pub min_position_variation: f32,
    /// Maximum position variation
    pub max_position_variation: f32,
    /// Initial size (diameter)
    pub initial_size: f32,
    /// Minimum initial size
    pub min_initial_size: f32,
    /// Maximum initial size
    pub max_initial_size: f32,
    /// Scaling factor for size over time
    pub size_variation: f32,
    /// Minimum size variation
    pub min_size_variation: f32,
    /// Maximum size variation
    pub max_size_variation: f32,
    /// Horizontal/vertical ratio
    pub horizontal_range: f32,
    /// Minimum horizontal range
    pub min_horizontal_range: f32,
    /// Maximum horizontal range
    pub max_horizontal_range: f32,
    /// Vertical range (slowdown)
    pub vertical_range: f32,
    /// Minimum vertical range
    pub min_vertical_range: f32,
    /// Maximum vertical range
    pub max_vertical_range: f32,
    /// Gravitational acceleration
    pub gravity: f32,
    /// Minimum gravity
    pub min_gravity: f32,
    /// Maximum gravity
    pub max_gravity: f32,
    /// Initial velocity
    pub initial_velocity: f32,
    /// Minimum initial velocity
    pub min_initial_velocity: f32,
    /// Maximum initial velocity
    pub max_initial_velocity: f32,
    /// Speed variation
    pub speed_variation: f32,
    /// Minimum speed variation
    pub min_speed_variation: f32,
    /// Maximum speed variation
    pub max_speed_variation: f32,
    /// Rotational speed (for ROTATING particles)
    pub rotation_speed: f32,
    /// Minimum rotation speed
    pub min_rotation_speed: f32,
    /// Maximum rotation speed
    pub max_rotation_speed: f32,
    /// Initial rotation
    pub initial_rotation: f32,
    /// Minimum initial rotation
    pub min_initial_rotation: f32,
    /// Maximum initial rotation
    pub max_initial_rotation: f32,
    /// Mid-point color animation
    pub mid_point_color: M2Color,
    /// Color/alpha animations
    pub color_animation_speed: f32,
    /// Time when the color/alpha fade to mid values
    pub color_median_time: f32,
    /// Duration of emission
    pub lifespan_unused: f32,
    /// Zero point of emission
    pub emission_rate_unused: f32,
    /// Unknown value 1
    pub unknown_1: u32,
    /// Unknown value 2
    pub unknown_2: f32,
    /// Animation for emission speed
    pub emission_speed_animation: M2AnimationBlock<f32>,
    /// Animation for emission rate
    pub emission_rate_animation: M2AnimationBlock<f32>,
    /// Animation for emission area
    pub emission_area_animation: M2AnimationBlock<f32>,
    /// Animation for X/Y scale (for non-particle plane)
    pub xy_scale_animation: M2AnimationBlock<C2Vector>,
    /// Animation for Z scale (for non-particle plane)
    pub z_scale_animation: M2AnimationBlock<f32>,
    /// Animation for particle colors
    pub color_animation: M2AnimationBlock<M2Color>,
    /// Animation for particle transparency
    pub transparency_animation: M2AnimationBlock<f32>,
    /// Animation for particle size (diameter)
    pub size_animation: M2AnimationBlock<f32>,
    /// Animation for intensity
    pub intensity_animation: M2AnimationBlock<f32>,
    /// Animation for Z source (height)
    pub z_source_animation: M2AnimationBlock<f32>,
    /// Base initial state for particles
    pub particle_initial_state: Option<u32>,
    /// Variation for initial state
    pub particle_initial_state_variation: Option<f32>,
    /// Convergence speed for particles
    pub particle_convergence_time: Option<f32>,
    /// Physical parameters (MoP+ with PHYSICS flag)
    pub physics_parameters: Option<[f32; 5]>,
    /// ParticleColor.dbc row selector (TBC+)
    pub particle_color_index: u16,
    /// Multi-texture per-layer scale (Cata/MoP)
    pub multi_tex_scale: [i8; 2],
    /// Render priority plane
    pub priority_plane: i16,
    /// Flipbook rows
    pub texture_rows: u16,
    /// Flipbook columns
    pub texture_columns: u16,
    /// Speed variation track
    pub speed_variation_animation: M2AnimationBlock<f32>,
    /// Vertical range track
    pub vertical_range_animation: M2AnimationBlock<f32>,
    /// Horizontal range track
    pub horizontal_range_animation: M2AnimationBlock<f32>,
    /// Gravity track
    pub gravity_animation: M2AnimationBlock<f32>,
    /// Lifespan track
    pub lifespan_animation: M2AnimationBlock<f32>,
    /// Emitter enabled track
    pub enabled_in_animation: M2AnimationBlock<u8>,
    /// Lifespan variation (WotLK+)
    pub lifespan_variation: f32,
    /// Emission rate variation (WotLK+)
    pub emission_rate_variation: f32,
    /// Parametric middle of the lifespan (pre-WotLK)
    pub mid_point: f32,
    /// Start/middle/end color values (pre-WotLK)
    pub color_values: [[u8; 4]; 3],
    /// Start/middle/end scale values (pre-WotLK)
    pub scale_values: [f32; 3],
    /// Head flipbook cells (pre-WotLK)
    pub lifespan_uv_anim: [u16; 3],
    /// Head flipbook cells, second half (pre-WotLK)
    pub decay_uv_anim: [u16; 3],
    /// Tail flipbook cells (pre-WotLK)
    pub tail_uv_anim: [i16; 2],
    /// Tail flipbook cells, second half (pre-WotLK)
    pub tail_decay_uv_anim: [i16; 2],
    /// Tail length multiplier
    pub tail_length: f32,
    /// Twinkle speed
    pub twinkle_speed: f32,
    /// Twinkle percent
    pub twinkle_percent: f32,
    /// Twinkle scale range
    pub twinkle_scale: [f32; 2],
    /// Inherit velocity scale
    pub inherit_velocity_scale: f32,
    /// Drag
    pub drag: f32,
    /// Base spin (WotLK+)
    pub base_spin: f32,
    /// Base spin variation (WotLK+)
    pub base_spin_variation: f32,
    /// Spin speed (WotLK+)
    pub spin_speed: f32,
    /// Spin speed variation (WotLK+)
    pub spin_speed_variation: f32,
    /// Tumble minimum bounds
    pub tumble_min: [f32; 3],
    /// Tumble maximum bounds
    pub tumble_max: [f32; 3],
    /// Wind vector
    pub wind_vector: [f32; 3],
    /// Wind time
    pub wind_time: f32,
    /// Emitter-follow ramp values
    pub follow_speed1: f32,
    /// Emitter-follow ramp values
    pub follow_scale1: f32,
    /// Emitter-follow ramp values
    pub follow_speed2: f32,
    /// Emitter-follow ramp values
    pub follow_scale2: f32,
    /// Spline emitter path array
    pub spline_points: M2Array<C3Vector>,
    /// WotLK+ color ramp timestamps
    pub color_ramp_timestamps: M2Array<u16>,
    /// WotLK+ color ramp keys
    pub color_ramp_keys: M2Array<C3Vector>,
    /// WotLK+ alpha ramp timestamps
    pub alpha_ramp_timestamps: M2Array<u16>,
    /// WotLK+ alpha ramp keys
    pub alpha_ramp_keys: M2Array<u16>,
    /// WotLK+ scale ramp timestamps
    pub scale_ramp_timestamps: M2Array<u16>,
    /// WotLK+ scale ramp keys
    pub scale_ramp_keys: M2Array<C2Vector>,
    /// Random per-particle scale variation (WotLK+)
    pub scale_vary: C2Vector,
    /// WotLK+ head flipbook timestamps
    pub head_uv_ramp_timestamps: M2Array<u16>,
    /// WotLK+ head flipbook keys
    pub head_uv_ramp_keys: M2Array<u16>,
    /// WotLK+ tail flipbook timestamps
    pub tail_uv_ramp_timestamps: M2Array<u16>,
    /// WotLK+ tail flipbook keys
    pub tail_uv_ramp_keys: M2Array<u16>,
    /// Cata/MoP multi-texture scroll mid values (2 per extra layer)
    pub multi_tex_scroll_mid: [[u16; 2]; 2],
    /// Cata/MoP multi-texture scroll range values
    pub multi_tex_scroll_range: [[u16; 2]; 2],
}

impl Default for M2ParticleEmitter {
    fn default() -> Self {
        Self {
            id: 0,
            flags: M2ParticleFlags::empty(),
            position: C3Vector::default(),
            bone_index: 0,
            texture_index: 0,
            model_filename: M2Array::new(0, 0),
            parent_emitter: 0,
            geometry_model_unknown: 0,
            fallback_model_filename: None,
            blending_type: 0,
            emitter_type: M2ParticleEmitterType::Point,
            particle_type: 0,
            head_or_tail: 0,
            texture_file_data_ids: None,
            texture_tile_coordinates: M2Array::new(0, 0),
            enable_encryption: None,
            multi_texture_param0: None,
            multi_texture_param1: None,
            lifetime: 0.0,
            emission_rate: 0.0,
            emission_area_length: 0.0,
            emission_area_width: 0.0,
            emission_velocity: 0.0,
            min_lifetime: 0.0,
            max_lifetime: 0.0,
            min_emission_rate: 0.0,
            max_emission_rate: 0.0,
            min_emission_area_length: 0.0,
            max_emission_area_length: 0.0,
            min_emission_area_width: 0.0,
            max_emission_area_width: 0.0,
            min_emission_velocity: 0.0,
            max_emission_velocity: 0.0,
            position_variation: 0.0,
            min_position_variation: 0.0,
            max_position_variation: 0.0,
            initial_size: 0.0,
            min_initial_size: 0.0,
            max_initial_size: 0.0,
            size_variation: 0.0,
            min_size_variation: 0.0,
            max_size_variation: 0.0,
            horizontal_range: 0.0,
            min_horizontal_range: 0.0,
            max_horizontal_range: 0.0,
            vertical_range: 0.0,
            min_vertical_range: 0.0,
            max_vertical_range: 0.0,
            gravity: 0.0,
            min_gravity: 0.0,
            max_gravity: 0.0,
            initial_velocity: 0.0,
            min_initial_velocity: 0.0,
            max_initial_velocity: 0.0,
            speed_variation: 0.0,
            min_speed_variation: 0.0,
            max_speed_variation: 0.0,
            rotation_speed: 0.0,
            min_rotation_speed: 0.0,
            max_rotation_speed: 0.0,
            initial_rotation: 0.0,
            min_initial_rotation: 0.0,
            max_initial_rotation: 0.0,
            mid_point_color: M2Color::default(),
            color_animation_speed: 0.0,
            color_median_time: 0.0,
            lifespan_unused: 0.0,
            emission_rate_unused: 0.0,
            unknown_1: 0,
            unknown_2: 0.0,
            emission_speed_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            emission_rate_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            emission_area_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            xy_scale_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            z_scale_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            color_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            transparency_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            size_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            intensity_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            z_source_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            particle_initial_state: None,
            particle_initial_state_variation: None,
            particle_convergence_time: None,
            physics_parameters: None,
            particle_color_index: 0,
            multi_tex_scale: [0, 0],
            priority_plane: 0,
            texture_rows: 0,
            texture_columns: 0,
            speed_variation_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            vertical_range_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            horizontal_range_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            gravity_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            lifespan_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            enabled_in_animation: M2AnimationBlock::new(
                crate::chunks::animation::M2AnimationTrack::default(),
            ),
            lifespan_variation: 0.0,
            emission_rate_variation: 0.0,
            mid_point: 0.0,
            color_values: [[0; 4]; 3],
            scale_values: [0.0; 3],
            lifespan_uv_anim: [0; 3],
            decay_uv_anim: [0; 3],
            tail_uv_anim: [0; 2],
            tail_decay_uv_anim: [0; 2],
            tail_length: 0.0,
            twinkle_speed: 0.0,
            twinkle_percent: 0.0,
            twinkle_scale: [0.0; 2],
            inherit_velocity_scale: 0.0,
            drag: 0.0,
            base_spin: 0.0,
            base_spin_variation: 0.0,
            spin_speed: 0.0,
            spin_speed_variation: 0.0,
            tumble_min: [0.0; 3],
            tumble_max: [0.0; 3],
            wind_vector: [0.0; 3],
            wind_time: 0.0,
            follow_speed1: 0.0,
            follow_scale1: 0.0,
            follow_speed2: 0.0,
            follow_scale2: 0.0,
            spline_points: M2Array::new(0, 0),
            color_ramp_timestamps: M2Array::new(0, 0),
            color_ramp_keys: M2Array::new(0, 0),
            alpha_ramp_timestamps: M2Array::new(0, 0),
            alpha_ramp_keys: M2Array::new(0, 0),
            scale_ramp_timestamps: M2Array::new(0, 0),
            scale_ramp_keys: M2Array::new(0, 0),
            scale_vary: C2Vector { x: 0.0, y: 0.0 },
            head_uv_ramp_timestamps: M2Array::new(0, 0),
            head_uv_ramp_keys: M2Array::new(0, 0),
            tail_uv_ramp_timestamps: M2Array::new(0, 0),
            tail_uv_ramp_keys: M2Array::new(0, 0),
            multi_tex_scroll_mid: [[0; 2]; 2],
            multi_tex_scroll_range: [[0; 2]; 2],
        }
    }
}

impl M2ParticleEmitter {
    /// Parse a particle emitter from a reader based on the M2 version.
    ///
    /// Layouts follow the pre-6.x record shapes:
    /// - Vanilla (<260): wide u16 blending/emitter header, single spin.
    /// - TBC (260..263): byte blending/emitter + ParticleColor index.
    /// - WotLK (264..271): FBlock ramps and four spin fields.
    /// - Cataclysm/MoP (>=272): packed multi-texture fields + scroll tail.
    #[allow(clippy::field_reassign_with_default)]
    pub fn parse<R: Read + Seek>(reader: &mut R, version: u32) -> Result<Self> {
        let mut emitter = Self::default();

        emitter.id = reader.read_u32_le()?;
        emitter.flags = M2ParticleFlags::from_bits_retain(reader.read_u32_le()?);
        emitter.position = C3Vector::parse(reader)?;
        emitter.bone_index = reader.read_u16_le()?;
        emitter.texture_index = reader.read_u16_le()?;
        emitter.model_filename = M2Array::<u8>::parse(reader)?;
        let recursion_filename = M2Array::<u8>::parse(reader)?;
        emitter.fallback_model_filename = Some(recursion_filename);

        if version < 260 {
            emitter.blending_type = reader.read_u16_le()? as u8;
            let emitter_type_raw = reader.read_u16_le()?;
            emitter.emitter_type = M2ParticleEmitterType::from_u8(emitter_type_raw as u8)
                .unwrap_or(M2ParticleEmitterType::Point);
            emitter.particle_type = reader.read_u8()?;
            emitter.head_or_tail = reader.read_u8()?;
        } else if version >= 272 {
            emitter.blending_type = reader.read_u8()?;
            let emitter_type_raw = reader.read_u8()?;
            emitter.emitter_type = M2ParticleEmitterType::from_u8(emitter_type_raw)
                .unwrap_or(M2ParticleEmitterType::Point);
            emitter.particle_color_index = reader.read_u16_le()?;
            emitter.multi_tex_scale = [reader.read_u8()? as i8, reader.read_u8()? as i8];
        } else {
            emitter.blending_type = reader.read_u8()?;
            let emitter_type_raw = reader.read_u8()?;
            emitter.emitter_type = M2ParticleEmitterType::from_u8(emitter_type_raw)
                .unwrap_or(M2ParticleEmitterType::Point);
            emitter.particle_color_index = reader.read_u16_le()?;
            emitter.particle_type = reader.read_u8()?;
            emitter.head_or_tail = reader.read_u8()?;
        }

        emitter.priority_plane = reader.read_i16_le()?;
        emitter.texture_rows = reader.read_u16_le()?;
        emitter.texture_columns = reader.read_u16_le()?;

        emitter.emission_speed_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.speed_variation_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.vertical_range_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.horizontal_range_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.gravity_animation = M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.lifespan_animation = M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        if version >= 264 {
            emitter.lifespan_variation = reader.read_f32_le()?;
        }
        emitter.emission_rate_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        if version >= 264 {
            emitter.emission_rate_variation = reader.read_f32_le()?;
        }
        emitter.emission_area_animation =
            M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.z_scale_animation = M2AnimationBlock::<f32>::parse_versioned(reader, version)?;
        emitter.z_source_animation = M2AnimationBlock::<f32>::parse_versioned(reader, version)?;

        if version < 264 {
            emitter.mid_point = reader.read_f32_le()?;
            for color in &mut emitter.color_values {
                reader.read_exact(color)?;
            }
            for item in &mut emitter.scale_values {
                *item = reader.read_f32_le()?;
            }
            for item in &mut emitter.lifespan_uv_anim {
                *item = reader.read_u16_le()?;
            }
            for item in &mut emitter.decay_uv_anim {
                *item = reader.read_u16_le()?;
            }
            for item in &mut emitter.tail_uv_anim {
                *item = reader.read_i16_le()?;
            }
            for item in &mut emitter.tail_decay_uv_anim {
                *item = reader.read_i16_le()?;
            }
            emitter.tail_length = reader.read_f32_le()?;
            emitter.twinkle_speed = reader.read_f32_le()?;
            emitter.twinkle_percent = reader.read_f32_le()?;
            emitter.twinkle_scale = [reader.read_f32_le()?, reader.read_f32_le()?];
            emitter.inherit_velocity_scale = reader.read_f32_le()?;
            emitter.drag = reader.read_f32_le()?;
            emitter.base_spin = reader.read_f32_le()?;
            for item in &mut emitter.tumble_min {
                *item = reader.read_f32_le()?;
            }
            for item in &mut emitter.tumble_max {
                *item = reader.read_f32_le()?;
            }
            for item in &mut emitter.wind_vector {
                *item = reader.read_f32_le()?;
            }
            emitter.wind_time = reader.read_f32_le()?;
            emitter.follow_speed1 = reader.read_f32_le()?;
            emitter.follow_scale1 = reader.read_f32_le()?;
            emitter.follow_speed2 = reader.read_f32_le()?;
            emitter.follow_scale2 = reader.read_f32_le()?;
            emitter.spline_points = M2Array::parse(reader)?;
            emitter.enabled_in_animation =
                M2AnimationBlock::<u8>::parse_versioned(reader, version)?;
        } else {
            emitter.color_ramp_timestamps = M2Array::parse(reader)?;
            emitter.color_ramp_keys = M2Array::parse(reader)?;
            emitter.alpha_ramp_timestamps = M2Array::parse(reader)?;
            emitter.alpha_ramp_keys = M2Array::parse(reader)?;
            emitter.scale_ramp_timestamps = M2Array::parse(reader)?;
            emitter.scale_ramp_keys = M2Array::parse(reader)?;
            emitter.scale_vary = C2Vector::parse(reader)?;
            emitter.head_uv_ramp_timestamps = M2Array::parse(reader)?;
            emitter.head_uv_ramp_keys = M2Array::parse(reader)?;
            emitter.tail_uv_ramp_timestamps = M2Array::parse(reader)?;
            emitter.tail_uv_ramp_keys = M2Array::parse(reader)?;
            emitter.tail_length = reader.read_f32_le()?;
            emitter.twinkle_speed = reader.read_f32_le()?;
            emitter.twinkle_percent = reader.read_f32_le()?;
            emitter.twinkle_scale = [reader.read_f32_le()?, reader.read_f32_le()?];
            emitter.inherit_velocity_scale = reader.read_f32_le()?;
            emitter.drag = reader.read_f32_le()?;
            emitter.base_spin = reader.read_f32_le()?;
            emitter.base_spin_variation = reader.read_f32_le()?;
            emitter.spin_speed = reader.read_f32_le()?;
            emitter.spin_speed_variation = reader.read_f32_le()?;
            for item in &mut emitter.tumble_min {
                *item = reader.read_f32_le()?;
            }
            for item in &mut emitter.tumble_max {
                *item = reader.read_f32_le()?;
            }
            for item in &mut emitter.wind_vector {
                *item = reader.read_f32_le()?;
            }
            emitter.wind_time = reader.read_f32_le()?;
            emitter.follow_speed1 = reader.read_f32_le()?;
            emitter.follow_scale1 = reader.read_f32_le()?;
            emitter.follow_speed2 = reader.read_f32_le()?;
            emitter.follow_scale2 = reader.read_f32_le()?;
            emitter.spline_points = M2Array::parse(reader)?;
            emitter.enabled_in_animation =
                M2AnimationBlock::<u8>::parse_versioned(reader, version)?;
            if version >= 272 {
                for pair in &mut emitter.multi_tex_scroll_mid {
                    pair[0] = reader.read_u16_le()?;
                    pair[1] = reader.read_u16_le()?;
                }
                for pair in &mut emitter.multi_tex_scroll_range {
                    pair[0] = reader.read_u16_le()?;
                    pair[1] = reader.read_u16_le()?;
                }
            }
        }

        Ok(emitter)
    }

    /// Write a particle emitter to a writer based on the M2 version
    pub fn write<W: Write>(&self, writer: &mut W, version: u32) -> Result<()> {
        writer.write_u32_le(self.id)?;
        writer.write_u32_le(self.flags.bits())?;
        self.position.write(writer)?;
        writer.write_u16_le(self.bone_index)?;
        writer.write_u16_le(self.texture_index)?;
        self.model_filename.write(writer)?;
        if let Some(ref recursion) = self.fallback_model_filename {
            recursion.write(writer)?;
        } else {
            M2Array::<u8>::new(0, 0).write(writer)?;
        }

        if version < 260 {
            writer.write_u16_le(self.blending_type as u16)?;
            writer.write_u16_le(self.emitter_type as u16)?;
            writer.write_u8(self.particle_type)?;
            writer.write_u8(self.head_or_tail)?;
        } else if version >= 272 {
            writer.write_u8(self.blending_type)?;
            writer.write_u8(self.emitter_type as u8)?;
            writer.write_u16_le(self.particle_color_index)?;
            writer.write_u8(self.multi_tex_scale[0] as u8)?;
            writer.write_u8(self.multi_tex_scale[1] as u8)?;
        } else {
            writer.write_u8(self.blending_type)?;
            writer.write_u8(self.emitter_type as u8)?;
            writer.write_u16_le(self.particle_color_index)?;
            writer.write_u8(self.particle_type)?;
            writer.write_u8(self.head_or_tail)?;
        }

        writer.write_i16_le(self.priority_plane)?;
        writer.write_u16_le(self.texture_rows)?;
        writer.write_u16_le(self.texture_columns)?;

        self.emission_speed_animation
            .write_versioned(writer, version)?;
        self.speed_variation_animation
            .write_versioned(writer, version)?;
        self.vertical_range_animation
            .write_versioned(writer, version)?;
        self.horizontal_range_animation
            .write_versioned(writer, version)?;
        self.gravity_animation.write_versioned(writer, version)?;
        self.lifespan_animation.write_versioned(writer, version)?;
        if version >= 264 {
            writer.write_f32_le(self.lifespan_variation)?;
        }
        self.emission_rate_animation
            .write_versioned(writer, version)?;
        if version >= 264 {
            writer.write_f32_le(self.emission_rate_variation)?;
        }
        self.emission_area_animation
            .write_versioned(writer, version)?;
        self.z_scale_animation.write_versioned(writer, version)?;
        self.z_source_animation.write_versioned(writer, version)?;

        if version < 264 {
            writer.write_f32_le(self.mid_point)?;
            for color in &self.color_values {
                writer.write_all(color)?;
            }
            for value in &self.scale_values {
                writer.write_f32_le(*value)?;
            }
            for value in &self.lifespan_uv_anim {
                writer.write_u16_le(*value)?;
            }
            for value in &self.decay_uv_anim {
                writer.write_u16_le(*value)?;
            }
            for value in &self.tail_uv_anim {
                writer.write_i16_le(*value)?;
            }
            for value in &self.tail_decay_uv_anim {
                writer.write_i16_le(*value)?;
            }
            writer.write_f32_le(self.tail_length)?;
            writer.write_f32_le(self.twinkle_speed)?;
            writer.write_f32_le(self.twinkle_percent)?;
            writer.write_f32_le(self.twinkle_scale[0])?;
            writer.write_f32_le(self.twinkle_scale[1])?;
            writer.write_f32_le(self.inherit_velocity_scale)?;
            writer.write_f32_le(self.drag)?;
            writer.write_f32_le(self.base_spin)?;
            for value in &self.tumble_min {
                writer.write_f32_le(*value)?;
            }
            for value in &self.tumble_max {
                writer.write_f32_le(*value)?;
            }
            for value in &self.wind_vector {
                writer.write_f32_le(*value)?;
            }
            writer.write_f32_le(self.wind_time)?;
            writer.write_f32_le(self.follow_speed1)?;
            writer.write_f32_le(self.follow_scale1)?;
            writer.write_f32_le(self.follow_speed2)?;
            writer.write_f32_le(self.follow_scale2)?;
            self.spline_points.write(writer)?;
            self.enabled_in_animation.write_versioned(writer, version)?;
        } else {
            self.color_ramp_timestamps.write(writer)?;
            self.color_ramp_keys.write(writer)?;
            self.alpha_ramp_timestamps.write(writer)?;
            self.alpha_ramp_keys.write(writer)?;
            self.scale_ramp_timestamps.write(writer)?;
            self.scale_ramp_keys.write(writer)?;
            self.scale_vary.write(writer)?;
            self.head_uv_ramp_timestamps.write(writer)?;
            self.head_uv_ramp_keys.write(writer)?;
            self.tail_uv_ramp_timestamps.write(writer)?;
            self.tail_uv_ramp_keys.write(writer)?;
            writer.write_f32_le(self.tail_length)?;
            writer.write_f32_le(self.twinkle_speed)?;
            writer.write_f32_le(self.twinkle_percent)?;
            writer.write_f32_le(self.twinkle_scale[0])?;
            writer.write_f32_le(self.twinkle_scale[1])?;
            writer.write_f32_le(self.inherit_velocity_scale)?;
            writer.write_f32_le(self.drag)?;
            writer.write_f32_le(self.base_spin)?;
            writer.write_f32_le(self.base_spin_variation)?;
            writer.write_f32_le(self.spin_speed)?;
            writer.write_f32_le(self.spin_speed_variation)?;
            for value in &self.tumble_min {
                writer.write_f32_le(*value)?;
            }
            for value in &self.tumble_max {
                writer.write_f32_le(*value)?;
            }
            for value in &self.wind_vector {
                writer.write_f32_le(*value)?;
            }
            writer.write_f32_le(self.wind_time)?;
            writer.write_f32_le(self.follow_speed1)?;
            writer.write_f32_le(self.follow_scale1)?;
            writer.write_f32_le(self.follow_speed2)?;
            writer.write_f32_le(self.follow_scale2)?;
            self.spline_points.write(writer)?;
            self.enabled_in_animation.write_versioned(writer, version)?;
            if version >= 272 {
                for pair in &self.multi_tex_scroll_mid {
                    writer.write_u16_le(pair[0])?;
                    writer.write_u16_le(pair[1])?;
                }
                for pair in &self.multi_tex_scroll_range {
                    writer.write_u16_le(pair[0])?;
                    writer.write_u16_le(pair[1])?;
                }
            }
        }

        Ok(())
    }

    /// Convert this particle emitter to a different version
    pub fn convert(&self, target_version: M2Version) -> Self {
        let mut new_emitter = self.clone();

        // Handle version-specific conversions
        if target_version >= M2Version::Legion && self.fallback_model_filename.is_none() {
            // When upgrading to Legion or later, add fallback model filename and texture file data IDs if missing
            new_emitter.fallback_model_filename = Some(M2Array::new(0, 0));
            new_emitter.texture_file_data_ids = Some(M2Array::new(0, 0));
        } else if target_version < M2Version::Legion {
            // When downgrading to pre-Legion, remove fallback model filename and texture file data IDs
            new_emitter.fallback_model_filename = None;
            new_emitter.texture_file_data_ids = None;
        }

        if target_version >= M2Version::WoD && self.enable_encryption.is_none() {
            // When upgrading to WoD or later, add encryption if missing
            new_emitter.enable_encryption = Some(0);
        } else if target_version < M2Version::WoD {
            // When downgrading to pre-WoD, remove encryption
            new_emitter.enable_encryption = None;
        }

        if target_version >= M2Version::BfA && self.multi_texture_param0.is_none() {
            // When upgrading to BfA or later, add multi-texture params if missing
            new_emitter.multi_texture_param0 = Some([0, 0, 0, 0]);
            new_emitter.multi_texture_param1 = Some([0, 0, 0, 0]);
        } else if target_version < M2Version::BfA {
            // When downgrading to pre-BfA, remove multi-texture params
            new_emitter.multi_texture_param0 = None;
            new_emitter.multi_texture_param1 = None;
        }

        if target_version >= M2Version::Legion && self.particle_initial_state.is_none() {
            // When upgrading to Legion or later, add particle state if missing
            new_emitter.particle_initial_state = Some(0);
            new_emitter.particle_initial_state_variation = Some(0.0);
            new_emitter.particle_convergence_time = Some(0.0);
        } else if target_version < M2Version::Legion {
            // When downgrading to pre-Legion, remove particle state
            new_emitter.particle_initial_state = None;
            new_emitter.particle_initial_state_variation = None;
            new_emitter.particle_convergence_time = None;
        }

        new_emitter
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_particle_emitter_flags() {
        let flags = M2ParticleFlags::BILLBOARDED | M2ParticleFlags::ROTATING;
        assert!(flags.contains(M2ParticleFlags::BILLBOARDED));
        assert!(flags.contains(M2ParticleFlags::ROTATING));
        assert!(!flags.contains(M2ParticleFlags::PHYSICS));
    }

    #[test]
    fn test_particle_emitter_parse_write_versions() {
        for version in [256u32, 260, 264, 272] {
            let emitter = M2ParticleEmitter {
                id: 0xFFFF_FFFF,
                flags: M2ParticleFlags::BILLBOARDED,
                position: C3Vector {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
                bone_index: 4,
                texture_index: 2,
                blending_type: 3,
                emitter_type: M2ParticleEmitterType::Plane,
                particle_color_index: 5,
                priority_plane: 7,
                texture_rows: 2,
                texture_columns: 3,
                multi_tex_scale: [1, 2],
                tail_length: 0.5,
                base_spin: 0.25,
                wind_time: 1.5,
                multi_tex_scroll_mid: [[0x1234, 0x2345], [0x3456, 0x4567]],
                multi_tex_scroll_range: [[1, 2], [3, 4]],
                ..Default::default()
            };

            let mut data = Vec::new();
            emitter.write(&mut data, version).unwrap();
            let mut cursor = Cursor::new(data);
            let parsed = M2ParticleEmitter::parse(&mut cursor, version).unwrap();

            assert_eq!(parsed.id, emitter.id);
            assert_eq!(parsed.bone_index, emitter.bone_index);
            assert_eq!(parsed.texture_index, emitter.texture_index);
            assert_eq!(parsed.blending_type, emitter.blending_type);
            assert_eq!(parsed.emitter_type, emitter.emitter_type);
            assert_eq!(parsed.priority_plane, emitter.priority_plane);
            assert_eq!(parsed.texture_rows, emitter.texture_rows);
            assert_eq!(parsed.texture_columns, emitter.texture_columns);
            assert_eq!(parsed.tail_length, emitter.tail_length);
            assert_eq!(parsed.base_spin, emitter.base_spin);
            assert_eq!(parsed.wind_time, emitter.wind_time);
            if version >= 272 {
                assert_eq!(parsed.multi_tex_scale, emitter.multi_tex_scale);
                assert_eq!(parsed.multi_tex_scroll_mid, emitter.multi_tex_scroll_mid);
                assert_eq!(
                    parsed.multi_tex_scroll_range,
                    emitter.multi_tex_scroll_range
                );
            }
        }
    }
}
