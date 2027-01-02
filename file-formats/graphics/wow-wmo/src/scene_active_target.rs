//! Pinned branch-A active target processing from `0x141c5b4d0`.
//!
//! Selected source children resolve a target object at `+0x410`:
//!
//! - target flags dword `+0x10` (bit `0x800` triggers the bounds update);
//! - target cull flags `+0x48` (bit `0x8000000` skips distance falloff);
//! - payload token `+0x50` (factor written at `payload+0x3b8`);
//! - transform position `[f32;3]` at `+0x7c..+0x84`;
//! - scale byte `+0x128` (`0x40` -> `1.0`, else byte/64);
//! - state token `+0x178` and state flag byte `+0x188`.
//!
//! Child word scaling uses `word / 65280` below `0xff00`, else `1.0`;
//! zero low words skip the child. With secondary visibility enabled and the
//! target skip flag clear, the factor multiplies the minimum active falloff
//! result from `0x141bc4270` over sphere entries. Non-zero factors update the
//! target, append a `(payload, state)` pair to the worker pair vector using
//! `0x141c59be0` growth (small threshold `0x10`), and record bound/state
//! update events.

use crate::scene_active_payload::{
    WmoSceneActivePayload, WmoSceneActivePayloadQuery, WmoSceneActivePayloadRuntime,
    WmoSceneActivePayloadState, pinned_scene_active_payload_apply_scale,
    pinned_scene_active_payload_bounds_update, pinned_scene_active_payload_state_update,
};
use crate::scene_hierarchy::WmoSceneHierarchySourceChild;
use crate::scene_list::WmoSceneListError;

/// Target flags dword offset (`+0x10`).
pub const WMO_SCENE_ACTIVE_TARGET_FLAGS_OFFSET: usize = 0x10;
/// Target cull flags dword offset (`+0x48`).
pub const WMO_SCENE_ACTIVE_TARGET_CULL_FLAGS_OFFSET: usize = 0x48;
/// Target bound-update flag (`+0x10` bit `0x800`).
pub const WMO_SCENE_ACTIVE_TARGET_BOUND_UPDATE_FLAG: u32 = 0x800;
/// Target skip-distance flag (`+0x48` bit `0x8000000`).
pub const WMO_SCENE_ACTIVE_TARGET_DISTANCE_SKIP_FLAG: u32 = 0x0800_0000;
/// Target payload token offset (`+0x50`).
pub const WMO_SCENE_ACTIVE_TARGET_PAYLOAD_OFFSET: usize = 0x50;
/// Target transform position offset (`+0x7c`).
pub const WMO_SCENE_ACTIVE_TARGET_POSITION_OFFSET: usize = 0x7c;
/// Target scale byte offset (`+0x128`).
pub const WMO_SCENE_ACTIVE_TARGET_SCALE_OFFSET: usize = 0x128;
/// Target state token offset (`+0x178`).
pub const WMO_SCENE_ACTIVE_TARGET_STATE_PTR_OFFSET: usize = 0x178;
/// Target state flag byte offset (`+0x188`).
pub const WMO_SCENE_ACTIVE_TARGET_STATE_FLAG_OFFSET: usize = 0x188;
/// Payload factor write offset (`+0x3b8`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_FACTOR_OFFSET: usize = 0x3b8;
/// Child word full-scale threshold (`0xff00`).
pub const WMO_SCENE_ACTIVE_WORD_FULL_THRESHOLD: u16 = 0xff00;
/// Child word scale constant (`1 / 65280`).
pub const WMO_SCENE_ACTIVE_WORD_SCALE: f32 = 1.0 / 65280.0;
/// Target scale-byte full value (`0x40`).
pub const WMO_SCENE_ACTIVE_SCALE_FULL: u8 = 0x40;
/// Target scale-byte multiplier (`1 / 64`).
pub const WMO_SCENE_ACTIVE_SCALE_BYTE_SCALE: f32 = 0.015_625;
/// Falloff range epsilon (`f32::MIN_POSITIVE`).
pub const WMO_SCENE_ACTIVE_FALLOFF_EPSILON: f32 = f32::MIN_POSITIVE;
/// Pair-vector small growth threshold used by `0x141c59be0`.
pub const WMO_SCENE_ACTIVE_PAIR_SMALL_THRESHOLD: u32 = 0x10;

