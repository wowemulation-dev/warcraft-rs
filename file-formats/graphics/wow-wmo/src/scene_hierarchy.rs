//! Pinned WMO scene-hierarchy traversal and query-volume gating.
//!
//! Reconstructed from `0x141c5c110` (scene node/bucket traversal into
//! `0x141c5c350`) and `0x141c5aed0` (query-volume and enable gate).
//!
//! The source hierarchy layouts consumed by `0x141c5c110` are:
//!
//! - node flags dword at `+0x58` (bit `0x200` required);
//! - node bounds min at `+0x90..+0x98`, max at `+0x9c..+0xa4`;
//! - node cull flags byte at `+0x48` (bit `0x10` skips the node);
//! - node bucket list head at `+0xb8`;
//! - bucket count byte at `+0x00`, next bucket pointer at `+0x08`;
//! - bucket entry bounds at `+0xe0`, stride `0x18` (min at `+0x00`,
//!   max at `+0x0c`);
//! - bucket entry container pointer array at `+0x260`;
//! - container scene flags dword at `+0x10` (bit `0x40` required);
//! - container frame visit stamp at `+0x98`;
//! - container candidate array pointer at `+0x188`, count at `+0x198`;
//! - container visibility pointer at `+0x58`.
//!
//! The source hierarchy root iteration uses a tagged pointer at
//! `[root+0x30]` and a signed dword offset at `[root+0x20]` to advance.
//! The typed API models the resulting ordered node list directly.

use crate::scene_list::{
    WmoSceneListBounds, WmoSceneListCandidate, WmoSceneListError, WmoSceneListVisibilityFilter,
    append_scene_list_candidates, bounds_overlap_arrays,
};

/// Hierarchy node flags word offset (`+0x58`).
pub const WMO_SCENE_HIERARCHY_NODE_FLAGS_OFFSET: usize = 0x58;
/// Hierarchy node active flag tested at `0x141c5c1ac`.
pub const WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE: u32 = 0x200;
/// Hierarchy node cull flags byte offset (`+0x48`).
pub const WMO_SCENE_HIERARCHY_NODE_CULL_FLAGS_OFFSET: usize = 0x48;
/// Hierarchy node cull flag bit tested at `0x141c5c224`.
pub const WMO_SCENE_HIERARCHY_NODE_CULL_FLAG: u8 = 0x10;
/// Hierarchy node bounds min offset (`+0x90`).
pub const WMO_SCENE_HIERARCHY_NODE_BOUNDS_MIN_OFFSET: usize = 0x90;
/// Hierarchy node bounds max offset (`+0x9c`).
pub const WMO_SCENE_HIERARCHY_NODE_BOUNDS_MAX_OFFSET: usize = 0x9c;
/// Hierarchy node bucket list pointer offset (`+0xb8`).
pub const WMO_SCENE_HIERARCHY_NODE_BUCKET_PTR_OFFSET: usize = 0xb8;
/// Bucket signed count byte offset (`+0x00`).
pub const WMO_SCENE_HIERARCHY_BUCKET_COUNT_OFFSET: usize = 0x00;
/// Bucket next linked pointer offset (`+0x08`).
pub const WMO_SCENE_HIERARCHY_BUCKET_NEXT_OFFSET: usize = 0x08;
/// Bucket entry bounds array offset (`+0xe0`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_BOUNDS_OFFSET: usize = 0xe0;
/// Bucket entry bounds stride.
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_BOUNDS_STRIDE: usize = 0x18;
/// Bucket entry container pointer array offset (`+0x260`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_CONTAINER_OFFSET: usize = 0x260;
/// Container visibility pointer offset (`+0x58`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_VISIBILITY_PTR_OFFSET: usize = 0x58;
/// Container candidate pointer array offset (`+0x188`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_CANDIDATE_PTR_OFFSET: usize = 0x188;
/// Container candidate count offset (`+0x198`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_CANDIDATE_COUNT_OFFSET: usize = 0x198;
/// Visibility flags offset (`+0x10`).
pub const WMO_SCENE_HIERARCHY_VISIBILITY_FLAGS_OFFSET: usize = 0x10;
/// Visibility state-word pointer offset (`+0x210`).
pub const WMO_SCENE_HIERARCHY_VISIBILITY_STATE_PTR_OFFSET: usize = 0x210;
/// Visibility mask-word pointer offset (`+0x218`).
pub const WMO_SCENE_HIERARCHY_VISIBILITY_MASK_PTR_OFFSET: usize = 0x218;
/// Query enable flag tested at `0x141c5aed6` (`this+0x180`).
pub const WMO_SCENE_HIERARCHY_QUERY_ENABLE_FLAG: u8 = 0x02;
/// Query volume offset from the outer view pointer (`+0x17a44`).
pub const WMO_SCENE_HIERARCHY_QUERY_VOLUME_OFFSET: usize = 0x17a44;

