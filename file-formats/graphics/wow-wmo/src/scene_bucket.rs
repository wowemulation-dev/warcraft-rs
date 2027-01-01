//! Pinned scene-hierarchy bucket population from `0x141bf2450`.
//!
//! The source table passed in `r8` contains:
//!
//! - entry array `+0x00`, stride `0x1c`: bounds `+0x00..+0x18`, score `+0x18`;
//! - record array `+0x10`, stride `0x28` (copied into bucket slots);
//! - optional source flags array `+0x18` (default byte `0x80`);
//! - range pair array `+0x20` (`{start u32, end u32}`) and word array `+0x28`;
//! - entry count dword `+0x38`;
//! - score scale `+0x60`, threshold `+0x68`, high scale `+0x64`;
//! - min score `+0x80`, max score `+0x84`, mode byte `+0x90`.
//!
//! Buckets are 0x770-byte objects prepended to node `+0xb8`; each holds up to
//! `0x10` slots with per-slot flags `+0x10`, score `+0x20`, words `+0x60`,
//! bounds `+0xe0`, container pointers `+0x260`, source records `+0x2e0`,
//! payload flag `+0x560`, and a 256-bit range bitset `+0x570`. The builder
//! leaves container pointers zero; `0x141bf3a80` activates slots, updates the
//! smoothed factor word and timestamp, and creates/refcounts containers into
//! `+0x260` when the target gate accepts the slot.

use crate::scene_list::{WmoSceneListBounds, WmoSceneListError};

/// Bucket capacity in slots (`0x10`).
pub const WMO_SCENE_BUCKET_CAPACITY: usize = 0x10;
/// Bucket count byte offset (`+0x00`).
pub const WMO_SCENE_BUCKET_COUNT_OFFSET: usize = 0x00;
/// Bucket next linked pointer offset (`+0x08`).
pub const WMO_SCENE_BUCKET_NEXT_OFFSET: usize = 0x08;
/// Bucket slot flags array offset (`+0x10`).
pub const WMO_SCENE_BUCKET_SLOT_FLAGS_OFFSET: usize = 0x10;
/// Bucket slot score array offset (`+0x20`, stride 4).
pub const WMO_SCENE_BUCKET_SLOT_SCORE_OFFSET: usize = 0x20;
/// Bucket slot word array offset (`+0x60`, stride 8).
pub const WMO_SCENE_BUCKET_SLOT_WORD_OFFSET: usize = 0x60;
/// Bucket slot smoothed-factor word offset (`+0x60`).
pub const WMO_SCENE_BUCKET_SLOT_WORD_LOW_OFFSET: usize = 0x60;
/// Bucket slot target-gate word offset (`+0x62`).
pub const WMO_SCENE_BUCKET_SLOT_WORD_TARGET_OFFSET: usize = 0x62;
/// Bucket slot word update timestamp offset (`+0x64`).
pub const WMO_SCENE_BUCKET_SLOT_WORD_STAMP_OFFSET: usize = 0x64;
/// Bucket slot bounds array offset (`+0xe0`, stride 0x18).
pub const WMO_SCENE_BUCKET_SLOT_BOUNDS_OFFSET: usize = 0xe0;
/// Bucket slot container pointer array offset (`+0x260`, stride 8).
pub const WMO_SCENE_BUCKET_SLOT_CONTAINER_OFFSET: usize = 0x260;
/// Bucket slot source record array offset (`+0x2e0`, stride 0x28).
pub const WMO_SCENE_BUCKET_SLOT_RECORD_OFFSET: usize = 0x2e0;
/// Bucket source record size in bytes.
pub const WMO_SCENE_BUCKET_SLOT_RECORD_SIZE: usize = 0x28;
/// Bucket slot payload flag offset (`+0x560`).
pub const WMO_SCENE_BUCKET_SLOT_PAYLOAD_OFFSET: usize = 0x560;
/// Bucket slot range bitset offset (`+0x570`, stride 0x20).
pub const WMO_SCENE_BUCKET_SLOT_BITSET_OFFSET: usize = 0x570;
/// Bucket slot range bitset size in bytes (32 bytes = 256 bits).
pub const WMO_SCENE_BUCKET_SLOT_BITSET_SIZE: usize = 0x20;
/// Bucket total object size (`0x770`).
pub const WMO_SCENE_BUCKET_SIZE: usize = 0x770;
/// Bucket slot flag set when source mode byte is `2`.
pub const WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO: u8 = 0x04;
/// Bucket slot flag set once a container is bound at `+0x260`.
pub const WMO_SCENE_BUCKET_SLOT_FLAG_BOUND: u8 = 0x01;
/// Mode-A target gate word when slot bounds overlap the query box.
pub const WMO_SCENE_BUCKET_BIND_ACCEPT_WORD: u16 = 0xff00;
/// Mode-B score threshold factor (`comiss` constant `9.0` at `0x1443e2e10`).
pub const WMO_SCENE_BUCKET_BIND_SCORE_FACTOR: f32 = 9.0;
/// Source record flag bit copied/ORed into bucket record (`+0x20` bit `0x08`).
pub const WMO_SCENE_BUCKET_RECORD_FLAG_BOUND: u16 = 0x0008;
/// Source record flag bit selecting pair-range bitset (`+0x20` bit `0x80`).
pub const WMO_SCENE_BUCKET_SOURCE_RECORD_RANGE_FLAG: u16 = 0x0080;
/// Source record flag bit skipping an entry (`+0x20` bit `0x01`).
pub const WMO_SCENE_BUCKET_SOURCE_RECORD_SKIP_FLAG: u16 = 0x0001;
/// Default payload flag when source flags array is absent.
pub const WMO_SCENE_BUCKET_DEFAULT_PAYLOAD_FLAG: u8 = 0x80;
/// Source entry stride in bytes.
pub const WMO_SCENE_BUCKET_SOURCE_ENTRY_STRIDE: usize = 0x1c;
/// Source record stride in bytes.
pub const WMO_SCENE_BUCKET_SOURCE_RECORD_STRIDE: usize = 0x28;

