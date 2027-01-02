//! Pinned WMO M2 scene-list population and filtering.
//!
//! Reconstructed from the 1.60.1/71619 scene-list population routine
//! `0x141c5c350` and the pointer-vector grow helper `0x141c3c900`.
//! The scene list itself is vector slot 5 in the source object:
//!
//! - descriptor scene flags at `+0x10` (bit `0x40` required);
//! - model pointer array at `+0x20`, selected by slot byte `+0x85`;
//! - bounds min at `+0x64..+0x6c`, max at `+0x70..+0x78`;
//! - visit stamp at `+0x98`;
//! - vector count at `+0x458`, data pointer at `+0x460`,
//!   capacity at `+0x468`, growth block at `+0x470`;
//! - selected model instance `+0x42` word must not be `0xff`;
//! - selected model instance `+0x1a4` batch count must be non-zero.
//!
//! The routine appends descriptor indices in source-array order while the
//! descriptor survives the optional visibility gate and overlaps the query
//! box.

use std::fmt;

/// Descriptor scene flag word offset (`+0x10`).
pub const WMO_SCENE_LIST_DESCRIPTOR_SCENE_FLAGS_OFFSET: usize = 0x10;
/// Descriptor model pointer array offset (`+0x20`).
pub const WMO_SCENE_LIST_DESCRIPTOR_MODEL_PTR_ARRAY_OFFSET: usize = 0x20;
/// Descriptor bounds min offset (`+0x64`).
pub const WMO_SCENE_LIST_DESCRIPTOR_BOUNDS_MIN_OFFSET: usize = 0x64;
/// Descriptor bounds max offset (`+0x70`).
pub const WMO_SCENE_LIST_DESCRIPTOR_BOUNDS_MAX_OFFSET: usize = 0x70;
/// Descriptor model slot byte offset (`+0x85`).
pub const WMO_SCENE_LIST_DESCRIPTOR_MODEL_SLOT_OFFSET: usize = 0x85;
/// Descriptor frame visit stamp offset (`+0x98`).
pub const WMO_SCENE_LIST_DESCRIPTOR_VISIT_STAMP_OFFSET: usize = 0x98;
/// Model instance gating word offset (`+0x42`).
pub const WMO_SCENE_LIST_MODEL_INSTANCE_SLOT_WORD_OFFSET: usize = 0x42;
/// Model instance batch count offset (`+0x1a4`).
pub const WMO_SCENE_LIST_MODEL_INSTANCE_BATCH_COUNT_OFFSET: usize = 0x1a4;
/// Scene-list vector count offset (`+0x458`).
pub const WMO_SCENE_LIST_VECTOR_COUNT_OFFSET: usize = 0x458;
/// Scene-list vector data pointer offset (`+0x460`).
pub const WMO_SCENE_LIST_VECTOR_PTR_OFFSET: usize = 0x460;
/// Scene-list vector capacity offset (`+0x468`).
pub const WMO_SCENE_LIST_VECTOR_CAPACITY_OFFSET: usize = 0x468;
/// Scene-list vector growth block offset (`+0x470`).
pub const WMO_SCENE_LIST_VECTOR_GROWTH_OFFSET: usize = 0x470;

/// Descriptor scene flag bit required by `0x141c5c3dd`.
pub const WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE: u32 = 0x40;
/// Model instance word value rejected by `0x141c5c3f3`.
pub const WMO_SCENE_LIST_MODEL_INSTANCE_SENTINEL: u16 = 0x00ff;
/// Visibility object flags bit gating the optional masks (`+0x10`).
pub const WMO_SCENE_LIST_VISIBILITY_GATE_FLAG: u8 = 0x40;
/// Visibility state-word reject mask tested at `0x141c5c3b0`.
pub const WMO_SCENE_LIST_VISIBILITY_STATE_MASK: u32 = 0x0440_2080;
/// Visibility mask-word reject bit tested at `0x141c5c3c4`.
pub const WMO_SCENE_LIST_VISIBILITY_MASK_BIT: u32 = 0x100;
/// Small-allocation growth threshold used by `0x141c3c900`.
pub const WMO_SCENE_LIST_VECTOR_SMALL_THRESHOLD: u32 = 0x20;

