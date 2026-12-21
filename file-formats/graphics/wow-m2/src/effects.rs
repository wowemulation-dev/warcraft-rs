//! Render-ready resolution of M2 material batches, texture layers, particle
//! emitters, and ribbon emitters.
//!
//! The helpers in this module keep format semantics (blend modes, render
//! flags, texture-unit mapping, animation tracks, and legacy emitter data) in
//! the `wow-m2` crate. Rendering frontends only need to turn the resolved
//! values into pixels.

use crate::animation::AnimationManager;
use crate::chunks::animation::M2AnimationBlock;
use crate::chunks::color_animation::M2Color;
use crate::chunks::material::{M2BlendMode, M2RenderFlags};
use crate::chunks::particle_emitter::M2ParticleEmitterType;
use crate::common::M2Array;
use crate::model::{M2Model, ParticleAnimationRaw, ParticleTrackType};
use crate::skin::SkinBatch;

/// How an M2 texture layer maps texture coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureMapping {
    /// Primary vertex UV set.
    Uv0,
    /// Secondary vertex UV set.
    Uv1,
    /// Spherical environment-map projection.
    EnvironmentMap,
}

impl TextureMapping {
    /// Resolve a signed texture-unit mapping value.
    ///
    /// The on-disk lookup stores `i16`: `-1` is environment mapping, `0` the
    /// first UV set, and `1` the second UV set.
    pub fn from_tex_unit_value(value: u16) -> Self {
        match value as i16 {
            -1 => Self::EnvironmentMap,
            1 => Self::Uv1,
            _ => Self::Uv0,
        }
    }
}

/// Pixel blend state shared by M2 and WMO rendering paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendOp {
    /// Opaque.
    Opaque,
    /// Alpha-key cutout.
    AlphaKey,
    /// Standard alpha blending.
    Alpha,
    /// Additive.
    Add,
    /// Modulate.
    Mod,
    /// Modulate 2x.
    Mod2x,
    /// Modulate add.
    ModAdd,
    /// Inverse source-alpha add.
    InvSrcAlphaAdd,
    /// Inverse source-alpha opaque.
    InvSrcAlphaOpaque,
    /// Source-alpha opaque.
    SrcAlphaOpaque,
    /// Add without alpha weighting.
    NoAlphaAdd,
    /// Constant-alpha blend.
    ConstantAlpha,
    /// Screen blend.
    Screen,
    /// Blend add.
    BlendAdd,
}

impl BlendOp {
    /// Convert an M2 material blend mode.
    pub fn from_m2(mode: M2BlendMode) -> Option<Self> {
        match mode.bits() {
            0 => Some(Self::Opaque),
            1 => Some(Self::AlphaKey),
            2 => Some(Self::Alpha),
            3 => Some(Self::NoAlphaAdd),
            4 => Some(Self::Add),
            5 => Some(Self::Mod),
            6 => Some(Self::Mod2x),
            7 => Some(Self::BlendAdd),
            _ => None,
        }
    }

