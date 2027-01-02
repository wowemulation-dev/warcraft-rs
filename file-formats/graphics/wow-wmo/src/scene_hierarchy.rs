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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::scene_active_payload::WmoSceneActivePayloadRuntime;
use crate::scene_active_target::{
    WmoSceneActiveFalloffEntry, WmoSceneActiveTarget, WmoSceneActiveTargetResult,
    WmoSceneActiveTargetState,
};
use crate::scene_list::{
    WmoSceneListBounds, WmoSceneListCandidate, WmoSceneListError, WmoSceneListVisibilityFilter,
    append_scene_list_candidates, bounds_overlap_arrays, pinned_scene_list_vector_reserve,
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
/// Hierarchy node timestamp field written by active rebuild (`+0x5c`).
pub const WMO_SCENE_HIERARCHY_NODE_TIMESTAMP_OFFSET: usize = 0x5c;
/// Source-object linked-list head offset (`+0xf0`).
pub const WMO_SCENE_HIERARCHY_NODE_SOURCE_LIST_PTR_OFFSET: usize = 0xf0;
/// Source-object child count byte offset (`+0x38`).
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_COUNT_OFFSET: usize = 0x38;
/// Source-object child flags array offset (`+0x40`).
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_FLAGS_OFFSET: usize = 0x40;
/// Source-object child word array offset (`+0x90`).
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_WORD_OFFSET: usize = 0x90;
/// Source-object child word stride (`+0x90 + index*8`).
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_WORD_STRIDE: usize = 0x08;
/// Source-object child bounds array offset (`+0x110`).
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_BOUNDS_OFFSET: usize = 0x110;
/// Source-object child bounds stride.
pub const WMO_SCENE_HIERARCHY_SOURCE_CHILD_BOUNDS_STRIDE: usize = 0x18;
/// Bucket entry flags array offset (`+0x10`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAGS_OFFSET: usize = 0x10;
/// Bucket entry word array offset (`+0x60`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_WORD_OFFSET: usize = 0x60;
/// Bucket entry word stride (`+0x60 + index*8`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_WORD_STRIDE: usize = 0x08;
/// Container active frame field offset (`+0x9c`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_ACTIVE_FRAME_OFFSET: usize = 0x9c;
/// Container frustum bounds offset (`+0xb0`, six f32 min/max).
pub const WMO_SCENE_HIERARCHY_CONTAINER_BOUNDS_OFFSET: usize = 0xb0;
/// Container flag byte offset (`+0xac`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_FLAG_BYTE_OFFSET: usize = 0xac;
/// Container flag byte bit propagated to slot/node (`+0xac & 0x08`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_FLAG_MERGE: u8 = 0x08;
/// Node flags word bit set when a merged container flag is active (`+0x58`).
pub const WMO_SCENE_HIERARCHY_NODE_FLAG_MERGED: u32 = 0x04;
/// Bucket entry flag bit marking a bound container (`+0x10`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_BOUND: u8 = 0x01;
/// Bucket entry flag bit preventing release while words are zero (`+0x10`).
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_LOCKED: u8 = 0x02;
/// Bucket entry flag bit set from container flag `+0xac & 0x08`.
pub const WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_MERGED: u8 = 0x08;
/// Container merged low word offset (`+0xcc`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_WORD_CC_OFFSET: usize = 0xcc;
/// Container merged high word offset (`+0xce`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_WORD_CE_OFFSET: usize = 0xce;
/// Container cull mask offset (`+0xd4`).
pub const WMO_SCENE_HIERARCHY_CONTAINER_CULL_MASK_OFFSET: usize = 0xd4;
/// Worker update flag enabling branch A (`this+0x180` bit 0).
pub const WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_A: u8 = 0x01;
/// Worker update flag enabling branch B (`this+0x180` bit 1).
pub const WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_B: u8 = 0x02;
/// Node cull flag selecting the source-object branch (`+0x48` bit 4).
pub const WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG: u8 = 0x10;
/// Node cull flag selecting the bucket branch (`+0x48` bit 5).
pub const WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG: u8 = 0x20;
/// Source-object required flag mask in small mode (`ctx+0x15 != 0`).
pub const WMO_SCENE_HIERARCHY_ACTIVE_MASK_SMALL: u8 = 0x31;
/// Source-object required flag mask in normal mode (`ctx+0x15 == 0`).
pub const WMO_SCENE_HIERARCHY_ACTIVE_MASK_NORMAL: u8 = 0x11;
/// Cull mask bits kept by `not mask & 0x3f`.
pub const WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS: u32 = 0x3f;
/// Worker active-list count offset (`+0x3f8`).
pub const WMO_SCENE_HIERARCHY_WORKER_ACTIVE_COUNT_OFFSET: usize = 0x3f8;
/// Worker active-list pointer offset (`+0x400`).
pub const WMO_SCENE_HIERARCHY_WORKER_ACTIVE_PTR_OFFSET: usize = 0x400;
/// Worker frame version offset (`+0x374`).
pub const WMO_SCENE_HIERARCHY_WORKER_FRAME_VERSION_OFFSET: usize = 0x374;
/// Signed dword offset from the hierarchy root (`root+0x20`).
pub const WMO_SCENE_HIERARCHY_ROOT_NEXT_OFFSET: usize = 0x20;
/// Tagged first-node pointer field on the hierarchy root (`root+0x30`).
pub const WMO_SCENE_HIERARCHY_ROOT_TAGGED_POINTER_OFFSET: usize = 0x30;
/// Node next-link base offset before adding the root signed offset.
pub const WMO_SCENE_HIERARCHY_NODE_NEXT_LINK_OFFSET: usize = 0x08;
/// Low tag bit marking a terminal tagged pointer (`test al/dl,1`).
pub const WMO_SCENE_HIERARCHY_TAGGED_POINTER_TERMINAL_BIT: u64 = 0x1;

/// Typed result/error for the root tagged-pointer chain iteration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneHierarchyTaggedChain {
    pub chain: Vec<u64>,
    pub terminal_pointer: u64,
}

/// Error from tagged-pointer hierarchy chain traversal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoSceneHierarchyTaggedError {
    /// The node next-link address was absent from typed memory.
    MissingNextLink { address: u64 },
    /// A cycle repeated a node pointer.
    Cycle { pointer: u64 },
}

impl fmt::Display for WmoSceneHierarchyTaggedError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingNextLink { address } => {
                write!(
                    formatter,
                    "hierarchy tagged next link missing at {address:#x}"
                )
            }
            Self::Cycle { pointer } => {
                write!(formatter, "hierarchy tagged pointer cycle at {pointer:#x}")
            }
        }
    }
}

