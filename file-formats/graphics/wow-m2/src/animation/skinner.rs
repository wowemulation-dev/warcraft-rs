//! CPU vertex skinning from a sampled M2 animation pose.

use super::bone_transform::{BoneTransformComputer, Mat4};
use super::types::{Quat, Vec3};
use super::manager::AnimationManager;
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

/// Skeletal skinning pose sampled from an [`AnimationManager`].
#[derive(Debug, Clone)]
pub struct AnimationSkinner {
    bone_transforms: Vec<Mat4>,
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
        if bones.is_empty() {
            return Self {
                bone_transforms: Vec::new(),
            };
        }

        let pivots: Vec<Vec3> = bones.iter().map(|bone| bone.pivot).collect();
        let parents: Vec<i16> = bones.iter().map(|bone| bone.parent_bone).collect();
        // Clear spherical/cylindrical billboard bits for CPU model-space
        // transforms; camera-facing rotation requires renderer view context.
        let flags: Vec<u32> = bones
            .iter()
            .map(|bone| bone.flags & !(0x08 | 0x10 | 0x20 | 0x40))
            .collect();
        let mut computer = BoneTransformComputer::new(&pivots, &parents, &flags);

        let translations: Vec<Vec3> = (0..bones.len())
            .map(|index| manager.get_bone_translation(index))
            .collect();
        let rotations: Vec<Quat> = (0..bones.len())
            .map(|index| manager.get_bone_rotation(index))
            .collect();
        let scales: Vec<Vec3> = (0..bones.len())
            .map(|index| manager.get_bone_scale(index))
            .collect();
        computer.update(&translations, &rotations, &scales);

        Self {
            bone_transforms: computer
                .bones()
                .iter()
                .map(|bone| bone.post_billboard_transform)
                .collect(),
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
        for weight in &mut weights {
            *weight /= weight_sum;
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
            normal.x += transformed_normal.x * weight;
            normal.y += transformed_normal.y * weight;
            normal.z += transformed_normal.z * weight;
            applied_weight += weight;
        }

        if applied_weight <= f32::EPSILON {
            return SkinnedVertex {
                position: original_position,
                normal: original_normal,
            };
        }

        position.x /= applied_weight;
        position.y /= applied_weight;
        position.z /= applied_weight;
        let normal_length =
            (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
        let normal = if normal_length > 1e-6 {
            C3Vector {
                x: normal.x / normal_length,
                y: normal.y / normal_length,
                z: normal.z / normal_length,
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
    fn preserves_vertices_without_bones() {
        let manager = AnimationManager::empty();
        let skinner = AnimationSkinner::from_animation(&manager);
        let vertex = test_vertex([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]);
        let skinned = skinner.skin_vertex(&vertex);
        assert_eq!(skinned.position, vertex.position);
        assert_eq!(skinned.normal, vertex.normal);
    }
}