    /// Convert a direct client `EGxBlend` index (used by WMO materials).
    pub fn from_egx_index(value: u32) -> Option<Self> {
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

    /// Whether this blend mode requires the transparent pass.
    pub fn is_transparent(self) -> bool {
        !matches!(self, Self::Opaque | Self::AlphaKey)
    }

    /// M2 lighting is disabled for multiplicative blend modes even when the
    /// unlit material flag is not set.
    pub fn disables_lighting(self) -> bool {
        matches!(self, Self::Mod | Self::Mod2x | Self::ModAdd)
    }

    /// Blend one destination RGB pixel with a source RGB pixel using the
    /// EGxBlend rules. Alpha values are normalized to 0..1; RGB is 0..255.
    pub fn blend_rgb(
        self,
        old: [f32; 3],
        src: [f32; 3],
        texture_alpha: f32,
        element_alpha: f32,
    ) -> [f32; 3] {
        let src_alpha = (texture_alpha * element_alpha).clamp(0.0, 1.0);
        let out = match self {
            Self::Alpha => [
                old[0] * (1.0 - src_alpha) + src[0] * src_alpha,
                old[1] * (1.0 - src_alpha) + src[1] * src_alpha,
                old[2] * (1.0 - src_alpha) + src[2] * src_alpha,
            ],
            Self::Add => [
                old[0] + src[0] * src_alpha,
                old[1] + src[1] * src_alpha,
                old[2] + src[2] * src_alpha,
            ],
            Self::Mod => [
                old[0] * src[0] / 255.0,
                old[1] * src[1] / 255.0,
                old[2] * src[2] / 255.0,
            ],
            Self::Mod2x => [
                old[0] * src[0] / 255.0 * 2.0,
                old[1] * src[1] / 255.0 * 2.0,
                old[2] * src[2] / 255.0 * 2.0,
            ],
            Self::ModAdd => [
                old[0] + old[0] * src[0] / 255.0,
                old[1] + old[1] * src[1] / 255.0,
                old[2] + old[2] * src[2] / 255.0,
            ],
            Self::InvSrcAlphaAdd => [
                old[0] + src[0] * (1.0 - src_alpha),
                old[1] + src[1] * (1.0 - src_alpha),
                old[2] + src[2] * (1.0 - src_alpha),
            ],
            Self::InvSrcAlphaOpaque => [
                src[0] * (1.0 - src_alpha),
                src[1] * (1.0 - src_alpha),
                src[2] * (1.0 - src_alpha),
            ],
            Self::SrcAlphaOpaque => [src[0] * src_alpha, src[1] * src_alpha, src[2] * src_alpha],
            Self::NoAlphaAdd => [old[0] + src[0], old[1] + src[1], old[2] + src[2]],
            Self::ConstantAlpha => [
                old[0] * (1.0 - element_alpha) + src[0] * element_alpha,
                old[1] * (1.0 - element_alpha) + src[1] * element_alpha,
                old[2] * (1.0 - element_alpha) + src[2] * element_alpha,
            ],
            Self::Screen => [
                old[0] + src[0] * (1.0 - old[0] / 255.0),
                old[1] + src[1] * (1.0 - old[1] / 255.0),
                old[2] + src[2] * (1.0 - old[2] / 255.0),
            ],
            Self::BlendAdd => [
                src[0] + old[0] * (1.0 - src_alpha),
                src[1] + old[1] * (1.0 - src_alpha),
                src[2] + old[2] * (1.0 - src_alpha),
            ],
            Self::Opaque | Self::AlphaKey => src,
        };
        [
            out[0].clamp(0.0, 255.0),
            out[1].clamp(0.0, 255.0),
            out[2].clamp(0.0, 255.0),
        ]
    }
}

/// Resolved texture-coordinate transform for one batch layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvTransform {
    /// UV scale for U and V.
    pub scale: [f32; 2],
    /// Cosine and sine of the UV rotation.
    pub rotation: [f32; 2],
    /// UV translation for U and V.
    pub translation: [f32; 2],
}

impl Default for UvTransform {
    fn default() -> Self {
        Self::identity()
    }
}

impl UvTransform {
    /// Identity transform.
    pub fn identity() -> Self {
        Self {
            scale: [1.0, 1.0],
            rotation: [1.0, 0.0],
            translation: [0.0, 0.0],
        }
    }

    /// Apply the transform to a UV coordinate.
    pub fn apply(&self, uv: [f32; 2]) -> [f32; 2] {
        let u = uv[0] * self.scale[0];
        let v = uv[1] * self.scale[1];
        let ru = u * self.rotation[0] - v * self.rotation[1];
        let rv = u * self.rotation[1] + v * self.rotation[0];
        [ru + self.translation[0], rv + self.translation[1]]
    }
}

/// Texture combiner operation for an additional M2 texture layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombinerOp {
    /// Modulate RGB, pass alpha through.
    Opaque,
    /// Modulate RGB and alpha.
    Mod,
    /// Mix previous and texture by previous alpha.
    Decal,
    /// Add RGB and alpha.
    Add,
    /// Modulate RGB and alpha by 2x.
    Mod2x,
    /// Fade between texture and previous by previous alpha.
    Fade,
    /// Modulate RGB by 2x, pass alpha through.
    Mod2xNA,
    /// Add RGB, pass alpha through.
    AddNA,
}

impl CombinerOp {
    /// Resolve the combiner operation for `layer_index` (1-based additional
    /// layers) from an M2 batch shader ID.
    pub fn from_shader(shader_id: u16, layer_index: usize) -> Self {
        if layer_index == 0 {
            return Self::Opaque;
        }
        let code = if shader_id & 0x8000 != 0 {
            shader_id & 0x7
        } else {
            (shader_id >> (4 * (layer_index - 1).min(3))) & 0x7
        };
        match code {
            1 => Self::Mod,
            2 => Self::Decal,
            3 => Self::Add,
            4 => Self::Mod2x,
            5 => Self::Fade,
            6 => Self::Mod2xNA,
            7 => Self::AddNA,
            _ => Self::Opaque,
        }
    }
}

/// Resolved texture layer for one M2 batch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedBatchLayer {
    /// Index into [`M2Model::textures`].
    pub texture_slot: usize,
    /// Coordinate mapping used by this layer.
    pub mapping: TextureMapping,
    /// Evaluated UV transform.
    pub uv_transform: UvTransform,
}

/// Resolved render state for one M2 skin batch.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedBatch {
    /// Material blend mode.
    pub blend_mode: M2BlendMode,
    /// Material is unlit.
    pub unlit: bool,
    /// Material is two-sided (no backface culling).
    pub two_sided: bool,
    /// Animated or default RGB tint.
    pub color: [f32; 3],
    /// Combined texture-weight and color alpha.
    pub alpha: f32,
    /// Batch shader / combiner selector.
    pub shader_id: u16,
    /// Resolved texture layers.
    pub layers: Vec<ResolvedBatchLayer>,
}

