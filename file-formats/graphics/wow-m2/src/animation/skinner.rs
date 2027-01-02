//! CPU vertex skinning from a sampled M2 animation pose.

use super::bone_transform::{BoneFlags, BoneTransformComputer, Mat4};
use super::manager::{AnimationManager, ResolvedBone};
use super::types::{Quat, Vec3};
use crate::chunks::vertex::M2Vertex;
use crate::common::C3Vector;

/// Vertex position and normal after skeletal skinning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinnedVertex {
    /// Skinned vertex position in model space.
    pub position: C3Vector,

    /// Skinned vertex normal in model space.
    pub normal: C3Vector,
}

/// M2 bone billboard mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillboardMode {
    /// Always faces the camera.
    Spherical,
    /// Cylindrical billboard around the X axis.
    CylindricalLockX,
    /// Cylindrical billboard around the Y axis.
    CylindricalLockY,
    /// Cylindrical billboard around the Z axis.
    CylindricalLockZ,
}

/// One billboard bone contribution for a skinned vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BillboardInfluence {
    /// Billboard mode of the influencing bone.
    pub mode: BillboardMode,
    /// Normalized vertex weight for this bone.
    pub weight: f32,
    /// Bone anchor position in model space.
    pub anchor: C3Vector,
    /// Offset from the anchor in model space before billboard rotation.
    pub offset: C3Vector,
    /// Local normal before billboard rotation.
    pub normal: C3Vector,
}

/// Detailed skinning result that keeps billboard influences separate so the
/// caller can orient them for a camera.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinnedBillboardVertex {
    /// Weighted sum of non-billboard bone contributions in model space.
    pub base_position: C3Vector,
    /// Weighted sum of non-billboard normals in model space.
    pub base_normal: C3Vector,
    /// Billboard bone contributions that need camera-facing orientation.
    pub billboards: Vec<BillboardInfluence>,
}

impl SkinnedBillboardVertex {
    /// Total weight represented by billboard influences.
    #[must_use]
    pub fn billboard_weight(&self) -> f32 {
        self.billboards
            .iter()
            .map(|influence| influence.weight)
            .sum()
    }
}

/// Eager bone post-update flags from the pinned client `0x14196fcd0` pass.
pub const BONE_POST_UPDATE_FLAGS: u32 = 0x0218_0000;

/// Whether the pinned `0x14196fcd0` post-pass calls `0x14196cb80` for a bone
/// not yet marked in the per-frame updated bitmap.
///
/// The bitmap at `model+0x698` marks bones already evaluated this frame
/// (`0x14196cb80` sets the bit; lazy update `0x14196c570` skips marked bones).
/// The pass only adds updates for bone 0 and for bones whose file or runtime
/// node flags intersect [`BONE_POST_UPDATE_FLAGS`] when their bit is clear.
/// It never skips or resets animation.
#[must_use]
pub fn bone_post_pass_updates(
    flags: u32,
    node_flags: u32,
    index: usize,
    updated_mask: u64,
) -> bool {
    let bit_set = index < 64 && (updated_mask & (1u64 << index)) != 0;
    !bit_set && (index == 0 || ((flags | node_flags) & BONE_POST_UPDATE_FLAGS) != 0)
}

/// Resolved bone indices the `0x14196fcd0` post-pass would update.
#[must_use]
pub fn bone_post_pass_updated_bones(
    bones: &[ResolvedBone],
    node_flags: &[u32],
    updated_mask: u64,
) -> Vec<usize> {
    bones
        .iter()
        .enumerate()
        .filter_map(|(index, bone)| {
            let runtime_flags = node_flags.get(index).copied().unwrap_or(0);
            bone_post_pass_updates(bone.flags, runtime_flags, index, updated_mask).then_some(index)
        })
        .collect()
}

/// Client-weighted additive translation delta: `value * weight`.
///
/// Matches the translation track weighting at `0x14196d9a6` in the pinned
/// `1.60.1/71619` bone update (`0x14196cb80`): the three translation components
/// are multiplied by the effective bone weight before being added to the rest
/// pivot/accumulator.
#[must_use]
pub fn weighted_additive_translation(value: Vec3, weight: f32) -> Vec3 {
    let weight = weight.clamp(0.0, 1.0);
    Vec3 {
        x: value.x * weight,
        y: value.y * weight,
        z: value.z * weight,
    }
}

/// Client-weighted additive rotation delta: `slerp(identity, value, weight)`.
///
/// Matches `0x14196d65b`: when the effective weight is below `1.0`, the
/// sampled quaternion is slerped from the constant identity quaternion
/// `(0, 0, 0, 1)` at `0x1443e4d90` via helper `0x143a3e310`.
#[must_use]
pub fn weighted_additive_rotation(value: Quat, weight: f32) -> Quat {
    let weight = weight.clamp(0.0, 1.0);
    Quat::IDENTITY.slerp(&value, weight)
}

/// Client-weighted additive scale delta: `1 + (value - 1) * weight`.
///
/// Matches `0x14196d7cf`: each scale component is interpolated around the
/// identity scale `1.0` using the effective weight, then the resulting length
/// is clamped away from zero (`0x14196d848`).
#[must_use]
pub fn weighted_additive_scale(value: Vec3, weight: f32) -> Vec3 {
    let weight = weight.clamp(0.0, 1.0);
    Vec3 {
        x: 1.0 + (value.x - 1.0) * weight,
        y: 1.0 + (value.y - 1.0) * weight,
        z: 1.0 + (value.z - 1.0) * weight,
    }
}

/// One animation layer used with [`AnimationSkinner::from_animation_layers`].
#[derive(Debug, Clone, Copy)]
pub struct AnimationLayer<'a> {
    /// Animation manager sampled for this layer.
    pub manager: &'a AnimationManager,
    /// Layer weight (`0..=1` effective after clamping).
    pub weight: f32,
    /// Additive track deltas instead of interpolation toward the layer pose.
    pub additive: bool,
    /// Optional local per-bone mask weights before parent inheritance.
    pub mask_weights: Option<&'a [f32]>,
    /// Optional per-bone override flags that reset parent mask inheritance.
    pub mask_overrides: Option<&'a [bool]>,
}

/// Resolve per-bone layer mask weights through the bone hierarchy.
///
/// Mirrors the client effective-weight formula in the bone update loop:
/// `effective = parent_effective * local_weight`, except root bones and
/// override bones (node flag `0x2000` / bone flag `0x800000`) that start from
/// the local weight. Values are clamped to `0..=1`; missing entries default
/// to `1.0`.
#[must_use]
pub fn resolve_bone_mask_weights(
    bones: &[ResolvedBone],
    base_weights: &[f32],
    overrides: Option<&[bool]>,
) -> Vec<f32> {
    fn local_weight(index: usize, base_weights: &[f32]) -> f32 {
        base_weights
            .get(index)
            .copied()
            .filter(|weight| weight.is_finite())
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    }
    fn is_override(index: usize, bones: &[ResolvedBone], overrides: Option<&[bool]>) -> bool {
        overrides
            .and_then(|flags| flags.get(index))
            .copied()
            .unwrap_or(false)
            || (bones[index].flags & 0x80_0000) != 0
    }
    fn resolve(
        index: usize,
        bones: &[ResolvedBone],
        base_weights: &[f32],
        overrides: Option<&[bool]>,
        memo: &mut [Option<f32>],
        visiting: &mut [bool],
    ) -> f32 {
        if let Some(value) = memo[index] {
            return value;
        }
        let local = local_weight(index, base_weights);
        let parent = bones[index].parent_bone;
        let value = if is_override(index, bones, overrides)
            || parent < 0
            || parent as usize >= bones.len()
            || parent as usize == index
            || visiting[parent as usize]
        {
            local
        } else {
            visiting[index] = true;
            let parent_value = resolve(
                parent as usize,
                bones,
                base_weights,
                overrides,
                memo,
                visiting,
            );
            visiting[index] = false;
            parent_value * local
        };
        let value = value.clamp(0.0, 1.0);
        memo[index] = Some(value);
        value
    }

    let mut memo = vec![None; bones.len()];
    let mut visiting = vec![false; bones.len()];
    (0..bones.len())
        .map(|index| {
            resolve(
                index,
                bones,
                base_weights,
                overrides,
                &mut memo,
                &mut visiting,
            )
        })
        .collect()
}

