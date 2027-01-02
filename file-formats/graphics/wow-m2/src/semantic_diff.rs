//! Semantic comparison of parsed M2 models and skin profiles.

use crate::chunks::animation::{M2Animation, M2AnimationTrack};
use crate::model::M2Model;
use crate::skin::SkinFile;

fn same_debug<T: std::fmt::Debug>(left: &T, right: &T) -> bool {
    format!("{left:?}") == format!("{right:?}")
}

fn track_semantics_equal<T>(
    left: &crate::chunks::m2_track::M2Track<T>,
    right: &crate::chunks::m2_track::M2Track<T>,
) -> bool {
    let ranges_match = match (&left.ranges, &right.ranges) {
        (Some(left), Some(right)) => left.count == right.count,
        _ => true,
    };
    let counts_match = if left.ranges.is_some() && right.ranges.is_some() {
        left.timestamps.count == right.timestamps.count && left.values.count == right.values.count
    } else {
        // WotLK+ stores nested per-animation arrays; descriptors count
        // arrays rather than keyframes. Compare presence only.
        (left.timestamps.count > 0) == (right.timestamps.count > 0)
            && (left.values.count > 0) == (right.values.count > 0)
    };
    same_debug(
        &left.base.interpolation_type,
        &right.base.interpolation_type,
    ) && left.base.global_sequence == right.base.global_sequence
        && ranges_match
        && counts_match
}

fn bone_track_equal(
    left: &crate::chunks::m2_track::M2Track<crate::common::C3Vector>,
    right: &crate::chunks::m2_track::M2Track<crate::common::C3Vector>,
) -> bool {
    track_semantics_equal(left, right)
}

fn rotation_track_equal(
    left: &crate::chunks::m2_track::M2Track<crate::chunks::m2_track::M2CompQuat>,
    right: &crate::chunks::m2_track::M2Track<crate::chunks::m2_track::M2CompQuat>,
) -> bool {
    track_semantics_equal(left, right)
}

fn animation_track_equal<T: crate::common::M2Parse>(
    left: &M2AnimationTrack<T>,
    right: &M2AnimationTrack<T>,
) -> bool {
    same_debug(&left.interpolation_type, &right.interpolation_type)
        && left.global_sequence == right.global_sequence
        && (left.timestamps.count > 0) == (right.timestamps.count > 0)
        && (left.values.array.count > 0) == (right.values.array.count > 0)
}

fn animations_equal(left: &[M2Animation], right: &[M2Animation]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            let left_duration = match (left.start_timestamp, left.end_timestamp) {
                (start, Some(end)) => end.saturating_sub(start),
                (duration, None) => duration,
            };
            let right_duration = match (right.start_timestamp, right.end_timestamp) {
                (start, Some(end)) => end.saturating_sub(start),
                (duration, None) => duration,
            };
            left.animation_id == right.animation_id
                && left.sub_animation_id == right.sub_animation_id
                && left_duration == right_duration
                && left.movement_speed == right.movement_speed
                && left.flags == right.flags
                && left.frequency == right.frequency
                && left.padding == right.padding
                && left.replay == right.replay
                && left.blend_time == right.blend_time
                && left.minimum_extent == right.minimum_extent
                && left.maximum_extent == right.maximum_extent
                && left.extent_radius == right.extent_radius
                && left.next_animation == right.next_animation
                && left.aliasing == right.aliasing
        })
}

fn bones_equal(
    left: &[crate::chunks::bone::M2Bone],
    right: &[crate::chunks::bone::M2Bone],
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.bone_id == right.bone_id
                && same_debug(&left.flags, &right.flags)
                && left.parent_bone == right.parent_bone
                && left.submesh_id == right.submesh_id
                && left.unknown == right.unknown
                && left.pivot == right.pivot
                && bone_track_equal(&left.translation, &right.translation)
                && rotation_track_equal(&left.rotation, &right.rotation)
                && bone_track_equal(&left.scale, &right.scale)
        })
}

fn textures_equal(
    left: &[crate::chunks::texture::M2Texture],
    right: &[crate::chunks::texture::M2Texture],
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            same_debug(&left.texture_type, &right.texture_type)
                && same_debug(&left.flags, &right.flags)
                && same_debug(&left.filename.string.data, &right.filename.string.data)
        })
}

fn transparency_equal(
    left: &[crate::chunks::transparency_animation::M2TransparencyAnimation],
    right: &[crate::chunks::transparency_animation::M2TransparencyAnimation],
) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| animation_track_equal(&left.alpha.track, &right.alpha.track))
}

fn events_equal(
    left: &[crate::chunks::event::M2Event],
    right: &[crate::chunks::event::M2Event],
) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(left, right)| {
            left.identifier == right.identifier
                && left.data == right.data
                && left.bone_index == right.bone_index
                && left.unknown == right.unknown
                && left.position == right.position
                && left.interp_type == right.interp_type
                && left.global_sequence == right.global_sequence
                && left.ranges.count + left.times.count == right.ranges.count + right.times.count
        })
}

/// Skin profile comparison summary.
#[derive(Debug, Clone, Default)]
pub struct M2SkinSemanticDiff {
    pub source_profiles: usize,
    pub target_profiles: usize,
    pub profiles_compared: usize,
    pub profiles_differing: usize,
    pub indices_equal: bool,
    pub triangles_equal: bool,
    pub submeshes_equal: bool,
    pub batches_equal: bool,
}