impl ResolvedBatch {
    /// Minimum alpha for a batch to render, matching the client's visibility
    /// threshold (`0.0001`).
    pub const MIN_VISIBLE_ALPHA: f32 = 0.0001;

    /// Whether the batch is visible after evaluating its texture-weight and
    /// color alpha tracks.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        self.alpha >= Self::MIN_VISIBLE_ALPHA
    }
}

fn animation_first_f32(block: &M2AnimationBlock<f32>) -> Option<f32> {
    block.track.values.data.first().copied()
}

fn particle_raw(
    model: &M2Model,
    emitter_index: usize,
    track_type: ParticleTrackType,
) -> Option<&ParticleAnimationRaw> {
    model
        .raw_data
        .particle_animation_data
        .iter()
        .find(|raw| raw.emitter_index == emitter_index && raw.track_type == track_type)
}

/// Return the first non-empty per-sequence blob from a WotLK+ nested track.
fn first_nested_blob(bytes: &[u8], outer_count: u32, stride: usize) -> &[u8] {
    if outer_count == 0 {
        return bytes;
    }
    for seq in 0..outer_count as usize {
        let header = seq * 8;
        let Some(count_bytes) = bytes.get(header..header + 4) else {
            break;
        };
        let Some(offset_bytes) = bytes.get(header + 4..header + 8) else {
            break;
        };
        let count = u32::from_le_bytes(count_bytes.try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(offset_bytes.try_into().unwrap()) as usize;
        if count == 0 {
            continue;
        }
        let Some(end) = offset.checked_add(count.saturating_mul(stride)) else {
            continue;
        };
        if let Some(blob) = bytes.get(offset..end) {
            return blob;
        }
    }
    &[]
}

fn particle_track_f32(
    model: &M2Model,
    emitter_index: usize,
    track_type: ParticleTrackType,
) -> Option<f32> {
    let raw = particle_raw(model, emitter_index, track_type)?;
    let values = first_nested_blob(&raw.values, raw.nested_values_outer_count, 4);
    let value = values
        .get(..4)
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))?;
    value.is_finite().then_some(value)
}

fn particle_ramp_array(
    model: &M2Model,
    emitter_index: usize,
    track_type: ParticleTrackType,
) -> &[u8] {
    particle_raw(model, emitter_index, track_type).map_or(&[], |raw| raw.values.as_slice())
}

fn decode_u16_ramp(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect()
}

fn decode_color_ramp(bytes: &[u8]) -> Vec<[f32; 3]> {
    bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|chunk| {
            [
                f32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                f32::from_le_bytes(chunk[8..12].try_into().unwrap()),
            ]
        })
        .collect()
}

fn decode_scale_ramp(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| {
            let x = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
            let y = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
            (x + y) * 0.5
        })
        .collect()
}

fn ramp_position(timestamps: &[u16], index: usize) -> f32 {
    timestamps
        .get(index)
        .map_or(0.0, |&t| f32::from(t) / 32767.0)
}