/// Query-box volume gate from `0x141c5aed0`.
#[must_use]
pub fn pinned_scene_hierarchy_query_volume_positive(query: WmoSceneListBounds) -> bool {
    let dx = query.max[0] - query.min[0];
    let dy = query.max[1] - query.min[1];
    let dz = query.max[2] - query.min[2];
    ((dy * dx) * dz) > 0.0
}

/// One bucket entry: optional container index and its query bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneHierarchyBucketEntry {
    pub container: Option<usize>,
    pub bounds: WmoSceneListBounds,
}

/// One bucket linked from a hierarchy node.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneHierarchyBucket {
    pub entries: Vec<WmoSceneHierarchyBucketEntry>,
}

/// One scene-hierarchy cull node.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneHierarchyNode {
    pub flags_word: u32,
    pub flags_byte: u8,
    pub bounds: WmoSceneListBounds,
    pub buckets: Vec<WmoSceneHierarchyBucket>,
}

/// One scene-list container referenced by bucket entries.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneHierarchyContainer {
    pub scene_flag_word: u32,
    pub visit_stamp: u32,
    pub visibility: Option<WmoSceneListVisibilityFilter>,
    pub candidates: Vec<WmoSceneListCandidate>,
}

/// One descriptor selected by hierarchy traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneHierarchySelection {
    pub container: usize,
    pub candidate: usize,
}

/// Result of one `0x141c5c110` hierarchy traversal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneHierarchyResult {
    pub selected: Vec<WmoSceneHierarchySelection>,
    pub capacity: u32,
    pub growth: u32,
    pub reserve_growths: usize,
    pub frame_stamp: u32,
    pub query_volume_positive: bool,
    pub nodes_considered: usize,
    pub nodes_rejected_flag: usize,
    pub nodes_rejected_bounds: usize,
    pub nodes_rejected_cull_flag: usize,
    pub buckets_considered: usize,
    pub bucket_entries_rejected_bounds: usize,
    pub bucket_entries_collected: usize,
    pub containers_considered: usize,
    pub containers_rejected_flag: usize,
    pub containers_deduped: usize,
    pub container_visit_stamps: Vec<u32>,
}

fn result_with_stamps(
    containers: &[WmoSceneHierarchyContainer],
    query_volume_positive: bool,
) -> WmoSceneHierarchyResult {
    WmoSceneHierarchyResult {
        selected: Vec::new(),
        capacity: 0,
        growth: 0,
        reserve_growths: 0,
        frame_stamp: 0,
        query_volume_positive,
        nodes_considered: 0,
        nodes_rejected_flag: 0,
        nodes_rejected_bounds: 0,
        nodes_rejected_cull_flag: 0,
        buckets_considered: 0,
        bucket_entries_rejected_bounds: 0,
        bucket_entries_collected: 0,
        containers_considered: 0,
        containers_rejected_flag: 0,
        containers_deduped: 0,
        container_visit_stamps: containers
            .iter()
            .map(|container| container.visit_stamp)
            .collect(),
    }
}