fn quat_mul(left: Quat, right: Quat) -> Quat {
    Quat {
        x: left.w * right.x + left.x * right.w + left.y * right.z - left.z * right.y,
        y: left.w * right.y - left.x * right.z + left.y * right.w + left.z * right.x,
        z: left.w * right.z + left.x * right.y - left.y * right.x + left.z * right.w,
        w: left.w * right.w - left.x * right.x - left.y * right.y - left.z * right.z,
    }
}

/// Apply the pinned client `0x141965010` SetBoneFlags operation.
///
/// `bone_id == -1` selects bone index 0; other ids resolve through the
/// model bone-id table, and an absent or out-of-range id is a no-op. The
/// runtime node flags at `node+0x58` become
/// `(old_flags & !mask) | (value & mask)`.
pub fn apply_set_bone_flags(
    bone_ids: &[i32],
    node_flags: &mut [u32],
    bone_id: i32,
    value: u32,
    mask: u32,
) -> Option<usize> {
    let index = if bone_id == -1 {
        0
    } else {
        bone_ids.iter().position(|id| *id == bone_id)?
    };
    if index >= node_flags.len() {
        return None;
    }
    node_flags[index] = (node_flags[index] & !mask) | (value & mask);
    Some(index)
}

fn merge_node_flags(bones: &mut [ResolvedBone], node_flags: &[u32]) {
    for (index, bone) in bones.iter_mut().enumerate() {
        bone.flags |= node_flags.get(index).copied().unwrap_or(0);
    }
}

/// Stateful per-bone pose cache matching client lazy bone updates across
/// animation sequence changes.
///
/// A bone with a keyed track in the current animation state, bone zero, or a
/// bone whose merged flags intersect [`BONE_POST_UPDATE_FLAGS`] updates from
/// the manager. Other bones retain their previous translation/rotation/scale.
#[derive(Debug, Clone, Default)]
pub struct BonePoseRetention {
    translations: Vec<Vec3>,
    rotations: Vec<Quat>,
    scales: Vec<Vec3>,
    updated: Vec<bool>,
}

impl BonePoseRetention {
    /// Create an empty pose cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of cached bones.
    #[must_use]
    pub fn bone_count(&self) -> usize {
        self.translations.len()
    }

    /// Clear all cached poses.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Bone indices retained from the previous posed frame on the last step.
    #[must_use]
    pub fn retained_bones(&self) -> Vec<usize> {
        self.updated
            .iter()
            .enumerate()
            .filter_map(|(index, updated)| (!*updated).then_some(index))
            .collect()
    }

    /// Bone indices updated from the current animation state on the last step.
    #[must_use]
    pub fn updated_bones(&self) -> Vec<usize> {
        self.updated
            .iter()
            .enumerate()
            .filter_map(|(index, updated)| updated.then_some(index))
            .collect()
    }
}

/// Skeletal skinning pose sampled from an [`AnimationManager`].
#[derive(Debug, Clone)]
pub struct AnimationSkinner {
    bone_transforms: Vec<Mat4>,
    pre_billboard_transforms: Vec<Mat4>,
    post_billboard_transforms: Vec<Mat4>,
    billboard_modes: Vec<Option<BillboardMode>>,
}

impl AnimationSkinner {
    /// Build a model-space skinning pose from the manager's current state.
    ///
    /// Bone transforms use the M2 hierarchy with pivot points. Billboard
    /// rotation is not applied because it depends on the camera; billboard
    /// flags are treated as regular bone transforms so the hierarchy remains
    /// a valid model-space pose.
    #[must_use]
    pub fn from_animation(manager: &AnimationManager) -> Self {
        Self::from_animation_with_node_flags(manager, &[])
    }

    /// Build a model-space skinning pose with per-bone runtime node flags ORed
    /// into the file bone flags, matching the client `bone_flags | node_flags`
    /// merge in `0x14196ccbc`.
    #[must_use]
    pub fn from_animation_with_node_flags(manager: &AnimationManager, node_flags: &[u32]) -> Self {
        let source = manager.bones();
        let mut bones = source.to_vec();
        merge_node_flags(&mut bones, node_flags);
        let translations: Vec<Vec3> = (0..source.len())
            .map(|index| manager.get_bone_translation(index))
            .collect();
        let rotations: Vec<Quat> = (0..source.len())
            .map(|index| manager.get_bone_rotation(index))
            .collect();
        let scales: Vec<Vec3> = (0..source.len())
            .map(|index| manager.get_bone_scale(index))
            .collect();
        Self::from_bone_values(&bones, &translations, &rotations, &scales)
    }

    /// Build a model-space skinning pose while updating a persistent lazy
    /// bone pose cache, matching client retention across sequence changes.
    #[must_use]
    pub fn from_animation_with_retention(
        manager: &AnimationManager,
        node_flags: &[u32],
        cache: &mut BonePoseRetention,
    ) -> Self {
        let source_bones = manager.bones();
        let bone_count = source_bones.len();
        if cache.translations.len() != bone_count {
            cache.translations = vec![Vec3::ZERO; bone_count];
            cache.rotations = vec![Quat::IDENTITY; bone_count];
            cache.scales = vec![Vec3::ONE; bone_count];
            cache.updated = vec![false; bone_count];
        }
        let mut bones = source_bones.to_vec();
        merge_node_flags(&mut bones, node_flags);
        for (index, bone) in bones.iter().enumerate() {
            let runtime_flags = node_flags.get(index).copied().unwrap_or(0);
            let (translation_active, rotation_active, scale_active) =
                manager.bone_active_tracks(index);
            let any_active = translation_active || rotation_active || scale_active;
            let forced = index == 0 || ((bone.flags | runtime_flags) & BONE_POST_UPDATE_FLAGS) != 0;
            if any_active || forced {
                cache.translations[index] = if translation_active || forced {
                    manager.get_bone_translation(index)
                } else {
                    Vec3::ZERO
                };
                cache.rotations[index] = if rotation_active || forced {
                    manager.get_bone_rotation(index)
                } else {
                    Quat::IDENTITY
                };
                cache.scales[index] = if scale_active || forced {
                    manager.get_bone_scale(index)
                } else {
                    Vec3::ONE
                };
                cache.updated[index] = true;
            } else {
                cache.updated[index] = false;
            }
        }
        Self::from_bone_values(&bones, &cache.translations, &cache.rotations, &cache.scales)
    }

    /// Build a model-space skinning pose by blending two animation poses per
    /// bone before computing hierarchy transforms.
    ///
    /// Translations and scales interpolate linearly; rotations use quaternion
    /// slerp. This blends bone tracks before skinning instead of interpolating
    /// final skinned vertex positions, matching client-style per-track blend
    /// behavior. `weight` is clamped to `0..=1`; endpoints match
    /// [`AnimationSkinner::from_animation`] for `from` and `to` respectively.
    #[must_use]
    pub fn from_animation_blend(
        from: &AnimationManager,
        to: &AnimationManager,
        weight: f32,
    ) -> Self {
        Self::from_animation_blend_with_node_flags(from, to, weight, &[])
    }