fn sample_ramp_scalar(timestamps: &[u16], keys: &[f32], life_t: f32) -> Option<f32> {
    if keys.is_empty() {
        return None;
    }
    if keys.len() == 1 || timestamps.len() < 2 {
        let end = timestamps
            .last()
            .map_or(1.0, |&t| (f32::from(t) / 32767.0).max(1e-6));
        let start = timestamps.first().map_or(0.0, |&t| f32::from(t) / 32767.0);
        let t = if timestamps.len() == 1 && end > start {
            ((life_t - start) / (end - start)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        return Some(keys[0] + (keys[keys.len() - 1] - keys[0]) * t);
    }
    for i in 0..keys.len().saturating_sub(1) {
        let t0 = ramp_position(timestamps, i);
        let t1 = ramp_position(timestamps, i + 1);
        if life_t <= t1 || i + 2 == keys.len() {
            let span = t1 - t0;
            let local = if span.abs() < 1e-6 {
                0.0
            } else {
                ((life_t - t0) / span).clamp(0.0, 1.0)
            };
            return Some(keys[i] + (keys[i + 1] - keys[i]) * local);
        }
    }
    Some(keys[keys.len() - 1])
}

fn sample_ramp_color(timestamps: &[u16], keys: &[[f32; 3]], life_t: f32) -> Option<[f32; 3]> {
    if keys.is_empty() {
        return None;
    }
    if keys.len() == 1 || timestamps.len() < 2 {
        return Some(keys[0]);
    }
    for i in 0..keys.len().saturating_sub(1) {
        let t0 = ramp_position(timestamps, i);
        let t1 = ramp_position(timestamps, i + 1);
        if life_t <= t1 || i + 2 == keys.len() {
            let span = t1 - t0;
            let local = if span.abs() < 1e-6 {
                0.0
            } else {
                ((life_t - t0) / span).clamp(0.0, 1.0)
            };
            return Some([
                keys[i][0] + (keys[i + 1][0] - keys[i][0]) * local,
                keys[i][1] + (keys[i + 1][1] - keys[i][1]) * local,
                keys[i][2] + (keys[i + 1][2] - keys[i][2]) * local,
            ]);
        }
    }
    Some(keys[keys.len() - 1])
}

/// Evaluate an M2 texture-transform lookup entry at the manager's current time.
pub fn lookup_uv_transform(
    model: &M2Model,
    animation: Option<&AnimationManager>,
    combo_index: usize,
) -> UvTransform {
    model
        .raw_data
        .texture_animation_lookup
        .get(combo_index)
        .copied()
        .filter(|&index| index != u16::MAX)
        .and_then(|index| {
            let manager = animation?;
            let index = index as usize;
            if index >= manager.texture_animation_count() {
                return None;
            }
            let translation = manager.get_texture_translation(index);
            let scaling = manager.get_texture_scaling(index);
            let rotation = manager.get_texture_rotation(index);
            let angle = 2.0 * rotation.z.atan2(rotation.w);
            Some(UvTransform {
                scale: [scaling.x, scaling.y],
                rotation: [angle.cos(), angle.sin()],
                translation: [translation.x, translation.y],
            })
        })
        .unwrap_or_else(UvTransform::identity)
}

/// Resolve material state, animation weights, and texture layers for a skin
/// batch.
pub fn resolve_batch(
    model: &M2Model,
    batch: &SkinBatch,
    animation: Option<&AnimationManager>,
) -> ResolvedBatch {
    let material = model.materials.get(batch.material_index as usize);
    let blend_mode =
        M2BlendMode::from_bits_retain(material.map_or(0, |material| material.blend_mode.bits()));
    let unlit = material.is_some_and(|material| material.flags.contains(M2RenderFlags::UNLIT));
    let two_sided = material
        .is_some_and(|material| material.flags.contains(M2RenderFlags::NO_BACKFACE_CULLING));
    let texture_weight = model
        .raw_data
        .transparency_lookup_table
        .get(batch.texture_weight_combo_index as usize)
        .copied()
        .filter(|&index| index != u16::MAX)
        .map(|index| {
            if let Some(manager) = animation {
                manager.get_transparency_alpha(index as usize)
            } else {
                model
                    .transparency_animations
                    .get(index as usize)
                    .and_then(|anim| anim.alpha.track.values.data.first())
                    .map_or(1.0, |&value| f32::from(value) / 32767.0)
            }
        })
        .unwrap_or(1.0);
    let (color, color_alpha) = if batch.color_index != u16::MAX
        && let Some(manager) = animation
    {
        let color = manager.get_color(batch.color_index as usize);
        (
            [color.r, color.g, color.b],
            manager.get_color_alpha(batch.color_index as usize),
        )
    } else {
        ([1.0, 1.0, 1.0], 1.0)
    };
    let layer_count = (batch.texture_count as usize).max(1);
    let lookup = &model.raw_data.texture_lookup_table;
    let mut layers = Vec::with_capacity(layer_count);
    for layer_index in 0..layer_count {
        let combo_index = batch.texture_combo_index as usize + layer_index;
        let texture_slot = lookup
            .get(combo_index)
            .copied()
            .unwrap_or(combo_index as u16) as usize;
        let mapping = model
            .raw_data
            .texture_units
            .get(batch.texture_coord_combo_index as usize + layer_index)
            .copied()
            .map_or(TextureMapping::Uv0, TextureMapping::from_tex_unit_value);
        layers.push(ResolvedBatchLayer {
            texture_slot,
            mapping,
            uv_transform: lookup_uv_transform(
                model,
                animation,
                batch.texture_transform_combo_index as usize + layer_index,
            ),
        });
    }
    ResolvedBatch {
        blend_mode,
        unlit,
        two_sided,
        color,
        alpha: (texture_weight * color_alpha).clamp(0.0, 1.0),
        shader_id: batch.shader_id,
        layers,
    }
}

/// Combine sampled texture layers (RGBA in the 0..255 range) using the M2
/// batch combiners selected by `shader_id`.
///
/// Returns RGB in the 0..255 range and final alpha in the 0..1 range.
pub fn combine_samples(samples: &[[f32; 4]], shader_id: u16) -> ([f32; 3], f32) {
    let Some(first) = samples.first() else {
        return ([255.0, 255.0, 255.0], 1.0);
    };
    let mut acc = *first;
    let mut alpha = acc[3];
    for (index, sample) in samples.iter().enumerate().skip(1) {
        match CombinerOp::from_shader(shader_id, index) {
            CombinerOp::Decal => {
                let t = (alpha / 255.0).clamp(0.0, 1.0);
                for channel in 0..3 {
                    acc[channel] = acc[channel] * (1.0 - t) + sample[channel] * t;
                }
            }
            CombinerOp::Add => {
                for channel in 0..3 {
                    acc[channel] += sample[channel];
                }
                alpha = (alpha + sample[3]).min(255.0);
            }
            CombinerOp::Mod2x => {
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0 * 2.0;
                }
                alpha = (alpha * sample[3] / 255.0 * 2.0).min(255.0);
            }
            CombinerOp::Fade => {
                let t = (alpha / 255.0).clamp(0.0, 1.0);
                for channel in 0..3 {
                    acc[channel] = sample[channel] * (1.0 - t) + acc[channel] * t;
                }
            }
            CombinerOp::Mod2xNA => {
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0 * 2.0;
                }
            }
            CombinerOp::AddNA => {
                for channel in 0..3 {
                    acc[channel] += sample[channel];
                }
            }
            CombinerOp::Mod => {
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0;
                }
                alpha *= sample[3] / 255.0;
            }
            CombinerOp::Opaque => {
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0;
                }
            }
        }
    }
    (
        [
            acc[0].clamp(0.0, 255.0),
            acc[1].clamp(0.0, 255.0),
            acc[2].clamp(0.0, 255.0),
        ],
        (alpha / 255.0).clamp(0.0, 1.0),
    )
}