impl M2SkinSemanticDiff {
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.source_profiles == self.target_profiles
            && self.profiles_compared == self.source_profiles
            && self.profiles_differing == 0
            && self.indices_equal
            && self.triangles_equal
            && self.submeshes_equal
            && self.batches_equal
    }
}

/// Summary of semantic differences between two M2 models.
#[derive(Debug, Clone)]
pub struct M2SemanticDiff {
    pub source_version: u32,
    pub target_version: u32,
    pub source_vertices: usize,
    pub target_vertices: usize,
    pub source_bones: usize,
    pub target_bones: usize,
    pub source_animations: usize,
    pub target_animations: usize,
    pub source_textures: usize,
    pub target_textures: usize,
    pub source_materials: usize,
    pub target_materials: usize,
    pub vertices_equal: bool,
    pub bones_equal: bool,
    pub animations_equal: bool,
    pub global_sequences_equal: bool,
    pub animation_lookup_equal: bool,
    pub key_bone_lookup_equal: bool,
    pub textures_equal: bool,
    pub materials_equal: bool,
    pub texture_animations_equal: bool,
    pub color_animations_equal: bool,
    pub transparency_animations_equal: bool,
    pub events_equal: bool,
    pub attachments_equal: bool,
    pub cameras_equal: bool,
    pub lights_equal: bool,
    pub particles_equal: bool,
    pub ribbons_equal: bool,
    pub skins: M2SkinSemanticDiff,
}

impl M2SemanticDiff {
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.vertices_equal
            && self.bones_equal
            && self.animations_equal
            && self.global_sequences_equal
            && self.animation_lookup_equal
            && self.key_bone_lookup_equal
            && self.textures_equal
            && self.materials_equal
            && self.texture_animations_equal
            && self.color_animations_equal
            && self.transparency_animations_equal
            && self.events_equal
            && self.attachments_equal
            && self.cameras_equal
            && self.lights_equal
            && self.particles_equal
            && self.ribbons_equal
            && self.skins.content_fields_preserved()
    }

    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
    }
}

fn compare_skins(source: &[SkinFile], target: &[SkinFile]) -> M2SkinSemanticDiff {
    let profiles_compared = source.len().min(target.len());
    let mut profiles_differing = 0usize;
    let mut indices_equal = source.len() == target.len();
    let mut triangles_equal = source.len() == target.len();
    let mut submeshes_equal = source.len() == target.len();
    let mut batches_equal = source.len() == target.len();
    for (left, right) in source.iter().zip(target.iter()) {
        let indices = left.indices() == right.indices();
        let triangles = left.triangles() == right.triangles();
        let submeshes = same_debug(left.submeshes(), right.submeshes());
        let batches = same_debug(left.batches(), right.batches());
        if !(indices && triangles && submeshes && batches) {
            profiles_differing += 1;
        }
        indices_equal &= indices;
        triangles_equal &= triangles;
        submeshes_equal &= submeshes;
        batches_equal &= batches;
    }
    M2SkinSemanticDiff {
        source_profiles: source.len(),
        target_profiles: target.len(),
        profiles_compared,
        profiles_differing,
        indices_equal,
        triangles_equal,
        submeshes_equal,
        batches_equal,
    }
}

/// Compare two parsed M2 models and their skin profiles.
#[must_use]
pub fn compare_m2(
    source: &M2Model,
    target: &M2Model,
    source_skins: &[SkinFile],
    target_skins: &[SkinFile],
) -> M2SemanticDiff {
    M2SemanticDiff {
        source_version: source.header.version,
        target_version: target.header.version,
        source_vertices: source.vertices.len(),
        target_vertices: target.vertices.len(),
        source_bones: source.bones.len(),
        target_bones: target.bones.len(),
        source_animations: source.animations.len(),
        target_animations: target.animations.len(),
        source_textures: source.textures.len(),
        target_textures: target.textures.len(),
        source_materials: source.materials.len(),
        target_materials: target.materials.len(),
        vertices_equal: same_debug(&source.vertices, &target.vertices),
        bones_equal: bones_equal(&source.bones, &target.bones),
        animations_equal: animations_equal(&source.animations, &target.animations),
        global_sequences_equal: source.global_sequences == target.global_sequences,
        animation_lookup_equal: source.animation_lookup == target.animation_lookup,
        key_bone_lookup_equal: source.key_bone_lookup == target.key_bone_lookup,
        textures_equal: textures_equal(&source.textures, &target.textures),
        materials_equal: same_debug(&source.materials, &target.materials),
        texture_animations_equal: same_debug(
            &source.texture_animations,
            &target.texture_animations,
        ),
        color_animations_equal: same_debug(&source.color_animations, &target.color_animations),
        transparency_animations_equal: transparency_equal(
            &source.transparency_animations,
            &target.transparency_animations,
        ),
        events_equal: events_equal(&source.events, &target.events),
        attachments_equal: same_debug(&source.attachments, &target.attachments),
        cameras_equal: same_debug(&source.cameras, &target.cameras),
        lights_equal: same_debug(&source.lights, &target.lights),
        particles_equal: same_debug(&source.particle_emitters, &target.particle_emitters),
        ribbons_equal: same_debug(&source.ribbon_emitters, &target.ribbon_emitters),
        skins: compare_skins(source_skins, target_skins),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_skin_lists_compare_preserved() {
        let skins = compare_skins(&[], &[]);
        assert!(skins.content_fields_preserved());
        assert_eq!(skins.profiles_compared, 0);
    }
}
