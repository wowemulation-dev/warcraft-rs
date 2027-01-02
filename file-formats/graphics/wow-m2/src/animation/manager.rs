//! Animation state machine for M2 models
//!
//! The AnimationManager tracks animation playback state and provides
//! interpolated values for bones, textures, colors, and other animated properties.

use super::interpolation::interpolate_with_blend;
use super::state::{AnimationState, LcgRng};
use super::types::{Lerp, Quat, ResolvedTrack, Vec3};
use crate::anim::AnimFile;
use crate::chunks::animation::M2AnimationBlock;
use crate::chunks::color_animation::M2Color;
use crate::chunks::light::M2LightType;
use crate::chunks::m2_track_resolver::M2TrackResolver;
use crate::chunks::texture_transform::C4Quaternion;
use crate::common::M2Parse;
use crate::io_ext::ReadExt;
use std::io::{Read, Seek, SeekFrom};

/// Animation sequence data (resolved from M2Sequence)
#[derive(Debug, Clone)]
pub struct AnimSequence {
    /// Animation ID (e.g., 0=Stand, 4=Walk, 5=Run)
    pub id: u16,
    /// Sub-animation ID for variations
    pub sub_id: u16,
    /// Duration in milliseconds
    pub duration: u32,
    /// Movement speed
    pub movement_speed: f32,
    /// Flags
    pub flags: u32,
    /// Probability weight for variation selection
    pub frequency: u16,
    /// Minimum repeat count
    pub replay_min: u32,
    /// Maximum repeat count
    pub replay_max: u32,
    /// Blend time for transitions (milliseconds)
    pub blend_time: u32,
    /// Index of next variation (-1 if none)
    pub variation_next: i16,
    /// Index of aliased animation
    pub alias_next: u16,
    /// Offset added to sequence-local playback time before sampling tracks.
    /// Pre-WotLK tracks store timestamps on an absolute timeline, so this is
    /// the sequence start timestamp; WotLK+ tracks start at zero.
    pub timeline_offset: u32,
}

impl AnimSequence {
    /// Calculate number of repeats for this animation
    pub fn calculate_repeats(&self, rng: &mut LcgRng) -> i32 {
        if self.replay_max <= self.replay_min {
            return self.replay_min as i32;
        }
        let range = (self.replay_max - self.replay_min) as f32;
        self.replay_min as i32 + (range * rng.next_f32()) as i32
    }

    /// Check if this is an alias (references another animation)
    pub fn is_alias(&self) -> bool {
        (self.flags & 0x40) != 0 && (self.flags & 0x20) == 0
    }
}

/// Resolved bone animation data
#[derive(Debug, Clone)]
pub struct ResolvedBone {
    /// Bone ID
    pub bone_id: i32,
    /// Bone flags
    pub flags: u32,
    /// Parent bone index (-1 if root)
    pub parent_bone: i16,
    /// Translation animation track
    pub translation: ResolvedTrack<Vec3>,
    /// Rotation animation track (quaternion)
    pub rotation: ResolvedTrack<Quat>,
    /// Scale animation track
    pub scale: ResolvedTrack<Vec3>,
    /// Pivot point
    pub pivot: Vec3,
}

/// Resolved UV texture animation tracks
#[derive(Debug, Clone)]
pub struct ResolvedTextureAnimation {
    /// UV translation keyframes
    pub translation: ResolvedTrack<Vec3>,
    /// UV rotation keyframes
    pub rotation: ResolvedTrack<Quat>,
    /// UV scaling keyframes
    pub scaling: ResolvedTrack<Vec3>,
}

/// Resolved color animation tracks
#[derive(Debug, Clone)]
pub struct ResolvedColorAnimation {
    /// RGB color keyframes
    pub color: ResolvedTrack<M2Color>,
    /// Alpha keyframes normalized to 0..1
    pub alpha: ResolvedTrack<f32>,
}

/// Resolved texture transparency animation
#[derive(Debug, Clone)]
pub struct ResolvedTransparencyAnimation {
    /// Alpha keyframes normalized to 0..1
    pub alpha: ResolvedTrack<f32>,
}

/// Resolved ribbon emitter animation tracks
#[derive(Debug, Clone)]
pub struct ResolvedRibbon {
    /// Ribbon emitter ID
    pub ribbon_id: u32,
    /// Attached bone index
    pub bone_index: u32,
    /// Emitter position relative to the bone
    pub position: Vec3,
    /// Ribbon color keyframes
    pub color: ResolvedTrack<M2Color>,
    /// Ribbon alpha keyframes
    pub alpha: ResolvedTrack<f32>,
    /// Height above keyframes
    pub height_above: ResolvedTrack<f32>,
    /// Height below keyframes
    pub height_below: ResolvedTrack<f32>,
    /// Flipbook texture slot keyframes
    pub texture_slot: ResolvedTrack<u16>,
    /// Visibility keyframes normalized to 0..1
    pub visibility: ResolvedTrack<f32>,
    /// Edges per second
    pub edges_per_second: f32,
    /// Edge lifetime in seconds
    pub edge_lifetime: f32,
    /// Gravity
    pub gravity: f32,
    /// Texture rows
    pub texture_rows: u16,
    /// Texture columns
    pub texture_cols: u16,
}

/// Resolved light animation tracks
#[derive(Debug, Clone)]
pub struct ResolvedLight {
    /// Light type
    pub light_type: M2LightType,
    /// Attached bone index
    pub bone_index: u16,
    /// Light position
    pub position: Vec3,
    /// Ambient color keyframes
    pub ambient_color: ResolvedTrack<M2Color>,
    /// Ambient intensity keyframes
    pub ambient_intensity: ResolvedTrack<f32>,
    /// Diffuse color keyframes
    pub diffuse_color: ResolvedTrack<M2Color>,
    /// Diffuse intensity keyframes
    pub diffuse_intensity: ResolvedTrack<f32>,
    /// Attenuation start keyframes
    pub attenuation_start: ResolvedTrack<f32>,
    /// Attenuation end keyframes
    pub attenuation_end: ResolvedTrack<f32>,
    /// Visibility keyframes
    pub visibility: ResolvedTrack<f32>,
}

/// M2 Animation Manager
///
/// Manages animation state and provides interpolated values for animated properties.
/// Modeled after noclip.website's WowM2AnimationManager.
#[derive(Debug, Clone)]
pub struct AnimationManager {
    /// Global sequence durations (milliseconds)
    global_sequence_durations: Vec<u32>,
    /// Current time for each global sequence
    global_sequence_times: Vec<f64>,
    /// Animation sequences
    sequences: Vec<AnimSequence>,
    /// Resolved bone data with animation tracks
    bones: Vec<ResolvedBone>,
    /// Resolved texture UV animation tracks
    texture_animations: Vec<ResolvedTextureAnimation>,
    /// Resolved color animation tracks
    color_animations: Vec<ResolvedColorAnimation>,
    /// Resolved transparency animation tracks
    transparency_animations: Vec<ResolvedTransparencyAnimation>,
    /// Resolved ribbon emitter animation tracks
    ribbons: Vec<ResolvedRibbon>,
    /// Resolved light animation tracks
    lights: Vec<ResolvedLight>,
    /// Current animation state
    current_animation: AnimationState,
    /// Next animation state (for blending)
    next_animation: AnimationState,
    /// Blend factor between current and next (1.0 = current only)
    blend_factor: f32,
    /// Random number generator for variation selection
    rng: LcgRng,
}