/// Spherical environment-map UV projection used by M2 environment-mapped
/// texture layers.
pub fn sphere_map_uv(
    normal: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    to_camera: [f32; 3],
) -> [f32; 2] {
    let dot3 = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut n = [
        dot3(normal, right),
        dot3(normal, up),
        dot3(normal, to_camera),
    ];
    let len = dot3(n, n).sqrt().max(1e-6);
    n = [n[0] / len, n[1] / len, n[2] / len];
    let axis = -n[2];
    let r = [
        -2.0 * axis * n[0],
        -2.0 * axis * n[1],
        -1.0 - 2.0 * axis * n[2],
    ];
    let temp = [r[0], r[1], r[2] + 1.0];
    let tlen = dot3(temp, temp).sqrt().max(1e-6);
    [temp[0] / tlen * 0.5 + 0.5, temp[1] / tlen * 0.5 + 0.5]
}

/// One sampled particle from a legacy/pre-WotLK style M2 particle emitter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleSample {
    /// Position in model space.
    pub position: [f32; 3],
    /// Billboard diameter in model units.
    pub size: f32,
    /// RGB tint in the 0..1 range.
    pub color: [f32; 3],
    /// Opacity in the 0..1 range.
    pub alpha: f32,
    /// Index into [`M2Model::textures`].
    pub texture_slot: usize,
    /// Blend mode.
    pub blend_mode: M2BlendMode,
}

struct ParticleRng(u64);

impl ParticleRng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 1 } else { seed })
    }

    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as u32) as f32 / u32::MAX as f32
    }

    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

fn curve3(values: [f32; 3], mid_point: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let mid = mid_point.clamp(0.001, 0.999);
    if t < mid {
        values[0] + (values[1] - values[0]) * (t / mid)
    } else {
        values[1] + (values[2] - values[1]) * ((t - mid) / (1.0 - mid))
    }
}

fn curve_color(values: [[u8; 4]; 3], mid_point: f32, t: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    for channel in 0..4 {
        let v = [
            f32::from(values[0][channel]),
            f32::from(values[1][channel]),
            f32::from(values[2][channel]),
        ];
        out[channel] = curve3(v, mid_point, t).clamp(0.0, 255.0) / 255.0;
    }
    out
}