impl std::error::Error for WmoSceneHierarchyTaggedError {}

/// Terminal test from `0x141c5c156`/`0x141c5c175`: null or low-bit-tagged.
#[must_use]
pub const fn pinned_scene_hierarchy_tagged_pointer_terminal(pointer: u64) -> bool {
    pointer == 0 || (pointer & WMO_SCENE_HIERARCHY_TAGGED_POINTER_TERMINAL_BIT) != 0
}

/// Compute the node next-link address `node + sign_extend(root+0x20) + 8`.
#[must_use]
pub fn pinned_scene_hierarchy_tagged_next_address(node_pointer: u64, root_offset: i32) -> u64 {
    let node_signed = i64::from_ne_bytes(node_pointer.to_ne_bytes());
    let address = node_signed
        .wrapping_add(i64::from(root_offset))
        .wrapping_add(i64::try_from(WMO_SCENE_HIERARCHY_NODE_NEXT_LINK_OFFSET).unwrap_or(0));
    u64::from_ne_bytes(address.to_ne_bytes())
}

/// Reproduce root tagged-pointer node iteration from
/// `0x141c5c12d..0x141c5c1a8`.
pub fn pinned_scene_hierarchy_tagged_chain(
    root_offset: i32,
    first_pointer: u64,
    qwords: &BTreeMap<u64, u64>,
) -> Result<WmoSceneHierarchyTaggedChain, WmoSceneHierarchyTaggedError> {
    let mut chain = Vec::new();
    let mut visited = BTreeSet::new();
    let mut current = first_pointer;
    let mut terminal_pointer = first_pointer;
    while !pinned_scene_hierarchy_tagged_pointer_terminal(current) {
        if !visited.insert(current) {
            return Err(WmoSceneHierarchyTaggedError::Cycle { pointer: current });
        }
        chain.push(current);
        let address = pinned_scene_hierarchy_tagged_next_address(current, root_offset);
        let next = qwords
            .get(&address)
            .copied()
            .ok_or(WmoSceneHierarchyTaggedError::MissingNextLink { address })?;
        terminal_pointer = next;
        current = next;
    }
    Ok(WmoSceneHierarchyTaggedChain {
        chain,
        terminal_pointer,
    })
}

/// Query-box volume gate from `0x141c5aed0`.
#[must_use]
pub fn pinned_scene_hierarchy_query_volume_positive(query: WmoSceneListBounds) -> bool {
    let dx = query.max[0] - query.min[0];
    let dy = query.max[1] - query.min[1];
    let dz = query.max[2] - query.min[2];
    ((dy * dx) * dz) > 0.0
}

/// One source-object child on the branch-A path (`0x141c5b210`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneHierarchySourceChild {
    pub flags: u8,
    /// Smoothed factor word (`+0x90`).
    pub word: u16,
    /// Target gate word (`+0x92`) cleared by `0x141bf3e50`.
    pub word_target: u16,
    /// Word update stamp (`+0x94`).
    pub word_stamp: u32,
    pub bounds: WmoSceneListBounds,
    /// Precomputed result of the optional `0x141c5f390` bounds test when
    /// the active context plane mask is non-zero.
    pub plane_visible: bool,
    /// Target index at source object `+0x410 + child*8`, if non-null.
    pub target: Option<usize>,
}

/// One source object in the node `+0xf0` linked list.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneHierarchySourceObject {
    pub children: Vec<WmoSceneHierarchySourceChild>,
}

/// One bucket entry: optional container index and its query bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneHierarchyBucketEntry {
    pub container: Option<usize>,
    pub bounds: WmoSceneListBounds,
    pub flags: u8,
    pub word_low: u16,
    pub word_high: u16,
    /// Precomputed result of the optional `0x141c5f390` bounds test when
    /// the active context plane mask is non-zero.
    pub plane_visible: bool,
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
    /// Precomputed `0x143a42580` visibility result.
    pub frustum_visible: bool,
    /// Raw `0x143a42580` plane mask; active rebuild stores `!mask & 0x3f`.
    pub frustum_plane_mask: u32,
    /// Precomputed `0x141c5fcf0` result for branch A.
    pub extra_visible: bool,
    /// Node `+0xf0` source-object list for branch A.
    pub source_objects: Vec<WmoSceneHierarchySourceObject>,
}

/// One scene-list container referenced by bucket entries.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneHierarchyContainer {
    pub scene_flag_word: u32,
    pub visit_stamp: u32,
    pub visibility: Option<WmoSceneListVisibilityFilter>,
    pub candidates: Vec<WmoSceneListCandidate>,
    /// Active rebuild frame version (`+0x9c`).
    pub active_frame: u32,
    /// Container bounds min/max at `+0xb0..+0xc8`.
    pub bounds: WmoSceneListBounds,
    /// Container flag byte at `+0xac`.
    pub flag_byte: u8,
    /// Raw `0x143a42580` plane mask for the container bounds.
    pub frustum_mask: u32,
    /// Active rebuild cull mask (`+0xd4`), `!frustum_mask & 0x3f`.
    pub cull_mask: u32,
    /// Merged low word (`+0xcc`).
    pub word_cc: u16,
    /// Merged high word (`+0xce`).
    pub word_ce: u16,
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
    pub tagged_root_offset: Option<i32>,
    pub tagged_first_pointer: u64,
    pub tagged_chain: Vec<u64>,
    pub tagged_terminal_pointer: u64,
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
        tagged_root_offset: None,
        tagged_first_pointer: 0,
        tagged_chain: Vec::new(),
        tagged_terminal_pointer: 0,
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

/// Per-child word state after `0x141bf3e50`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneHierarchySourceDecayChild {
    pub node: usize,
    pub source_object: usize,
    pub child: usize,
    pub word: u16,
    pub word_target: u16,
    pub word_stamp: u32,
}

/// Result of pinned `0x141bf3e50` source-object word decay pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneHierarchySourceDecayResult {
    pub nodes_considered: usize,
    pub source_objects_considered: usize,
    pub children_considered: usize,
    /// Per-node active total (`node+0xac`).
    pub node_active_slots: Vec<usize>,
    /// Per-node, per-source active child counts (`source+0x3a`).
    pub source_active_counts: Vec<Vec<u8>>,
    pub children: Vec<WmoSceneHierarchySourceDecayChild>,
}

fn source_decay_delta(stamp: u32, previous: u32) -> u16 {
    let shifted = stamp.wrapping_sub(previous).wrapping_shl(8);
    let converted = (shifted as f32).trunc() as u64;
    u16::try_from(converted.min(u64::from(u16::MAX))).unwrap_or(u16::MAX)
}

