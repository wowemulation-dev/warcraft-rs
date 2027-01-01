//! Pinned branch-A target payload mutation from `0x141bcf2c0`,
//! `0x141bc3960`, and `0x141c5fd60`.
//!
//! The three calls at `0x141c5b731`, `0x141c5b76a`, and `0x141c5b7e5`
//! mutate typed target state and payload objects:
//!
//! - `0x141bcf2c0` updates the target state object at target `+0x178`:
//!   timer countdown clamp `0x2710`, timer advance branch against owner
//!   count `+0x00`, schedule table checks at `0x1448dcb20`, predicate
//!   dispatch `0x141bcf590` (six kinds), and sample interpolation
//!   `timer_base * 100 + ((timer_span - timer_base) * 100 * sample) >> 16`
//!   using the `0x1402e9ca0` sample step;
//! - `0x141bc3960` runs payload virtual outputs (`+0x860`, `+0x918`,
//!   `+0x868`, `+0x880`), computes a distance falloff/scale in
//!   `0x141bc3860` or the alternate linear branch, and applies the LOD
//!   index through `0x14194efd0` into payload bytes `+0x3cc..+0x3cf`;
//! - `0x141c5fd60` gates on payload byte `+0x17 == 0`, appends the payload
//!   to the active-payload pointer vector at manager `+0x40`, appends the
//!   child bounds to the 24-byte bounds vector at manager `+0x60`, and
//!   unions the bounds into manager `+0x80/+0x8c`.

use crate::scene_list::WmoSceneListBounds;

/// State object flags byte (`+0x00`).
pub const WMO_SCENE_ACTIVE_STATE_FLAGS_OFFSET: usize = 0x00;
/// State object predicate result byte (`+0x01`).
pub const WMO_SCENE_ACTIVE_STATE_RESULT_OFFSET: usize = 0x01;
/// State object schedule word (`+0x02`).
pub const WMO_SCENE_ACTIVE_STATE_WORD_2_OFFSET: usize = 0x02;
/// State timer dword (`+0x04`).
pub const WMO_SCENE_ACTIVE_STATE_TIMER_OFFSET: usize = 0x04;
/// State epoch dword (`+0x08`).
pub const WMO_SCENE_ACTIVE_STATE_EPOCH_OFFSET: usize = 0x08;
/// State predicate kind byte (`+0x10`).
pub const WMO_SCENE_ACTIVE_STATE_KIND_OFFSET: usize = 0x10;
/// State flags word (`+0x12`).
pub const WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_OFFSET: usize = 0x12;
/// State timer base dword (`+0x14`).
pub const WMO_SCENE_ACTIVE_STATE_TIMER_BASE_OFFSET: usize = 0x14;
/// State timer span dword (`+0x18`).
pub const WMO_SCENE_ACTIVE_STATE_TIMER_SPAN_OFFSET: usize = 0x18;
/// State timer clamp (`0x2710`).
pub const WMO_SCENE_ACTIVE_STATE_TIMER_CLAMP: u32 = 0x2710;
/// State flags bit set on timer refresh (`0x02`).
pub const WMO_SCENE_ACTIVE_STATE_FLAG_REFRESH: u8 = 0x02;
/// State flags bit cleared on timer refresh (`0x04`).
pub const WMO_SCENE_ACTIVE_STATE_FLAG_SCHEDULE: u8 = 0x04;
/// State flags word bit 2 gating schedule match.
pub const WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_PRIMARY: u16 = 0x04;
/// State flags word bit 3 gating secondary state bit.
pub const WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_SECONDARY: u16 = 0x08;
/// State secondary flag bit (`0x08`).
pub const WMO_SCENE_ACTIVE_STATE_FLAG_SECONDARY: u8 = 0x08;

/// Payload bounds gate byte (`+0x17`); zero permits bounds appends.
pub const WMO_SCENE_ACTIVE_PAYLOAD_BOUNDS_GATE_OFFSET: usize = 0x17;
/// Payload LOD maximum byte (`+0x3cc`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_MAX_OFFSET: usize = 0x3cc;
/// Payload LOD current byte (`+0x3cd`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_MIN_OFFSET: usize = 0x3cd;
/// Payload LOD clamp byte (`+0x3ce`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_CLAMP_OFFSET: usize = 0x3ce;
/// Payload LOD requested byte (`+0x3cf`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_REQUEST_OFFSET: usize = 0x3cf;
/// Payload LOD upper clamp (`7`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_LIMIT: u8 = 7;
/// Distance epsilon (`0x34800000`, `2.384_185_8e-7`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_DISTANCE_EPSILON: f32 = 2.384_185_8e-7;
/// Pointer-vector growth threshold (`0x20`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_POINTER_GROWTH: u32 = 0x20;
/// Bounds-vector growth threshold (`0xa`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_BOUNDS_GROWTH: u32 = 0xa;