/// Deterministically sample M2 particle emitters at `time_ms`.
///
/// Particle emitters use the legacy start/mid/end color and scale curves used
/// by the supported 1.12.1-5.4.8 clients.
pub fn sample_particles(
    model: &M2Model,
    seed: u64,
    time_ms: f64,
    max_particles: usize,
) -> Vec<ParticleSample> {
    let mut particles = Vec::new();
    let time_sec = time_ms / 1000.0;
    let cap = max_particles.max(1);
    for (emitter_index, emitter) in model.particle_emitters.iter().enumerate() {
        let track_scalar =
            |track_type: ParticleTrackType| particle_track_f32(model, emitter_index, track_type);
        let lifespan = track_scalar(ParticleTrackType::Lifespan)
            .or_else(|| animation_first_f32(&emitter.lifespan_animation))
            .unwrap_or(emitter.lifetime)
            .max(0.05);
        let emission_rate = track_scalar(ParticleTrackType::EmissionRate)
            .or_else(|| animation_first_f32(&emitter.emission_rate_animation))
            .unwrap_or(emitter.emission_rate)
            .max(0.0);
        if emission_rate <= 0.0 {
            continue;
        }
        let texture_slot = emitter.texture_index as usize;
        if texture_slot >= model.textures.len() {
            continue;
        }
        let speed = track_scalar(ParticleTrackType::EmissionSpeed)
            .or_else(|| animation_first_f32(&emitter.emission_speed_animation))
            .unwrap_or(emitter.emission_velocity);
        let speed_variation = track_scalar(ParticleTrackType::SpeedVariation)
            .or_else(|| animation_first_f32(&emitter.speed_variation_animation))
            .unwrap_or(emitter.speed_variation);
        let vertical_range = track_scalar(ParticleTrackType::VerticalRange)
            .or_else(|| animation_first_f32(&emitter.vertical_range_animation))
            .unwrap_or(emitter.vertical_range);
        let gravity = track_scalar(ParticleTrackType::Gravity)
            .or_else(|| animation_first_f32(&emitter.gravity_animation))
            .unwrap_or(emitter.gravity);
        let area_length = track_scalar(ParticleTrackType::EmissionArea)
            .or_else(|| animation_first_f32(&emitter.emission_area_animation))
            .unwrap_or(emitter.emission_area_length);
        let area_width = track_scalar(ParticleTrackType::ZScale)
            .or_else(|| animation_first_f32(&emitter.z_scale_animation))
            .unwrap_or(emitter.emission_area_width)
            .max(0.0);
        let legacy_scales = if emitter.scale_values.iter().all(|&v| v <= 0.0) {
            [1.0, 1.0, 1.0]
        } else {
            emitter.scale_values
        };
        let legacy_colors = if emitter
            .color_values
            .iter()
            .all(|c| c.iter().all(|&v| v == 0))
        {
            [[255, 255, 255, 255]; 3]
        } else {
            emitter.color_values
        };
        let color_ramp_timestamps = decode_u16_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::ColorRampTimestamps,
        ));
        let color_ramp_keys = decode_color_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::ColorRampKeys,
        ));
        let alpha_ramp_timestamps = decode_u16_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::AlphaRampTimestamps,
        ));
        let alpha_ramp_keys = decode_u16_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::AlphaRampKeys,
        ));
        let scale_ramp_timestamps = decode_u16_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::ScaleRampTimestamps,
        ));
        let scale_ramp_keys = decode_scale_ramp(particle_ramp_array(
            model,
            emitter_index,
            ParticleTrackType::ScaleRampKeys,
        ));
        let blend_mode = M2BlendMode::from_bits_retain(u16::from(emitter.blending_type));
        let alive = emission_rate * lifespan;
        let count = (alive.round() as usize).clamp(1, cap);
        let emitter_seed = seed ^ ((emitter_index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut rng = ParticleRng::new(emitter_seed);
        for _ in 0..count {
            let phase = rng.unit();
            let age = (time_sec + f64::from(phase) * f64::from(lifespan)) % f64::from(lifespan);
            let age = age as f32;
            let life_t = (age / lifespan).clamp(0.0, 1.0);
            let r0 = rng.unit();
            let r1 = rng.unit();
            let r2 = rng.unit();
            let r3 = rng.unit();
            let (spawn_offset, direction) = match emitter.emitter_type {
                M2ParticleEmitterType::Plane => {
                    let plane_width = if area_width > 0.0 {
                        area_width
                    } else {
                        area_length
                    };
                    let x = (r0 - 0.5) * area_length;
                    let y = (r1 - 0.5) * plane_width;
                    let azimuth = r2 * std::f32::consts::TAU;
                    let elevation = r3 * vertical_range;
                    let dir = [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ];
                    ([x, y, 0.0], dir)
                }
                M2ParticleEmitterType::Sphere => {
                    let elevation = r0 * vertical_range.max(0.001);
                    let azimuth = r1 * std::f32::consts::TAU;
                    let dir = [
                        elevation.cos() * azimuth.cos(),
                        elevation.cos() * azimuth.sin(),
                        elevation.sin(),
                    ];
                    let max_radius = area_width.max(area_length);
                    let radius = if max_radius > 0.0 {
                        area_length + r2 * (max_radius - area_length)
                    } else {
                        0.0
                    };
                    ([dir[0] * radius, dir[1] * radius, dir[2] * radius], dir)
                }
                _ => {
                    let azimuth = r0 * std::f32::consts::TAU;
                    let elevation = r1 * vertical_range;
                    let dir = [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ];
                    ([0.0, 0.0, 0.0], dir)
                }
            };
            let speed_scale = 1.0 + speed_variation * rng.signed();
            let velocity = [
                direction[0] * speed * speed_scale,
                direction[1] * speed * speed_scale,
                direction[2] * speed * speed_scale,
            ];
            let position = [
                emitter.position.x + spawn_offset[0] + velocity[0] * age,
                emitter.position.y + spawn_offset[1] + velocity[1] * age,
                emitter.position.z + spawn_offset[2] + velocity[2] * age
                    - 0.5 * gravity * age * age,
            ];
            let size = if !scale_ramp_keys.is_empty() {
                sample_ramp_scalar(&scale_ramp_timestamps, &scale_ramp_keys, life_t).unwrap_or(0.0)
            } else {
                curve3(legacy_scales, emitter.mid_point, life_t)
            }
            .max(0.0);
            let (color_rgb, alpha) = if !color_ramp_keys.is_empty() {
                let rgb = sample_ramp_color(&color_ramp_timestamps, &color_ramp_keys, life_t)
                    .unwrap_or([255.0, 255.0, 255.0]);
                let rgb = [
                    (rgb[0] / 255.0).clamp(0.0, 1.0),
                    (rgb[1] / 255.0).clamp(0.0, 1.0),
                    (rgb[2] / 255.0).clamp(0.0, 1.0),
                ];
                let alpha = if alpha_ramp_keys.is_empty() {
                    1.0
                } else {
                    let keys: Vec<f32> = alpha_ramp_keys
                        .iter()
                        .map(|&v| f32::from(v) / 32767.0)
                        .collect();
                    sample_ramp_scalar(&alpha_ramp_timestamps, &keys, life_t).unwrap_or(1.0)
                };
                (rgb, alpha.clamp(0.0, 1.0))
            } else {
                let color = curve_color(legacy_colors, emitter.mid_point, life_t);
                ([color[0], color[1], color[2]], color[3])
            };
            if alpha <= 0.001 || size <= 0.001 {
                continue;
            }
            particles.push(ParticleSample {
                position,
                size,
                color: color_rgb,
                alpha,
                texture_slot,
                blend_mode,
            });
        }
    }
    particles
}