impl AnimationManager {
    /// Create a new AnimationManager
    ///
    /// # Arguments
    /// * `global_sequence_durations` - Durations of global sequences
    /// * `sequences` - Animation sequence definitions
    /// * `bones` - Resolved bone animation data
    pub fn new(
        global_sequence_durations: Vec<u32>,
        sequences: Vec<AnimSequence>,
        bones: Vec<ResolvedBone>,
    ) -> Self {
        let global_sequence_times = vec![0.0; global_sequence_durations.len()];

        // Find "Stand" animation (ID 0) as default
        let stand_index = sequences.iter().position(|s| s.id == 0);

        let mut rng = LcgRng::default();
        let mut current_animation = AnimationState::new(stand_index);

        // Set initial repeat count
        if let Some(idx) = stand_index {
            current_animation.repeat_times = sequences[idx].calculate_repeats(&mut rng);
        }

        Self {
            global_sequence_durations,
            global_sequence_times,
            sequences,
            bones,
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            ribbons: Vec::new(),
            lights: Vec::new(),
            current_animation,
            next_animation: AnimationState::none(),
            blend_factor: 1.0,
            rng,
        }
    }

    /// Create an empty AnimationManager (no animations)
    pub fn empty() -> Self {
        Self {
            global_sequence_durations: Vec::new(),
            global_sequence_times: Vec::new(),
            sequences: Vec::new(),
            bones: Vec::new(),
            texture_animations: Vec::new(),
            color_animations: Vec::new(),
            transparency_animations: Vec::new(),
            ribbons: Vec::new(),
            lights: Vec::new(),
            current_animation: AnimationState::none(),
            next_animation: AnimationState::none(),
            blend_factor: 1.0,
            rng: LcgRng::default(),
        }
    }

    /// Update animation state by the given delta time (milliseconds)
    pub fn update(&mut self, delta_time_ms: f64) {
        // Update current animation time
        self.current_animation.animation_time += delta_time_ms;

        // Update global sequence times
        for (i, time) in self.global_sequence_times.iter_mut().enumerate() {
            *time += delta_time_ms;
            if self.global_sequence_durations[i] > 0 {
                *time %= self.global_sequence_durations[i] as f64;
            }
        }

        // Handle animation transitions
        self.update_animation_transitions();
    }

    /// Handle animation looping and transitions
    fn update_animation_transitions(&mut self) {
        let Some(current_idx) = self.current_animation.animation_index else {
            return;
        };

        if current_idx >= self.sequences.len() {
            return;
        }

        let main_variation = &self.sequences[self.current_animation.main_variation_index];

        // Select next animation if needed
        if self.next_animation.animation_index.is_none()
            && main_variation.variation_next > -1
            && self.current_animation.repeat_times <= 0
        {
            self.select_next_variation();
        } else if self.current_animation.repeat_times > 0 {
            // Setup repeat of current animation
            self.next_animation = self.current_animation.clone();
            self.next_animation.repeat_times -= 1;
        }

        // Calculate blend factor
        let current_seq = &self.sequences[current_idx];
        let time_left = current_seq.duration as f64 - self.current_animation.animation_time;

        if let Some(next_idx) = self.next_animation.animation_index {
            let next_seq = &self.sequences[next_idx];
            let blend_time = next_seq.blend_time as f64;

            if blend_time > 0.0 && time_left < blend_time {
                self.next_animation.animation_time =
                    (blend_time - time_left) % next_seq.duration as f64;
                self.blend_factor = (time_left / blend_time) as f32;
            } else {
                self.blend_factor = 1.0;
            }
        }

        // Handle animation completion
        if self.current_animation.animation_time >= current_seq.duration as f64 {
            self.current_animation.repeat_times -= 1;

            if let Some(next_idx) = self.next_animation.animation_index {
                // Resolve aliases
                let resolved_idx = self.resolve_alias(next_idx);
                self.next_animation.animation_index = Some(resolved_idx);

                // Swap to next animation
                self.current_animation = self.next_animation.clone();
                self.next_animation = AnimationState::none();
                self.blend_factor = 1.0;
            } else if current_seq.duration > 0 {
                // Loop current animation
                self.current_animation.animation_time %= current_seq.duration as f64;
            }
        }
    }

    /// Select next variation based on frequency weights
    fn select_next_variation(&mut self) {
        let main_idx = self.current_animation.main_variation_index;
        let probability = (self.rng.next_f32() * 0x7fff as f32) as u16;

        let mut calc_prob = 0u16;
        let mut next_index = main_idx;

        loop {
            let seq = &self.sequences[next_index];
            calc_prob = calc_prob.saturating_add(seq.frequency);

            if calc_prob >= probability || seq.variation_next < 0 {
                break;
            }

            let potential_next = seq.variation_next as usize;
            if potential_next >= self.sequences.len() {
                break;
            }

            // Skip current animation in probability calculation
            if Some(potential_next) != self.current_animation.animation_index {
                next_index = potential_next;
            } else if seq.variation_next >= 0 {
                next_index = seq.variation_next as usize;
            }
        }

        self.next_animation.animation_index = Some(next_index);
        self.next_animation.animation_time = 0.0;
        self.next_animation.main_variation_index = main_idx;
        self.next_animation.repeat_times =
            self.sequences[next_index].calculate_repeats(&mut self.rng);
    }

    /// Resolve animation alias chain
    fn resolve_alias(&self, index: usize) -> usize {
        let mut current = index;
        let mut iterations = 0;

        while iterations < 100 {
            // Safety limit
            if current >= self.sequences.len() {
                return index;
            }

            let seq = &self.sequences[current];
            if !seq.is_alias() {
                return current;
            }

            current = seq.alias_next as usize;
            iterations += 1;
        }

        index
    }

    /// Set the current animation by ID
    pub fn set_animation_id(&mut self, id: u16) {
        let index = self.sequences.iter().position(|s| s.id == id);

        if let Some(idx) = index {
            self.current_animation = AnimationState::new(Some(idx));
            self.current_animation.repeat_times =
                self.sequences[idx].calculate_repeats(&mut self.rng);
            self.next_animation = AnimationState::none();
            self.blend_factor = 1.0;
        }
    }

    /// Set the current animation by index
    pub fn set_animation_index(&mut self, index: usize) {
        if index < self.sequences.len() {
            self.current_animation = AnimationState::new(Some(index));
            self.current_animation.repeat_times =
                self.sequences[index].calculate_repeats(&mut self.rng);
            self.next_animation = AnimationState::none();
            self.blend_factor = 1.0;
        }
    }