/// Query box passed in `r8`; source stores min at `+0x00` and max at `+0x0c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneListBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl WmoSceneListBounds {
    /// Bounds covering all finite coordinates.
    #[must_use]
    pub fn all() -> Self {
        Self {
            min: [f32::MIN; 3],
            max: [f32::MAX; 3],
        }
    }
}

/// One scene descriptor as consumed by `0x141c5c350`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneListCandidate {
    pub scene_flag_word: u32,
    pub model_slot: u8,
    pub model_slot_word: u16,
    pub model_batch_count: u32,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub visit_stamp: u32,
}

/// Parallel visibility words read from the source visibility object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneListVisibilityFilter {
    /// Flags at visibility object `+0x10`; bit `0x40` enables the masks.
    pub flags: u8,
    /// Dword at `[+0x210] + index * 0x20`.
    pub state_words: Vec<u32>,
    /// Dword at `[+0x218] + index * 8`.
    pub mask_words: Vec<u32>,
}

impl WmoSceneListVisibilityFilter {
    /// Whether the visibility state/mask gates run.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.flags & WMO_SCENE_LIST_VISIBILITY_GATE_FLAG != 0
    }

    /// Whether candidate `index` is rejected by the optional visibility gates.
    ///
    /// # Panics
    ///
    /// Panics when the filter is enabled and either word array does not
    /// contain `index`. Callers normally validate lengths before iteration.
    #[must_use]
    pub fn rejects(&self, index: usize) -> bool {
        self.enabled()
            && (self.state_words[index] & WMO_SCENE_LIST_VISIBILITY_STATE_MASK != 0
                || self.mask_words[index] & WMO_SCENE_LIST_VISIBILITY_MASK_BIT != 0)
    }
}

/// Errors returned while populating the typed scene list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmoSceneListError {
    /// Visibility filtering is enabled but an indexed word array is short.
    VisibilityLengthMismatch {
        kind: &'static str,
        candidates: usize,
        words: usize,
    },
    /// A hierarchy bucket entry referenced a missing container index.
    HierarchyContainerOutOfBounds { index: usize, containers: usize },
    /// A branch-A source child referenced a missing target index.
    ActiveTargetOutOfBounds { index: usize, targets: usize },
    /// A bucket source count exceeds its entry or record array.
    BucketSourceOutOfBounds {
        count: usize,
        entries: usize,
        records: usize,
    },
}

impl fmt::Display for WmoSceneListError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VisibilityLengthMismatch {
                kind,
                candidates,
                words,
            } => write!(
                formatter,
                "scene-list visibility {kind} array has {words} words for {candidates} candidates"
            ),
            Self::HierarchyContainerOutOfBounds { index, containers } => write!(
                formatter,
                "scene-list hierarchy container index {index} is outside {containers} containers"
            ),
            Self::ActiveTargetOutOfBounds { index, targets } => write!(
                formatter,
                "scene-active target index {index} is outside {targets} targets"
            ),
            Self::BucketSourceOutOfBounds {
                count,
                entries,
                records,
            } => write!(
                formatter,
                "bucket source count {count} exceeds {entries} entries / {records} records"
            ),
        }
    }
}

impl std::error::Error for WmoSceneListError {}

/// Result of populating the scene-list pointer vector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneListSelection {
    /// Selected candidate indices in source order.
    pub indices: Vec<usize>,
    /// Final vector capacity stored at `+0x468`.
    pub capacity: u32,
    /// Final growth block stored at `+0x470`.
    pub growth: u32,
    /// Number of reserve calls that increased capacity.
    pub reserve_growths: usize,
}

/// Reproduce one `comiss a, b; jb` rejection test (unordered rejects).
pub(crate) fn comiss_below(a: f32, b: f32) -> bool {
    a.is_nan() || b.is_nan() || a < b
}

/// Reproduce one `comiss a, b; ja` rejection test (unordered does not reject).
pub(crate) fn comiss_above(a: f32, b: f32) -> bool {
    !a.is_nan() && !b.is_nan() && a > b
}