/// Decay source-object child words toward zero using pinned `0x141bf3e50`
/// rules.
///
/// Resets the node active total, then for each source object walks children
/// at `+0x90` stride 8: clears target word `+0x92`, reduces smoothed word
/// `+0x90` by the stamp delta, stores the stamp at `+0x94`, increments the
/// source active count for non-zero smoothed words, and adds the source
/// active count into the node active total.
#[must_use]
pub fn pinned_scene_hierarchy_source_decay(
    nodes: &mut [WmoSceneHierarchyNode],
    stamp: u32,
) -> WmoSceneHierarchySourceDecayResult {
    let mut result = WmoSceneHierarchySourceDecayResult {
        nodes_considered: 0,
        source_objects_considered: 0,
        children_considered: 0,
        node_active_slots: Vec::with_capacity(nodes.len()),
        source_active_counts: Vec::with_capacity(nodes.len()),
        children: Vec::new(),
    };
    for (node_index, node) in nodes.iter_mut().enumerate() {
        result.nodes_considered += 1;
        let mut node_active = 0usize;
        let mut source_counts = Vec::with_capacity(node.source_objects.len());
        for (source_index, source) in node.source_objects.iter_mut().enumerate() {
            result.source_objects_considered += 1;
            let mut active = 0u8;
            for (child_index, child) in source.children.iter_mut().enumerate() {
                result.children_considered += 1;
                let delta = source_decay_delta(stamp, child.word_stamp);
                let smoothed = child.word.saturating_sub(delta);
                child.word = smoothed;
                child.word_target = 0;
                child.word_stamp = stamp;
                if smoothed != 0 {
                    active = active.saturating_add(1);
                }
                result.children.push(WmoSceneHierarchySourceDecayChild {
                    node: node_index,
                    source_object: source_index,
                    child: child_index,
                    word: smoothed,
                    word_target: 0,
                    word_stamp: stamp,
                });
            }
            node_active += usize::from(active);
            source_counts.push(active);
        }
        result.node_active_slots.push(node_active);
        result.source_active_counts.push(source_counts);
    }
    result
}

/// Result of pinned `0x141bf42e0` bucket container merge pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneHierarchyBucketMergeResult {
    pub nodes_considered: usize,
    pub nodes_skipped_cull: usize,
    pub buckets_considered: usize,
    pub slots_considered: usize,
    pub slots_skipped_unbound: usize,
    pub containers_released: usize,
    pub slots_merged: usize,
    pub slot_flags_set: usize,
    pub nodes_with_merged_flag: usize,
    pub node_flags_words: Vec<u32>,
    pub node_bounds_min: Vec<[u32; 3]>,
    pub node_bounds_max: Vec<[u32; 3]>,
}

fn bounds_to_bits(bounds: WmoSceneListBounds) -> ([u32; 3], [u32; 3]) {
    (bounds.min.map(f32::to_bits), bounds.max.map(f32::to_bits))
}

/// Merge bound container bounds into bucket entries and node bounds using
/// pinned `0x141bf42e0` rules.
///
/// Nodes with cull flag `+0x48 & 0x10` are skipped. For each entry with
/// bound flag bit `0x01`, entries without lock flag bit `0x02` and both
/// word fields zero release their container pointer and clear bit `0x01`.
/// Remaining entries union their container bounds (`+0xb0..+0xc8`) into
/// entry bounds, union the entry bounds into node bounds (`+0x90..+0xa4`),
/// and propagate container flag byte bit `0x08` into entry flag bit `0x08`
/// and node flags word bit `0x04`.
///
/// # Errors
///
/// Returns [`WmoSceneListError::HierarchyContainerOutOfBounds`] when a
/// referenced container index is missing.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_hierarchy_merge_containers(
    nodes: &mut [WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
) -> Result<WmoSceneHierarchyBucketMergeResult, WmoSceneListError> {
    let mut result = WmoSceneHierarchyBucketMergeResult {
        nodes_considered: 0,
        nodes_skipped_cull: 0,
        buckets_considered: 0,
        slots_considered: 0,
        slots_skipped_unbound: 0,
        containers_released: 0,
        slots_merged: 0,
        slot_flags_set: 0,
        nodes_with_merged_flag: 0,
        node_flags_words: Vec::with_capacity(nodes.len()),
        node_bounds_min: Vec::with_capacity(nodes.len()),
        node_bounds_max: Vec::with_capacity(nodes.len()),
    };
    for node in nodes {
        result.nodes_considered += 1;
        if node.flags_byte & WMO_SCENE_HIERARCHY_NODE_CULL_FLAG != 0 {
            result.nodes_skipped_cull += 1;
            result.node_flags_words.push(node.flags_word);
            let (min_bits, max_bits) = bounds_to_bits(node.bounds);
            result.node_bounds_min.push(min_bits);
            result.node_bounds_max.push(max_bits);
            continue;
        }
        let WmoSceneHierarchyNode {
            flags_word,
            bounds: node_bounds,
            buckets,
            ..
        } = node;
        for bucket in buckets.iter_mut() {
            result.buckets_considered += 1;
            for entry in &mut bucket.entries {
                result.slots_considered += 1;
                if entry.flags & WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_BOUND == 0 {
                    result.slots_skipped_unbound += 1;
                    continue;
                }
                if entry.flags & WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_LOCKED == 0
                    && entry.word_low == 0
                    && entry.word_high == 0
                    && let Some(container_index) = entry.container
                {
                    if container_index >= containers.len() {
                        return Err(WmoSceneListError::HierarchyContainerOutOfBounds {
                            index: container_index,
                            containers: containers.len(),
                        });
                    }
                    entry.container = None;
                    entry.flags &= !WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_BOUND;
                    result.containers_released += 1;
                }
                let Some(container_index) = entry.container else {
                    continue;
                };
                if container_index >= containers.len() {
                    return Err(WmoSceneListError::HierarchyContainerOutOfBounds {
                        index: container_index,
                        containers: containers.len(),
                    });
                }
                let container = &containers[container_index];
                for axis in 0..3 {
                    entry.bounds.min[axis] = entry.bounds.min[axis].min(container.bounds.min[axis]);
                    entry.bounds.max[axis] = entry.bounds.max[axis].max(container.bounds.max[axis]);
                    node_bounds.min[axis] = node_bounds.min[axis].min(entry.bounds.min[axis]);
                    node_bounds.max[axis] = node_bounds.max[axis].max(entry.bounds.max[axis]);
                }
                result.slots_merged += 1;
                if container.flag_byte & WMO_SCENE_HIERARCHY_CONTAINER_FLAG_MERGE != 0 {
                    entry.flags |= WMO_SCENE_HIERARCHY_BUCKET_ENTRY_FLAG_MERGED;
                    *flags_word |= WMO_SCENE_HIERARCHY_NODE_FLAG_MERGED;
                    result.slot_flags_set += 1;
                }
            }
        }
        if *flags_word & WMO_SCENE_HIERARCHY_NODE_FLAG_MERGED != 0 {
            result.nodes_with_merged_flag += 1;
        }
        result.node_flags_words.push(*flags_word);
        let (min_bits, max_bits) = bounds_to_bits(*node_bounds);
        result.node_bounds_min.push(min_bits);
        result.node_bounds_max.push(max_bits);
    }
    Ok(result)
}