fn read_u16_array(data: &[u8], array: &M2Array<u16>) -> Vec<u16> {
    let start = array.offset as usize;
    let length = array.count as usize * 2;
    let Some(slice) = data.get(start..start.saturating_add(length)) else {
        return Vec::new();
    };
    slice
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect()
}

fn bone_world_position(model: &M2Model, manager: &AnimationManager, bone_index: usize) -> [f32; 3] {
    let mut position = [0.0, 0.0, 0.0];
    let mut index = bone_index as i32;
    let mut guard = 0;
    while index >= 0 && (index as usize) < model.bones.len() && guard < 32 {
        let bone = &model.bones[index as usize];
        let translation = manager.get_bone_translation(index as usize);
        position[0] += bone.pivot.x + translation.x;
        position[1] += bone.pivot.y + translation.y;
        position[2] += bone.pivot.z + translation.z;
        index = i32::from(bone.parent_bone);
        guard += 1;
    }
    position
}

/// One sampled segment of an M2 ribbon emitter trail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonSample {
    /// Trail start point in model space.
    pub start: [f32; 3],
    /// Trail end point in model space.
    pub end: [f32; 3],
    /// Half width in model units.
    pub half_width: f32,
    /// UV at the start edge.
    pub uv_start: [f32; 2],
    /// UV at the end edge.
    pub uv_end: [f32; 2],
    /// RGB tint.
    pub color: [f32; 3],
    /// Opacity in the 0..1 range.
    pub alpha: f32,
    /// Index into [`M2Model::textures`].
    pub texture_slot: usize,
    /// Blend mode.
    pub blend_mode: M2BlendMode,
}