/// Falloff sphere entry consumed by `0x141bc4270`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneActiveFalloffEntry {
    pub active: bool,
    pub center: [f32; 3],
    pub inner_radius: f32,
    pub outer_radius: f32,
    pub power: f32,
}

/// Typed target object fields consumed by `0x141c5b4d0`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneActiveTarget {
    pub flags: u32,
    pub cull_flags: u32,
    pub payload: u64,
    pub transform_position: [f32; 3],
    pub scale_byte: u8,
    pub state_flag: u8,
    pub state_payload: u64,
    /// Last factor written to `payload+0x3b8`.
    pub factor: f32,
    /// Target state object at `+0x178` consumed by `0x141bcf2c0`.
    pub state: WmoSceneActivePayloadState,
    /// Payload object at `+0x50` consumed by `0x141bc3960`/`0x141c5fd60`.
    pub payload_state: WmoSceneActivePayload,
}

impl WmoSceneActiveTarget {
    /// Create a target with all fields zero except explicit caller input.
    #[must_use]
    pub fn new(
        flags: u32,
        cull_flags: u32,
        payload: u64,
        transform_position: [f32; 3],
        scale_byte: u8,
        state_flag: u8,
        state_payload: u64,
    ) -> Self {
        Self {
            flags,
            cull_flags,
            payload,
            transform_position,
            scale_byte,
            state_flag,
            state_payload,
            factor: 0.0,
            state: WmoSceneActivePayloadState::default(),
            payload_state: WmoSceneActivePayload::default(),
        }
    }

    /// Target scale argument (`1.0` for `0x40`, else `byte / 64`).
    #[must_use]
    pub fn scale_argument(&self) -> f32 {
        if self.scale_byte == WMO_SCENE_ACTIVE_SCALE_FULL {
            1.0
        } else {
            f32::from(self.scale_byte) * WMO_SCENE_ACTIVE_SCALE_BYTE_SCALE
        }
    }
}

/// Pair appended to the worker pair vector at `this+0x3d8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneActiveTargetPair {
    pub payload: u64,
    pub state: Option<u64>,
}

/// One processed target event.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneActiveTargetEvent {
    pub source_object: usize,
    pub child: usize,
    pub target: usize,
    pub word: u16,
    pub scale: f32,
    pub factor: f32,
    pub payload_scale: f32,
    pub payload: u64,
    pub pair_state: Option<u64>,
    pub transform_position: [f32; 3],
    pub bound_update: bool,
    pub state_update: bool,
}

/// Result of branch-A target processing.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneActiveTargetResult {
    pub events: Vec<WmoSceneActiveTargetEvent>,
    pub pairs: Vec<WmoSceneActiveTargetPair>,
    pub pair_capacity: u32,
    pub pair_growth: u32,
    pub pair_reserve_growths: usize,
    pub children_processed: usize,
    pub skipped_zero_word: usize,
    pub skipped_zero_factor: usize,
    pub distance_evaluations: usize,
    pub distance_cull_skips: usize,
    pub state_updates: usize,
    pub bound_updates: usize,
    pub target_factors: Vec<f32>,
    pub payload_states: Vec<WmoSceneActivePayload>,
    pub state_objects: Vec<WmoSceneActivePayloadState>,
    pub payload_runtime: WmoSceneActivePayloadRuntime,
    pub state_update_calls: usize,
    pub state_predicate_calls: usize,
    pub samples_drawn: usize,
    pub schedule_matches: usize,
    pub scale_update_calls: usize,
    pub lod_update_calls: usize,
    pub bounds_appends: usize,
    pub bounds_skips: usize,
}

