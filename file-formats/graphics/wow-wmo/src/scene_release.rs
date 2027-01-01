//! Pinned scene node release and bucket teardown from `0x141bf3410`.
//!
//! The release pass takes the owner object (`rcx`), node (`rdx`), and:
//! - when node flags byte `+0x48` bit `0x10` is set, calls the node `+0xc0`
//!   container-list clear (`0x141c0c310`) and skips bucket teardown;
//! - otherwise walks node bucket head `+0xb8`, decrements container
//!   refcount `+0x0c` for every bound slot flag bit `0x01`, clears slot
//!   container pointer `+0x260`, resets bucket count, frees `0x770`-byte
//!   buckets, and clears the node head;
//! - releases node handle `+0xa8` through a 24-entry owner scan matching
//!   owner entry `+0x114` against node `+0x50` and table `+0xe0`: a valid
//!   in-range slot with dword `+0x34 == 0` runs the handle release helpers
//!   (`0x143841ae0`/`0x143841280`), marks slot `+0x34 = -1`, decrements
//!   table active count `+0x18`, and clears node handle to `-1`;
//! - decrements owner refcount `+0x10` and tail-calls the node virtual
//!   release (`vtable[0]` with parameter 1).

use crate::scene_bucket::WmoSceneBucket;
use crate::scene_container::WmoSceneContainer;
use crate::scene_list::WmoSceneListError;

/// Node flag bit selecting the `+0xc0` clear branch (`+0x48 & 0x10`).
pub const WMO_SCENE_RELEASE_NODE_C0_FLAG: u8 = 0x10;
/// Owner scan entry count (`0x18`).
pub const WMO_SCENE_RELEASE_OWNER_ENTRY_COUNT: usize = 0x18;
/// Handle table entry stride (`0x40`).
pub const WMO_SCENE_HANDLE_ENTRY_STRIDE: usize = 0x40;
/// Released handle slot dword at `+0x34`.
pub const WMO_SCENE_HANDLE_SLOT_RELEASED: i32 = -1;

/// One handle table slot (`0x40` bytes; only `+0x34` release state matters).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneHandleSlot {
    /// Dword at entry `+0x34`; `0` is releasable, `-1` is released.
    pub word_34: i32,
}

/// Handle table at owner entry `+0xe0`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneHandleTable {
    /// Table slot count at `+0x08`.
    pub count: u32,
    /// Active count at `+0x18` decremented on release.
    pub active_count: u32,
    /// Slot records.
    pub slots: Vec<WmoSceneHandleSlot>,
}

/// One owner table entry (`+0x114` match word, `+0xe0` handle table).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneReleaseOwnerEntry {
    pub word_114: u32,
    pub handle_table: Option<WmoSceneHandleTable>,
}

/// Owner state holding refcount `+0x10` and up to 24 table entries.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneReleaseOwner {
    pub ref_count: u32,
    pub entries: Vec<WmoSceneReleaseOwnerEntry>,
}

/// Node release fields consumed by `0x141bf3410`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneReleaseNode {
    /// Node flags byte at `+0x48`.
    pub flags_byte: u8,
    /// Node match word at `+0x50`.
    pub word_50: u32,
    /// Node handle at `+0xa8`; `-1` skips handle release.
    pub handle: i32,
    /// Node bucket chain head index into the bucket slice (`+0xb8`).
    pub bucket_head: Option<usize>,
}

/// Result counters from one `0x141bf3410` release call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneNodeReleaseResult {
    pub c0_list_clear_called: bool,
    pub buckets_freed: usize,
    pub slots_cleared: usize,
    pub containers_decremented: usize,
    pub handle_owner_found: bool,
    pub handle_table_found: bool,
    pub handle_released: bool,
    pub handle_cleared: bool,
    pub handle_table_active_after: Option<u32>,
    pub released_handle_word_after: Option<i32>,
    pub owner_ref_count_after: u32,
    pub virtual_release_called: bool,
}