/// Deterministically sample ribbon emitter trails at `time_ms`.
pub fn sample_ribbons(
    model: &M2Model,
    data: &[u8],
    base_animation: Option<&AnimationManager>,
    animation: Option<&AnimationManager>,
    time_ms: f64,
) -> Vec<RibbonSample> {
    let mut segments = Vec::new();
    for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
        let texture_indices = read_u16_array(data, &ribbon.texture_indices);
        let material_indices = read_u16_array(data, &ribbon.material_indices);
        let texture_slot = texture_indices.first().copied().unwrap_or(0) as usize;
        if texture_slot >= model.textures.len() {
            continue;
        }
        let material_index = material_indices.first().copied().unwrap_or(0) as usize;
        let blend_mode = M2BlendMode::from_bits_retain(
            model
                .materials
                .get(material_index)
                .map_or(4, |material| material.blend_mode.bits()),
        );
        let (color, alpha, height_above, height_below) =
            if let (Some(_base), Some(anim)) = (base_animation, animation) {
                let c = anim.get_ribbon_color(index);
                let a = anim.get_ribbon_alpha(index) * anim.get_ribbon_visibility(index);
                let above = anim.get_ribbon_height_above(index);
                let below = anim.get_ribbon_height_below(index);
                ([c.r, c.g, c.b], a, above, below)
            } else {
                let c = ribbon
                    .color_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(M2Color {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                    });
                let a = ribbon
                    .alpha_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(1.0);
                let above = ribbon
                    .height_above_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(0.0);
                let below = ribbon
                    .height_below_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(0.0);
                ([c.r, c.g, c.b], a, above, below)
            };
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha <= 0.001 {
            continue;
        }
        let width = (height_above + height_below).max(0.01);
        let count =
            ((ribbon.edges_per_second * ribbon.edge_lifetime).round() as usize).clamp(2, 64);
        let mut points = Vec::with_capacity(count + 1);
        for sample in 0..=count {
            let fraction = sample as f32 / count as f32;
            let age = fraction * ribbon.edge_lifetime;
            let sample_time_ms = (time_ms - f64::from(age) * 1000.0).max(0.0);
            let point = if let Some(base) = base_animation {
                let mut sample_manager = base.clone();
                sample_manager.update(sample_time_ms);
                let mut position =
                    bone_world_position(model, &sample_manager, ribbon.bone_index as usize);
                position[0] += ribbon.position.x;
                position[1] += ribbon.position.y;
                position[2] += ribbon.position.z - 0.5 * ribbon.gravity * age * age;
                position
            } else {
                let radius = width.max(0.5);
                let angle = fraction * std::f32::consts::PI;
                [
                    ribbon.position.x + angle.cos() * radius,
                    ribbon.position.y + angle.sin() * radius,
                    ribbon.position.z,
                ]
            };
            points.push((point, fraction));
        }
        let slot = animation.map_or(0, |anim| anim.get_ribbon_texture_slot(index));
        let rows = ribbon.texture_rows.max(1);
        let cols = ribbon.texture_cols.max(1);
        let slot = slot % rows.saturating_mul(cols).max(1);
        let cell_col = slot % cols;
        let cell_row = slot / cols;
        let u_min = cell_col as f32 / cols as f32;
        let u_max = (cell_col + 1) as f32 / cols as f32;
        let v_min = cell_row as f32 / rows as f32;
        let v_max = (cell_row + 1) as f32 / rows as f32;
        for pair in points.windows(2) {
            let (start, f0) = pair[0];
            let (end, f1) = pair[1];
            let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
            let length_squared = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
            if length_squared.sqrt() < 1e-4 {
                continue;
            }
            segments.push(RibbonSample {
                start,
                end,
                half_width: width * 0.5,
                uv_start: [u_min, v_min + (v_max - v_min) * f0],
                uv_end: [u_max, v_min + (v_max - v_min) * f1],
                color,
                alpha,
                texture_slot,
                blend_mode,
            });
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_mapping_decodes_signed_lookup() {
        assert_eq!(TextureMapping::from_tex_unit_value(0), TextureMapping::Uv0);
        assert_eq!(TextureMapping::from_tex_unit_value(1), TextureMapping::Uv1);
        assert_eq!(
            TextureMapping::from_tex_unit_value(u16::MAX),
            TextureMapping::EnvironmentMap
        );
    }

    #[test]
    fn uv_transform_applies_scale_rotation_translation() {
        let transform = UvTransform {
            scale: [2.0, 1.0],
            rotation: [0.0, 1.0],
            translation: [0.5, 0.25],
        };
        let uv = transform.apply([0.25, 0.5]);
        assert!((uv[0] - 0.0).abs() < 1e-6);
        assert!((uv[1] - 0.75).abs() < 1e-6);
    }

    #[test]
    fn combiner_ops_follow_shader_nibbles() {
        assert_eq!(CombinerOp::from_shader(0, 1), CombinerOp::Opaque);
        assert_eq!(CombinerOp::from_shader(0x03, 1), CombinerOp::Add);
        assert_eq!(CombinerOp::from_shader(0x30, 2), CombinerOp::Add);
        assert_eq!(CombinerOp::from_shader(0x04, 1), CombinerOp::Mod2x);
    }

    #[test]
    fn nested_particle_track_selects_first_sequence_blob() {
        let mut bytes = vec![0u8; 12];
        bytes[0..4].copy_from_slice(&1u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
        bytes[8..12].copy_from_slice(&200.0f32.to_le_bytes());
        let blob = first_nested_blob(&bytes, 1, 4);
        assert_eq!(blob.len(), 4);
        assert_eq!(f32::from_le_bytes(blob.try_into().unwrap()), 200.0);
    }

    #[test]
    fn particle_ramps_interpolate_over_lifetime() {
        let timestamps = [0u16, 16384, 32767];
        let scales = [0.1f32, 0.5, 0.9];
        let at_mid = sample_ramp_scalar(&timestamps, &scales, 0.5).unwrap();
        assert!((at_mid - 0.5).abs() < 1e-4);
        let at_quarter = sample_ramp_scalar(&timestamps, &scales, 0.25).unwrap();
        assert!((at_quarter - 0.3).abs() < 1e-4);
        let colors = sample_ramp_color(
            &timestamps,
            &[[0.0, 0.0, 0.0], [100.0, 50.0, 25.0], [255.0, 255.0, 255.0]],
            0.25,
        )
        .unwrap();
        assert!((colors[0] - 50.0).abs() < 1e-2);
    }

    #[test]
    fn sphere_map_centers_forward_normal() {
        let uv = sphere_map_uv(
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        assert!((uv[0] - 0.5).abs() < 1e-6);
        assert!((uv[1] - 0.5).abs() < 1e-6);
    }
}
