use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, ErrorKind, Read, Seek, SeekFrom, Write};

use crate::io_ext::ReadExt;
use std::path::Path;

use crate::chunks::animation::{M2Animation, M2AnimationBlock};
use crate::chunks::attachment::M2Attachment;
use crate::chunks::bone::M2Bone;
use crate::chunks::camera::M2Camera;
use crate::chunks::color_animation::M2ColorAnimation;
use crate::chunks::event::{M2Event, ResolvedM2EventTrack};
use crate::chunks::infrastructure::{ChunkHeader, ChunkReader};
use crate::chunks::light::M2Light;
use crate::chunks::m2_track::{M2CompQuat, M2Track, M2TrackQuat, M2TrackVec3};
use crate::chunks::material::M2Material;
use crate::chunks::particle_emitter::M2ParticleEmitter;
use crate::chunks::ribbon_emitter::M2RibbonEmitter;
use crate::chunks::texture_animation::M2TextureAnimation;
use crate::chunks::transparency_animation::M2TransparencyAnimation;
use crate::chunks::{
    AfraChunk, AnimationFileIds, BoneData, BoneFileIds, CollisionMeshData, DbocChunk, DpivChunk,
    EdgeFadeData, ExtendedParticleData, GeometryParticleIds, LightingDetails, LodData, M2Texture,
    M2Vertex, ModelAlphaData, ParentAnimationBlacklist, ParentAnimationData, ParentEventData,
    ParentSequenceBounds, ParticleGeosetData, PhysicsData, PhysicsFileDataChunk, PhysicsFileId,
    RecursiveParticleIds, SkeletonData, SkeletonFileId, SkinFileIds, TextureAnimationChunk,
    TextureFileIds, WaterfallEffect,
};
use crate::common::{M2Array, M2Parse, read_array, read_raw_bytes};
use crate::skin::{SkinFile, SkinSubmesh};
use crate::error::{M2Error, Result};
use crate::file_resolver::FileResolver;
use crate::header::{M2_MAGIC_CHUNKED, M2_MAGIC_LEGACY, M2Header, M2ModelFlags};
use crate::version::M2Version;

/// M2 format variants
#[derive(Debug, Clone)]
pub enum M2Format {
    /// Legacy MD20 format (Pre-Legion)
    Legacy(M2Model),
    /// Chunked MD21 format (Legion+)
    Chunked(M2Model),
}

/// Main M2 model structure
#[derive(Debug, Clone)]
pub struct M2Model {
    /// M2 header
    pub header: M2Header,
    /// Model name
    pub name: Option<String>,
    /// Global sequences
    pub global_sequences: Vec<u32>,
    /// Animations
    pub animations: Vec<M2Animation>,
    /// Animation lookups
    pub animation_lookup: Vec<u16>,
    /// Bones
    pub bones: Vec<M2Bone>,
    /// Key bone lookups
    pub key_bone_lookup: Vec<u16>,
    /// Vertices
    pub vertices: Vec<M2Vertex>,
    /// Textures
    pub textures: Vec<M2Texture>,
    /// Materials (render flags)
    pub materials: Vec<M2Material>,
    /// Particle emitters
    pub particle_emitters: Vec<M2ParticleEmitter>,
    /// Ribbon emitters
    pub ribbon_emitters: Vec<M2RibbonEmitter>,
    /// Texture animations
    pub texture_animations: Vec<M2TextureAnimation>,
    /// Color animations
    pub color_animations: Vec<M2ColorAnimation>,
    /// Transparency animations
    pub transparency_animations: Vec<M2TransparencyAnimation>,
    /// Events
    pub events: Vec<M2Event>,
    /// Attachments
    pub attachments: Vec<M2Attachment>,
    /// Cameras
    pub cameras: Vec<M2Camera>,
    /// Lights
    pub lights: Vec<M2Light>,
    /// Raw data for other sections
    /// This is used to preserve data that we don't fully parse yet
    pub raw_data: M2RawData,

    /// Chunked format data (Legion+ only)
    /// Contains FileDataID references for external files
    pub skin_file_ids: Option<SkinFileIds>,
    /// Animation file IDs (Legion+ only)
    pub animation_file_ids: Option<AnimationFileIds>,
    /// Texture file IDs (Legion+ only)
    pub texture_file_ids: Option<TextureFileIds>,
    /// Physics file ID (Legion+ only)
    pub physics_file_id: Option<PhysicsFileId>,
    /// Skeleton file ID (Legion+ only)
    pub skeleton_file_id: Option<SkeletonFileId>,
    /// Bone file IDs (Legion+ only)
    pub bone_file_ids: Option<BoneFileIds>,
    /// Level of detail data (Legion+ only)
    pub lod_data: Option<LodData>,

    /// Advanced rendering features (Legion+ only)
    /// Extended particle data (EXPT/EXP2 chunks)
    pub extended_particle_data: Option<ExtendedParticleData>,
    /// Parent animation blacklist (PABC chunk)
    pub parent_animation_blacklist: Option<ParentAnimationBlacklist>,
    /// Parent animation data (PADC chunk)
    pub parent_animation_data: Option<ParentAnimationData>,
    /// Waterfall effects (WFV1/WFV2/WFV3 chunks)
    pub waterfall_effect: Option<WaterfallEffect>,
    /// Edge fade rendering (EDGF chunk)
    pub edge_fade_data: Option<EdgeFadeData>,
    /// Model alpha calculations (NERF chunk)
    pub model_alpha_data: Option<ModelAlphaData>,
    /// Lighting details (DETL chunk)
    pub lighting_details: Option<LightingDetails>,
    /// Recursive particle model IDs (RPID chunk)
    pub recursive_particle_ids: Option<RecursiveParticleIds>,
    /// Geometry particle model IDs (GPID chunk)
    pub geometry_particle_ids: Option<GeometryParticleIds>,

    /// Phase 7 specialized chunks
    /// TXAC texture animation chunk
    pub texture_animation_chunk: Option<TextureAnimationChunk>,
    /// PGD1 particle geoset data
    pub particle_geoset_data: Option<ParticleGeosetData>,
    /// DBOC chunk (purpose unknown)
    pub dboc_chunk: Option<DbocChunk>,
    /// AFRA chunk (purpose unknown)
    pub afra_chunk: Option<AfraChunk>,
    /// DPIV chunk (collision mesh for player housing)
    pub dpiv_chunk: Option<DpivChunk>,
    /// PSBC chunk (parent sequence bounds)
    pub parent_sequence_bounds: Option<ParentSequenceBounds>,
    /// PEDC chunk (parent event data)
    pub parent_event_data: Option<ParentEventData>,
    /// PCOL chunk (collision mesh data)
    pub collision_mesh_data: Option<CollisionMeshData>,
    /// PFDC chunk (physics file data)
    pub physics_file_data: Option<PhysicsFileDataChunk>,
}

/// Type of animation track within a bone
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrackType {
    /// Translation (position) animation
    #[default]
    Translation,
    /// Rotation animation (quaternion)
    Rotation,
    /// Scale animation
    Scale,
}

/// Type of animation track within a particle emitter
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParticleTrackType {
    /// Emission speed animation
    #[default]
    EmissionSpeed,
    /// Speed variation animation
    SpeedVariation,
    /// Vertical range animation
    VerticalRange,
    /// Horizontal range animation
    HorizontalRange,
    /// Gravity animation
    Gravity,
    /// Lifespan animation
    Lifespan,
    /// Emission rate animation
    EmissionRate,
    /// Emission area width animation
    EmissionArea,
    /// Emission area length animation
    ZScale,
    /// Emission enabled-in track
    EnabledIn,
    /// Emission rate animation (legacy)
    EmissionRateLegacy,
    /// XY scale animation (C2Vector = 8 bytes)
    XYScale,
    /// Color animation (M2Color = 12 bytes)
    Color,
    /// Transparency animation
    Transparency,
    /// Size animation
    Size,
    /// Intensity animation
    Intensity,
    /// Z source animation
    ZSource,
    /// Spline path C3Vector array
    SplinePoints,
    /// WotLK color ramp timestamps (u16)
    ColorRampTimestamps,
    /// WotLK color ramp keys (C3Vector)
    ColorRampKeys,
    /// WotLK alpha ramp timestamps (u16)
    AlphaRampTimestamps,
    /// WotLK alpha ramp keys (u16)
    AlphaRampKeys,
    /// WotLK scale ramp timestamps (u16)
    ScaleRampTimestamps,
    /// WotLK scale ramp keys (C2Vector)
    ScaleRampKeys,
    /// WotLK head UV ramp timestamps (u16)
    HeadUvRampTimestamps,
    /// WotLK head UV ramp keys (u16)
    HeadUvRampKeys,
    /// WotLK tail UV ramp timestamps (u16)
    TailUvRampTimestamps,
    /// WotLK tail UV ramp keys (u16)
    TailUvRampKeys,
}

impl ParticleTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            ParticleTrackType::XYScale | ParticleTrackType::ScaleRampKeys => 8, // C2Vector
            ParticleTrackType::Color | ParticleTrackType::ColorRampKeys => 12,  // C3Vector
            ParticleTrackType::ColorRampTimestamps
            | ParticleTrackType::AlphaRampTimestamps
            | ParticleTrackType::ScaleRampTimestamps
            | ParticleTrackType::HeadUvRampTimestamps
            | ParticleTrackType::TailUvRampTimestamps
            | ParticleTrackType::AlphaRampKeys
            | ParticleTrackType::HeadUvRampKeys
            | ParticleTrackType::TailUvRampKeys => 2, // u16
            ParticleTrackType::EnabledIn => 1,                                  // u8
            ParticleTrackType::SplinePoints => 12,                              // C3Vector
            _ => 4,                                                             // f32
        }
    }
}

/// Type of animation track within a ribbon emitter
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RibbonTrackType {
    /// Color animation (M2Color = 12 bytes)
    #[default]
    Color,
    /// Alpha (transparency) animation
    Alpha,
    /// Height above center animation
    HeightAbove,
    /// Height below center animation
    HeightBelow,
    /// Flipbook texture slot animation (u16 = 2 bytes)
    TextureSlot,
    /// Visibility animation (u8 = 1 byte)
    Visibility,
}

impl RibbonTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            RibbonTrackType::Color => 12,      // M2Color (3 floats)
            RibbonTrackType::Alpha => 2,       // u16 fixed-point
            RibbonTrackType::TextureSlot => 2, // u16
            RibbonTrackType::Visibility => 1,  // u8
            RibbonTrackType::HeightAbove | RibbonTrackType::HeightBelow => 4, // f32
        }
    }
}

/// Type of animation track within a texture animation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextureTrackType {
    /// U coordinate translation animation
    #[default]
    TranslationU,
    /// V coordinate translation animation
    TranslationV,
    /// Rotation animation
    Rotation,
    /// U coordinate scale animation
    ScaleU,
    /// V coordinate scale animation
    ScaleV,
}

impl TextureTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            TextureTrackType::TranslationU | TextureTrackType::ScaleU => 12, // C3Vector
            TextureTrackType::Rotation => 16,                                // C4Quaternion
            _ => 4,
        }
    }
}

/// Raw animation data for a single bone track
///
/// This preserves the exact bytes from the original file for animation keyframes,
/// allowing roundtrip serialization without data loss.
#[derive(Debug, Clone, Default)]
pub struct BoneAnimationRaw {
    /// Index of the bone this track belongs to
    pub bone_index: usize,
    /// Type of animation track (translation, rotation, scale)
    pub track_type: TrackType,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (12 bytes for Vec3, 8 bytes for CompQuat)
    pub values: Vec<u8>,
    /// Raw interpolation range bytes (pre-WotLK only, 8 bytes per range)
    pub ranges: Option<Vec<u8>>,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Original file offset for ranges array (pre-WotLK only)
    pub original_ranges_offset: Option<u32>,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
    /// Per-sequence external `.anim` flags for WotLK+ nested descriptors.
    pub external_sequences: Vec<bool>,
}

/// Raw embedded skin data for a single ModelView in pre-WotLK M2 files
///
/// Pre-WotLK (versions 256-263) have skin data embedded in the M2 file.
/// Each ModelView structure (44 bytes) contains M2Arrays pointing to:
/// - indices (vertex indices into the model's vertex buffer)
/// - triangles (triangle indices)
/// - submeshes (mesh subdivision info)
/// - batches (texture unit assignments)
#[derive(Debug, Clone, Default)]
pub struct EmbeddedSkinRaw {
    /// The raw ModelView structure bytes (44 bytes)
    pub model_view: Vec<u8>,
    /// Indices data referenced by the first M2Array
    pub indices: Vec<u8>,
    /// Triangles data referenced by the second M2Array
    pub triangles: Vec<u8>,
    /// Vertex properties data (usually empty or minimal)
    pub properties: Vec<u8>,
    /// Submeshes data
    pub submeshes: Vec<u8>,
    /// Batches/texture units data
    pub batches: Vec<u8>,
    /// Original offset of the ModelView structure
    pub original_model_view_offset: u32,
    /// Original offsets for each M2Array's data
    pub original_indices_offset: u32,
    pub original_triangles_offset: u32,
    pub original_properties_offset: u32,
    pub original_submeshes_offset: u32,
    pub original_batches_offset: u32,
}

/// Raw animation data for a single particle emitter track
///
/// This preserves the exact bytes from the original file for particle animation keyframes,
/// allowing roundtrip serialization without data loss. Particle emitters have 10 different
/// animation tracks (emission speed, rate, color, etc.).
#[derive(Debug, Clone, Default)]
pub struct ParticleAnimationRaw {
    /// Index of the particle emitter this track belongs to
    pub emitter_index: usize,
    /// Type of animation track
    pub track_type: ParticleTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (size depends on track type)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Raw animation data for a single ribbon emitter track
///
/// This preserves the exact bytes from the original file for ribbon animation keyframes,
/// allowing roundtrip serialization without data loss. Ribbon emitters have 4 different
/// animation tracks (color, alpha, height_above, height_below).
#[derive(Debug, Clone, Default)]
pub struct RibbonAnimationRaw {
    /// Index of the ribbon emitter this track belongs to
    pub emitter_index: usize,
    /// Type of animation track
    pub track_type: RibbonTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (size depends on track type)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Raw animation data for a single texture animation track
///
/// This preserves the exact bytes from the original file for texture animation keyframes,
/// allowing roundtrip serialization without data loss. Texture animations have 5 different
/// animation tracks (translation_u, translation_v, rotation, scale_u, scale_v).
#[derive(Debug, Clone, Default)]
pub struct TextureAnimationRaw {
    /// Index of the texture animation this track belongs to
    pub animation_index: usize,
    /// Type of animation track
    pub track_type: TextureTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (4 bytes per value - all tracks use f32)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Type of animation track within a color animation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorTrackType {
    /// RGB color animation (M2Color = 12 bytes)
    #[default]
    Color,
    /// Alpha animation (u16 = 2 bytes)
    Alpha,
}

impl ColorTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            ColorTrackType::Color => 12, // M2Color (3 floats)
            ColorTrackType::Alpha => 2,  // u16
        }
    }
}

/// Raw animation data for a single color animation track
///
/// This preserves the exact bytes from the original file for color animation keyframes,
/// allowing roundtrip serialization without data loss. Color animations have 2 different
/// animation tracks (color RGB, alpha).
#[derive(Debug, Clone, Default)]
pub struct ColorAnimationRaw {
    /// Index of the color animation this track belongs to
    pub animation_index: usize,
    /// Type of animation track
    pub track_type: ColorTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (12 bytes for color, 2 bytes for alpha)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Type of animation track within a transparency animation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransparencyTrackType {
    /// Alpha animation (u16 = 2 bytes, normalized over 32767)
    #[default]
    Alpha,
}

impl TransparencyTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        2 // u16
    }
}