/// One spatial source entry: bounds at `+0x00..+0x18`, score at `+0x18`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneBucketSourceEntry {
    pub bounds: WmoSceneListBounds,
    pub score: f32,
}

/// One 8-byte `{start, end}` range pair from source `+0x20`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneBucketSourceRange {
    pub start: u32,
    pub end: u32,
}

/// One 40-byte source record copied into bucket slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneBucketSourceRecord {
    pub key: u32,
    pub payload_u32: [u32; 7],
    pub flags_word: u16,
    pub range_word: u16,
    pub padding: u32,
    /// Engine-side candidate container binding tag; builder leaves bucket
    /// container pointers zero and engine binds from this tag separately.
    pub container: Option<usize>,
}

impl WmoSceneBucketSourceRecord {
    /// Build a record with zero payload/padding.
    #[must_use]
    pub fn new(flags_word: u16, range_word: u16, container: Option<usize>) -> Self {
        Self {
            key: 0,
            payload_u32: [0; 7],
            flags_word,
            range_word,
            padding: 0,
            container,
        }
    }
}

/// One bucket source table matching the `0x141bf2450` input structure.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneBucketSource {
    pub entries: Vec<WmoSceneBucketSourceEntry>,
    pub records: Vec<WmoSceneBucketSourceRecord>,
    pub flags: Option<Vec<u8>>,
    pub ranges: Vec<WmoSceneBucketSourceRange>,
    pub range_words: Vec<u16>,
    pub count: usize,
    pub score_scale: f32,
    pub score_threshold: f32,
    pub score_high_scale: f32,
    pub min_score: f32,
    pub max_score: f32,
    pub mode: u8,
}

/// One populated bucket slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneBucketSlot {
    pub flags: u8,
    pub score_bits: u32,
    /// Smoothed factor word (`+0x60`), scaled by `/65280`.
    pub word_low: u16,
    /// Target gate word (`+0x62`), `0` or `0xff00`.
    pub word_high: u16,
    /// Last binding context stamp (`+0x64`).
    pub word_stamp: u32,
    pub bounds_min: [u32; 3],
    pub bounds_max: [u32; 3],
    pub container: Option<usize>,
    pub record: WmoSceneBucketSourceRecord,
    pub payload_flag: u8,
    pub bitset: [u64; 4],
}

impl WmoSceneBucketSlot {
    /// Score as `f32` decoded from `score_bits`.
    #[must_use]
    pub fn score(&self) -> f32 {
        f32::from_bits(self.score_bits)
    }
}

/// One bucket linked list node.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneBucket {
    pub count: u8,
    /// Active slot count byte (`+0x01`), recomputed by binding.
    pub active_count: u8,
    pub next: Option<usize>,
    pub slots: Vec<WmoSceneBucketSlot>,
}

/// Result counters from one bucket population call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneBucketBuildResult {
    pub entries_considered: usize,
    pub skipped_score_high: usize,
    pub stopped_score_low: usize,
    pub skipped_record_flag: usize,
    pub buckets_allocated: usize,
    pub slots_written: usize,
    pub bitset_bits_set: usize,
    pub range_bits_set: usize,
    pub node_bounds_min: [u32; 3],
    pub node_bounds_max: [u32; 3],
}

fn bounds_to_bits(bounds: WmoSceneListBounds) -> ([u32; 3], [u32; 3]) {
    (
        [
            bounds.min[0].to_bits(),
            bounds.min[1].to_bits(),
            bounds.min[2].to_bits(),
        ],
        [
            bounds.max[0].to_bits(),
            bounds.max[1].to_bits(),
            bounds.max[2].to_bits(),
        ],
    )
}

fn bounds_from_bits(min: [u32; 3], max: [u32; 3]) -> WmoSceneListBounds {
    WmoSceneListBounds {
        min: [
            f32::from_bits(min[0]),
            f32::from_bits(min[1]),
            f32::from_bits(min[2]),
        ],
        max: [
            f32::from_bits(max[0]),
            f32::from_bits(max[1]),
            f32::from_bits(max[2]),
        ],
    }
}