/// Schedule table pinned at `0x1448dcb20` (`[kind][0]` and `[kind][2]`
/// are compared with state word `+0x02`).
pub const WMO_SCENE_ACTIVE_PAYLOAD_SCHEDULE_TABLE: [[u32; 4]; 8] = [
    [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
    [0x0000_0000, 0x0000_0632, 0x0000_0636, 0x0000_0638],
    [0x0000_0000, 0x0000_0682, 0x0000_0684, 0x0000_0686],
    [0x0000_0000, 0x0000_0688, 0x0000_068a, 0x0000_068c],
    [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
    [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
    [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
    [0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000],
];

/// Pinned 256-dword lookup region at `0x143c0a3d0` consumed by
/// `0x1402e9ca0` (indices 0..251).
pub const WMO_SCENE_ACTIVE_SAMPLE_TABLE: [u32; 256] = [
    0x9927148e, 0x08c7aafd, 0x1f3ee6d5, 0xda55bbf6, 0x6a4aa075, 0xff97bde8, 0x9fbc9bde, 0x46a18a81,
    0x63e30b6e, 0x5d6c7a76, 0xca69d388, 0x25b947c3, 0x3fa2ab83, 0xba7c41a6, 0x0195ace5, 0xc109cf7e,
    0x717062d9, 0x0205db8d, 0x54ef8724, 0x3037d4c6, 0x7bcb1bd0, 0xecd8e4b8, 0xdcadce49, 0xc494a913,
    0x0dae398f, 0x0edd5218, 0x85f5fa78, 0x6dafd258, 0x3b53b2a4, 0xbe50a551, 0x11f42dfc, 0xf1169848,
    0x663ddf86, 0x2f2e445e, 0x176b0736, 0xb64c298b, 0xe75f89e2, 0xe121a7cd, 0xed65c94d, 0x239ceefe,
    0x04b77d33, 0x402a9a9e, 0xf35b10b3, 0x921c7782, 0x571e4e20, 0x8c067222, 0xfb732c67, 0xbf0ac259,
    0x0cf95c79, 0x68121a28, 0x42193474, 0xf884c0b1, 0x9d15f038, 0x6f3af260, 0x91eb90b4, 0x61357f1d,
    0x5603325a, 0x932bc5a3, 0x434b0f80, 0x3ce0a8f7, 0x2664d196, 0x4fcc45d7, 0xb5e9b0c8, 0xea31d600,
    0xc0000000, 0xbfeef007, 0xbfdddcc6, 0xbfcccccd, 0xbfbbbcd3, 0xbfaaa993, 0xbf99999a, 0xbf8889a0,
    0xbf6eecc0, 0xbf4ccccd, 0xbf2aacda, 0xbf088659, 0xbecccccd, 0xbe888ce7, 0xbe087fcc, 0x00000000,
    0x3e087fcc, 0x3e888ce7, 0x3ecccccd, 0x3f088659, 0x3f2aacda, 0x3f4ccccd, 0x3f6eecc0, 0x3f8889a0,
    0x3f99999a, 0x3faaa993, 0x3fbbbcd3, 0x3fcccccd, 0x3fdddcc6, 0x3feef007, 0x40000000, 0x00000000,
    0xbf800000, 0xbf6eecc0, 0xbf5de00d, 0xbf4ccccd, 0xbf3bb98c, 0xbf2aacda, 0xbf19999a, 0xbf088659,
    0xbeeef34d, 0xbecccccd, 0xbeaaa64c, 0xbe888ce7, 0xbe4ccccd, 0xbe087fcc, 0xbd889a02, 0x00000000,
    0x3d889a02, 0x3e087fcc, 0x3e4ccccd, 0x3e888ce7, 0x3eaaa64c, 0x3ecccccd, 0x3eeef34d, 0x3f088659,
    0x3f19999a, 0x3f2aacda, 0x3f3bb98c, 0x3f4ccccd, 0x3f5de00d, 0x3f6eecc0, 0x3f800000, 0x00000000,
    0xbf800000, 0xbf5de00d, 0xbf3bb98c, 0xbf19999a, 0xbeeef34d, 0xbeaaa64c, 0xbe4ccccd, 0xbd889a02,
    0x3d889a02, 0x3e4ccccd, 0x3eaaa64c, 0x3eeef34d, 0x3f19999a, 0x3f3bb98c, 0x3f5de00d, 0x3f800000,
    0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x6c705343, 0x46656e69, 0x65746c69, 0x493a3a72,
    0x2874696e, 0x70732029, 0x656e696c, 0x61727544, 0x6e6f6974, 0x2c75253d, 0x72617020, 0x3d736d61,
    0x6e5f6d7b, 0x654b6d75, 0x253d7379, 0x6d202c64, 0x6570735f, 0x654b6465, 0x253d7379, 0x6d202c70,
    0x7361625f, 0x65705365, 0x253d6465, 0x6d202c67, 0x6c69665f, 0x46726574, 0x7367616c, 0x7568253d,
    0x5f6d202c, 0x72617473, 0x66664f74, 0x3d746573, 0x2c646825, 0x615f6d20, 0x64656464, 0x74536f54,
    0x3d747261, 0x7d646825, 0x0000000a, 0x00000000, 0x00000001, 0x00000002, 0x00000000, 0x2a800000,
    0x3f0852f8, 0x3f26f151, 0x3f6a4b55, 0x3f758559, 0x3f82be62, 0x00000000, 0x00000000, 0x00000000,
    0xbf13cd3a, 0x3f800000, 0x3f13cd3a, 0x3f800000, 0x00000000, 0x3f638e39, 0xbf464bf8, 0x3f0e38e4,
    0x3f464bf8, 0x3f0e38e4, 0xbeae11ff, 0x3f26f2fc, 0x3eae11ff, 0x3f26f2fc, 0xbf5c736e, 0x3eb21a08,
    0x3f5c736e, 0x3eb21a08, 0x00000000, 0x3f11a2b4, 0xbf09d920, 0x3ef50ed1, 0x3f09d920, 0x3ef50ed1,
    0xbf67fb67, 0x3e729cf6, 0x3f67fb67, 0x3e729cf6, 0xbe745897, 0x3eef926a, 0x3e745897, 0x3eef926a,
    0xbf294505, 0x3eb8b5be, 0x3f294505, 0x3eb8b5be, 0xbf6eb652, 0x3e2f6fb0, 0x3f6eb652, 0x3e2f6fb0,
    0x00000000, 0x3ed5febf, 0xbecfcaf0, 0x3ec37f3a, 0x3ecfcaf0, 0x3ec37f3a, 0xbf3dd4fd, 0x3e8f358c,
    0x3f3dd4fd, 0x3e8f358c, 0xbf72f8bc, 0x3e0497b5, 0x3f72f8bc, 0x3e0497b5, 0xbe3bd64a, 0x3eb9b1b0,
];

/// Type-specific predicate data for state `+0x20..+0x2c`.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum WmoSceneActivePayloadPredicate {
    #[default]
    None,
    Sphere {
        radius: f32,
    },
    /// Pairs `[[low0, high0], [low1, high1]]` at `+0x20/+0x28` and
    /// `+0x24/+0x2c`.
    Intervals {
        pairs: [[u32; 2]; 2],
    },
    /// Eight `u16` words at `+0x20..+0x2e`.
    WordSet {
        values: [u16; 8],
    },
    MatchDword {
        value: u32,
    },
}

/// Target state object at target `+0x178` consumed by `0x141bcf2c0`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadState {
    pub flags: u8,
    pub result: u8,
    pub word_2: u16,
    pub timer: u32,
    pub epoch: u32,
    pub kind: u8,
    pub flags_word: u16,
    pub timer_base: u32,
    pub timer_span: u32,
    pub predicate: WmoSceneActivePayloadPredicate,
}

/// Owner object at `[[worker+0x18]+0xab4]` consumed by `0x141bcf590`
/// and `0x141bcf2c0`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadOwner {
    /// Count at `+0x00`.
    pub count: u32,
    /// Center position at `+0x08/+0x0c/+0x10`.
    pub center: [f32; 3],
    /// Word at `+0x14` used by kind 2 interval tests.
    pub word_14: u32,
    /// Word at `+0x1c` used by kind 3 word-set tests.
    pub word_1c: u32,
    /// Four words at `+0x20..+0x2c` used by kind 6.
    pub words_20: [u32; 4],
}

/// Query struct at stack `+0x30` derived from `0x143a2eb80` time and
/// target transform position.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadQuery {
    /// Global time dword at `+0x08`.
    pub current: u32,
    /// Position `[f32;3]` at `+0x0c..+0x14`.
    pub position: [f32; 3],
}