pub(crate) fn bounds_overlap_arrays(
    query: &WmoSceneListBounds,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
) -> bool {
    for axis in 0..3 {
        if comiss_below(query.max[axis], bounds_min[axis]) {
            return false;
        }
        if comiss_above(query.min[axis], bounds_max[axis]) {
            return false;
        }
    }
    true
}

fn bounds_overlap(query: &WmoSceneListBounds, candidate: &WmoSceneListCandidate) -> bool {
    bounds_overlap_arrays(query, candidate.bounds_min, candidate.bounds_max)
}

pub(crate) fn validate_visibility(
    candidate_count: usize,
    visibility: Option<&WmoSceneListVisibilityFilter>,
) -> Result<(), WmoSceneListError> {
    if let Some(filter) = visibility.filter(|filter| filter.enabled()) {
        if filter.state_words.len() < candidate_count {
            return Err(WmoSceneListError::VisibilityLengthMismatch {
                kind: "state",
                candidates: candidate_count,
                words: filter.state_words.len(),
            });
        }
        if filter.mask_words.len() < candidate_count {
            return Err(WmoSceneListError::VisibilityLengthMismatch {
                kind: "mask",
                candidates: candidate_count,
                words: filter.mask_words.len(),
            });
        }
    }
    Ok(())
}

/// Append accepted candidate indices into an in-progress scene-list vector.
///
/// Returns only the local indices accepted for this candidate slice; the
/// vector `count`, `capacity`, `growth`, and `reserve_growths` state carries
/// across calls so hierarchy traversal can append multiple containers into
/// the same pointer vector.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_scene_list_candidates(
    candidates: &[WmoSceneListCandidate],
    query: WmoSceneListBounds,
    visibility: Option<&WmoSceneListVisibilityFilter>,
    count: &mut u32,
    capacity: &mut u32,
    growth: &mut u32,
    reserve_growths: &mut usize,
) -> Result<Vec<usize>, WmoSceneListError> {
    validate_visibility(candidates.len(), visibility)?;
    let mut indices = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if visibility.is_some_and(|filter| filter.rejects(index)) {
            continue;
        }
        if candidate.scene_flag_word & WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE == 0 {
            continue;
        }
        if candidate.model_slot_word == WMO_SCENE_LIST_MODEL_INSTANCE_SENTINEL {
            continue;
        }
        if candidate.model_batch_count == 0 {
            continue;
        }
        if !bounds_overlap(&query, candidate) {
            continue;
        }
        let (new_capacity, new_growth) =
            pinned_scene_list_vector_reserve(*count, *capacity, *growth, 1);
        if new_capacity != *capacity {
            *reserve_growths += 1;
        }
        *capacity = new_capacity;
        *growth = new_growth;
        *count += 1;
        indices.push(index);
    }
    Ok(indices)
}

