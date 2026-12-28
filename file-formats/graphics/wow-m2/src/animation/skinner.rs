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
        let bones = manager.bones();
        let translations: Vec<Vec3> = (0..bones.len())
            .map(|index| manager.get_bone_translation(index))
            .collect();
        let rotations: Vec<Quat> = (0..bones.len())
            .map(|index| manager.get_bone_rotation(index))
            .collect();
        let scales: Vec<Vec3> = (0..bones.len())
            .map(|index| manager.get_bone_scale(index))
            .collect();
        Self::from_bone_values(bones, &translations, &rotations, &scales)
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
        let weight = weight.clamp(0.0, 1.0);
        Self::from_weighted_animations(&[(from, 1.0 - weight), (to, weight)])
            .unwrap_or_else(|| Self::from_animation(from))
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
        let first = weighted.first()?.0;
        let bones = first.bones();
        if weighted
            .iter()
            .any(|(manager, _)| manager.bones().len() != bones.len())
        {
            return Some(Self::from_animation(first));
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
            return Some(Self::from_animation(first));
        }
        if samples.len() == 1 {
            return Some(Self::from_animation(samples[0].0));
        }
        let total_weight: f32 = samples.iter().map(|(_, weight)| *weight).sum();
        if total_weight <= f32::EPSILON {
            return Some(Self::from_animation(first));
        }
        let mut translations = vec![Vec3::ZERO; bones.len()];
        let mut scales = vec![Vec3::ZERO; bones.len()];
        let mut rotations = vec![Quat::IDENTITY; bones.len()];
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
            bones,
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
}