/// Mutable sample state at worker `+0x184` for `0x1402e9ca0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneActivePayloadSampleState {
    pub accumulated: u32,
    pub word: u32,
}

/// Worker runtime context at `worker+0x37c` consumed by `0x141bc3960`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadContext {
    /// Position at `+0x00/+0x04/+0x08`.
    pub position: [f32; 3],
    pub field_0c: f32,
    pub field_10: f32,
    pub field_14: f32,
    pub field_1c: f32,
    pub field_20: f32,
    pub field_28: f32,
    pub field_30: f32,
    pub field_34: f32,
    pub field_38: f32,
    pub field_3c: f32,
    pub field_40: f32,
    pub field_44: f32,
}

/// Virtual-output view of a payload object (`target+0x50`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayload {
    /// Byte at `+0x17`; nonzero skips `0x141c5fd60`.
    pub bounds_gate: u8,
    /// Virtual `+0x860` result; zero skips `0x141bc3960`.
    pub vtable_860: u8,
    /// Virtual `+0x918` position output.
    pub vtable_918_position: [f32; 3],
    /// Virtual `+0x918` scalar output.
    pub vtable_918_extra: f32,
    /// Virtual `+0x868` descriptor flags byte bit `0x04`.
    pub vtable_868_flags: u8,
    /// Virtual `+0x868` descriptor float at `+0x04`.
    pub vtable_868_field_4: f32,
    /// Virtual `+0x868` descriptor float at `+0x10`.
    pub vtable_868_field_10: f32,
    /// Virtual `+0x868` descriptor float at `+0x14`.
    pub vtable_868_field_14: f32,
    /// Factor at `+0x3b8`.
    pub factor: f32,
    /// Byte at `+0x3cc`.
    pub level_3cc: u8,
    /// Byte at `+0x3cd`.
    pub level_3cd: u8,
    /// Byte at `+0x3ce`.
    pub level_3ce: u8,
    /// Byte at `+0x3cf`.
    pub level_3cf: u8,
    /// Count of virtual `+0x880` notifications after LOD updates.
    pub notify_880_calls: u32,
}