/// Context/worker state consumed by active-list rebuild (`0x141c5afb0`/`0x141c5b210`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneActiveContext {
    /// Frame stamp copied to node `+0x5c` and used as context timestamp.
    pub frame_stamp: u32,
    /// Worker update flag byte (`this+0x180` bits `0x01`/`0x02`).
    pub update_flags: u8,
    /// Worker frame version (`this+0x374`).
    pub frame_version: u32,
    /// Whether the secondary cull bounds filter is enabled (`r15b`).
    pub secondary_filter_enabled: bool,
    /// Secondary bounds (`[[this+0x18]+0x68] + 0x158..0x16c`).
    pub secondary_bounds: WmoSceneListBounds,
    /// Context byte `+0x15` (`global < 5`); selects flag mask `0x31` else `0x11`.
    pub small_mode: bool,
}

/// Branch-A selected source child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneActiveSourceSelection {
    pub source_object: usize,
    pub child: usize,
}

/// Result of one `0x141c5afb0`/`0x141c5b210` active-list rebuild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneActiveResult {
    pub active_containers: Vec<usize>,
    pub capacity: u32,
    pub growth: u32,
    pub reserve_growths: usize,
    pub nodes_considered: usize,
    pub nodes_rejected_flag: usize,
    pub nodes_rejected_branch_gate: usize,
    pub nodes_rejected_frustum: usize,
    pub nodes_rejected_extra: usize,
    pub branch_a_calls: usize,
    pub branch_b_calls: usize,
    pub source_objects_considered: usize,
    pub source_children_collected: usize,
    pub source_children_rejected_flags: usize,
    pub source_children_rejected_word: usize,
    pub source_children_rejected_plane: usize,
    pub branch_a_selected: Vec<WmoSceneActiveSourceSelection>,
    pub buckets_considered: usize,
    pub bucket_entries_collected: usize,
    pub bucket_entries_rejected_flags: usize,
    pub bucket_entries_rejected_word: usize,
    pub bucket_entries_rejected_plane: usize,
    pub containers_updated: usize,
    pub containers_merged: usize,
    pub container_active_frames: Vec<u32>,
    pub container_cull_masks: Vec<u32>,
    pub container_words: Vec<(u16, u16)>,
    pub node_timestamps: Vec<u32>,
}