    /// Blend two animation poses with per-bone runtime node flags merged into
    /// the file bone flags before hierarchy computation.
    #[must_use]
    pub fn from_animation_blend_with_node_flags(
        from: &AnimationManager,
        to: &AnimationManager,
        weight: f32,
        node_flags: &[u32],
    ) -> Self {
        let weight = weight.clamp(0.0, 1.0);
        Self::from_weighted_animations_with_node_flags(
            &[(from, 1.0 - weight), (to, weight)],
            node_flags,
        )
        .unwrap_or_else(|| Self::from_animation_with_node_flags(from, node_flags))
    }

    /// Build a model-space skinning pose by blending any number of animation
    /// managers per bone before computing hierarchy transforms.
    ///
    /// Weights are clamped to finite non-negative values and normalized. Bone
    /// translations/scales use weighted sums; rotations use sequential
    /// normalized quaternion slerp (exact parity with two-manager
    /// [`Self::from_animation_blend`]). Returns `None` for an empty slice and
    /// falls back to the first manager when all weights are zero or a manager
    /// has a different bone count.
    #[must_use]
    pub fn from_weighted_animations(weighted: &[(&AnimationManager, f32)]) -> Option<Self> {
        Self::from_weighted_animations_with_node_flags(weighted, &[])
    }

    /// Weighted multi-animation pose with per-bone runtime node flags merged
    /// into file bone flags.
    #[must_use]
    pub fn from_weighted_animations_with_node_flags(
        weighted: &[(&AnimationManager, f32)],
        node_flags: &[u32],
    ) -> Option<Self> {
        let first = weighted.first()?.0;
        let source_bones = first.bones();
        let bone_count = source_bones.len();
        if weighted
            .iter()
            .any(|(manager, _)| manager.bones().len() != bone_count)
        {
            return Some(Self::from_animation_with_node_flags(first, node_flags));
        }
        let samples: Vec<(&AnimationManager, f32)> = weighted
            .iter()
            .filter_map(|(manager, weight)| {
                if weight.is_finite() && *weight > 0.0 {
                    Some((*manager, *weight))
                } else {
                    None
                }
            })
            .collect();
        if samples.is_empty() {
            return Some(Self::from_animation_with_node_flags(first, node_flags));
        }
        if samples.len() == 1 {
            return Some(Self::from_animation_with_node_flags(
                samples[0].0,
                node_flags,
            ));
        }
        let total_weight: f32 = samples.iter().map(|(_, weight)| *weight).sum();
        if total_weight <= f32::EPSILON {
            return Some(Self::from_animation_with_node_flags(first, node_flags));
        }
        let mut bones = source_bones.to_vec();
        merge_node_flags(&mut bones, node_flags);
        let mut translations = vec![Vec3::ZERO; bone_count];
        let mut scales = vec![Vec3::ZERO; bone_count];
        let mut rotations = vec![Quat::IDENTITY; bone_count];
        for (bone_index, rotation) in rotations.iter_mut().enumerate() {
            let mut accumulated_weight = 0.0_f32;
            for (sample_index, (manager, weight)) in samples.iter().enumerate() {
                let normalized = *weight / total_weight;
                let translation = manager.get_bone_translation(bone_index);
                translations[bone_index].x += translation.x * normalized;
                translations[bone_index].y += translation.y * normalized;
                translations[bone_index].z += translation.z * normalized;
                let scale = manager.get_bone_scale(bone_index);
                scales[bone_index].x += scale.x * normalized;
                scales[bone_index].y += scale.y * normalized;
                scales[bone_index].z += scale.z * normalized;
                let sample_rotation = manager.get_bone_rotation(bone_index);
                if sample_index == 0 {
                    *rotation = sample_rotation;
                    accumulated_weight = *weight;
                } else {
                    let denominator = accumulated_weight + *weight;
                    let factor = if denominator > f32::EPSILON {
                        *weight / denominator
                    } else {
                        0.0
                    };
                    *rotation = rotation.slerp(&sample_rotation, factor);
                    accumulated_weight = denominator;
                }
            }
        }
        Some(Self::from_bone_values(
            &bones,
            &translations,
            &rotations,
            &scales,
        ))
    }