/// Pointer-vector reserve logic for the pair vector (`0x141c59be0`).
///
/// Same growth/rounding behavior as `0x141c3c900` with the small-allocation
/// threshold `0x10` and 16-byte elements.
#[must_use]
pub fn pinned_scene_active_pair_reserve(
    count: u32,
    capacity: u32,
    growth: u32,
    delta: u32,
) -> (u32, u32) {
    let required = count.saturating_add(delta);
    if required <= capacity {
        return (capacity, growth);
    }
    let mut stored_growth = growth;
    let block = if stored_growth != 0 {
        stored_growth
    } else if required >= WMO_SCENE_ACTIVE_PAIR_SMALL_THRESHOLD {
        stored_growth = WMO_SCENE_ACTIVE_PAIR_SMALL_THRESHOLD;
        stored_growth
    } else {
        let mut block = required;
        if required > 0 && (required - 1) & required != 0 {
            let mut value = (required - 1) & required;
            loop {
                block = value;
                value = (value - 1) & block;
                if value == 0 {
                    break;
                }
            }
        }
        block.max(1)
    };
    let remainder = required % block;
    let new_capacity = if remainder == 0 {
        required
    } else {
        required.saturating_add(block - remainder)
    };
    (new_capacity, stored_growth)
}

/// Reproduce `0x141bc4270` sphere falloff factor for one entry.
#[must_use]
pub fn pinned_scene_active_falloff_factor(
    entry: &WmoSceneActiveFalloffEntry,
    center: [f32; 3],
    sphere_radius: f32,
) -> f32 {
    let dx = center[0] - entry.center[0];
    let dy = center[1] - entry.center[1];
    let dz = center[2] - entry.center[2];
    let dist_sq = dx * dx + dy * dy + dz * dz - sphere_radius * sphere_radius;
    let outer_sq = entry.outer_radius * entry.outer_radius;
    if dist_sq.is_nan() || outer_sq.is_nan() {
        return 1.0;
    }
    if dist_sq >= outer_sq {
        return 1.0;
    }
    let inner_sq = entry.inner_radius * entry.inner_radius;
    if dist_sq <= inner_sq || inner_sq.is_nan() {
        return 1.0 - entry.power;
    }
    let dist = dist_sq.sqrt();
    let range = entry.outer_radius - entry.inner_radius;
    let t = if range.abs() > WMO_SCENE_ACTIVE_FALLOFF_EPSILON {
        let value = (dist - entry.inner_radius) / range;
        if value >= 0.0 { value } else { 0.0 }
    } else {
        1.0
    };
    let clamped = t.min(1.0);
    1.0 + (clamped - 1.0) * entry.power
}

/// Accumulator for branch-A target processing across source objects.
#[derive(Debug, Clone, Default)]
pub struct WmoSceneActiveTargetState {
    events: Vec<WmoSceneActiveTargetEvent>,
    pairs: Vec<WmoSceneActiveTargetPair>,
    pair_count: u32,
    pair_capacity: u32,
    pair_growth: u32,
    pair_reserve_growths: usize,
    children_processed: usize,
    skipped_zero_word: usize,
    skipped_zero_factor: usize,
    distance_evaluations: usize,
    distance_cull_skips: usize,
    state_updates: usize,
    bound_updates: usize,
    payload_runtime: WmoSceneActivePayloadRuntime,
    state_update_calls: usize,
    state_predicate_calls: usize,
    samples_drawn: usize,
    schedule_matches: usize,
    scale_update_calls: usize,
    lod_update_calls: usize,
    bounds_appends: usize,
    bounds_skips: usize,
}

impl WmoSceneActiveTargetState {
    /// Create empty target-processing state.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Create processing state with pinned worker payload mutation inputs.
    #[must_use]
    pub fn with_payload_runtime(runtime: WmoSceneActivePayloadRuntime) -> Self {
        Self {
            payload_runtime: runtime,
            ..Self::default()
        }
    }