/// Reconstruct the pointer-vector reserve logic in `0x141c3c900`.
///
/// Returns `(capacity, stored_growth)`. For a zero growth block and a
/// required count below `0x20`, `0x141c3c900` computes a local block size
/// without storing it; for a required count of at least `0x20` it stores
/// `0x20` in the growth field.
#[must_use]
pub fn pinned_scene_list_vector_reserve(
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
    } else if required >= WMO_SCENE_LIST_VECTOR_SMALL_THRESHOLD {
        stored_growth = WMO_SCENE_LIST_VECTOR_SMALL_THRESHOLD;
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

/// Populate the scene list from typed candidates using pinned
/// `0x141c5c350` selection gates.
///
/// # Errors
///
/// Returns [`WmoSceneListError::VisibilityLengthMismatch`] when the
/// visibility gate is enabled and either word array is shorter than
/// `candidates`.
pub fn pinned_scene_list_populate(
    candidates: &[WmoSceneListCandidate],
    query: WmoSceneListBounds,
    visibility: Option<&WmoSceneListVisibilityFilter>,
) -> Result<WmoSceneListSelection, WmoSceneListError> {
    let mut count = 0u32;
    let mut capacity = 0u32;
    let mut growth = 0u32;
    let mut reserve_growths = 0usize;
    let indices = append_scene_list_candidates(
        candidates,
        query,
        visibility,
        &mut count,
        &mut capacity,
        &mut growth,
        &mut reserve_growths,
    )?;
    Ok(WmoSceneListSelection {
        indices,
        capacity,
        growth,
        reserve_growths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(bounds_min: [f32; 3], bounds_max: [f32; 3]) -> WmoSceneListCandidate {
        WmoSceneListCandidate {
            scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
            model_slot: 0,
            model_slot_word: 0,
            model_batch_count: 1,
            bounds_min,
            bounds_max,
            visit_stamp: 0,
        }
    }

    #[test]
    fn vector_reserve_matches_pinned_growth_sequence() {
        let mut capacity = 0u32;
        let mut growth = 0u32;
        let mut capacities = Vec::new();
        for count in 0..40u32 {
            let (next_capacity, next_growth) =
                pinned_scene_list_vector_reserve(count, capacity, growth, 1);
            if next_capacity != capacity {
                capacities.push(next_capacity);
            }
            capacity = next_capacity;
            growth = next_growth;
        }
        assert_eq!(capacities, vec![1, 2, 4, 8, 16, 32, 64]);
        assert_eq!(growth, 0x20);
    }

    #[test]
    fn filters_by_flags_model_state_and_bounds() {
        let mut candidates = vec![
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            candidate([2.0, 0.0, 0.0], [3.0, 1.0, 1.0]),
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
        ];
        candidates[2].scene_flag_word = 0;
        candidates[3].model_slot_word = 0x00ff;
        let query = WmoSceneListBounds {
            min: [-0.5, -0.5, -0.5],
            max: [1.5, 1.5, 1.5],
        };
        let empty_visibility = WmoSceneListVisibilityFilter {
            flags: 0,
            state_words: Vec::new(),
            mask_words: Vec::new(),
        };
        let selection = pinned_scene_list_populate(&candidates, query, Some(&empty_visibility))
            .expect("selection");
        assert_eq!(selection.indices, vec![0]);
        assert_eq!(selection.capacity, 1);
    }

    #[test]
    fn visibility_gate_filters_state_and_mask_words() {
        let candidates = vec![
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
        ];
        let filter = WmoSceneListVisibilityFilter {
            flags: WMO_SCENE_LIST_VISIBILITY_GATE_FLAG,
            state_words: vec![0, 0x2000, 0],
            mask_words: vec![0, 0, 0x100],
        };
        let selection =
            pinned_scene_list_populate(&candidates, WmoSceneListBounds::all(), Some(&filter))
                .expect("selection");
        assert_eq!(selection.indices, vec![0]);
        let disabled = WmoSceneListVisibilityFilter { flags: 0, ..filter };
        let selection =
            pinned_scene_list_populate(&candidates, WmoSceneListBounds::all(), Some(&disabled))
                .expect("selection");
        assert_eq!(selection.indices, vec![0, 1, 2]);
    }

    #[test]
    fn visibility_length_mismatch_is_an_error() {
        let candidates = vec![candidate([0.0; 3], [1.0; 3])];
        let filter = WmoSceneListVisibilityFilter {
            flags: WMO_SCENE_LIST_VISIBILITY_GATE_FLAG,
            state_words: vec![0; 2],
            mask_words: Vec::new(),
        };
        let error =
            pinned_scene_list_populate(&candidates, WmoSceneListBounds::all(), Some(&filter))
                .expect_err("missing mask word");
        assert_eq!(
            error,
            WmoSceneListError::VisibilityLengthMismatch {
                kind: "mask",
                candidates: 1,
                words: 0,
            }
        );
    }

    #[test]
    fn bounds_checks_match_comiss_unordered_semantics() {
        let mut candidate = candidate([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        let query = WmoSceneListBounds {
            min: [f32::NAN, 0.0, 0.0],
            max: [1.0, f32::NAN, 1.0],
        };
        // The max-side `ja` test does not reject NaN; the min-side `jb`
        // test does reject NaN.
        let selection =
            pinned_scene_list_populate(&[candidate.clone()], query, None).expect("selection");
        assert!(selection.indices.is_empty());
        candidate.bounds_min[0] = f32::NAN;
        let selection = pinned_scene_list_populate(&[candidate], WmoSceneListBounds::all(), None)
            .expect("selection");
        assert!(selection.indices.is_empty());
    }
}