/// Traverse typed hierarchy nodes and append selected descriptors through
/// pinned `0x141c5c350` population gates.
///
/// `frame_counter` is incremented once per non-empty traversal, and container
/// visit stamps deduplicate containers across nodes and buckets during the
/// same traversal.
///
/// # Errors
///
/// Returns [`WmoSceneListError`] when a container visibility array is short
/// or a bucket entry references a missing container.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_hierarchy_collect(
    nodes: &[WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
    query: WmoSceneListBounds,
    frame_counter: &mut u32,
) -> Result<WmoSceneHierarchyResult, WmoSceneListError> {
    let volume_positive = pinned_scene_hierarchy_query_volume_positive(query);
    let mut result = result_with_stamps(containers, volume_positive);
    if !volume_positive || nodes.is_empty() {
        return Ok(result);
    }
    *frame_counter = frame_counter.wrapping_add(1);
    let frame_stamp = *frame_counter;
    result.frame_stamp = frame_stamp;
    let mut count = 0u32;
    let mut capacity = 0u32;
    let mut growth = 0u32;
    let mut reserve_growths = 0usize;
    for node in nodes {
        result.nodes_considered += 1;
        if node.flags_word & WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE == 0 {
            result.nodes_rejected_flag += 1;
            continue;
        }
        if !bounds_overlap_arrays(&query, node.bounds.min, node.bounds.max) {
            result.nodes_rejected_bounds += 1;
            continue;
        }
        if node.flags_byte & WMO_SCENE_HIERARCHY_NODE_CULL_FLAG != 0 {
            result.nodes_rejected_cull_flag += 1;
            continue;
        }
        for bucket in &node.buckets {
            result.buckets_considered += 1;
            let mut collected = Vec::new();
            for entry in &bucket.entries {
                let Some(container_index) = entry.container else {
                    continue;
                };
                if container_index >= containers.len() {
                    return Err(WmoSceneListError::HierarchyContainerOutOfBounds {
                        index: container_index,
                        containers: containers.len(),
                    });
                }
                if !bounds_overlap_arrays(&query, entry.bounds.min, entry.bounds.max) {
                    result.bucket_entries_rejected_bounds += 1;
                    continue;
                }
                collected.push(container_index);
            }
            result.bucket_entries_collected += collected.len();
            for container_index in collected {
                result.containers_considered += 1;
                let container = &mut containers[container_index];
                if container.scene_flag_word & crate::scene_list::WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE
                    == 0
                {
                    result.containers_rejected_flag += 1;
                    continue;
                }
                if container.visit_stamp == frame_stamp {
                    result.containers_deduped += 1;
                    continue;
                }
                container.visit_stamp = frame_stamp;
                let local = append_scene_list_candidates(
                    &container.candidates,
                    query,
                    container.visibility.as_ref(),
                    &mut count,
                    &mut capacity,
                    &mut growth,
                    &mut reserve_growths,
                )?;
                for candidate in local {
                    result.selected.push(WmoSceneHierarchySelection {
                        container: container_index,
                        candidate,
                    });
                }
            }
        }
    }
    result.capacity = capacity;
    result.growth = growth;
    result.reserve_growths = reserve_growths;
    result.container_visit_stamps = containers.iter().map(|c| c.visit_stamp).collect();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_list::{WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE, WMO_SCENE_LIST_VISIBILITY_GATE_FLAG};

    fn bounds(min: [f32; 3], max: [f32; 3]) -> WmoSceneListBounds {
        WmoSceneListBounds { min, max }
    }

    fn candidate(min: f32, max: f32) -> WmoSceneListCandidate {
        WmoSceneListCandidate {
            scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
            model_slot: 0,
            model_slot_word: 0,
            model_batch_count: 1,
            bounds_min: [min, 0.0, 0.0],
            bounds_max: [max, 1.0, 1.0],
            visit_stamp: 0,
        }
    }

    #[test]
    fn query_volume_gate_matches_positive_box() {
        assert!(pinned_scene_hierarchy_query_volume_positive(bounds(
            [0.0; 3], [1.0; 3]
        )));
        assert!(!pinned_scene_hierarchy_query_volume_positive(bounds(
            [0.0; 3],
            [0.0, 1.0, 1.0]
        )));
        let nan = bounds([f32::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]);
        assert!(!pinned_scene_hierarchy_query_volume_positive(nan));
    }

    #[test]
    fn hierarchy_filters_nodes_buckets_containers_and_dedupes() {
        let query = bounds([-1.0; 3], [3.0; 3]);
        let mut containers = vec![
            WmoSceneHierarchyContainer {
                scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
                visit_stamp: 0,
                visibility: Some(WmoSceneListVisibilityFilter {
                    flags: WMO_SCENE_LIST_VISIBILITY_GATE_FLAG,
                    state_words: vec![0, 0x2000],
                    mask_words: vec![0, 0],
                }),
                candidates: vec![candidate(0.0, 1.0), candidate(0.0, 1.0)],
            },
            WmoSceneHierarchyContainer {
                scene_flag_word: 0,
                visit_stamp: 0,
                visibility: None,
                candidates: vec![candidate(0.0, 1.0)],
            },
            WmoSceneHierarchyContainer {
                scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
                visit_stamp: 0,
                visibility: None,
                candidates: vec![candidate(10.0, 11.0)],
            },
        ];
        let active = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: vec![
                WmoSceneHierarchyBucket {
                    entries: vec![
                        WmoSceneHierarchyBucketEntry {
                            container: Some(0),
                            bounds: bounds([-1.0; 3], [2.0; 3]),
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: Some(1),
                            bounds: bounds([-1.0; 3], [2.0; 3]),
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: None,
                            bounds: bounds([-1.0; 3], [2.0; 3]),
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: Some(2),
                            bounds: bounds([20.0; 3], [21.0; 3]),
                        },
                    ],
                },
                WmoSceneHierarchyBucket {
                    entries: vec![WmoSceneHierarchyBucketEntry {
                        container: Some(0),
                        bounds: bounds([-1.0; 3], [2.0; 3]),
                    }],
                },
            ],
        };
        let flag_rejected = WmoSceneHierarchyNode {
            flags_word: 0,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: Vec::new(),
        };
        let cull_rejected = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: WMO_SCENE_HIERARCHY_NODE_CULL_FLAG,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: Vec::new(),
        };
        let bounds_rejected = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([50.0; 3], [60.0; 3]),
            buckets: Vec::new(),
        };
        let mut frame_counter = 0u32;
        let result = pinned_scene_hierarchy_collect(
            &[flag_rejected, cull_rejected, bounds_rejected, active],
            &mut containers,
            query,
            &mut frame_counter,
        )
        .expect("hierarchy result");
        assert_eq!(result.frame_stamp, 1);
        assert_eq!(frame_counter, 1);
        assert_eq!(
            result.selected,
            vec![WmoSceneHierarchySelection {
                container: 0,
                candidate: 0
            }]
        );
        assert_eq!(result.capacity, 1);
        assert_eq!(result.nodes_considered, 4);
        assert_eq!(result.nodes_rejected_flag, 1);
        assert_eq!(result.nodes_rejected_bounds, 1);
        assert_eq!(result.nodes_rejected_cull_flag, 1);
        assert_eq!(result.buckets_considered, 2);
        assert_eq!(result.bucket_entries_rejected_bounds, 1);
        assert_eq!(result.bucket_entries_collected, 3);
        assert_eq!(result.containers_considered, 3);
        assert_eq!(result.containers_rejected_flag, 1);
        assert_eq!(result.containers_deduped, 1);
        assert_eq!(result.container_visit_stamps, vec![1, 0, 0]);
    }

    #[test]
    fn hierarchy_short_circuits_non_positive_query_volume() {
        let mut containers = vec![WmoSceneHierarchyContainer {
            scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
            visit_stamp: 0,
            visibility: None,
            candidates: vec![candidate(0.0, 1.0)],
        }];
        let node = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: vec![WmoSceneHierarchyBucket {
                entries: vec![WmoSceneHierarchyBucketEntry {
                    container: Some(0),
                    bounds: bounds([-2.0; 3], [2.0; 3]),
                }],
            }],
        };
        let mut frame_counter = 7u32;
        let result = pinned_scene_hierarchy_collect(
            &[node],
            &mut containers,
            bounds([0.0; 3], [0.0, 1.0, 1.0]),
            &mut frame_counter,
        )
        .expect("hierarchy result");
        assert!(!result.query_volume_positive);
        assert_eq!(result.frame_stamp, 0);
        assert_eq!(frame_counter, 7);
        assert!(result.selected.is_empty());
        assert_eq!(result.container_visit_stamps, vec![0]);
    }

    #[test]
    fn hierarchy_rejects_missing_container_index() {
        let mut containers = Vec::new();
        let node = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: vec![WmoSceneHierarchyBucket {
                entries: vec![WmoSceneHierarchyBucketEntry {
                    container: Some(3),
                    bounds: bounds([-2.0; 3], [2.0; 3]),
                }],
            }],
        };
        let mut frame_counter = 0u32;
        let error = pinned_scene_hierarchy_collect(
            &[node],
            &mut containers,
            bounds([-1.0; 3], [3.0; 3]),
            &mut frame_counter,
        )
        .expect_err("missing container");
        assert_eq!(
            error,
            WmoSceneListError::HierarchyContainerOutOfBounds {
                index: 3,
                containers: 0,
            }
        );
    }
}