/// Active-payload bounds manager at worker `+0x48`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadBoundsManager {
    pub payloads: Vec<u64>,
    pub payload_capacity: u32,
    pub payload_growth: u32,
    pub payload_reserve_growths: usize,
    pub bounds: Vec<WmoSceneListBounds>,
    pub bounds_capacity: u32,
    pub bounds_growth: u32,
    pub bounds_reserve_growths: usize,
    pub union_min: [f32; 3],
    pub union_max: [f32; 3],
}

/// Worker runtime inputs for branch-A payload mutation.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneActivePayloadRuntime {
    pub context: WmoSceneActivePayloadContext,
    pub owner: WmoSceneActivePayloadOwner,
    pub query_current: u32,
    pub sample_state: WmoSceneActivePayloadSampleState,
    pub bounds_manager: WmoSceneActivePayloadBoundsManager,
}

/// Result flags for `0x141bcf2c0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneActiveStateUpdateResult {
    pub predicate_evaluated: bool,
    pub sample_drawn: bool,
    pub timer_reloaded: bool,
    pub schedule_matched: bool,
    pub refresh_branch: bool,
}

/// Result flags for `0x141bc3960`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WmoSceneActivePayloadScaleResult {
    pub executed: bool,
    pub flags_branch_4: bool,
    pub distance_sq: f32,
    pub distance: f32,
    pub lod_index: u8,
    pub lod_updated: bool,
}

/// Result flags for `0x141c5fd60`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneActivePayloadBoundsResult {
    pub appended: bool,
    pub skipped_gate: bool,
    pub payload_reserve_growth: bool,
    pub bounds_reserve_growth: bool,
}

/// Reproduce the `0x1402e9ca0` sample step with the pinned lookup region.
pub fn pinned_scene_active_payload_sample(state: &mut WmoSceneActivePayloadSampleState) -> u16 {
    let word = state.word;
    let byte3 = word >> 24;
    let byte2 = (word >> 16) & 0xff;
    let byte1 = (word >> 8) & 0xff;
    let byte0 = word & 0xff;
    let index3 = if byte3 >= 4 { byte3 - 4 } else { 184 + byte3 };
    let index2 = if byte2 >= 0x0c {
        byte2 - 12
    } else {
        200 + byte2
    };
    let index1 = if byte1 >= 0x18 {
        byte1 - 24
    } else {
        212 + byte1
    };
    let index0 = if byte0 >= 0x1c {
        byte0 - 28
    } else {
        216 + byte0
    };
    let hash = WMO_SCENE_ACTIVE_SAMPLE_TABLE[index3 as usize].rotate_right(31)
        ^ WMO_SCENE_ACTIVE_SAMPLE_TABLE[index2 as usize].rotate_right(30)
        ^ WMO_SCENE_ACTIVE_SAMPLE_TABLE[index1 as usize].rotate_right(29)
        ^ WMO_SCENE_ACTIVE_SAMPLE_TABLE[index0 as usize];
    state.word = (index3 << 24) | (index2 << 16) | (index1 << 8) | index0;
    state.accumulated = state.accumulated.wrapping_add(hash);
    state.accumulated as u16
}

fn schedule_matches(state: &WmoSceneActivePayloadState) -> bool {
    let entry = WMO_SCENE_ACTIVE_PAYLOAD_SCHEDULE_TABLE
        .get(state.kind as usize)
        .copied()
        .unwrap_or([0; 4]);
    let word = u32::from(state.word_2);
    word == entry[0] || word == entry[2]
}

fn interval_matches(low: u32, high: u32, value: u32) -> bool {
    if low < high {
        value >= low && value <= high
    } else {
        low > high && value >= low
    }
}