fn bitset_set(bitset: &mut [u64; 4], index: u16) -> bool {
    let word = usize::from(index >> 6);
    if word >= 4 {
        return false;
    }
    bitset[word] |= 1u64 << (index & 0x3f);
    true
}

/// Populate scene buckets using pinned `0x141bf2450` rules.
///
/// `head` is the node `+0xb8` bucket head index into `buckets`; new buckets
/// are prepended when `head` is absent or the head bucket has 16 slots.
/// `node_bounds` is the node bounds at `+0x90..+0xa4` expanded by appended
/// source entry bounds.
///
/// # Errors
///
/// Returns [`WmoSceneListError::BucketSourceOutOfBounds`] when the source
/// count exceeds the entry/record arrays.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_bucket_populate(
    source: &WmoSceneBucketSource,
    buckets: &mut Vec<WmoSceneBucket>,
    head: &mut Option<usize>,
    node_bounds: &mut WmoSceneListBounds,
) -> Result<WmoSceneBucketBuildResult, WmoSceneListError> {
    if source.count > source.entries.len() || source.count > source.records.len() {
        return Err(WmoSceneListError::BucketSourceOutOfBounds {
            count: source.count,
            entries: source.entries.len(),
            records: source.records.len(),
        });
    }
    let mut result = WmoSceneBucketBuildResult::default();
    for index in 0..source.count {
        result.entries_considered += 1;
        let entry = source.entries[index];
        let record = &source.records[index];
        let mut score = entry.score * source.score_scale;
        if score >= source.score_threshold {
            score *= source.score_high_scale;
        }
        if score >= source.max_score {
            result.skipped_score_high += 1;
            continue;
        }
        if score < source.min_score {
            result.stopped_score_low += 1;
            break;
        }
        if record.flags_word & WMO_SCENE_BUCKET_SOURCE_RECORD_SKIP_FLAG != 0 {
            result.skipped_record_flag += 1;
            continue;
        }
        let needs_new_bucket = match *head {
            None => true,
            Some(bucket_index) => buckets
                .get(bucket_index)
                .is_none_or(|bucket| usize::from(bucket.count) >= WMO_SCENE_BUCKET_CAPACITY),
        };
        if needs_new_bucket {
            let bucket_index = buckets.len();
            buckets.push(WmoSceneBucket {
                count: 0,
                active_count: 0,
                next: *head,
                slots: Vec::with_capacity(WMO_SCENE_BUCKET_CAPACITY),
            });
            *head = Some(bucket_index);
            result.buckets_allocated += 1;
        }
        let bucket_index = head.expect("head bucket exists");
        let bucket = &mut buckets[bucket_index];
        let slot_index = usize::from(bucket.count);
        let mut slot = WmoSceneBucketSlot {
            flags: 0,
            score_bits: score.to_bits(),
            word_low: 0,
            word_high: 0,
            word_stamp: 0,
            bounds_min: [0; 3],
            bounds_max: [0; 3],
            container: None,
            record: record.clone(),
            payload_flag: source
                .flags
                .as_ref()
                .and_then(|flags| flags.get(index).copied())
                .unwrap_or(WMO_SCENE_BUCKET_DEFAULT_PAYLOAD_FLAG),
            bitset: [0; 4],
        };
        if source.mode == 2 {
            slot.flags |= WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO;
        }
        let (bounds_min, bounds_max) = bounds_to_bits(entry.bounds);
        slot.bounds_min = bounds_min;
        slot.bounds_max = bounds_max;
        slot.record.flags_word |= WMO_SCENE_BUCKET_RECORD_FLAG_BOUND;
        if slot.record.flags_word & WMO_SCENE_BUCKET_SOURCE_RECORD_RANGE_FLAG != 0 {
            let range_index = usize::from(slot.record.range_word);
            if let Some(range) = source.ranges.get(range_index)
                && range.start <= range.end
            {
                for bit_index in range.start..=range.end {
                    let Some(&word) = source.range_words.get(bit_index as usize) else {
                        break;
                    };
                    if bitset_set(&mut slot.bitset, word) {
                        result.range_bits_set += 1;
                        result.bitset_bits_set += 1;
                    }
                }
            }
        } else if slot.record.range_word != 0
            && bitset_set(&mut slot.bitset, slot.record.range_word)
        {
            result.bitset_bits_set += 1;
        }
        node_bounds.min[0] = node_bounds.min[0].min(entry.bounds.min[0]);
        node_bounds.min[1] = node_bounds.min[1].min(entry.bounds.min[1]);
        node_bounds.min[2] = node_bounds.min[2].min(entry.bounds.min[2]);
        node_bounds.max[0] = node_bounds.max[0].max(entry.bounds.max[0]);
        node_bounds.max[1] = node_bounds.max[1].max(entry.bounds.max[1]);
        node_bounds.max[2] = node_bounds.max[2].max(entry.bounds.max[2]);
        bucket.slots.push(slot);
        bucket.count = u8::try_from(slot_index + 1).unwrap_or(0x10);
        result.slots_written += 1;
    }
    let (min_bits, max_bits) = bounds_to_bits(*node_bounds);
    result.node_bounds_min = min_bits;
    result.node_bounds_max = max_bits;
    Ok(result)
}