    /// Process one selected source child through `0x141c5b4d0` semantics.
    ///
    /// # Errors
    ///
    /// Returns [`WmoSceneListError::ActiveTargetOutOfBounds`] when the
    /// child target index does not exist in `targets`.
    pub fn process_child(
        &mut self,
        source_object: usize,
        child_index: usize,
        child: &WmoSceneHierarchySourceChild,
        targets: &mut [WmoSceneActiveTarget],
        falloff_entries: &[WmoSceneActiveFalloffEntry],
        secondary_visible: bool,
    ) -> Result<(), WmoSceneListError> {
        let Some(target_index) = child.target else {
            return Ok(());
        };
        if target_index >= targets.len() {
            return Err(WmoSceneListError::ActiveTargetOutOfBounds {
                index: target_index,
                targets: targets.len(),
            });
        }
        self.children_processed += 1;
        let word = child.word;
        if word < WMO_SCENE_ACTIVE_WORD_FULL_THRESHOLD && word == 0 {
            self.skipped_zero_word += 1;
            return Ok(());
        }
        let scale = if word >= WMO_SCENE_ACTIVE_WORD_FULL_THRESHOLD {
            1.0
        } else {
            f32::from(word) * WMO_SCENE_ACTIVE_WORD_SCALE
        };
        let target_cull_flags = targets[target_index].cull_flags;
        let factor = if !secondary_visible {
            scale
        } else if target_cull_flags & WMO_SCENE_ACTIVE_TARGET_DISTANCE_SKIP_FLAG != 0 {
            self.distance_cull_skips += 1;
            scale
        } else {
            let center = [
                (child.bounds.min[0] + child.bounds.max[0]) * 0.5,
                (child.bounds.min[1] + child.bounds.max[1]) * 0.5,
                (child.bounds.min[2] + child.bounds.max[2]) * 0.5,
            ];
            let half_x = child.bounds.min[0] - center[0];
            let half_y = child.bounds.min[1] - center[1];
            let half_z = child.bounds.min[2] - center[2];
            let radius = (half_x * half_x + half_y * half_y + half_z * half_z).sqrt();
            let mut min_factor = 1.0f32;
            for entry in falloff_entries {
                if !entry.active {
                    continue;
                }
                self.distance_evaluations += 1;
                let result = pinned_scene_active_falloff_factor(entry, center, radius);
                if min_factor >= result && !min_factor.is_nan() && !result.is_nan() {
                    min_factor = result;
                }
            }
            min_factor * scale
        };
        if factor == 0.0 {
            self.skipped_zero_factor += 1;
            return Ok(());
        }
        let target = &mut targets[target_index];
        let state_update = target.state_flag != 0;
        if state_update {
            self.state_update_calls += 1;
            let query = WmoSceneActivePayloadQuery {
                current: self.payload_runtime.query_current,
                position: target.transform_position,
            };
            let update = pinned_scene_active_payload_state_update(
                &self.payload_runtime.owner,
                &query,
                &mut self.payload_runtime.sample_state,
                &mut target.state,
            );
            if update.predicate_evaluated {
                self.state_predicate_calls += 1;
            }
            if update.sample_drawn {
                self.samples_drawn += 1;
            }
            if update.schedule_matched {
                self.schedule_matches += 1;
            }
        }
        target.factor = factor;
        target.payload_state.factor = factor;
        let payload_scale = target.scale_argument();
        let scale_result = pinned_scene_active_payload_apply_scale(
            &mut target.payload_state,
            &self.payload_runtime.context,
            payload_scale,
        );
        if scale_result.executed {
            self.scale_update_calls += 1;
            if scale_result.lod_updated {
                self.lod_update_calls += 1;
            }
        }
        let bound_update = target.flags & WMO_SCENE_ACTIVE_TARGET_BOUND_UPDATE_FLAG != 0;
        let pair_state = if state_update {
            self.state_updates += 1;
            Some(target.state_payload)
        } else {
            None
        };
        if bound_update {
            self.bound_updates += 1;
        }
        let pair = WmoSceneActiveTargetPair {
            payload: target.payload,
            state: pair_state,
        };
        let (new_capacity, new_growth) = pinned_scene_active_pair_reserve(
            self.pair_count,
            self.pair_capacity,
            self.pair_growth,
            1,
        );
        if new_capacity != self.pair_capacity {
            self.pair_reserve_growths += 1;
        }
        self.pair_capacity = new_capacity;
        self.pair_growth = new_growth;
        self.pair_count += 1;
        self.pairs.push(pair);
        if bound_update {
            let bounds_result = pinned_scene_active_payload_bounds_update(
                target.payload,
                &target.payload_state,
                &child.bounds,
                &mut self.payload_runtime.bounds_manager,
            );
            if bounds_result.appended {
                self.bounds_appends += 1;
            } else if bounds_result.skipped_gate {
                self.bounds_skips += 1;
            }
        }
        self.events.push(WmoSceneActiveTargetEvent {
            source_object,
            child: child_index,
            target: target_index,
            word,
            scale,
            factor,
            payload_scale,
            payload: target.payload,
            pair_state,
            transform_position: target.transform_position,
            bound_update,
            state_update,
        });
        Ok(())
    }