fn predicate_matches(
    owner: &WmoSceneActivePayloadOwner,
    query: &WmoSceneActivePayloadQuery,
    state: &WmoSceneActivePayloadState,
) -> bool {
    match state.kind {
        1 => {
            let WmoSceneActivePayloadPredicate::Sphere { radius } = state.predicate else {
                return false;
            };
            let dx = query.position[0] - owner.center[0];
            let dy = query.position[1] - owner.center[1];
            let dz = query.position[2] - owner.center[2];
            let dist_sq = (dy * dy + dx * dx) + dz * dz;
            let radius_sq = radius * radius;
            radius_sq > dist_sq
        }
        2 => {
            let WmoSceneActivePayloadPredicate::Intervals { pairs } = state.predicate else {
                return false;
            };
            pairs
                .iter()
                .any(|pair| interval_matches(pair[0], pair[1], owner.word_14))
        }
        3 => {
            let WmoSceneActivePayloadPredicate::WordSet { values } = state.predicate else {
                return false;
            };
            values.iter().any(|word| u32::from(*word) == owner.word_1c)
        }
        6 => {
            let WmoSceneActivePayloadPredicate::MatchDword { value } = state.predicate else {
                return false;
            };
            value != 0 && owner.words_20.contains(&value)
        }
        _ => false,
    }
}

/// Reproduce `0x141bcf2c0` state update with predicate `0x141bcf590`.
pub fn pinned_scene_active_payload_state_update(
    owner: &WmoSceneActivePayloadOwner,
    query: &WmoSceneActivePayloadQuery,
    sample: &mut WmoSceneActivePayloadSampleState,
    state: &mut WmoSceneActivePayloadState,
) -> WmoSceneActiveStateUpdateResult {
    let mut result = WmoSceneActiveStateUpdateResult::default();
    let mut remaining = state.timer;
    if (remaining as i32) > 0 {
        let delta = query.current.min(WMO_SCENE_ACTIVE_STATE_TIMER_CLAMP);
        let next = remaining.wrapping_sub(delta);
        remaining = if (next as i32) > 0 { next } else { 0 };
        state.timer = remaining;
    }
    let next_epoch = state.epoch.wrapping_add(1);
    if next_epoch < owner.count {
        result.refresh_branch = true;
        state.flags = (state.flags & !WMO_SCENE_ACTIVE_STATE_FLAG_SCHEDULE)
            | WMO_SCENE_ACTIVE_STATE_FLAG_REFRESH;
        state.result = u8::from(predicate_matches(owner, query, state));
        result.predicate_evaluated = true;
        state.timer = 0;
    } else if remaining == 0 {
        let matched = schedule_matches(state);
        result.schedule_matched = matched;
        if state.flags_word & WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_PRIMARY != 0 && matched {
            state.flags |= WMO_SCENE_ACTIVE_STATE_FLAG_SCHEDULE;
            if state.flags_word & WMO_SCENE_ACTIVE_STATE_FLAGS_WORD_SECONDARY != 0 {
                state.flags |= WMO_SCENE_ACTIVE_STATE_FLAG_SECONDARY;
            }
        }
        if state.flags != 0 {
            state.result = u8::from(predicate_matches(owner, query, state));
            result.predicate_evaluated = true;
            if state.timer_span != 0 && matched {
                let drawn = u32::from(pinned_scene_active_payload_sample(sample));
                result.sample_drawn = true;
                let low = state.timer_base.wrapping_mul(100);
                let high = state.timer_span.wrapping_mul(100);
                let difference = i64::from(high) - i64::from(low);
                let product = difference.wrapping_mul(i64::from(drawn));
                let shifted = ((product as u64) >> 16) as u32;
                state.timer = low.wrapping_add(shifted);
                result.timer_reloaded = true;
            }
        }
    }
    state.epoch = owner.count;
    result
}

/// Pointer-vector reserve logic for `0x141c3ca50` (`0x20` threshold).
#[must_use]
pub fn pinned_scene_active_payload_pointer_reserve(
    count: u32,
    capacity: u32,
    growth: u32,
    delta: u32,
) -> (u32, u32) {
    reserve_with_threshold(
        count,
        capacity,
        growth,
        delta,
        WMO_SCENE_ACTIVE_PAYLOAD_POINTER_GROWTH,
    )
}

/// Bounds-vector reserve logic for `0x141b4f200` (`0xa` threshold).
#[must_use]
pub fn pinned_scene_active_payload_bounds_reserve(
    count: u32,
    capacity: u32,
    growth: u32,
    delta: u32,
) -> (u32, u32) {
    reserve_with_threshold(
        count,
        capacity,
        growth,
        delta,
        WMO_SCENE_ACTIVE_PAYLOAD_BOUNDS_GROWTH,
    )
}