    /// Compose a base pose with layered animation managers using client-style
    /// bone masks and additive track deltas.
    ///
    /// The first layer is the base pose. Later layers are applied in order:
    /// blend layers interpolate per bone toward the layer pose, while additive
    /// layers add translation, compose rotation, and multiply scale around the
    /// rest pose. Each layer's optional mask uses local base weights resolved
    /// through the bone hierarchy (`effective = parent_effective * local`,
    /// reset on override bones), matching `0x14196cb80` at `0x14196ccd1`.
    #[must_use]
    pub fn from_animation_layers(layers: &[AnimationLayer<'_>]) -> Option<Self> {
        Self::from_animation_layers_with_node_flags(layers, &[])
    }

    /// Layered animation pose with per-bone runtime node flags merged into
    /// file bone flags before hierarchy computation.
    #[must_use]
    pub fn from_animation_layers_with_node_flags(
        layers: &[AnimationLayer<'_>],
        node_flags: &[u32],
    ) -> Option<Self> {
        let first = layers.first()?.manager;
        let source_bones = first.bones();
        let bone_count = source_bones.len();
        if layers
            .iter()
            .any(|layer| layer.manager.bones().len() != bone_count)
        {
            return Some(Self::from_animation_with_node_flags(first, node_flags));
        }
        if bone_count == 0 {
            return Some(Self::from_animation_with_node_flags(first, node_flags));
        }
        let mut bones = source_bones.to_vec();
        merge_node_flags(&mut bones, node_flags);
        let mut translations: Vec<Vec3> = (0..bone_count)
            .map(|index| first.get_bone_translation(index))
            .collect();
        let mut rotations: Vec<Quat> = (0..bone_count)
            .map(|index| first.get_bone_rotation(index))
            .collect();
        let mut scales: Vec<Vec3> = (0..bone_count)
            .map(|index| first.get_bone_scale(index))
            .collect();
        for layer in layers.iter().skip(1) {
            if !layer.weight.is_finite() || layer.weight <= 0.0 {
                continue;
            }
            let effective_mask = layer.mask_weights.map_or_else(
                || vec![1.0_f32; bone_count],
                |weights| resolve_bone_mask_weights(&bones, weights, layer.mask_overrides),
            );
            for index in 0..bone_count {
                let mask_weight = effective_mask.get(index).copied().unwrap_or(1.0);
                let weight = (layer.weight * mask_weight).clamp(0.0, 1.0);
                if weight <= f32::EPSILON {
                    continue;
                }
                let layer_translation = layer.manager.get_bone_translation(index);
                let layer_rotation = layer.manager.get_bone_rotation(index);
                let layer_scale = layer.manager.get_bone_scale(index);
                if layer.additive {
                    let translation_delta =
                        weighted_additive_translation(layer_translation, weight);
                    translations[index].x += translation_delta.x;
                    translations[index].y += translation_delta.y;
                    translations[index].z += translation_delta.z;
                    let delta = weighted_additive_rotation(layer_rotation, weight);
                    rotations[index] = quat_mul(rotations[index], delta);
                    let scale_delta = weighted_additive_scale(layer_scale, weight);
                    scales[index].x *= scale_delta.x;
                    scales[index].y *= scale_delta.y;
                    scales[index].z *= scale_delta.z;
                } else if weight >= 1.0 {
                    translations[index] = layer_translation;
                    rotations[index] = layer_rotation;
                    scales[index] = layer_scale;
                } else {
                    translations[index].x += (layer_translation.x - translations[index].x) * weight;
                    translations[index].y += (layer_translation.y - translations[index].y) * weight;
                    translations[index].z += (layer_translation.z - translations[index].z) * weight;
                    scales[index].x += (layer_scale.x - scales[index].x) * weight;
                    scales[index].y += (layer_scale.y - scales[index].y) * weight;
                    scales[index].z += (layer_scale.z - scales[index].z) * weight;
                    rotations[index] = rotations[index].slerp(&layer_rotation, weight);
                }
            }
        }
        Some(Self::from_bone_values(
            &bones,
            &translations,
            &rotations,
            &scales,
        ))
    }

    fn from_bone_values(
        bones: &[ResolvedBone],
        translations: &[Vec3],
        rotations: &[Quat],
        scales: &[Vec3],
    ) -> Self {
        if bones.is_empty() {
            return Self {
                bone_transforms: Vec::new(),
                pre_billboard_transforms: Vec::new(),
                post_billboard_transforms: Vec::new(),
                billboard_modes: Vec::new(),
            };
        }

        let pivots: Vec<Vec3> = bones.iter().map(|bone| bone.pivot).collect();
        let parents: Vec<i16> = bones.iter().map(|bone| bone.parent_bone).collect();
        // Clear spherical/cylindrical billboard bits for compatibility with
        // the model-space pose returned by `skin_vertex`.
        let flags: Vec<u32> = bones
            .iter()
            .map(|bone| bone.flags & !(0x08 | 0x10 | 0x20 | 0x40))
            .collect();
        let mut computer = BoneTransformComputer::new(&pivots, &parents, &flags);
        computer.update(translations, rotations, scales);

        let raw_flags: Vec<u32> = bones.iter().map(|bone| bone.flags).collect();
        let mut billboard_computer = BoneTransformComputer::new(&pivots, &parents, &raw_flags);
        billboard_computer.update(translations, rotations, scales);
        let billboard_modes = bones
            .iter()
            .enumerate()
            .map(|(index, bone)| {
                if billboard_computer
                    .bones()
                    .get(index)
                    .is_some_and(|bone| bone.is_spherical_billboard)
                {
                    return Some(BillboardMode::Spherical);
                }
                let flags = BoneFlags::from_raw(bone.flags);
                if flags.spherical_billboard {
                    Some(BillboardMode::Spherical)
                } else if flags.cylindrical_billboard_lock_x {
                    Some(BillboardMode::CylindricalLockX)
                } else if flags.cylindrical_billboard_lock_y {
                    Some(BillboardMode::CylindricalLockY)
                } else if flags.cylindrical_billboard_lock_z {
                    Some(BillboardMode::CylindricalLockZ)
                } else {
                    None
                }
            })
            .collect();

        Self {
            bone_transforms: computer
                .bones()
                .iter()
                .map(|bone| bone.post_billboard_transform)
                .collect(),
            pre_billboard_transforms: billboard_computer
                .bones()
                .iter()
                .map(|bone| bone.transform)
                .collect(),
            post_billboard_transforms: billboard_computer
                .bones()
                .iter()
                .map(|bone| bone.post_billboard_transform)
                .collect(),
            billboard_modes,
        }
    }

    /// Bone skinning transforms in model space, one per skeleton bone.
    ///
    /// Matrices are stored column-major (see `Mat4::as_array`) and match the
    /// transforms used by [`AnimationSkinner::skin_vertex`]. Exposes the
    /// palette so GPU skinning can upload the exact same pose.
    #[must_use]
    pub fn bone_transforms(&self) -> &[Mat4] {
        &self.bone_transforms
    }

    /// Transform a model-space point into the current pose of a bone.
    ///
    /// Returns the input point unchanged when the bone index is out of range
    /// or the model has no bones.
    #[must_use]
    pub fn transform_bone_point(&self, bone_index: usize, point: C3Vector) -> C3Vector {
        let Some(transform) = self.bone_transforms.get(bone_index) else {
            return point;
        };
        let transformed = transform.transform_point(Vec3::new(point.x, point.y, point.z));
        C3Vector {
            x: transformed.x,
            y: transformed.y,
            z: transformed.z,
        }
    }

    /// Rotate and scale a model-space direction into the current pose of a
    /// bone without applying its translation.
    #[must_use]
    pub fn transform_bone_direction(&self, bone_index: usize, direction: C3Vector) -> C3Vector {
        let Some(transform) = self.bone_transforms.get(bone_index) else {
            return direction;
        };
        let transformed =
            transform.transform_normal(Vec3::new(direction.x, direction.y, direction.z));
        C3Vector {
            x: transformed.x,
            y: transformed.y,
            z: transformed.z,
        }
    }

    /// Skin one vertex with up to four bone influences.
    #[must_use]
    pub fn skin_vertex(&self, vertex: &M2Vertex) -> SkinnedVertex {
        let original_position = vertex.position;
        let original_normal = vertex.normal;
        if self.bone_transforms.is_empty() {
            return SkinnedVertex {
                position: original_position,
                normal: original_normal,
            };
        }

        let mut weights = [0.0_f32; 4];
        let mut weight_sum = 0.0_f32;
        for (index, &raw_weight) in vertex.bone_weights.iter().enumerate() {
            let weight = f32::from(raw_weight);
            weights[index] = weight;
            weight_sum += weight;
        }
        if weight_sum <= f32::EPSILON {
            weights = [1.0, 0.0, 0.0, 0.0];
            weight_sum = 1.0;
        }
        let weight_scale = 1.0 / weight_sum;
        for weight in &mut weights {
            *weight *= weight_scale;
        }

        let bind_position = Vec3::new(
            original_position.x,
            original_position.y,
            original_position.z,
        );
        let bind_normal = Vec3::new(original_normal.x, original_normal.y, original_normal.z);
        let mut position = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        let mut applied_weight = 0.0_f32;

        for (slot, &weight) in weights.iter().enumerate() {
            if weight <= f32::EPSILON {
                continue;
            }
            let Some(transform) = self
                .bone_transforms
                .get(usize::from(vertex.bone_indices[slot]))
            else {
                continue;
            };
            let transformed = transform.transform_point(bind_position);
            let transformed_normal = transform.transform_normal(bind_normal);
            position.x += transformed.x * weight;
            position.y += transformed.y * weight;
            position.z += transformed.z * weight;
            normal.x = transformed_normal.x.mul_add(weight, normal.x);
            normal.y = transformed_normal.y.mul_add(weight, normal.y);
            normal.z = transformed_normal.z.mul_add(weight, normal.z);
            applied_weight += weight;
        }

        if applied_weight <= f32::EPSILON {
            return SkinnedVertex {
                position: original_position,
                normal: original_normal,
            };
        }

        let applied_scale = 1.0 / applied_weight;
        position.x *= applied_scale;
        position.y *= applied_scale;
        position.z *= applied_scale;
        normal.x *= applied_scale;
        normal.y *= applied_scale;
        normal.z *= applied_scale;
        let normal_length =
            (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
        let normal_scale = 1.0 / normal_length;
        let normal = if normal_length > 1e-6 {
            C3Vector {
                x: normal.x * normal_scale,
                y: normal.y * normal_scale,
                z: normal.z * normal_scale,
            }
        } else {
            original_normal
        };

        SkinnedVertex {
            position: C3Vector {
                x: position.x,
                y: position.y,
                z: position.z,
            },
            normal,
        }
    }

    /// Skin a vertex slice.
    #[must_use]
    pub fn skin_vertices(&self, vertices: &[M2Vertex]) -> Vec<SkinnedVertex> {
        vertices
            .iter()
            .map(|vertex| self.skin_vertex(vertex))
            .collect()
    }

    /// Skin one vertex while preserving billboard bone influences.
    ///
    /// The returned base position and normal contain only regular bone
    /// contributions. Billboard contributions include their anchor and local
    /// offset so the renderer can apply view-dependent orientation.
    #[must_use]
    pub fn skin_vertex_detailed(&self, vertex: &M2Vertex) -> SkinnedBillboardVertex {
        let original_position = vertex.position;
        let original_normal = vertex.normal;
        if self.post_billboard_transforms.is_empty() {
            return SkinnedBillboardVertex {
                base_position: original_position,
                base_normal: original_normal,
                billboards: Vec::new(),
            };
        }

        let mut weights = [0.0_f32; 4];
        let mut weight_sum = 0.0_f32;
        for (index, &raw_weight) in vertex.bone_weights.iter().enumerate() {
            let weight = f32::from(raw_weight);
            weights[index] = weight;
            weight_sum += weight;
        }
        if weight_sum <= f32::EPSILON {
            weights = [1.0, 0.0, 0.0, 0.0];
            weight_sum = 1.0;
        }
        let weight_scale = 1.0 / weight_sum;
        for weight in &mut weights {
            *weight *= weight_scale;
        }

        let bind_position = Vec3::new(
            original_position.x,
            original_position.y,
            original_position.z,
        );
        let bind_normal = Vec3::new(original_normal.x, original_normal.y, original_normal.z);
        let mut base_position = Vec3::ZERO;
        let mut base_normal = Vec3::ZERO;
        let mut billboards = Vec::new();
        let mut applied_weight = 0.0_f32;

        for (slot, &weight) in weights.iter().enumerate() {
            if weight <= f32::EPSILON {
                continue;
            }
            let bone_index = usize::from(vertex.bone_indices[slot]);
            let Some(&post_transform) = self.post_billboard_transforms.get(bone_index) else {
                continue;
            };
            applied_weight += weight;
            if let Some(mode) = self.billboard_modes.get(bone_index).copied().flatten() {
                let pre_transform = self
                    .pre_billboard_transforms
                    .get(bone_index)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                let anchor = post_transform.transform_point(Vec3::ZERO);
                let offset = pre_transform.transform_point(bind_position);
                let normal = pre_transform.transform_normal(bind_normal);
                billboards.push(BillboardInfluence {
                    mode,
                    weight,
                    anchor: C3Vector {
                        x: anchor.x,
                        y: anchor.y,
                        z: anchor.z,
                    },
                    offset: C3Vector {
                        x: offset.x,
                        y: offset.y,
                        z: offset.z,
                    },
                    normal: C3Vector {
                        x: normal.x,
                        y: normal.y,
                        z: normal.z,
                    },
                });
            } else {
                let transformed = post_transform.transform_point(bind_position);
                let transformed_normal = post_transform.transform_normal(bind_normal);
                base_position.x += transformed.x * weight;
                base_position.y += transformed.y * weight;
                base_position.z += transformed.z * weight;
                base_normal.x = transformed_normal.x.mul_add(weight, base_normal.x);
                base_normal.y = transformed_normal.y.mul_add(weight, base_normal.y);
                base_normal.z = transformed_normal.z.mul_add(weight, base_normal.z);
            }
        }

        if applied_weight <= f32::EPSILON {
            return SkinnedBillboardVertex {
                base_position: original_position,
                base_normal: original_normal,
                billboards: Vec::new(),
            };
        }

        let applied_scale = 1.0 / applied_weight;
        base_position.x *= applied_scale;
        base_position.y *= applied_scale;
        base_position.z *= applied_scale;
        base_normal.x *= applied_scale;
        base_normal.y *= applied_scale;
        base_normal.z *= applied_scale;
        for influence in &mut billboards {
            influence.weight *= applied_scale;
        }

        let normal_length = (base_normal.x * base_normal.x
            + base_normal.y * base_normal.y
            + base_normal.z * base_normal.z)
            .sqrt();
        let normal_scale = 1.0 / normal_length;
        let base_normal = if billboards.is_empty() && normal_length > 1e-6 {
            C3Vector {
                x: base_normal.x * normal_scale,
                y: base_normal.y * normal_scale,
                z: base_normal.z * normal_scale,
            }
        } else {
            C3Vector {
                x: base_normal.x,
                y: base_normal.y,
                z: base_normal.z,
            }
        };

        SkinnedBillboardVertex {
            base_position: C3Vector {
                x: base_position.x,
                y: base_position.y,
                z: base_position.z,
            },
            base_normal,
            billboards,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{AnimSequence, ResolvedBone, ResolvedTrack};
    use crate::common::C2Vector;

    fn sequence(id: u16, duration: u32) -> AnimSequence {
        AnimSequence {
            id,
            sub_id: 0,
            duration,
            movement_speed: 0.0,
            flags: 0,
            frequency: 0,
            replay_min: 0,
            replay_max: 0,
            blend_time: 0,
            variation_next: -1,
            alias_next: 0,
            timeline_offset: 0,
        }
    }

    fn test_vertex(position: [f32; 3], normal: [f32; 3]) -> M2Vertex {
        M2Vertex {
            position: C3Vector {
                x: position[0],
                y: position[1],
                z: position[2],
            },
            bone_weights: [255, 0, 0, 0],
            bone_indices: [0, 0, 0, 0],
            normal: C3Vector {
                x: normal[0],
                y: normal[1],
                z: normal[2],
            },
            tex_coords: C2Vector { x: 0.0, y: 0.0 },
            tex_coords2: None,
        }
    }

    #[test]
    fn skins_vertices_with_root_translation() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: 1,
                global_sequence: -1,
                timestamps: vec![vec![0, 100]],
                values: vec![vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)]],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::new(0.0, 0.0, 10.0),
        };
        let mut manager = AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
        manager.update(50.0);
        let skinner = AnimationSkinner::from_animation(&manager);
        let skinned = skinner.skin_vertex(&test_vertex([1.0, 2.0, 10.0], [1.0, 0.0, 0.0]));
        assert!((skinned.position.x - 6.0).abs() < 1e-4);
        assert!((skinned.position.y - 2.0).abs() < 1e-4);
        assert!((skinned.position.z - 10.0).abs() < 1e-4);
        assert!((skinned.normal.x - 1.0).abs() < 1e-4);
    }

    #[test]
    fn rotates_around_bone_pivot() {
        let rotation = ResolvedTrack {
            interpolation_type: 1,
            global_sequence: -1,
            timestamps: vec![vec![0, 100]],
            values: vec![vec![
                Quat::IDENTITY,
                Quat::new(
                    0.0,
                    0.0,
                    std::f32::consts::FRAC_1_SQRT_2,
                    std::f32::consts::FRAC_1_SQRT_2,
                ),
            ]],
        };
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack::empty(),
            rotation,
            scale: ResolvedTrack::empty(),
            pivot: Vec3::new(0.0, 0.0, 10.0),
        };
        let mut manager = AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
        manager.update(100.0);
        let skinner = AnimationSkinner::from_animation(&manager);
        let skinned = skinner.skin_vertex(&test_vertex([1.0, 0.0, 10.0], [1.0, 0.0, 0.0]));
        assert!((skinned.position.x - 0.0).abs() < 1e-3);
        assert!((skinned.position.y - 1.0).abs() < 1e-3);
        assert!((skinned.position.z - 10.0).abs() < 1e-3);
        assert!((skinned.normal.y - 1.0).abs() < 1e-4);
    }