/// Binding context consumed by `0x141bf3a80`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneBucketBindingContext {
    /// Distance falloff scale (`+0x00`).
    pub falloff_scale: f32,
    /// Inner falloff radius (`+0x04`).
    pub inner_radius: f32,
    /// Outer rejection cutoff (`+0x08`).
    pub outer_cutoff: f32,
    /// Update stamp stored at slot `+0x64` (`+0x1c`).
    pub stamp: u32,
    /// Point-query center (`+0x24..+0x2c`) for mode-0 falloff gates.
    pub query_center: [f32; 3],
    /// Box-query minimum (`+0x7c..+0x84`) for mode-2 overlap gates.
    pub query_min: [f32; 3],
    /// Box-query maximum (`+0x88..+0x90`) for mode-2 overlap gates.
    pub query_max: [f32; 3],
    /// Node word (`node + 0x50`) copied into the container descriptor.
    pub node_word: u32,
    /// Context qword copied to descriptor `+0xa0` (`+0x38`).
    pub context_qword: u64,
    /// Context dword copied to descriptor `+0xa8` (`+0x40`).
    pub context_dword: u32,
}

/// One container descriptor built from a bound bucket slot for `0x141b7f690`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneBucketContainerDescriptor {
    pub node_word: u32,
    pub key: u32,
    /// Clean-room candidate tag from the source record; not part of the
    /// client descriptor bytes.
    pub candidate: Option<usize>,
    pub payload_u32: [u32; 7],
    pub bounds: WmoSceneListBounds,
    pub flags_word: u16,
    pub tail_word_24: u16,
    pub tail_word_26: u16,
    pub payload_flag: u8,
    pub slot_flags: u8,
    pub bitset: [u64; 4],
    pub context_qword: u64,
    pub context_dword: u32,
}

/// Per-slot binding outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneBucketSlotBinding {
    pub bucket_index: usize,
    pub slot_index: usize,
    /// True when slot flag bit `0x04` selected the box-overlap branch.
    pub mode_two: bool,
    pub target_word: u16,
    pub smoothed_word: u16,
    pub stamp: u32,
    pub created_container: bool,
}

/// Result counters from one `0x141bf3a80` binding pass.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneBucketBindingResult {
    pub slots_considered: usize,
    pub mode_a_accepted: usize,
    pub mode_a_rejected: usize,
    pub mode_b_accepted: usize,
    pub mode_b_rejected: usize,
    pub containers_created: usize,
    /// Recomputed node active-slot count (`node+0xac`).
    pub node_active_slots: usize,
    /// Bucket active counts in head-to-tail traversal order.
    pub bucket_active: Vec<u8>,
    pub slot_bindings: Vec<WmoSceneBucketSlotBinding>,
    pub descriptors: Vec<WmoSceneBucketContainerDescriptor>,
}

fn binding_delta(stamp: u32, previous: u32) -> u16 {
    let shifted = stamp.wrapping_sub(previous).wrapping_shl(8);
    let converted = (shifted as f32).trunc() as u64;
    u16::try_from(converted.min(u64::from(u16::MAX))).unwrap_or(u16::MAX)
}

fn point_box_axis(center: f32, min: f32, max: f32) -> f32 {
    if center < min {
        min - center
    } else if center > max {
        max - center
    } else {
        0.0
    }
}

fn mode_a_overlap(slot: &WmoSceneBucketSlot, context: &WmoSceneBucketBindingContext) -> bool {
    let bounds = slot.bounds();
    !(bounds.max[0] < context.query_min[0]
        || bounds.max[1] < context.query_min[1]
        || bounds.max[2] < context.query_min[2]
        || bounds.min[0] > context.query_max[0]
        || bounds.min[1] > context.query_max[1]
        || bounds.min[2] > context.query_max[2])
}

fn mode_b_accepts(slot: &WmoSceneBucketSlot, context: &WmoSceneBucketBindingContext) -> bool {
    let bounds = slot.bounds();
    let dx = point_box_axis(context.query_center[0], bounds.min[0], bounds.max[0]);
    let dy = point_box_axis(context.query_center[1], bounds.min[1], bounds.max[1]);
    let dz = point_box_axis(context.query_center[2], bounds.min[2], bounds.max[2]);
    let distance = ((dy * dy + dx * dx) + dz * dz).sqrt();
    if distance > context.outer_cutoff {
        return false;
    }
    let mut falloff = distance - context.inner_radius;
    if falloff.is_nan() || falloff <= 0.0 {
        falloff = 0.0;
    }
    let scaled = falloff * context.falloff_scale;
    let score = slot.score();
    scaled * scaled <= score * score * WMO_SCENE_BUCKET_BIND_SCORE_FACTOR
}