/// Raw animation data for a single transparency animation track
///
/// This preserves the exact bytes from the original file for transparency animation keyframes,
/// allowing roundtrip serialization without data loss. Transparency animations have 1
/// animation track (alpha).
#[derive(Debug, Clone, Default)]
pub struct TransparencyAnimationRaw {
    /// Index of the transparency animation this track belongs to
    pub animation_index: usize,
    /// Type of animation track
    pub track_type: TransparencyTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (2 bytes per u16 alpha value)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Raw event track data for a single event
///
/// This preserves the exact bytes from the original file for event data,
/// allowing roundtrip serialization without data loss. Events have two M2Arrays:
/// ranges (per-animation timing info) and times (u32 timestamps when event triggers).
#[derive(Debug, Clone, Default)]
pub struct EventRaw {
    /// Index of the event this track belongs to
    pub event_index: usize,
    /// Raw ranges bytes (8 bytes per range: start, end timestamps)
    pub ranges: Vec<u8>,
    /// Original file offset for ranges array
    pub original_ranges_offset: u32,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Type of animation track within an attachment
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AttachmentTrackType {
    /// Scale animation (f32 = 4 bytes)
    #[default]
    Scale,
}

impl AttachmentTrackType {
    /// Returns the size in bytes of each value for this track type
    pub fn value_size(&self) -> usize {
        4 // f32
    }
}

/// Raw animation data for a single attachment track
///
/// This preserves the exact bytes from the original file for attachment animation keyframes,
/// allowing roundtrip serialization without data loss. Attachments have 1 animation track (scale).
#[derive(Debug, Clone, Default)]
pub struct AttachmentAnimationRaw {
    /// Index of the attachment this track belongs to
    pub attachment_index: usize,
    /// Type of animation track
    pub track_type: AttachmentTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (4 bytes for f32 scale)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Type of animation track for camera structures
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraTrackType {
    /// Camera position animation (C3Vector = 12 bytes)
    #[default]
    Position,
    /// Target position animation (C3Vector = 12 bytes)
    TargetPosition,
    /// Roll animation (f32 = 4 bytes)
    Roll,
    /// Field-of-view animation (f32 = 4 bytes, Cataclysm/MoP)
    Fov,
}

impl CameraTrackType {
    /// Returns the size in bytes of a single keyframe value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            CameraTrackType::Position | CameraTrackType::TargetPosition => 12, // C3Vector
            CameraTrackType::Roll | CameraTrackType::Fov => 4,                 // f32
        }
    }
}

/// Raw animation data for a single camera track
///
/// This preserves the exact bytes from the original file for camera animation keyframes,
/// allowing roundtrip serialization without data loss. Cameras have 3 animation tracks
/// (position, target_position, roll).
#[derive(Debug, Clone, Default)]
pub struct CameraAnimationRaw {
    /// Index of the camera this track belongs to
    pub camera_index: usize,
    /// Type of animation track
    pub track_type: CameraTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (size depends on track type)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Type of animation track for light structures
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightTrackType {
    /// Ambient color animation (M2Color = 12 bytes: RGB as f32)
    #[default]
    AmbientColor,
    /// Ambient intensity animation (f32 = 4 bytes)
    AmbientIntensity,
    /// Diffuse color animation (M2Color = 12 bytes: RGB as f32)
    DiffuseColor,
    /// Diffuse intensity animation (f32 = 4 bytes)
    DiffuseIntensity,
    /// Attenuation start animation (f32 = 4 bytes)
    AttenuationStart,
    /// Attenuation end animation (f32 = 4 bytes)
    AttenuationEnd,
    /// Visibility animation (f32 = 4 bytes)
    Visibility,
}

impl LightTrackType {
    /// Returns the size in bytes of a single keyframe value for this track type
    pub fn value_size(&self) -> usize {
        match self {
            LightTrackType::AmbientColor | LightTrackType::DiffuseColor => 12, // M2Color (3 f32s)
            LightTrackType::AmbientIntensity
            | LightTrackType::DiffuseIntensity
            | LightTrackType::AttenuationStart
            | LightTrackType::AttenuationEnd
            | LightTrackType::Visibility => 4, // f32
        }
    }
}

/// Raw animation data for a single light track
///
/// This preserves the exact bytes from the original file for light animation keyframes,
/// allowing roundtrip serialization without data loss. Lights have 5 animation tracks
/// (ambient_color, diffuse_color, attenuation_start, attenuation_end, visibility).
#[derive(Debug, Clone, Default)]
pub struct LightAnimationRaw {
    /// Index of the light this track belongs to
    pub light_index: usize,
    /// Type of animation track
    pub track_type: LightTrackType,
    /// Raw interpolation range bytes (8 bytes per range: start u32 + end u32)
    pub interpolation_ranges: Vec<u8>,
    /// Raw timestamp bytes (4 bytes per timestamp)
    pub timestamps: Vec<u8>,
    /// Raw keyframe value bytes (size depends on track type)
    pub values: Vec<u8>,
    /// Original file offset for interpolation_ranges array
    pub original_ranges_offset: u32,
    /// Original file offset for timestamps array
    pub original_timestamps_offset: u32,
    /// Original file offset for values array
    pub original_values_offset: u32,
    /// Outer sequence count when WotLK+ nested track blobs are stored
    pub nested_timestamps_outer_count: u32,
    /// Outer sequence count for nested value blobs
    pub nested_values_outer_count: u32,
}

/// Raw data for sections that are not fully parsed
#[derive(Debug, Clone, Default)]
pub struct M2RawData {
    /// Playable animation lookup values (Vanilla/TBC versions <= 263)
    pub playable_animation_lookup: Vec<u16>,
    /// Raw animation keyframe data for all bone tracks
    /// Used to preserve animation data during roundtrip serialization
    pub bone_animation_data: Vec<BoneAnimationRaw>,
    /// Raw embedded skin data for pre-WotLK models (version <= 263)
    /// Empty for WotLK+ models which use external .skin files
    pub embedded_skins: Vec<EmbeddedSkinRaw>,
    /// Raw animation keyframe data for all particle emitter tracks
    /// Used to preserve particle animation data during roundtrip serialization
    pub particle_animation_data: Vec<ParticleAnimationRaw>,
    /// Raw animation keyframe data for all ribbon emitter tracks
    /// Used to preserve ribbon animation data during roundtrip serialization
    pub ribbon_animation_data: Vec<RibbonAnimationRaw>,
    /// Raw animation keyframe data for all texture animation tracks
    /// Used to preserve texture animation data during roundtrip serialization
    pub texture_animation_data: Vec<TextureAnimationRaw>,
    /// Raw animation keyframe data for all color animation tracks
    /// Used to preserve color animation data during roundtrip serialization
    pub color_animation_data: Vec<ColorAnimationRaw>,
    /// Raw animation keyframe data for all transparency animation tracks
    /// Used to preserve transparency animation data during roundtrip serialization
    pub transparency_animation_data: Vec<TransparencyAnimationRaw>,
    /// Raw event track data for all events
    /// Used to preserve event timestamp data during roundtrip serialization
    pub event_data: Vec<EventRaw>,
    /// Raw animation keyframe data for all attachment tracks
    /// Used to preserve attachment animation data during roundtrip serialization
    pub attachment_animation_data: Vec<AttachmentAnimationRaw>,
    /// Raw animation keyframe data for all camera tracks
    /// Used to preserve camera animation data during roundtrip serialization
    pub camera_animation_data: Vec<CameraAnimationRaw>,
    /// Raw animation keyframe data for all light tracks
    /// Used to preserve light animation data during roundtrip serialization
    pub light_animation_data: Vec<LightAnimationRaw>,
    /// Transparency data (the actual transparency animations, not lookups)
    pub transparency: Vec<u8>,
    /// Texture animations (legacy raw storage, being replaced by texture_animation_data)
    pub texture_animations: Vec<u8>,
    /// Color animations
    pub color_animations: Vec<u8>,
    /// Color replacements
    pub color_replacements: Vec<u8>,
    /// Render flags
    pub render_flags: Vec<u8>,
    /// Bone lookup table
    pub bone_lookup_table: Vec<u16>,
    /// Texture lookup table
    pub texture_lookup_table: Vec<u16>,
    /// Texture units
    pub texture_units: Vec<u16>,
    /// Transparency lookup table
    pub transparency_lookup_table: Vec<u16>,
    /// Texture animation lookup
    pub texture_animation_lookup: Vec<u16>,
    /// Bounding triangles
    pub bounding_triangles: Vec<u8>,
    /// Bounding vertices
    pub bounding_vertices: Vec<u8>,
    /// Bounding normals
    pub bounding_normals: Vec<u8>,
    /// Attachments
    pub attachments: Vec<u8>,
    /// Attachment lookup table
    pub attachment_lookup_table: Vec<u16>,
    /// Events
    pub events: Vec<u8>,
    /// Lights
    pub lights: Vec<u8>,
    /// Cameras
    pub cameras: Vec<u8>,
    /// Camera lookup table
    pub camera_lookup_table: Vec<u16>,
    /// Ribbon emitters (raw, for versions where we don't parse)
    pub ribbon_emitters: Vec<u8>,
    /// Particle emitters (raw, for versions where we don't parse)
    pub particle_emitters: Vec<u8>,
    /// Views data (embedded skins for pre-WotLK, raw bytes)
    pub views_data: Vec<u8>,
    /// Texture flipbooks (BC and earlier)
    pub texture_flipbooks: Option<Vec<u8>>,
    /// Blend map overrides (BC+ with specific flag)
    pub blend_map_overrides: Option<Vec<u8>>,
    /// Texture combiner combos (added in Cataclysm)
    pub texture_combiner_combos: Option<Vec<u8>>,
    /// Texture transforms (added in Legion)
    pub texture_transforms: Option<Vec<u8>>,
    /// Unrecognized MD21 container chunks preserved as `(magic, payload)`.
    ///
    /// Legacy pre-Legion MD20 files have no top-level chunk stream; this is
    /// only populated by the chunked parser.
    pub unknown_chunks: Vec<([u8; 4], Vec<u8>)>,
    /// Whether the model was parsed from an MD21 chunked container.
    pub chunked: bool,
    /// All non-MD21 top-level chunk payloads in original order, preserved
    /// verbatim for MD21 container rewrites.
    pub container_chunks: Vec<([u8; 4], Vec<u8>)>,
}

/// Parse an M2 model, automatically detecting format
pub fn parse_m2<R: Read + Seek>(reader: &mut R) -> Result<M2Format> {
    let mut magic = [0u8; 4];
    reader.read_exact(&mut magic)?;
    reader.seek(SeekFrom::Start(0))?;

    match &magic {
        magic if magic == &M2_MAGIC_LEGACY => Ok(M2Format::Legacy(M2Model::parse_legacy(reader)?)),
        magic if magic == &M2_MAGIC_CHUNKED => {
            Ok(M2Format::Chunked(M2Model::parse_chunked(reader)?))
        }
        _ => Err(M2Error::InvalidMagicBytes(magic)),
    }
}

/// Reads a WotLK+ nested `M2Array<M2Array<T>>` into a self-contained blob:
/// outer headers (8 bytes each) followed by inner data. Inner offsets are
/// stored relative to the blob start and patched to absolute offsets on write.
fn read_nested_track_raw<R: Read + Seek>(
    reader: &mut R,
    outer_count: u32,
    outer_offset: u32,
    element_size: usize,
) -> Result<Vec<u8>> {
    read_nested_track_raw_with_external(reader, outer_count, outer_offset, element_size, &[])
}

/// Reads a WotLK+ nested track blob while preserving inner descriptors for
/// external `.anim` sequences verbatim (their offsets are relative to the
/// external `.anim` file, not the M2 file).
fn read_nested_track_raw_with_external<R: Read + Seek>(
    reader: &mut R,
    outer_count: u32,
    outer_offset: u32,
    element_size: usize,
    external_sequences: &[bool],
) -> Result<Vec<u8>> {
    if outer_count == 0 || outer_offset == 0 {
        return Ok(Vec::new());
    }

    reader.seek(SeekFrom::Start(outer_offset as u64))?;
    let mut headers = Vec::with_capacity(outer_count as usize);
    for _ in 0..outer_count {
        let count = reader.read_u32_le()?;
        let offset = reader.read_u32_le()?;
        headers.push((count, offset));
    }

    let header_size = outer_count as usize * 8;
    let mut blob = vec![0u8; header_size];
    for (i, (count, offset)) in headers.into_iter().enumerate() {
        let header_pos = i * 8;
        if external_sequences.get(i).copied().unwrap_or(false) {
            // Preserve the external descriptor exactly; its offset addresses
            // the companion .anim file rather than this M2 payload.
            blob[header_pos..header_pos + 4].copy_from_slice(&count.to_le_bytes());
            blob[header_pos + 4..header_pos + 8].copy_from_slice(&offset.to_le_bytes());
            continue;
        }
        if count == 0 || offset == 0 {
            // Keep the header slot empty.
            continue;
        }
        let relative_offset = blob.len() as u32;
        blob[header_pos..header_pos + 4].copy_from_slice(&count.to_le_bytes());
        blob[header_pos + 4..header_pos + 8].copy_from_slice(&relative_offset.to_le_bytes());
        reader.seek(SeekFrom::Start(offset as u64))?;
        let data_len = count as usize * element_size;
        let start = blob.len();
        blob.resize(start + data_len, 0);
        reader.read_exact(&mut blob[start..])?;
    }

    Ok(blob)
}

/// Writes raw track bytes, patching relative nested-array inner offsets using
/// the relocation map when `nested_outer_count` is non-zero.
fn write_raw_track_bytes(
    out: &mut Vec<u8>,
    bytes: &[u8],
    original_offset: u32,
    nested_outer_count: u32,
    offset_map: &HashMap<u32, u32>,
) {
    write_raw_track_bytes_with_external(
        out,
        bytes,
        original_offset,
        nested_outer_count,
        offset_map,
        &[],
    );
}

fn write_raw_track_bytes_with_external(
    out: &mut Vec<u8>,
    bytes: &[u8],
    original_offset: u32,
    nested_outer_count: u32,
    offset_map: &HashMap<u32, u32>,
    external_sequences: &[bool],
) {
    if nested_outer_count == 0 || bytes.is_empty() {
        out.extend_from_slice(bytes);
        return;
    }

    let base = offset_map.get(&original_offset).copied().unwrap_or(0);
    let mut patched = bytes.to_vec();
    for i in 0..nested_outer_count as usize {
        if external_sequences.get(i).copied().unwrap_or(false) {
            continue;
        }
        let off_pos = i * 8 + 4;
        if off_pos + 4 > patched.len() {
            break;
        }
        let rel = u32::from_le_bytes(patched[off_pos..off_pos + 4].try_into().unwrap());
        if rel != 0 {
            patched[off_pos..off_pos + 4].copy_from_slice(&(base.wrapping_add(rel)).to_le_bytes());
        }
    }
    out.extend_from_slice(&patched);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuaternionTransform {
    None,
    FloatToCompressed,
    CompressedToFloat,
}

#[derive(Debug, Clone, Default)]
struct ConvertedTrackLayout {
    ranges: Option<Vec<u8>>,
    ranges_count: u32,
    timestamps: Vec<u8>,
    values: Vec<u8>,
    timestamps_count: u32,
    values_count: u32,
    nested_timestamps_outer_count: u32,
    nested_values_outer_count: u32,
}

fn transform_track_values(bytes: &[u8], transform: QuaternionTransform) -> Vec<u8> {
    match transform {
        QuaternionTransform::None => bytes.to_vec(),
        QuaternionTransform::FloatToCompressed => {
            let mut out = Vec::with_capacity((bytes.len() / 16) * 8);
            let (chunks, _) = bytes.as_chunks::<16>();
            for chunk in chunks {
                let x = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
                let y = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
                let z = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
                let w = f32::from_le_bytes(chunk[12..16].try_into().unwrap());
                let q = M2CompQuat::from_float_quaternion(x, y, z, w);
                out.extend_from_slice(&q.x.to_le_bytes());
                out.extend_from_slice(&q.y.to_le_bytes());
                out.extend_from_slice(&q.z.to_le_bytes());
                out.extend_from_slice(&q.w.to_le_bytes());
            }
            out
        }
        QuaternionTransform::CompressedToFloat => {
            let mut out = Vec::with_capacity((bytes.len() / 8) * 16);
            let (chunks, _) = bytes.as_chunks::<8>();
            for chunk in chunks {
                let q = M2CompQuat {
                    x: i16::from_le_bytes(chunk[0..2].try_into().unwrap()),
                    y: i16::from_le_bytes(chunk[2..4].try_into().unwrap()),
                    z: i16::from_le_bytes(chunk[4..6].try_into().unwrap()),
                    w: i16::from_le_bytes(chunk[6..8].try_into().unwrap()),
                };
                let (fx, fy, fz, fw) = q.to_float_quaternion();
                out.extend_from_slice(&fx.to_le_bytes());
                out.extend_from_slice(&fy.to_le_bytes());
                out.extend_from_slice(&fz.to_le_bytes());
                out.extend_from_slice(&fw.to_le_bytes());
            }
            out
        }
    }
}

fn decode_nested_arrays(blob: &[u8], outer_count: u32, element_size: usize) -> Vec<Vec<u8>> {
    let mut result = Vec::with_capacity(outer_count as usize);
    if blob.is_empty() || outer_count == 0 {
        return result;
    }
    for i in 0..outer_count as usize {
        let header_pos = i * 8;
        if header_pos + 8 > blob.len() {
            result.push(Vec::new());
            continue;
        }
        let count = u32::from_le_bytes(blob[header_pos..header_pos + 4].try_into().unwrap());
        let offset =
            u32::from_le_bytes(blob[header_pos + 4..header_pos + 8].try_into().unwrap()) as usize;
        if count == 0 || offset == 0 {
            result.push(Vec::new());
            continue;
        }
        let len = count as usize * element_size;
        if offset.checked_add(len).is_none_or(|end| end > blob.len()) {
            result.push(Vec::new());
            continue;
        }
        result.push(blob[offset..offset + len].to_vec());
    }
    result
}

fn encode_nested_arrays(arrays: &[Vec<u8>], element_size: usize) -> Vec<u8> {
    let header_size = arrays.len() * 8;
    let mut blob = vec![0u8; header_size];
    if element_size == 0 {
        return blob;
    }
    for (i, array) in arrays.iter().enumerate() {
        let count = array.len() / element_size;
        if count == 0 {
            continue;
        }
        let len = count * element_size;
        let rel_offset = blob.len() as u32;
        blob[i * 8..i * 8 + 4].copy_from_slice(&(count as u32).to_le_bytes());
        blob[i * 8 + 4..i * 8 + 8].copy_from_slice(&rel_offset.to_le_bytes());
        blob.extend_from_slice(&array[..len]);
    }
    blob
}

#[allow(clippy::too_many_arguments)]
fn convert_track_layout(
    source_version: u32,
    target_version: u32,
    sequence_starts: &[u32],
    num_sequences: u32,
    num_global_sequences: u32,
    global_sequence: i16,
    source_value_size: usize,
    target_value_size: usize,
    quat_transform: QuaternionTransform,
    source_ranges: &[u8],
    source_timestamps: &[u8],
    source_values: &[u8],
    nested_ts_outer: u32,
    nested_val_outer: u32,
) -> ConvertedTrackLayout {
    // Both pre-WotLK: only a value-format conversion (Vanilla quaternions)
    // can be needed; keep the flat layout and ranges intact.
    if source_version < 264 && target_version < 264 {
        let values = transform_track_values(source_values, quat_transform);
        let ranges_count = (source_ranges.len() / 8) as u32;
        return ConvertedTrackLayout {
            ranges: if source_ranges.is_empty() {
                None
            } else {
                Some(source_ranges.to_vec())
            },
            ranges_count,
            timestamps: source_timestamps.to_vec(),
            values,
            timestamps_count: (source_timestamps.len() / 4) as u32,
            values_count: if target_value_size == 0 {
                0
            } else {
                // Recompute after the conversion below.
                0
            },
            nested_timestamps_outer_count: 0,
            nested_values_outer_count: 0,
        }
        .with_value_count(target_value_size);
    }

    let is_global = global_sequence >= 0;
    let seq_count = if is_global {
        1usize
    } else {
        num_sequences as usize
    };

    let mut seq_timestamps: Vec<Vec<u8>>;
    let mut seq_values: Vec<Vec<u8>>;

    if source_version >= 264 {
        let ts_lists = decode_nested_arrays(source_timestamps, nested_ts_outer, 4);
        let val_lists =
            decode_nested_arrays(source_values, nested_val_outer, source_value_size.max(1));
        if is_global {
            seq_timestamps = vec![ts_lists.into_iter().flatten().collect()];
            seq_values = vec![val_lists.into_iter().flatten().collect()];
        } else {
            seq_timestamps = (0..seq_count)
                .map(|i| ts_lists.get(i).cloned().unwrap_or_default())
                .collect();
            seq_values = (0..seq_count)
                .map(|i| val_lists.get(i).cloned().unwrap_or_default())
                .collect();
        }
    } else if is_global {
        seq_timestamps = vec![source_timestamps.to_vec()];
        seq_values = vec![source_values.to_vec()];
    } else if source_ranges.is_empty() && !source_timestamps.is_empty() {
        // A static pre-WotLK track has one timestamp/value and no ranges.
        // WotLK+ represents it as the same single key for each sequence.
        seq_timestamps = vec![source_timestamps.to_vec(); seq_count];
        seq_values = vec![source_values.to_vec(); seq_count];
    } else {
        let pair_count = source_ranges.len() / 8;
        let ts_count = source_timestamps.len() / 4;
        let val_count = source_values
            .len()
            .checked_div(source_value_size)
            .unwrap_or(0);
        seq_timestamps = Vec::with_capacity(seq_count);
        seq_values = Vec::with_capacity(seq_count);
        for i in 0..seq_count {
            if i < pair_count {
                let start = u32::from_le_bytes(source_ranges[i * 8..i * 8 + 4].try_into().unwrap())
                    as usize;
                let end =
                    u32::from_le_bytes(source_ranges[i * 8 + 4..i * 8 + 8].try_into().unwrap())
                        as usize;
                // Ranges are inclusive [first, last] key indices.
                if start <= end && end < ts_count && end < val_count {
                    seq_timestamps.push(source_timestamps[start * 4..(end + 1) * 4].to_vec());
                    let value_end = (end + 1) * source_value_size;
                    seq_values.push(source_values[start * source_value_size..value_end].to_vec());
                } else {
                    seq_timestamps.push(Vec::new());
                    seq_values.push(Vec::new());
                }
            } else {
                seq_timestamps.push(Vec::new());
                seq_values.push(Vec::new());
            }
        }
    }

    for values in &mut seq_values {
        if quat_transform != QuaternionTransform::None {
            *values = transform_track_values(values, quat_transform);
        }
    }

    if source_version < 264 && target_version >= 264 && !is_global {
        for (i, timestamps) in seq_timestamps.iter_mut().enumerate() {
            let offset = sequence_starts.get(i).copied().unwrap_or(0);
            for timestamp in timestamps.as_chunks_mut::<4>().0 {
                let value = u32::from_le_bytes(*timestamp);
                *timestamp = value.saturating_sub(offset).to_le_bytes();
            }
        }
    }

    if target_version >= 264 {
        let outer_count = if is_global {
            1usize
        } else {
            num_sequences as usize
        };
        seq_timestamps.resize_with(outer_count, Vec::new);
        seq_values.resize_with(outer_count, Vec::new);
        let timestamps = encode_nested_arrays(&seq_timestamps, 4);
        let values = encode_nested_arrays(&seq_values, target_value_size.max(1));
        return ConvertedTrackLayout {
            ranges: None,
            ranges_count: 0,
            timestamps,
            values,
            timestamps_count: outer_count as u32,
            values_count: outer_count as u32,
            nested_timestamps_outer_count: outer_count as u32,
            nested_values_outer_count: outer_count as u32,
        };
    }

    // Target is pre-WotLK: flatten all sequences and synthesize ranges.
    let mut flat_timestamps = Vec::new();
    let mut flat_values = Vec::new();
    let mut range_pairs: Vec<(u32, u32)> = Vec::new();
    for i in 0..seq_count {
        let ts = &seq_timestamps[i];
        let vals = &seq_values[i];
        let ts_count = ts.len() / 4;
        let val_count = vals
            .len()
            .checked_div(target_value_size)
            .unwrap_or(ts_count);
        if ts_count > 0 && ts_count == val_count {
            let start = (flat_timestamps.len() / 4) as u32;
            let end = start + ts_count as u32 - 1;
            flat_timestamps.extend_from_slice(ts);
            flat_values.extend_from_slice(vals);
            range_pairs.push((start, end));
        } else {
            // An inverted range (start > end) denotes an empty sequence.
            range_pairs.push((1, 0));
        }
    }

    if !is_global {
        // Real pre-WotLK tracks reserve one extra slot per global sequence.
        range_pairs.resize(seq_count + num_global_sequences as usize, (0, 0));
    }
    let ranges = if is_global || range_pairs.is_empty() {
        None
    } else {
        let mut bytes = Vec::with_capacity(range_pairs.len() * 8);
        for (start, end) in &range_pairs {
            bytes.extend_from_slice(&start.to_le_bytes());
            bytes.extend_from_slice(&end.to_le_bytes());
        }
        Some(bytes)
    };
    let ranges_count = if is_global {
        0
    } else {
        range_pairs.len() as u32
    };
    ConvertedTrackLayout {
        ranges,
        ranges_count,
        timestamps_count: (flat_timestamps.len() / 4) as u32,
        values_count: flat_values
            .len()
            .checked_div(target_value_size)
            .unwrap_or(0) as u32,
        timestamps: flat_timestamps,
        values: flat_values,
        nested_timestamps_outer_count: 0,
        nested_values_outer_count: 0,
    }
}

impl ConvertedTrackLayout {
    fn with_value_count(mut self, target_value_size: usize) -> Self {
        if target_value_size > 0 && self.values.len().is_multiple_of(target_value_size) {
            self.values_count = (self.values.len() / target_value_size) as u32;
        }
        self
    }
}

fn apply_animation_block_layout<T: M2Parse>(
    block: &mut M2AnimationBlock<T>,
    converted: &ConvertedTrackLayout,
    source_version: u32,
    target_version: u32,
    ranges_key: Option<u32>,
) {
    if source_version >= 264 && target_version >= 264 {
        return;
    }
    if source_version < 264 && target_version < 264 {
        return;
    }
    if target_version >= 264 {
        block.track.interpolation_ranges = M2Array::new(0, 0);
        block.track.timestamps.count = converted.timestamps_count;
        block.track.values.array.count = converted.values_count;
    } else {
        block.track.timestamps.count = converted.timestamps_count;
        block.track.values.array.count = converted.values_count;
        block.track.interpolation_ranges = if converted.ranges_count > 0 {
            M2Array::new(converted.ranges_count, ranges_key.unwrap_or(0))
        } else {
            M2Array::new(0, 0)
        };
    }
}

fn apply_m2_track_layout<T>(
    track: &mut M2Track<T>,
    converted: &ConvertedTrackLayout,
    source_version: u32,
    target_version: u32,
    ranges_key: Option<u32>,
) {
    if source_version >= 264 && target_version >= 264 {
        return;
    }
    if source_version < 264 && target_version < 264 {
        return;
    }
    if target_version >= 264 {
        track.ranges = None;
        track.timestamps.count = converted.timestamps_count;
        track.values.count = converted.values_count;
    } else {
        track.timestamps.count = converted.timestamps_count;
        track.values.count = converted.values_count;
        track.ranges = if converted.ranges_count > 0 {
            Some(M2Array::new(
                converted.ranges_count,
                ranges_key.unwrap_or(0),
            ))
        } else {
            None
        };
    }
}

#[derive(Debug, Clone, Default)]
struct ConvertedEventLayout {
    ranges: Option<Vec<u8>>,
    ranges_count: u32,
    timestamps: Vec<u8>,
    timestamps_count: u32,
    nested_outer: u32,
}

#[allow(clippy::too_many_arguments)]
fn convert_event_layout(
    source_version: u32,
    target_version: u32,
    sequence_starts: &[u32],
    num_sequences: u32,
    num_global_sequences: u32,
    global_sequence: i16,
    source_ranges: &[u8],
    source_timestamps: &[u8],
    nested_ts_outer: u32,
) -> ConvertedEventLayout {
    let is_global = global_sequence >= 0;
    let seq_count = if is_global {
        1usize
    } else {
        num_sequences as usize
    };

    let mut seqs: Vec<Vec<u8>>;
    if source_version >= 264 {
        let lists = decode_nested_arrays(source_timestamps, nested_ts_outer, 4);
        if is_global {
            seqs = vec![lists.into_iter().flatten().collect()];
        } else {
            seqs = (0..seq_count)
                .map(|i| lists.get(i).cloned().unwrap_or_default())
                .collect();
        }
    } else if is_global {
        seqs = vec![source_timestamps.to_vec()];
    } else if source_ranges.is_empty() && !source_timestamps.is_empty() {
        seqs = vec![source_timestamps.to_vec(); seq_count];
    } else {
        let pair_count = source_ranges.len() / 8;
        let ts_count = source_timestamps.len() / 4;
        seqs = Vec::with_capacity(seq_count);
        for i in 0..seq_count {
            if i < pair_count {
                let start = u32::from_le_bytes(source_ranges[i * 8..i * 8 + 4].try_into().unwrap())
                    as usize;
                let end =
                    u32::from_le_bytes(source_ranges[i * 8 + 4..i * 8 + 8].try_into().unwrap())
                        as usize;
                if start <= end && end < ts_count {
                    seqs.push(source_timestamps[start * 4..(end + 1) * 4].to_vec());
                } else {
                    seqs.push(Vec::new());
                }
            } else {
                seqs.push(Vec::new());
            }
        }
    }

    if source_version < 264 && target_version >= 264 && !is_global {
        for (i, timestamps) in seqs.iter_mut().enumerate() {
            let offset = sequence_starts.get(i).copied().unwrap_or(0);
            for timestamp in timestamps.as_chunks_mut::<4>().0 {
                let value = u32::from_le_bytes(*timestamp);
                *timestamp = value.saturating_sub(offset).to_le_bytes();
            }
        }
    }

    if target_version >= 264 {
        let outer_count = if is_global {
            1usize
        } else {
            num_sequences as usize
        };
        seqs.resize_with(outer_count, Vec::new);
        return ConvertedEventLayout {
            ranges: None,
            ranges_count: 0,
            timestamps: encode_nested_arrays(&seqs, 4),
            timestamps_count: outer_count as u32,
            nested_outer: outer_count as u32,
        };
    }

    let mut flat = Vec::new();
    let mut range_pairs = Vec::new();
    for seq in &seqs {
        let count = seq.len() / 4;
        if count > 0 {
            let start = (flat.len() / 4) as u32;
            flat.extend_from_slice(seq);
            range_pairs.push((start, start + count as u32 - 1));
        } else {
            // An inverted range (start > end) denotes an empty sequence.
            range_pairs.push((1, 0));
        }
    }
    if !is_global {
        range_pairs.resize(seqs.len() + num_global_sequences as usize, (0, 0));
    }
    let ranges = if is_global || range_pairs.is_empty() {
        None
    } else {
        let mut bytes = Vec::with_capacity(range_pairs.len() * 8);
        for (start, end) in &range_pairs {
            bytes.extend_from_slice(&start.to_le_bytes());
            bytes.extend_from_slice(&end.to_le_bytes());
        }
        Some(bytes)
    };
    ConvertedEventLayout {
        ranges,
        ranges_count: if is_global {
            0
        } else {
            range_pairs.len() as u32
        },
        timestamps_count: (flat.len() / 4) as u32,
        timestamps: flat,
        nested_outer: 0,
    }
}

fn apply_event_layout(
    event: &mut M2Event,
    converted: &ConvertedEventLayout,
    source_version: u32,
    target_version: u32,
    ranges_key: Option<u32>,
) {
    if source_version >= 264 && target_version >= 264 {
        return;
    }
    if source_version < 264 && target_version < 264 {
        return;
    }
    if target_version >= 264 {
        event.ranges = M2Array::new(0, 0);
        event.times.count = converted.timestamps_count;
    } else {
        event.times.count = converted.timestamps_count;
        event.ranges = if converted.ranges_count > 0 {
            M2Array::new(converted.ranges_count, ranges_key.unwrap_or(0))
        } else {
            M2Array::new(0, 0)
        };
    }
}

fn encode_u16_values(values: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 2);
    for &value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn encode_f32_values(values: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for &value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn new_particle_array_raw(
    emitter_index: usize,
    track_type: ParticleTrackType,
    key: u32,
    values: Vec<u8>,
) -> ParticleAnimationRaw {
    ParticleAnimationRaw {
        emitter_index,
        track_type,
        interpolation_ranges: Vec::new(),
        timestamps: Vec::new(),
        values,
        original_ranges_offset: 0,
        original_timestamps_offset: 0,
        original_values_offset: key,
        nested_timestamps_outer_count: 0,
        nested_values_outer_count: 0,
    }
}

/// Canonical collection order for particle animation raw entries.
fn particle_track_order(track_type: ParticleTrackType) -> u16 {
    use ParticleTrackType as P;
    match track_type {
        P::EmissionSpeed => 0,
        P::SpeedVariation => 1,
        P::VerticalRange => 2,
        P::HorizontalRange => 3,
        P::Gravity => 4,
        P::Lifespan => 5,
        P::EmissionRate | P::EmissionRateLegacy => 6,
        P::EmissionArea => 7,
        P::ZScale => 8,
        P::ZSource => 9,
        P::EnabledIn => 10,
        P::XYScale => 11,
        P::Color => 12,
        P::Transparency => 13,
        P::Size => 14,
        P::Intensity => 15,
        P::SplinePoints => 16,
        P::ColorRampTimestamps => 17,
        P::ColorRampKeys => 18,
        P::AlphaRampTimestamps => 19,
        P::AlphaRampKeys => 20,
        P::ScaleRampTimestamps => 21,
        P::ScaleRampKeys => 22,
        P::HeadUvRampTimestamps => 23,
        P::HeadUvRampKeys => 24,
        P::TailUvRampTimestamps => 25,
        P::TailUvRampKeys => 26,
    }
}

fn is_particle_ramp_array(track_type: ParticleTrackType) -> bool {
    use ParticleTrackType as P;
    matches!(
        track_type,
        P::ColorRampTimestamps
            | P::ColorRampKeys
            | P::AlphaRampTimestamps
            | P::AlphaRampKeys
            | P::ScaleRampTimestamps
            | P::ScaleRampKeys
            | P::HeadUvRampTimestamps
            | P::HeadUvRampKeys
            | P::TailUvRampTimestamps
            | P::TailUvRampKeys
    )
}

#[derive(Debug, Clone, Default)]
struct ParticleRampArrays {
    color_timestamps: Vec<u16>,
    color_keys: Vec<f32>,
    alpha_timestamps: Vec<u16>,
    alpha_keys: Vec<f32>,
    scale_timestamps: Vec<u16>,
    scale_keys: Vec<f32>,
    head_timestamps: Vec<u16>,
    head_keys: Vec<f32>,
    tail_timestamps: Vec<u16>,
    tail_keys: Vec<f32>,
}

fn decode_u16_array(bytes: &[u8]) -> Vec<u16> {
    let (chunks, _) = bytes.as_chunks::<2>();
    chunks
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect()
}

fn decode_f32_array(bytes: &[u8]) -> Vec<f32> {
    let (chunks, _) = bytes.as_chunks::<4>();
    chunks
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

fn sample_ramp_component(
    timestamps: &[u16],
    keys: &[f32],
    stride: usize,
    component: usize,
    t: u16,
    default: f32,
) -> f32 {
    if stride == 0 || keys.len() < stride {
        return default;
    }
    let key_count = keys.len() / stride;
    let count = key_count.min(timestamps.len().max(key_count));
    if count == 0 {
        return default;
    }
    if key_count == 1 || timestamps.len() < 2 {
        return keys[component];
    }
    let get_key = |i: usize| keys[i * stride + component];
    let count = key_count.min(timestamps.len());
    if t <= timestamps[0] {
        return get_key(0);
    }
    if t >= timestamps[count - 1] {
        return get_key(count - 1);
    }
    for i in 0..count - 1 {
        let t0 = timestamps[i] as f32;
        let t1 = timestamps[i + 1] as f32;
        if t <= timestamps[i + 1] {
            if t1 <= t0 {
                return get_key(i + 1);
            }
            let ratio = (t as f32 - t0) / (t1 - t0);
            let a = get_key(i);
            let b = get_key(i + 1);
            return a + (b - a) * ratio;
        }
    }
    get_key(count - 1)
}

fn convert_particle_ramps_to_pre_wotlk(
    emitter: &mut M2ParticleEmitter,
    ramps: &ParticleRampArrays,
) {
    let mid_t = ramps
        .color_timestamps
        .get(1)
        .copied()
        .or_else(|| ramps.scale_timestamps.get(1).copied())
        .or_else(|| ramps.alpha_timestamps.get(1).copied())
        .unwrap_or(16384);
    emitter.mid_point = if mid_t == 0 || mid_t == 32767 {
        0.5
    } else {
        mid_t as f32 / 32767.0
    };

    let samples = [0u16, mid_t, 32767u16];
    let has_color = !ramps.color_keys.is_empty();
    let has_alpha = !ramps.alpha_keys.is_empty();
    if has_color || has_alpha {
        for (i, &t) in samples.iter().enumerate() {
            let r = sample_ramp_component(&ramps.color_timestamps, &ramps.color_keys, 3, 0, t, 0.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            let g = sample_ramp_component(&ramps.color_timestamps, &ramps.color_keys, 3, 1, t, 0.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            let b = sample_ramp_component(&ramps.color_timestamps, &ramps.color_keys, 3, 2, t, 0.0)
                .clamp(0.0, 255.0)
                .round() as u8;
            let alpha = if has_alpha {
                sample_ramp_component(&ramps.alpha_timestamps, &ramps.alpha_keys, 1, 0, t, 32767.0)
                    .clamp(0.0, 32767.0)
                    / 32767.0
                    * 255.0
            } else {
                255.0
            }
            .round() as u8;
            emitter.color_values[i] = [b, g, r, alpha];
        }
    }
    if !ramps.scale_keys.is_empty() {
        for (i, &t) in samples.iter().enumerate() {
            emitter.scale_values[i] =
                sample_ramp_component(&ramps.scale_timestamps, &ramps.scale_keys, 2, 0, t, 1.0);
        }
    }
    if ramps.head_keys.len() >= 4 && !ramps.head_timestamps.is_empty() {
        emitter.lifespan_uv_anim = [
            ramps.head_keys[0].clamp(0.0, u16::MAX as f32) as u16,
            ramps.head_keys[1].clamp(0.0, u16::MAX as f32) as u16,
            1,
        ];
        emitter.decay_uv_anim = [
            ramps.head_keys[2].clamp(0.0, u16::MAX as f32) as u16,
            ramps.head_keys[3].clamp(0.0, u16::MAX as f32) as u16,
            1,
        ];
    }
    if ramps.tail_keys.len() >= 4 && !ramps.tail_timestamps.is_empty() {
        emitter.tail_uv_anim = [ramps.tail_keys[0] as i16, ramps.tail_keys[1] as i16];
        emitter.tail_decay_uv_anim = [ramps.tail_keys[2] as i16, ramps.tail_keys[3] as i16];
    }
    emitter.base_spin = if emitter.spin_speed.abs() > f32::EPSILON {
        emitter.spin_speed
    } else {
        emitter.base_spin
    };
    emitter.base_spin_variation = 0.0;
    emitter.spin_speed = 0.0;
    emitter.spin_speed_variation = 0.0;
    // Ramp arrays are not part of pre-WotLK particle records.
    emitter.color_ramp_timestamps = M2Array::new(0, 0);
    emitter.color_ramp_keys = M2Array::new(0, 0);
    emitter.alpha_ramp_timestamps = M2Array::new(0, 0);
    emitter.alpha_ramp_keys = M2Array::new(0, 0);
    emitter.scale_ramp_timestamps = M2Array::new(0, 0);
    emitter.scale_ramp_keys = M2Array::new(0, 0);
    emitter.head_uv_ramp_timestamps = M2Array::new(0, 0);
    emitter.head_uv_ramp_keys = M2Array::new(0, 0);
    emitter.tail_uv_ramp_timestamps = M2Array::new(0, 0);
    emitter.tail_uv_ramp_keys = M2Array::new(0, 0);
}

struct CollectedBlockRaw {
    interpolation_ranges: Vec<u8>,
    timestamps: Vec<u8>,
    values: Vec<u8>,
    original_ranges_offset: u32,
    original_timestamps_offset: u32,
    original_values_offset: u32,
    nested_timestamps_outer_count: u32,
    nested_values_outer_count: u32,
}

fn collect_animation_block_raw<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    version: u32,
    value_size: usize,
) -> Result<Option<CollectedBlockRaw>> {
    let track = &block.track;

    if track.timestamps.is_empty()
        && track.values.array.is_empty()
        && track.interpolation_ranges.is_empty()
    {
        return Ok(None);
    }

    let interpolation_ranges = if !track.interpolation_ranges.is_empty() {
        read_raw_bytes(reader, &track.interpolation_ranges.convert(), 8)?
    } else {
        Vec::new()
    };

    let (timestamps, nested_timestamps_outer_count) = if !track.timestamps.is_empty() {
        if version >= 264 {
            (
                read_nested_track_raw(reader, track.timestamps.count, track.timestamps.offset, 4)?,
                track.timestamps.count,
            )
        } else {
            (read_raw_bytes(reader, &track.timestamps.convert(), 4)?, 0)
        }
    } else {
        (Vec::new(), 0)
    };

    let (values, nested_values_outer_count) = if !track.values.array.is_empty() {
        if version >= 264 {
            (
                read_nested_track_raw(
                    reader,
                    track.values.array.count,
                    track.values.array.offset,
                    value_size,
                )?,
                track.values.array.count,
            )
        } else {
            (
                read_raw_bytes(reader, &track.values.array.convert(), value_size)?,
                0,
            )
        }
    } else {
        (Vec::new(), 0)
    };

    Ok(Some(CollectedBlockRaw {
        interpolation_ranges,
        timestamps,
        values,
        original_ranges_offset: track.interpolation_ranges.offset,
        original_timestamps_offset: track.timestamps.offset,
        original_values_offset: track.values.array.offset,
        nested_timestamps_outer_count,
        nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for a single M2Track
///
/// Returns None if the track has no data, otherwise returns BoneAnimationRaw
/// with timestamps, values, and optionally ranges (for pre-WotLK).
fn collect_track_data<R: Read + Seek, T>(
    reader: &mut R,
    track: &M2Track<T>,
    version: u32,
    value_element_size: usize,
    bone_index: usize,
    track_type: TrackType,
    external_sequences: &[bool],
) -> Result<Option<BoneAnimationRaw>> {
    // Skip empty tracks, but keep pre-WotLK range-only tracks.
    if track.timestamps.is_empty()
        && track.values.is_empty()
        && track.ranges.as_ref().is_none_or(|ranges| ranges.is_empty())
    {
        return Ok(None);
    }

    // Global-sequence tracks store a single inline array; external `.anim`
    // descriptors only apply to per-animation sequence arrays.
    let track_external_sequences: &[bool] = if track.base.uses_global_sequence() {
        &[]
    } else {
        external_sequences
    };
    let (timestamps, values, nested_timestamps_outer_count, nested_values_outer_count) =
        if version >= 264 {
            (
                read_nested_track_raw_with_external(
                    reader,
                    track.timestamps.count,
                    track.timestamps.offset,
                    4,
                    track_external_sequences,
                )?,
                read_nested_track_raw_with_external(
                    reader,
                    track.values.count,
                    track.values.offset,
                    value_element_size,
                    track_external_sequences,
                )?,
                track.timestamps.count,
                track.values.count,
            )
        } else {
            let timestamps = if !track.timestamps.is_empty() {
                read_raw_bytes(reader, &track.timestamps.convert(), 4)?
            } else {
                Vec::new()
            };
            let values = if !track.values.is_empty() {
                read_raw_bytes(reader, &track.values.convert(), value_element_size)?
            } else {
                Vec::new()
            };
            (timestamps, values, 0, 0)
        };

    // Read ranges for pre-WotLK (8 bytes per range: start u32 + end u32)
    let (ranges, original_ranges_offset) = if version < 264 {
        if let Some(ref ranges_array) = track.ranges {
            if !ranges_array.is_empty() {
                (
                    Some(read_raw_bytes(reader, &ranges_array.convert(), 8)?),
                    Some(ranges_array.offset),
                )
            } else {
                (None, None)
            }
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    Ok(Some(BoneAnimationRaw {
        bone_index,
        track_type,
        timestamps,
        values,
        ranges,
        original_timestamps_offset: track.timestamps.offset,
        original_values_offset: track.values.offset,
        original_ranges_offset,
        nested_timestamps_outer_count,
        nested_values_outer_count,
        external_sequences: track_external_sequences.to_vec(),
    }))
}

/// Collects raw animation keyframe data for all bones in the model
///
/// This reads the actual keyframe bytes (timestamps, values, ranges) from the file,
/// storing them for later serialization with offset relocation.
/// Checks whether a nested per-sequence descriptor is laid out inline in the
/// M2 payload. Inline inner data follows its outer descriptor array; external
/// `.anim` descriptors use payload-relative offsets from the companion file.
fn nested_descriptor_is_inline<R: Read + Seek>(
    reader: &mut R,
    outer_count: u32,
    outer_offset: u32,
    sequence_index: usize,
    element_size: usize,
    file_len: u64,
) -> Result<Option<bool>> {
    if outer_count == 0 || outer_offset == 0 || sequence_index >= outer_count as usize {
        return Ok(None);
    }
    let descriptor_pos = outer_offset as u64 + sequence_index as u64 * 8;
    if descriptor_pos + 8 > file_len {
        return Ok(Some(false));
    }
    reader.seek(SeekFrom::Start(descriptor_pos))?;
    let count = reader.read_u32_le()?;
    let offset = reader.read_u32_le()?;
    if count == 0 {
        return Ok(None);
    }
    let min_inline_offset = outer_offset as u64 + outer_count as u64 * 8;
    let end = offset as u64 + count as u64 * element_size as u64;
    Ok(Some(offset as u64 >= min_inline_offset && end <= file_len))
}

fn sequence_track_has_external_descriptors<R: Read + Seek, T>(
    reader: &mut R,
    track: &M2Track<T>,
    sequence_index: usize,
    value_element_size: usize,
    file_len: u64,
) -> Result<bool> {
    if track.base.uses_global_sequence() {
        return Ok(false);
    }
    for check in [
        nested_descriptor_is_inline(
            reader,
            track.timestamps.count,
            track.timestamps.offset,
            sequence_index,
            4,
            file_len,
        )?,
        nested_descriptor_is_inline(
            reader,
            track.values.count,
            track.values.offset,
            sequence_index,
            value_element_size,
            file_len,
        )?,
    ] {
        if check == Some(false) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Distinguishes genuine external `.anim` sequence descriptors from inline
/// nested arrays. Flags alone are insufficient: converted legacy animations
/// keep their original flags (often zero) while storing inline nested tracks.
fn sequence_has_external_nested_descriptors<R: Read + Seek>(
    reader: &mut R,
    bones: &[M2Bone],
    version: u32,
    sequence_index: usize,
    file_len: u64,
) -> Result<bool> {
    let rotation_value_size = if version < 260 { 16 } else { 8 };
    for bone in bones {
        if sequence_track_has_external_descriptors(
            reader,
            &bone.translation,
            sequence_index,
            12,
            file_len,
        )? || sequence_track_has_external_descriptors(
            reader,
            &bone.rotation,
            sequence_index,
            rotation_value_size,
            file_len,
        )? || sequence_track_has_external_descriptors(
            reader,
            &bone.scale,
            sequence_index,
            12,
            file_len,
        )? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn collect_bone_animation_data<R: Read + Seek>(
    reader: &mut R,
    bones: &[M2Bone],
    animations: &[M2Animation],
    version: u32,
) -> Result<Vec<BoneAnimationRaw>> {
    let external_sequences: Vec<bool> = if version >= 264 {
        let file_len = reader.seek(SeekFrom::End(0))?;
        let mut external = Vec::with_capacity(animations.len());
        for (index, animation) in animations.iter().enumerate() {
            if (animation.flags & 0x130) != 0 {
                external.push(false);
                continue;
            }
            external.push(sequence_has_external_nested_descriptors(
                reader, bones, version, index, file_len,
            )?);
        }
        external
    } else {
        vec![false; animations.len()]
    };
    let mut animation_data = Vec::new();

    for (bone_idx, bone) in bones.iter().enumerate() {
        // Collect translation track (C3Vector = 12 bytes per value)
        if let Some(data) = collect_track_data(
            reader,
            &bone.translation,
            version,
            12,
            bone_idx,
            TrackType::Translation,
            &external_sequences,
        )? {
            animation_data.push(data);
        }

        // Collect rotation track (vanilla stores raw C4Quaternion, TBC+ M2CompQuat)
        let rotation_value_size = if version < 260 { 16 } else { 8 };
        if let Some(data) = collect_track_data(
            reader,
            &bone.rotation,
            version,
            rotation_value_size,
            bone_idx,
            TrackType::Rotation,
            &external_sequences,
        )? {
            animation_data.push(data);
        }

        // Collect scale track (C3Vector = 12 bytes per value)
        if let Some(data) = collect_track_data(
            reader,
            &bone.scale,
            version,
            12,
            bone_idx,
            TrackType::Scale,
            &external_sequences,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Updates M2Track offsets in a bone using the relocation map
///
/// If a track's original offset is not in the map but the track has data,
/// the track is zeroed out to avoid invalid references.
fn relocate_bone_track_offsets(bone: &mut M2Bone, offset_map: &HashMap<u32, u32>) {
    // Helper to relocate or zero a track
    fn relocate_or_zero_track<T: Default>(track: &mut M2Track<T>, offset_map: &HashMap<u32, u32>) {
        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *track = M2Track::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.offset) {
                track.values.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *track = M2Track::default();
                return;
            }
        }

        // Check if ranges offset needs relocation (pre-WotLK)
        if let Some(ref mut ranges) = track.ranges
            && !ranges.is_empty()
        {
            if let Some(&new_offset) = offset_map.get(&ranges.offset) {
                ranges.offset = new_offset;
            } else {
                // Ranges data not collected - set to empty
                *ranges = M2Array::default();
            }
        }
    }

    relocate_or_zero_track(&mut bone.translation, offset_map);
    relocate_or_zero_track(&mut bone.rotation, offset_map);
    relocate_or_zero_track(&mut bone.scale, offset_map);
}

/// Updates M2AnimationBlock offsets in a particle emitter using the relocation map
///
/// If a track's original offset is not in the map but the track has data,
/// the track is zeroed out to avoid invalid references.
fn relocate_particle_animation_offsets(
    emitter: &mut M2ParticleEmitter,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    fn relocate_array<T>(array: &mut M2Array<T>, offset_map: &HashMap<u32, u32>) {
        if array.is_empty() {
            return;
        }
        if let Some(&new_offset) = offset_map.get(&array.offset) {
            array.offset = new_offset;
        } else {
            array.count = 0;
            array.offset = 0;
        }
    }

    relocate_or_zero_animation_block(&mut emitter.emission_speed_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.speed_variation_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.vertical_range_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.horizontal_range_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.gravity_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.lifespan_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.emission_rate_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.emission_area_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.z_scale_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.z_source_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.enabled_in_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.xy_scale_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.color_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.transparency_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.size_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.intensity_animation, offset_map);

    relocate_array(&mut emitter.spline_points, offset_map);
    relocate_array(&mut emitter.color_ramp_timestamps, offset_map);
    relocate_array(&mut emitter.color_ramp_keys, offset_map);
    relocate_array(&mut emitter.alpha_ramp_timestamps, offset_map);
    relocate_array(&mut emitter.alpha_ramp_keys, offset_map);
    relocate_array(&mut emitter.scale_ramp_timestamps, offset_map);
    relocate_array(&mut emitter.scale_ramp_keys, offset_map);
    relocate_array(&mut emitter.head_uv_ramp_timestamps, offset_map);
    relocate_array(&mut emitter.head_uv_ramp_keys, offset_map);
    relocate_array(&mut emitter.tail_uv_ramp_timestamps, offset_map);
    relocate_array(&mut emitter.tail_uv_ramp_keys, offset_map);
}

/// Updates M2AnimationBlock offsets in a ribbon emitter using the relocation map
///
/// If a track's original offset is not in the map but the track has data,
/// the track is zeroed out to avoid invalid references.
fn relocate_ribbon_animation_offsets(
    emitter: &mut M2RibbonEmitter,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut emitter.color_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.alpha_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.height_above_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.height_below_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.texture_slot_animation, offset_map);
    relocate_or_zero_animation_block(&mut emitter.visibility_animation, offset_map);
}

/// Relocates texture animation offsets in a texture animation to new positions
fn relocate_texture_animation_offsets(
    animation: &mut M2TextureAnimation,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut animation.translation, offset_map);
    relocate_or_zero_animation_block(&mut animation.rotation, offset_map);
    relocate_or_zero_animation_block(&mut animation.scaling, offset_map);
}

/// Relocates color animation offsets in a color animation to new positions
fn relocate_color_animation_offsets(
    animation: &mut M2ColorAnimation,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut animation.color, offset_map);
    relocate_or_zero_animation_block(&mut animation.alpha, offset_map);
}

/// Relocates transparency animation offsets in a transparency animation to new positions
fn relocate_transparency_animation_offsets(
    animation: &mut M2TransparencyAnimation,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut animation.alpha, offset_map);
}

/// Relocates event track offsets to new positions
///
/// Events have two M2Arrays: ranges and times. Both need relocation.
fn relocate_event_offset(event: &mut M2Event, offset_map: &HashMap<u32, u32>) {
    // Relocate ranges if present
    if event.ranges.count > 0 {
        if let Some(&new_offset) = offset_map.get(&event.ranges.offset) {
            event.ranges.offset = new_offset;
        } else {
            event.ranges = M2Array::default();
        }
    }

    // Relocate times if present
    if event.times.count > 0 {
        if let Some(&new_offset) = offset_map.get(&event.times.offset) {
            event.times.offset = new_offset;
        } else {
            event.times = M2Array::default();
        }
    }
}

/// Relocates attachment animation offsets to new positions
///
/// Attachments have a single scale animation track (`M2AnimationBlock<f32>`).
fn relocate_attachment_animation_offsets(
    attachment: &mut M2Attachment,
    offset_map: &HashMap<u32, u32>,
) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut attachment.scale_animation, offset_map);
}

/// Relocates camera animation offsets to new positions
///
/// Cameras have three animation tracks: position, target_position, and roll.
fn relocate_camera_animation_offsets(camera: &mut M2Camera, offset_map: &HashMap<u32, u32>) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut camera.position_animation, offset_map);
    relocate_or_zero_animation_block(&mut camera.target_position_animation, offset_map);
    relocate_or_zero_animation_block(&mut camera.roll_animation, offset_map);
    if let Some(fov) = &mut camera.fov_animation {
        relocate_or_zero_animation_block(fov, offset_map);
    }
}

/// Relocates light animation offsets to new positions
///
/// Lights have five animation tracks: ambient_color, diffuse_color, attenuation_start,
/// attenuation_end, and visibility.
fn relocate_light_animation_offsets(light: &mut M2Light, offset_map: &HashMap<u32, u32>) {
    // Helper to relocate or zero an animation block
    fn relocate_or_zero_animation_block<T: M2Parse + Default + Clone>(
        block: &mut M2AnimationBlock<T>,
        offset_map: &HashMap<u32, u32>,
    ) {
        let track = &mut block.track;

        // Check if interpolation_ranges offset needs relocation
        if !track.interpolation_ranges.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.interpolation_ranges.offset) {
                track.interpolation_ranges.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if timestamps offset needs relocation
        if !track.timestamps.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.timestamps.offset) {
                track.timestamps.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
                return;
            }
        }

        // Check if values offset needs relocation
        if !track.values.array.is_empty() {
            if let Some(&new_offset) = offset_map.get(&track.values.array.offset) {
                track.values.array.offset = new_offset;
            } else {
                // Data not collected - zero out the track
                *block = M2AnimationBlock::default();
            }
        }
    }

    relocate_or_zero_animation_block(&mut light.ambient_color_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.ambient_intensity_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.diffuse_color_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.diffuse_intensity_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.attenuation_start_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.attenuation_end_animation, offset_map);
    relocate_or_zero_animation_block(&mut light.visibility_animation, offset_map);
}

/// Collects raw animation keyframe data for a single M2AnimationBlock
///
/// Returns None if the track has no data, otherwise returns ParticleAnimationRaw
/// with interpolation_ranges, timestamps, and values.
fn collect_particle_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    emitter_index: usize,
    track_type: ParticleTrackType,
    version: u32,
) -> Result<Option<ParticleAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(ParticleAnimationRaw {
        emitter_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw bytes for an M2Array field (used by WotLK+ FBlock ramps and
/// particle spline arrays that are not M2AnimationBlock tracks).
fn collect_particle_raw_array<R: Read + Seek, T>(
    reader: &mut R,
    array: &M2Array<T>,
    emitter_index: usize,
    track_type: ParticleTrackType,
) -> Result<Option<ParticleAnimationRaw>> {
    if array.is_empty() || array.offset == 0 {
        return Ok(None);
    }
    let bytes = read_raw_bytes(reader, &array.convert(), track_type.value_size())?;
    Ok(Some(ParticleAnimationRaw {
        emitter_index,
        track_type,
        interpolation_ranges: Vec::new(),
        timestamps: Vec::new(),
        values: bytes,
        original_ranges_offset: 0,
        original_timestamps_offset: 0,
        original_values_offset: array.offset,
        nested_timestamps_outer_count: 0,
        nested_values_outer_count: 0,
    }))
}

/// Collects raw animation keyframe data for all particle emitters in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_particle_animation_data<R: Read + Seek>(
    reader: &mut R,
    emitters: &[M2ParticleEmitter],
    version: u32,
) -> Result<Vec<ParticleAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (emitter_idx, emitter) in emitters.iter().enumerate() {
        macro_rules! collect_track {
            ($field:ident, $kind:expr) => {
                if let Some(data) = collect_particle_track_data(
                    reader,
                    &emitter.$field,
                    emitter_idx,
                    $kind,
                    version,
                )? {
                    animation_data.push(data);
                }
            };
        }
        macro_rules! collect_array {
            ($field:ident, $kind:expr) => {
                if let Some(data) =
                    collect_particle_raw_array(reader, &emitter.$field, emitter_idx, $kind)?
                {
                    animation_data.push(data);
                }
            };
        }

        collect_track!(emission_speed_animation, ParticleTrackType::EmissionSpeed);
        collect_track!(speed_variation_animation, ParticleTrackType::SpeedVariation);
        collect_track!(vertical_range_animation, ParticleTrackType::VerticalRange);
        collect_track!(
            horizontal_range_animation,
            ParticleTrackType::HorizontalRange
        );
        collect_track!(gravity_animation, ParticleTrackType::Gravity);
        collect_track!(lifespan_animation, ParticleTrackType::Lifespan);
        collect_track!(emission_rate_animation, ParticleTrackType::EmissionRate);
        collect_track!(emission_area_animation, ParticleTrackType::EmissionArea);
        collect_track!(z_scale_animation, ParticleTrackType::ZScale);
        collect_track!(z_source_animation, ParticleTrackType::ZSource);
        collect_track!(enabled_in_animation, ParticleTrackType::EnabledIn);
        collect_track!(xy_scale_animation, ParticleTrackType::XYScale);
        collect_track!(color_animation, ParticleTrackType::Color);
        collect_track!(transparency_animation, ParticleTrackType::Transparency);
        collect_track!(size_animation, ParticleTrackType::Size);
        collect_track!(intensity_animation, ParticleTrackType::Intensity);

        collect_array!(spline_points, ParticleTrackType::SplinePoints);
        collect_array!(
            color_ramp_timestamps,
            ParticleTrackType::ColorRampTimestamps
        );
        collect_array!(color_ramp_keys, ParticleTrackType::ColorRampKeys);
        collect_array!(
            alpha_ramp_timestamps,
            ParticleTrackType::AlphaRampTimestamps
        );
        collect_array!(alpha_ramp_keys, ParticleTrackType::AlphaRampKeys);
        collect_array!(
            scale_ramp_timestamps,
            ParticleTrackType::ScaleRampTimestamps
        );
        collect_array!(scale_ramp_keys, ParticleTrackType::ScaleRampKeys);
        collect_array!(
            head_uv_ramp_timestamps,
            ParticleTrackType::HeadUvRampTimestamps
        );
        collect_array!(head_uv_ramp_keys, ParticleTrackType::HeadUvRampKeys);
        collect_array!(
            tail_uv_ramp_timestamps,
            ParticleTrackType::TailUvRampTimestamps
        );
        collect_array!(tail_uv_ramp_keys, ParticleTrackType::TailUvRampKeys);
    }

    Ok(animation_data)
}

/// Collects raw animation keyframe data for a single ribbon emitter M2AnimationBlock
///
/// Returns None if the track has no data, otherwise returns RibbonAnimationRaw
/// with interpolation_ranges, timestamps, and values.
fn collect_ribbon_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    emitter_index: usize,
    track_type: RibbonTrackType,
    version: u32,
) -> Result<Option<RibbonAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(RibbonAnimationRaw {
        emitter_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all ribbon emitters in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_ribbon_animation_data<R: Read + Seek>(
    reader: &mut R,
    emitters: &[M2RibbonEmitter],
    version: u32,
) -> Result<Vec<RibbonAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (emitter_idx, emitter) in emitters.iter().enumerate() {
        // Collect color track (M2Color = 12 bytes)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.color_animation,
            emitter_idx,
            RibbonTrackType::Color,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect alpha track (u16 fixed-point = 2 bytes)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.alpha_animation,
            emitter_idx,
            RibbonTrackType::Alpha,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect height above track (f32 = 4 bytes)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.height_above_animation,
            emitter_idx,
            RibbonTrackType::HeightAbove,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect height below track (f32 = 4 bytes)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.height_below_animation,
            emitter_idx,
            RibbonTrackType::HeightBelow,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect texture slot track (u16 = 2 bytes)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.texture_slot_animation,
            emitter_idx,
            RibbonTrackType::TextureSlot,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect visibility track (u8 = 1 byte)
        if let Some(data) = collect_ribbon_track_data(
            reader,
            &emitter.visibility_animation,
            emitter_idx,
            RibbonTrackType::Visibility,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw keyframe data for a single texture animation track
fn collect_texture_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    animation_index: usize,
    track_type: TextureTrackType,
    version: u32,
) -> Result<Option<TextureAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(TextureAnimationRaw {
        animation_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all texture animations in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_texture_animation_data<R: Read + Seek>(
    reader: &mut R,
    animations: &[M2TextureAnimation],
    version: u32,
) -> Result<Vec<TextureAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (anim_idx, anim) in animations.iter().enumerate() {
        // Collect translation track (C3Vector = 12 bytes)
        if let Some(data) = collect_texture_track_data(
            reader,
            &anim.translation,
            anim_idx,
            TextureTrackType::TranslationU,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect rotation track (C4Quaternion = 16 bytes)
        if let Some(data) = collect_texture_track_data(
            reader,
            &anim.rotation,
            anim_idx,
            TextureTrackType::Rotation,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect scaling track (C3Vector = 12 bytes)
        if let Some(data) = collect_texture_track_data(
            reader,
            &anim.scaling,
            anim_idx,
            TextureTrackType::ScaleU,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw keyframe data for a single color animation track
fn collect_color_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    animation_index: usize,
    track_type: ColorTrackType,
    version: u32,
) -> Result<Option<ColorAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(ColorAnimationRaw {
        animation_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all color animations in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_color_animation_data<R: Read + Seek>(
    reader: &mut R,
    animations: &[M2ColorAnimation],
    version: u32,
) -> Result<Vec<ColorAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (anim_idx, anim) in animations.iter().enumerate() {
        // Collect color track (M2Color = 12 bytes)
        if let Some(data) = collect_color_track_data(
            reader,
            &anim.color,
            anim_idx,
            ColorTrackType::Color,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect alpha track (u16 = 2 bytes)
        if let Some(data) = collect_color_track_data(
            reader,
            &anim.alpha,
            anim_idx,
            ColorTrackType::Alpha,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw keyframe data for a single transparency animation track
fn collect_transparency_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    animation_index: usize,
    track_type: TransparencyTrackType,
    version: u32,
) -> Result<Option<TransparencyAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(TransparencyAnimationRaw {
        animation_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all transparency animations in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_transparency_animation_data<R: Read + Seek>(
    reader: &mut R,
    animations: &[M2TransparencyAnimation],
    version: u32,
) -> Result<Vec<TransparencyAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (anim_idx, anim) in animations.iter().enumerate() {
        // Collect alpha track (u16 = 2 bytes)
        if let Some(data) = collect_transparency_track_data(
            reader,
            &anim.alpha,
            anim_idx,
            TransparencyTrackType::Alpha,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw event track data for all events in the model
///
/// Events have two M2Arrays: ranges (per-animation timing) and times (timestamps).
/// This is different from M2AnimationBlock - events are simpler trigger points.
fn collect_event_data<R: Read + Seek>(
    reader: &mut R,
    events: &[M2Event],
    version: u32,
) -> Result<Vec<EventRaw>> {
    let mut event_data = Vec::new();

    for (event_idx, event) in events.iter().enumerate() {
        // Skip events with no data
        if event.ranges.count == 0 && event.times.count == 0 {
            continue;
        }

        // Read ranges (8 bytes per range: start u32, end u32)
        let ranges = if event.ranges.count > 0 {
            read_raw_bytes(reader, &event.ranges.convert(), 8)?
        } else {
            Vec::new()
        };

        // WotLK+ event timestamps are nested per-sequence arrays.
        let (timestamps, nested_timestamps_outer_count) = if version >= 264 {
            (
                read_nested_track_raw(reader, event.times.count, event.times.offset, 4)?,
                event.times.count,
            )
        } else if event.times.count > 0 {
            (read_raw_bytes(reader, &event.times.convert(), 4)?, 0)
        } else {
            (Vec::new(), 0)
        };

        event_data.push(EventRaw {
            event_index: event_idx,
            ranges,
            original_ranges_offset: event.ranges.offset,
            timestamps,
            original_timestamps_offset: event.times.offset,
            nested_timestamps_outer_count,
            nested_values_outer_count: 0,
        });
    }

    Ok(event_data)
}

/// Collects raw keyframe data for a single attachment animation track
fn collect_attachment_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    attachment_index: usize,
    track_type: AttachmentTrackType,
    version: u32,
) -> Result<Option<AttachmentAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(AttachmentAnimationRaw {
        attachment_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all attachments in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_attachment_animation_data<R: Read + Seek>(
    reader: &mut R,
    attachments: &[M2Attachment],
    version: u32,
) -> Result<Vec<AttachmentAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (attach_idx, attachment) in attachments.iter().enumerate() {
        // Collect scale track (f32 = 4 bytes)
        if let Some(data) = collect_attachment_track_data(
            reader,
            &attachment.scale_animation,
            attach_idx,
            AttachmentTrackType::Scale,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw keyframe data for a single camera animation track
fn collect_camera_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    camera_index: usize,
    track_type: CameraTrackType,
    version: u32,
) -> Result<Option<CameraAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(CameraAnimationRaw {
        camera_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all cameras in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_camera_animation_data<R: Read + Seek>(
    reader: &mut R,
    cameras: &[M2Camera],
    version: u32,
) -> Result<Vec<CameraAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (camera_idx, camera) in cameras.iter().enumerate() {
        // Collect position track (C3Vector = 12 bytes)
        if let Some(data) = collect_camera_track_data(
            reader,
            &camera.position_animation,
            camera_idx,
            CameraTrackType::Position,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect target position track (C3Vector = 12 bytes)
        if let Some(data) = collect_camera_track_data(
            reader,
            &camera.target_position_animation,
            camera_idx,
            CameraTrackType::TargetPosition,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect roll track (f32 = 4 bytes)
        if let Some(data) = collect_camera_track_data(
            reader,
            &camera.roll_animation,
            camera_idx,
            CameraTrackType::Roll,
            version,
        )? {
            animation_data.push(data);
        }

        // Cata/MoP add a fourth field-of-view track.
        if let Some(fov) = &camera.fov_animation
            && let Some(data) =
                collect_camera_track_data(reader, fov, camera_idx, CameraTrackType::Fov, version)?
        {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw keyframe data for a single light animation track
fn collect_light_track_data<R: Read + Seek, T: M2Parse>(
    reader: &mut R,
    block: &M2AnimationBlock<T>,
    light_index: usize,
    track_type: LightTrackType,
    version: u32,
) -> Result<Option<LightAnimationRaw>> {
    let Some(raw) = collect_animation_block_raw(reader, block, version, track_type.value_size())?
    else {
        return Ok(None);
    };

    Ok(Some(LightAnimationRaw {
        light_index,
        track_type,
        interpolation_ranges: raw.interpolation_ranges,
        timestamps: raw.timestamps,
        values: raw.values,
        original_ranges_offset: raw.original_ranges_offset,
        original_timestamps_offset: raw.original_timestamps_offset,
        original_values_offset: raw.original_values_offset,
        nested_timestamps_outer_count: raw.nested_timestamps_outer_count,
        nested_values_outer_count: raw.nested_values_outer_count,
    }))
}

/// Collects raw animation keyframe data for all lights in the model
///
/// This reads the actual keyframe bytes (interpolation_ranges, timestamps, values) from the file,
/// storing them for later serialization with offset relocation.
fn collect_light_animation_data<R: Read + Seek>(
    reader: &mut R,
    lights: &[M2Light],
    version: u32,
) -> Result<Vec<LightAnimationRaw>> {
    let mut animation_data = Vec::new();

    for (light_idx, light) in lights.iter().enumerate() {
        // Collect ambient color track (M2Color = 12 bytes: 3 × f32)
        if let Some(data) = collect_light_track_data(
            reader,
            &light.ambient_color_animation,
            light_idx,
            LightTrackType::AmbientColor,
            version,
        )? {
            animation_data.push(data);
        }

        if let Some(data) = collect_light_track_data(
            reader,
            &light.ambient_intensity_animation,
            light_idx,
            LightTrackType::AmbientIntensity,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect diffuse color track (M2Color = 12 bytes: 3 × f32)
        if let Some(data) = collect_light_track_data(
            reader,
            &light.diffuse_color_animation,
            light_idx,
            LightTrackType::DiffuseColor,
            version,
        )? {
            animation_data.push(data);
        }

        if let Some(data) = collect_light_track_data(
            reader,
            &light.diffuse_intensity_animation,
            light_idx,
            LightTrackType::DiffuseIntensity,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect attenuation start track (f32 = 4 bytes)
        if let Some(data) = collect_light_track_data(
            reader,
            &light.attenuation_start_animation,
            light_idx,
            LightTrackType::AttenuationStart,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect attenuation end track (f32 = 4 bytes)
        if let Some(data) = collect_light_track_data(
            reader,
            &light.attenuation_end_animation,
            light_idx,
            LightTrackType::AttenuationEnd,
            version,
        )? {
            animation_data.push(data);
        }

        // Collect visibility track (f32 = 4 bytes)
        if let Some(data) = collect_light_track_data(
            reader,
            &light.visibility_animation,
            light_idx,
            LightTrackType::Visibility,
            version,
        )? {
            animation_data.push(data);
        }
    }

    Ok(animation_data)
}

/// Collects raw embedded skin data for pre-WotLK M2 files (version <= 263)
///
/// Pre-WotLK models have skin profile data embedded directly in the M2 file.
/// This function reads the ModelView structures and all data they reference.
fn collect_embedded_skin_data<R: Read + Seek>(
    reader: &mut R,
    header: &M2Header,
) -> Result<Vec<EmbeddedSkinRaw>> {
    // Only pre-WotLK (version <= 263) has embedded skins
    // Version 264+ uses external .skin files
    if header.version > 263 {
        return Ok(Vec::new());
    }

    // Check if views array has data
    if header.views.count == 0 || header.views.offset == 0 {
        return Ok(Vec::new());
    }

    let mut embedded_skins = Vec::new();
    const MODEL_VIEW_SIZE: usize = 44; // 5 M2Arrays (8 bytes each) + 1 u32 = 44 bytes

    // Submesh sizes vary by version
    let submesh_size = if header.version < 260 { 32 } else { 48 };

    // Read each ModelView structure
    for view_idx in 0..header.views.count {
        let model_view_offset = header.views.offset + (view_idx * MODEL_VIEW_SIZE as u32);

        // Seek to and read the ModelView structure
        reader.seek(SeekFrom::Start(model_view_offset as u64))?;
        let mut model_view = vec![0u8; MODEL_VIEW_SIZE];
        reader.read_exact(&mut model_view)?;

        // Parse the M2Array offsets from ModelView
        // Layout: indices(8) + triangles(8) + properties(8) + submeshes(8) + batches(8) + bone_count_max(4)
        let n_indices =
            u32::from_le_bytes([model_view[0], model_view[1], model_view[2], model_view[3]]);
        let ofs_indices =
            u32::from_le_bytes([model_view[4], model_view[5], model_view[6], model_view[7]]);

        let n_triangles =
            u32::from_le_bytes([model_view[8], model_view[9], model_view[10], model_view[11]]);
        let ofs_triangles = u32::from_le_bytes([
            model_view[12],
            model_view[13],
            model_view[14],
            model_view[15],
        ]);

        let n_properties = u32::from_le_bytes([
            model_view[16],
            model_view[17],
            model_view[18],
            model_view[19],
        ]);
        let ofs_properties = u32::from_le_bytes([
            model_view[20],
            model_view[21],
            model_view[22],
            model_view[23],
        ]);

        let n_submeshes = u32::from_le_bytes([
            model_view[24],
            model_view[25],
            model_view[26],
            model_view[27],
        ]);
        let ofs_submeshes = u32::from_le_bytes([
            model_view[28],
            model_view[29],
            model_view[30],
            model_view[31],
        ]);

        let n_batches = u32::from_le_bytes([
            model_view[32],
            model_view[33],
            model_view[34],
            model_view[35],
        ]);
        let ofs_batches = u32::from_le_bytes([
            model_view[36],
            model_view[37],
            model_view[38],
            model_view[39],
        ]);

        // Read indices data (u16 per entry)
        let indices = if n_indices > 0 && ofs_indices > 0 {
            reader.seek(SeekFrom::Start(ofs_indices as u64))?;
            let mut data = vec![0u8; n_indices as usize * 2];
            reader.read_exact(&mut data)?;
            data
        } else {
            Vec::new()
        };

        // Read triangles data (u16 per entry)
        let triangles = if n_triangles > 0 && ofs_triangles > 0 {
            reader.seek(SeekFrom::Start(ofs_triangles as u64))?;
            let mut data = vec![0u8; n_triangles as usize * 2];
            reader.read_exact(&mut data)?;
            data
        } else {
            Vec::new()
        };

        // Read properties data (u8 or u16 per entry depending on version)
        let properties = if n_properties > 0 && ofs_properties > 0 {
            reader.seek(SeekFrom::Start(ofs_properties as u64))?;
            // Properties are typically 4 bytes per entry (bone indices + padding)
            let mut data = vec![0u8; n_properties as usize * 4];
            reader.read_exact(&mut data)?;
            data
        } else {
            Vec::new()
        };

        // Read submeshes data
        let submeshes = if n_submeshes > 0 && ofs_submeshes > 0 {
            reader.seek(SeekFrom::Start(ofs_submeshes as u64))?;
            let mut data = vec![0u8; n_submeshes as usize * submesh_size];
            reader.read_exact(&mut data)?;
            data
        } else {
            Vec::new()
        };

        // Read batches/texture units data (24 bytes per entry)
        // SkinBatch: 2 bytes (flags/priority) + 22 bytes (11 u16 fields) = 24 bytes
        let batches = if n_batches > 0 && ofs_batches > 0 {
            reader.seek(SeekFrom::Start(ofs_batches as u64))?;
            let mut data = vec![0u8; n_batches as usize * 24];
            reader.read_exact(&mut data)?;
            data
        } else {
            Vec::new()
        };

        embedded_skins.push(EmbeddedSkinRaw {
            model_view,
            indices,
            triangles,
            properties,
            submeshes,
            batches,
            original_model_view_offset: model_view_offset,
            original_indices_offset: ofs_indices,
            original_triangles_offset: ofs_triangles,
            original_properties_offset: ofs_properties,
            original_submeshes_offset: ofs_submeshes,
            original_batches_offset: ofs_batches,
        });
    }

    Ok(embedded_skins)
}

impl M2Format {
    /// Get the underlying M2Model regardless of format
    pub fn model(&self) -> &M2Model {
        match self {
            M2Format::Legacy(model) => model,
            M2Format::Chunked(model) => model,
        }
    }

    /// Get mutable reference to the underlying M2Model
    pub fn model_mut(&mut self) -> &mut M2Model {
        match self {
            M2Format::Legacy(model) => model,
            M2Format::Chunked(model) => model,
        }
    }

    /// Check if this is a chunked format model
    pub fn is_chunked(&self) -> bool {
        matches!(self, M2Format::Chunked(_))
    }

    /// Check if this is a legacy format model
    pub fn is_legacy(&self) -> bool {
        matches!(self, M2Format::Legacy(_))
    }
}

impl Default for M2Model {
    fn default() -> Self {
        Self {
            header: M2Header {
                magic: *b"MD20",
                version: 264, // Default to WotLK version
                name: M2Array::default(),
                flags: M2ModelFlags::empty(),
                global_sequences: M2Array::default(),
                animations: M2Array::default(),
                animation_lookup: M2Array::default(),
                playable_animation_lookup: None,
                bones: M2Array::default(),
                key_bone_lookup: M2Array::default(),
                vertices: M2Array::default(),
                views: M2Array::default(),
                num_skin_profiles: Some(0),
                color_animations: M2Array::default(),
                textures: M2Array::default(),
                transparency_lookup: M2Array::default(),
                texture_flipbooks: None,
                texture_animations: M2Array::default(),
                color_replacements: M2Array::default(),
                render_flags: M2Array::default(),
                bone_lookup_table: M2Array::default(),
                texture_lookup_table: M2Array::default(),
                texture_units: M2Array::default(),
                transparency_lookup_table: M2Array::default(),
                texture_animation_lookup: M2Array::default(),
                bounding_box_min: [0.0, 0.0, 0.0],
                bounding_box_max: [0.0, 0.0, 0.0],
                bounding_sphere_radius: 0.0,
                collision_box_min: [0.0, 0.0, 0.0],
                collision_box_max: [0.0, 0.0, 0.0],
                collision_sphere_radius: 0.0,
                bounding_triangles: M2Array::default(),
                bounding_vertices: M2Array::default(),
                bounding_normals: M2Array::default(),
                attachments: M2Array::default(),
                attachment_lookup_table: M2Array::default(),
                events: M2Array::default(),
                lights: M2Array::default(),
                cameras: M2Array::default(),
                camera_lookup_table: M2Array::default(),
                ribbon_emitters: M2Array::default(),
                particle_emitters: M2Array::default(),
                blend_map_overrides: None,
                texture_combiner_combos: None,
                texture_transforms: None,
            },
            name: None,
            global_sequences: Vec::new(),
            animations: Vec::new(),
            animation_lookup: Vec::new(),
            bones: Vec::new(),
            key_bone_lookup: Vec::new(),
            vertices: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            particle_emitters: Vec::new(),
            ribbon_emitters: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            events: Vec::new(),
            attachments: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            raw_data: M2RawData::default(),
            skin_file_ids: None,
            animation_file_ids: None,
            texture_file_ids: None,
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: None,
            parent_animation_blacklist: None,
            parent_animation_data: None,
            waterfall_effect: None,
            edge_fade_data: None,
            model_alpha_data: None,
            lighting_details: None,
            recursive_particle_ids: None,
            geometry_particle_ids: None,
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        }
    }
}

impl M2Model {
    /// Parse a legacy M2 model from a reader (MD20 format)
    pub fn parse_legacy<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        Self::parse(reader)
    }

    /// Parse a chunked M2 model from a reader (MD21 format)
    pub fn parse_chunked<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        let mut chunks = Vec::new();
        let mut md21_chunk = None;
        let mut skin_file_ids = None;
        let mut animation_file_ids = None;
        let mut texture_file_ids = None;
        let mut physics_file_id = None;
        let mut skeleton_file_id = None;
        let mut bone_file_ids = None;
        let mut lod_data = None;
        let mut extended_particle_data = None;
        let mut parent_animation_blacklist = None;
        let mut parent_animation_data = None;
        let mut waterfall_effect = None;
        let mut edge_fade_data = None;
        let mut model_alpha_data = None;
        let mut lighting_details = None;
        let mut lighting_details_payload = None;
        let mut recursive_particle_ids = None;
        let mut geometry_particle_ids = None;
        let mut texture_animation_chunk = None;
        let mut particle_geoset_data = None;
        let mut dboc_chunk = None;
        let mut afra_chunk = None;
        let mut dpiv_chunk = None;
        let mut parent_sequence_bounds = None;
        let mut parent_event_data = None;
        let mut collision_mesh_data = None;
        let mut physics_file_data = None;
        let mut unknown_chunks = Vec::new();
        let mut container_chunks = Vec::new();

        // Read all chunks
        loop {
            let header = match ChunkHeader::read(reader) {
                Ok(h) => h,
                Err(M2Error::Io(ref e)) if e.kind() == ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e),
            };

            chunks.push(header.clone());
            if &header.magic != b"MD21" {
                let payload_start = reader.stream_position()?;
                let mut payload = vec![0u8; header.size as usize];
                reader.read_exact(&mut payload)?;
                reader.seek(SeekFrom::Start(payload_start))?;
                container_chunks.push((header.magic, payload));
            }

            match &header.magic {
                b"MD21" => {
                    // MD21 contains a complete legacy MD20-style model whose
                    // offsets are relative to the start of this chunk's data.
                    let mut data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut data)?;
                    md21_chunk = Some(Self::parse(&mut std::io::Cursor::new(&data))?);
                }
                b"SFID" => {
                    // Parse SFID (Skin File IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let end_pos = current_pos + header.size as u64;

                    let count = header.size / 4; // Each ID is 4 bytes
                    let mut ids = Vec::with_capacity(count as usize);

                    for _ in 0..count {
                        ids.push(reader.read_u32_le()?);
                    }

                    skin_file_ids = Some(SkinFileIds { ids });

                    // Ensure we're at the correct position
                    reader.seek(SeekFrom::Start(end_pos))?;
                }
                b"AFID" => {
                    // Parse AFID (Animation File IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let end_pos = current_pos + header.size as u64;

                    let count = header.size / 4; // Each ID is 4 bytes
                    let mut ids = Vec::with_capacity(count as usize);

                    for _ in 0..count {
                        ids.push(reader.read_u32_le()?);
                    }

                    animation_file_ids = Some(AnimationFileIds { ids });

                    // Ensure we're at the correct position
                    reader.seek(SeekFrom::Start(end_pos))?;
                }
                b"TXID" => {
                    // Parse TXID (Texture File IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let end_pos = current_pos + header.size as u64;

                    let count = header.size / 4; // Each ID is 4 bytes
                    let mut ids = Vec::with_capacity(count as usize);

                    for _ in 0..count {
                        ids.push(reader.read_u32_le()?);
                    }

                    texture_file_ids = Some(TextureFileIds { ids });

                    // Ensure we're at the correct position
                    reader.seek(SeekFrom::Start(end_pos))?;
                }
                b"PFID" => {
                    // Parse PFID (Physics File ID) chunk
                    if header.size != 4 {
                        return Err(M2Error::ParseError(format!(
                            "PFID chunk should contain exactly 4 bytes, got {}",
                            header.size
                        )));
                    }

                    let id = reader.read_u32_le()?;
                    physics_file_id = Some(PhysicsFileId { id });
                }
                b"SKID" => {
                    // Parse SKID (Skeleton File ID) chunk
                    if header.size != 4 {
                        return Err(M2Error::ParseError(format!(
                            "SKID chunk should contain exactly 4 bytes, got {}",
                            header.size
                        )));
                    }

                    let id = reader.read_u32_le()?;
                    skeleton_file_id = Some(SkeletonFileId { id });
                }
                b"BFID" => {
                    // Parse BFID (Bone File IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let end_pos = current_pos + header.size as u64;

                    let count = header.size / 4; // Each ID is 4 bytes
                    let mut ids = Vec::with_capacity(count as usize);

                    for _ in 0..count {
                        ids.push(reader.read_u32_le()?);
                    }

                    bone_file_ids = Some(BoneFileIds { ids });

                    // Ensure we're at the correct position
                    reader.seek(SeekFrom::Start(end_pos))?;
                }
                b"LDV1" => {
                    // Parse LDV1 (Level of Detail) chunk, a single 16-byte record
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    lod_data = Some(LodData::read(&mut chunk_reader)?);
                }
                b"EXPT" => {
                    // Parse EXPT (Extended Particle v1) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    extended_particle_data =
                        Some(ExtendedParticleData::parse_expt(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"EXP2" => {
                    // Parse EXP2 (Extended Particle v2) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    extended_particle_data =
                        Some(ExtendedParticleData::parse_exp2(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PABC" => {
                    // Parse PABC (Parent Animation Blacklist) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    parent_animation_blacklist =
                        Some(ParentAnimationBlacklist::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PADC" => {
                    // Parse PADC (Parent Animation Data) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    parent_animation_data = Some(ParentAnimationData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"WFV1" => {
                    // Parse WFV1 (Waterfall v1) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    waterfall_effect = Some(WaterfallEffect::parse(&mut chunk_reader, 1)?);

                    // Position is already correct after reading chunk_data
                }
                b"WFV2" => {
                    // Parse WFV2 (Waterfall v2) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    waterfall_effect = Some(WaterfallEffect::parse(&mut chunk_reader, 2)?);

                    // Position is already correct after reading chunk_data
                }
                b"WFV3" => {
                    // Parse WFV3 (Waterfall v3) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    waterfall_effect = Some(WaterfallEffect::parse(&mut chunk_reader, 3)?);

                    // Position is already correct after reading chunk_data
                }
                b"EDGF" => {
                    // Parse EDGF (Edge Fade) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    edge_fade_data = Some(EdgeFadeData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"NERF" => {
                    // Parse NERF (Model Alpha) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    model_alpha_data = Some(ModelAlphaData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"DETL" => {
                    // Defer parsing until MD21 is available: DETL payloads are
                    // 16-byte aligned, so the header light count is needed to
                    // distinguish record bytes from trailing padding.
                    let mut payload = vec![0u8; header.size as usize];
                    reader.read_exact(&mut payload)?;
                    lighting_details_payload = Some(payload);
                }
                b"RPID" => {
                    // Parse RPID (Recursive Particle IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    recursive_particle_ids = Some(RecursiveParticleIds::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"GPID" => {
                    // Parse GPID (Geometry Particle IDs) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    geometry_particle_ids = Some(GeometryParticleIds::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"TXAC" => {
                    // Parse TXAC (Texture Animation) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    texture_animation_chunk =
                        Some(TextureAnimationChunk::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PGD1" => {
                    // Parse PGD1 (Particle Geoset Data) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    particle_geoset_data = Some(ParticleGeosetData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"DBOC" => {
                    // Parse DBOC (unknown purpose) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    dboc_chunk = Some(DbocChunk::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"AFRA" => {
                    // Parse AFRA (unknown purpose) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    afra_chunk = Some(AfraChunk::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"DPIV" => {
                    // Parse DPIV (collision mesh for player housing) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    dpiv_chunk = Some(DpivChunk::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PSBC" => {
                    // Parse PSBC (Parent Sequence Bounds) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    parent_sequence_bounds = Some(ParentSequenceBounds::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PEDC" => {
                    // Parse PEDC (Parent Event Data) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    parent_event_data = Some(ParentEventData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PCOL" => {
                    // Parse PCOL (Collision Mesh Data) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    collision_mesh_data = Some(CollisionMeshData::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                b"PFDC" => {
                    // Parse PFDC (Physics File Data) chunk
                    let current_pos = reader.stream_position()?;
                    let _end_pos = current_pos + header.size as u64;

                    // Create a limited reader for this chunk
                    let mut chunk_data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut chunk_data)?;
                    let chunk_cursor = std::io::Cursor::new(chunk_data);
                    let mut chunk_reader = ChunkReader::new(chunk_cursor, header.clone())?;

                    physics_file_data = Some(PhysicsFileDataChunk::parse(&mut chunk_reader)?);

                    // Position is already correct after reading chunk_data
                }
                _ => {
                    // Preserve unknown chunk payloads verbatim instead of
                    // silently discarding them.
                    let mut data = vec![0u8; header.size as usize];
                    reader.read_exact(&mut data)?;
                    unknown_chunks.push((header.magic, data));
                }
            }
        }

        // Get the base model from MD21 chunk
        let mut model = md21_chunk.ok_or(M2Error::MissingMD21Chunk)?;

        if let Some(payload) = lighting_details_payload {
            let size = u32::try_from(payload.len())
                .map_err(|_| M2Error::ParseError("DETL chunk size overflow".to_string()))?;
            let chunk_header = ChunkHeader {
                magic: *b"DETL",
                size,
            };
            let mut chunk_reader = ChunkReader::new(Cursor::new(payload), chunk_header)?;
            lighting_details = Some(LightingDetails::parse_with_count(
                &mut chunk_reader,
                model.lights.len(),
            )?);
        }

        // Add the file reference data
        model.skin_file_ids = skin_file_ids;
        model.animation_file_ids = animation_file_ids;
        model.texture_file_ids = texture_file_ids;
        model.physics_file_id = physics_file_id;
        model.skeleton_file_id = skeleton_file_id;
        model.bone_file_ids = bone_file_ids;
        model.lod_data = lod_data;
        model.extended_particle_data = extended_particle_data;
        model.parent_animation_blacklist = parent_animation_blacklist;
        model.parent_animation_data = parent_animation_data;
        model.waterfall_effect = waterfall_effect;
        model.edge_fade_data = edge_fade_data;
        model.model_alpha_data = model_alpha_data;
        model.lighting_details = lighting_details;
        model.recursive_particle_ids = recursive_particle_ids;
        model.geometry_particle_ids = geometry_particle_ids;
        model.texture_animation_chunk = texture_animation_chunk;
        model.particle_geoset_data = particle_geoset_data;
        model.dboc_chunk = dboc_chunk;
        model.afra_chunk = afra_chunk;
        model.dpiv_chunk = dpiv_chunk;
        model.parent_sequence_bounds = parent_sequence_bounds;
        model.parent_event_data = parent_event_data;
        model.collision_mesh_data = collision_mesh_data;
        model.physics_file_data = physics_file_data;
        model.raw_data.unknown_chunks = unknown_chunks;
        model.raw_data.chunked = true;
        model.raw_data.container_chunks = container_chunks;

        Ok(model)
    }

    /// Parse an M2 model from a reader
    pub fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        // Parse the header first
        let header = M2Header::parse(reader)?;

        // Get the version
        let _version = header
            .version()
            .ok_or(M2Error::UnsupportedVersion(header.version.to_string()))?;

        // Parse the name
        let name = if header.name.count > 0 {
            // Seek to the name
            reader.seek(SeekFrom::Start(header.name.offset as u64))?;

            // Read the name (null-terminated string)
            let name_bytes = read_array(reader, &header.name, |r| Ok(r.read_u8()?))?;

            // Convert to string, stopping at null terminator
            let name_end = name_bytes
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(name_bytes.len());
            let name_str = String::from_utf8_lossy(&name_bytes[..name_end]).to_string();
            Some(name_str)
        } else {
            None
        };

        // Parse global sequences
        let global_sequences =
            read_array(reader, &header.global_sequences, |r| Ok(r.read_u32_le()?))?;

        // Parse animations
        let animations = read_array(reader, &header.animations.convert(), |r| {
            M2Animation::parse(r, header.version)
        })?;

        // Parse animation lookups
        let animation_lookup =
            read_array(reader, &header.animation_lookup, |r| Ok(r.read_u16_le()?))?;
        let playable_animation_lookup = match &header.playable_animation_lookup {
            Some(array) => read_array(reader, array, |r| Ok(r.read_u16_le()?))?,
            None => Vec::new(),
        };

        // Parse bones
        // Special handling for BC item files with 203 bones
        let bones = if header.version == 260 && header.bones.count == 203 {
            // Check if this might be an item file with bone indices instead of bone structures
            let current_pos = reader.stream_position()?;
            let file_size = reader.seek(SeekFrom::End(0))?;
            reader.seek(SeekFrom::Start(current_pos))?; // Restore position

            let bone_size = 92; // BC bone size
            let expected_end = header.bones.offset as u64 + (header.bones.count as u64 * bone_size);

            if expected_end > file_size {
                // File is too small to contain 203 bone structures
                // This is likely a BC item file where "bones" is actually a bone lookup table

                // Skip the bone lookup table for now - we'll handle it differently
                Vec::new()
            } else {
                // File is large enough, parse normally
                read_array(reader, &header.bones.convert(), |r| {
                    M2Bone::parse(r, header.version)
                })?
            }
        } else {
            // Normal bone parsing for other versions
            read_array(reader, &header.bones.convert(), |r| {
                M2Bone::parse(r, header.version)
            })?
        };

        // Parse key bone lookups
        let key_bone_lookup =
            read_array(reader, &header.key_bone_lookup, |r| Ok(r.read_u16_le()?))?;

        // Parse vertices with bone index validation
        let bone_count = header.bones.count;
        let vertices = read_array(reader, &header.vertices.convert(), |r| {
            // CRITICAL FIX: Use validated parsing to prevent out-of-bounds bone references
            M2Vertex::parse_with_validation(
                r,
                header.version,
                Some(bone_count),
                crate::chunks::vertex::ValidationMode::default(),
            )
        })?;

        // Parse textures
        let textures = read_array(reader, &header.textures.convert(), |r| {
            M2Texture::parse(r, header.version)
        })?;

        // Parse materials (render flags)
        let materials = read_array(reader, &header.render_flags.convert(), |r| {
            M2Material::parse(r, header.version)
        })?;

        // Parse particle emitters. These are cosmetic, and the vanilla (v256) layout is not fully
        // pinned down — a malformed read here must not fail the *whole* model parse. Degrade to an
        // empty list. See https://github.com/wowemulation-dev/warcraft-rs/issues/56.
        let particle_emitters = read_array(reader, &header.particle_emitters.convert(), |r| {
            M2ParticleEmitter::parse(r, header.version)
        })
        .unwrap_or_else(|e| {
            log::warn!("M2: skipping particle emitters (parse error: {e})");
            Vec::new()
        });

        // Parse ribbon emitters
        let ribbon_emitters = read_array(reader, &header.ribbon_emitters.convert(), |r| {
            M2RibbonEmitter::parse(r, header.version)
        })?;

        // Parse texture animations. Cosmetic; degrade to empty on a malformed read rather than
        // failing the whole model. See https://github.com/wowemulation-dev/warcraft-rs/issues/56.
        let texture_animations = read_array(reader, &header.texture_animations.convert(), |r| {
            M2TextureAnimation::parse_versioned(r, header.version)
        })
        .unwrap_or_else(|e| {
            log::warn!("M2: skipping texture animations (parse error: {e})");
            Vec::new()
        });

        // Parse color animations
        let color_animations = read_array(reader, &header.color_animations.convert(), |r| {
            M2ColorAnimation::parse_versioned(r, header.version)
        })?;

        // Parse transparency animations (stored in header.transparency_lookup field,
        // which despite its name contains M2TransparencyAnimation structures, not lookup indices)
        let transparency_animations =
            read_array(reader, &header.transparency_lookup.convert(), |r| {
                M2TransparencyAnimation::parse_versioned(r, header.version)
            })?;

        // Parse events (timeline triggers for sounds, effects, etc.)
        let events = read_array(reader, &header.events.convert(), |r| {
            M2Event::parse(r, header.version)
        })?;

        // Parse attachments (attach points for weapons, effects, etc.)
        let attachments = read_array(reader, &header.attachments.convert(), |r| {
            M2Attachment::parse(r, header.version)
        })?;

        // Parse cameras
        let cameras = read_array(reader, &header.cameras.convert(), |r| {
            M2Camera::parse(r, header.version)
        })?;

        // Parse lights. Cosmetic; degrade to empty on a malformed read rather than failing the whole
        // model. See https://github.com/wowemulation-dev/warcraft-rs/issues/56.
        let lights = read_array(reader, &header.lights.convert(), |r| {
            M2Light::parse(r, header.version)
        })
        .unwrap_or_else(|e| {
            log::warn!("M2: skipping lights (parse error: {e})");
            Vec::new()
        });

        // Collect raw animation keyframe data for bones before constructing raw_data
        let bone_animation_data =
            collect_bone_animation_data(reader, &bones, &animations, header.version)?;

        // Collect raw animation keyframe data for particle emitters (cosmetic; degrade to empty).
        let particle_animation_data =
            collect_particle_animation_data(reader, &particle_emitters, header.version)
                .unwrap_or_default();

        // Collect raw animation keyframe data for ribbon emitters
        let ribbon_animation_data =
            collect_ribbon_animation_data(reader, &ribbon_emitters, header.version)?;

        // Collect raw animation keyframe data for texture animations (cosmetic; degrade to empty).
        let texture_animation_data =
            collect_texture_animation_data(reader, &texture_animations, header.version)
                .unwrap_or_default();

        // Collect raw animation keyframe data for color animations
        let color_animation_data =
            collect_color_animation_data(reader, &color_animations, header.version)?;

        // Collect raw animation keyframe data for transparency animations
        let transparency_animation_data =
            collect_transparency_animation_data(reader, &transparency_animations, header.version)?;

        // Collect raw event track data
        let event_data = collect_event_data(reader, &events, header.version)?;

        // Collect raw animation keyframe data for attachments
        let attachment_animation_data =
            collect_attachment_animation_data(reader, &attachments, header.version)?;

        // Collect raw animation keyframe data for cameras
        let camera_animation_data =
            collect_camera_animation_data(reader, &cameras, header.version)?;

        // Collect raw animation keyframe data for lights (cosmetic; degrade to empty).
        let light_animation_data =
            collect_light_animation_data(reader, &lights, header.version).unwrap_or_default();

        // Collect embedded skin data for pre-WotLK models (version <= 263)
        let embedded_skins = collect_embedded_skin_data(reader, &header)?;

        // Parse raw data for other sections
        // These are sections we won't fully parse yet but want to preserve
        let mut raw_data = M2RawData {
            playable_animation_lookup,
            bone_animation_data,
            embedded_skins,
            particle_animation_data,
            ribbon_animation_data,
            texture_animation_data,
            color_animation_data,
            transparency_animation_data,
            event_data,
            attachment_animation_data,
            camera_animation_data,
            light_animation_data,
            transparency_lookup_table: read_array(
                reader,
                &header.transparency_lookup_table,
                |r| Ok(r.read_u16_le()?),
            )?,
            texture_animation_lookup: read_array(reader, &header.texture_animation_lookup, |r| {
                Ok(r.read_u16_le()?)
            })?,
            bone_lookup_table: read_array(reader, &header.bone_lookup_table, |r| {
                Ok(r.read_u16_le()?)
            })?,
            texture_lookup_table: read_array(reader, &header.texture_lookup_table, |r| {
                Ok(r.read_u16_le()?)
            })?,
            texture_units: read_array(reader, &header.texture_units, |r| Ok(r.read_u16_le()?))?,
            camera_lookup_table: read_array(reader, &header.camera_lookup_table, |r| {
                Ok(r.read_u16_le()?)
            })?,
            // Bounding data - read as raw bytes for preservation during conversion
            bounding_triangles: read_raw_bytes(reader, &header.bounding_triangles, 2)?, // u16 indices
            bounding_vertices: read_raw_bytes(reader, &header.bounding_vertices, 12)?,  // C3Vector
            bounding_normals: read_raw_bytes(reader, &header.bounding_normals, 12)?,    // C3Vector
            // Attachment lookup table
            attachment_lookup_table: read_array(reader, &header.attachment_lookup_table, |r| {
                Ok(r.read_u16_le()?)
            })?,
            ..Default::default()
        };

        // Preserve remaining raw sections that are not modeled as typed data.
        raw_data.color_replacements = if header.color_replacements.count > 0 {
            read_raw_bytes(reader, &header.color_replacements.convert(), 4)?
        } else {
            Vec::new()
        };
        raw_data.texture_flipbooks = match &header.texture_flipbooks {
            Some(array) if array.count > 0 => Some(read_raw_bytes(reader, &array.convert(), 4)?),
            Some(_) => Some(Vec::new()),
            None => None,
        };
        raw_data.blend_map_overrides = match &header.blend_map_overrides {
            Some(array) if array.count > 0 => Some(read_raw_bytes(reader, &array.convert(), 4)?),
            Some(_) => Some(Vec::new()),
            None => None,
        };
        raw_data.texture_combiner_combos = match &header.texture_combiner_combos {
            Some(array) if array.count > 0 => Some(read_raw_bytes(reader, &array.convert(), 2)?),
            Some(_) => Some(Vec::new()),
            None => None,
        };

        Ok(Self {
            header,
            name,
            global_sequences,
            animations,
            animation_lookup,
            bones,
            key_bone_lookup,
            vertices,
            textures,
            materials,
            particle_emitters,
            ribbon_emitters,
            texture_animations,
            color_animations,
            transparency_animations,
            events,
            attachments,
            cameras,
            lights,
            raw_data,
            skin_file_ids: None,
            animation_file_ids: None,
            texture_file_ids: None,
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: None,
            parent_animation_blacklist: None,
            parent_animation_data: None,
            waterfall_effect: None,
            edge_fade_data: None,
            model_alpha_data: None,
            lighting_details: None,
            recursive_particle_ids: None,
            geometry_particle_ids: None,
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        })
    }

    /// Load an M2 model from a file with format detection
    pub fn load<P: AsRef<Path>>(path: P) -> Result<M2Format> {
        let mut file = File::open(path)?;
        parse_m2(&mut file)
    }

    /// Load a legacy M2 model from a file
    pub fn load_legacy<P: AsRef<Path>>(path: P) -> Result<Self> {
        let mut file = File::open(path)?;
        Self::parse_legacy(&mut file)
    }

    /// Save an M2 model to a file
    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        let mut file = File::create(path)?;
        self.write(&mut file)
    }

    fn checked_fields_match(&self, reparsed: &M2Model) -> bool {
        let raw = &self.raw_data;
        let reparsed_raw = &reparsed.raw_data;
        self.header.version == reparsed.header.version
            && self.header.flags == reparsed.header.flags
            && self.header.num_skin_profiles == reparsed.header.num_skin_profiles
            && self.name == reparsed.name
            && self.global_sequences == reparsed.global_sequences
            && self.animation_lookup == reparsed.animation_lookup
            && self.key_bone_lookup == reparsed.key_bone_lookup
            && self.animations.len() == reparsed.animations.len()
            && self.bones.len() == reparsed.bones.len()
            && self.vertices.len() == reparsed.vertices.len()
            && self.textures.len() == reparsed.textures.len()
            && self.materials.len() == reparsed.materials.len()
            && self.particle_emitters.len() == reparsed.particle_emitters.len()
            && self.ribbon_emitters.len() == reparsed.ribbon_emitters.len()
            && self.texture_animations.len() == reparsed.texture_animations.len()
            && self.color_animations.len() == reparsed.color_animations.len()
            && self.transparency_animations.len() == reparsed.transparency_animations.len()
            && self.events.len() == reparsed.events.len()
            && self.attachments.len() == reparsed.attachments.len()
            && self.cameras.len() == reparsed.cameras.len()
            && self.lights.len() == reparsed.lights.len()
            && raw.playable_animation_lookup == reparsed_raw.playable_animation_lookup
            && raw.bone_animation_data.len() == reparsed_raw.bone_animation_data.len()
            && raw.embedded_skins.len() == reparsed_raw.embedded_skins.len()
            && raw.particle_animation_data.len() == reparsed_raw.particle_animation_data.len()
            && raw.ribbon_animation_data.len() == reparsed_raw.ribbon_animation_data.len()
            && raw.texture_animation_data.len() == reparsed_raw.texture_animation_data.len()
            && raw.color_animation_data.len() == reparsed_raw.color_animation_data.len()
            && raw.transparency_animation_data.len()
                == reparsed_raw.transparency_animation_data.len()
            && raw.event_data.len() == reparsed_raw.event_data.len()
            && raw.attachment_animation_data.len() == reparsed_raw.attachment_animation_data.len()
            && raw.camera_animation_data.len() == reparsed_raw.camera_animation_data.len()
            && raw.light_animation_data.len() == reparsed_raw.light_animation_data.len()
            && raw.color_replacements == reparsed_raw.color_replacements
            && raw.bone_lookup_table == reparsed_raw.bone_lookup_table
            && raw.texture_lookup_table == reparsed_raw.texture_lookup_table
            && raw.texture_units == reparsed_raw.texture_units
            && raw.transparency_lookup_table == reparsed_raw.transparency_lookup_table
            && raw.texture_animation_lookup == reparsed_raw.texture_animation_lookup
            && raw.attachment_lookup_table == reparsed_raw.attachment_lookup_table
            && raw.camera_lookup_table == reparsed_raw.camera_lookup_table
            && raw.texture_flipbooks == reparsed_raw.texture_flipbooks
            && raw.blend_map_overrides == reparsed_raw.blend_map_overrides
            && raw.texture_combiner_combos == reparsed_raw.texture_combiner_combos
            && raw.chunked == reparsed_raw.chunked
            && raw.container_chunks == reparsed_raw.container_chunks
            && self.skin_file_ids.as_ref().map(|ids| &ids.ids)
                == reparsed.skin_file_ids.as_ref().map(|ids| &ids.ids)
            && self.texture_file_ids.as_ref().map(|ids| &ids.ids)
                == reparsed.texture_file_ids.as_ref().map(|ids| &ids.ids)
    }

    /// Validate, serialize, reparse, and revalidate an M2 model before writing.
    ///
    /// The writer receives no bytes if validation, reparsing, semantic
    /// comparison, or idempotence checks fail. This gate targets legacy MD20
    /// files used by clients through 5.4.8.
    pub fn write_checked<W: Write + Seek>(&self, writer: &mut W) -> Result<()> {
        self.validate()?;
        if self.raw_data.chunked {
            let mut payload = Cursor::new(Vec::new());
            self.write(&mut payload)?;
            let payload = payload.into_inner();
            let mut buffer = Cursor::new(Vec::new());
            self.write_chunked_with_payload(&mut buffer, &payload)?;
            let bytes = buffer.into_inner();
            let reparsed_format = parse_m2(&mut Cursor::new(&bytes))?;
            if !reparsed_format.is_chunked() {
                return Err(M2Error::ValidationError(
                    "chunked M2 reparse did not return chunked container".to_string(),
                ));
            }
            let reparsed = reparsed_format.model();
            reparsed.validate()?;
            if !self.checked_fields_match(reparsed) {
                return Err(M2Error::ValidationError(
                    "serialized chunked M2 model changed semantic fields after reparse".to_string(),
                ));
            }
            let mut second = Cursor::new(Vec::new());
            reparsed.write_chunked(&mut second)?;
            if second.into_inner() != bytes {
                return Err(M2Error::ValidationError(
                    "serialized chunked M2 model is not idempotent after reparse".to_string(),
                ));
            }
            writer.write_all(&bytes)?;
            return Ok(());
        }
        let mut buffer = Cursor::new(Vec::new());
        self.write(&mut buffer)?;
        let bytes = buffer.into_inner();
        let reparsed = M2Model::parse(&mut Cursor::new(&bytes))?;
        reparsed.validate()?;
        if !self.checked_fields_match(&reparsed) {
            return Err(M2Error::ValidationError(
                "serialized M2 model changed semantic fields after reparse".to_string(),
            ));
        }
        let mut second = Cursor::new(Vec::new());
        reparsed.write(&mut second)?;
        if second.into_inner() != bytes {
            return Err(M2Error::ValidationError(
                "serialized M2 model is not idempotent after reparse".to_string(),
            ));
        }
        writer.write_all(&bytes)?;
        Ok(())
    }

    /// Write an MD21 chunked container with a fresh MD20 payload and preserved
    /// non-MD21 chunk payloads.
    ///
    /// # Errors
    ///
    /// Returns serialization errors for the inner MD20 payload or chunk-size
    /// overflow.
    pub fn write_chunked<W: Write>(&self, writer: &mut W) -> Result<()> {
        let mut payload = Cursor::new(Vec::new());
        self.write(&mut payload)?;
        let payload = payload.into_inner();
        self.write_chunked_with_payload(writer, &payload)
    }

    fn write_chunked_with_payload<W: Write>(&self, writer: &mut W, payload: &[u8]) -> Result<()> {
        let payload_size = u32::try_from(payload.len()).map_err(|_| {
            M2Error::ValidationError("chunked MD21 payload exceeds u32 size".to_string())
        })?;
        writer.write_all(&M2_MAGIC_CHUNKED)?;
        writer.write_all(&payload_size.to_le_bytes())?;
        writer.write_all(payload)?;
        for (magic, chunk_payload) in &self.raw_data.container_chunks {
            let chunk_size = u32::try_from(chunk_payload.len()).map_err(|_| {
                M2Error::ValidationError("chunk payload exceeds u32 size".to_string())
            })?;
            writer.write_all(magic)?;
            writer.write_all(&chunk_size.to_le_bytes())?;
            writer.write_all(chunk_payload)?;
        }
        Ok(())
    }

    /// Validated in-memory M2 serialization.
    pub fn to_bytes_checked(&self) -> Result<Vec<u8>> {
        let mut writer = Cursor::new(Vec::new());
        self.write_checked(&mut writer)?;
        Ok(writer.into_inner())
    }

    /// Write an M2 model to a writer
    pub fn write<W: Write + Seek>(&self, writer: &mut W) -> Result<()> {
        // We need to recalculate all offsets and build the file in memory
        let mut data_section = Vec::new();
        let mut header = self.header.clone();

        // Start with header size (will be written last)
        let header_size = self.calculate_header_size();
        let mut current_offset = header_size as u32;

        // Write name
        if let Some(ref name) = self.name {
            let name_bytes = name.as_bytes();
            let name_len = name_bytes.len() as u32 + 1; // +1 for null terminator
            header.name = M2Array::new(name_len, current_offset);

            data_section.extend_from_slice(name_bytes);
            data_section.push(0); // Null terminator
            current_offset += name_len;
        } else {
            header.name = M2Array::new(0, 0);
        }

        // Write global sequences
        if !self.global_sequences.is_empty() {
            header.global_sequences =
                M2Array::new(self.global_sequences.len() as u32, current_offset);

            for &seq in &self.global_sequences {
                data_section.extend_from_slice(&seq.to_le_bytes());
            }

            current_offset += (self.global_sequences.len() * std::mem::size_of::<u32>()) as u32;
        } else {
            header.global_sequences = M2Array::new(0, 0);
        }

        // Write animations
        if !self.animations.is_empty() {
            header.animations = M2Array::new(self.animations.len() as u32, current_offset);

            let mut animations_bytes = 0usize;
            for anim in &self.animations {
                // For each animation, write its data
                let mut anim_data = Vec::new();
                anim.write(&mut anim_data, header.version)?;
                animations_bytes += anim_data.len();
                data_section.extend_from_slice(&anim_data);
            }

            current_offset += animations_bytes as u32;
        } else {
            header.animations = M2Array::new(0, 0);
        }

        // Write animation lookups
        if !self.animation_lookup.is_empty() {
            header.animation_lookup =
                M2Array::new(self.animation_lookup.len() as u32, current_offset);

            for &lookup in &self.animation_lookup {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset += (self.animation_lookup.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.animation_lookup = M2Array::new(0, 0);
        }

        // Write playable animation lookup (Vanilla/TBC)
        if header.version <= 263 {
            if !self.raw_data.playable_animation_lookup.is_empty() {
                header.playable_animation_lookup = Some(M2Array::new(
                    self.raw_data.playable_animation_lookup.len() as u32,
                    current_offset,
                ));
                for &lookup in &self.raw_data.playable_animation_lookup {
                    data_section.extend_from_slice(&lookup.to_le_bytes());
                }
                current_offset += (self.raw_data.playable_animation_lookup.len() * 2) as u32;
            } else {
                header.playable_animation_lookup = Some(M2Array::new(0, 0));
            }
        } else {
            header.playable_animation_lookup = None;
        }

        // Write bones with animation data preservation
        // If we have collected bone animation data, write it with relocated offsets.
        // Otherwise, write static bones (zeroed animation tracks).
        if !self.bones.is_empty() {
            header.bones = M2Array::new(self.bones.len() as u32, current_offset);

            // Calculate bone structure size based on version
            let bone_size = if header.version < 260 {
                108 // Vanilla: no boneNameCRC, 28-byte M2Tracks
            } else if header.version < 264 {
                112 // TBC: boneNameCRC, 28-byte M2Tracks
            } else {
                88 // WotLK+: boneNameCRC, 20-byte M2Tracks (no ranges)
            };

            // Calculate where animation data will be written (after all bone structures)
            let bones_total_size = self.bones.len() * bone_size;
            let anim_data_start = current_offset + bones_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.bone_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                // Multiple bones can share animation data (same original offset).
                // We only write shared data once and reuse the same new offset.
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.bone_animation_data {
                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }

                    // Map ranges offset (pre-WotLK only, skip if already mapped)
                    if let (Some(ranges), Some(orig_offset)) =
                        (&anim.ranges, anim.original_ranges_offset)
                        && let Entry::Vacant(e) = offset_map.entry(orig_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += ranges.len() as u32;
                    }
                }

                // Write bones with relocated offsets
                for bone in &self.bones {
                    let mut relocated_bone = bone.clone();
                    relocate_bone_track_offsets(&mut relocated_bone, &offset_map);

                    let mut bone_data = Vec::new();
                    relocated_bone.write(&mut bone_data, header.version)?;
                    data_section.extend_from_slice(&bone_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.bone_animation_data {
                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes_with_external(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                            &anim.external_sequences,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes_with_external(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                            &anim.external_sequences,
                        );
                    }

                    // Write ranges only if not already written
                    if let (Some(ranges), Some(orig_offset)) =
                        (&anim.ranges, anim.original_ranges_offset)
                        && written_offsets.insert(orig_offset)
                    {
                        data_section.extend_from_slice(ranges);
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write static bones (zeroed tracks)
                for bone in &self.bones {
                    let mut static_bone = bone.clone();
                    static_bone.translation = M2TrackVec3::default();
                    static_bone.rotation = M2TrackQuat::default();
                    static_bone.scale = M2TrackVec3::default();

                    let mut bone_data = Vec::new();
                    static_bone.write(&mut bone_data, header.version)?;
                    data_section.extend_from_slice(&bone_data);
                }

                current_offset += bones_total_size as u32;
            }
        } else {
            header.bones = M2Array::new(0, 0);
        }

        // Write key bone lookups
        if !self.key_bone_lookup.is_empty() {
            header.key_bone_lookup =
                M2Array::new(self.key_bone_lookup.len() as u32, current_offset);

            for &lookup in &self.key_bone_lookup {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset += (self.key_bone_lookup.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.key_bone_lookup = M2Array::new(0, 0);
        }

        // Write vertices
        if !self.vertices.is_empty() {
            header.vertices = M2Array::new(self.vertices.len() as u32, current_offset);

            // Vertex size is always 48 bytes for all versions:
            // position (12) + bone_weights (4) + bone_indices (4) + normal (12) + tex_coords (8) + tex_coords2 (8)
            // Note: Secondary texture coordinates exist in ALL M2 versions (verified against vanilla files).
            let vertex_size = 48;

            for vertex in &self.vertices {
                let mut vertex_data = Vec::new();
                vertex.write(&mut vertex_data, header.version)?;
                data_section.extend_from_slice(&vertex_data);
            }

            current_offset += (self.vertices.len() * vertex_size) as u32;
        } else {
            header.vertices = M2Array::new(0, 0);
        }

        // Write textures
        if !self.textures.is_empty() {
            header.textures = M2Array::new(self.textures.len() as u32, current_offset);

            const TEXTURE_DEF_SIZE: usize = 16;
            let texture_defs_start = data_section.len();

            // Write the texture definitions first. Filename references are
            // patched after the filenames themselves have been appended.
            for texture in &self.textures {
                data_section.extend_from_slice(&(texture.texture_type as u32).to_le_bytes());
                data_section.extend_from_slice(&texture.flags.bits().to_le_bytes());
                data_section.extend_from_slice(&0u32.to_le_bytes());
                data_section.extend_from_slice(&0u32.to_le_bytes());
            }
            current_offset += (self.textures.len() * TEXTURE_DEF_SIZE) as u32;

            for (i, texture) in self.textures.iter().enumerate() {
                let string_data = &texture.filename.string.data;
                let array_count = texture.filename.array.count;
                let filename_len = if !string_data.is_empty() {
                    string_data.len() + 1
                } else if array_count > 0 {
                    1 // preserve an explicitly present empty string
                } else {
                    0
                };
                if filename_len == 0 {
                    continue;
                }

                let def_offset_in_data = texture_defs_start + i * TEXTURE_DEF_SIZE + 8;
                data_section[def_offset_in_data..def_offset_in_data + 4]
                    .copy_from_slice(&(filename_len as u32).to_le_bytes());
                data_section[def_offset_in_data + 4..def_offset_in_data + 8]
                    .copy_from_slice(&current_offset.to_le_bytes());

                data_section.extend_from_slice(string_data);
                data_section.push(0);
                current_offset += filename_len as u32;
            }
        } else {
            header.textures = M2Array::new(0, 0);
        }

        // Write materials (render flags)
        if !self.materials.is_empty() {
            header.render_flags = M2Array::new(self.materials.len() as u32, current_offset);

            for material in &self.materials {
                let mut material_data = Vec::new();
                material.write(&mut material_data, header.version)?;
                data_section.extend_from_slice(&material_data);
            }

            // Material is always 4 bytes: flags (u16) + blending_mode (u16)
            current_offset += (self.materials.len() * 4) as u32;
        } else {
            header.render_flags = M2Array::new(0, 0);
        }

        // Write bone lookup table
        if !self.raw_data.bone_lookup_table.is_empty() {
            header.bone_lookup_table =
                M2Array::new(self.raw_data.bone_lookup_table.len() as u32, current_offset);

            for &lookup in &self.raw_data.bone_lookup_table {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset +=
                (self.raw_data.bone_lookup_table.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.bone_lookup_table = M2Array::new(0, 0);
        }

        // Write texture lookup table
        if !self.raw_data.texture_lookup_table.is_empty() {
            header.texture_lookup_table = M2Array::new(
                self.raw_data.texture_lookup_table.len() as u32,
                current_offset,
            );

            for &lookup in &self.raw_data.texture_lookup_table {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset +=
                (self.raw_data.texture_lookup_table.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.texture_lookup_table = M2Array::new(0, 0);
        }

        // Write texture units
        if !self.raw_data.texture_units.is_empty() {
            header.texture_units =
                M2Array::new(self.raw_data.texture_units.len() as u32, current_offset);

            for &unit in &self.raw_data.texture_units {
                data_section.extend_from_slice(&unit.to_le_bytes());
            }

            current_offset +=
                (self.raw_data.texture_units.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.texture_units = M2Array::new(0, 0);
        }

        // Write transparency lookup table
        if !self.raw_data.transparency_lookup_table.is_empty() {
            header.transparency_lookup_table = M2Array::new(
                self.raw_data.transparency_lookup_table.len() as u32,
                current_offset,
            );

            for &lookup in &self.raw_data.transparency_lookup_table {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset +=
                (self.raw_data.transparency_lookup_table.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.transparency_lookup_table = M2Array::new(0, 0);
        }

        // Write texture animation lookup
        if !self.raw_data.texture_animation_lookup.is_empty() {
            header.texture_animation_lookup = M2Array::new(
                self.raw_data.texture_animation_lookup.len() as u32,
                current_offset,
            );

            for &lookup in &self.raw_data.texture_animation_lookup {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }

            current_offset +=
                (self.raw_data.texture_animation_lookup.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.texture_animation_lookup = M2Array::new(0, 0);
        }

        // Write bounding triangles
        if !self.raw_data.bounding_triangles.is_empty() {
            // bounding_triangles count is number of u16 values (3 per triangle)
            let count = self.raw_data.bounding_triangles.len() / 2;
            header.bounding_triangles = M2Array::new(count as u32, current_offset);
            data_section.extend_from_slice(&self.raw_data.bounding_triangles);
            current_offset += self.raw_data.bounding_triangles.len() as u32;
        } else {
            header.bounding_triangles = M2Array::new(0, 0);
        }

        // Write bounding vertices
        if !self.raw_data.bounding_vertices.is_empty() {
            // bounding_vertices are C3Vector (12 bytes each)
            let count = self.raw_data.bounding_vertices.len() / 12;
            header.bounding_vertices = M2Array::new(count as u32, current_offset);
            data_section.extend_from_slice(&self.raw_data.bounding_vertices);
            current_offset += self.raw_data.bounding_vertices.len() as u32;
        } else {
            header.bounding_vertices = M2Array::new(0, 0);
        }

        // Write bounding normals
        if !self.raw_data.bounding_normals.is_empty() {
            // bounding_normals are C3Vector (12 bytes each)
            let count = self.raw_data.bounding_normals.len() / 12;
            header.bounding_normals = M2Array::new(count as u32, current_offset);
            data_section.extend_from_slice(&self.raw_data.bounding_normals);
            current_offset += self.raw_data.bounding_normals.len() as u32;
        } else {
            header.bounding_normals = M2Array::new(0, 0);
        }

        // Write attachment lookup table
        if !self.raw_data.attachment_lookup_table.is_empty() {
            header.attachment_lookup_table = M2Array::new(
                self.raw_data.attachment_lookup_table.len() as u32,
                current_offset,
            );
            for &lookup in &self.raw_data.attachment_lookup_table {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }
            current_offset +=
                (self.raw_data.attachment_lookup_table.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.attachment_lookup_table = M2Array::new(0, 0);
        }

        // Write camera lookup table
        if !self.raw_data.camera_lookup_table.is_empty() {
            header.camera_lookup_table = M2Array::new(
                self.raw_data.camera_lookup_table.len() as u32,
                current_offset,
            );
            for &lookup in &self.raw_data.camera_lookup_table {
                data_section.extend_from_slice(&lookup.to_le_bytes());
            }
            current_offset +=
                (self.raw_data.camera_lookup_table.len() * std::mem::size_of::<u16>()) as u32;
        } else {
            header.camera_lookup_table = M2Array::new(0, 0);
        }

        // Write embedded skin data for pre-WotLK versions (version <= 263)
        if header.version <= 263 && !self.raw_data.embedded_skins.is_empty() {
            // Calculate total size needed for all embedded skin data:
            // 1. ModelView structures (44 bytes each)
            // 2. All referenced data arrays (indices, triangles, properties, submeshes, batches)

            const MODEL_VIEW_SIZE: u32 = 44;
            let model_view_count = self.raw_data.embedded_skins.len() as u32;

            // Header.views points to the ModelView structures
            let model_views_offset = current_offset;
            header.views = M2Array::new(model_view_count, model_views_offset);

            // Phase 1: Calculate all new offsets for all skins before writing anything
            let mut data_offset = model_views_offset + (model_view_count * MODEL_VIEW_SIZE);
            let submesh_size = if header.version < 260 { 32 } else { 48 };

            // Store calculated offsets for each skin
            struct SkinOffsets {
                indices_offset: u32,
                triangles_offset: u32,
                properties_offset: u32,
                submeshes_offset: u32,
                batches_offset: u32,
            }

            let mut all_offsets = Vec::with_capacity(self.raw_data.embedded_skins.len());

            for skin in &self.raw_data.embedded_skins {
                let indices_offset = if skin.indices.is_empty() {
                    0
                } else {
                    let offset = data_offset;
                    data_offset += skin.indices.len() as u32;
                    offset
                };

                let triangles_offset = if skin.triangles.is_empty() {
                    0
                } else {
                    let offset = data_offset;
                    data_offset += skin.triangles.len() as u32;
                    offset
                };

                let properties_offset = if skin.properties.is_empty() {
                    0
                } else {
                    let offset = data_offset;
                    data_offset += skin.properties.len() as u32;
                    offset
                };

                let submeshes_offset = if skin.submeshes.is_empty() {
                    0
                } else {
                    let offset = data_offset;
                    data_offset += skin.submeshes.len() as u32;
                    offset
                };

                let batches_offset = if skin.batches.is_empty() {
                    0
                } else {
                    let offset = data_offset;
                    data_offset += skin.batches.len() as u32;
                    offset
                };

                all_offsets.push(SkinOffsets {
                    indices_offset,
                    triangles_offset,
                    properties_offset,
                    submeshes_offset,
                    batches_offset,
                });
            }

            // Phase 2: Write all ModelView structures with calculated offsets
            for (skin, offsets) in self.raw_data.embedded_skins.iter().zip(all_offsets.iter()) {
                // Calculate counts from data sizes
                let n_indices = (skin.indices.len() / 2) as u32;
                let n_triangles = (skin.triangles.len() / 2) as u32;
                let n_properties = (skin.properties.len() / 4) as u32;
                let n_submeshes = if skin.submeshes.is_empty() {
                    0
                } else {
                    (skin.submeshes.len() / submesh_size) as u32
                };
                let n_batches = (skin.batches.len() / 24) as u32;

                // Extract bone_count_max from original ModelView (last 4 bytes)
                let bone_count_max = if skin.model_view.len() >= 44 {
                    u32::from_le_bytes([
                        skin.model_view[40],
                        skin.model_view[41],
                        skin.model_view[42],
                        skin.model_view[43],
                    ])
                } else {
                    0
                };

                // Write ModelView structure (44 bytes: 5 M2Arrays + bone_count_max)
                data_section.extend_from_slice(&n_indices.to_le_bytes());
                data_section.extend_from_slice(&offsets.indices_offset.to_le_bytes());
                data_section.extend_from_slice(&n_triangles.to_le_bytes());
                data_section.extend_from_slice(&offsets.triangles_offset.to_le_bytes());
                data_section.extend_from_slice(&n_properties.to_le_bytes());
                data_section.extend_from_slice(&offsets.properties_offset.to_le_bytes());
                data_section.extend_from_slice(&n_submeshes.to_le_bytes());
                data_section.extend_from_slice(&offsets.submeshes_offset.to_le_bytes());
                data_section.extend_from_slice(&n_batches.to_le_bytes());
                data_section.extend_from_slice(&offsets.batches_offset.to_le_bytes());
                data_section.extend_from_slice(&bone_count_max.to_le_bytes());
            }

            // Phase 3: Write all data arrays in the same order as offsets were calculated
            for skin in &self.raw_data.embedded_skins {
                if !skin.indices.is_empty() {
                    data_section.extend_from_slice(&skin.indices);
                }
                if !skin.triangles.is_empty() {
                    data_section.extend_from_slice(&skin.triangles);
                }
                if !skin.properties.is_empty() {
                    data_section.extend_from_slice(&skin.properties);
                }
                if !skin.submeshes.is_empty() {
                    data_section.extend_from_slice(&skin.submeshes);
                }
                if !skin.batches.is_empty() {
                    data_section.extend_from_slice(&skin.batches);
                }
            }

            current_offset = data_offset;
        }

        // Write particle emitters with animation data preservation
        // Similar pattern to bones - write structures with relocated offsets, then animation data
        if !self.particle_emitters.is_empty() {
            header.particle_emitters =
                M2Array::new(self.particle_emitters.len() as u32, current_offset);

            // First, write all emitter structures to a temporary buffer to calculate their total size
            let mut temp_emitter_data = Vec::new();
            for emitter in &self.particle_emitters {
                let mut emitter_data = Vec::new();
                emitter.write(&mut emitter_data, header.version)?;
                temp_emitter_data.push(emitter_data);
            }
            let emitters_total_size: usize = temp_emitter_data.iter().map(|v| v.len()).sum();

            // Calculate where animation data will be written (after all emitter structures)
            let anim_data_start = current_offset + emitters_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.particle_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.particle_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }
                }

                // Write emitters with relocated offsets
                for emitter in &self.particle_emitters {
                    let mut relocated_emitter = emitter.clone();
                    relocate_particle_animation_offsets(&mut relocated_emitter, &offset_map);

                    let mut emitter_data = Vec::new();
                    relocated_emitter.write(&mut emitter_data, header.version)?;
                    data_section.extend_from_slice(&emitter_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.particle_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write emitters with zeroed animation tracks
                // This happens when we're creating new emitters or the source had no animations
                for emitter in &self.particle_emitters {
                    let mut static_emitter = emitter.clone();
                    // Zero out all animation blocks by setting them to default
                    static_emitter.emission_speed_animation = M2AnimationBlock::default();
                    static_emitter.speed_variation_animation = M2AnimationBlock::default();
                    static_emitter.vertical_range_animation = M2AnimationBlock::default();
                    static_emitter.horizontal_range_animation = M2AnimationBlock::default();
                    static_emitter.gravity_animation = M2AnimationBlock::default();
                    static_emitter.lifespan_animation = M2AnimationBlock::default();
                    static_emitter.emission_rate_animation = M2AnimationBlock::default();
                    static_emitter.emission_area_animation = M2AnimationBlock::default();
                    static_emitter.z_scale_animation = M2AnimationBlock::default();
                    static_emitter.z_source_animation = M2AnimationBlock::default();
                    static_emitter.enabled_in_animation = M2AnimationBlock::default();
                    static_emitter.xy_scale_animation = M2AnimationBlock::default();
                    static_emitter.color_animation = M2AnimationBlock::default();
                    static_emitter.transparency_animation = M2AnimationBlock::default();
                    static_emitter.size_animation = M2AnimationBlock::default();
                    static_emitter.intensity_animation = M2AnimationBlock::default();
                    static_emitter.spline_points = M2Array::new(0, 0);
                    static_emitter.color_ramp_timestamps = M2Array::new(0, 0);
                    static_emitter.color_ramp_keys = M2Array::new(0, 0);
                    static_emitter.alpha_ramp_timestamps = M2Array::new(0, 0);
                    static_emitter.alpha_ramp_keys = M2Array::new(0, 0);
                    static_emitter.scale_ramp_timestamps = M2Array::new(0, 0);
                    static_emitter.scale_ramp_keys = M2Array::new(0, 0);
                    static_emitter.head_uv_ramp_timestamps = M2Array::new(0, 0);
                    static_emitter.head_uv_ramp_keys = M2Array::new(0, 0);
                    static_emitter.tail_uv_ramp_timestamps = M2Array::new(0, 0);
                    static_emitter.tail_uv_ramp_keys = M2Array::new(0, 0);

                    let mut emitter_data = Vec::new();
                    static_emitter.write(&mut emitter_data, header.version)?;
                    data_section.extend_from_slice(&emitter_data);
                }

                current_offset += emitters_total_size as u32;
            }
        } else {
            header.particle_emitters = M2Array::new(0, 0);
        }

        // Write ribbon emitters with animation data preservation
        // Similar pattern to particle emitters - write structures with relocated offsets, then animation data
        if !self.ribbon_emitters.is_empty() {
            header.ribbon_emitters =
                M2Array::new(self.ribbon_emitters.len() as u32, current_offset);

            // First, write all emitter structures to a temporary buffer to calculate their total size
            let mut temp_emitter_data = Vec::new();
            for emitter in &self.ribbon_emitters {
                let mut emitter_data = Vec::new();
                emitter.write(&mut emitter_data, header.version)?;
                temp_emitter_data.push(emitter_data);
            }
            let emitters_total_size: usize = temp_emitter_data.iter().map(|v| v.len()).sum();

            // Calculate where animation data will be written (after all emitter structures)
            let anim_data_start = current_offset + emitters_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.ribbon_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.ribbon_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }
                }

                // Write emitters with relocated offsets
                for emitter in &self.ribbon_emitters {
                    let mut relocated_emitter = emitter.clone();
                    relocate_ribbon_animation_offsets(&mut relocated_emitter, &offset_map);

                    let mut emitter_data = Vec::new();
                    relocated_emitter.write(&mut emitter_data, header.version)?;
                    data_section.extend_from_slice(&emitter_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.ribbon_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write emitters with zeroed animation tracks
                // This happens when we're creating new emitters or the source had no animations
                for emitter in &self.ribbon_emitters {
                    let mut static_emitter = emitter.clone();
                    // Zero out all animation blocks by setting them to default
                    static_emitter.color_animation = M2AnimationBlock::default();
                    static_emitter.alpha_animation = M2AnimationBlock::default();
                    static_emitter.height_above_animation = M2AnimationBlock::default();
                    static_emitter.height_below_animation = M2AnimationBlock::default();
                    static_emitter.texture_slot_animation = M2AnimationBlock::default();
                    static_emitter.visibility_animation = M2AnimationBlock::default();

                    let mut emitter_data = Vec::new();
                    static_emitter.write(&mut emitter_data, header.version)?;
                    data_section.extend_from_slice(&emitter_data);
                }

                current_offset += emitters_total_size as u32;
            }
        } else {
            header.ribbon_emitters = M2Array::new(0, 0);
        }

        // Write texture animations with animation data preservation
        // Similar pattern to particle/ribbon emitters - write structures with relocated offsets, then animation data
        if !self.texture_animations.is_empty() {
            header.texture_animations =
                M2Array::new(self.texture_animations.len() as u32, current_offset);

            // First, write all animation structures to a temporary buffer to calculate their total size
            let mut temp_anim_data = Vec::new();
            for anim in &self.texture_animations {
                let mut anim_data = Vec::new();
                anim.write(&mut anim_data, header.version)?;
                temp_anim_data.push(anim_data);
            }
            let anims_total_size: usize = temp_anim_data.iter().map(|v| v.len()).sum();

            // Calculate where animation data will be written (after all animation structures)
            let anim_data_start = current_offset + anims_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.texture_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.texture_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }
                }

                // Write animations with relocated offsets
                for anim in &self.texture_animations {
                    let mut relocated_anim = anim.clone();
                    relocate_texture_animation_offsets(&mut relocated_anim, &offset_map);

                    let mut anim_data = Vec::new();
                    relocated_anim.write(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.texture_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write animations with zeroed animation tracks
                // This happens when we're creating new animations or the source had no keyframes
                for anim in &self.texture_animations {
                    let mut static_anim = anim.clone();
                    // Zero out all animation blocks by setting them to default
                    static_anim.translation = M2AnimationBlock::default();
                    static_anim.rotation = M2AnimationBlock::default();
                    static_anim.scaling = M2AnimationBlock::default();

                    let mut anim_data = Vec::new();
                    static_anim.write(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                current_offset += anims_total_size as u32;
            }
        } else {
            header.texture_animations = M2Array::new(0, 0);
        }

        // Write color animations with animation data preservation
        // Similar pattern to texture animations - write structures with relocated offsets, then animation data
        if !self.color_animations.is_empty() {
            header.color_animations =
                M2Array::new(self.color_animations.len() as u32, current_offset);

            // First, write all animation structures to a temporary buffer to calculate their total size
            let mut temp_anim_data = Vec::new();
            for anim in &self.color_animations {
                let mut anim_data = Vec::new();
                anim.write_versioned(&mut anim_data, header.version)?;
                temp_anim_data.push(anim_data);
            }
            let anims_total_size: usize = temp_anim_data.iter().map(|v| v.len()).sum();

            // Calculate where animation data will be written (after all animation structures)
            let anim_data_start = current_offset + anims_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.color_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.color_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }
                }

                // Write animations with relocated offsets
                for anim in &self.color_animations {
                    let mut relocated_anim = anim.clone();
                    relocate_color_animation_offsets(&mut relocated_anim, &offset_map);

                    let mut anim_data = Vec::new();
                    relocated_anim.write_versioned(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.color_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write animations with zeroed animation tracks
                for anim in &self.color_animations {
                    let mut static_anim = anim.clone();
                    // Zero out all animation blocks by setting them to default
                    static_anim.color = M2AnimationBlock::default();
                    static_anim.alpha = M2AnimationBlock::default();

                    let mut anim_data = Vec::new();
                    static_anim.write_versioned(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                current_offset += anims_total_size as u32;
            }
        } else {
            header.color_animations = M2Array::new(0, 0);
        }

        // Write transparency animations with animation data preservation
        // Note: header.transparency_lookup field contains M2TransparencyAnimation structures
        if !self.transparency_animations.is_empty() {
            header.transparency_lookup =
                M2Array::new(self.transparency_animations.len() as u32, current_offset);

            // First, write all animation structures to a temporary buffer to calculate their total size
            let mut temp_anim_data = Vec::new();
            for anim in &self.transparency_animations {
                let mut anim_data = Vec::new();
                anim.write_versioned(&mut anim_data, header.version)?;
                temp_anim_data.push(anim_data);
            }
            let anims_total_size: usize = temp_anim_data.iter().map(|v| v.len()).sum();

            // Calculate where animation data will be written (after all animation structures)
            let anim_data_start = current_offset + anims_total_size as u32;

            // Check if we have animation data to preserve
            if !self.raw_data.transparency_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut anim_data_offset = anim_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.transparency_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(anim_data_offset);
                        anim_data_offset += anim.values.len() as u32;
                    }
                }

                // Write animations with relocated offsets
                for anim in &self.transparency_animations {
                    let mut relocated_anim = anim.clone();
                    relocate_transparency_animation_offsets(&mut relocated_anim, &offset_map);

                    let mut anim_data = Vec::new();
                    relocated_anim.write_versioned(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.transparency_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = anim_data_offset;
            } else {
                // No animation data collected - write animations with zeroed animation tracks
                for anim in &self.transparency_animations {
                    let mut static_anim = anim.clone();
                    // Zero out all animation blocks by setting them to default
                    static_anim.alpha = M2AnimationBlock::default();

                    let mut anim_data = Vec::new();
                    static_anim.write_versioned(&mut anim_data, header.version)?;
                    data_section.extend_from_slice(&anim_data);
                }

                current_offset += anims_total_size as u32;
            }
        } else {
            header.transparency_lookup = M2Array::new(0, 0);
        }

        // ==============================
        // EVENTS SECTION
        // ==============================
        // Events are timeline triggers (sounds, effects) using simple M2Array<u32> for timestamps
        if !self.events.is_empty() {
            // Calculate offset from actual data_section length, not tracked current_offset
            let event_offset = self.calculate_header_size() + data_section.len();
            header.events = M2Array::new(self.events.len() as u32, event_offset as u32);

            // First, write all event structures to a temporary buffer to calculate their total size
            let mut temp_event_data = Vec::new();
            for event in &self.events {
                let mut event_data = Vec::new();
                event.write(&mut event_data, header.version)?;
                temp_event_data.push(event_data);
            }
            let events_total_size: usize = temp_event_data.iter().map(|v| v.len()).sum();

            // Calculate where event timestamp data will be written (after all event structures)
            let event_data_start = current_offset + events_total_size as u32;

            // Check if we have event data to preserve
            if !self.raw_data.event_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut event_data_offset = event_data_start;

                use std::collections::hash_map::Entry;

                for event_raw in &self.raw_data.event_data {
                    // Map ranges offset (skip if already mapped - shared data)
                    if !event_raw.ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(event_raw.original_ranges_offset)
                    {
                        e.insert(event_data_offset);
                        event_data_offset += event_raw.ranges.len() as u32;
                    }
                    // Map timestamps offset (skip if already mapped - shared data)
                    if !event_raw.timestamps.is_empty()
                        && let Entry::Vacant(e) =
                            offset_map.entry(event_raw.original_timestamps_offset)
                    {
                        e.insert(event_data_offset);
                        event_data_offset += event_raw.timestamps.len() as u32;
                    }
                }

                // Write events with relocated offsets
                for event in &self.events {
                    let mut relocated_event = event.clone();
                    relocate_event_offset(&mut relocated_event, &offset_map);

                    let mut event_data = Vec::new();
                    relocated_event.write(&mut event_data, header.version)?;
                    data_section.extend_from_slice(&event_data);
                }

                // Write event data (ranges and timestamps, only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for event_raw in &self.raw_data.event_data {
                    // Write ranges if not already written
                    if !event_raw.ranges.is_empty()
                        && written_offsets.insert(event_raw.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&event_raw.ranges);
                    }
                    // Write timestamps if not already written
                    if !event_raw.timestamps.is_empty()
                        && written_offsets.insert(event_raw.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &event_raw.timestamps,
                            event_raw.original_timestamps_offset,
                            event_raw.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = event_data_offset;
            } else {
                // No event data collected - write events with zeroed tracks
                for event in &self.events {
                    let mut static_event = event.clone();
                    // Zero out the event tracks
                    static_event.ranges = M2Array::default();
                    static_event.times = M2Array::default();

                    let mut event_data = Vec::new();
                    static_event.write(&mut event_data, header.version)?;
                    data_section.extend_from_slice(&event_data);
                }

                current_offset += events_total_size as u32;
            }
        } else {
            header.events = M2Array::new(0, 0);
        }

        // ==============================
        // ATTACHMENTS SECTION
        // ==============================
        // Attachments are attach points (weapons, effects) with scale animation
        if !self.attachments.is_empty() {
            // Calculate offset from actual data_section length, not tracked current_offset
            let attach_offset = self.calculate_header_size() + data_section.len();
            header.attachments = M2Array::new(self.attachments.len() as u32, attach_offset as u32);

            // First, write all attachment structures to a temporary buffer to calculate their total size
            let mut temp_attach_data = Vec::new();
            for attach in &self.attachments {
                let mut attach_data = Vec::new();
                attach.write(&mut attach_data, header.version)?;
                temp_attach_data.push(attach_data);
            }
            let attachs_total_size: usize = temp_attach_data.iter().map(|v| v.len()).sum();

            // Calculate where attachment animation data will be written (after all attachment structures)
            let attach_data_start = current_offset + attachs_total_size as u32;

            // Check if we have attachment animation data to preserve
            if !self.raw_data.attachment_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut attach_data_offset = attach_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.attachment_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(attach_data_offset);
                        attach_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(attach_data_offset);
                        attach_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(attach_data_offset);
                        attach_data_offset += anim.values.len() as u32;
                    }
                }

                // Write attachments with relocated offsets
                for attach in &self.attachments {
                    let mut relocated_attach = attach.clone();
                    relocate_attachment_animation_offsets(&mut relocated_attach, &offset_map);

                    let mut attach_data = Vec::new();
                    relocated_attach.write(&mut attach_data, header.version)?;
                    data_section.extend_from_slice(&attach_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.attachment_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = attach_data_offset;
            } else {
                // No attachment animation data collected - write attachments with zeroed animation tracks
                for attach in &self.attachments {
                    let mut static_attach = attach.clone();
                    // Zero out the scale animation block
                    static_attach.scale_animation = M2AnimationBlock::default();

                    let mut attach_data = Vec::new();
                    static_attach.write(&mut attach_data, header.version)?;
                    data_section.extend_from_slice(&attach_data);
                }

                current_offset += attachs_total_size as u32;
            }
        } else {
            header.attachments = M2Array::new(0, 0);
        }

        // ==============================
        // CAMERAS SECTION
        // ==============================
        // Cameras have position, target_position, and roll animation tracks
        if !self.cameras.is_empty() {
            // Calculate offset from actual data_section length, not tracked current_offset
            let camera_offset = self.calculate_header_size() + data_section.len();
            header.cameras = M2Array::new(self.cameras.len() as u32, camera_offset as u32);

            // First, write all camera structures to a temporary buffer to calculate their total size
            let mut temp_camera_data = Vec::new();
            for camera in &self.cameras {
                let mut camera_data = Vec::new();
                camera.write(&mut camera_data, header.version)?;
                temp_camera_data.push(camera_data);
            }
            let cameras_total_size: usize = temp_camera_data.iter().map(|v| v.len()).sum();

            // Calculate where camera animation data will be written (after all camera structures)
            let camera_data_start = current_offset + cameras_total_size as u32;

            // Check if we have camera animation data to preserve
            if !self.raw_data.camera_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut camera_data_offset = camera_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.camera_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(camera_data_offset);
                        camera_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(camera_data_offset);
                        camera_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(camera_data_offset);
                        camera_data_offset += anim.values.len() as u32;
                    }
                }

                // Write cameras with relocated offsets
                for camera in &self.cameras {
                    let mut relocated_camera = camera.clone();
                    relocate_camera_animation_offsets(&mut relocated_camera, &offset_map);

                    let mut camera_data = Vec::new();
                    relocated_camera.write(&mut camera_data, header.version)?;
                    data_section.extend_from_slice(&camera_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.camera_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = camera_data_offset;
            } else {
                // No camera animation data collected - write cameras with zeroed animation tracks
                for camera in &self.cameras {
                    let mut static_camera = camera.clone();
                    // Zero out all animation blocks
                    static_camera.position_animation = M2AnimationBlock::default();
                    static_camera.target_position_animation = M2AnimationBlock::default();
                    static_camera.roll_animation = M2AnimationBlock::default();

                    let mut camera_data = Vec::new();
                    static_camera.write(&mut camera_data, header.version)?;
                    data_section.extend_from_slice(&camera_data);
                }

                current_offset += cameras_total_size as u32;
            }
        } else {
            header.cameras = M2Array::new(0, 0);
        }

        // ==============================
        // LIGHTS SECTION
        // ==============================
        // Lights have ambient_color, diffuse_color, attenuation_start, attenuation_end, and visibility animation tracks
        if !self.lights.is_empty() {
            // Calculate offset from actual data_section length, not tracked current_offset
            let light_offset = self.calculate_header_size() + data_section.len();
            header.lights = M2Array::new(self.lights.len() as u32, light_offset as u32);

            // First, write all light structures to a temporary buffer to calculate their total size
            let mut temp_light_data = Vec::new();
            for light in &self.lights {
                let mut light_data = Vec::new();
                light.write(&mut light_data, header.version)?;
                temp_light_data.push(light_data);
            }
            let lights_total_size: usize = temp_light_data.iter().map(|v| v.len()).sum();

            // Calculate where light animation data will be written (after all light structures)
            let light_data_start = current_offset + lights_total_size as u32;

            // Check if we have light animation data to preserve
            if !self.raw_data.light_animation_data.is_empty() {
                // Build offset relocation map: old_offset -> new_offset
                let mut offset_map: HashMap<u32, u32> = HashMap::new();
                let mut light_data_offset = light_data_start;

                use std::collections::hash_map::Entry;

                for anim in &self.raw_data.light_animation_data {
                    // Map interpolation_ranges offset (skip if already mapped - shared data)
                    if !anim.interpolation_ranges.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_ranges_offset)
                    {
                        e.insert(light_data_offset);
                        light_data_offset += anim.interpolation_ranges.len() as u32;
                    }

                    // Map timestamps offset (skip if already mapped - shared data)
                    if !anim.timestamps.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_timestamps_offset)
                    {
                        e.insert(light_data_offset);
                        light_data_offset += anim.timestamps.len() as u32;
                    }

                    // Map values offset (skip if already mapped - shared data)
                    if !anim.values.is_empty()
                        && let Entry::Vacant(e) = offset_map.entry(anim.original_values_offset)
                    {
                        e.insert(light_data_offset);
                        light_data_offset += anim.values.len() as u32;
                    }
                }

                // Write lights with relocated offsets
                for light in &self.lights {
                    let mut relocated_light = light.clone();
                    relocate_light_animation_offsets(&mut relocated_light, &offset_map);

                    let mut light_data = Vec::new();
                    relocated_light.write(&mut light_data, header.version)?;
                    data_section.extend_from_slice(&light_data);
                }

                // Write animation keyframe data (only write each unique offset once)
                let mut written_offsets: std::collections::HashSet<u32> =
                    std::collections::HashSet::new();

                for anim in &self.raw_data.light_animation_data {
                    // Write interpolation_ranges only if not already written
                    if !anim.interpolation_ranges.is_empty()
                        && written_offsets.insert(anim.original_ranges_offset)
                    {
                        data_section.extend_from_slice(&anim.interpolation_ranges);
                    }

                    // Write timestamps only if not already written
                    if !anim.timestamps.is_empty()
                        && written_offsets.insert(anim.original_timestamps_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.timestamps,
                            anim.original_timestamps_offset,
                            anim.nested_timestamps_outer_count,
                            &offset_map,
                        );
                    }

                    // Write values only if not already written
                    if !anim.values.is_empty()
                        && written_offsets.insert(anim.original_values_offset)
                    {
                        write_raw_track_bytes(
                            &mut data_section,
                            &anim.values,
                            anim.original_values_offset,
                            anim.nested_values_outer_count,
                            &offset_map,
                        );
                    }
                }

                current_offset = light_data_offset;
            } else {
                // No light animation data collected - write lights with zeroed animation tracks
                for light in &self.lights {
                    let mut static_light = light.clone();
                    // Zero out all animation blocks
                    static_light.ambient_color_animation = M2AnimationBlock::default();
                    static_light.ambient_intensity_animation = M2AnimationBlock::default();
                    static_light.diffuse_color_animation = M2AnimationBlock::default();
                    static_light.diffuse_intensity_animation = M2AnimationBlock::default();
                    static_light.attenuation_start_animation = M2AnimationBlock::default();
                    static_light.attenuation_end_animation = M2AnimationBlock::default();
                    static_light.visibility_animation = M2AnimationBlock::default();

                    let mut light_data = Vec::new();
                    static_light.write(&mut light_data, header.version)?;
                    data_section.extend_from_slice(&light_data);
                }

                current_offset += lights_total_size as u32;
            }
        } else {
            header.lights = M2Array::new(0, 0);
        }

        // Write preserved raw color replacement entries.
        let raw_offset = self.calculate_header_size() + data_section.len();
        if !self.raw_data.color_replacements.is_empty() {
            header.color_replacements = M2Array::new(
                (self.raw_data.color_replacements.len() / 4) as u32,
                raw_offset as u32,
            );
            data_section.extend_from_slice(&self.raw_data.color_replacements);
        } else {
            header.color_replacements = M2Array::new(0, 0);
        }

        // Preserve texture flipbook data for pre-WotLK versions.
        if header.version <= 263 {
            if let Some(flipbooks) = &self.raw_data.texture_flipbooks
                && !flipbooks.is_empty()
            {
                let offset = self.calculate_header_size() + data_section.len();
                header.texture_flipbooks =
                    Some(M2Array::new((flipbooks.len() / 4) as u32, offset as u32));
                data_section.extend_from_slice(flipbooks);
            } else {
                header.texture_flipbooks = Some(M2Array::new(0, 0));
            }
            if self.raw_data.embedded_skins.is_empty() {
                header.views = M2Array::new(0, 0);
            }
        } else {
            header.texture_flipbooks = None;
        }

        // Preserve optional raw header arrays.
        if let Some(overrides) = &self.raw_data.blend_map_overrides
            && !overrides.is_empty()
        {
            let offset = self.calculate_header_size() + data_section.len();
            header.blend_map_overrides =
                Some(M2Array::new((overrides.len() / 4) as u32, offset as u32));
            data_section.extend_from_slice(overrides);
        } else {
            header.blend_map_overrides = header.blend_map_overrides.map(|_| M2Array::new(0, 0));
        }
        if let Some(combos) = &self.raw_data.texture_combiner_combos
            && !combos.is_empty()
        {
            let offset = self.calculate_header_size() + data_section.len();
            header.texture_combiner_combos =
                Some(M2Array::new((combos.len() / 2) as u32, offset as u32));
            data_section.extend_from_slice(combos);
        } else {
            header.texture_combiner_combos =
                header.texture_combiner_combos.map(|_| M2Array::new(0, 0));
        }

        header.texture_transforms = None;

        // Suppress unused variable warning
        let _ = current_offset;

        // Finally, write the header followed by the data section
        header.write(writer)?;
        writer.write_all(&data_section)?;

        Ok(())
    }

    /// Convert this model to a different version
    pub fn convert(&self, target_version: M2Version) -> Result<Self> {
        let source_version = self.header.version().ok_or(M2Error::ConversionError {
            from: self.header.version,
            to: target_version.to_header_version(),
            reason: "Unknown source version".to_string(),
        })?;

        if source_version == target_version {
            return Ok(self.clone());
        }

        let source_num = source_version.to_header_version();
        let target_num = target_version.to_header_version();

        // Convert the header
        let header = self.header.convert(target_version)?;

        // Convert component records using their version-aware rules.
        let vertices = self
            .vertices
            .iter()
            .map(|v| v.convert(target_version))
            .collect();
        let textures = self
            .textures
            .iter()
            .map(|t| t.convert(target_version))
            .collect();
        let bones = self
            .bones
            .iter()
            .map(|b| b.convert(target_version))
            .collect();
        let materials = self
            .materials
            .iter()
            .map(|m| m.convert(target_version))
            .collect();
        let animations = self
            .animations
            .iter()
            .map(|a| a.convert(target_version))
            .collect();
        let particle_emitters = self
            .particle_emitters
            .iter()
            .map(|p| p.convert(target_version))
            .collect();
        let ribbon_emitters = self
            .ribbon_emitters
            .iter()
            .map(|r| r.convert(target_version))
            .collect();
        let texture_animations = self
            .texture_animations
            .iter()
            .map(|t| t.convert(target_version))
            .collect();
        let color_animations = self
            .color_animations
            .iter()
            .map(|c| c.convert(target_version))
            .collect();
        let transparency_animations = self
            .transparency_animations
            .iter()
            .map(|t| t.convert(target_version))
            .collect();
        let events = self
            .events
            .iter()
            .map(|e| e.convert(target_version))
            .collect();
        let attachments = self
            .attachments
            .iter()
            .map(|a| a.convert(target_version))
            .collect();
        let cameras = self
            .cameras
            .iter()
            .map(|c| c.convert(target_version))
            .collect();
        let lights = self
            .lights
            .iter()
            .map(|l| l.convert(target_version))
            .collect();

        // Create the new model
        let mut new_model = self.clone();
        new_model.header = header;
        new_model.vertices = vertices;
        new_model.textures = textures;
        new_model.bones = bones;
        new_model.materials = materials;
        new_model.animations = animations;
        new_model.particle_emitters = particle_emitters;
        new_model.ribbon_emitters = ribbon_emitters;
        new_model.texture_animations = texture_animations;
        new_model.color_animations = color_animations;
        new_model.transparency_animations = transparency_animations;
        new_model.events = events;
        new_model.attachments = attachments;
        new_model.cameras = cameras;
        new_model.lights = lights;

        new_model.convert_embedded_skin_submeshes(source_num, target_num)?;
        new_model.convert_raw_animation_data(&self.animations, source_num, target_num)?;

        // Pre-WotLK-only raw fields are not serialized by WotLK+ headers.
        // Clear them so checked writes compare equal after reparse.
        if target_version > M2Version::TBC {
            new_model.raw_data.playable_animation_lookup.clear();
            new_model.raw_data.texture_flipbooks = None;
        }

        // Chunked format fields are preserved for compatibility
        // They will be None for legacy format conversions
        new_model.physics_file_id = self.physics_file_id.clone();
        new_model.skeleton_file_id = self.skeleton_file_id.clone();
        new_model.bone_file_ids = self.bone_file_ids.clone();
        new_model.lod_data = self.lod_data.clone();

        Ok(new_model)
    }

    /// Embed external skin files into a pre-WotLK model.
    ///
    /// The target model header version must be Vanilla or TBC. Submeshes are
    /// converted to the matching 32-byte (Vanilla) or 48-byte (TBC+) layout.
    pub fn embed_skins(&mut self, skins: &[SkinFile]) -> Result<()> {
        let target_version = self.header.version;
        if target_version >= 264 {
            return Err(M2Error::ConversionError {
                from: self.header.version,
                to: self.header.version,
                reason: "Embedded skins are only supported for pre-WotLK models".to_string(),
            });
        }
        let submesh_size = if target_version < 260 {
            32usize
        } else {
            48usize
        };
        let mut embedded = Vec::with_capacity(skins.len());
        for skin in skins {
            let bone_count_max = match skin {
                SkinFile::Old(old) => old.header.bone_count_max,
                SkinFile::New(new) => new
                    .submeshes
                    .iter()
                    .map(|s| s.bone_count as u32)
                    .max()
                    .unwrap_or(0),
            };
            let mut model_view = vec![0u8; 44];
            model_view[40..44].copy_from_slice(&bone_count_max.to_le_bytes());

            let mut indices = Vec::with_capacity(skin.indices().len() * 2);
            for &index in skin.indices() {
                indices.extend_from_slice(&index.to_le_bytes());
            }
            let mut triangles = Vec::with_capacity(skin.triangles().len() * 2);
            for &triangle in skin.triangles() {
                triangles.extend_from_slice(&triangle.to_le_bytes());
            }
            let properties = skin.bone_indices().clone();

            let mut submeshes = Vec::with_capacity(skin.submeshes().len() * submesh_size);
            for submesh in skin.submeshes() {
                submesh.write_with_version(&mut submeshes, target_version)?;
            }
            let mut batches = Vec::with_capacity(skin.batches().len() * 24);
            for batch in skin.batches() {
                batch.write(&mut batches)?;
            }
            embedded.push(EmbeddedSkinRaw {
                model_view,
                indices,
                triangles,
                properties,
                submeshes,
                batches,
                original_model_view_offset: 0,
                original_indices_offset: 0,
                original_triangles_offset: 0,
                original_properties_offset: 0,
                original_submeshes_offset: 0,
                original_batches_offset: 0,
            });
        }
        self.raw_data.embedded_skins = embedded;
        Ok(())
    }

    /// Convert raw embedded skin submeshes across the Vanilla/TBC boundary.
    fn convert_embedded_skin_submeshes(
        &mut self,
        source_version: u32,
        target_version: u32,
    ) -> Result<()> {
        let source_vanilla = source_version < 260;
        let target_vanilla = target_version < 260;
        if source_vanilla == target_vanilla || self.raw_data.embedded_skins.is_empty() {
            return Ok(());
        }
        let source_submesh_size = if source_vanilla { 32 } else { 48 };
        for skin in &mut self.raw_data.embedded_skins {
            if skin.submeshes.len() % source_submesh_size != 0 {
                continue;
            }
            let mut converted = Vec::with_capacity(
                (skin.submeshes.len() / source_submesh_size) * if target_vanilla { 32 } else { 48 },
            );
            for chunk in skin.submeshes.chunks_exact(source_submesh_size) {
                let mut cursor = std::io::Cursor::new(chunk);
                let submesh = if source_vanilla {
                    SkinSubmesh::parse_vanilla(&mut cursor)?
                } else {
                    SkinSubmesh::parse(&mut cursor)?
                };
                submesh.write_with_version(&mut converted, target_version)?;
            }
            skin.submeshes = converted;
        }
        Ok(())
    }

    /// Convert raw animation keyframe blobs between the flat pre-WotLK and
    /// nested WotLK+ track layouts, and convert Vanilla float quaternions.
    fn convert_raw_animation_data(
        &mut self,
        source_animations: &[M2Animation],
        source_version: u32,
        target_version: u32,
    ) -> Result<()> {
        let cross_wotlk = (source_version < 264) != (target_version < 264);
        let cross_rotation = (source_version < 260) != (target_version < 260);

        // WotLK+ models reference external skins; embedded skin data is not
        // part of those versions.
        if target_version >= 264 {
            self.raw_data.embedded_skins.clear();
        }

        // Drop the Cataclysm+ FOV track when downgrading; the track has no
        // on-disk field in pre-Cataclysm camera records.
        if target_version < 272 {
            self.raw_data
                .camera_animation_data
                .retain(|raw| raw.track_type != CameraTrackType::Fov);
        }

        if !cross_wotlk {
            if !cross_rotation {
                return Ok(());
            }
            // Vanilla -> TBC or TBC -> Vanilla: only bone rotation values
            // change between float quaternions and compressed quaternions.
            let transform = if source_version < 260 {
                QuaternionTransform::FloatToCompressed
            } else {
                QuaternionTransform::CompressedToFloat
            };
            for raw in &mut self.raw_data.bone_animation_data {
                if raw.track_type == TrackType::Rotation {
                    raw.values = transform_track_values(&raw.values, transform);
                }
            }
            return Ok(());
        }

        let num_sequences = self.animations.len() as u32;
        let num_global_sequences = self.global_sequences.len() as u32;
        let sequence_starts: Vec<u32> = if source_version < 264 && target_version >= 264 {
            source_animations
                .iter()
                .map(|animation| animation.start_timestamp)
                .collect()
        } else {
            vec![0; num_sequences as usize]
        };
        let mut next_synth_offset = 0x7000_0000u32;
        let mut alloc_synth = || {
            let value = next_synth_offset;
            next_synth_offset = next_synth_offset.wrapping_add(0x1000);
            value
        };

        let mut raw_data = std::mem::take(&mut self.raw_data);

        macro_rules! convert_block_raw {
            ($raw:expr, $block:expr, $value_size:expr) => {{
                if !$raw.timestamps.is_empty() || !$raw.interpolation_ranges.is_empty() {
                    let global = $block.track.global_sequence;
                    let converted = convert_track_layout(
                        source_version,
                        target_version,
                        &sequence_starts,
                        num_sequences,
                        num_global_sequences,
                        global,
                        $value_size,
                        $value_size,
                        QuaternionTransform::None,
                        &$raw.interpolation_ranges,
                        &$raw.timestamps,
                        &$raw.values,
                        $raw.nested_timestamps_outer_count,
                        $raw.nested_values_outer_count,
                    );
                    let new_key = if source_version >= 264
                        && target_version < 264
                        && converted.ranges_count > 0
                    {
                        Some(alloc_synth())
                    } else {
                        None
                    };
                    apply_animation_block_layout(
                        &mut $block,
                        &converted,
                        source_version,
                        target_version,
                        new_key,
                    );
                    $raw.interpolation_ranges = converted.ranges.unwrap_or_default();
                    $raw.timestamps = converted.timestamps;
                    $raw.values = converted.values;
                    $raw.nested_timestamps_outer_count = converted.nested_timestamps_outer_count;
                    $raw.nested_values_outer_count = converted.nested_values_outer_count;
                    if source_version >= 264 && target_version < 264 {
                        $raw.original_ranges_offset = new_key.unwrap_or(0);
                    }
                }
            }};
        }

        macro_rules! convert_bone_raw {
            ($raw:expr, $track:expr, $src_size:expr, $dst_size:expr, $transform:expr) => {{
                let old_ranges = $raw.ranges.take();
                let source_ranges = old_ranges.as_deref().unwrap_or(&[]);
                let global = if $track.base.global_sequence == 0xFFFF {
                    -1
                } else {
                    $track.base.global_sequence as i16
                };
                let converted = convert_track_layout(
                    source_version,
                    target_version,
                    &sequence_starts,
                    num_sequences,
                    num_global_sequences,
                    global,
                    $src_size,
                    $dst_size,
                    $transform,
                    source_ranges,
                    &$raw.timestamps,
                    &$raw.values,
                    $raw.nested_timestamps_outer_count,
                    $raw.nested_values_outer_count,
                );
                let new_key = if source_version >= 264
                    && target_version < 264
                    && converted.ranges_count > 0
                {
                    Some(alloc_synth())
                } else {
                    None
                };
                apply_m2_track_layout(
                    &mut $track,
                    &converted,
                    source_version,
                    target_version,
                    new_key,
                );
                $raw.ranges = converted.ranges;
                $raw.timestamps = converted.timestamps;
                $raw.values = converted.values;
                $raw.nested_timestamps_outer_count = converted.nested_timestamps_outer_count;
                $raw.nested_values_outer_count = converted.nested_values_outer_count;
                if target_version < 264 {
                    $raw.external_sequences.clear();
                } else if source_version < 264 {
                    // Legacy-to-WotLK conversion synthesizes inline nested
                    // arrays; no companion `.anim` descriptors exist.
                    let outer = $raw
                        .nested_timestamps_outer_count
                        .max($raw.nested_values_outer_count) as usize;
                    $raw.external_sequences = vec![false; outer];
                }
                if source_version >= 264 && target_version < 264 {
                    $raw.original_ranges_offset = new_key;
                } else if target_version >= 264 {
                    $raw.original_ranges_offset = None;
                }
            }};
        }

        // Bones
        for raw in &mut raw_data.bone_animation_data {
            let Some(bone) = self.bones.get_mut(raw.bone_index) else {
                continue;
            };
            match raw.track_type {
                TrackType::Translation => {
                    convert_bone_raw!(raw, bone.translation, 12, 12, QuaternionTransform::None);
                }
                TrackType::Rotation => {
                    let src_size = if source_version < 260 { 16 } else { 8 };
                    let dst_size = if target_version < 260 { 16 } else { 8 };
                    let transform = match (src_size, dst_size) {
                        (16, 8) => QuaternionTransform::FloatToCompressed,
                        (8, 16) => QuaternionTransform::CompressedToFloat,
                        _ => QuaternionTransform::None,
                    };
                    convert_bone_raw!(raw, bone.rotation, src_size, dst_size, transform);
                }
                TrackType::Scale => {
                    convert_bone_raw!(raw, bone.scale, 12, 12, QuaternionTransform::None);
                }
            }
        }

        // Particle emitters: convert FBlock ramps to pre-WotLK inline values
        // before the raw ramp arrays are dropped.
        if source_version >= 264 && target_version < 264 {
            let mut ramps = vec![ParticleRampArrays::default(); self.particle_emitters.len()];
            for raw in &raw_data.particle_animation_data {
                if !is_particle_ramp_array(raw.track_type) {
                    continue;
                }
                let Some(target) = ramps.get_mut(raw.emitter_index) else {
                    continue;
                };
                use ParticleTrackType as P;
                match raw.track_type {
                    P::ColorRampTimestamps => {
                        target.color_timestamps = decode_u16_array(&raw.values);
                    }
                    P::ColorRampKeys => {
                        target.color_keys = decode_f32_array(&raw.values);
                    }
                    P::AlphaRampTimestamps => {
                        target.alpha_timestamps = decode_u16_array(&raw.values);
                    }
                    P::AlphaRampKeys => {
                        target.alpha_keys = decode_u16_array(&raw.values)
                            .into_iter()
                            .map(|v| v as f32)
                            .collect();
                    }
                    P::ScaleRampTimestamps => {
                        target.scale_timestamps = decode_u16_array(&raw.values);
                    }
                    P::ScaleRampKeys => {
                        target.scale_keys = decode_f32_array(&raw.values);
                    }
                    P::HeadUvRampTimestamps => {
                        target.head_timestamps = decode_u16_array(&raw.values);
                    }
                    P::HeadUvRampKeys => {
                        target.head_keys = decode_u16_array(&raw.values)
                            .into_iter()
                            .map(|v| v as f32)
                            .collect();
                    }
                    P::TailUvRampTimestamps => {
                        target.tail_timestamps = decode_u16_array(&raw.values);
                    }
                    P::TailUvRampKeys => {
                        target.tail_keys = decode_u16_array(&raw.values)
                            .into_iter()
                            .map(|v| v as f32)
                            .collect();
                    }
                    _ => {}
                }
            }
            for (emitter, ramp) in self.particle_emitters.iter_mut().zip(ramps.iter()) {
                convert_particle_ramps_to_pre_wotlk(emitter, ramp);
            }
        }

        for raw in &mut raw_data.particle_animation_data {
            if raw.timestamps.is_empty() && raw.interpolation_ranges.is_empty() {
                if target_version < 264 && is_particle_ramp_array(raw.track_type) {
                    raw.values.clear();
                    raw.original_values_offset = 0;
                }
                continue;
            }
            let Some(emitter) = self.particle_emitters.get_mut(raw.emitter_index) else {
                continue;
            };
            use ParticleTrackType as P;
            match raw.track_type {
                P::EmissionSpeed => convert_block_raw!(raw, emitter.emission_speed_animation, 4),
                P::SpeedVariation => convert_block_raw!(raw, emitter.speed_variation_animation, 4),
                P::VerticalRange => convert_block_raw!(raw, emitter.vertical_range_animation, 4),
                P::HorizontalRange => {
                    convert_block_raw!(raw, emitter.horizontal_range_animation, 4)
                }
                P::Gravity => convert_block_raw!(raw, emitter.gravity_animation, 4),
                P::Lifespan => convert_block_raw!(raw, emitter.lifespan_animation, 4),
                P::EmissionRate | P::EmissionRateLegacy => {
                    convert_block_raw!(raw, emitter.emission_rate_animation, 4)
                }
                P::EmissionArea => convert_block_raw!(raw, emitter.emission_area_animation, 4),
                P::ZScale => convert_block_raw!(raw, emitter.z_scale_animation, 4),
                P::ZSource => convert_block_raw!(raw, emitter.z_source_animation, 4),
                P::EnabledIn => convert_block_raw!(raw, emitter.enabled_in_animation, 1),
                P::XYScale => convert_block_raw!(raw, emitter.xy_scale_animation, 8),
                P::Color => convert_block_raw!(raw, emitter.color_animation, 12),
                P::Transparency => convert_block_raw!(raw, emitter.transparency_animation, 4),
                P::Size => convert_block_raw!(raw, emitter.size_animation, 4),
                P::Intensity => convert_block_raw!(raw, emitter.intensity_animation, 4),
                _ => {}
            }
        }

        // Pre-WotLK -> WotLK+: synthesize the FBlock ramps from inline fields.
        if source_version < 264 && target_version >= 264 {
            let mut new_entries = Vec::new();
            for (emitter_index, emitter) in self.particle_emitters.iter_mut().enumerate() {
                emitter.spin_speed = emitter.base_spin;
                emitter.base_spin = 0.0;
                emitter.base_spin_variation = 0.0;
                emitter.spin_speed_variation = 0.0;

                let mid = (emitter.mid_point.clamp(0.0, 1.0) * 32767.0).round() as u16;
                let timestamps = [0u16, mid, 32767u16];
                let ts_bytes = encode_u16_values(&timestamps);

                let mut color_keys = Vec::with_capacity(9);
                let mut alpha_keys = Vec::with_capacity(3);
                for color in &emitter.color_values {
                    color_keys.push(color[2] as f32);
                    color_keys.push(color[1] as f32);
                    color_keys.push(color[0] as f32);
                    alpha_keys.push(
                        ((color[3] as f32 / 255.0) * 32767.0)
                            .round()
                            .clamp(0.0, 32767.0) as u16,
                    );
                }

                use ParticleTrackType as P;
                let key = alloc_synth();
                emitter.color_ramp_timestamps = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::ColorRampTimestamps,
                    key,
                    ts_bytes.clone(),
                ));
                let key = alloc_synth();
                emitter.color_ramp_keys = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::ColorRampKeys,
                    key,
                    encode_f32_values(&color_keys),
                ));
                let key = alloc_synth();
                emitter.alpha_ramp_timestamps = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::AlphaRampTimestamps,
                    key,
                    ts_bytes.clone(),
                ));
                let key = alloc_synth();
                emitter.alpha_ramp_keys = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::AlphaRampKeys,
                    key,
                    encode_u16_values(&alpha_keys),
                ));

                let key = alloc_synth();
                emitter.scale_ramp_timestamps = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::ScaleRampTimestamps,
                    key,
                    ts_bytes.clone(),
                ));
                let mut scale_keys = Vec::with_capacity(6);
                for scale in &emitter.scale_values {
                    scale_keys.push(*scale);
                    scale_keys.push(*scale);
                }
                let key = alloc_synth();
                emitter.scale_ramp_keys = M2Array::new(3, key);
                new_entries.push(new_particle_array_raw(
                    emitter_index,
                    P::ScaleRampKeys,
                    key,
                    encode_f32_values(&scale_keys),
                ));

                let head_keys = [
                    emitter.lifespan_uv_anim[0],
                    emitter.lifespan_uv_anim[1],
                    emitter.decay_uv_anim[0],
                    emitter.decay_uv_anim[1],
                ];
                if head_keys.iter().any(|&v| v != 0) {
                    let head_timestamps = [0u16, mid, mid, 32767u16];
                    let key = alloc_synth();
                    emitter.head_uv_ramp_timestamps = M2Array::new(4, key);
                    new_entries.push(new_particle_array_raw(
                        emitter_index,
                        P::HeadUvRampTimestamps,
                        key,
                        encode_u16_values(&head_timestamps),
                    ));
                    let key = alloc_synth();
                    emitter.head_uv_ramp_keys = M2Array::new(4, key);
                    new_entries.push(new_particle_array_raw(
                        emitter_index,
                        P::HeadUvRampKeys,
                        key,
                        encode_u16_values(&head_keys),
                    ));
                }

                let tail_keys = [
                    emitter.tail_uv_anim[0] as u16,
                    emitter.tail_uv_anim[1] as u16,
                    emitter.tail_decay_uv_anim[0] as u16,
                    emitter.tail_decay_uv_anim[1] as u16,
                ];
                if tail_keys.iter().any(|&v| v != 0) {
                    let tail_timestamps = [0u16, mid, mid, 32767u16];
                    let key = alloc_synth();
                    emitter.tail_uv_ramp_timestamps = M2Array::new(4, key);
                    new_entries.push(new_particle_array_raw(
                        emitter_index,
                        P::TailUvRampTimestamps,
                        key,
                        encode_u16_values(&tail_timestamps),
                    ));
                    let key = alloc_synth();
                    emitter.tail_uv_ramp_keys = M2Array::new(4, key);
                    new_entries.push(new_particle_array_raw(
                        emitter_index,
                        P::TailUvRampKeys,
                        key,
                        encode_u16_values(&tail_keys),
                    ));
                }
            }
            raw_data.particle_animation_data.extend(new_entries);
            raw_data
                .particle_animation_data
                .sort_by_key(|r| (r.emitter_index, particle_track_order(r.track_type)));
        }

        // Ribbons
        for raw in &mut raw_data.ribbon_animation_data {
            let Some(emitter) = self.ribbon_emitters.get_mut(raw.emitter_index) else {
                continue;
            };
            use RibbonTrackType as R;
            match raw.track_type {
                R::Color => convert_block_raw!(raw, emitter.color_animation, 12),
                R::Alpha => convert_block_raw!(raw, emitter.alpha_animation, 2),
                R::HeightAbove => convert_block_raw!(raw, emitter.height_above_animation, 4),
                R::HeightBelow => convert_block_raw!(raw, emitter.height_below_animation, 4),
                R::TextureSlot => convert_block_raw!(raw, emitter.texture_slot_animation, 2),
                R::Visibility => convert_block_raw!(raw, emitter.visibility_animation, 1),
            }
        }

        // Texture animations
        for raw in &mut raw_data.texture_animation_data {
            let Some(anim) = self.texture_animations.get_mut(raw.animation_index) else {
                continue;
            };
            use TextureTrackType as T;
            match raw.track_type {
                T::TranslationU => convert_block_raw!(raw, anim.translation, 12),
                T::Rotation => convert_block_raw!(raw, anim.rotation, 16),
                T::ScaleU => convert_block_raw!(raw, anim.scaling, 12),
                _ => {}
            }
        }

        // Color animations
        for raw in &mut raw_data.color_animation_data {
            let Some(anim) = self.color_animations.get_mut(raw.animation_index) else {
                continue;
            };
            use ColorTrackType as C;
            match raw.track_type {
                C::Color => convert_block_raw!(raw, anim.color, 12),
                C::Alpha => convert_block_raw!(raw, anim.alpha, 2),
            }
        }

        // Transparency animations
        for raw in &mut raw_data.transparency_animation_data {
            let Some(anim) = self.transparency_animations.get_mut(raw.animation_index) else {
                continue;
            };
            convert_block_raw!(raw, anim.alpha, 2);
        }

        // Attachments
        for raw in &mut raw_data.attachment_animation_data {
            let Some(attachment) = self.attachments.get_mut(raw.attachment_index) else {
                continue;
            };
            convert_block_raw!(raw, attachment.scale_animation, 4);
        }

        // Cameras
        // Drop the Cataclysm+ FOV track when downgrading; the track has no
        // on-disk field in pre-Cataclysm camera records.
        if target_version < 272 {
            raw_data
                .camera_animation_data
                .retain(|raw| raw.track_type != CameraTrackType::Fov);
        }
        for raw in &mut raw_data.camera_animation_data {
            let Some(camera) = self.cameras.get_mut(raw.camera_index) else {
                continue;
            };
            use CameraTrackType as C;
            match raw.track_type {
                C::Position => convert_block_raw!(raw, camera.position_animation, 12),
                C::TargetPosition => {
                    convert_block_raw!(raw, camera.target_position_animation, 12)
                }
                C::Roll => convert_block_raw!(raw, camera.roll_animation, 4),
                C::Fov => {
                    if let Some(fov) = &mut camera.fov_animation {
                        convert_block_raw!(raw, *fov, 4);
                    }
                }
            }
        }

        // Lights
        for raw in &mut raw_data.light_animation_data {
            let Some(light) = self.lights.get_mut(raw.light_index) else {
                continue;
            };
            use LightTrackType as L;
            match raw.track_type {
                L::AmbientColor => convert_block_raw!(raw, light.ambient_color_animation, 12),
                L::AmbientIntensity => {
                    convert_block_raw!(raw, light.ambient_intensity_animation, 4)
                }
                L::DiffuseColor => convert_block_raw!(raw, light.diffuse_color_animation, 12),
                L::DiffuseIntensity => {
                    convert_block_raw!(raw, light.diffuse_intensity_animation, 4)
                }
                L::AttenuationStart => {
                    convert_block_raw!(raw, light.attenuation_start_animation, 4)
                }
                L::AttenuationEnd => convert_block_raw!(raw, light.attenuation_end_animation, 4),
                L::Visibility => convert_block_raw!(raw, light.visibility_animation, 4),
            }
        }

        // Events (timestamp-only tracks)
        for raw in &mut raw_data.event_data {
            let Some(event) = self.events.get_mut(raw.event_index) else {
                continue;
            };
            let global = event.global_sequence;
            let converted = convert_event_layout(
                source_version,
                target_version,
                &sequence_starts,
                num_sequences,
                num_global_sequences,
                global,
                &raw.ranges,
                &raw.timestamps,
                raw.nested_timestamps_outer_count,
            );
            let new_key =
                if source_version >= 264 && target_version < 264 && converted.ranges_count > 0 {
                    Some(alloc_synth())
                } else {
                    None
                };
            apply_event_layout(event, &converted, source_version, target_version, new_key);
            raw.ranges = converted.ranges.unwrap_or_default();
            raw.timestamps = converted.timestamps;
            raw.nested_timestamps_outer_count = converted.nested_outer;
            if source_version >= 264 && target_version < 264 {
                raw.original_ranges_offset = new_key.unwrap_or(0);
            }
        }

        self.raw_data = raw_data;
        Ok(())
    }

    /// Calculate the size of the header for this model version
    ///
    /// This must match exactly what M2Header::write() produces.
    fn calculate_header_size(&self) -> usize {
        let version = self.header.version().unwrap_or(M2Version::Vanilla);

        let mut size = 4 + 4; // Magic + version

        // Common fields
        size += 2 * 4; // name
        size += 4; // flags

        size += 2 * 4; // global_sequences
        size += 2 * 4; // animations
        size += 2 * 4; // animation_lookup

        // Vanilla and TBC (256-263) have playable_animation_lookup
        // This field was removed in WotLK (264+)
        let version_num = version.to_header_version();
        if (256..=263).contains(&version_num) {
            size += 2 * 4; // playable_animation_lookup
        }

        size += 2 * 4; // bones
        size += 2 * 4; // key_bone_lookup

        size += 2 * 4; // vertices

        // Views field changes between versions
        if version <= M2Version::TBC {
            size += 2 * 4; // views as M2Array (8 bytes)
        } else {
            size += 4; // num_skin_profiles as u32 (4 bytes)
        }

        size += 2 * 4; // color_animations

        size += 2 * 4; // textures
        size += 2 * 4; // transparency_lookup

        // Texture flipbooks only exist in BC and earlier
        if version <= M2Version::TBC {
            size += 2 * 4; // texture_flipbooks
        }

        size += 2 * 4; // texture_animations

        size += 2 * 4; // color_replacements
        size += 2 * 4; // render_flags
        size += 2 * 4; // bone_lookup_table
        size += 2 * 4; // texture_lookup_table
        size += 2 * 4; // texture_units
        size += 2 * 4; // transparency_lookup_table
        size += 2 * 4; // texture_animation_lookup

        size += 3 * 4; // bounding_box_min
        size += 3 * 4; // bounding_box_max
        size += 4; // bounding_sphere_radius

        size += 3 * 4; // collision_box_min
        size += 3 * 4; // collision_box_max
        size += 4; // collision_sphere_radius

        size += 2 * 4; // bounding_triangles
        size += 2 * 4; // bounding_vertices
        size += 2 * 4; // bounding_normals

        size += 2 * 4; // attachments
        size += 2 * 4; // attachment_lookup_table
        size += 2 * 4; // events
        size += 2 * 4; // lights
        size += 2 * 4; // cameras
        size += 2 * 4; // camera_lookup_table

        size += 2 * 4; // ribbon_emitters
        size += 2 * 4; // particle_emitters

        // Optional header arrays are emitted when present.
        if self.header.blend_map_overrides.is_some() || self.raw_data.blend_map_overrides.is_some()
        {
            size += 2 * 4;
        }
        if self.header.texture_combiner_combos.is_some()
            || self.raw_data.texture_combiner_combos.is_some()
        {
            size += 2 * 4;
        }
        // texture_transforms is only present in Legion+; pre-Legion writes omit it.
        if self.header.texture_transforms.is_some()
            && self
                .header
                .version()
                .is_some_and(|v| v >= M2Version::Legion)
        {
            size += 2 * 4;
        }

        size
    }

    /// Validate the model structure
    pub fn validate(&self) -> Result<()> {
        // Check if the version is supported
        if self.header.version().is_none() {
            return Err(M2Error::UnsupportedVersion(self.header.version.to_string()));
        }

        // Validate vertices. Particle/ribbon-only effect models and
        // camera-only flyby models can legitimately have no geometry vertices.
        if self.vertices.is_empty()
            && self.particle_emitters.is_empty()
            && self.ribbon_emitters.is_empty()
            && self.cameras.is_empty()
        {
            return Err(M2Error::ValidationError(
                "Model has no vertices".to_string(),
            ));
        }

        // Validate bones
        for (i, bone) in self.bones.iter().enumerate() {
            // Check if parent bone is valid
            if bone.parent_bone >= 0 && bone.parent_bone as usize >= self.bones.len() {
                return Err(M2Error::ValidationError(format!(
                    "Bone {} has invalid parent bone {}",
                    i, bone.parent_bone
                )));
            }
        }

        // Validate textures
        for (i, texture) in self.textures.iter().enumerate() {
            // Check if the texture has a valid filename
            if texture.filename.array.count > 0 && texture.filename.array.offset == 0 {
                return Err(M2Error::ValidationError(format!(
                    "Texture {i} has invalid filename offset"
                )));
            }
        }

        // Validate materials (simplified - just check basic structure)
        for (i, _material) in self.materials.iter().enumerate() {
            // Materials now only contain render flags and blend modes
            // No direct texture references to validate here
            let _material_index = i; // Just to acknowledge we're iterating
        }

        Ok(())
    }

    /// Check if this model has external file references (Legion+ chunked format)
    pub fn has_external_files(&self) -> bool {
        self.skin_file_ids.is_some()
            || self.animation_file_ids.is_some()
            || self.texture_file_ids.is_some()
            || self.physics_file_id.is_some()
            || self.skeleton_file_id.is_some()
            || self.bone_file_ids.is_some()
            || self.lod_data.is_some()
            || self.has_advanced_features()
    }

    /// Get the number of skin files referenced
    pub fn skin_file_count(&self) -> usize {
        self.skin_file_ids.as_ref().map_or(0, |ids| ids.len())
    }

    /// Get the number of animation files referenced
    pub fn animation_file_count(&self) -> usize {
        self.animation_file_ids.as_ref().map_or(0, |ids| ids.len())
    }

    /// Get the number of texture files referenced
    pub fn texture_file_count(&self) -> usize {
        self.texture_file_ids.as_ref().map_or(0, |ids| ids.len())
    }

    /// Resolve a skin file path by index using a FileResolver
    pub fn resolve_skin_path(&self, index: usize, resolver: &dyn FileResolver) -> Result<String> {
        let skin_ids = self.skin_file_ids.as_ref().ok_or_else(|| {
            M2Error::ExternalFileError("Model has no external skin files".to_string())
        })?;

        let id = skin_ids.get(index).ok_or_else(|| {
            M2Error::ExternalFileError(format!("Skin index {} out of range", index))
        })?;

        resolver.resolve_file_data_id(id)
    }

    /// Load a skin file by index using a FileResolver
    pub fn load_skin_file(&self, index: usize, resolver: &dyn FileResolver) -> Result<Vec<u8>> {
        let skin_ids = self.skin_file_ids.as_ref().ok_or_else(|| {
            M2Error::ExternalFileError("Model has no external skin files".to_string())
        })?;

        let id = skin_ids.get(index).ok_or_else(|| {
            M2Error::ExternalFileError(format!("Skin index {} out of range", index))
        })?;

        resolver.load_skin_by_id(id)
    }

    /// Resolve an animation file path by index using a FileResolver
    pub fn resolve_animation_path(
        &self,
        index: usize,
        resolver: &dyn FileResolver,
    ) -> Result<String> {
        let anim_ids = self.animation_file_ids.as_ref().ok_or_else(|| {
            M2Error::ExternalFileError("Model has no external animation files".to_string())
        })?;

        let id = anim_ids.get(index).ok_or_else(|| {
            M2Error::ExternalFileError(format!("Animation index {} out of range", index))
        })?;

        resolver.resolve_file_data_id(id)
    }

    /// Load an animation file by index using a FileResolver
    pub fn load_animation_file(
        &self,
        index: usize,
        resolver: &dyn FileResolver,
    ) -> Result<Vec<u8>> {
        let anim_ids = self.animation_file_ids.as_ref().ok_or_else(|| {
            M2Error::ExternalFileError("Model has no external animation files".to_string())
        })?;

        let id = anim_ids.get(index).ok_or_else(|| {
            M2Error::ExternalFileError(format!("Animation index {} out of range", index))
        })?;

        resolver.load_animation_by_id(id)
    }

    /// Resolve a texture file path by index using a FileResolver
    /// Falls back to embedded texture names for pre-Legion models
    pub fn resolve_texture_path(
        &self,
        index: usize,
        resolver: &dyn FileResolver,
    ) -> Result<String> {
        // Legion+ models use TXID chunk
        if let Some(texture_ids) = &self.texture_file_ids
            && let Some(id) = texture_ids.get(index)
        {
            return resolver.resolve_file_data_id(id);
        }

        // Pre-Legion models use embedded texture names
        if let Some(texture) = self.textures.get(index)
            && !texture.filename.string.data.is_empty()
        {
            let filename = String::from_utf8_lossy(&texture.filename.string.data).to_string();
            return Ok(filename.trim_end_matches('\0').to_string());
        }

        Err(M2Error::ExternalFileError(format!(
            "Texture index {} not found",
            index
        )))
    }

    /// Load a texture file by index using a FileResolver
    /// Falls back to embedded texture names for pre-Legion models
    pub fn load_texture_file(&self, index: usize, resolver: &dyn FileResolver) -> Result<Vec<u8>> {
        // Legion+ models use TXID chunk
        if let Some(texture_ids) = &self.texture_file_ids
            && let Some(id) = texture_ids.get(index)
        {
            return resolver.load_texture_by_id(id);
        }

        // Pre-Legion models use embedded texture names - we can't load them directly
        // since we don't have FileDataIDs, just return an error with the filename
        if let Some(texture) = self.textures.get(index)
            && !texture.filename.string.data.is_empty()
        {
            let filename = String::from_utf8_lossy(&texture.filename.string.data).to_string();
            let clean_filename = filename.trim_end_matches('\0').to_string();
            return Err(M2Error::ExternalFileError(format!(
                "Cannot load pre-Legion texture '{}' without FileDataID",
                clean_filename
            )));
        }

        Err(M2Error::ExternalFileError(format!(
            "Texture index {} not found",
            index
        )))
    }

    /// Get all skin file IDs
    pub fn get_skin_file_ids(&self) -> Option<&[u32]> {
        self.skin_file_ids.as_ref().map(|ids| ids.ids.as_slice())
    }

    /// Get all animation file IDs
    pub fn get_animation_file_ids(&self) -> Option<&[u32]> {
        self.animation_file_ids
            .as_ref()
            .map(|ids| ids.ids.as_slice())
    }

    /// Get all texture file IDs
    pub fn get_texture_file_ids(&self) -> Option<&[u32]> {
        self.texture_file_ids.as_ref().map(|ids| ids.ids.as_slice())
    }

    /// Configure `SFID`/`TXID` FileDataID chunks for an MD21 container.
    ///
    /// Supplying `skin_file_ids` sets the `SFID` chunk and requires one
    /// non-zero FileDataID per skin profile. Supplying `texture_file_ids`
    /// sets the `TXID` chunk and requires one non-zero FileDataID per
    /// model texture. Pass `None` to keep an existing reference table.
    ///
    /// The model is marked as chunked and its raw container chunk list is
    /// updated so `write_checked` emits the exact `SFID`/`TXID` payloads.
    pub fn configure_chunked_file_data_ids(
        &mut self,
        skin_file_ids: Option<Vec<u32>>,
        texture_file_ids: Option<Vec<u32>>,
    ) -> Result<()> {
        if skin_file_ids.is_none() && texture_file_ids.is_none() {
            return Err(M2Error::ValidationError(
                "chunked file references require skin or texture FileDataIDs".to_string(),
            ));
        }
        if let Some(ids) = &skin_file_ids {
            if ids.is_empty() || ids.contains(&0) {
                return Err(M2Error::ValidationError(
                    "skin FileDataIDs must be non-empty and non-zero".to_string(),
                ));
            }
            if let Some(count) = self.header.num_skin_profiles
                && ids.len() != count as usize
            {
                return Err(M2Error::ValidationError(format!(
                    "SFID count {} does not match skin profile count {count}",
                    ids.len()
                )));
            }
        }
        if let Some(ids) = &texture_file_ids {
            if ids.is_empty() || ids.contains(&0) {
                return Err(M2Error::ValidationError(
                    "texture FileDataIDs must be non-empty and non-zero".to_string(),
                ));
            }
            if ids.len() != self.textures.len() {
                return Err(M2Error::ValidationError(format!(
                    "TXID count {} does not match texture count {}",
                    ids.len(),
                    self.textures.len()
                )));
            }
        }
        if let Some(ids) = skin_file_ids {
            let payload: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
            if let Some((_, existing)) = self
                .raw_data
                .container_chunks
                .iter_mut()
                .find(|(magic, _)| magic == b"SFID")
            {
                *existing = payload;
            } else {
                self.raw_data.container_chunks.push((*b"SFID", payload));
            }
            self.skin_file_ids = Some(SkinFileIds { ids });
        }
        if let Some(ids) = texture_file_ids {
            let payload: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
            if let Some((_, existing)) = self
                .raw_data
                .container_chunks
                .iter_mut()
                .find(|(magic, _)| magic == b"TXID")
            {
                *existing = payload;
            } else {
                self.raw_data.container_chunks.push((*b"TXID", payload));
            }
            self.texture_file_ids = Some(TextureFileIds { ids });
        }
        self.raw_data.chunked = true;
        Ok(())
    }

    /// Get the physics file ID
    pub fn get_physics_file_id(&self) -> Option<u32> {
        self.physics_file_id.as_ref().map(|id| id.id)
    }

    /// Get the skeleton file ID
    pub fn get_skeleton_file_id(&self) -> Option<u32> {
        self.skeleton_file_id.as_ref().map(|id| id.id)
    }

    /// Get all bone file IDs
    pub fn get_bone_file_ids(&self) -> Option<&[u32]> {
        self.bone_file_ids.as_ref().map(|ids| ids.ids.as_slice())
    }

    /// Get the LOD data
    pub fn get_lod_data(&self) -> Option<&LodData> {
        self.lod_data.as_ref()
    }

    /// Load physics data using a FileResolver
    pub fn load_physics(&self, resolver: &dyn FileResolver) -> Result<Option<PhysicsData>> {
        match &self.physics_file_id {
            Some(pfid) => {
                let data = resolver.load_physics_by_id(&pfid.id)?;
                Ok(Some(PhysicsData::parse(&data)?))
            }
            None => Ok(None),
        }
    }

    /// Load skeleton data using a FileResolver
    pub fn load_skeleton(&self, resolver: &dyn FileResolver) -> Result<Option<SkeletonData>> {
        match &self.skeleton_file_id {
            Some(skid) => {
                let data = resolver.load_skeleton_by_id(&skid.id)?;
                Ok(Some(SkeletonData::parse(&data)?))
            }
            None => Ok(None),
        }
    }

    /// Load bone data by index using a FileResolver
    pub fn load_bone_data(
        &self,
        index: usize,
        resolver: &dyn FileResolver,
    ) -> Result<Option<BoneData>> {
        match &self.bone_file_ids {
            Some(bfid) => {
                if let Some(id) = bfid.get(index) {
                    let data = resolver.load_bone_by_id(&id)?;
                    Ok(Some(BoneData::parse(&data)?))
                } else {
                    Err(M2Error::ExternalFileError(format!(
                        "Bone index {} out of range",
                        index
                    )))
                }
            }
            None => Ok(None),
        }
    }

    /// Get the number of bone files referenced
    pub fn bone_file_count(&self) -> usize {
        self.bone_file_ids.as_ref().map_or(0, |ids| ids.len())
    }

    /// Check if the model has LOD data
    pub fn has_lod_data(&self) -> bool {
        self.lod_data.is_some()
    }

    /// Check if an animation sequence is blacklisted
    pub fn is_animation_blacklisted(&self, sequence_id: u16) -> bool {
        self.parent_animation_blacklist
            .as_ref()
            .is_some_and(|pabc| pabc.blacklisted_sequences.contains(&sequence_id))
    }

    /// Get extended particle data
    pub fn get_extended_particle_data(&self) -> Option<&ExtendedParticleData> {
        self.extended_particle_data.as_ref()
    }

    /// Get parent animation blacklist
    pub fn get_parent_animation_blacklist(&self) -> Option<&ParentAnimationBlacklist> {
        self.parent_animation_blacklist.as_ref()
    }

    /// Get parent animation data
    pub fn get_parent_animation_data(&self) -> Option<&ParentAnimationData> {
        self.parent_animation_data.as_ref()
    }

    /// Get waterfall effect data
    pub fn get_waterfall_effect(&self) -> Option<&WaterfallEffect> {
        self.waterfall_effect.as_ref()
    }

    /// Get edge fade data
    pub fn get_edge_fade_data(&self) -> Option<&EdgeFadeData> {
        self.edge_fade_data.as_ref()
    }

    /// Get model alpha data
    pub fn get_model_alpha_data(&self) -> Option<&ModelAlphaData> {
        self.model_alpha_data.as_ref()
    }

    /// Get lighting details
    pub fn get_lighting_details(&self) -> Option<&LightingDetails> {
        self.lighting_details.as_ref()
    }

    /// Get recursive particle model IDs
    pub fn get_recursive_particle_ids(&self) -> Option<&[u32]> {
        self.recursive_particle_ids
            .as_ref()
            .map(|ids| ids.model_ids.as_slice())
    }

    /// Get geometry particle model IDs
    pub fn get_geometry_particle_ids(&self) -> Option<&[u32]> {
        self.geometry_particle_ids
            .as_ref()
            .map(|ids| ids.model_ids.as_slice())
    }

    /// Load particle models using a FileResolver
    /// This method implements recursion protection to avoid infinite loops
    pub fn load_particle_models(
        &self,
        file_resolver: &dyn crate::file_resolver::FileResolver,
    ) -> crate::error::Result<Vec<M2Model>> {
        let mut models = Vec::new();
        let mut loaded_ids = std::collections::HashSet::new();

        // Load recursive particle models with protection against infinite recursion
        if let Some(rpid) = &self.recursive_particle_ids {
            for &id in &rpid.model_ids {
                if !loaded_ids.contains(&id) {
                    loaded_ids.insert(id);

                    match file_resolver.load_animation_by_id(id) {
                        Ok(data) => {
                            let mut cursor = std::io::Cursor::new(data);
                            match parse_m2(&mut cursor) {
                                Ok(format) => models.push(format.model().clone()),
                                Err(e) => {
                                    // Log warning but continue loading other models
                                    eprintln!(
                                        "Warning: Failed to load recursive particle model {}: {:?}",
                                        id, e
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            eprintln!(
                                "Warning: Failed to load recursive particle model data {}: {:?}",
                                id, e
                            );
                        }
                    }
                }
            }
        }

        // Load geometry particle models
        if let Some(gpid) = &self.geometry_particle_ids {
            for &id in &gpid.model_ids {
                if !loaded_ids.contains(&id) {
                    loaded_ids.insert(id);

                    match file_resolver.load_animation_by_id(id) {
                        Ok(data) => {
                            let mut cursor = std::io::Cursor::new(data);
                            match parse_m2(&mut cursor) {
                                Ok(format) => models.push(format.model().clone()),
                                Err(e) => {
                                    eprintln!(
                                        "Warning: Failed to load geometry particle model {}: {:?}",
                                        id, e
                                    );
                                }
                            }
                        }
                        Err(e) => {
                            eprintln!(
                                "Warning: Failed to load geometry particle model data {}: {:?}",
                                id, e
                            );
                        }
                    }
                }
            }
        }

        Ok(models)
    }

    /// Check if the model has any advanced rendering features
    /// Get parent sequence bounds data (PSBC chunk)
    pub fn get_parent_sequence_bounds(&self) -> Option<&ParentSequenceBounds> {
        self.parent_sequence_bounds.as_ref()
    }

    /// Get parent event data (PEDC chunk)
    pub fn get_parent_event_data(&self) -> Option<&ParentEventData> {
        self.parent_event_data.as_ref()
    }

    /// Resolve all `PEDC` parent event timestamp tracks for sampling.
    #[must_use]
    pub fn resolved_parent_events(
        &self,
    ) -> Vec<crate::chunks::rendering_enhancements::ResolvedParentEventTrack> {
        self.parent_event_data
            .as_ref()
            .map(|data| data.resolved_tracks.clone())
            .unwrap_or_default()
    }

    /// Get collision mesh data (PCOL chunk)
    pub fn get_collision_mesh_data(&self) -> Option<&CollisionMeshData> {
        self.collision_mesh_data.as_ref()
    }

    /// Get physics file data (PFDC chunk)
    pub fn get_physics_file_data(&self) -> Option<&PhysicsFileDataChunk> {
        self.physics_file_data.as_ref()
    }

    /// Check if model has advanced features (Legion+)
    pub fn has_advanced_features(&self) -> bool {
        self.extended_particle_data.is_some()
            || self.parent_animation_blacklist.is_some()
            || self.parent_animation_data.is_some()
            || self.parent_sequence_bounds.is_some()
            || self.parent_event_data.is_some()
            || self.waterfall_effect.is_some()
            || self.edge_fade_data.is_some()
            || self.model_alpha_data.is_some()
            || self.lighting_details.is_some()
            || self.recursive_particle_ids.is_some()
            || self.geometry_particle_ids.is_some()
            || self.collision_mesh_data.is_some()
            || self.physics_file_data.is_some()
    }

    /// Replace trigger timestamps for one event and sequence.
    ///
    /// Pre-WotLK tracks are re-encoded as flat timestamps plus per-sequence
    /// interpolation ranges; WotLK+ tracks rebuild the nested per-sequence
    /// timestamp blob. The original offset keys are preserved so
    /// [`M2Model::write`] relocates the updated arrays on serialization.
    ///
    /// # Errors
    ///
    /// Returns an error for an out-of-range event/sequence index, a global
    /// event sequence other than index 0, or sequence-count overflow.
    pub fn set_event_sequence_timestamps(
        &mut self,
        event_index: usize,
        sequence_index: usize,
        timestamps: &[u32],
    ) -> Result<()> {
        let event = self.events.get(event_index).cloned().ok_or_else(|| {
            M2Error::ValidationError(format!(
                "event index {event_index} out of range (model has {} events)",
                self.events.len()
            ))
        })?;
        let sequence_count = self.animations.len();
        if sequence_index >= sequence_count {
            return Err(M2Error::ValidationError(format!(
                "sequence index {sequence_index} out of range (model has {sequence_count} sequences)"
            )));
        }
        if event.global_sequence != -1 && sequence_index != 0 {
            return Err(M2Error::ValidationError(
                "global event tracks only use sequence index 0".to_string(),
            ));
        }
        let raw_position = self
            .raw_data
            .event_data
            .iter()
            .position(|raw| raw.event_index == event_index);
        let mut raw = raw_position.map_or_else(
            || EventRaw {
                event_index,
                original_ranges_offset: event.ranges.offset,
                original_timestamps_offset: event.times.offset,
                ..EventRaw::default()
            },
            |position| self.raw_data.event_data[position].clone(),
        );
        let version = self.header.version;
        if version >= 264 {
            let existing_outer = raw.nested_timestamps_outer_count as usize;
            let outer_count = if event.global_sequence != -1 {
                1
            } else {
                sequence_count
                    .max(event.times.count as usize)
                    .max(existing_outer)
            };
            let mut arrays = if !raw.timestamps.is_empty() && existing_outer > 0 {
                decode_nested_arrays(&raw.timestamps, existing_outer as u32, 4)
            } else {
                Vec::new()
            };
            arrays.resize_with(outer_count, Vec::new);
            let slot = if event.global_sequence != -1 {
                0
            } else {
                sequence_index
            };
            arrays[slot] = encode_event_u32s(timestamps);
            raw.timestamps = encode_nested_arrays(&arrays, 4);
            raw.nested_timestamps_outer_count = u32::try_from(outer_count).map_err(|_| {
                M2Error::ValidationError("event sequence count overflow".to_string())
            })?;
            raw.nested_values_outer_count = 0;
            let event = self.events.get_mut(event_index).ok_or_else(|| {
                M2Error::ValidationError(format!("event index {event_index} disappeared"))
            })?;
            event.times = M2Array::new(
                u32::try_from(outer_count).map_err(|_| {
                    M2Error::ValidationError("event sequence count overflow".to_string())
                })?,
                raw.original_timestamps_offset,
            );
        } else {
            let slot = if event.global_sequence != -1 {
                0
            } else {
                sequence_index
            };
            let mut sequences = decode_legacy_event_times(
                &raw.ranges,
                &raw.timestamps,
                sequence_count,
                event.global_sequence,
            );
            if sequences.len() <= slot {
                sequences.resize(slot + 1, Vec::new());
            }
            sequences[slot] = timestamps.to_vec();
            if event.global_sequence != -1 || raw.ranges.is_empty() {
                let flat: Vec<u32> = if event.global_sequence != -1 {
                    timestamps.to_vec()
                } else {
                    sequences.iter().flatten().copied().collect()
                };
                raw.ranges.clear();
                raw.timestamps = encode_event_u32s(&flat);
                let event = self.events.get_mut(event_index).ok_or_else(|| {
                    M2Error::ValidationError(format!("event index {event_index} disappeared"))
                })?;
                event.times = M2Array::new(
                    u32::try_from(flat.len()).map_err(|_| {
                        M2Error::ValidationError("event timestamp count overflow".to_string())
                    })?,
                    raw.original_timestamps_offset,
                );
                if event.global_sequence != -1 {
                    event.ranges = M2Array::default();
                }
            } else {
                let existing_range_count = raw.ranges.len() / 8;
                let mut flat = Vec::new();
                let mut range_bytes = Vec::new();
                let range_count = existing_range_count.max(sequences.len());
                for index in 0..range_count {
                    match sequences.get(index) {
                        Some(sequence) if !sequence.is_empty() => {
                            let start = u32::try_from(flat.len()).unwrap_or(u32::MAX);
                            flat.extend_from_slice(sequence);
                            let end =
                                u32::try_from(flat.len().saturating_sub(1)).unwrap_or(u32::MAX);
                            range_bytes.extend_from_slice(&start.to_le_bytes());
                            range_bytes.extend_from_slice(&end.to_le_bytes());
                        }
                        _ => {
                            range_bytes.extend_from_slice(&1u32.to_le_bytes());
                            range_bytes.extend_from_slice(&0u32.to_le_bytes());
                        }
                    }
                }
                raw.ranges = range_bytes;
                raw.timestamps = encode_event_u32s(&flat);
                let event = self.events.get_mut(event_index).ok_or_else(|| {
                    M2Error::ValidationError(format!("event index {event_index} disappeared"))
                })?;
                event.times = M2Array::new(
                    u32::try_from(flat.len()).map_err(|_| {
                        M2Error::ValidationError("event timestamp count overflow".to_string())
                    })?,
                    raw.original_timestamps_offset,
                );
                event.ranges = M2Array::new(
                    u32::try_from(range_count).map_err(|_| {
                        M2Error::ValidationError("event range count overflow".to_string())
                    })?,
                    raw.original_ranges_offset,
                );
            }
        }
        if let Some(position) = raw_position {
            self.raw_data.event_data[position] = raw;
        } else {
            self.raw_data.event_data.push(raw);
            self.raw_data.event_data.sort_by_key(|raw| raw.event_index);
        }
        Ok(())
    }

    /// Decode event trigger timestamps for every model sequence.
    ///
    /// Pre-WotLK event tracks store one global timestamp array sliced by
    /// per-sequence interpolation ranges; WotLK+ tracks store one timestamp
    /// array per sequence in the raw event nested-block payload. The result
    /// preserves one [`ResolvedM2EventTrack`] per model event.
    #[must_use]
    pub fn resolved_events(&self) -> Vec<ResolvedM2EventTrack> {
        let version = self.header.version;
        let sequence_count = self.animations.len();
        self.events
            .iter()
            .enumerate()
            .map(|(event_index, event)| {
                let raw = self
                    .raw_data
                    .event_data
                    .iter()
                    .find(|raw| raw.event_index == event_index);
                let sequence_times = raw.map_or_else(
                    || vec![Vec::new(); sequence_count],
                    |raw| {
                        if version >= 264 {
                            decode_nested_event_times(
                                &raw.timestamps,
                                raw.nested_timestamps_outer_count as usize,
                                sequence_count,
                                event.global_sequence,
                            )
                        } else {
                            decode_legacy_event_times(
                                &raw.ranges,
                                &raw.timestamps,
                                sequence_count,
                                event.global_sequence,
                            )
                        }
                    },
                );
                ResolvedM2EventTrack {
                    index: event_index,
                    identifier: event.identifier,
                    data: event.data,
                    bone_index: event.bone_index,
                    local_position: event.position,
                    interpolation_type: event.interp_type,
                    loop_index: event.global_sequence,
                    sequence_times,
                }
            })
            .collect()
    }
}

fn read_event_u32s(bytes: &[u8]) -> Vec<u32> {
    let (chunks, _) = bytes.as_chunks::<4>();
    chunks
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect()
}

fn encode_event_u32s(values: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for &value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn decode_legacy_event_times(
    raw_ranges: &[u8],
    raw_timestamps: &[u8],
    sequence_count: usize,
    loop_index: i16,
) -> Vec<Vec<u32>> {
    let timestamps = read_event_u32s(raw_timestamps);
    let (range_chunks, _) = raw_ranges.as_chunks::<8>();
    let ranges: Vec<(u32, u32)> = range_chunks
        .iter()
        .map(|chunk| {
            (
                u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
                u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]),
            )
        })
        .collect();
    let mut sequence_times = vec![Vec::new(); sequence_count];
    if timestamps.is_empty() {
        return sequence_times;
    }
    if loop_index != -1 || ranges.is_empty() {
        if sequence_count > 0 {
            sequence_times[0] = timestamps;
        }
        return sequence_times;
    }
    for (sequence_index, (minimum, maximum)) in ranges.iter().enumerate().take(sequence_count) {
        let first = (*minimum as usize).min(timestamps.len());
        let end = ((*maximum as usize).saturating_add(1)).min(timestamps.len());
        if end > first {
            sequence_times[sequence_index] = timestamps[first..end].to_vec();
        }
    }
    sequence_times
}

fn decode_nested_event_times(
    raw_timestamps: &[u8],
    outer_count: usize,
    sequence_count: usize,
    loop_index: i16,
) -> Vec<Vec<u32>> {
    let mut sequence_times = vec![Vec::new(); sequence_count];
    if raw_timestamps.is_empty() || outer_count == 0 {
        return sequence_times;
    }
    for (sequence_index, sequence_times_slot) in sequence_times.iter_mut().enumerate() {
        let slot = if loop_index != -1 { 0 } else { sequence_index };
        if slot >= outer_count {
            continue;
        }
        let header = slot * 8;
        if header + 8 > raw_timestamps.len() {
            continue;
        }
        let count = u32::from_le_bytes([
            raw_timestamps[header],
            raw_timestamps[header + 1],
            raw_timestamps[header + 2],
            raw_timestamps[header + 3],
        ]) as usize;
        let offset = u32::from_le_bytes([
            raw_timestamps[header + 4],
            raw_timestamps[header + 5],
            raw_timestamps[header + 6],
            raw_timestamps[header + 7],
        ]) as usize;
        let Some(bytes_len) = count.checked_mul(4) else {
            continue;
        };
        let Some(end) = offset.checked_add(bytes_len) else {
            continue;
        };
        if count == 0 || offset == 0 || end > raw_timestamps.len() {
            continue;
        }
        *sequence_times_slot = read_event_u32s(&raw_timestamps[offset..end]);
    }
    sequence_times
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::{AnimationFileIds, SkinFileIds, TextureFileIds};
    use crate::header::{M2_MAGIC_CHUNKED, M2_MAGIC_LEGACY};
    use std::io::Cursor;

    fn minimal_md20_payload(version: u32) -> Vec<u8> {
        let mut payload = Vec::new();
        payload.extend_from_slice(&M2_MAGIC_LEGACY);
        payload.extend_from_slice(&version.to_le_bytes());
        payload.extend_from_slice(&[0u8; 400]);
        payload
    }

    fn chunked_file(payload: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&M2_MAGIC_CHUNKED);
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        data.extend_from_slice(payload);
        data
    }

    #[test]
    fn test_m2_format_detection_legacy() {
        let data = minimal_md20_payload(256);
        let mut cursor = Cursor::new(data);
        let result = parse_m2(&mut cursor);

        assert!(result.is_ok());
        let format = result.unwrap();
        assert!(format.is_legacy());
        assert!(!format.is_chunked());
    }

    #[test]
    fn test_chunked_write_checked_preserves_side_chunks() {
        let payload = minimal_md20_payload(272);
        let mut data = chunked_file(&payload);
        data.extend_from_slice(b"SFID");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&123u32.to_le_bytes());
        data.extend_from_slice(b"TXID");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&456u32.to_le_bytes());
        let format = parse_m2(&mut Cursor::new(&data)).expect("parse chunked M2");
        assert!(format.is_chunked());
        let mut output = Cursor::new(Vec::new());
        format
            .model()
            .write_chunked(&mut output)
            .expect("chunked container write");
        let bytes = output.into_inner();
        assert_eq!(&bytes[..4], b"MD21");
        let reparsed = parse_m2(&mut Cursor::new(&bytes)).expect("reparse chunked M2");
        assert!(reparsed.is_chunked());
        assert_eq!(
            reparsed.model().raw_data.container_chunks,
            vec![
                (*b"SFID", 123u32.to_le_bytes().to_vec()),
                (*b"TXID", 456u32.to_le_bytes().to_vec())
            ]
        );
    }

    #[test]
    fn conversion_to_wotlk_clears_pre_wotlk_raw_fields() {
        let mut model = M2Model {
            header: M2Header::new(M2Version::Vanilla),
            ..Default::default()
        };
        model.raw_data.playable_animation_lookup = vec![1, 2, 3];
        model.raw_data.texture_flipbooks = Some(vec![4, 5, 6, 7]);
        let converted = model.convert(M2Version::WotLK).expect("convert to WotLK");
        assert!(converted.raw_data.playable_animation_lookup.is_empty());
        assert!(converted.raw_data.texture_flipbooks.is_none());
    }

    #[test]
    fn configure_chunked_file_data_ids_syncs_sfid_txid_chunks() {
        use crate::chunks::texture::{M2TextureFlags, M2TextureType};
        let mut model = M2Model {
            header: M2Header::new(M2Version::Forever),
            ..Default::default()
        };
        model.header.num_skin_profiles = Some(2);
        model.textures.push(M2Texture {
            texture_type: M2TextureType::Hardcoded,
            flags: M2TextureFlags::empty(),
            filename: crate::common::M2ArrayString::default(),
        });
        model
            .configure_chunked_file_data_ids(Some(vec![495_117, 495_118]), Some(vec![190_722]))
            .expect("configure chunked FileDataIDs");
        assert!(model.raw_data.chunked);
        assert_eq!(model.get_skin_file_ids(), Some(&[495_117, 495_118][..]));
        assert_eq!(model.get_texture_file_ids(), Some(&[190_722][..]));
        assert_eq!(
            model.raw_data.container_chunks,
            vec![
                (
                    *b"SFID",
                    [495_117u32, 495_118]
                        .iter()
                        .flat_map(|id| id.to_le_bytes())
                        .collect::<Vec<u8>>()
                ),
                (*b"TXID", 190_722u32.to_le_bytes().to_vec()),
            ]
        );
        assert!(
            model
                .configure_chunked_file_data_ids(Some(vec![495_117]), None)
                .is_err()
        );
        assert!(
            model
                .configure_chunked_file_data_ids(Some(vec![0, 0]), None)
                .is_err()
        );
        assert!(
            model
                .configure_chunked_file_data_ids(None, Some(vec![1, 2]))
                .is_err()
        );
        let mut bytes = Cursor::new(Vec::new());
        model.write_chunked(&mut bytes).expect("write chunked");
        let reparsed = parse_m2(&mut Cursor::new(bytes.into_inner())).expect("reparse chunked");
        assert_eq!(
            reparsed.model().raw_data.container_chunks,
            model.raw_data.container_chunks
        );
        assert_eq!(
            reparsed.model().get_skin_file_ids(),
            model.get_skin_file_ids()
        );
        assert_eq!(
            reparsed.model().get_texture_file_ids(),
            model.get_texture_file_ids()
        );
    }

    #[test]
    fn test_m2_format_detection_chunked() {
        let payload = minimal_md20_payload(276);
        let data = chunked_file(&payload);
        let mut cursor = Cursor::new(data);
        let format = parse_m2(&mut cursor).expect("parse chunked M2");
        assert!(format.is_chunked());
        assert!(!format.is_legacy());
        assert_eq!(format.model().header.version, 276);
        assert_eq!(format.model().header.magic, M2_MAGIC_LEGACY);
    }

    #[test]
    fn test_m2_chunked_parses_md20_payload_with_chunk_relative_offsets() {
        let original = M2Model {
            header: M2Header::new(M2Version::Cataclysm),
            name: Some("chunked_test.m2".to_string()),
            ..Default::default()
        };
        let mut payload_cursor = Cursor::new(Vec::new());
        original.write(&mut payload_cursor).unwrap();
        let payload = payload_cursor.into_inner();
        assert!(payload.len() > 8);
        assert_eq!(&payload[..4], &M2_MAGIC_LEGACY);

        let data = chunked_file(&payload);
        let format = parse_m2(&mut Cursor::new(data)).expect("parse chunked model");
        assert!(format.is_chunked());
        let parsed = format.model();
        assert_eq!(parsed.name.as_deref(), Some("chunked_test.m2"));
        assert_eq!(parsed.header.version, 272);
    }

    #[test]
    fn test_m2_chunked_unknown_chunk_preserved() {
        let payload = minimal_md20_payload(256);
        let mut data = chunked_file(&payload);
        data.extend_from_slice(b"UNKN");
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let mut cursor = Cursor::new(data);
        let format = parse_m2(&mut cursor).expect("parse chunked M2");
        let model = format.model();
        assert_eq!(
            model.raw_data.unknown_chunks,
            vec![(*b"UNKN", vec![0xDE, 0xAD, 0xBE, 0xEF])]
        );
    }

    #[test]
    fn test_invalid_magic_detection() {
        let data = b"FAIL\x00\x00\x00\x00"; // Invalid magic
        let mut cursor = Cursor::new(data);
        let result = parse_m2(&mut cursor);

        assert!(result.is_err());
        match result.unwrap_err() {
            M2Error::InvalidMagicBytes(magic) => {
                assert_eq!(&magic, b"FAIL");
            }
            other => panic!("Expected InvalidMagicBytes error, got: {:?}", other),
        }
    }

    #[test]
    fn test_m2_format_model_access() {
        // Test that we can access the underlying model from both formats
        use crate::version::M2Version;

        // Create a test model
        let mut test_model = M2Model {
            header: M2Header::new(M2Version::Vanilla),
            name: Some("test".to_string()),
            global_sequences: Vec::new(),
            animations: Vec::new(),
            animation_lookup: Vec::new(),
            bones: Vec::new(),
            key_bone_lookup: Vec::new(),
            vertices: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            particle_emitters: Vec::new(),
            ribbon_emitters: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            events: Vec::new(),
            attachments: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            raw_data: M2RawData::default(),
            skin_file_ids: None,
            animation_file_ids: None,
            texture_file_ids: None,
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: None,
            parent_animation_blacklist: None,
            parent_animation_data: None,
            waterfall_effect: None,
            edge_fade_data: None,
            model_alpha_data: None,
            lighting_details: None,
            recursive_particle_ids: None,
            geometry_particle_ids: None,
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        };

        // Test legacy format access
        let legacy_format = M2Format::Legacy(test_model.clone());
        assert_eq!(legacy_format.model().name.as_ref().unwrap(), "test");
        assert!(legacy_format.is_legacy());

        // Test chunked format access
        test_model.skin_file_ids = Some(SkinFileIds { ids: vec![1, 2, 3] });
        let chunked_format = M2Format::Chunked(test_model.clone());
        assert_eq!(chunked_format.model().name.as_ref().unwrap(), "test");
        assert!(chunked_format.is_chunked());
        assert_eq!(
            chunked_format.model().skin_file_ids.as_ref().unwrap().len(),
            3
        );
    }

    #[test]
    fn test_file_reference_methods() {
        use crate::file_resolver::ListfileResolver;
        use crate::version::M2Version;

        // Create a chunked format model with file references
        let mut model = M2Model {
            header: M2Header::new(M2Version::Legion),
            name: Some("test_model".to_string()),
            global_sequences: Vec::new(),
            animations: Vec::new(),
            animation_lookup: Vec::new(),
            bones: Vec::new(),
            key_bone_lookup: Vec::new(),
            vertices: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            particle_emitters: Vec::new(),
            ribbon_emitters: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            events: Vec::new(),
            attachments: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            raw_data: M2RawData::default(),
            skin_file_ids: Some(SkinFileIds {
                ids: vec![123456, 789012],
            }),
            animation_file_ids: Some(AnimationFileIds {
                ids: vec![111111, 222222],
            }),
            texture_file_ids: Some(TextureFileIds {
                ids: vec![333333, 444444],
            }),
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: None,
            parent_animation_blacklist: None,
            parent_animation_data: None,
            waterfall_effect: None,
            edge_fade_data: None,
            model_alpha_data: None,
            lighting_details: None,
            recursive_particle_ids: None,
            geometry_particle_ids: None,
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        };

        // Test file count methods
        assert!(model.has_external_files());
        assert_eq!(model.skin_file_count(), 2);
        assert_eq!(model.animation_file_count(), 2);
        assert_eq!(model.texture_file_count(), 2);

        // Test getter methods
        assert_eq!(
            model.get_skin_file_ids(),
            Some([123456u32, 789012u32].as_slice())
        );
        assert_eq!(
            model.get_animation_file_ids(),
            Some([111111u32, 222222u32].as_slice())
        );
        assert_eq!(
            model.get_texture_file_ids(),
            Some([333333u32, 444444u32].as_slice())
        );

        // Create a mock resolver
        let mut resolver = ListfileResolver::new();
        resolver.add_mapping(123456, "character/human/male/humanmale00.skin");
        resolver.add_mapping(789012, "character/human/male/humanmale01.skin");
        resolver.add_mapping(111111, "character/human/male/humanmale_walk.anim");
        resolver.add_mapping(222222, "character/human/male/humanmale_run.anim");
        resolver.add_mapping(333333, "character/textures/skin_human_male.blp");
        resolver.add_mapping(444444, "character/textures/hair_human_male.blp");

        // Test path resolution
        assert_eq!(
            model.resolve_skin_path(0, &resolver).unwrap(),
            "character/human/male/humanmale00.skin"
        );
        assert_eq!(
            model.resolve_skin_path(1, &resolver).unwrap(),
            "character/human/male/humanmale01.skin"
        );
        assert!(model.resolve_skin_path(2, &resolver).is_err()); // Out of range

        assert_eq!(
            model.resolve_animation_path(0, &resolver).unwrap(),
            "character/human/male/humanmale_walk.anim"
        );
        assert_eq!(
            model.resolve_animation_path(1, &resolver).unwrap(),
            "character/human/male/humanmale_run.anim"
        );
        assert!(model.resolve_animation_path(2, &resolver).is_err()); // Out of range

        assert_eq!(
            model.resolve_texture_path(0, &resolver).unwrap(),
            "character/textures/skin_human_male.blp"
        );
        assert_eq!(
            model.resolve_texture_path(1, &resolver).unwrap(),
            "character/textures/hair_human_male.blp"
        );
        assert!(model.resolve_texture_path(2, &resolver).is_err()); // Out of range

        // Test loading methods (they should return errors since we don't have actual files)
        assert!(model.load_skin_file(0, &resolver).is_err());
        assert!(model.load_animation_file(0, &resolver).is_err());
        assert!(model.load_texture_file(0, &resolver).is_err());

        // Test model without external files
        model.skin_file_ids = None;
        model.animation_file_ids = None;
        model.texture_file_ids = None;

        // This model doesn't have advanced features initially, so it should not have external files
        assert!(!model.has_external_files());

        // Just ensure the test runs properly by clearing any existing advanced features
        model.extended_particle_data = None;
        model.parent_animation_blacklist = None;
        model.parent_animation_data = None;
        model.waterfall_effect = None;
        model.edge_fade_data = None;
        model.model_alpha_data = None;
        model.lighting_details = None;
        model.recursive_particle_ids = None;
        model.geometry_particle_ids = None;

        assert!(!model.has_external_files());
        assert_eq!(model.skin_file_count(), 0);
        assert_eq!(model.animation_file_count(), 0);
        assert_eq!(model.texture_file_count(), 0);

        assert!(model.resolve_skin_path(0, &resolver).is_err());
        assert!(model.resolve_animation_path(0, &resolver).is_err());
        assert!(model.resolve_texture_path(0, &resolver).is_err());
    }

    #[test]
    fn test_legacy_model_texture_handling() {
        use crate::chunks::texture::{M2Texture, M2TextureFlags, M2TextureType};
        use crate::common::{FixedString, M2Array, M2ArrayString};
        use crate::file_resolver::ListfileResolver;
        use crate::version::M2Version;

        // Create a legacy model with embedded texture names
        let texture_filename = "character/textures/skin_human_male.blp";
        let mut filename_data = texture_filename.as_bytes().to_vec();
        filename_data.push(0); // Null terminator

        let texture = M2Texture {
            texture_type: M2TextureType::Body,
            flags: M2TextureFlags::empty(),
            filename: M2ArrayString {
                array: M2Array::new(filename_data.len() as u32, 0),
                string: FixedString {
                    data: filename_data,
                },
            },
        };

        let model = M2Model {
            header: M2Header::new(M2Version::Vanilla),
            name: Some("legacy_model".to_string()),
            global_sequences: Vec::new(),
            animations: Vec::new(),
            animation_lookup: Vec::new(),
            bones: Vec::new(),
            key_bone_lookup: Vec::new(),
            vertices: Vec::new(),
            textures: vec![texture],
            materials: Vec::new(),
            particle_emitters: Vec::new(),
            ribbon_emitters: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            events: Vec::new(),
            attachments: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            raw_data: M2RawData::default(),
            skin_file_ids: None,
            animation_file_ids: None,
            texture_file_ids: None,
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: None,
            parent_animation_blacklist: None,
            parent_animation_data: None,
            waterfall_effect: None,
            edge_fade_data: None,
            model_alpha_data: None,
            lighting_details: None,
            recursive_particle_ids: None,
            geometry_particle_ids: None,
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        };

        let resolver = ListfileResolver::new();

        // Test texture path resolution for legacy model
        assert_eq!(
            model.resolve_texture_path(0, &resolver).unwrap(),
            texture_filename
        );

        // Test texture loading for legacy model (should fail with descriptive error)
        match model.load_texture_file(0, &resolver) {
            Err(M2Error::ExternalFileError(msg)) => {
                assert!(msg.contains("Cannot load pre-Legion texture"));
                assert!(msg.contains(texture_filename));
            }
            _ => panic!("Expected external file error for legacy texture loading"),
        }
    }

    #[test]
    fn test_advanced_features() {
        use crate::chunks::rendering_enhancements::*;
        use crate::file_resolver::ListfileResolver;
        use crate::version::M2Version;

        // Create a model with advanced features
        let mut model = M2Model {
            header: M2Header::new(M2Version::Legion),
            name: Some("advanced_model".to_string()),
            global_sequences: Vec::new(),
            animations: Vec::new(),
            animation_lookup: Vec::new(),
            bones: Vec::new(),
            key_bone_lookup: Vec::new(),
            vertices: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            particle_emitters: Vec::new(),
            ribbon_emitters: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            events: Vec::new(),
            attachments: Vec::new(),
            cameras: Vec::new(),
            lights: Vec::new(),
            raw_data: M2RawData::default(),
            skin_file_ids: None,
            animation_file_ids: None,
            texture_file_ids: None,
            physics_file_id: None,
            skeleton_file_id: None,
            bone_file_ids: None,
            lod_data: None,
            extended_particle_data: Some(ExtendedParticleData {
                version: 1,
                particles: Vec::new(),
            }),
            parent_animation_blacklist: Some(ParentAnimationBlacklist {
                blacklisted_sequences: vec![1, 5, 10],
            }),
            parent_animation_data: Some(ParentAnimationData {
                texture_weights: Vec::new(),
                trailing_data: Vec::new(),
            }),
            waterfall_effect: Some(WaterfallEffect {
                version: 1,
                raw_data: vec![0x00, 0x00, 0x80, 0x3F],
            }),
            edge_fade_data: Some(EdgeFadeData {
                entries: vec![EdgeFadeEntry {
                    values: [10.0, 20.0, 0.5],
                    tail: [0u8; 12],
                }],
            }),
            model_alpha_data: Some(ModelAlphaData { coefs: [0.5, 0.2] }),
            lighting_details: Some(LightingDetails {
                records: vec![DetlRecord {
                    flags: 1,
                    scale_half: 0x3C00,
                    diffuse_color_multiplier_half: 0x3800,
                    unknown0: 0,
                    unknown1: 0,
                    unknown2: 0,
                }],
            }),
            recursive_particle_ids: Some(RecursiveParticleIds {
                model_ids: vec![123456, 789012],
            }),
            geometry_particle_ids: Some(GeometryParticleIds {
                model_ids: vec![345678, 901234],
            }),
            texture_animation_chunk: None,
            particle_geoset_data: None,
            dboc_chunk: None,
            afra_chunk: None,
            dpiv_chunk: None,
            parent_sequence_bounds: None,
            parent_event_data: None,
            collision_mesh_data: None,
            physics_file_data: None,
        };

        // Test advanced features detection
        assert!(model.has_advanced_features());
        assert!(model.has_external_files());

        // Test animation blacklisting
        assert!(model.is_animation_blacklisted(1));
        assert!(model.is_animation_blacklisted(5));
        assert!(model.is_animation_blacklisted(10));
        assert!(!model.is_animation_blacklisted(2));

        // Test getters
        assert!(model.get_extended_particle_data().is_some());
        assert!(model.get_parent_animation_blacklist().is_some());
        assert!(model.get_parent_animation_data().is_some());
        assert!(model.get_waterfall_effect().is_some());
        assert!(model.get_edge_fade_data().is_some());
        assert!(model.get_model_alpha_data().is_some());
        assert!(model.get_lighting_details().is_some());

        assert_eq!(
            model.get_recursive_particle_ids(),
            Some([123456u32, 789012u32].as_slice())
        );
        assert_eq!(
            model.get_geometry_particle_ids(),
            Some([345678u32, 901234u32].as_slice())
        );

        // Test waterfall effect version
        let waterfall = model.get_waterfall_effect().unwrap();
        assert_eq!(waterfall.version, 1);
        assert_eq!(waterfall.raw_data, vec![0x00, 0x00, 0x80, 0x3F]);

        // Test edge fade data
        let edge_fade = model.get_edge_fade_data().unwrap();
        assert_eq!(edge_fade.entries[0].values, [10.0, 20.0, 0.5]);

        // Test model alpha data
        let alpha_data = model.get_model_alpha_data().unwrap();
        assert_eq!(alpha_data.coefs, [0.5, 0.2]);

        // Test lighting details
        let lighting = model.get_lighting_details().unwrap();
        assert_eq!(lighting.records[0].flags, 1);

        // Test particle model loading (will fail since we don't have real resolver)
        let resolver = ListfileResolver::new();
        let result = model.load_particle_models(&resolver);
        assert!(result.is_ok()); // Should succeed but return empty list due to resolver not having data

        // Clear all advanced features
        model.extended_particle_data = None;
        model.parent_animation_blacklist = None;
        model.parent_animation_data = None;
        model.waterfall_effect = None;
        model.edge_fade_data = None;
        model.model_alpha_data = None;
        model.lighting_details = None;
        model.recursive_particle_ids = None;
        model.geometry_particle_ids = None;

        assert!(!model.has_advanced_features());
        assert!(!model.has_external_files());
        assert!(!model.is_animation_blacklisted(1));
        assert!(model.get_extended_particle_data().is_none());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_write_read_roundtrip() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        // Create a minimal but complete M2 model
        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::WotLK);
        model.name = Some("TestModel".to_string());

        // Add some test vertices
        for i in 0..4 {
            let vertex = M2Vertex {
                position: C3Vector {
                    x: i as f32,
                    y: 0.0,
                    z: 0.0,
                },
                bone_weights: [255, 0, 0, 0],
                bone_indices: [0, 0, 0, 0],
                normal: C3Vector {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
                tex_coords: C2Vector { x: 0.0, y: 0.0 },
                tex_coords2: None,
            };
            model.vertices.push(vertex);
        }

        // Write to bytes
        let mut buffer = Cursor::new(Vec::new());
        let write_result = model.write(&mut buffer);
        assert!(write_result.is_ok(), "Write should succeed");

        // Read back
        buffer.set_position(0);
        let read_result = M2Model::parse(&mut buffer);
        assert!(read_result.is_ok(), "Read should succeed");

        let read_model = read_result.unwrap();

        // Verify key fields match
        assert_eq!(read_model.name, model.name, "Name should match");
        assert_eq!(
            read_model.vertices.len(),
            model.vertices.len(),
            "Vertex count should match"
        );
        assert_eq!(
            read_model.header.version, model.header.version,
            "Version should match"
        );

        // Verify vertex data
        for (i, (orig, read)) in model
            .vertices
            .iter()
            .zip(read_model.vertices.iter())
            .enumerate()
        {
            assert_eq!(
                orig.position.x, read.position.x,
                "Vertex {} X position should match",
                i
            );
            assert_eq!(
                orig.position.y, read.position.y,
                "Vertex {} Y position should match",
                i
            );
            assert_eq!(
                orig.position.z, read.position.z,
                "Vertex {} Z position should match",
                i
            );
        }
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_version_conversion_roundtrip() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        // Create a WotLK model
        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::WotLK);
        model.name = Some("ConversionTest".to_string());

        // Add a test vertex
        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: None,
        };
        model.vertices.push(vertex);

        // Convert to TBC
        let convert_result = model.convert(M2Version::TBC);
        assert!(convert_result.is_ok(), "Conversion to TBC should succeed");
        let tbc_model = convert_result.unwrap();

        // Verify conversion changed version
        assert_eq!(
            tbc_model.header.version,
            M2Version::TBC.to_header_version(),
            "Version should be TBC"
        );

        // Write TBC model to bytes
        let mut buffer = Cursor::new(Vec::new());
        let write_result = tbc_model.write(&mut buffer);
        assert!(
            write_result.is_ok(),
            "Write of converted model should succeed"
        );

        // Read back and verify
        buffer.set_position(0);
        let read_result = M2Model::parse(&mut buffer);
        assert!(
            read_result.is_ok(),
            "Read of converted model should succeed: {:?}",
            read_result.err()
        );

        let read_model = read_result.unwrap();
        assert_eq!(
            read_model.header.version,
            M2Version::TBC.to_header_version(),
            "Re-read version should be TBC"
        );
        assert_eq!(read_model.vertices.len(), 1, "Should have 1 vertex");
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_cataclysm_roundtrip() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        // Create a Cataclysm model (includes secondary tex coords)
        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::Cataclysm);
        model.name = Some("CataModel".to_string());

        // Add a test vertex with secondary texture coordinates
        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: Some(C2Vector { x: 0.25, y: 0.75 }),
        };
        model.vertices.push(vertex);

        // Write to bytes
        let mut buffer = Cursor::new(Vec::new());
        let write_result = model.write(&mut buffer);
        assert!(
            write_result.is_ok(),
            "Write of Cataclysm model should succeed: {:?}",
            write_result.err()
        );

        // Read back and verify
        buffer.set_position(0);
        let read_result = M2Model::parse(&mut buffer);
        assert!(
            read_result.is_ok(),
            "Read of Cataclysm model should succeed: {:?}",
            read_result.err()
        );

        let read_model = read_result.unwrap();
        assert_eq!(
            read_model.header.version,
            M2Version::Cataclysm.to_header_version(),
            "Re-read version should be Cataclysm (272)"
        );
        assert_eq!(read_model.vertices.len(), 1, "Should have 1 vertex");

        // Cataclysm vertices have secondary tex coords
        assert!(
            read_model.vertices[0].tex_coords2.is_some(),
            "Cataclysm should have secondary tex coords"
        );
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_mop_roundtrip() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        // Create a MoP model
        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::MoP);
        model.name = Some("MoPModel".to_string());

        // Add test vertices
        for i in 0..3 {
            let vertex = M2Vertex {
                position: C3Vector {
                    x: i as f32,
                    y: 0.0,
                    z: 0.0,
                },
                bone_weights: [255, 0, 0, 0],
                bone_indices: [0, 0, 0, 0],
                normal: C3Vector {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
                tex_coords: C2Vector { x: 0.0, y: 0.0 },
                tex_coords2: Some(C2Vector { x: 1.0, y: 1.0 }),
            };
            model.vertices.push(vertex);
        }

        // Write to bytes
        let mut buffer = Cursor::new(Vec::new());
        let write_result = model.write(&mut buffer);
        assert!(
            write_result.is_ok(),
            "Write of MoP model should succeed: {:?}",
            write_result.err()
        );

        // Read back and verify
        buffer.set_position(0);
        let read_result = M2Model::parse(&mut buffer);
        assert!(
            read_result.is_ok(),
            "Read of MoP model should succeed: {:?}",
            read_result.err()
        );

        let read_model = read_result.unwrap();
        assert_eq!(
            read_model.header.version,
            M2Version::MoP.to_header_version(),
            "Re-read version should be MoP (272)"
        );
        assert_eq!(read_model.vertices.len(), 3, "Should have 3 vertices");
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_wotlk_to_cataclysm_conversion() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        // Create a WotLK model
        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::WotLK);
        model.name = Some("WotLKToCata".to_string());

        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: None,
        };
        model.vertices.push(vertex);

        // Convert to Cataclysm
        let converted = model
            .convert(M2Version::Cataclysm)
            .expect("WotLK -> Cataclysm conversion failed");

        assert_eq!(
            converted.header.version,
            M2Version::Cataclysm.to_header_version(),
            "Version should be Cataclysm (272)"
        );

        // Write and re-read
        let mut buffer = Cursor::new(Vec::new());
        converted.write(&mut buffer).expect("Write failed");

        buffer.set_position(0);
        let read_model = M2Model::parse(&mut buffer).expect("Read failed");

        assert_eq!(
            read_model.header.version,
            M2Version::Cataclysm.to_header_version()
        );
        assert_eq!(read_model.vertices.len(), 1);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_wotlk_to_mop_conversion() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::WotLK);
        model.name = Some("WotLKToMoP".to_string());

        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: None,
        };
        model.vertices.push(vertex);

        // Convert to MoP
        let converted = model
            .convert(M2Version::MoP)
            .expect("WotLK -> MoP conversion failed");

        assert_eq!(converted.header.version, M2Version::MoP.to_header_version());

        // Write and re-read
        let mut buffer = Cursor::new(Vec::new());
        converted.write(&mut buffer).expect("Write failed");

        buffer.set_position(0);
        let read_model = M2Model::parse(&mut buffer).expect("Read failed");

        assert_eq!(
            read_model.header.version,
            M2Version::MoP.to_header_version()
        );
        assert_eq!(read_model.vertices.len(), 1);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_wotlk_to_vanilla_conversion() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::WotLK);
        model.name = Some("WotLKToVanilla".to_string());

        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: None,
        };
        model.vertices.push(vertex);

        // Convert to Vanilla
        let converted = model
            .convert(M2Version::Vanilla)
            .expect("WotLK -> Vanilla conversion failed");

        assert_eq!(
            converted.header.version,
            M2Version::Vanilla.to_header_version()
        );

        // Write and re-read
        let mut buffer = Cursor::new(Vec::new());
        converted.write(&mut buffer).expect("Write failed");

        buffer.set_position(0);
        let read_model = M2Model::parse(&mut buffer).expect("Read failed");

        assert_eq!(
            read_model.header.version,
            M2Version::Vanilla.to_header_version()
        );
        assert_eq!(read_model.vertices.len(), 1);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn test_m2_cataclysm_to_wotlk_conversion() {
        use crate::chunks::vertex::M2Vertex;
        use crate::common::{C2Vector, C3Vector};
        use crate::version::M2Version;

        let mut model = M2Model::default();
        model.header = M2Header::new(M2Version::Cataclysm);
        model.name = Some("CataToWotLK".to_string());

        let vertex = M2Vertex {
            position: C3Vector {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            tex_coords: C2Vector { x: 0.5, y: 0.5 },
            tex_coords2: Some(C2Vector { x: 0.25, y: 0.75 }),
        };
        model.vertices.push(vertex);

        // Convert to WotLK
        let converted = model
            .convert(M2Version::WotLK)
            .expect("Cataclysm -> WotLK conversion failed");

        assert_eq!(
            converted.header.version,
            M2Version::WotLK.to_header_version()
        );

        // Write and re-read
        let mut buffer = Cursor::new(Vec::new());
        converted.write(&mut buffer).expect("Write failed");

        buffer.set_position(0);
        let read_model = M2Model::parse(&mut buffer).expect("Read failed");

        assert_eq!(
            read_model.header.version,
            M2Version::WotLK.to_header_version()
        );
        assert_eq!(read_model.vertices.len(), 1);

        // Note: tex_coords2 is present in ALL versions (48-byte vertex format)
        // The secondary texture coords are preserved during conversion
        assert!(read_model.vertices[0].tex_coords2.is_some());
    }

    #[test]
    fn test_validate_allows_particle_only_model_without_vertices() {
        let mut model = M2Model::default();
        model.header.version = 272;
        assert!(model.validate().is_err());
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter::default());
        assert!(model.validate().is_ok());
    }
    #[test]
    fn test_transparency_track_uses_u16_values() {
        assert_eq!(TransparencyTrackType::Alpha.value_size(), 2);
    }
    #[test]
    fn test_resolved_event_times_decode_legacy_ranges() {
        let times = decode_legacy_event_times(
            &[1, 0, 0, 0, 1, 0, 0, 0],
            &[100, 0, 0, 0, 250, 0, 0, 0],
            1,
            -1,
        );
        assert_eq!(times, vec![vec![250]]);
    }

    #[test]
    fn test_resolved_event_times_decode_nested_sequences() {
        let mut raw = Vec::new();
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&16u32.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&0u32.to_le_bytes());
        raw.extend_from_slice(&400u32.to_le_bytes());
        let times = decode_nested_event_times(&raw, 2, 2, -1);
        assert_eq!(times, vec![vec![400], vec![]]);
        let looped = decode_nested_event_times(&raw, 2, 2, 0);
        assert_eq!(looped, vec![vec![400], vec![400]]);
    }

    #[test]
    fn test_set_event_sequence_timestamps_rebuilds_nested_blob() {
        let mut model = M2Model::default();
        model.header.version = 272;
        for id in 0..2u16 {
            model
                .animations
                .push(crate::chunks::animation::M2Animation {
                    animation_id: id,
                    sub_animation_id: 0,
                    start_timestamp: 1500,
                    end_timestamp: None,
                    movement_speed: 0.0,
                    flags: 0,
                    frequency: 0,
                    padding: 0,
                    replay: None,
                    blend_time: 0,
                    minimum_extent: None,
                    maximum_extent: None,
                    extent_radius: None,
                    next_animation: None,
                    aliasing: None,
                });
        }
        let mut event = M2Event::new(*b"$TST", 0);
        event.times = M2Array::new(2, 1234);
        model.events.push(event);
        let raw = EventRaw {
            event_index: 0,
            original_timestamps_offset: 1234,
            nested_timestamps_outer_count: 2,
            timestamps: encode_nested_arrays(&[encode_event_u32s(&[100]), Vec::new()], 4),
            ..EventRaw::default()
        };
        model.raw_data.event_data.push(raw);
        model
            .set_event_sequence_timestamps(0, 1, &[200, 300])
            .expect("set timestamps");
        let resolved = model.resolved_events();
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].timestamps_for_sequence(0), &[100]);
        assert_eq!(resolved[0].timestamps_for_sequence(1), &[200, 300]);
        assert!(model.set_event_sequence_timestamps(0, 2, &[1]).is_err());
        assert!(model.set_event_sequence_timestamps(3, 0, &[1]).is_err());
    }
}
