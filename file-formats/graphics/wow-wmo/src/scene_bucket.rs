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
//! leaves container pointers zero; the engine binds them from record metadata
//! in a separate clean-room step.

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
    pub word_low: u16,
    pub word_high: u16,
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
}