fn container_descriptor(
    slot: &WmoSceneBucketSlot,
    context: &WmoSceneBucketBindingContext,
) -> WmoSceneBucketContainerDescriptor {
    let record = &slot.record;
    WmoSceneBucketContainerDescriptor {
        node_word: context.node_word,
        key: if record.flags_word & WMO_SCENE_BUCKET_RECORD_FLAG_BOUND != 0 {
            record.key
        } else {
            0
        },
        candidate: record.container,
        payload_u32: record.payload_u32,
        bounds: slot.bounds(),
        flags_word: record.flags_word,
        tail_word_24: record.padding as u16,
        tail_word_26: (record.padding >> 16) as u16,
        payload_flag: slot.payload_flag,
        slot_flags: slot.flags,
        bitset: slot.bitset,
        context_qword: context.context_qword,
        context_dword: context.context_dword,
    }
}

/// Activate bound buckets using pinned `0x141bf3a80` rules.
///
/// Walks the node bucket chain from `head`, recomputes per-bucket active
/// counts (`bucket + 0x01`) and the node total (`node + 0xac`), evaluates
/// mode-2 box-overlap or mode-0 point-falloff gates into the target word
/// (`+0x62`), smooths the factor word (`+0x60`) by the stamp delta, and
/// creates/refcounts a container for slots whose target word is non-zero and
/// whose bound flag (`flags & 0x01`) is clear. Container tags come from the
/// clean-room source record field; the descriptor mirrors the client's
/// `0x141b7f690` input.
#[allow(clippy::too_many_lines)]
#[must_use]
pub fn pinned_scene_bucket_bind(
    buckets: &mut [WmoSceneBucket],
    head: Option<usize>,
    context: &WmoSceneBucketBindingContext,
) -> WmoSceneBucketBindingResult {
    let mut result = WmoSceneBucketBindingResult {
        slots_considered: 0,
        mode_a_accepted: 0,
        mode_a_rejected: 0,
        mode_b_accepted: 0,
        mode_b_rejected: 0,
        containers_created: 0,
        node_active_slots: 0,
        bucket_active: Vec::new(),
        slot_bindings: Vec::new(),
        descriptors: Vec::new(),
    };
    let Some(first_bucket) = head else {
        return result;
    };
    let mut bucket_index = Some(first_bucket);
    let mut visited = 0usize;
    while let Some(index) = bucket_index {
        if index >= buckets.len() || visited > buckets.len() {
            break;
        }
        visited += 1;
        let bucket = &mut buckets[index];
        let count = usize::from(bucket.count).min(bucket.slots.len());
        bucket.active_count = 0;
        for slot_index in 0..count {
            result.slots_considered += 1;
            let slot = &mut bucket.slots[slot_index];
            let mode_two = slot.flags & WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO != 0;
            let target_word = if mode_two {
                if mode_a_overlap(slot, context) {
                    result.mode_a_accepted += 1;
                    WMO_SCENE_BUCKET_BIND_ACCEPT_WORD
                } else {
                    result.mode_a_rejected += 1;
                    0
                }
            } else if mode_b_accepts(slot, context) {
                result.mode_b_accepted += 1;
                WMO_SCENE_BUCKET_BIND_ACCEPT_WORD
            } else {
                result.mode_b_rejected += 1;
                0
            };
            let delta = binding_delta(context.stamp, slot.word_stamp);
            let old_word = slot.word_low;
            let smoothed = if target_word > old_word {
                old_word.saturating_add(delta).min(target_word)
            } else {
                old_word.saturating_sub(delta).max(target_word)
            };
            slot.word_low = smoothed;
            slot.word_high = target_word;
            slot.word_stamp = context.stamp;
            let mut created_container = false;
            if target_word != 0 && slot.flags & WMO_SCENE_BUCKET_SLOT_FLAG_BOUND == 0 {
                let descriptor = container_descriptor(slot, context);
                result.descriptors.push(descriptor);
                slot.flags |= WMO_SCENE_BUCKET_SLOT_FLAG_BOUND;
                slot.container = slot.record.container;
                result.containers_created += 1;
                created_container = true;
            }
            if smoothed != 0 {
                bucket.active_count = bucket.active_count.saturating_add(1);
            }
            result.slot_bindings.push(WmoSceneBucketSlotBinding {
                bucket_index: index,
                slot_index,
                mode_two,
                target_word,
                smoothed_word: smoothed,
                stamp: context.stamp,
                created_container,
            });
        }
        result.node_active_slots += usize::from(bucket.active_count);
        result.bucket_active.push(bucket.active_count);
        bucket_index = bucket.next;
    }
    result
}

/// Per-slot word state after `0x141bf40a0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoSceneBucketDecaySlot {
    pub bucket_index: usize,
    pub slot_index: usize,
    pub word_low: u16,
    pub word_high: u16,
    pub word_stamp: u32,
}

/// Result of pinned `0x141bf40a0` bucket word decay pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneBucketDecayResult {
    pub buckets_considered: usize,
    pub slots_considered: usize,
    /// Recomputed node active-slot count (`node+0xac`).
    pub node_active_slots: usize,
    /// Bucket active counts in head-to-tail traversal order.
    pub bucket_active: Vec<u8>,
    pub slots: Vec<WmoSceneBucketDecaySlot>,
}