    /// Finish processing and snapshot target factors.
    #[must_use]
    pub fn finish(self, targets: &[WmoSceneActiveTarget]) -> WmoSceneActiveTargetResult {
        WmoSceneActiveTargetResult {
            events: self.events,
            pairs: self.pairs,
            pair_capacity: self.pair_capacity,
            pair_growth: self.pair_growth,
            pair_reserve_growths: self.pair_reserve_growths,
            children_processed: self.children_processed,
            skipped_zero_word: self.skipped_zero_word,
            skipped_zero_factor: self.skipped_zero_factor,
            distance_evaluations: self.distance_evaluations,
            distance_cull_skips: self.distance_cull_skips,
            state_updates: self.state_updates,
            bound_updates: self.bound_updates,
            target_factors: targets.iter().map(|target| target.factor).collect(),
            payload_states: targets
                .iter()
                .map(|target| target.payload_state.clone())
                .collect(),
            state_objects: targets.iter().map(|target| target.state.clone()).collect(),
            payload_runtime: self.payload_runtime,
            state_update_calls: self.state_update_calls,
            state_predicate_calls: self.state_predicate_calls,
            samples_drawn: self.samples_drawn,
            schedule_matches: self.schedule_matches,
            scale_update_calls: self.scale_update_calls,
            lod_update_calls: self.lod_update_calls,
            bounds_appends: self.bounds_appends,
            bounds_skips: self.bounds_skips,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_hierarchy::WmoSceneHierarchySourceChild;
    use crate::scene_list::WmoSceneListBounds;

    fn child(target: Option<usize>, word: u16) -> WmoSceneHierarchySourceChild {
        WmoSceneHierarchySourceChild {
            flags: 0x31,
            word,
            word_target: 0,
            word_stamp: 0,
            bounds: WmoSceneListBounds {
                min: [0.0, 0.0, 0.0],
                max: [2.0, 2.0, 2.0],
            },
            plane_visible: true,
            target,
        }
    }

    fn target(flags: u32, cull_flags: u32, scale_byte: u8, state_flag: u8) -> WmoSceneActiveTarget {
        WmoSceneActiveTarget::new(
            flags,
            cull_flags,
            0x1111,
            [1.0, 2.0, 3.0],
            scale_byte,
            state_flag,
            0x2222,
        )
    }

    #[test]
    fn falloff_formula_matches_inner_outer_and_clamp_branches() {
        let entry = WmoSceneActiveFalloffEntry {
            active: true,
            center: [0.0, 0.0, 0.0],
            inner_radius: 1.0,
            outer_radius: 3.0,
            power: 0.5,
        };
        assert_eq!(
            pinned_scene_active_falloff_factor(&entry, [0.0, 0.0, 0.0], 0.0),
            0.5
        );
        let mid = pinned_scene_active_falloff_factor(&entry, [2.0, 0.0, 0.0], 0.0);
        assert!((mid - 0.75).abs() < 1.0e-6);
        assert_eq!(
            pinned_scene_active_falloff_factor(&entry, [4.0, 0.0, 0.0], 0.0),
            1.0
        );
    }

    #[test]
    fn pair_reserve_uses_sixteen_threshold() {
        let mut capacity = 0u32;
        let mut growth = 0u32;
        let mut capacities = Vec::new();
        for count in 0..20u32 {
            let (next_capacity, next_growth) =
                pinned_scene_active_pair_reserve(count, capacity, growth, 1);
            if next_capacity != capacity {
                capacities.push(next_capacity);
            }
            capacity = next_capacity;
            growth = next_growth;
        }
        assert_eq!(capacities, vec![1, 2, 4, 8, 16, 32]);
        assert_eq!(growth, 0x10);
    }

    #[test]
    fn processes_words_falloff_target_fields_and_pairs() {
        let mut targets = vec![
            target(0x800, 0, 0x40, 1),
            target(0, WMO_SCENE_ACTIVE_TARGET_DISTANCE_SKIP_FLAG, 0x20, 0),
            target(0, 0, 0x40, 0),
        ];
        let falloff = vec![WmoSceneActiveFalloffEntry {
            active: true,
            center: [1.0, 1.0, 1.0],
            inner_radius: 0.5,
            outer_radius: 4.0,
            power: 0.5,
        }];
        let mut state = WmoSceneActiveTargetState::new();
        state
            .process_child(0, 0, &child(Some(0), 0x8000), &mut targets, &falloff, true)
            .expect("target0");
        state
            .process_child(0, 1, &child(Some(1), 0xffff), &mut targets, &falloff, true)
            .expect("target1");
        state
            .process_child(0, 2, &child(Some(2), 0), &mut targets, &falloff, true)
            .expect("target2");
        state
            .process_child(0, 3, &child(Some(2), 0x8000), &mut targets, &[], false)
            .expect("target2 secondary off");
        state
            .process_child(0, 4, &child(None, 0xffff), &mut targets, &falloff, true)
            .expect("none");
        let result = state.finish(&targets);
        assert_eq!(result.events.len(), 3);
        assert_eq!(result.events[0].target, 0);
        assert_eq!(result.events[0].word, 0x8000);
        assert_eq!(result.events[0].payload_scale, 1.0);
        assert!(result.events[0].bound_update);
        assert!(result.events[0].state_update);
        assert_eq!(result.events[0].pair_state, Some(0x2222));
        assert_eq!(result.pairs.len(), 3);
        assert_eq!(
            result.pairs[0],
            WmoSceneActiveTargetPair {
                payload: 0x1111,
                state: Some(0x2222),
            }
        );
        assert_eq!(
            result.pairs[1],
            WmoSceneActiveTargetPair {
                payload: 0x1111,
                state: None,
            }
        );
        assert_eq!(result.pairs[2], result.pairs[1]);
        assert_eq!(result.skipped_zero_word, 1);
        assert_eq!(result.distance_cull_skips, 1);
        assert_eq!(result.distance_evaluations, 1);
        assert_eq!(result.bound_updates, 1);
        assert_eq!(result.state_updates, 1);
        assert!(result.target_factors[0] > 0.0 && result.target_factors[0] < 1.0);
        assert!(result.target_factors[1] > 0.0);
        assert!(result.target_factors[2] > 0.0);
        assert_eq!(result.pair_capacity, 4);
        assert_eq!(result.pair_growth, 0);
        assert_eq!(result.pair_reserve_growths, 3);
    }

    #[test]
    fn zero_factor_skips_and_missing_target_errors() {
        let mut targets = vec![target(0, 0, 0x40, 0)];
        let falloff = vec![WmoSceneActiveFalloffEntry {
            active: true,
            center: [0.0, 0.0, 0.0],
            inner_radius: 2.0,
            outer_radius: 4.0,
            power: 1.0,
        }];
        let mut state = WmoSceneActiveTargetState::new();
        state
            .process_child(0, 0, &child(Some(0), 0xffff), &mut targets, &falloff, true)
            .expect("zero factor");
        let result = state.finish(&targets);
        assert_eq!(result.events.len(), 0);
        assert_eq!(result.skipped_zero_factor, 1);
        let mut empty_targets = Vec::new();
        let mut state = WmoSceneActiveTargetState::new();
        let error = state
            .process_child(
                0,
                0,
                &child(Some(4), 0xffff),
                &mut empty_targets,
                &[],
                false,
            )
            .expect_err("missing target");
        assert_eq!(
            error,
            WmoSceneListError::ActiveTargetOutOfBounds {
                index: 4,
                targets: 0,
            }
        );
    }
}