/// Rebuild the active container list using pinned `0x141c5afb0` and
/// `0x141c5b210` gates.
///
/// Branch A (`node+0x48 & 0x10`) selects source-object children with
/// flag mask `0x31`/`0x11`, non-zero word, and optional plane test.
/// Branch B (`node+0x48 & 0x20` with bit `0x10` clear) selects bucket
/// entries with flag bit 0, non-zero low word, and optional plane test;
/// first-seen containers are appended with `!frustum_mask & 0x3f` and
/// copied words, while containers already at `frame_version` merge max
/// words in place.
///
/// # Errors
///
/// Returns [`WmoSceneListError::HierarchyContainerOutOfBounds`] when a
/// selected bucket entry references a missing container.
/// Rebuild active containers without target processing.
///
/// # Errors
///
/// Returns [`WmoSceneListError`] when a container index is missing.
pub fn pinned_scene_active_rebuild(
    nodes: &[WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
    context: &WmoSceneActiveContext,
) -> Result<WmoSceneActiveResult, WmoSceneListError> {
    let (result, _) = pinned_scene_active_rebuild_internal(
        nodes,
        containers,
        context,
        &mut [],
        &[],
        WmoSceneActivePayloadRuntime::default(),
    )?;
    Ok(result)
}

/// Rebuild active containers and process branch-A target objects.
///
/// # Errors
///
/// Returns [`WmoSceneListError`] when a container or target index is missing.
pub fn pinned_scene_active_rebuild_with_targets(
    nodes: &[WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
    targets: &mut [WmoSceneActiveTarget],
    falloff_entries: &[WmoSceneActiveFalloffEntry],
    context: &WmoSceneActiveContext,
) -> Result<(WmoSceneActiveResult, WmoSceneActiveTargetResult), WmoSceneListError> {
    pinned_scene_active_rebuild_internal(
        nodes,
        containers,
        context,
        targets,
        falloff_entries,
        WmoSceneActivePayloadRuntime::default(),
    )
}

/// Rebuild active containers and process branch-A targets with explicit
/// pinned payload mutation runtime (`0x141bcf2c0`/`0x141bc3960`/`0x141c5fd60`).
///
/// # Errors
///
/// Returns [`WmoSceneListError`] when a container or target index is missing.
pub fn pinned_scene_active_rebuild_with_targets_and_payload(
    nodes: &[WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
    targets: &mut [WmoSceneActiveTarget],
    falloff_entries: &[WmoSceneActiveFalloffEntry],
    context: &WmoSceneActiveContext,
    payload_runtime: WmoSceneActivePayloadRuntime,
) -> Result<(WmoSceneActiveResult, WmoSceneActiveTargetResult), WmoSceneListError> {
    pinned_scene_active_rebuild_internal(
        nodes,
        containers,
        context,
        targets,
        falloff_entries,
        payload_runtime,
    )
}

#[allow(clippy::too_many_lines)]
fn pinned_scene_active_rebuild_internal(
    nodes: &[WmoSceneHierarchyNode],
    containers: &mut [WmoSceneHierarchyContainer],
    context: &WmoSceneActiveContext,
    targets: &mut [WmoSceneActiveTarget],
    falloff_entries: &[WmoSceneActiveFalloffEntry],
    payload_runtime: WmoSceneActivePayloadRuntime,
) -> Result<(WmoSceneActiveResult, WmoSceneActiveTargetResult), WmoSceneListError> {
    let mut target_state = WmoSceneActiveTargetState::with_payload_runtime(payload_runtime);
    let mut result = WmoSceneActiveResult {
        active_containers: Vec::new(),
        capacity: 0,
        growth: 0,
        reserve_growths: 0,
        nodes_considered: 0,
        nodes_rejected_flag: 0,
        nodes_rejected_branch_gate: 0,
        nodes_rejected_frustum: 0,
        nodes_rejected_extra: 0,
        branch_a_calls: 0,
        branch_b_calls: 0,
        source_objects_considered: 0,
        source_children_collected: 0,
        source_children_rejected_flags: 0,
        source_children_rejected_word: 0,
        source_children_rejected_plane: 0,
        branch_a_selected: Vec::new(),
        buckets_considered: 0,
        bucket_entries_collected: 0,
        bucket_entries_rejected_flags: 0,
        bucket_entries_rejected_word: 0,
        bucket_entries_rejected_plane: 0,
        containers_updated: 0,
        containers_merged: 0,
        container_active_frames: Vec::new(),
        container_cull_masks: Vec::new(),
        container_words: Vec::new(),
        node_timestamps: vec![0; nodes.len()],
    };
    let mut count = 0u32;
    let mut capacity = 0u32;
    let mut growth = 0u32;
    let mut reserve_growths = 0usize;
    let branch_mask = if context.small_mode {
        WMO_SCENE_HIERARCHY_ACTIVE_MASK_SMALL
    } else {
        WMO_SCENE_HIERARCHY_ACTIVE_MASK_NORMAL
    };
    for (node_index, node) in nodes.iter().enumerate() {
        result.nodes_considered += 1;
        if node.flags_word & WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE == 0 {
            result.nodes_rejected_flag += 1;
            continue;
        }
        let branch_a = context.update_flags & WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_A != 0
            && node.flags_byte & WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG != 0;
        let branch_b = context.update_flags & WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_B != 0
            && node.flags_byte & WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG != 0;
        if !branch_a && !branch_b {
            result.nodes_rejected_branch_gate += 1;
            continue;
        }
        if branch_a {
            if !node.frustum_visible {
                result.nodes_rejected_frustum += 1;
            } else if !node.extra_visible {
                result.nodes_rejected_extra += 1;
            } else {
                result.branch_a_calls += 1;
                result.node_timestamps[node_index] = context.frame_stamp;
                let plane_mask =
                    (!node.frustum_plane_mask) & WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS;
                let secondary_visible = context.secondary_filter_enabled
                    && bounds_overlap_arrays(
                        &context.secondary_bounds,
                        node.bounds.min,
                        node.bounds.max,
                    );
                for (source_index, source) in node.source_objects.iter().enumerate() {
                    process_branch_a_source_object(
                        &mut result,
                        &mut target_state,
                        source_index,
                        source,
                        branch_mask,
                        plane_mask,
                        secondary_visible,
                        targets,
                        falloff_entries,
                    )?;
                }
            }
        }
        if branch_b {
            if !node.frustum_visible {
                result.nodes_rejected_frustum += 1;
                continue;
            }
            if node.flags_byte & WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG != 0 {
                result.branch_a_calls += 1;
                result.node_timestamps[node_index] = context.frame_stamp;
                let plane_mask =
                    (!node.frustum_plane_mask) & WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS;
                for (source_index, source) in node.source_objects.iter().enumerate() {
                    process_branch_a_source_object(
                        &mut result,
                        &mut target_state,
                        source_index,
                        source,
                        branch_mask,
                        plane_mask,
                        false,
                        targets,
                        falloff_entries,
                    )?;
                }
                continue;
            }
            result.branch_b_calls += 1;
            result.node_timestamps[node_index] = context.frame_stamp;
            let plane_mask = (!node.frustum_plane_mask) & WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS;
            for bucket in &node.buckets {
                result.buckets_considered += 1;
                let mut collected = Vec::new();
                for entry in &bucket.entries {
                    if entry.flags & 0x01 == 0 {
                        result.bucket_entries_rejected_flags += 1;
                        continue;
                    }
                    if entry.word_low == 0 {
                        result.bucket_entries_rejected_word += 1;
                        continue;
                    }
                    if plane_mask != 0 && !entry.plane_visible {
                        result.bucket_entries_rejected_plane += 1;
                        continue;
                    }
                    let Some(container_index) = entry.container else {
                        continue;
                    };
                    if container_index >= containers.len() {
                        return Err(WmoSceneListError::HierarchyContainerOutOfBounds {
                            index: container_index,
                            containers: containers.len(),
                        });
                    }
                    result.bucket_entries_collected += 1;
                    collected.push((container_index, entry.word_low, entry.word_high));
                }
                for (container_index, word_low, word_high) in collected {
                    let container = &mut containers[container_index];
                    if container.active_frame != context.frame_version {
                        container.active_frame = context.frame_version;
                        container.cull_mask =
                            (!container.frustum_mask) & WMO_SCENE_HIERARCHY_ACTIVE_CULL_MASK_BITS;
                        container.word_cc = word_low;
                        container.word_ce = word_high;
                        let (new_capacity, new_growth) =
                            pinned_scene_list_vector_reserve(count, capacity, growth, 1);
                        if new_capacity != capacity {
                            reserve_growths += 1;
                        }
                        capacity = new_capacity;
                        growth = new_growth;
                        count += 1;
                        result.active_containers.push(container_index);
                        result.containers_updated += 1;
                    } else {
                        container.word_cc = container.word_cc.max(word_low);
                        container.word_ce = container.word_ce.max(word_high);
                        result.containers_merged += 1;
                    }
                }
            }
        }
    }
    result.capacity = capacity;
    result.growth = growth;
    result.reserve_growths = reserve_growths;
    result.container_active_frames = containers.iter().map(|c| c.active_frame).collect();
    result.container_cull_masks = containers.iter().map(|c| c.cull_mask).collect();
    result.container_words = containers.iter().map(|c| (c.word_cc, c.word_ce)).collect();
    Ok((result, target_state.finish(targets)))
}

#[allow(clippy::too_many_arguments)]
fn process_branch_a_source_object(
    result: &mut WmoSceneActiveResult,
    target_state: &mut WmoSceneActiveTargetState,
    source_index: usize,
    source: &WmoSceneHierarchySourceObject,
    branch_mask: u8,
    plane_mask: u32,
    secondary_visible: bool,
    targets: &mut [WmoSceneActiveTarget],
    falloff_entries: &[WmoSceneActiveFalloffEntry],
) -> Result<(), WmoSceneListError> {
    result.source_objects_considered += 1;
    let mut selected_children = Vec::new();
    for (child_index, child) in source.children.iter().enumerate() {
        if child.flags & branch_mask != branch_mask {
            result.source_children_rejected_flags += 1;
            continue;
        }
        if child.word == 0 {
            result.source_children_rejected_word += 1;
            continue;
        }
        if plane_mask != 0 && !child.plane_visible {
            result.source_children_rejected_plane += 1;
            continue;
        }
        result.source_children_collected += 1;
        result
            .branch_a_selected
            .push(WmoSceneActiveSourceSelection {
                source_object: source_index,
                child: child_index,
            });
        selected_children.push(child_index);
    }
    for child_index in selected_children {
        let Some(child) = source.children.get(child_index) else {
            continue;
        };
        target_state.process_child(
            source_index,
            child_index,
            child,
            targets,
            falloff_entries,
            secondary_visible,
        )?;
    }
    Ok(())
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
                active_frame: 0,
                bounds: bounds([-1.0; 3], [1.0; 3]),
                flag_byte: 0,
                frustum_mask: 0,
                cull_mask: 0,
                word_cc: 0,
                word_ce: 0,
            },
            WmoSceneHierarchyContainer {
                scene_flag_word: 0,
                visit_stamp: 0,
                visibility: None,
                candidates: vec![candidate(0.0, 1.0)],
                active_frame: 0,
                bounds: bounds([-1.0; 3], [1.0; 3]),
                flag_byte: 0,
                frustum_mask: 0,
                cull_mask: 0,
                word_cc: 0,
                word_ce: 0,
            },
            WmoSceneHierarchyContainer {
                scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
                visit_stamp: 0,
                visibility: None,
                candidates: vec![candidate(10.0, 11.0)],
                active_frame: 0,
                bounds: bounds([10.0; 3], [11.0; 3]),
                flag_byte: 0,
                frustum_mask: 0,
                cull_mask: 0,
                word_cc: 0,
                word_ce: 0,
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
                            flags: 0,
                            word_low: 0,
                            word_high: 0,
                            plane_visible: false,
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: Some(1),
                            bounds: bounds([-1.0; 3], [2.0; 3]),
                            flags: 0,
                            word_low: 0,
                            word_high: 0,
                            plane_visible: false,
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: None,
                            bounds: bounds([-1.0; 3], [2.0; 3]),
                            flags: 0,
                            word_low: 0,
                            word_high: 0,
                            plane_visible: false,
                        },
                        WmoSceneHierarchyBucketEntry {
                            container: Some(2),
                            bounds: bounds([20.0; 3], [21.0; 3]),
                            flags: 0,
                            word_low: 0,
                            word_high: 0,
                            plane_visible: false,
                        },
                    ],
                },
                WmoSceneHierarchyBucket {
                    entries: vec![WmoSceneHierarchyBucketEntry {
                        container: Some(0),
                        bounds: bounds([-1.0; 3], [2.0; 3]),
                        flags: 0,
                        word_low: 0,
                        word_high: 0,
                        plane_visible: false,
                    }],
                },
            ],
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
        };
        let flag_rejected = WmoSceneHierarchyNode {
            flags_word: 0,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: Vec::new(),
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
        };
        let cull_rejected = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: WMO_SCENE_HIERARCHY_NODE_CULL_FLAG,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: Vec::new(),
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
        };
        let bounds_rejected = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([50.0; 3], [60.0; 3]),
            buckets: Vec::new(),
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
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
            active_frame: 0,
            bounds: bounds([-1.0; 3], [1.0; 3]),
            flag_byte: 0,
            frustum_mask: 0,
            cull_mask: 0,
            word_cc: 0,
            word_ce: 0,
        }];
        let node = WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets: vec![WmoSceneHierarchyBucket {
                entries: vec![WmoSceneHierarchyBucketEntry {
                    container: Some(0),
                    bounds: bounds([-2.0; 3], [2.0; 3]),
                    flags: 0,
                    word_low: 0,
                    word_high: 0,
                    plane_visible: false,
                }],
            }],
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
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
                    flags: 0,
                    word_low: 0,
                    word_high: 0,
                    plane_visible: false,
                }],
            }],
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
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

    fn active_entry(
        container: Option<usize>,
        flags: u8,
        word_low: u16,
        word_high: u16,
        plane_visible: bool,
    ) -> WmoSceneHierarchyBucketEntry {
        WmoSceneHierarchyBucketEntry {
            container,
            bounds: bounds([0.0; 3], [1.0; 3]),
            flags,
            word_low,
            word_high,
            plane_visible,
        }
    }

    fn active_container(
        active_frame: u32,
        frustum_mask: u32,
        word_cc: u16,
        word_ce: u16,
    ) -> WmoSceneHierarchyContainer {
        WmoSceneHierarchyContainer {
            scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
            visit_stamp: 0,
            visibility: None,
            candidates: vec![candidate(0.0, 1.0)],
            active_frame,
            bounds: bounds([-1.0; 3], [1.0; 3]),
            flag_byte: 0,
            frustum_mask,
            cull_mask: 0,
            word_cc,
            word_ce,
        }
    }

    fn active_node(
        flags_word: u32,
        flags_byte: u8,
        frustum_visible: bool,
        frustum_plane_mask: u32,
        extra_visible: bool,
        buckets: Vec<WmoSceneHierarchyBucket>,
        source_objects: Vec<WmoSceneHierarchySourceObject>,
    ) -> WmoSceneHierarchyNode {
        WmoSceneHierarchyNode {
            flags_word,
            flags_byte,
            bounds: bounds([-2.0; 3], [2.0; 3]),
            buckets,
            frustum_visible,
            frustum_plane_mask,
            extra_visible,
            source_objects,
        }
    }

    #[test]
    fn active_rebuild_updates_and_merges_buckets_and_branch_a() {
        let mut containers = vec![
            active_container(0, 0x05, 0, 0),
            active_container(7, 0x10, 0, 0),
            active_container(0, 0, 0, 0),
            active_container(0, 0, 0, 0),
        ];
        let branch_b = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG,
            true,
            0x03,
            false,
            vec![WmoSceneHierarchyBucket {
                entries: vec![
                    active_entry(Some(0), 1, 5, 7, true),
                    active_entry(Some(0), 1, 9, 2, true),
                    active_entry(Some(1), 0, 4, 4, true),
                    active_entry(Some(2), 1, 0, 4, true),
                    active_entry(Some(3), 1, 4, 4, false),
                    active_entry(Some(1), 1, 3, 8, true),
                ],
            }],
            Vec::new(),
        );
        let branch_a = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG,
            true,
            0x00,
            true,
            Vec::new(),
            vec![WmoSceneHierarchySourceObject {
                children: vec![
                    WmoSceneHierarchySourceChild {
                        flags: 0x31,
                        word: 1,
                        word_target: 0,
                        word_stamp: 0,
                        bounds: bounds([0.0; 3], [1.0; 3]),
                        plane_visible: true,
                        target: None,
                    },
                    WmoSceneHierarchySourceChild {
                        flags: 0x11,
                        word: 1,
                        word_target: 0,
                        word_stamp: 0,
                        bounds: bounds([0.0; 3], [1.0; 3]),
                        plane_visible: true,
                        target: None,
                    },
                    WmoSceneHierarchySourceChild {
                        flags: 0x31,
                        word: 0,
                        word_target: 0,
                        word_stamp: 0,
                        bounds: bounds([0.0; 3], [1.0; 3]),
                        plane_visible: true,
                        target: None,
                    },
                    WmoSceneHierarchySourceChild {
                        flags: 0x31,
                        word: 2,
                        word_target: 0,
                        word_stamp: 0,
                        bounds: bounds([0.0; 3], [1.0; 3]),
                        plane_visible: false,
                        target: None,
                    },
                ],
            }],
        );
        let flag_rejected = active_node(
            0,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG,
            true,
            0,
            false,
            Vec::new(),
            Vec::new(),
        );
        let branch_gate_rejected = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            0,
            true,
            0,
            false,
            Vec::new(),
            Vec::new(),
        );
        let frustum_rejected = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG,
            false,
            0,
            false,
            Vec::new(),
            Vec::new(),
        );
        let extra_rejected = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_A_FLAG,
            true,
            0,
            false,
            Vec::new(),
            Vec::new(),
        );
        let context = WmoSceneActiveContext {
            frame_stamp: 9,
            update_flags: WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_A
                | WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_B,
            frame_version: 7,
            secondary_filter_enabled: false,
            secondary_bounds: bounds([-1.0; 3], [1.0; 3]),
            small_mode: true,
        };
        let result = pinned_scene_active_rebuild(
            &[
                branch_b,
                branch_a,
                flag_rejected,
                branch_gate_rejected,
                frustum_rejected,
                extra_rejected,
            ],
            &mut containers,
            &context,
        )
        .expect("active result");
        assert_eq!(result.active_containers, vec![0]);
        assert_eq!(result.capacity, 1);
        assert_eq!(result.growth, 0);
        assert_eq!(result.reserve_growths, 1);
        assert_eq!(result.nodes_considered, 6);
        assert_eq!(result.nodes_rejected_flag, 1);
        assert_eq!(result.nodes_rejected_branch_gate, 1);
        assert_eq!(result.nodes_rejected_frustum, 1);
        assert_eq!(result.nodes_rejected_extra, 1);
        assert_eq!(result.branch_a_calls, 1);
        assert_eq!(result.branch_b_calls, 1);
        assert_eq!(result.source_objects_considered, 1);
        assert_eq!(result.source_children_collected, 1);
        assert_eq!(result.source_children_rejected_flags, 1);
        assert_eq!(result.source_children_rejected_word, 1);
        assert_eq!(result.source_children_rejected_plane, 1);
        assert_eq!(
            result.branch_a_selected,
            vec![WmoSceneActiveSourceSelection {
                source_object: 0,
                child: 0,
            }]
        );
        assert_eq!(result.buckets_considered, 1);
        assert_eq!(result.bucket_entries_collected, 3);
        assert_eq!(result.bucket_entries_rejected_flags, 1);
        assert_eq!(result.bucket_entries_rejected_word, 1);
        assert_eq!(result.bucket_entries_rejected_plane, 1);
        assert_eq!(result.containers_updated, 1);
        assert_eq!(result.containers_merged, 2);
        assert_eq!(result.container_active_frames, vec![7, 7, 0, 0]);
        assert_eq!(result.container_cull_masks, vec![0x3a, 0, 0, 0]);
        assert_eq!(result.container_words, vec![(9, 7), (3, 8), (0, 0), (0, 0)]);
        assert_eq!(result.node_timestamps, vec![9, 9, 0, 0, 0, 0]);
    }

    #[test]
    fn active_rebuild_skips_plane_test_when_mask_is_zero() {
        let mut containers = vec![active_container(0, 0x3f, 0, 0)];
        let node = active_node(
            WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            WMO_SCENE_HIERARCHY_NODE_BRANCH_B_FLAG,
            true,
            0x3f,
            false,
            vec![WmoSceneHierarchyBucket {
                entries: vec![active_entry(Some(0), 1, 4, 5, false)],
            }],
            Vec::new(),
        );
        let context = WmoSceneActiveContext {
            frame_stamp: 1,
            update_flags: WMO_SCENE_HIERARCHY_WORKER_FLAG_BRANCH_B,
            frame_version: 1,
            secondary_filter_enabled: false,
            secondary_bounds: bounds([-1.0; 3], [1.0; 3]),
            small_mode: false,
        };
        let result =
            pinned_scene_active_rebuild(&[node], &mut containers, &context).expect("active");
        assert_eq!(result.active_containers, vec![0]);
        assert_eq!(result.bucket_entries_rejected_plane, 0);
        assert_eq!(result.container_cull_masks, vec![0]);
        assert_eq!(result.container_words, vec![(4, 5)]);
    }

    #[test]
    fn merges_container_bounds_releases_entries_and_propagates_flags() {
        let mut containers = vec![WmoSceneHierarchyContainer {
            scene_flag_word: WMO_SCENE_LIST_SCENE_FLAG_DRAWABLE,
            visit_stamp: 0,
            visibility: None,
            candidates: vec![candidate(2.0, 5.0)],
            active_frame: 0,
            bounds: bounds([2.0; 3], [5.0; 3]),
            flag_byte: WMO_SCENE_HIERARCHY_CONTAINER_FLAG_MERGE,
            frustum_mask: 0,
            cull_mask: 0,
            word_cc: 0,
            word_ce: 0,
        }];
        let entry =
            |container, flags, word_low, word_high, min, max| WmoSceneHierarchyBucketEntry {
                container,
                bounds: bounds([min; 3], [max; 3]),
                flags,
                word_low,
                word_high,
                plane_visible: false,
            };
        let mut nodes = vec![WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-1.0; 3], [1.0; 3]),
            buckets: vec![WmoSceneHierarchyBucket {
                entries: vec![
                    entry(Some(0), 0x01, 0, 0, 0.5, 0.75),
                    entry(Some(0), 0x01, 5, 0, 0.0, 1.0),
                    entry(Some(0), 0x03, 0, 0, 0.0, 1.0),
                    entry(Some(0), 0x00, 5, 0, 0.0, 1.0),
                ],
            }],
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: Vec::new(),
        }];
        let result =
            pinned_scene_hierarchy_merge_containers(&mut nodes, &mut containers).expect("merge");
        assert_eq!(result.nodes_considered, 1);
        assert_eq!(result.nodes_skipped_cull, 0);
        assert_eq!(result.buckets_considered, 1);
        assert_eq!(result.slots_considered, 4);
        assert_eq!(result.slots_skipped_unbound, 1);
        assert_eq!(result.containers_released, 1);
        assert_eq!(result.slots_merged, 2);
        assert_eq!(result.slot_flags_set, 2);
        assert_eq!(result.nodes_with_merged_flag, 1);
        assert_eq!(result.node_flags_words, vec![0x204]);
        assert_eq!(result.node_bounds_min, vec![[(-1.0f32).to_bits(); 3]]);
        assert_eq!(result.node_bounds_max, vec![[5.0f32.to_bits(); 3]]);
        let entries = &nodes[0].buckets[0].entries;
        assert_eq!(entries[0].container, None);
        assert_eq!(entries[0].flags, 0);
        assert_eq!(entries[1].flags, 0x09);
        assert_eq!(entries[1].bounds.min, [0.0; 3]);
        assert_eq!(entries[1].bounds.max, [5.0; 3]);
        assert_eq!(entries[2].flags, 0x0b);
        assert_eq!(entries[3].flags, 0);
        let mut skipped = nodes.clone();
        skipped[0].flags_byte = WMO_SCENE_HIERARCHY_NODE_CULL_FLAG;
        let before = skipped.clone();
        let result = pinned_scene_hierarchy_merge_containers(&mut skipped, &mut containers)
            .expect("skip cull");
        assert_eq!(result.nodes_skipped_cull, 1);
        assert_eq!(result.slots_merged, 0);
        assert_eq!(skipped, before);
    }

    #[test]
    fn decays_source_child_words_and_counts_active_children() {
        let child = |word, word_target, word_stamp| WmoSceneHierarchySourceChild {
            flags: 0x31,
            word,
            word_target,
            word_stamp,
            bounds: bounds([0.0; 3], [1.0; 3]),
            plane_visible: true,
            target: None,
        };
        let mut nodes = vec![WmoSceneHierarchyNode {
            flags_word: WMO_SCENE_HIERARCHY_NODE_FLAG_ACTIVE,
            flags_byte: 0,
            bounds: bounds([-1.0; 3], [1.0; 3]),
            buckets: Vec::new(),
            frustum_visible: false,
            frustum_plane_mask: 0,
            extra_visible: false,
            source_objects: vec![
                WmoSceneHierarchySourceObject {
                    children: vec![child(0x0100, 0xff00, 1), child(0, 0xff00, 1)],
                },
                WmoSceneHierarchySourceObject {
                    children: vec![child(0x0200, 0xff00, 1)],
                },
            ],
        }];
        let same = pinned_scene_hierarchy_source_decay(&mut nodes, 1);
        assert_eq!(same.nodes_considered, 1);
        assert_eq!(same.source_objects_considered, 2);
        assert_eq!(same.children_considered, 3);
        assert_eq!(same.node_active_slots, vec![2]);
        assert_eq!(same.source_active_counts, vec![vec![1, 1]]);
        let node = &nodes[0];
        assert_eq!(node.source_objects[0].children[0].word, 0x0100);
        assert_eq!(node.source_objects[0].children[0].word_target, 0);
        assert_eq!(node.source_objects[0].children[0].word_stamp, 1);
        let next = pinned_scene_hierarchy_source_decay(&mut nodes, 2);
        assert_eq!(next.node_active_slots, vec![1]);
        assert_eq!(next.source_active_counts, vec![vec![0, 1]]);
        assert_eq!(nodes[0].source_objects[0].children[0].word, 0);
        assert_eq!(nodes[0].source_objects[0].children[1].word, 0);
        assert_eq!(nodes[0].source_objects[1].children[0].word, 0x0100);
        assert_eq!(nodes[0].source_objects[1].children[0].word_stamp, 2);
        assert_eq!(next.children.len(), 3);
        assert_eq!(next.children[0].word, 0);
        assert_eq!(next.children[0].word_target, 0);
        assert_eq!(next.children[0].word_stamp, 2);
        assert_eq!(nodes[0].source_objects[0].children[0].word_target, 0);
        assert_eq!(same.children[0].word, 0x0100);
    }

    #[test]
    fn tagged_pointer_root_chain_tracks_offset_tagged_terminals_and_errors() {
        assert_eq!(
            pinned_scene_hierarchy_tagged_next_address(0x2000, -0x20),
            0x1fe8
        );
        assert_eq!(
            pinned_scene_hierarchy_tagged_next_address(0x2000, 0x40),
            0x2048
        );
        assert!(pinned_scene_hierarchy_tagged_pointer_terminal(0));
        assert!(pinned_scene_hierarchy_tagged_pointer_terminal(0x1235));
        assert!(!pinned_scene_hierarchy_tagged_pointer_terminal(0x1234));

        let mut memory = BTreeMap::new();
        let root_offset = -0x20;
        memory.insert(
            pinned_scene_hierarchy_tagged_next_address(0x101000, root_offset),
            0x103000,
        );
        memory.insert(
            pinned_scene_hierarchy_tagged_next_address(0x103000, root_offset),
            0x102001,
        );
        let chain = pinned_scene_hierarchy_tagged_chain(root_offset, 0x101000, &memory)
            .expect("chain decodes");
        assert_eq!(chain.chain, vec![0x101000, 0x103000]);
        assert_eq!(chain.terminal_pointer, 0x102001);
        assert!(
            pinned_scene_hierarchy_tagged_chain(root_offset, 0x1, &memory)
                .expect("terminal first")
                .chain
                .is_empty()
        );
        assert!(
            pinned_scene_hierarchy_tagged_chain(root_offset, 0, &memory)
                .expect("null first")
                .chain
                .is_empty()
        );

        let mut cycle_memory = BTreeMap::new();
        cycle_memory.insert(
            pinned_scene_hierarchy_tagged_next_address(0x1000, root_offset),
            0x2000,
        );
        cycle_memory.insert(
            pinned_scene_hierarchy_tagged_next_address(0x2000, root_offset),
            0x1000,
        );
        assert_eq!(
            pinned_scene_hierarchy_tagged_chain(root_offset, 0x1000, &cycle_memory),
            Err(WmoSceneHierarchyTaggedError::Cycle { pointer: 0x1000 })
        );
        assert_eq!(
            pinned_scene_hierarchy_tagged_chain(root_offset, 0x3000, &memory),
            Err(WmoSceneHierarchyTaggedError::MissingNextLink {
                address: pinned_scene_hierarchy_tagged_next_address(0x3000, root_offset)
            })
        );
    }
}