/// Decay bucket slot words toward zero using pinned `0x141bf40a0` rules.
///
/// Walks the bucket chain from `head`, clears each slot target word
/// (`+0x62`), reduces the smoothed word (`+0x60`) by the stamp delta
/// `min(0xffff, trunc(f32((stamp - old_stamp) << 8)))` clamped at zero,
/// stores the new stamp (`+0x64`), and recomputes bucket active counts
/// (`bucket+0x01`) and the node active total (`node+0xac`). The pass does
/// not inspect slot flags or containers.
#[must_use]
pub fn pinned_scene_bucket_decay(
    buckets: &mut [WmoSceneBucket],
    head: Option<usize>,
    stamp: u32,
) -> WmoSceneBucketDecayResult {
    let mut result = WmoSceneBucketDecayResult {
        buckets_considered: 0,
        slots_considered: 0,
        node_active_slots: 0,
        bucket_active: Vec::new(),
        slots: Vec::new(),
    };
    let Some(first_bucket) = head else {
        return result;
    };
    let mut bucket_index = Some(first_bucket);
    let mut visited = 0usize;
    while let Some(index) = bucket_index {
        if index >= buckets.len() || visited > buckets.len() {
            break;
        }
        visited += 1;
        result.buckets_considered += 1;
        let bucket = &mut buckets[index];
        let count = usize::from(bucket.count).min(bucket.slots.len());
        bucket.active_count = 0;
        for slot_index in 0..count {
            let slot = &mut bucket.slots[slot_index];
            result.slots_considered += 1;
            let delta = binding_delta(stamp, slot.word_stamp);
            let smoothed = slot.word_low.saturating_sub(delta);
            slot.word_low = smoothed;
            slot.word_high = 0;
            slot.word_stamp = stamp;
            if smoothed != 0 {
                bucket.active_count = bucket.active_count.saturating_add(1);
            }
            result.slots.push(WmoSceneBucketDecaySlot {
                bucket_index: index,
                slot_index,
                word_low: smoothed,
                word_high: 0,
                word_stamp: stamp,
            });
        }
        result.node_active_slots += usize::from(bucket.active_count);
        result.bucket_active.push(bucket.active_count);
        bucket_index = bucket.next;
    }
    result
}