/// Release a node's bucket chain, handle, and owner reference using pinned
/// `0x141bf3410` rules.
///
/// `buckets` uses the typed raw bucket/slot layout; `containers` receives
/// refcount decrements on slot bound flag bit `0x01`; `owner` is the shared
/// owner state carrying handle tables and refcount.
///
/// # Errors
///
/// Returns [`WmoSceneListError::HierarchyContainerOutOfBounds`] when a bound
/// slot references a missing container index.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_node_release(
    node: &mut WmoSceneReleaseNode,
    buckets: &mut [WmoSceneBucket],
    containers: &mut [WmoSceneContainer],
    owner: &mut WmoSceneReleaseOwner,
) -> Result<WmoSceneNodeReleaseResult, WmoSceneListError> {
    let mut result = WmoSceneNodeReleaseResult::default();
    if node.flags_byte & WMO_SCENE_RELEASE_NODE_C0_FLAG != 0 {
        result.c0_list_clear_called = true;
    } else {
        while let Some(bucket_index) = node.bucket_head {
            if bucket_index >= buckets.len() {
                break;
            }
            let next = buckets[bucket_index].next;
            let count =
                usize::from(buckets[bucket_index].count).min(buckets[bucket_index].slots.len());
            for slot in buckets[bucket_index].slots.iter_mut().take(count) {
                if slot.flags & 0x01 != 0 {
                    if let Some(container_index) = slot.container {
                        if container_index >= containers.len() {
                            return Err(WmoSceneListError::HierarchyContainerOutOfBounds {
                                index: container_index,
                                containers: containers.len(),
                            });
                        }
                        containers[container_index].ref_count =
                            containers[container_index].ref_count.wrapping_sub(1);
                        result.containers_decremented += 1;
                    }
                    slot.container = None;
                    result.slots_cleared += 1;
                }
            }
            buckets[bucket_index].count = 0;
            result.buckets_freed += 1;
            node.bucket_head = next;
        }
        node.bucket_head = None;
    }
    if node.handle != -1 {
        let mut found = None;
        for (index, entry) in owner
            .entries
            .iter_mut()
            .take(WMO_SCENE_RELEASE_OWNER_ENTRY_COUNT)
            .enumerate()
        {
            if entry.word_114 == node.word_50 {
                found = Some(index);
                result.handle_owner_found = true;
                break;
            }
        }
        if let Some(index) = found {
            let entry = &mut owner.entries[index];
            if let Some(table) = entry.handle_table.as_mut() {
                result.handle_table_found = true;
                let handle = node.handle;
                if handle >= 0 && (handle as u32) < table.count {
                    let slot_index = handle as usize;
                    if let Some(slot) = table.slots.get_mut(slot_index)
                        && slot.word_34 == 0
                    {
                        slot.word_34 = WMO_SCENE_HANDLE_SLOT_RELEASED;
                        table.active_count = table.active_count.wrapping_sub(1);
                        result.handle_released = true;
                        result.released_handle_word_after = Some(slot.word_34);
                    }
                }
                result.handle_table_active_after = Some(table.active_count);
                node.handle = -1;
                result.handle_cleared = true;
            }
        }
    }
    owner.ref_count = owner.ref_count.wrapping_sub(1);
    result.owner_ref_count_after = owner.ref_count;
    result.virtual_release_called = true;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_bucket::{WmoSceneBucketSlot, WmoSceneBucketSourceRecord};
    use crate::scene_container::{WmoSceneContainerCreationContext, pinned_scene_container_create};
    use crate::scene_list::WmoSceneListBounds;

    fn slot(container: Option<usize>, flags: u8) -> WmoSceneBucketSlot {
        WmoSceneBucketSlot {
            flags,
            score_bits: 0,
            word_low: 0,
            word_high: 0,
            word_stamp: 0,
            bounds_min: [0; 3],
            bounds_max: [0; 3],
            container,
            record: WmoSceneBucketSourceRecord::new(0, 0, container),
            payload_flag: 0,
            bitset: [0; 4],
        }
    }

    fn container(key: u32) -> WmoSceneContainer {
        let descriptor = crate::scene_bucket::WmoSceneBucketContainerDescriptor {
            node_word: 0,
            key: 0,
            candidate: None,
            payload_u32: [key, 0, 0, 0, 0, 0, 0],
            bounds: WmoSceneListBounds {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            flags_word: 0,
            tail_word_24: 0,
            tail_word_26: 0,
            payload_flag: 0,
            slot_flags: 0,
            bitset: [0; 4],
            context_qword: 0,
            context_dword: 0,
        };
        let mut registry = crate::scene_container::WmoSceneContainerRegistry::default();
        let outcome = pinned_scene_container_create(
            &descriptor,
            &WmoSceneContainerCreationContext::default(),
            &mut registry,
        );
        registry.containers.remove(outcome.container)
    }

    #[test]
    fn releases_bucket_chain_refcounts_and_handle() {
        let mut containers = vec![container(1), container(2)];
        containers[0].ref_count = 2;
        containers[1].ref_count = 1;
        let mut buckets = vec![
            WmoSceneBucket {
                count: 2,
                active_count: 1,
                next: Some(1),
                slots: vec![slot(Some(0), 0x01), slot(Some(1), 0x00)],
            },
            WmoSceneBucket {
                count: 1,
                active_count: 1,
                next: None,
                slots: vec![slot(Some(0), 0x01)],
            },
        ];
        let mut owner = WmoSceneReleaseOwner {
            ref_count: 3,
            entries: vec![WmoSceneReleaseOwnerEntry {
                word_114: 0x1234,
                handle_table: Some(WmoSceneHandleTable {
                    count: 2,
                    active_count: 2,
                    slots: vec![
                        WmoSceneHandleSlot { word_34: 0 },
                        WmoSceneHandleSlot { word_34: 0 },
                    ],
                }),
            }],
        };
        let mut node = WmoSceneReleaseNode {
            flags_byte: 0,
            word_50: 0x1234,
            handle: 1,
            bucket_head: Some(0),
        };
        let result =
            pinned_scene_node_release(&mut node, &mut buckets, &mut containers, &mut owner)
                .expect("release");
        assert_eq!(result.buckets_freed, 2);
        assert_eq!(result.slots_cleared, 2);
        assert_eq!(result.containers_decremented, 2);
        assert_eq!(containers[0].ref_count, 0);
        assert_eq!(containers[1].ref_count, 1);
        assert_eq!(buckets[0].count, 0);
        assert_eq!(buckets[1].count, 0);
        assert_eq!(buckets[0].slots[0].container, None);
        assert_eq!(node.bucket_head, None);
        assert!(result.handle_owner_found);
        assert!(result.handle_table_found);
        assert!(result.handle_released);
        assert!(result.handle_cleared);
        assert_eq!(result.handle_table_active_after, Some(1));
        assert_eq!(result.released_handle_word_after, Some(-1));
        assert_eq!(node.handle, -1);
        assert_eq!(owner.ref_count, 2);
        assert_eq!(result.owner_ref_count_after, 2);
        assert!(result.virtual_release_called);
    }

    #[test]
    fn skips_buckets_for_c0_flag_and_handles_missing_table_ranges() {
        let mut containers = vec![container(1)];
        containers[0].ref_count = 1;
        let mut buckets = vec![WmoSceneBucket {
            count: 1,
            active_count: 1,
            next: None,
            slots: vec![slot(Some(0), 0x01)],
        }];
        let mut owner = WmoSceneReleaseOwner {
            ref_count: 1,
            entries: vec![WmoSceneReleaseOwnerEntry {
                word_114: 7,
                handle_table: Some(WmoSceneHandleTable {
                    count: 1,
                    active_count: 1,
                    slots: vec![WmoSceneHandleSlot { word_34: -1 }],
                }),
            }],
        };
        let mut node = WmoSceneReleaseNode {
            flags_byte: WMO_SCENE_RELEASE_NODE_C0_FLAG,
            word_50: 7,
            handle: 0,
            bucket_head: Some(0),
        };
        let result =
            pinned_scene_node_release(&mut node, &mut buckets, &mut containers, &mut owner)
                .expect("release c0");
        assert!(result.c0_list_clear_called);
        assert_eq!(result.buckets_freed, 0);
        assert_eq!(result.slots_cleared, 0);
        assert_eq!(containers[0].ref_count, 1);
        assert_eq!(node.bucket_head, Some(0));
        assert!(result.handle_owner_found);
        assert!(result.handle_table_found);
        assert!(!result.handle_released);
        assert!(result.handle_cleared);
        assert_eq!(result.handle_table_active_after, Some(1));
        assert_eq!(node.handle, -1);
        assert_eq!(owner.ref_count, 0);
        // Missing owner entry skips table handling and leaves handle intact.
        let mut owner_missing = WmoSceneReleaseOwner {
            ref_count: 1,
            entries: Vec::new(),
        };
        let mut node2 = WmoSceneReleaseNode {
            flags_byte: 0,
            word_50: 9,
            handle: 0,
            bucket_head: None,
        };
        let result = pinned_scene_node_release(
            &mut node2,
            &mut buckets,
            &mut containers,
            &mut owner_missing,
        )
        .expect("release missing");
        assert!(!result.handle_owner_found);
        assert!(!result.handle_cleared);
        assert_eq!(node2.handle, 0);
        assert_eq!(owner_missing.ref_count, 0);
    }
}