    #[test]
    fn transforms_points_and_directions_with_bone_pose() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: 1,
                global_sequence: -1,
                timestamps: vec![vec![0, 100]],
                values: vec![vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)]],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::new(0.0, 0.0, 10.0),
        };
        let mut manager = AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
        manager.update(50.0);
        let skinner = AnimationSkinner::from_animation(&manager);
        let point = skinner.transform_bone_point(
            0,
            C3Vector {
                x: 1.0,
                y: 2.0,
                z: 10.0,
            },
        );
        assert!((point.x - 6.0).abs() < 1e-4);
        assert!((point.y - 2.0).abs() < 1e-4);
        assert!((point.z - 10.0).abs() < 1e-4);
        let direction = skinner.transform_bone_direction(
            0,
            C3Vector {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
        );
        assert!((direction.x - 1.0).abs() < 1e-4);
        assert!(direction.y.abs() < 1e-4);
        assert!(direction.z.abs() < 1e-4);
    }

    #[test]
    fn preserves_vertices_without_bones() {
        let manager = AnimationManager::empty();
        let skinner = AnimationSkinner::from_animation(&manager);
        let vertex = test_vertex([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]);
        let skinned = skinner.skin_vertex(&vertex);
        assert_eq!(skinned.position, vertex.position);
        assert_eq!(skinned.normal, vertex.normal);
    }

    #[test]
    fn exposes_spherical_billboard_influences() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0x08,
            parent_bone: -1,
            translation: ResolvedTrack::empty(),
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::new(0.0, 0.0, 10.0),
        };
        let mut manager = AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
        manager.update(0.0);
        let skinner = AnimationSkinner::from_animation(&manager);
        let vertex = test_vertex([1.0, 0.0, 10.0], [1.0, 0.0, 0.0]);
        let detailed = skinner.skin_vertex_detailed(&vertex);
        assert_eq!(
            detailed.base_position,
            C3Vector {
                x: 0.0,
                y: 0.0,
                z: 0.0
            }
        );
        assert_eq!(detailed.billboards.len(), 1);
        let influence = detailed.billboards[0];
        assert_eq!(influence.mode, BillboardMode::Spherical);
        assert!((influence.weight - 1.0).abs() < 1e-6);
        assert!((influence.anchor.z - 10.0).abs() < 1e-4);
        assert!((influence.offset.x - 1.0).abs() < 1e-4);
        assert!((influence.offset.z).abs() < 1e-4);
        assert!((influence.normal.x - 1.0).abs() < 1e-4);
    }

    #[test]
    fn exposes_cylindrical_billboard_mode() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0x40,
            parent_bone: -1,
            translation: ResolvedTrack::empty(),
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::new(0.0, 0.0, 2.0),
        };
        let mut manager = AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
        manager.update(0.0);
        let skinner = AnimationSkinner::from_animation(&manager);
        let vertex = test_vertex([0.0, 1.0, 3.0], [1.0, 0.0, 0.0]);
        let detailed = skinner.skin_vertex_detailed(&vertex);
        assert_eq!(detailed.billboards.len(), 1);
        assert_eq!(detailed.billboards[0].mode, BillboardMode::CylindricalLockZ);
        assert!((detailed.billboards[0].anchor.z - 2.0).abs() < 1e-4);
        assert!((detailed.billboards[0].offset.y - 1.0).abs() < 1e-4);
        assert!((detailed.billboards[0].offset.z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn blends_bone_transforms_per_track_with_exact_endpoints() {
        let track = |value: Vec3| ResolvedTrack {
            interpolation_type: crate::chunks::animation::M2InterpolationType::Linear as u16,
            global_sequence: -1,
            timestamps: vec![vec![0, 100]],
            values: vec![vec![value, value]],
        };
        let make_manager = |offset: f32| {
            let bone = ResolvedBone {
                bone_id: 0,
                flags: 0,
                parent_bone: -1,
                translation: track(Vec3::new(offset, 0.0, 0.0)),
                rotation: ResolvedTrack::empty(),
                scale: track(Vec3::ONE),
                pivot: Vec3::ZERO,
            };
            let mut manager =
                AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone]);
            manager.update(0.0);
            manager
        };
        let from = make_manager(0.0);
        let to = make_manager(10.0);
        let start = AnimationSkinner::from_animation_blend(&from, &to, 0.0);
        let mid = AnimationSkinner::from_animation_blend(&from, &to, 0.5);
        let end = AnimationSkinner::from_animation_blend(&from, &to, 1.0);
        let direct_from = AnimationSkinner::from_animation(&from);
        let direct_to = AnimationSkinner::from_animation(&to);
        assert_eq!(start.bone_transforms(), direct_from.bone_transforms());
        assert_eq!(end.bone_transforms(), direct_to.bone_transforms());
        let vertex = test_vertex([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let mid_skinned = mid.skin_vertex(&vertex);
        assert!((mid_skinned.position.x - 5.0).abs() < 1e-4);
        assert!((start.skin_vertex(&vertex).position.x).abs() < 1e-4);
        assert!((end.skin_vertex(&vertex).position.x - 10.0).abs() < 1e-4);
    }

    #[test]
    fn weighted_animation_blend_matches_two_and_three_way() {
        let bone_for = |offset: f32| ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: 1,
                global_sequence: -1,
                timestamps: vec![vec![0, 1000]],
                values: vec![vec![
                    Vec3::new(offset, 0.0, 0.0),
                    Vec3::new(offset, 0.0, 0.0),
                ]],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::ZERO,
        };
        let mut from =
            AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone_for(0.0)]);
        let mut to =
            AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone_for(10.0)]);
        let mut third =
            AnimationManager::new(Vec::new(), vec![sequence(0, 1000)], vec![bone_for(30.0)]);
        from.update(50.0);
        to.update(50.0);
        third.update(50.0);
        let two_way = AnimationSkinner::from_animation_blend(&from, &to, 0.3);
        let weighted_two = AnimationSkinner::from_weighted_animations(&[(&from, 0.7), (&to, 0.3)])
            .expect("weighted two");
        assert_eq!(
            two_way.skin_vertex(&test_vertex([1.0, 2.0, 10.0], [1.0, 0.0, 0.0])),
            weighted_two.skin_vertex(&test_vertex([1.0, 2.0, 10.0], [1.0, 0.0, 0.0]))
        );
        for (left, right) in two_way
            .bone_transforms()
            .iter()
            .zip(weighted_two.bone_transforms())
        {
            assert_eq!(left.as_array(), right.as_array());
        }
        let three_way = AnimationSkinner::from_weighted_animations(&[
            (&from, 0.25),
            (&to, 0.25),
            (&third, 0.5),
        ])
        .expect("weighted three");
        let skinned = three_way.skin_vertex(&test_vertex([1.0, 2.0, 10.0], [1.0, 0.0, 0.0]));
        assert!((skinned.position.x - 18.5).abs() < 1e-4);
        assert!((skinned.position.y - 2.0).abs() < 1e-4);
        assert!((skinned.normal.x - 1.0).abs() < 1e-4);
        let fallback = AnimationSkinner::from_weighted_animations(&[(&from, 0.0), (&to, 0.0)])
            .expect("zero weights fallback");
        let fallback_skinned =
            fallback.skin_vertex(&test_vertex([1.0, 2.0, 10.0], [1.0, 0.0, 0.0]));
        assert!((fallback_skinned.position.x - 1.0).abs() < 1e-4);
        assert!(AnimationSkinner::from_weighted_animations(&[]).is_none());
    }

    #[test]
    fn resolves_layer_mask_weights_through_parent_chain_and_overrides() {
        let bone = |id: i32, parent: i16, flags: u32| ResolvedBone {
            bone_id: id,
            flags,
            parent_bone: parent,
            translation: ResolvedTrack::empty(),
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::ZERO,
        };
        let bones = vec![
            bone(0, -1, 0),
            bone(1, 0, 0),
            bone(2, 1, 0),
            bone(3, 1, 0x80_0000),
        ];
        let effective = super::resolve_bone_mask_weights(&bones, &[0.5, 0.5, 0.5, 0.5], None);
        assert_eq!(effective, vec![0.5, 0.25, 0.125, 0.5]);
        let overridden = super::resolve_bone_mask_weights(
            &bones,
            &[0.5, 0.5, 0.5, 0.5],
            Some(&[false, true, false, false]),
        );
        assert_eq!(overridden, vec![0.5, 0.5, 0.25, 0.5]);
        let zero_parent = super::resolve_bone_mask_weights(&bones, &[0.0, 1.0, 1.0, 1.0], None);
        assert_eq!(zero_parent, vec![0.0, 0.0, 0.0, 1.0]);
        let reordered = vec![bone(0, 1, 0), bone(1, -1, 0)];
        let resolved = super::resolve_bone_mask_weights(&reordered, &[0.5, 0.5], None);
        assert_eq!(resolved, vec![0.25, 0.5]);
    }

    #[test]
    fn layered_blend_masks_bones_and_additive_tracks_compose_deltas() {
        let track = |value: Vec3| ResolvedTrack {
            interpolation_type: 1,
            global_sequence: -1,
            timestamps: vec![vec![0, 1000]],
            values: vec![vec![value, value]],
        };
        let rotation_track = |value: Quat| ResolvedTrack {
            interpolation_type: 1,
            global_sequence: -1,
            timestamps: vec![vec![0, 1000]],
            values: vec![vec![value, value]],
        };
        let make_bones = |translation: Vec3, rotation: Quat, scale: Vec3| {
            vec![
                ResolvedBone {
                    bone_id: 0,
                    flags: 0,
                    parent_bone: -1,
                    translation: track(translation),
                    rotation: rotation_track(rotation),
                    scale: track(scale),
                    pivot: Vec3::ZERO,
                },
                ResolvedBone {
                    bone_id: 1,
                    flags: 0,
                    parent_bone: 0,
                    translation: track(translation),
                    rotation: rotation_track(rotation),
                    scale: track(scale),
                    pivot: Vec3::ZERO,
                },
            ]
        };
        let mut base = AnimationManager::new(
            Vec::new(),
            vec![sequence(0, 1000)],
            make_bones(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE),
        );
        let mut layer = AnimationManager::new(
            Vec::new(),
            vec![sequence(0, 1000)],
            make_bones(Vec3::new(10.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
        );
        base.update(0.0);
        layer.update(0.0);
        let mask = [0.5_f32, 1.0];
        let blended = AnimationSkinner::from_animation_layers(&[
            AnimationLayer {
                manager: &base,
                weight: 1.0,
                additive: false,
                mask_weights: None,
                mask_overrides: None,
            },
            AnimationLayer {
                manager: &layer,
                weight: 1.0,
                additive: false,
                mask_weights: Some(&mask),
                mask_overrides: None,
            },
        ])
        .expect("layered blend");
        let mut root_vertex = test_vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        root_vertex.bone_indices = [0, 0, 0, 0];
        root_vertex.bone_weights = [255, 0, 0, 0];
        assert!((blended.skin_vertex(&root_vertex).position.x - 5.0).abs() < 1e-4);
        let mut child_vertex = test_vertex([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        child_vertex.bone_indices = [1, 0, 0, 0];
        child_vertex.bone_weights = [255, 0, 0, 0];
        assert!((blended.skin_vertex(&child_vertex).position.x - 10.0).abs() < 1e-4);
        let zero_mask = [0.0_f32, 1.0];
        let masked = AnimationSkinner::from_animation_layers(&[
            AnimationLayer {
                manager: &base,
                weight: 1.0,
                additive: false,
                mask_weights: None,
                mask_overrides: None,
            },
            AnimationLayer {
                manager: &layer,
                weight: 1.0,
                additive: false,
                mask_weights: Some(&zero_mask),
                mask_overrides: None,
            },
        ])
        .expect("zero masked");
        assert!(masked.skin_vertex(&child_vertex).position.x.abs() < 1e-4);

        let additive_base = AnimationManager::new(
            Vec::new(),
            vec![sequence(0, 1000)],
            make_bones(Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
        );
        let additive_layer = AnimationManager::new(
            Vec::new(),
            vec![sequence(0, 1000)],
            make_bones(
                Vec3::new(4.0, 0.0, 0.0),
                Quat {
                    x: 0.0,
                    y: 0.0,
                    z: (std::f32::consts::FRAC_PI_4).sin(),
                    w: (std::f32::consts::FRAC_PI_4).cos(),
                },
                Vec3::new(2.0, 2.0, 2.0),
            ),
        );
        let mut additive_base = additive_base;
        let mut additive_layer = additive_layer;
        additive_base.update(0.0);
        additive_layer.update(0.0);
        let additive = AnimationSkinner::from_animation_layers(&[
            AnimationLayer {
                manager: &additive_base,
                weight: 1.0,
                additive: false,
                mask_weights: None,
                mask_overrides: None,
            },
            AnimationLayer {
                manager: &additive_layer,
                weight: 0.5,
                additive: true,
                mask_weights: None,
                mask_overrides: None,
            },
        ])
        .expect("additive layer");
        let origin = additive.skin_vertex(&test_vertex([0.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert!((origin.position.x - 4.0).abs() < 1e-4);
        assert!(origin.position.y.abs() < 1e-4);
        let point = additive.skin_vertex(&test_vertex([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]));
        assert!((point.position.x - (4.0 + 1.5 * 0.5_f32.sqrt())).abs() < 1e-4);
        assert!((point.position.y - 1.5 * 0.5_f32.sqrt()).abs() < 1e-4);
    }
    #[test]
    fn bone_pose_retention_keeps_unkeyed_bones_across_sequences() {
        use crate::animation::types::{ResolvedTrack, Vec3};
        let track = |slot: usize| {
            let mut track = ResolvedTrack::<Vec3>::empty();
            track.timestamps = vec![Vec::new(); 2];
            track.values = vec![Vec::new(); 2];
            track.timestamps[slot] = vec![0, 1000];
            track.values[slot] = vec![
                Vec3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                };
                2
            ];
            track
        };
        let bones = vec![
            ResolvedBone {
                bone_id: 0,
                flags: 0,
                parent_bone: -1,
                translation: track(0),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 1,
                flags: 0,
                parent_bone: -1,
                translation: track(0),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 2,
                flags: 0,
                parent_bone: -1,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
        ];
        let sequences = vec![
            AnimSequence {
                id: 0,
                sub_id: 0,
                duration: 1000,
                movement_speed: 0.0,
                flags: 0,
                frequency: 0,
                replay_min: 0,
                replay_max: 0,
                blend_time: 0,
                variation_next: -1,
                alias_next: 0,
                timeline_offset: 0,
            },
            AnimSequence {
                id: 1,
                sub_id: 0,
                duration: 1000,
                movement_speed: 0.0,
                flags: 0,
                frequency: 0,
                replay_min: 0,
                replay_max: 0,
                blend_time: 0,
                variation_next: -1,
                alias_next: 0,
                timeline_offset: 0,
            },
        ];
        let mut manager = AnimationManager::new(vec![], sequences, bones);
        manager.set_animation_id(0);
        manager.update(100.0);
        let mut cache = BonePoseRetention::new();
        let first = AnimationSkinner::from_animation_with_retention(&manager, &[], &mut cache);
        assert_eq!(cache.updated_bones(), vec![0, 1]);
        assert_eq!(cache.retained_bones(), vec![2]);
        let first_bone1 = first.bone_transforms()[1];
        let first_bone2 = first.bone_transforms()[2];

        manager.set_animation_id(1);
        manager.update(100.0);
        let second = AnimationSkinner::from_animation_with_retention(&manager, &[], &mut cache);
        // Bone 0 is always updated; bone 1 has no keyed track in sequence 1
        // and keeps its sequence-0 pose; bone 2 stays at bind pose.
        assert_eq!(cache.updated_bones(), vec![0]);
        assert_eq!(cache.retained_bones(), vec![1, 2]);
        assert_eq!(second.bone_transforms()[1], first_bone1);
        assert_eq!(second.bone_transforms()[2], first_bone2);
        assert_ne!(second.bone_transforms()[0], first.bone_transforms()[0]);
    }

    #[test]
    fn bone_pose_retention_resets_missing_channels_on_partial_tracks() {
        use crate::animation::types::{ResolvedTrack, Vec3};
        let mut translation = ResolvedTrack::<Vec3>::empty();
        translation.timestamps = vec![vec![0, 1000], Vec::new()];
        translation.values = vec![
            vec![
                Vec3 {
                    x: 4.0,
                    y: 5.0,
                    z: 6.0,
                };
                2
            ],
            Vec::new(),
        ];
        let mut rotation = ResolvedTrack::<Quat>::empty();
        rotation.timestamps = vec![Vec::new(), vec![0, 1000]];
        rotation.values = vec![
            Vec::new(),
            vec![
                Quat {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 1.0,
                };
                2
            ],
        ];
        let bones = vec![
            ResolvedBone {
                bone_id: 0,
                flags: 0,
                parent_bone: -1,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 1,
                flags: 0,
                parent_bone: -1,
                translation,
                rotation,
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
        ];
        let sequence = |id| AnimSequence {
            id,
            sub_id: 0,
            duration: 1000,
            movement_speed: 0.0,
            flags: 0,
            frequency: 0,
            replay_min: 0,
            replay_max: 0,
            blend_time: 0,
            variation_next: -1,
            alias_next: 0,
            timeline_offset: 0,
        };
        let mut manager = AnimationManager::new(vec![], vec![sequence(0), sequence(1)], bones);
        let mut cache = BonePoseRetention::new();
        manager.set_animation_id(0);
        manager.update(100.0);
        let _ = AnimationSkinner::from_animation_with_retention(&manager, &[], &mut cache);
        assert_eq!(cache.updated_bones(), vec![0, 1]);
        let first_translation = cache.translations[1];
        assert_eq!(
            first_translation,
            Vec3 {
                x: 4.0,
                y: 5.0,
                z: 6.0
            }
        );
        assert_eq!(cache.rotations[1], Quat::IDENTITY);

        manager.set_animation_id(1);
        manager.update(100.0);
        let _ = AnimationSkinner::from_animation_with_retention(&manager, &[], &mut cache);
        assert_eq!(cache.updated_bones(), vec![0, 1]);
        // Sequence 1 only keys rotation; the translation channel resets to
        // its default rather than retaining sequence 0 translation.
        assert_eq!(cache.translations[1], Vec3::ZERO);
        assert_eq!(cache.rotations[1], Quat::IDENTITY);
    }

    #[test]
    fn set_bone_flags_applies_client_mask_and_replaces_runtime_flags() {
        let bone_ids = [10, 20, -1];
        let mut node_flags = [0u32; 3];
        assert_eq!(
            apply_set_bone_flags(&bone_ids, &mut node_flags, 20, 0x4, 0x7),
            Some(1)
        );
        assert_eq!(node_flags, [0, 0x4, 0]);
        assert_eq!(
            apply_set_bone_flags(&bone_ids, &mut node_flags, 20, 0x1, 0x1),
            Some(1)
        );
        assert_eq!(node_flags, [0, 0x5, 0]);
        assert_eq!(
            apply_set_bone_flags(&bone_ids, &mut node_flags, 20, 0, 0x1),
            Some(1)
        );
        assert_eq!(node_flags, [0, 0x4, 0]);
        assert_eq!(
            apply_set_bone_flags(&bone_ids, &mut node_flags, -1, 0x2, 0x2),
            Some(0)
        );
        assert_eq!(node_flags, [0x2, 0x4, 0]);
        // Bone id -1 does not alias the literal -1 table entry: only the
        // client's special-case index zero path applies.
        assert_eq!(
            apply_set_bone_flags(&bone_ids, &mut node_flags, 99, 1, 1),
            None
        );
        assert_eq!(node_flags, [0x2, 0x4, 0]);
    }

    #[test]
    fn bone_post_pass_selects_eager_unmarked_bones_without_skipping() {
        use crate::animation::types::ResolvedTrack;
        let bones = vec![
            ResolvedBone {
                bone_id: 0,
                flags: 0x200,
                parent_bone: -1,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 1,
                flags: BONE_POST_UPDATE_FLAGS | 0x200,
                parent_bone: 0,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 2,
                flags: 0,
                parent_bone: 0,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
            ResolvedBone {
                bone_id: 3,
                flags: 0,
                parent_bone: 0,
                translation: ResolvedTrack::empty(),
                rotation: ResolvedTrack::empty(),
                scale: ResolvedTrack::empty(),
                pivot: Vec3::ZERO,
            },
        ];
        // Bone 0 is always selected while unmarked; flagged bone 1 is
        // selected while unmarked; node flags add bone 3; bone 2 is not.
        let node_flags = [0, 0, 0, BONE_POST_UPDATE_FLAGS];
        assert!(bone_post_pass_updates(0x200, 0, 0, 0));
        assert!(!bone_post_pass_updates(0x200, 0, 0, 1));
        assert!(bone_post_pass_updates(BONE_POST_UPDATE_FLAGS, 0, 1, 0));
        assert!(!bone_post_pass_updates(BONE_POST_UPDATE_FLAGS, 0, 1, 2));
        assert!(!bone_post_pass_updates(0x200, 0, 2, 0));
        assert!(bone_post_pass_updates(0, BONE_POST_UPDATE_FLAGS, 3, 0));
        assert_eq!(
            bone_post_pass_updated_bones(&bones, &node_flags, 0),
            vec![0, 1, 3]
        );
        assert_eq!(
            bone_post_pass_updated_bones(&bones, &node_flags, 0b1011),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn weighted_additive_track_formulas_match_client_track_weighting() {
        let translation = Vec3 {
            x: 4.0,
            y: -2.0,
            z: 6.0,
        };
        assert_eq!(
            super::weighted_additive_translation(translation, 0.0),
            Vec3::ZERO
        );
        assert_eq!(
            super::weighted_additive_translation(translation, 1.0),
            translation
        );
        let half_translation = super::weighted_additive_translation(translation, 0.5);
        assert!((half_translation.x - 2.0).abs() < 1e-6);
        assert!((half_translation.y + 1.0).abs() < 1e-6);
        assert!((half_translation.z - 3.0).abs() < 1e-6);

        let scale = Vec3 {
            x: 3.0,
            y: 0.5,
            z: 1.5,
        };
        let neutral_scale = super::weighted_additive_scale(scale, 0.0);
        assert_eq!(
            (neutral_scale.x, neutral_scale.y, neutral_scale.z),
            (1.0, 1.0, 1.0)
        );
        assert_eq!(super::weighted_additive_scale(scale, 1.0), scale);
        let half_scale = super::weighted_additive_scale(scale, 0.5);
        assert!((half_scale.x - 2.0).abs() < 1e-6);
        assert!((half_scale.y - 0.75).abs() < 1e-6);
        assert!((half_scale.z - 1.25).abs() < 1e-6);

        let half_angle = std::f32::consts::FRAC_PI_4;
        let rotation = Quat {
            x: 0.0,
            y: 0.0,
            z: half_angle.sin(),
            w: half_angle.cos(),
        };
        let neutral = super::weighted_additive_rotation(rotation, 0.0);
        assert!((neutral.w - 1.0).abs() < 1e-6 && neutral.z.abs() < 1e-6);
        let full = super::weighted_additive_rotation(rotation, 1.0);
        assert!((full.z - rotation.z).abs() < 1e-6 && (full.w - rotation.w).abs() < 1e-6);
        let half = super::weighted_additive_rotation(rotation, 0.5);
        let quarter_angle = half_angle * 0.5;
        assert!((half.z - quarter_angle.sin()).abs() < 1e-5);
        assert!((half.w - quarter_angle.cos()).abs() < 1e-5);
    }
}