impl WmoSceneBucketSlot {
    /// Bounds reconstructed from stored `f32` bits.
    #[must_use]
    pub fn bounds(&self) -> WmoSceneListBounds {
        bounds_from_bits(self.bounds_min, self.bounds_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(min: f32, max: f32) -> WmoSceneListBounds {
        WmoSceneListBounds {
            min: [min, min, min],
            max: [max, max, max],
        }
    }

    fn source(count: usize) -> WmoSceneBucketSource {
        let entries = (0..count)
            .map(|index| WmoSceneBucketSourceEntry {
                bounds: bounds(index as f32, index as f32 + 1.0),
                score: index as f32,
            })
            .collect::<Vec<_>>();
        let records = (0..count)
            .map(|index| {
                WmoSceneBucketSourceRecord::new(
                    if index == 1 { 1 } else { 0 },
                    if index == 2 { 5 } else { 0 },
                    Some(index),
                )
            })
            .collect::<Vec<_>>();
        WmoSceneBucketSource {
            entries,
            records,
            flags: None,
            ranges: vec![WmoSceneBucketSourceRange { start: 8, end: 10 }],
            range_words: vec![0, 1, 2, 3, 4, 5, 6, 7, 9, 17, 31],
            count,
            score_scale: 1.0,
            score_threshold: 100.0,
            score_high_scale: 1.0,
            min_score: 0.0,
            max_score: 100.0,
            mode: 0,
        }
    }

    #[test]
    fn splits_into_multiple_buckets_and_prepends_head() {
        let mut source = source(20);
        source.records[2].flags_word |= 0x0080;
        source.records[2].range_word = 0;
        let mut buckets = Vec::new();
        let mut head = None;
        let mut node_bounds = WmoSceneListBounds {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        let result =
            pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
                .expect("bucket build");
        assert_eq!(result.buckets_allocated, 2);
        assert_eq!(result.slots_written, 19);
        assert_eq!(result.range_bits_set, 3);
        assert_eq!(result.skipped_record_flag, 1);
        assert_eq!(head, Some(1));
        assert_eq!(buckets.len(), 2);
        assert_eq!(buckets[1].next, Some(0));
        assert_eq!(buckets[0].count, 16);
        assert_eq!(buckets[1].count, 3);
        assert_eq!(buckets[0].slots[0].payload_flag, 0x80);
        assert!(buckets[0].slots[0].record.flags_word & 8 != 0);
        assert_eq!(
            buckets[0].slots[1].bitset[0],
            (1 << 9) | (1 << 17) as u64 | (1 << 31)
        );
        assert_eq!(node_bounds.min, [0.0; 3]);
        assert_eq!(node_bounds.max, [20.0; 3]);
    }

    #[test]
    fn applies_score_threshold_high_skip_and_early_stop() {
        let mut source = source(4);
        source.score_scale = 2.0;
        source.score_threshold = 3.0;
        source.score_high_scale = 0.5;
        source.max_score = 4.0;
        source.min_score = 1.5;
        // scores: 0*2=0 (<min => stop immediately)
        let mut buckets = Vec::new();
        let mut head = None;
        let mut node_bounds = bounds(0.0, 0.0);
        let result =
            pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
                .expect("bucket build");
        assert_eq!(result.entries_considered, 1);
        assert_eq!(result.stopped_score_low, 1);
        assert_eq!(result.slots_written, 0);
        // Start at score 2: 2*2=4 >= threshold -> *0.5 = 2, in range.
        source.entries[0].score = 2.0;
        let result =
            pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
                .expect("bucket build");
        assert_eq!(result.slots_written, 3); // index0, index2, index3
        assert_eq!(result.skipped_record_flag, 1);
        assert_eq!(result.skipped_score_high, 0);
    }

    fn binding_context() -> WmoSceneBucketBindingContext {
        WmoSceneBucketBindingContext {
            falloff_scale: 1.0,
            inner_radius: 1.0,
            outer_cutoff: 20.0,
            stamp: 1,
            query_center: [0.0, 0.0, 0.0],
            query_min: [0.0, 0.0, 0.0],
            query_max: [2.0, 2.0, 2.0],
            node_word: 0x1234,
            context_qword: 0x1122_3344_5566_7788,
            context_dword: 0x99aa_bbcc,
        }
    }

    #[test]
    fn binds_mode_b_slots_and_smooths_words() {
        let mut source = source(2);
        source.records[1].flags_word = 0;
        source.entries[0].bounds = bounds(0.0, 1.0);
        source.entries[0].score = 1.0;
        source.entries[1].bounds = bounds(10.0, 11.0);
        source.entries[1].score = 0.1;
        source.records[0].key = 100;
        source.records[0].payload_u32 = [1, 2, 3, 4, 5, 6, 7];
        source.records[0].flags_word = WMO_SCENE_BUCKET_SOURCE_RECORD_RANGE_FLAG;
        source.records[0].range_word = 0;
        source.records[0].padding = 0x2222_1111;
        source.ranges[0] = WmoSceneBucketSourceRange { start: 0, end: 2 };
        source.range_words = vec![3, 17, 31];
        let mut buckets = Vec::new();
        let mut head = None;
        let mut node_bounds = WmoSceneListBounds {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
            .expect("bucket build");
        let context = binding_context();
        let result = pinned_scene_bucket_bind(&mut buckets, head, &context);
        assert_eq!(result.slots_considered, 2);
        assert_eq!(result.mode_b_accepted, 1);
        assert_eq!(result.mode_b_rejected, 1);
        assert_eq!(result.containers_created, 1);
        assert_eq!(result.node_active_slots, 1);
        assert_eq!(result.bucket_active, vec![1]);
        assert_eq!(buckets[0].active_count, 1);
        let accepted = &buckets[0].slots[0];
        assert_eq!(accepted.flags, WMO_SCENE_BUCKET_SLOT_FLAG_BOUND);
        assert_eq!(accepted.word_low, 0x0100);
        assert_eq!(accepted.word_high, WMO_SCENE_BUCKET_BIND_ACCEPT_WORD);
        assert_eq!(accepted.word_stamp, 1);
        assert_eq!(accepted.container, Some(0));
        let rejected = &buckets[0].slots[1];
        assert_eq!(rejected.flags, 0);
        assert_eq!(rejected.word_low, 0);
        assert_eq!(rejected.word_high, 0);
        assert_eq!(rejected.word_stamp, 1);
        assert_eq!(rejected.container, None);
        let descriptor = &result.descriptors[0];
        assert_eq!(descriptor.node_word, 0x1234);
        assert_eq!(descriptor.key, 100);
        assert_eq!(descriptor.candidate, Some(0));
        assert_eq!(descriptor.payload_u32, [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(descriptor.bounds, bounds(0.0, 1.0));
        assert_eq!(
            descriptor.flags_word,
            WMO_SCENE_BUCKET_SOURCE_RECORD_RANGE_FLAG | WMO_SCENE_BUCKET_RECORD_FLAG_BOUND
        );
        assert_eq!(descriptor.tail_word_24, 0x1111);
        assert_eq!(descriptor.tail_word_26, 0x2222);
        assert_eq!(descriptor.payload_flag, 0x80);
        assert_eq!(descriptor.bitset[0], (1 << 3) | (1 << 17) | (1 << 31));
        assert_eq!(descriptor.context_qword, context.context_qword);
        assert_eq!(descriptor.context_dword, context.context_dword);
        // Second update smooths further without creating another container.
        let mut next = context;
        next.stamp = 2;
        let second = pinned_scene_bucket_bind(&mut buckets, head, &next);
        assert_eq!(second.containers_created, 0);
        assert!(second.descriptors.is_empty());
        assert_eq!(buckets[0].slots[0].word_low, 0x0200);
        assert_eq!(buckets[0].slots[0].word_stamp, 2);
        assert_eq!(second.node_active_slots, 1);
        // Third update rejects the slot; smoothing decays to zero and clears active count.
        let mut leave = next;
        leave.stamp = 3;
        leave.query_center = [100.0, 100.0, 100.0];
        let third = pinned_scene_bucket_bind(&mut buckets, head, &leave);
        assert_eq!(third.mode_b_rejected, 2);
        assert_eq!(buckets[0].slots[0].word_low, 0x0100);
        assert_eq!(buckets[0].slots[0].word_high, 0);
        assert_eq!(third.node_active_slots, 1);
        let mut leave_more = leave;
        leave_more.stamp = 4;
        let fourth = pinned_scene_bucket_bind(&mut buckets, head, &leave_more);
        assert_eq!(buckets[0].slots[0].word_low, 0);
        assert_eq!(fourth.node_active_slots, 0);
        // Container stays bound until teardown.
        assert_eq!(buckets[0].slots[0].flags, WMO_SCENE_BUCKET_SLOT_FLAG_BOUND);
        assert_eq!(buckets[0].slots[0].container, Some(0));
    }

    #[test]
    fn binds_mode_a_overlap_slots_and_respects_existing_bind() {
        let mut source = source(2);
        source.mode = 2;
        source.records[1].flags_word = 0;
        source.entries[0].bounds = bounds(1.0, 1.5);
        source.entries[1].bounds = bounds(5.0, 6.0);
        let mut buckets = Vec::new();
        let mut head = None;
        let mut node_bounds = WmoSceneListBounds {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
            .expect("bucket build");
        let context = binding_context();
        let result = pinned_scene_bucket_bind(&mut buckets, head, &context);
        assert_eq!(result.mode_a_accepted, 1);
        assert_eq!(result.mode_a_rejected, 1);
        assert_eq!(result.containers_created, 1);
        assert_eq!(result.node_active_slots, 1);
        assert!(result.slot_bindings[0].mode_two);
        assert_eq!(
            buckets[0].slots[0].flags,
            WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO | WMO_SCENE_BUCKET_SLOT_FLAG_BOUND
        );
        assert_eq!(
            buckets[0].slots[0].word_high,
            WMO_SCENE_BUCKET_BIND_ACCEPT_WORD
        );
        assert_eq!(
            buckets[0].slots[1].flags,
            WMO_SCENE_BUCKET_SLOT_FLAG_MODE_TWO
        );
        // Re-running keeps the container and does not duplicate descriptors.
        let mut next = context;
        next.stamp = 2;
        let second = pinned_scene_bucket_bind(&mut buckets, head, &next);
        assert_eq!(second.containers_created, 0);
        assert!(second.descriptors.is_empty());
        assert_eq!(buckets[0].slots[0].word_low, 0x0200);
    }

    #[test]
    fn decays_bucket_words_to_zero_and_recomputes_active_counts() {
        let mut source = source(2);
        source.records[1].flags_word = 0;
        source.entries[0].bounds = bounds(0.0, 1.0);
        source.entries[0].score = 1.0;
        source.entries[1].bounds = bounds(0.0, 1.0);
        source.entries[1].score = 1.0;
        let mut buckets = Vec::new();
        let mut head = None;
        let mut node_bounds = WmoSceneListBounds {
            min: [f32::INFINITY; 3],
            max: [f32::NEG_INFINITY; 3],
        };
        pinned_scene_bucket_populate(&source, &mut buckets, &mut head, &mut node_bounds)
            .expect("bucket build");
        let context = binding_context();
        let bound = pinned_scene_bucket_bind(&mut buckets, head, &context);
        assert_eq!(bound.node_active_slots, 2);
        let same_stamp = pinned_scene_bucket_decay(&mut buckets, head, 1);
        assert_eq!(same_stamp.buckets_considered, 1);
        assert_eq!(same_stamp.slots_considered, 2);
        assert_eq!(same_stamp.node_active_slots, 2);
        assert_eq!(same_stamp.bucket_active, vec![2]);
        assert_eq!(buckets[0].slots[0].word_low, 0x0100);
        assert_eq!(buckets[0].slots[0].word_high, 0);
        assert_eq!(buckets[0].slots[0].word_stamp, 1);
        let next = pinned_scene_bucket_decay(&mut buckets, head, 2);
        assert_eq!(next.node_active_slots, 0);
        assert_eq!(next.bucket_active, vec![0]);
        assert_eq!(buckets[0].active_count, 0);
        assert_eq!(buckets[0].slots[0].word_low, 0);
        assert_eq!(buckets[0].slots[0].word_high, 0);
        assert_eq!(buckets[0].slots[0].word_stamp, 2);
        assert_eq!(buckets[0].slots[1].word_low, 0);
        assert_eq!(buckets[0].slots[1].word_stamp, 2);
        assert_eq!(next.slots.len(), 2);
        assert_eq!(next.slots[0].word_low, 0);
        assert_eq!(next.slots[0].word_high, 0);
        assert_eq!(next.slots[0].word_stamp, 2);
        assert_eq!(same_stamp.slots[0].word_low, 0x0100);
        assert_eq!(same_stamp.slots[0].word_high, 0);
    }
}