    /// Overlay a legacy external `.anim` file onto one sequence.
    ///
    /// Cataclysm-era models store some bone animation tracks in separate
    /// `<model><anim_id>-<sub_id>.anim` files. The owning M2 still contains
    /// the per-sequence track descriptors; [`AnimFile::parse_legacy_with_model`]
    /// resolves them against the `.anim` payload. This method installs the
    /// decoded bone keyframes for `sequence_index` so animation sampling uses
    /// the external data instead of the empty inline tracks.
    pub fn apply_external_animation(
        &mut self,
        model: &crate::M2Model,
        sequence_index: usize,
        animation: &AnimFile,
    ) -> crate::Result<()> {
        if sequence_index >= self.sequences.len() {
            return Err(crate::M2Error::ValidationError(format!(
                "Sequence index {sequence_index} out of range (model has {} sequences)",
                self.sequences.len()
            )));
        }
        if !animation.is_legacy_format() {
            return Err(crate::M2Error::ValidationError(
                "only legacy external .anim files can overlay M2 bone tracks".to_string(),
            ));
        }
        let section = animation.sections.first().ok_or_else(|| {
            crate::M2Error::ValidationError(
                "legacy .anim file has no decoded animation section".to_string(),
            )
        })?;
        if model.bones.len() != self.bones.len() {
            return Err(crate::M2Error::ValidationError(
                "external animation bone count does not match model skeleton".to_string(),
            ));
        }
        fn ensure_sequence<T>(
            timestamps: &mut Vec<Vec<u32>>,
            values: &mut Vec<Vec<T>>,
            len: usize,
        ) {
            timestamps.resize_with(len, Vec::new);
            values.resize_with(len, Vec::new);
        }
        for (index, bone) in self.bones.iter_mut().enumerate() {
            let source = section.bone_animations.get(index);
            ensure_sequence(
                &mut bone.translation.timestamps,
                &mut bone.translation.values,
                sequence_index + 1,
            );
            ensure_sequence(
                &mut bone.rotation.timestamps,
                &mut bone.rotation.values,
                sequence_index + 1,
            );
            ensure_sequence(
                &mut bone.scale.timestamps,
                &mut bone.scale.values,
                sequence_index + 1,
            );
            let (translation_times, translation_values) = source
                .and_then(|bone| bone.translation.as_ref())
                .map(|track| {
                    (
                        track.timestamps.clone(),
                        track
                            .translations
                            .iter()
                            .map(|v| Vec3::new(v.x, v.y, v.z))
                            .collect(),
                    )
                })
                .unwrap_or_default();
            bone.translation.timestamps[sequence_index] = translation_times;
            bone.translation.values[sequence_index] = translation_values;
            let (rotation_times, rotation_values) = source
                .and_then(|bone| bone.rotation.as_ref())
                .map(|track| {
                    (
                        track.timestamps.clone(),
                        track
                            .rotations
                            .iter()
                            .map(|q| Quat::new(q.x, q.y, q.z, q.w).normalize())
                            .collect(),
                    )
                })
                .unwrap_or_default();
            bone.rotation.timestamps[sequence_index] = rotation_times;
            bone.rotation.values[sequence_index] = rotation_values;
            let (scale_times, scale_values) = source
                .and_then(|bone| bone.scaling.as_ref())
                .map(|track| {
                    (
                        track.timestamps.clone(),
                        track
                            .scalings
                            .iter()
                            .map(|v| Vec3::new(v.x, v.y, v.z))
                            .collect(),
                    )
                })
                .unwrap_or_default();
            bone.scale.timestamps[sequence_index] = scale_times;
            bone.scale.values[sequence_index] = scale_values;
        }
        Ok(())
    }

    /// Get available animation IDs
    pub fn get_animation_ids(&self) -> Vec<u16> {
        self.sequences.iter().map(|s| s.id).collect()
    }

    /// Get current animation time (milliseconds)
    pub fn current_time(&self) -> f64 {
        self.current_animation.animation_time
    }

    /// Get current animation index
    pub fn current_animation_index(&self) -> Option<usize> {
        self.current_animation.animation_index
    }