fn reserve_with_threshold(
    count: u32,
    capacity: u32,
    growth: u32,
    delta: u32,
    threshold: u32,
) -> (u32, u32) {
    let required = count.saturating_add(delta);
    if required <= capacity {
        return (capacity, growth);
    }
    let mut stored_growth = growth;
    let block = if stored_growth != 0 {
        stored_growth
    } else if required >= threshold {
        stored_growth = threshold;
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

/// Reproduce `0x14194efd0` LOD byte update on a payload.
pub fn pinned_scene_active_payload_lod_apply(payload: &mut WmoSceneActivePayload, index: u8) {
    let requested = index.min(WMO_SCENE_ACTIVE_PAYLOAD_LEVEL_LIMIT);
    payload.level_3cf = requested;
    let combined = requested.max(payload.level_3cc);
    payload.level_3ce = combined;
    let cap = payload.vtable_860;
    let clamped = combined.min(cap);
    payload.level_3ce = clamped;
    payload.level_3cd = clamped;
}

fn clamp_unit(value: f32) -> f32 {
    if value >= 0.0 { value.min(1.0) } else { 0.0 }
}

/// Reproduce `0x141bc3860` distance-scale branch (descriptor flags bit
/// `0x04` set).
fn pinned_scene_active_payload_distance_scale(
    context: &WmoSceneActivePayloadContext,
    payload: &WmoSceneActivePayload,
    dist_minus: f32,
    extra: f32,
    scale: f32,
) -> f32 {
    let reciprocal = 1.0f32 / extra;
    let mut xmm6 = scale * payload.vtable_868_field_10;
    let xmm5 = reciprocal * payload.vtable_868_field_4;
    let mut xmm4 = dist_minus;
    xmm6 *= context.field_1c;
    xmm6 = if xmm6 > 0.01_f32 { xmm6 } else { 0.01_f32 };
    let mut xmm2 = (xmm5 - context.field_40) * context.field_44;
    xmm2 = clamp_unit(xmm2);
    xmm2 *= xmm2;
    let mut xmm0 = 1.0 - xmm2;
    xmm0 *= context.field_3c;
    xmm0 += context.field_38;
    xmm0 *= xmm6;
    xmm4 -= xmm0;
    if xmm4 <= 0.0 {
        return 0.0;
    }
    let mut xmm1;
    if xmm5 > context.field_20 {
        let mut xmm2 = (xmm5 - context.field_20) * context.field_28;
        xmm2 = clamp_unit(xmm2);
        let sq = xmm2 * xmm2;
        xmm1 = 1.0 - sq;
        xmm1 *= 0.85_f32;
        xmm1 += 0.15_f32;
    } else {
        let mut xmm2 = (xmm5 - context.field_20) * context.field_34;
        xmm2 = clamp_unit(xmm2);
        let sq = xmm2 * xmm2;
        xmm1 = sq * context.field_30 + 1.0;
    }
    xmm1 *= context.field_0c;
    xmm1 *= xmm6;
    xmm4 / xmm1
}

/// Reproduce `0x141bc3960` payload scale/LOD update.
pub fn pinned_scene_active_payload_apply_scale(
    payload: &mut WmoSceneActivePayload,
    context: &WmoSceneActivePayloadContext,
    scale: f32,
) -> WmoSceneActivePayloadScaleResult {
    let mut result = WmoSceneActivePayloadScaleResult::default();
    if payload.vtable_860 == 0 {
        return result;
    }
    result.executed = true;
    let dx = payload.vtable_918_position[0] - context.position[0];
    let dy = payload.vtable_918_position[1] - context.position[1];
    let dz = payload.vtable_918_position[2] - context.position[2];
    let dist_sq = (dy * dy + dx * dx) + dz * dz;
    result.distance_sq = dist_sq;
    let distance = if dist_sq > WMO_SCENE_ACTIVE_PAYLOAD_DISTANCE_EPSILON {
        dist_sq.sqrt()
    } else {
        0.0
    };
    result.distance = distance;
    let extra = payload.vtable_918_extra;
    let index = if payload.vtable_868_flags & 0x04 != 0 {
        result.flags_branch_4 = true;
        let dist_minus = distance - extra * payload.vtable_868_field_14;
        let value =
            pinned_scene_active_payload_distance_scale(context, payload, dist_minus, extra, scale);
        value as i32 as u8
    } else {
        let mut xmm3 = payload.vtable_868_field_10 * context.field_1c;
        let mut xmm2 = distance - extra * payload.vtable_868_field_14;
        xmm3 *= scale;
        let xmm1 = xmm3 * context.field_10 * extra;
        xmm2 -= xmm1;
        let mut value = 0i32;
        if xmm2 > 0.0 {
            xmm3 *= context.field_14;
            xmm3 *= extra;
            let reciprocal = 1.0f32 / xmm3;
            let scaled = reciprocal * xmm2;
            value = scaled as i32;
        }
        value as u8
    };
    result.lod_index = index;
    pinned_scene_active_payload_lod_apply(payload, index);
    payload.notify_880_calls = payload.notify_880_calls.wrapping_add(1);
    result.lod_updated = true;
    result
}

/// Reproduce `0x141c5fd60` active payload and bounds append.
pub fn pinned_scene_active_payload_bounds_update(
    payload: u64,
    payload_state: &WmoSceneActivePayload,
    bounds: &WmoSceneListBounds,
    manager: &mut WmoSceneActivePayloadBoundsManager,
) -> WmoSceneActivePayloadBoundsResult {
    let mut result = WmoSceneActivePayloadBoundsResult::default();
    if payload_state.bounds_gate != 0 {
        result.skipped_gate = true;
        return result;
    }
    let (capacity, growth) = pinned_scene_active_payload_pointer_reserve(
        manager.payloads.len() as u32,
        manager.payload_capacity,
        manager.payload_growth,
        1,
    );
    result.payload_reserve_growth = capacity != manager.payload_capacity;
    if result.payload_reserve_growth {
        manager.payload_reserve_growths += 1;
    }
    manager.payload_capacity = capacity;
    manager.payload_growth = growth;
    manager.payloads.push(payload);
    let (capacity, growth) = pinned_scene_active_payload_bounds_reserve(
        manager.bounds.len() as u32,
        manager.bounds_capacity,
        manager.bounds_growth,
        1,
    );
    result.bounds_reserve_growth = capacity != manager.bounds_capacity;
    if result.bounds_reserve_growth {
        manager.bounds_reserve_growths += 1;
    }
    manager.bounds_capacity = capacity;
    manager.bounds_growth = growth;
    manager.bounds.push(*bounds);
    for axis in 0..3 {
        manager.union_min[axis] = bounds.min[axis].min(manager.union_min[axis]);
        manager.union_max[axis] = bounds.max[axis].max(manager.union_max[axis]);
    }
    result.appended = true;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_step_matches_pinned_table_vectors() {
        let mut state = WmoSceneActivePayloadSampleState::default();
        assert_eq!(pinned_scene_active_payload_sample(&mut state), 0x2cbf);
        assert_eq!(state.accumulated, 0x4c8b_2cbf);
        assert_eq!(state.word, 0xb8c8_d4d8);
        let mut state = WmoSceneActivePayloadSampleState {
            accumulated: 0x1234_5678,
            word: 0x9abc_def0,
        };
        assert_eq!(pinned_scene_active_payload_sample(&mut state), 0xa014);
        assert_eq!(state.accumulated, 0x9c26_a014);
        assert_eq!(state.word, 0x96b0_c6d4);
    }

    #[test]
    fn state_update_refreshes_schedule_and_interpolates_timer() {
        let owner = WmoSceneActivePayloadOwner {
            count: 4,
            center: [0.0; 3],
            word_14: 7,
            word_1c: 0x1234,
            words_20: [1, 2, 3, 4],
        };
        let query = WmoSceneActivePayloadQuery {
            current: 25,
            position: [0.0; 3],
        };
        let mut sample = WmoSceneActivePayloadSampleState::default();
        let mut state = WmoSceneActivePayloadState {
            flags: 0x04,
            result: 0,
            word_2: 0x0636,
            timer: 100,
            epoch: 0,
            kind: 1,
            flags_word: 0x0c,
            timer_base: 3,
            timer_span: 9,
            predicate: WmoSceneActivePayloadPredicate::Sphere { radius: 2.0 },
        };
        let first =
            pinned_scene_active_payload_state_update(&owner, &query, &mut sample, &mut state);
        assert!(first.refresh_branch);
        assert!(first.predicate_evaluated);
        assert!(!first.sample_drawn);
        assert_eq!(state.timer, 0);
        assert_eq!(state.result, 1);
        assert_eq!(state.flags, 0x02);
        assert_eq!(state.epoch, 4);
        // Advance through owner count; timer drains to zero, schedule hits
        // 0x636 for kind 1, flags set, predicate true, sample interpolates.
        let second =
            pinned_scene_active_payload_state_update(&owner, &query, &mut sample, &mut state);
        assert!(second.schedule_matched);
        assert!(second.sample_drawn);
        assert!(second.timer_reloaded);
        assert_eq!(state.flags, 0x0e);
        assert_eq!(state.result, 1);
        assert_eq!(state.epoch, 4);
        // low=300, high=900, sample=0x2cbf (11455),
        // ((600*11455)>>16)=104 => 404
        assert_eq!(state.timer, 404);
        assert_eq!(sample.accumulated, 0x4c8b_2cbf);
    }

    #[test]
    fn predicate_kinds_match_pinned_rules() {
        let owner = WmoSceneActivePayloadOwner {
            count: 0,
            center: [1.0, 2.0, 3.0],
            word_14: 50,
            word_1c: 0x0636,
            words_20: [9, 8, 7, 6],
        };
        let query = WmoSceneActivePayloadQuery {
            current: 0,
            position: [2.0, 2.0, 3.0],
        };
        let mut state = WmoSceneActivePayloadState {
            kind: 2,
            predicate: WmoSceneActivePayloadPredicate::Intervals {
                pairs: [[10, 40], [40, 30]],
            },
            ..WmoSceneActivePayloadState::default()
        };
        assert!(predicate_matches(&owner, &query, &state));
        state.predicate = WmoSceneActivePayloadPredicate::Intervals {
            pairs: [[10, 10], [51, 60]],
        };
        assert!(!predicate_matches(&owner, &query, &state));
        state.kind = 3;
        state.predicate = WmoSceneActivePayloadPredicate::WordSet {
            values: [1, 2, 0x0636, 4, 5, 6, 7, 8],
        };
        assert!(predicate_matches(&owner, &query, &state));
        state.kind = 6;
        state.predicate = WmoSceneActivePayloadPredicate::MatchDword { value: 7 };
        assert!(predicate_matches(&owner, &query, &state));
        state.predicate = WmoSceneActivePayloadPredicate::MatchDword { value: 0 };
        assert!(!predicate_matches(&owner, &query, &state));
        state.kind = 1;
        state.predicate = WmoSceneActivePayloadPredicate::Sphere { radius: 1.5 };
        assert!(predicate_matches(&owner, &query, &state));
        state.predicate = WmoSceneActivePayloadPredicate::Sphere { radius: 0.5 };
        assert!(!predicate_matches(&owner, &query, &state));
        state.kind = 7;
        assert!(!predicate_matches(&owner, &query, &state));
    }

    #[test]
    fn scale_helper_updates_lod_bytes_and_notify_count() {
        let mut payload = WmoSceneActivePayload {
            vtable_860: 4,
            vtable_918_position: [3.0, 4.0, 0.0],
            vtable_918_extra: 1.0,
            vtable_868_flags: 0,
            vtable_868_field_4: 1.0,
            vtable_868_field_10: 1.0,
            vtable_868_field_14: 0.0,
            level_3cc: 1,
            ..WmoSceneActivePayload::default()
        };
        let context = WmoSceneActivePayloadContext {
            position: [0.0; 3],
            field_0c: 1.0,
            field_10: 0.0,
            field_14: 1.0,
            field_1c: 1.0,
            ..WmoSceneActivePayloadContext::default()
        };
        let result = pinned_scene_active_payload_apply_scale(&mut payload, &context, 1.0);
        assert!(result.executed);
        assert!(!result.flags_branch_4);
        assert!((result.distance - 5.0).abs() < 1.0e-5);
        assert_eq!(result.lod_index, 5);
        assert_eq!(payload.level_3cf, 5);
        assert_eq!(payload.level_3ce, 4);
        assert_eq!(payload.level_3cd, 4);
        assert_eq!(payload.level_3cc, 1);
        assert_eq!(payload.notify_880_calls, 1);
        payload.vtable_860 = 1;
        payload.level_3cc = 3;
        let result = pinned_scene_active_payload_apply_scale(&mut payload, &context, 1.0);
        assert_eq!(result.lod_index, 5);
        assert_eq!(payload.level_3cf, 5);
        assert_eq!(payload.level_3ce, 1);
        assert_eq!(payload.level_3cd, 1);
        assert_eq!(payload.notify_880_calls, 2);
        payload.vtable_860 = 0;
        let result = pinned_scene_active_payload_apply_scale(&mut payload, &context, 1.0);
        assert!(!result.executed);
        assert_eq!(payload.notify_880_calls, 2);
    }

    #[test]
    fn bounds_helper_appends_vectors_updates_union_and_gate() {
        let mut manager = WmoSceneActivePayloadBoundsManager {
            union_min: [10.0; 3],
            union_max: [-10.0; 3],
            ..WmoSceneActivePayloadBoundsManager::default()
        };
        let payload = WmoSceneActivePayload::default();
        let bounds = WmoSceneListBounds {
            min: [-1.0, 2.0, -3.0],
            max: [4.0, 5.0, 6.0],
        };
        for index in 0..12u64 {
            let result =
                pinned_scene_active_payload_bounds_update(index, &payload, &bounds, &mut manager);
            assert!(result.appended);
        }
        assert_eq!(manager.payloads.len(), 12);
        assert_eq!(manager.bounds.len(), 12);
        assert_eq!(manager.payload_capacity, 16);
        assert_eq!(manager.payload_growth, 0);
        assert_eq!(manager.bounds_capacity, 16);
        assert_eq!(manager.bounds_growth, 0);
        assert_eq!(manager.union_min, [-1.0, 2.0, -3.0]);
        assert_eq!(manager.union_max, [4.0, 5.0, 6.0]);
        let gated = WmoSceneActivePayload {
            bounds_gate: 1,
            ..WmoSceneActivePayload::default()
        };
        let result = pinned_scene_active_payload_bounds_update(99, &gated, &bounds, &mut manager);
        assert!(result.skipped_gate);
        assert_eq!(manager.payloads.len(), 12);
        assert_eq!(manager.bounds.len(), 12);
        // Threshold switch at 0x20 for pointer vector and 0xa for bounds.
        let (capacity, growth) = pinned_scene_active_payload_pointer_reserve(31, 31, 0, 1);
        assert_eq!((capacity, growth), (32, 32));
        let (capacity, growth) = pinned_scene_active_payload_bounds_reserve(9, 9, 0, 1);
        assert_eq!((capacity, growth), (10, 10));
    }
}