    /// Get number of bones
    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }

    /// Get number of sequences
    pub fn sequence_count(&self) -> usize {
        self.sequences.len()
    }

    /// Get interpolated value from a track with current animation blending
    pub fn get_current_value<T: Lerp + Clone + Default>(&self, track: &ResolvedTrack<T>) -> T {
        self.get_current_value_with_default(track, T::default())
    }

    /// Get interpolated value with a custom default
    pub fn get_current_value_with_default<T: Lerp + Clone>(
        &self,
        track: &ResolvedTrack<T>,
        default: T,
    ) -> T {
        let Some(current_idx) = self.current_animation.animation_index else {
            return default;
        };

        let track_offset = |idx: usize| -> f64 {
            if track.uses_global_sequence() {
                0.0
            } else {
                self.sequences
                    .get(idx)
                    .map(|sequence| sequence.timeline_offset as f64)
                    .unwrap_or(0.0)
            }
        };
        let current_time = self.current_animation.animation_time + track_offset(current_idx);
        let next_time = self
            .next_animation
            .animation_index
            .map(|idx| (idx, self.next_animation.animation_time + track_offset(idx)));

        interpolate_with_blend(
            track,
            current_idx,
            current_time,
            next_time.map(|(idx, _)| idx),
            next_time.map(|(_, time)| time).unwrap_or(0.0),
            self.blend_factor,
            &self.global_sequence_times,
            default,
        )
    }

    /// Get bone translation for the given bone index
    pub fn get_bone_translation(&self, bone_index: usize) -> Vec3 {
        if bone_index >= self.bones.len() {
            return Vec3::ZERO;
        }
        self.get_current_value_with_default(&self.bones[bone_index].translation, Vec3::ZERO)
    }

    /// Get bone rotation for the given bone index
    pub fn get_bone_rotation(&self, bone_index: usize) -> Quat {
        if bone_index >= self.bones.len() {
            return Quat::IDENTITY;
        }
        self.get_current_value_with_default(&self.bones[bone_index].rotation, Quat::IDENTITY)
    }

    /// Get bone scale for the given bone index
    pub fn get_bone_scale(&self, bone_index: usize) -> Vec3 {
        if bone_index >= self.bones.len() {
            return Vec3::ONE;
        }
        self.get_current_value_with_default(&self.bones[bone_index].scale, Vec3::ONE)
    }

    /// Per-channel track activity `(translation, rotation, scale)` for the
    /// current (and optional next blend) animation state.
    #[must_use]
    pub fn bone_active_tracks(&self, bone_index: usize) -> (bool, bool, bool) {
        let Some(current_index) = self.current_animation.animation_index else {
            return (false, false, false);
        };
        let Some(bone) = self.bones.get(bone_index) else {
            return (false, false, false);
        };
        let next_index = self.next_animation.animation_index;
        let track_active = |timestamps: &[Vec<u32>], global: bool| {
            let slot_for = |index: usize| if global { 0 } else { index };
            let current_has = timestamps
                .get(slot_for(current_index))
                .is_some_and(|stamps| !stamps.is_empty());
            if current_has {
                return true;
            }
            next_index.is_some_and(|next| {
                timestamps
                    .get(slot_for(next))
                    .is_some_and(|stamps| !stamps.is_empty())
            })
        };
        (
            track_active(
                &bone.translation.timestamps,
                bone.translation.uses_global_sequence(),
            ),
            track_active(
                &bone.rotation.timestamps,
                bone.rotation.uses_global_sequence(),
            ),
            track_active(&bone.scale.timestamps, bone.scale.uses_global_sequence()),
        )
    }

    /// Whether the current animation state references any keyed track for this
    /// bone. Tracks with global sequence indices use slot zero.
    #[must_use]
    pub fn bone_has_active_track(&self, bone_index: usize) -> bool {
        let (translation, rotation, scale) = self.bone_active_tracks(bone_index);
        translation || rotation || scale
    }

    /// Get bone data (for computing transforms)
    pub fn bones(&self) -> &[ResolvedBone] {
        &self.bones
    }

    /// Get sequences
    pub fn sequences(&self) -> &[AnimSequence] {
        &self.sequences
    }

    /// Get global sequence times
    pub fn global_times(&self) -> &[f64] {
        &self.global_sequence_times
    }

    /// Get blend factor
    pub fn blend_factor(&self) -> f32 {
        self.blend_factor
    }

    /// Number of resolved texture animations
    pub fn texture_animation_count(&self) -> usize {
        self.texture_animations.len()
    }

    /// Number of resolved color animations
    pub fn color_animation_count(&self) -> usize {
        self.color_animations.len()
    }

    /// Number of resolved transparency animations
    pub fn transparency_animation_count(&self) -> usize {
        self.transparency_animations.len()
    }

    /// Number of resolved ribbons
    pub fn ribbon_count(&self) -> usize {
        self.ribbons.len()
    }

    /// Number of resolved lights
    pub fn light_count(&self) -> usize {
        self.lights.len()
    }

    /// Resolved texture animations
    pub fn texture_animations(&self) -> &[ResolvedTextureAnimation] {
        &self.texture_animations
    }

    /// Resolved color animations
    pub fn color_animations(&self) -> &[ResolvedColorAnimation] {
        &self.color_animations
    }

    /// Resolved transparency animations
    pub fn transparency_animations(&self) -> &[ResolvedTransparencyAnimation] {
        &self.transparency_animations
    }

    /// Resolved ribbons
    pub fn ribbons(&self) -> &[ResolvedRibbon] {
        &self.ribbons
    }

    /// Resolved lights
    pub fn lights(&self) -> &[ResolvedLight] {
        &self.lights
    }

    /// Get interpolated texture UV translation
    pub fn get_texture_translation(&self, index: usize) -> Vec3 {
        self.texture_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.translation, Vec3::ZERO))
            .unwrap_or(Vec3::ZERO)
    }

    /// Get interpolated texture UV rotation
    pub fn get_texture_rotation(&self, index: usize) -> Quat {
        self.texture_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.rotation, Quat::IDENTITY))
            .unwrap_or(Quat::IDENTITY)
    }

    /// Get interpolated texture UV scaling
    pub fn get_texture_scaling(&self, index: usize) -> Vec3 {
        self.texture_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.scaling, Vec3::ONE))
            .unwrap_or(Vec3::ONE)
    }

    /// Get interpolated color animation RGB
    pub fn get_color(&self, index: usize) -> M2Color {
        self.color_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.color, M2Color::white()))
            .unwrap_or_default()
    }

    /// Get interpolated color animation alpha (0..1)
    pub fn get_color_alpha(&self, index: usize) -> f32 {
        self.color_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.alpha, 1.0))
            .unwrap_or(1.0)
    }

    /// Get interpolated transparency alpha
    pub fn get_transparency_alpha(&self, index: usize) -> f32 {
        self.transparency_animations
            .get(index)
            .map(|anim| self.get_current_value_with_default(&anim.alpha, 1.0))
            .unwrap_or(1.0)
    }

    /// Get interpolated ribbon color
    pub fn get_ribbon_color(&self, index: usize) -> M2Color {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.color, M2Color::white()))
            .unwrap_or_default()
    }

    /// Get interpolated ribbon alpha
    pub fn get_ribbon_alpha(&self, index: usize) -> f32 {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.alpha, 1.0))
            .unwrap_or(1.0)
    }

    /// Get interpolated ribbon height above
    pub fn get_ribbon_height_above(&self, index: usize) -> f32 {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.height_above, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated ribbon height below
    pub fn get_ribbon_height_below(&self, index: usize) -> f32 {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.height_below, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated ribbon texture slot
    pub fn get_ribbon_texture_slot(&self, index: usize) -> u16 {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.texture_slot, 0))
            .unwrap_or(0)
    }

    /// Get interpolated ribbon visibility
    pub fn get_ribbon_visibility(&self, index: usize) -> f32 {
        self.ribbons
            .get(index)
            .map(|ribbon| self.get_current_value_with_default(&ribbon.visibility, 1.0))
            .unwrap_or(1.0)
    }

    /// Get interpolated light ambient color
    pub fn get_light_ambient_color(&self, index: usize) -> M2Color {
        self.lights
            .get(index)
            .map(|light| {
                self.get_current_value_with_default(&light.ambient_color, M2Color::white())
            })
            .unwrap_or_default()
    }

    /// Get interpolated light ambient intensity
    pub fn get_light_ambient_intensity(&self, index: usize) -> f32 {
        self.lights
            .get(index)
            .map(|light| self.get_current_value_with_default(&light.ambient_intensity, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated light diffuse color
    pub fn get_light_diffuse_color(&self, index: usize) -> M2Color {
        self.lights
            .get(index)
            .map(|light| {
                self.get_current_value_with_default(&light.diffuse_color, M2Color::white())
            })
            .unwrap_or_default()
    }

    /// Get interpolated light diffuse intensity
    pub fn get_light_diffuse_intensity(&self, index: usize) -> f32 {
        self.lights
            .get(index)
            .map(|light| self.get_current_value_with_default(&light.diffuse_intensity, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated light attenuation start
    pub fn get_light_attenuation_start(&self, index: usize) -> f32 {
        self.lights
            .get(index)
            .map(|light| self.get_current_value_with_default(&light.attenuation_start, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated light attenuation end
    pub fn get_light_attenuation_end(&self, index: usize) -> f32 {
        self.lights
            .get(index)
            .map(|light| self.get_current_value_with_default(&light.attenuation_end, 0.0))
            .unwrap_or(0.0)
    }

    /// Get interpolated light visibility
    pub fn get_light_visibility(&self, index: usize) -> f32 {
        self.lights
            .get(index)
            .map(|light| self.get_current_value_with_default(&light.visibility, 1.0))
            .unwrap_or(1.0)
    }
}

/// Builder for creating AnimationManager from M2Model data
pub struct AnimationManagerBuilder;

impl AnimationManagerBuilder {
    /// Create an AnimationManager from M2Model data
    ///
    /// This resolves all bone animation tracks from the raw M2 data and creates
    /// a fully functional animation manager ready for playback.
    ///
    /// # Arguments
    /// * `model` - The parsed M2 model
    /// * `data` - The raw M2 file bytes (needed to resolve animation data offsets)
    ///
    /// # Returns
    /// An AnimationManager ready for animation playback, or an error if resolution fails
    ///
    /// # Example
    /// ```rust,ignore
    /// use wow_m2::{M2Model, animation::AnimationManagerBuilder};
    ///
    /// let data = std::fs::read("model.m2")?;
    /// let model = M2Model::parse(&mut std::io::Cursor::new(&data))?;
    /// let manager = AnimationManagerBuilder::from_model(&model, &data)?;
    ///
    /// // Update animation each frame
    /// manager.update(delta_time_ms);
    /// let translation = manager.get_bone_translation(0);
    /// ```
    pub fn from_model(model: &crate::M2Model, data: &[u8]) -> crate::Result<AnimationManager> {
        use std::io::Cursor;

        // Extract global sequence durations
        let global_sequence_durations: Vec<u32> = model.global_sequences.to_vec();

        // Convert M2Animation to AnimSequence
        let sequences: Vec<AnimSequence> = model
            .animations
            .iter()
            .map(|seq| {
                // Duration calculation differs by version:
                // - Classic: end_timestamp - start_timestamp
                // - BC+: start_timestamp IS the duration
                let duration = seq
                    .end_timestamp
                    .map(|end| end.saturating_sub(seq.start_timestamp))
                    .unwrap_or(seq.start_timestamp);

                // Replay range (u32 repeat bounds)
                let (replay_min, replay_max) =
                    seq.replay.map(|r| (r.minimum, r.maximum)).unwrap_or((0, 0));

                AnimSequence {
                    id: seq.animation_id,
                    sub_id: seq.sub_animation_id,
                    duration,
                    movement_speed: seq.movement_speed,
                    flags: seq.flags,
                    frequency: seq.frequency as u16,
                    replay_min,
                    replay_max,
                    blend_time: seq.blend_time,
                    variation_next: seq.next_animation.unwrap_or(-1),
                    alias_next: seq.aliasing.unwrap_or(0),
                    timeline_offset: if seq.end_timestamp.is_some() {
                        seq.start_timestamp
                    } else {
                        0
                    },
                }
            })
            .collect();

        let num_sequences = sequences.len();

        // Resolve bone animation data
        let mut cursor = Cursor::new(data);
        let mut bones = Vec::with_capacity(model.bones.len());

        for bone in &model.bones {
            // Resolve translation track
            let translation = Self::resolve_vec3_track(
                &bone.translation,
                &mut cursor,
                num_sequences,
                model.header.version,
            )?;

            // Resolve rotation track (quaternion)
            let rotation = Self::resolve_quat_track(
                &bone.rotation,
                &mut cursor,
                num_sequences,
                model.header.version,
            )?;

            // Resolve scale track
            let scale = Self::resolve_vec3_track(
                &bone.scale,
                &mut cursor,
                num_sequences,
                model.header.version,
            )?;

            bones.push(ResolvedBone {
                bone_id: bone.bone_id,
                flags: bone.flags.bits(),
                parent_bone: bone.parent_bone,
                translation,
                rotation,
                scale,
                pivot: Vec3::new(bone.pivot.x, bone.pivot.y, bone.pivot.z),
            });
        }

        let mut texture_animations = Vec::with_capacity(model.texture_animations.len());
        for anim in &model.texture_animations {
            texture_animations.push(ResolvedTextureAnimation {
                translation: Self::resolve_animation_track(
                    &anim.translation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |v| Vec3::new(v.x, v.y, v.z),
                )?,
                rotation: Self::resolve_animation_track(
                    &anim.rotation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |q: C4Quaternion| Quat::new(q.x, q.y, q.z, q.w).normalize(),
                )?,
                scaling: Self::resolve_animation_track(
                    &anim.scaling,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |v| Vec3::new(v.x, v.y, v.z),
                )?,
            });
        }

        let mut color_animations = Vec::with_capacity(model.color_animations.len());
        for anim in &model.color_animations {
            color_animations.push(ResolvedColorAnimation {
                color: Self::resolve_animation_track(
                    &anim.color,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |color: M2Color| color,
                )?,
                alpha: Self::resolve_animation_track(
                    &anim.alpha,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |alpha: u16| alpha as f32 / 32767.0,
                )?,
            });
        }

        let mut transparency_animations = Vec::with_capacity(model.transparency_animations.len());
        for anim in &model.transparency_animations {
            transparency_animations.push(ResolvedTransparencyAnimation {
                alpha: Self::resolve_animation_track(
                    &anim.alpha,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |alpha: u16| alpha as f32 / 32767.0,
                )?,
            });
        }

        let mut ribbons = Vec::with_capacity(model.ribbon_emitters.len());
        for ribbon in &model.ribbon_emitters {
            ribbons.push(ResolvedRibbon {
                ribbon_id: ribbon.ribbon_id,
                bone_index: ribbon.bone_index,
                position: Vec3::new(ribbon.position.x, ribbon.position.y, ribbon.position.z),
                color: Self::resolve_animation_track(
                    &ribbon.color_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |color: M2Color| color,
                )?,
                alpha: Self::resolve_animation_track(
                    &ribbon.alpha_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |alpha: u16| alpha as f32 / 32767.0,
                )?,
                height_above: Self::resolve_animation_track(
                    &ribbon.height_above_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |height: f32| height,
                )?,
                height_below: Self::resolve_animation_track(
                    &ribbon.height_below_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |height: f32| height,
                )?,
                texture_slot: Self::resolve_animation_track(
                    &ribbon.texture_slot_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |slot: u16| slot,
                )?,
                visibility: Self::resolve_animation_track(
                    &ribbon.visibility_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |visibility: u8| visibility as f32 / 255.0,
                )?,
                edges_per_second: ribbon.edges_per_second,
                edge_lifetime: ribbon.edge_lifetime,
                gravity: ribbon.gravity,
                texture_rows: ribbon.texture_rows,
                texture_cols: ribbon.texture_cols,
            });
        }

        let mut lights = Vec::with_capacity(model.lights.len());
        for light in &model.lights {
            lights.push(ResolvedLight {
                light_type: light.light_type,
                bone_index: light.bone_index,
                position: Vec3::new(light.position.x, light.position.y, light.position.z),
                ambient_color: Self::resolve_animation_track(
                    &light.ambient_color_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |color: M2Color| color,
                )?,
                ambient_intensity: Self::resolve_animation_track(
                    &light.ambient_intensity_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |value: f32| value,
                )?,
                diffuse_color: Self::resolve_animation_track(
                    &light.diffuse_color_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |color: M2Color| color,
                )?,
                diffuse_intensity: Self::resolve_animation_track(
                    &light.diffuse_intensity_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |value: f32| value,
                )?,
                attenuation_start: Self::resolve_animation_track(
                    &light.attenuation_start_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |value: f32| value,
                )?,
                attenuation_end: Self::resolve_animation_track(
                    &light.attenuation_end_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |value: f32| value,
                )?,
                visibility: Self::resolve_animation_track(
                    &light.visibility_animation,
                    &mut cursor,
                    num_sequences,
                    model.header.version,
                    |value: f32| value,
                )?,
            });
        }

        let mut manager = AnimationManager::new(global_sequence_durations, sequences, bones);
        manager.texture_animations = texture_animations;
        manager.color_animations = color_animations;
        manager.transparency_animations = transparency_animations;
        manager.ribbons = ribbons;
        manager.lights = lights;
        Ok(manager)
    }

    /// Resolve an M2AnimationBlock track into per-sequence keyframes.
    fn resolve_animation_track<T, U, R, F>(
        block: &M2AnimationBlock<T>,
        reader: &mut R,
        num_sequences: usize,
        version: u32,
        map: F,
    ) -> crate::Result<ResolvedTrack<U>>
    where
        T: M2Parse,
        U: Lerp + Clone + Default,
        R: Read + Seek,
        F: Fn(T) -> U,
    {
        let track = &block.track;
        if track.timestamps.is_empty() || track.values.array.is_empty() {
            return Ok(ResolvedTrack::empty());
        }

        let global_sequence = track.global_sequence;
        let interpolation_type = track.interpolation_type as u16;

        if version >= 264 {
            let timestamps_nested =
                M2TrackResolver::resolve_nested_timestamps_array(reader, &track.timestamps)?;
            let values_nested =
                M2TrackResolver::resolve_nested_values(reader, &track.values.array)?;
            let values_nested: Vec<Vec<U>> = values_nested
                .into_iter()
                .map(|seq| seq.into_iter().map(&map).collect())
                .collect();

            if global_sequence >= 0 {
                return Ok(ResolvedTrack {
                    interpolation_type,
                    global_sequence,
                    timestamps: vec![timestamps_nested.into_iter().flatten().collect()],
                    values: vec![values_nested.into_iter().flatten().collect()],
                });
            }

            let mut timestamps = timestamps_nested;
            let mut values = values_nested;
            timestamps.resize_with(num_sequences, Vec::new);
            values.resize_with(num_sequences, Vec::new);
            return Ok(ResolvedTrack {
                interpolation_type,
                global_sequence,
                timestamps,
                values,
            });
        }

        let timestamps_flat =
            crate::common::read_array(reader, &track.timestamps, |r| <u32 as M2Parse>::parse(r))?;
        let values_flat = crate::common::read_array(reader, &track.values.array, |r| T::parse(r))?;
        let values_flat: Vec<U> = values_flat.into_iter().map(&map).collect();

        if global_sequence >= 0 {
            return Ok(ResolvedTrack {
                interpolation_type,
                global_sequence,
                timestamps: vec![timestamps_flat],
                values: vec![values_flat],
            });
        }

        let mut ranges = Vec::new();
        if !track.interpolation_ranges.is_empty() {
            reader.seek(SeekFrom::Start(track.interpolation_ranges.offset as u64))?;
            for _ in 0..track.interpolation_ranges.count {
                ranges.push(reader.read_u32_le()?);
                ranges.push(reader.read_u32_le()?);
            }
        }
        let ranges = if track.interpolation_ranges.is_empty() {
            None
        } else {
            Some(ranges.as_slice())
        };
        let (timestamps, values) =
            Self::split_by_ranges(timestamps_flat, values_flat, ranges, num_sequences);
        Ok(ResolvedTrack {
            interpolation_type,
            global_sequence,
            timestamps,
            values,
        })
    }

    /// Resolve a Vec3 animation track from M2 data
    fn resolve_vec3_track<R: std::io::Read + std::io::Seek>(
        track: &crate::chunks::m2_track::M2TrackVec3,
        reader: &mut R,
        num_sequences: usize,
        version: u32,
    ) -> crate::Result<ResolvedTrack<Vec3>> {
        use crate::chunks::m2_track_resolver::{M2TrackResolver, M2TrackVec3Ext};

        if !track.has_data() {
            return Ok(ResolvedTrack::empty());
        }

        let global_sequence = if track.base.global_sequence == 0xFFFF {
            -1i16
        } else {
            track.base.global_sequence as i16
        };

        if version >= 264 {
            let timestamps_nested = M2TrackResolver::resolve_nested_timestamps(reader, track)?;
            let values_nested = M2TrackResolver::resolve_nested_vec3_values(reader, track)?;
            let values_nested: Vec<Vec<Vec3>> = values_nested
                .into_iter()
                .map(|seq| seq.into_iter().map(|v| Vec3::new(v.x, v.y, v.z)).collect())
                .collect();

            if global_sequence >= 0 {
                return Ok(ResolvedTrack {
                    interpolation_type: track.base.interpolation_type as u16,
                    global_sequence,
                    timestamps: vec![timestamps_nested.into_iter().flatten().collect()],
                    values: vec![values_nested.into_iter().flatten().collect()],
                });
            }

            let mut timestamps = timestamps_nested;
            let mut values = values_nested;
            timestamps.resize_with(num_sequences, Vec::new);
            values.resize_with(num_sequences, Vec::new);
            return Ok(ResolvedTrack {
                interpolation_type: track.base.interpolation_type as u16,
                global_sequence,
                timestamps,
                values,
            });
        }

        let (timestamps_flat, values_flat, ranges) = track.resolve_data(reader)?;

        let values_vec3: Vec<Vec3> = values_flat
            .into_iter()
            .map(|v| Vec3::new(v.x, v.y, v.z))
            .collect();

        if global_sequence >= 0 {
            return Ok(ResolvedTrack {
                interpolation_type: track.base.interpolation_type as u16,
                global_sequence,
                timestamps: vec![timestamps_flat],
                values: vec![values_vec3],
            });
        }

        let (timestamps, values) = Self::split_by_ranges(
            timestamps_flat,
            values_vec3,
            ranges.as_deref(),
            num_sequences,
        );

        Ok(ResolvedTrack {
            interpolation_type: track.base.interpolation_type as u16,
            global_sequence,
            timestamps,
            values,
        })
    }

    /// Resolve a Quat animation track from M2 data
    fn resolve_quat_track<R: std::io::Read + std::io::Seek>(
        track: &crate::chunks::m2_track::M2TrackQuat,
        reader: &mut R,
        num_sequences: usize,
        version: u32,
    ) -> crate::Result<ResolvedTrack<Quat>> {
        use crate::chunks::m2_track_resolver::{M2TrackQuatExt, M2TrackResolver};

        if !track.has_data() {
            return Ok(ResolvedTrack::empty());
        }

        let global_sequence = if track.base.global_sequence == 0xFFFF {
            -1i16
        } else {
            track.base.global_sequence as i16
        };

        if version >= 264 {
            let timestamps_nested = M2TrackResolver::resolve_nested_timestamps(reader, track)?;
            let values_nested = M2TrackResolver::resolve_nested_quat_values(reader, track)?;
            let values_nested: Vec<Vec<Quat>> = values_nested
                .into_iter()
                .map(|seq| {
                    seq.into_iter()
                        .map(|q| {
                            let (x, y, z, w) = q.to_float_quaternion();
                            Quat::new(x, y, z, w).normalize()
                        })
                        .collect()
                })
                .collect();

            if global_sequence >= 0 {
                return Ok(ResolvedTrack {
                    interpolation_type: track.base.interpolation_type as u16,
                    global_sequence,
                    timestamps: vec![timestamps_nested.into_iter().flatten().collect()],
                    values: vec![values_nested.into_iter().flatten().collect()],
                });
            }

            let mut timestamps = timestamps_nested;
            let mut values = values_nested;
            timestamps.resize_with(num_sequences, Vec::new);
            values.resize_with(num_sequences, Vec::new);
            return Ok(ResolvedTrack {
                interpolation_type: track.base.interpolation_type as u16,
                global_sequence,
                timestamps,
                values,
            });
        }

        let timestamps_flat = M2TrackResolver::resolve_timestamps(reader, track)?;
        let ranges = M2TrackResolver::resolve_ranges(reader, track)?;
        let values_quat: Vec<Quat> = if version < 260 {
            if track.values.is_empty() {
                Vec::new()
            } else {
                let saved_pos = reader.stream_position()?;
                reader.seek(SeekFrom::Start(track.values.offset as u64))?;
                let mut values = Vec::with_capacity(track.values.count as usize);
                for _ in 0..track.values.count {
                    let x = reader.read_f32_le()?;
                    let y = reader.read_f32_le()?;
                    let z = reader.read_f32_le()?;
                    let w = reader.read_f32_le()?;
                    values.push(Quat::new(x, y, z, w).normalize());
                }
                reader.seek(SeekFrom::Start(saved_pos))?;
                values
            }
        } else {
            let (_, values_flat, _) = track.resolve_data(reader)?;
            values_flat
                .into_iter()
                .map(|q| {
                    let (x, y, z, w) = q.to_float_quaternion();
                    Quat::new(x, y, z, w).normalize()
                })
                .collect()
        };

        if global_sequence >= 0 {
            return Ok(ResolvedTrack {
                interpolation_type: track.base.interpolation_type as u16,
                global_sequence,
                timestamps: vec![timestamps_flat],
                values: vec![values_quat],
            });
        }

        let (timestamps, values) = Self::split_by_ranges(
            timestamps_flat,
            values_quat,
            ranges.as_deref(),
            num_sequences,
        );

        Ok(ResolvedTrack {
            interpolation_type: track.base.interpolation_type as u16,
            global_sequence,
            timestamps,
            values,
        })
    }

    /// Split flat timestamp/value arrays by animation sequence ranges
    ///
    /// Pre-WotLK M2s store ranges as pairs of (start, end) indices.
    /// WotLK+ M2s don't have ranges and store one timestamp/value per sequence.
    fn split_by_ranges<T: Clone>(
        timestamps_flat: Vec<u32>,
        values_flat: Vec<T>,
        ranges: Option<&[u32]>,
        num_sequences: usize,
    ) -> (Vec<Vec<u32>>, Vec<Vec<T>>) {
        if let Some(ranges) = ranges.filter(|ranges| !ranges.is_empty()) {
            // Pre-WotLK: use ranges to split data
            let mut timestamps = Vec::with_capacity(num_sequences);
            let mut values = Vec::with_capacity(num_sequences);

            for i in 0..num_sequences {
                let range_idx = i * 2;
                if range_idx + 1 < ranges.len() {
                    let start = ranges[range_idx] as usize;
                    let end = ranges[range_idx + 1] as usize;

                    // Ranges are inclusive [first, last] key indices.
                    if start <= end && end < timestamps_flat.len() && end < values_flat.len() {
                        timestamps.push(timestamps_flat[start..=end].to_vec());
                        values.push(values_flat[start..=end].to_vec());
                    } else {
                        timestamps.push(Vec::new());
                        values.push(Vec::new());
                    }
                } else {
                    timestamps.push(Vec::new());
                    values.push(Vec::new());
                }
            }

            (timestamps, values)
        } else {
            // A pre-WotLK track without interpolation ranges is a static
            // track shared by every animation sequence.
            let mut timestamps = Vec::with_capacity(num_sequences);
            let mut values = Vec::with_capacity(num_sequences);
            if !timestamps_flat.is_empty() {
                for _ in 0..num_sequences {
                    timestamps.push(timestamps_flat.clone());
                    values.push(values_flat.clone());
                }
            } else {
                for _ in 0..num_sequences {
                    timestamps.push(Vec::new());
                    values.push(Vec::new());
                }
            }
            (timestamps, values)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn create_test_sequence(id: u16, duration: u32) -> AnimSequence {
        AnimSequence {
            id,
            sub_id: 0,
            duration,
            movement_speed: 0.0,
            flags: 0,
            frequency: 0x7fff,
            replay_min: 0,
            replay_max: 0,
            blend_time: 0,
            variation_next: -1,
            alias_next: 0,
            timeline_offset: 0,
        }
    }

    #[test]
    fn test_animation_manager_empty() {
        let manager = AnimationManager::empty();
        assert_eq!(manager.bone_count(), 0);
        assert_eq!(manager.sequence_count(), 0);
        assert_eq!(manager.current_animation_index(), None);
    }

    #[test]
    fn test_animation_manager_basic() {
        let sequences = vec![
            create_test_sequence(0, 1000), // Stand
            create_test_sequence(4, 500),  // Walk
        ];

        let manager = AnimationManager::new(vec![], sequences, vec![]);

        // Should start with Stand animation
        assert_eq!(manager.current_animation_index(), Some(0));
        assert_eq!(manager.sequence_count(), 2);
    }

    #[test]
    fn test_animation_update() {
        let sequences = vec![create_test_sequence(0, 1000)];
        let mut manager = AnimationManager::new(vec![], sequences, vec![]);

        // Advance time
        manager.update(500.0);
        assert!((manager.current_time() - 500.0).abs() < 0.001);

        // Advance past duration (should loop)
        manager.update(600.0);
        assert!(manager.current_time() < 1000.0);
    }

    #[test]
    fn test_set_animation() {
        let sequences = vec![create_test_sequence(0, 1000), create_test_sequence(4, 500)];
        let mut manager = AnimationManager::new(vec![], sequences, vec![]);

        manager.set_animation_id(4);
        assert_eq!(manager.current_animation_index(), Some(1));
        assert!((manager.current_time() - 0.0).abs() < 0.001);
    }

    #[test]
    fn test_global_sequences() {
        let sequences = vec![create_test_sequence(0, 1000)];
        let global_durations = vec![500, 1000];

        let mut manager = AnimationManager::new(global_durations, sequences, vec![]);

        // Update global times
        manager.update(250.0);

        let times = manager.global_times();
        assert!((times[0] - 250.0).abs() < 0.001);
        assert!((times[1] - 250.0).abs() < 0.001);

        // Check wrapping
        manager.update(300.0); // Total 550ms
        let times = manager.global_times();
        assert!((times[0] - 50.0).abs() < 0.001); // 550 % 500 = 50
        assert!((times[1] - 550.0).abs() < 0.001); // No wrap yet
    }

    #[test]
    fn test_bone_interpolation() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: 1, // Linear
                global_sequence: -1,
                timestamps: vec![vec![0, 100]],
                values: vec![vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)]],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::ZERO,
        };

        let sequences = vec![create_test_sequence(0, 1000)];
        let mut manager = AnimationManager::new(vec![], sequences, vec![bone]);

        // At time 0
        let trans = manager.get_bone_translation(0);
        assert!((trans.x - 0.0).abs() < 0.001);

        // At time 50
        manager.update(50.0);
        let trans = manager.get_bone_translation(0);
        assert!((trans.x - 5.0).abs() < 0.001);

        // At time 100
        manager.update(50.0);
        let trans = manager.get_bone_translation(0);
        assert!((trans.x - 10.0).abs() < 0.001);
    }

    #[test]
    fn test_classic_absolute_timeline_offset() {
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: 1,
                global_sequence: -1,
                timestamps: vec![vec![3333, 3433]],
                values: vec![vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0)]],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::ZERO,
        };
        let mut sequence = create_test_sequence(0, 100);
        sequence.timeline_offset = 3333;
        let mut manager = AnimationManager::new(vec![], vec![sequence], vec![bone]);

        manager.update(50.0);
        let trans = manager.get_bone_translation(0);
        assert!((trans.x - 5.0).abs() < 0.001);
    }

    #[test]
    fn test_apply_external_animation_overlays_bone_keyframes() {
        use crate::anim::{
            AnimBoneAnimation, AnimFile, AnimFormat, AnimMetadata, AnimSection, AnimSectionHeader,
            AnimTranslation, LegacyStructureHints,
        };
        use crate::chunks::animation::M2InterpolationType;
        use crate::chunks::bone::{M2Bone, M2BoneFlags};
        use crate::chunks::m2_track::{M2TrackBase, M2TrackQuat, M2TrackVec3};
        use crate::common::{C3Vector, M2Array};

        let mut model = crate::M2Model::default();
        model.bones.push(M2Bone {
            bone_id: 0,
            flags: M2BoneFlags::empty(),
            parent_bone: -1,
            submesh_id: 0,
            unknown: [0, 0],
            bone_name_crc: None,
            translation: M2TrackVec3::default(),
            rotation: M2TrackQuat {
                base: M2TrackBase {
                    interpolation_type: M2InterpolationType::Linear,
                    global_sequence: 0xFFFF,
                },
                ranges: None,
                timestamps: M2Array::new(0, 0),
                values: M2Array::new(0, 0),
            },
            scale: M2TrackVec3::default(),
            pivot: C3Vector::default(),
        });
        let bone = ResolvedBone {
            bone_id: 0,
            flags: 0,
            parent_bone: -1,
            translation: ResolvedTrack {
                interpolation_type: M2InterpolationType::Linear as u16,
                global_sequence: -1,
                timestamps: vec![Vec::new()],
                values: vec![Vec::new()],
            },
            rotation: ResolvedTrack::empty(),
            scale: ResolvedTrack::empty(),
            pivot: Vec3::ZERO,
        };
        let mut manager =
            AnimationManager::new(Vec::new(), vec![create_test_sequence(60, 1000)], vec![bone]);
        let animation = AnimFile {
            format: AnimFormat::Legacy,
            sections: vec![AnimSection {
                header: AnimSectionHeader {
                    magic: *b"AFID",
                    id: 60,
                    start: 0,
                    end: 1000,
                },
                bone_animations: vec![AnimBoneAnimation {
                    bone_id: 0,
                    translation: Some(AnimTranslation {
                        timestamps: vec![0, 100],
                        translations: vec![
                            C3Vector {
                                x: 0.0,
                                y: 0.0,
                                z: 0.0,
                            },
                            C3Vector {
                                x: 10.0,
                                y: 0.0,
                                z: 0.0,
                            },
                        ],
                    }),
                    rotation: None,
                    scaling: None,
                }],
            }],
            metadata: AnimMetadata::Legacy {
                file_size: 0,
                animation_count: 1,
                structure_hints: LegacyStructureHints {
                    appears_valid: true,
                    estimated_blocks: 0,
                    has_timestamps: true,
                },
                raw_data: Vec::new(),
            },
        };
        manager.set_animation_index(0);
        manager
            .apply_external_animation(&model, 0, &animation)
            .unwrap();
        manager.update(50.0);
        let translation = manager.get_bone_translation(0);
        assert!((translation.x - 5.0).abs() < 0.001);
    }

    #[test]
    fn test_split_by_ranges_includes_last_key() {
        let timestamps_flat = vec![100, 200, 300, 400];
        let values_flat = vec![1u32, 2, 3, 4];
        let (timestamps, values) = AnimationManagerBuilder::split_by_ranges(
            timestamps_flat,
            values_flat,
            Some(&[1, 2]),
            1,
        );
        assert_eq!(timestamps, vec![vec![200, 300]]);
        assert_eq!(values, vec![vec![2, 3]]);
    }

    fn put_u32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_f32(data: &mut [u8], offset: usize, value: f32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn texture_translation_block(
        timestamps: crate::common::M2Array<u32>,
        values: crate::common::M2Array<crate::common::C3Vector>,
    ) -> M2AnimationBlock<crate::common::C3Vector> {
        use crate::chunks::animation::{M2AnimationTrack, M2InterpolationType};
        use crate::common::M2Vec;

        M2AnimationBlock::new(M2AnimationTrack {
            interpolation_type: M2InterpolationType::Linear,
            global_sequence: -1,
            interpolation_ranges: crate::common::M2Array::new(0, 0),
            timestamps,
            values: M2Vec {
                array: values,
                data: Vec::new(),
            },
        })
    }

    #[test]
    fn test_resolve_texture_animation_track_pre_wotlk() {
        let mut data = vec![0u8; 0x40];
        put_u32(&mut data, 0, 0);
        put_u32(&mut data, 4, 100);
        for (index, (x, y, z)) in [(0.0, 0.0, 0.0), (2.0, 4.0, 6.0)].into_iter().enumerate() {
            let base = 8 + index * 12;
            put_f32(&mut data, base, x);
            put_f32(&mut data, base + 4, y);
            put_f32(&mut data, base + 8, z);
        }

        let block = texture_translation_block(
            crate::common::M2Array::new(2, 0),
            crate::common::M2Array::new(2, 8),
        );
        let track = AnimationManagerBuilder::resolve_animation_track(
            &block,
            &mut Cursor::new(data),
            1,
            256,
            |v| Vec3::new(v.x, v.y, v.z),
        )
        .unwrap();
        assert_eq!(track.timestamps, vec![vec![0, 100]]);
        assert_eq!(track.values.len(), 1);
        assert_eq!(track.values[0].len(), 2);
        assert_eq!(track.values[0][1], Vec3::new(2.0, 4.0, 6.0));
    }

    #[test]
    fn test_resolve_texture_animation_track_wotlk_nested() {
        let mut data = vec![0u8; 0x80];
        // Sequence-0 nested array headers.
        put_u32(&mut data, 0x20, 2);
        put_u32(&mut data, 0x24, 0x40);
        put_u32(&mut data, 0x28, 2);
        put_u32(&mut data, 0x2C, 0x48);
        // Timestamps.
        put_u32(&mut data, 0x40, 0);
        put_u32(&mut data, 0x44, 100);
        // Values: two C3Vector entries.
        for (index, (x, y, z)) in [(0.0, 0.0, 0.0), (2.0, 4.0, 6.0)].into_iter().enumerate() {
            let base = 0x48 + index * 12;
            put_f32(&mut data, base, x);
            put_f32(&mut data, base + 4, y);
            put_f32(&mut data, base + 8, z);
        }

        let block = texture_translation_block(
            crate::common::M2Array::new(1, 0x20),
            crate::common::M2Array::new(1, 0x28),
        );
        let track = AnimationManagerBuilder::resolve_animation_track(
            &block,
            &mut Cursor::new(data),
            1,
            264,
            |v| Vec3::new(v.x, v.y, v.z),
        )
        .unwrap();
        assert_eq!(track.timestamps, vec![vec![0, 100]]);
        assert_eq!(track.values[0][1], Vec3::new(2.0, 4.0, 6.0));
    }

    #[test]
    fn test_resolved_texture_animation_getters() {
        let sequences = vec![create_test_sequence(0, 1000)];
        let mut manager = AnimationManager::new(vec![], sequences, vec![]);
        manager.texture_animations.push(ResolvedTextureAnimation {
            translation: ResolvedTrack {
                interpolation_type: 1,
                global_sequence: -1,
                timestamps: vec![vec![0, 100]],
                values: vec![vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 20.0, 30.0)]],
            },
            rotation: ResolvedTrack {
                interpolation_type: 0,
                global_sequence: -1,
                timestamps: vec![vec![0]],
                values: vec![vec![Quat::new(0.0, 0.0, 0.0, 1.0)]],
            },
            scaling: ResolvedTrack {
                interpolation_type: 0,
                global_sequence: -1,
                timestamps: vec![vec![0]],
                values: vec![vec![Vec3::new(1.0, 1.0, 1.0)]],
            },
        });
        assert_eq!(manager.texture_animation_count(), 1);
        manager.update(50.0);
        assert_eq!(
            manager.get_texture_translation(0),
            Vec3::new(5.0, 10.0, 15.0)
        );
        let rotation = manager.get_texture_rotation(0);
        assert!((rotation.w - 1.0).abs() < 1e-4);
        assert_eq!(manager.get_texture_scaling(0), Vec3::new(1.0, 1.0, 1.0));
    }
}
