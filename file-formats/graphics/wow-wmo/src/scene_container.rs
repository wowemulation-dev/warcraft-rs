//! Pinned scene-hierarchy container creation and population (`0x141b7f690`).
//!
//! `0x141b7f690` looks up a registry entry keyed by descriptor `+0x10`
//! (`payload_u32[0]`) using the splitmix64 hash in `+0x40`/`+0x44`/`+0x48`.
//! New `0x270`-byte containers are constructed by `0x141b4f350` and
//! initialized from the descriptor by `0x141b7f7c0`. Visibility lookup
//! (`0x141b3c4b0`) resolves or creates a `0x438`-byte visibility object by
//! `(mode, key)` with splitmix hash, refcount, registry-key bit-3 denial,
//! and bit-430 flag. Candidate population (`0x141b507b0`) updates container
//! flag bit `0x200`, bounds from visibility bounds transformed through the
//! container matrix, allocates `count1*8 + count2*36` bytes, creates each
//! `0x180` candidate descriptor, initializes 36-byte candidate entries,
//! resolves the visibility value (`0x141b52d30`), updates associated scene
//! objects, and sets drawable flag `0x40`.
//!
//! The container transform helpers `0x143a3ce60`, `0x143a3cdd0`,
//! `0x143a3cd40`, `0x143a3d530`, and `0x143a3bcf0` build the forward 4x4
//! matrix at `+0xe8` and its inverse 4x4 matrix at `+0x128`.

use crate::scene_bucket::WmoSceneBucketContainerDescriptor;
use crate::scene_list::WmoSceneListBounds;
use crate::volumes::pinned_sin_cos_f32;
use std::collections::BTreeMap;

/// Container allocation size (`0x270`).
pub const WMO_SCENE_CONTAINER_SIZE: usize = 0x270;
/// Initial flag dword at container `+0xac` from constructor `0x141b4f350`.
pub const WMO_SCENE_CONTAINER_INITIAL_FLAG_DWORD: u32 = 0x1000;
/// Initial object flags at container `+0x08` (constructor sets `0x11`).
pub const WMO_SCENE_CONTAINER_OBJECT_FLAGS: u32 = 0x11;
/// Drawable bit set after candidate population (`0x141b507b0`).
pub const WMO_SCENE_CONTAINER_FLAG_DRAWABLE: u32 = 0x40;
/// Scene flag word bit set for box-mode slot flags `0x04`.
pub const WMO_SCENE_CONTAINER_FLAG_MODE_TWO: u32 = 0x400;
/// Scene flag word bit set for descriptor flags word bit `0x100`.
pub const WMO_SCENE_CONTAINER_FLAG_EXTRA_800000: u32 = 0x0080_0000;
/// Flag dword `+0xac` bit set when visibility `+0x42c` is non-zero.
pub const WMO_SCENE_CONTAINER_FLAG_AC_SELECTED: u32 = 0x200;
/// Descriptor flags word bit selecting scale word interpretation.
pub const WMO_SCENE_CONTAINER_DESC_FLAG_SCALE: u16 = 0x0004;
/// Descriptor flags word bit setting container flag `+0xac` bit `0x10`.
pub const WMO_SCENE_CONTAINER_DESC_FLAG_0X10: u16 = 0x0010;
/// Descriptor flags word bit setting container flag `+0xac` bit `0x20`.
pub const WMO_SCENE_CONTAINER_DESC_FLAG_0X20: u16 = 0x0020;
/// Descriptor flags word bit setting container scene flag `0x800000`.
pub const WMO_SCENE_CONTAINER_DESC_FLAG_EXTRA: u16 = 0x0100;
/// Default container scale when descriptor scale bit is clear (`1.0`).
pub const WMO_SCENE_CONTAINER_DESC_FLAG_SCALE_DEFAULT: f32 = 1.0;
/// Scale word multiplier (`0x3a800000`, `1.0 / 1024.0`).
pub const WMO_SCENE_CONTAINER_SCALE_STEP: f32 = 0.000_976_562_5;
/// Descriptor degree-to-radian constant (`0x3c8efa35`).
pub const WMO_SCENE_CONTAINER_DEG_TO_RAD: f32 = 0.017_453_292;
/// Rotation offset constant (`0x40490fdb`).
pub const WMO_SCENE_CONTAINER_PI: f32 = std::f32::consts::PI;
/// Unit-scale epsilon (`0x35800000`).
pub const WMO_SCENE_CONTAINER_SCALE_EPSILON: f32 = f32::from_bits(0x3580_0000);
/// Visibility object allocation size (`0x438`).
pub const WMO_SCENE_VISIBILITY_SIZE: usize = 0x438;
/// Candidate descriptor object size (`0x180`).
pub const WMO_SCENE_CANDIDATE_SIZE: usize = 0x180;
/// Candidate descriptor pointer stride in container array.
pub const WMO_SCENE_CANDIDATE_PTR_STRIDE: usize = 8;
/// Candidate entry size (`0x24`, 36 bytes).
pub const WMO_SCENE_CANDIDATE_ENTRY_SIZE: usize = 0x24;
/// Candidate filter flag threshold selecting scene flags bit 0.
pub const WMO_SCENE_VISIBILITY_CANDIDATE_FILTER_MASK: u32 = 0x48;
/// Candidate filter flag setting candidate `+0x8c` bit 0 (`1 << 26`).
pub const WMO_SCENE_VISIBILITY_CANDIDATE_DEEP_FLAG: u32 = 1 << 26;

/// One visibility value table entry (`0x30` bytes per entry).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneVisibilityValue {
    /// Entry flags at `+0x20`; bit 0 selects vector vs scalar repetition.
    pub flags: u32,
    /// Three floats from `+0x14`, `+0x18`, `+0x1c`.
    pub vector: [f32; 3],
    /// Bit index from `+0x24`.
    pub bit_index: u16,
}

/// One associated scene object updated by candidate population.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneVisibilityAssociatedObject {
    /// Clean-room object identifier.
    pub id: usize,
    /// Flags at object `+0x13f4` (bits 1 and 2 set during update).
    pub flags_13f4: u32,
    /// State dword at object `+0x11d4` (set to 1).
    pub state_11d4: u32,
    /// Attached container registry index.
    pub attached_container: Option<usize>,
    /// Matrix copied from container forward matrix (`+0x10c8`).
    pub matrix: Option<[f32; 16]>,
}

/// Visibility lookup object fields consumed for container binding/population.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneContainerVisibility {
    /// Visibility object flags at `+0x10` (bit `0x40` enables bounds/filter).
    pub flags: u32,
    /// Clean-room candidate indices bound to this visibility key.
    pub candidates: Vec<usize>,
    /// Candidate descriptor count at `+0x3d8`.
    pub candidate_count: u32,
    /// 36-byte candidate entry count at `+0x3e0`.
    pub candidate_entry_count: u32,
    /// Associated object count at `+0x414`.
    pub associated_object_count: u32,
    /// Visibility value entry count at `+0x418`.
    pub value_count: u32,
    /// Visibility value index selector at `+0x41c`.
    pub value_index: u32,
    /// Selection flag at `+0x42c` driving container flag `+0xac` bit `0x200`.
    pub selection_flag: u32,
    /// Visibility bounds at `+0x9c..+0xb7` used when flags bit `0x40` set.
    pub bounds: Option<WmoSceneListBounds>,
    /// Candidate filter dwords from `+0x210` entries (stride `0x20`).
    pub candidate_filter_flags: Vec<u32>,
    /// Visibility value entries at `+0x2f0` (stride `0x30`).
    pub visibility_values: Vec<WmoSceneVisibilityValue>,
    /// Fallback value entry at `+0x2f8` selected when `value_index != 0`.
    pub fallback_value: WmoSceneVisibilityValue,
    /// Direct scalar value bits from `+0x1e8` pointer `+0x1c` when
    /// `value_index == 0`; `None` means zero scalar.
    pub fallback_direct_bits: Option<u32>,
    /// Associated scene object records for `+0x414` updates.
    pub associated_objects: Vec<WmoSceneVisibilityAssociatedObject>,
}

/// Materialized visibility object in the lookup registry.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneVisibilityObject {
    pub lookup_key: u32,
    pub mode: u8,
    pub hash: u32,
    pub ref_count: u32,
    /// Object flags at `+0x08` (`0x1001` after creation).
    pub object_flags: u32,
    /// Bit at `+0x430` derived from registry key bit 2.
    pub bit_430: u8,
    pub data: WmoSceneContainerVisibility,
}

/// Visibility registry keyed by `(mode, lookup_key)`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneVisibilityRegistry {
    pub objects: Vec<WmoSceneVisibilityObject>,
    pub index: BTreeMap<(u8, u32), usize>,
}

/// Creation lookup inputs keyed by descriptor/visibility keys.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneContainerCreationContext {
    /// Visibility object seeds keyed by descriptor `key` (`+0x0c`).
    pub visibility: BTreeMap<u32, WmoSceneContainerVisibility>,
    /// Optional registry bitsets keyed by registry key; ORed into the
    /// second bitset at container `+0x1f0` (`manager+0x2f8` map).
    pub registry_bitsets: BTreeMap<u32, [u64; 4]>,
    /// Fallback lookup key used when descriptor key is zero.
    pub fallback_key: u32,
}

/// One `0x180` candidate descriptor skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneContainerCandidate {
    /// Candidate index stored at `+0x48`.
    pub index: usize,
    /// Container registry index stored at `+0x18`.
    pub container: usize,
    /// Object flags at `+0x08` (`0x21`).
    pub object_flags: u32,
    /// Scene flags at `+0x10`: `1` when filter flags bit `0x48` matched,
    /// otherwise `2`.
    pub scene_flags: u32,
    /// Flag dword at `+0x8c`: bit 0 set when filter flag bit 26 matched.
    pub flag_8c: u32,
    /// Two initialized `0x40`-byte bound blocks at `+0xb8`/`+0xf8`.
    pub bounds_blocks: [[f32; 16]; 2],
}

/// One 36-byte candidate entry at container `+0x190`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneContainerCandidateEntry {
    /// Entry identifier at `+0x00` (initialized to `-1`).
    pub id: i32,
    /// Entry flags at `+0x04` (`1` when container `+0x08` bit `0x200` clear).
    pub flags: u32,
    /// Zeroed dwords `+0x08..+0x14`.
    pub padding: [u32; 3],
    /// Minimum pair at `+0x14`/`+0x18` (initialized to `FLT_MAX`).
    pub bounds_min: [f32; 2],
    /// Maximum pair at `+0x1c`/`+0x20` (initialized to `-FLT_MAX`).
    pub bounds_max: [f32; 2],
}

/// Result of candidate population and visibility update for one container.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneContainerCandidatePopulateResult {
    pub container: usize,
    pub candidate_count: usize,
    pub candidate_entry_count: usize,
    pub total_bytes_allocated: usize,
    pub flag_ac_bit_200: bool,
    pub visibility_value: [f32; 3],
    pub associated_objects_updated: usize,
}

/// One created scene-hierarchy container.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneContainer {
    /// Registry key from descriptor `+0x10` (`payload_u32[0]`).
    pub registry_key: u32,
    /// Splitmix64 low dword hash stored at `+0x40`.
    pub hash: u32,
    /// Container reference count at `+0x0c`.
    pub ref_count: u32,
    /// Object flags at `+0x08` (constructor `0x11`).
    pub object_flags: u32,
    /// Bounds at `+0xb0..+0xc7` (descriptor copy, then candidate pop update).
    pub bounds: WmoSceneListBounds,
    /// Scene flags dword at `+0x10`.
    pub scene_flag_word: u32,
    /// Container flag dword at `+0xac`.
    pub flag_dword_at_ac: u32,
    /// Low byte of `flag_dword_at_ac` consumed by merge flag `+0x08`.
    pub flag_byte: u8,
    /// Payload flag copied from descriptor `+0x4a` to `+0xc8`.
    pub payload_flag: u8,
    /// Tail word copied from descriptor `+0x46` to `+0x168`.
    pub tail_word: u16,
    /// Scale float at `+0x16c`.
    pub scale: f32,
    /// Local position at `+0xdc..+0xe4`.
    pub local_position: [f32; 3],
    /// Rotation inputs in radians (`payload[5] * deg + pi`,
    /// `payload[4] * deg`, `payload[6] * deg`).
    pub rotation_radians: [f32; 3],
    /// Forward 4x4 row-major matrix at `+0xe8`.
    pub forward_matrix: [f32; 16],
    /// Inverse 4x4 row-major matrix at `+0x128`.
    pub inverse_matrix: [f32; 16],
    /// Descriptor bitset copy at `+0x1d0`.
    pub bitset_primary: [u64; 4],
    /// Descriptor bitset copy plus registry bitset ORs at `+0x1f0`.
    pub bitset_secondary: [u64; 4],
    /// Visibility object lookup key from descriptor `+0x0c`.
    pub visibility_key: u32,
    /// Visibility object registry index after lookup.
    pub visibility_index: Option<usize>,
    /// Visibility object flags from the lookup entry.
    pub visibility_flags: u32,
    /// Clean-room candidate indices bound from visibility data.
    pub candidates: Vec<usize>,
    /// Resolved visibility value vector at `+0x264..+0x26f`.
    pub visibility_value: [f32; 3],
    /// Created `0x180` candidate descriptor skeletons.
    pub candidate_descriptors: Vec<WmoSceneContainerCandidate>,
    /// Initialized 36-byte candidate entries.
    pub candidate_entries: Vec<WmoSceneContainerCandidateEntry>,
}

/// Mutable registry state keyed by container registry key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneContainerRegistry {
    pub containers: Vec<WmoSceneContainer>,
    pub index_by_key: BTreeMap<u32, usize>,
    pub visibility: WmoSceneVisibilityRegistry,
}

/// Outcome of one `0x141b7f690` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneContainerCreateResult {
    pub container: usize,
    pub reused: bool,
    pub scene_flag_word: u32,
    pub candidates: Vec<usize>,
    pub visibility: Option<usize>,
}

/// Splitmix64 low dword hash with an explicit low mode dword.
fn splitmix64_low(composite: u64) -> u32 {
    let mut hash = composite ^ (composite >> 33);
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    (hash ^ (hash >> 33)) as u32
}

/// Splitmix64 low dword hash used by the container registry lookup.
#[must_use]
pub fn pinned_scene_container_hash(key: u32) -> u32 {
    splitmix64_low(u64::from(key) << 32)
}

/// Splitmix64 low dword hash used by the visibility registry lookup.
#[must_use]
pub fn pinned_scene_visibility_hash(key: u32, mode: u8) -> u32 {
    splitmix64_low((u64::from(key) << 32) | u64::from(mode))
}

fn signed_bits(bits: u32) -> f32 {
    f32::from_bits(bits ^ 0x8000_0000)
}

fn flip_sign(value: f32) -> f32 {
    f32::from_bits(value.to_bits() ^ 0x8000_0000)
}

fn rotate_ce60(matrix: &mut [f32; 16], angle: f32) {
    let (sin, cos) = pinned_sin_cos_f32(angle);
    let neg_sin = -sin;
    for column in 0..4 {
        let row0 = matrix[column];
        let row1 = matrix[4 + column];
        matrix[column] = (sin * row1) + (cos * row0);
        matrix[4 + column] = (neg_sin * row0) + (cos * row1);
    }
}

fn rotate_cdd0(matrix: &mut [f32; 16], angle: f32) {
    let (sin, cos) = pinned_sin_cos_f32(angle);
    let neg_sin = -sin;
    for column in 0..4 {
        let row0 = matrix[column];
        let row2 = matrix[8 + column];
        matrix[column] = (neg_sin * row2) + (cos * row0);
        matrix[8 + column] = (sin * row0) + (cos * row2);
    }
}

fn rotate_cd40(matrix: &mut [f32; 16], angle: f32) {
    let (sin, cos) = pinned_sin_cos_f32(angle);
    let neg_sin = -sin;
    for column in 0..4 {
        let row1 = matrix[4 + column];
        let row2 = matrix[8 + column];
        matrix[4 + column] = (sin * row2) + (cos * row1);
        matrix[8 + column] = (neg_sin * row1) + (cos * row2);
    }
}

/// Build the forward and inverse 4x4 row-major matrices from pinned
/// rotation/scale helpers.
#[must_use]
pub fn pinned_scene_container_transform(
    rotation_radians: [f32; 3],
    scale: f32,
) -> ([f32; 16], [f32; 16]) {
    let mut matrix = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    rotate_ce60(&mut matrix, rotation_radians[0]);
    rotate_cdd0(&mut matrix, rotation_radians[1]);
    rotate_cd40(&mut matrix, rotation_radians[2]);
    for index in [0, 1, 2, 4, 5, 6, 8, 9, 10] {
        matrix[index] *= scale;
    }
    let f = [
        matrix[0], matrix[1], matrix[2], matrix[4], matrix[5], matrix[6], matrix[8], matrix[9],
        matrix[10],
    ];
    let scale_delta = (scale - 1.0).abs();
    let (scale_factor, scaled_f) = if scale_delta >= WMO_SCENE_CONTAINER_SCALE_EPSILON {
        let inv_s2 = 1.0_f32 / (scale * scale);
        let scaled = [
            f[0] * inv_s2,
            f[1] * inv_s2,
            f[2] * inv_s2,
            f[3] * inv_s2,
            f[4] * inv_s2,
            f[5] * inv_s2,
            f[6] * inv_s2,
            f[7] * inv_s2,
            f[8] * inv_s2,
        ];
        (inv_s2, scaled)
    } else {
        (1.0_f32, f)
    };
    let _ = scale_factor;
    let t0 = matrix[12];
    let t1 = matrix[13];
    let t2 = matrix[14];
    let nt0 = flip_sign(t0);
    let nt1 = flip_sign(t1);
    let nt2 = flip_sign(t2);
    let mut inverse = [0.0_f32; 16];
    inverse[0] = scaled_f[0];
    inverse[1] = scaled_f[3];
    inverse[2] = scaled_f[6];
    inverse[4] = scaled_f[1];
    inverse[5] = scaled_f[4];
    inverse[6] = scaled_f[7];
    inverse[8] = scaled_f[2];
    inverse[9] = scaled_f[5];
    inverse[10] = scaled_f[8];
    inverse[12] = ((scaled_f[1] * nt1) + (scaled_f[0] * nt0)) + (scaled_f[2] * nt2);
    inverse[13] = ((scaled_f[4] * nt1) + (scaled_f[3] * nt0)) + (scaled_f[5] * nt2);
    inverse[14] = ((scaled_f[7] * nt1) + (scaled_f[6] * nt0)) + (scaled_f[8] * nt2);
    inverse[15] = 1.0;
    (matrix, inverse)
}

/// Transform a local bounds box by a row-vector 4x4 matrix using the pinned
/// `0x143a41890`/`0x143a416a0` AABB update rules.
#[must_use]
pub fn pinned_scene_transform_bounds(
    input: WmoSceneListBounds,
    matrix: &[f32; 16],
) -> WmoSceneListBounds {
    let translation = [matrix[12], matrix[13], matrix[14]];
    let mut output_min = translation;
    let mut output_max = translation;
    for axis in 0..3 {
        let mut lo = translation[axis];
        let mut hi = translation[axis];
        for row in 0..3 {
            let coefficient = matrix[row * 4 + axis];
            let a = coefficient * input.min[row];
            let b = coefficient * input.max[row];
            if a < b {
                lo += a;
                hi += b;
            } else {
                lo += b;
                hi += a;
            }
        }
        output_min[axis] = lo;
        output_max[axis] = hi;
    }
    WmoSceneListBounds {
        min: output_min,
        max: output_max,
    }
}

/// Look up or create a visibility object using pinned `0x141b3c4b0` rules.
///
/// Existing objects increment refcount `+0x0c` and return their index.
/// Missing objects return `None` when registry key bit 3 is set; otherwise a
/// new object is created with flags `0x1001`, hash, key/mode fields, and
/// bit-430 derived from registry key bit 2.
pub fn pinned_scene_visibility_lookup(
    descriptor_key: u32,
    registry_key: u32,
    context: &WmoSceneContainerCreationContext,
    registry: &mut WmoSceneVisibilityRegistry,
) -> Option<usize> {
    let (mode, lookup_key) = if descriptor_key != 0 {
        (0_u8, descriptor_key)
    } else {
        (1_u8, context.fallback_key)
    };
    let map_key = (mode, lookup_key);
    if let Some(&index) = registry.index.get(&map_key) {
        registry.objects[index].ref_count = registry.objects[index].ref_count.wrapping_add(1);
        return Some(index);
    }
    if registry_key & 0x08 != 0 {
        return None;
    }
    let seed = context
        .visibility
        .get(&descriptor_key)
        .cloned()
        .unwrap_or_default();
    let hash = pinned_scene_visibility_hash(lookup_key, mode);
    let object = WmoSceneVisibilityObject {
        lookup_key,
        mode,
        hash,
        ref_count: 1,
        object_flags: 0x1001,
        bit_430: u8::from((registry_key >> 2) & 1 != 0),
        data: seed,
    };
    let index = registry.objects.len();
    registry.objects.push(object);
    registry.index.insert(map_key, index);
    Some(index)
}

/// Resolve the container visibility value using pinned `0x141b52d30` rules.
#[must_use]
pub fn pinned_scene_visibility_resolve(
    container: &WmoSceneContainer,
    visibility: &WmoSceneContainerVisibility,
) -> [f32; 3] {
    if visibility.value_count > 0 {
        let first = visibility
            .visibility_values
            .first()
            .cloned()
            .unwrap_or_default();
        for entry in visibility
            .visibility_values
            .iter()
            .take(usize::try_from(visibility.value_count).unwrap_or(usize::MAX))
        {
            if entry.bit_index != 0 {
                let word = usize::from(entry.bit_index >> 6);
                if word < 4
                    && (container.bitset_secondary[word] >> (entry.bit_index & 0x3f)) & 1 != 0
                {
                    return if entry.flags & 1 != 0 {
                        entry.vector
                    } else {
                        [entry.vector[0]; 3]
                    };
                }
            }
        }
        return if first.flags & 1 != 0 {
            first.vector
        } else {
            [first.vector[0]; 3]
        };
    }
    if visibility.value_index == 0 {
        let value = visibility.fallback_direct_bits.map_or(0.0, f32::from_bits);
        return [value; 3];
    }
    let entry = &visibility.fallback_value;
    if entry.flags & 1 != 0 {
        entry.vector
    } else {
        [entry.vector[0]; 3]
    }
}

/// Populate container candidates, bounds, flags, visibility value, and
/// associated objects using pinned `0x141b507b0`/`0x141b511c0` rules.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_container_populate_candidates(
    container_index: usize,
    container: &mut WmoSceneContainer,
    visibility: &mut WmoSceneVisibilityObject,
) -> WmoSceneContainerCandidatePopulateResult {
    if visibility.data.selection_flag != 0 {
        container.flag_dword_at_ac |= WMO_SCENE_CONTAINER_FLAG_AC_SELECTED;
    } else {
        container.flag_dword_at_ac &= !WMO_SCENE_CONTAINER_FLAG_AC_SELECTED;
    }
    container.flag_byte = (container.flag_dword_at_ac & 0xff) as u8;
    let input_bounds = if visibility.data.flags & 0x40 != 0 {
        visibility.data.bounds.unwrap_or(WmoSceneListBounds {
            min: [0.0; 3],
            max: [0.0; 3],
        })
    } else {
        WmoSceneListBounds {
            min: [0.0; 3],
            max: [0.0; 3],
        }
    };
    container.bounds = pinned_scene_transform_bounds(input_bounds, &container.forward_matrix);
    let candidate_count = usize::try_from(visibility.data.candidate_count).unwrap_or(usize::MAX);
    let entry_count = usize::try_from(visibility.data.candidate_entry_count).unwrap_or(usize::MAX);
    let bounds_block = [
        f32::MAX,
        f32::MAX,
        f32::MAX,
        -f32::MAX,
        -f32::MAX,
        -f32::MAX,
        f32::MAX,
        f32::MAX,
        f32::MAX,
        -f32::MAX,
        -f32::MAX,
        -f32::MAX,
        0.0,
        0.0,
        0.0,
        0.0,
    ];
    container.candidate_descriptors.clear();
    container.candidate_descriptors.reserve(candidate_count);
    for index in 0..candidate_count {
        let filter_flags = if visibility.data.flags & 0x40 != 0 {
            visibility
                .data
                .candidate_filter_flags
                .get(index)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        let scene_flags = if visibility.data.flags & 0x40 == 0 {
            2
        } else if filter_flags & WMO_SCENE_VISIBILITY_CANDIDATE_FILTER_MASK != 0 {
            1
        } else {
            2
        };
        let flag_8c = u32::from(
            visibility.data.flags & 0x40 != 0
                && filter_flags & WMO_SCENE_VISIBILITY_CANDIDATE_DEEP_FLAG != 0,
        );
        container
            .candidate_descriptors
            .push(WmoSceneContainerCandidate {
                index,
                container: container_index,
                object_flags: 0x21,
                scene_flags,
                flag_8c,
                bounds_blocks: [bounds_block, bounds_block],
            });
    }
    let entry_flags = if container.object_flags & 0x200 == 0 {
        1
    } else {
        0
    };
    let entry_template = WmoSceneContainerCandidateEntry {
        id: -1,
        flags: entry_flags,
        padding: [0; 3],
        bounds_min: [f32::MAX; 2],
        bounds_max: [-f32::MAX; 2],
    };
    container.candidate_entries.clear();
    container.candidate_entries.reserve(entry_count);
    for _ in 0..entry_count {
        container.candidate_entries.push(entry_template.clone());
    }
    let associated_count =
        usize::try_from(visibility.data.associated_object_count).unwrap_or(usize::MAX);
    let mut associated_updated = 0usize;
    for object in visibility
        .data
        .associated_objects
        .iter_mut()
        .take(associated_count)
    {
        object.flags_13f4 |= 2;
        object.state_11d4 = 1;
        object.matrix = Some(container.forward_matrix);
        object.flags_13f4 |= 1;
        object.attached_container = Some(container_index);
        associated_updated += 1;
    }
    let visibility_value = pinned_scene_visibility_resolve(container, &visibility.data);
    container.visibility_value = visibility_value;
    container.candidates = visibility.data.candidates.clone();
    container.scene_flag_word |= WMO_SCENE_CONTAINER_FLAG_DRAWABLE;
    WmoSceneContainerCandidatePopulateResult {
        container: container_index,
        candidate_count,
        candidate_entry_count: entry_count,
        total_bytes_allocated: candidate_count * WMO_SCENE_CANDIDATE_PTR_STRIDE
            + entry_count * WMO_SCENE_CANDIDATE_ENTRY_SIZE,
        flag_ac_bit_200: visibility.data.selection_flag != 0,
        visibility_value,
        associated_objects_updated: associated_updated,
    }
}

/// Create or reuse a scene-hierarchy container from a bucket slot descriptor
/// using pinned `0x141b7f690`/`0x141b7f7c0` rules.
#[allow(clippy::too_many_lines)]
pub fn pinned_scene_container_create(
    descriptor: &WmoSceneBucketContainerDescriptor,
    context: &WmoSceneContainerCreationContext,
    registry: &mut WmoSceneContainerRegistry,
) -> WmoSceneContainerCreateResult {
    let registry_key = descriptor.payload_u32[0];
    if let Some(&index) = registry.index_by_key.get(&registry_key) {
        let container = &mut registry.containers[index];
        if descriptor.slot_flags & 0x04 != 0 {
            container.scene_flag_word |= WMO_SCENE_CONTAINER_FLAG_MODE_TWO;
        }
        return WmoSceneContainerCreateResult {
            container: index,
            reused: true,
            scene_flag_word: container.scene_flag_word,
            candidates: Vec::new(),
            visibility: container.visibility_index,
        };
    }
    let visibility_index = pinned_scene_visibility_lookup(
        descriptor.key,
        registry_key,
        context,
        &mut registry.visibility,
    );
    let visibility_flags =
        visibility_index.map_or(0, |index| registry.visibility.objects[index].data.flags);
    let mut scene_flag_word = 0;
    if descriptor.flags_word & WMO_SCENE_CONTAINER_DESC_FLAG_EXTRA != 0 {
        scene_flag_word |= WMO_SCENE_CONTAINER_FLAG_EXTRA_800000;
    }
    if descriptor.slot_flags & 0x04 != 0 {
        scene_flag_word |= WMO_SCENE_CONTAINER_FLAG_MODE_TWO;
    }
    let mut flag_dword_at_ac = WMO_SCENE_CONTAINER_INITIAL_FLAG_DWORD;
    if descriptor.flags_word & WMO_SCENE_CONTAINER_DESC_FLAG_0X10 != 0 {
        flag_dword_at_ac |= 0x10;
    }
    if descriptor.flags_word & WMO_SCENE_CONTAINER_DESC_FLAG_0X20 != 0 {
        flag_dword_at_ac |= 0x20;
    }
    let flag_byte = (flag_dword_at_ac & 0xff) as u8;
    let scale = if descriptor.flags_word & WMO_SCENE_CONTAINER_DESC_FLAG_SCALE != 0 {
        f32::from(descriptor.tail_word_26) * WMO_SCENE_CONTAINER_SCALE_STEP
    } else {
        WMO_SCENE_CONTAINER_DESC_FLAG_SCALE_DEFAULT
    };
    let context_qword = descriptor.context_qword;
    let local_position = [
        signed_bits(descriptor.payload_u32[3])
            + f32::from_bits((context_qword & 0xffff_ffff) as u32),
        signed_bits(descriptor.payload_u32[1]) + f32::from_bits((context_qword >> 32) as u32),
        f32::from_bits(descriptor.payload_u32[2]) + f32::from_bits(descriptor.context_dword),
    ];
    let rotation_radians = [
        f32::from_bits(descriptor.payload_u32[5]) * WMO_SCENE_CONTAINER_DEG_TO_RAD
            + WMO_SCENE_CONTAINER_PI,
        f32::from_bits(descriptor.payload_u32[4]) * WMO_SCENE_CONTAINER_DEG_TO_RAD,
        f32::from_bits(descriptor.payload_u32[6]) * WMO_SCENE_CONTAINER_DEG_TO_RAD,
    ];
    let (forward_matrix, inverse_matrix) =
        pinned_scene_container_transform(rotation_radians, scale);
    let mut bitset_secondary = descriptor.bitset;
    if let Some(extra) = context.registry_bitsets.get(&registry_key) {
        for index in 0..4 {
            bitset_secondary[index] |= extra[index];
        }
    }
    let hash = pinned_scene_container_hash(registry_key);
    let index = registry.containers.len();
    let container = WmoSceneContainer {
        registry_key,
        hash,
        ref_count: 0,
        object_flags: WMO_SCENE_CONTAINER_OBJECT_FLAGS,
        bounds: descriptor.bounds,
        scene_flag_word,
        flag_dword_at_ac,
        flag_byte,
        payload_flag: descriptor.payload_flag,
        tail_word: descriptor.tail_word_24,
        scale,
        local_position,
        rotation_radians,
        forward_matrix,
        inverse_matrix,
        bitset_primary: descriptor.bitset,
        bitset_secondary,
        visibility_key: descriptor.key,
        visibility_index,
        visibility_flags,
        candidates: Vec::new(),
        visibility_value: [0.0; 3],
        candidate_descriptors: Vec::new(),
        candidate_entries: Vec::new(),
    };
    registry.containers.push(container);
    registry.index_by_key.insert(registry_key, index);
    WmoSceneContainerCreateResult {
        container: index,
        reused: false,
        scene_flag_word,
        candidates: Vec::new(),
        visibility: visibility_index,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(key: u32, registry_key: u32) -> WmoSceneBucketContainerDescriptor {
        WmoSceneBucketContainerDescriptor {
            node_word: 0x1234,
            key,
            candidate: Some(3),
            payload_u32: [
                registry_key,
                2.0_f32.to_bits(),
                3.0_f32.to_bits(),
                4.0_f32.to_bits(),
                30.0_f32.to_bits(),
                60.0_f32.to_bits(),
                90.0_f32.to_bits(),
            ],
            bounds: WmoSceneListBounds {
                min: [-1.0, -2.0, -3.0],
                max: [4.0, 5.0, 6.0],
            },
            flags_word: 0x0134,
            tail_word_24: 0x1234,
            tail_word_26: 0x0800,
            payload_flag: 0x44,
            slot_flags: 0,
            bitset: [1, 2, 4, 8],
            context_qword: (10.0_f32.to_bits() as u64) << 32 | u64::from(5.0_f32.to_bits()),
            context_dword: 15.0_f32.to_bits(),
        }
    }

    #[test]
    fn hashes_registry_and_visibility_keys() {
        assert_eq!(pinned_scene_container_hash(0), 0);
        assert_eq!(pinned_scene_container_hash(1), 0x0a5f_1419);
        assert_eq!(pinned_scene_container_hash(0x1234), 0xd577_b407);
        assert_eq!(pinned_scene_container_hash(0x1122_3344), 0x462d_f753);
        assert_eq!(pinned_scene_container_hash(0xffff_ffff), 0x0c52_8300);
        assert_ne!(
            pinned_scene_visibility_hash(0x1234, 0),
            pinned_scene_visibility_hash(0x1234, 1)
        );
    }

    #[test]
    fn creates_containers_with_transform_and_visibility_lookup() {
        let mut context = WmoSceneContainerCreationContext::default();
        let mut visibility = WmoSceneContainerVisibility {
            flags: 0x40,
            candidates: vec![3, 4],
            candidate_count: 2,
            candidate_entry_count: 2,
            associated_object_count: 1,
            value_count: 1,
            selection_flag: 1,
            bounds: Some(WmoSceneListBounds {
                min: [-1.0; 3],
                max: [1.0; 3],
            }),
            candidate_filter_flags: vec![0x48, 1 << 26],
            visibility_values: vec![WmoSceneVisibilityValue {
                flags: 1,
                vector: [1.5, 2.5, 3.5],
                bit_index: 1,
            }],
            associated_objects: vec![WmoSceneVisibilityAssociatedObject {
                id: 7,
                flags_13f4: 0,
                state_11d4: 0,
                attached_container: None,
                matrix: None,
            }],
            ..WmoSceneContainerVisibility::default()
        };
        visibility.fallback_value = visibility.visibility_values[0].clone();
        context.visibility.insert(100, visibility);
        context
            .registry_bitsets
            .insert(0x1122_3344, [0x10, 0x20, 0, 0]);
        let mut registry = WmoSceneContainerRegistry::default();
        let first =
            pinned_scene_container_create(&descriptor(100, 0x1122_3344), &context, &mut registry);
        assert_eq!(first.container, 0);
        assert!(!first.reused);
        assert_eq!(first.visibility, Some(0));
        assert_eq!(first.scene_flag_word, 0x0080_0000);
        assert_eq!(registry.visibility.objects[0].ref_count, 1);
        assert_eq!(registry.visibility.objects[0].bit_430, 1);
        let (bounds, scene_flags, flag_ac, flag_byte, visibility_value, descriptors, entries) = {
            let container = &registry.containers[0];
            (
                container.bounds,
                container.scene_flag_word,
                container.flag_dword_at_ac,
                container.flag_byte,
                container.visibility_value,
                container.candidate_descriptors.len(),
                container.candidate_entries.len(),
            )
        };
        assert_eq!(bounds, descriptor(100, 0x1122_3344).bounds);
        assert_eq!(scene_flags, 0x0080_0000);
        assert_eq!(flag_ac, 0x1030);
        assert_eq!(flag_byte, 0x30);
        assert_eq!(visibility_value, [0.0; 3]);
        assert_eq!(descriptors, 0);
        assert_eq!(entries, 0);
        // Second container with a different registry key but same visibility
        // key reuses the visibility object and increments refcount.
        let second =
            pinned_scene_container_create(&descriptor(100, 0x5566_7788), &context, &mut registry);
        assert_eq!(second.visibility, Some(0));
        assert_eq!(registry.visibility.objects[0].ref_count, 2);
        assert_eq!(registry.containers.len(), 2);
        // Missing visibility with registry key bit 3 set returns None.
        let mut denied = descriptor(200, 0x0000_0008);
        denied.flags_word = 0;
        let third = pinned_scene_container_create(&denied, &context, &mut registry);
        assert_eq!(third.visibility, None);
        // Populate candidates on first container updates bounds, flags,
        // candidate descriptors/entries, visibility value, and associated
        // object.
        let (result, bounds, scene_flags, flags_ac, value) = {
            let registry_ref = &mut registry;
            let (containers_slice, visibility_slice) = (
                &mut registry_ref.containers,
                &mut registry_ref.visibility.objects,
            );
            let result = pinned_scene_container_populate_candidates(
                0,
                &mut containers_slice[0],
                &mut visibility_slice[0],
            );
            let container = &containers_slice[0];
            (
                result,
                container.bounds,
                container.scene_flag_word,
                container.flag_dword_at_ac,
                container.visibility_value,
            )
        };
        assert_eq!(result.candidate_count, 2);
        assert_eq!(result.candidate_entry_count, 2);
        assert_eq!(result.total_bytes_allocated, 2 * 8 + 2 * 0x24);
        assert!(result.flag_ac_bit_200);
        assert_eq!(result.associated_objects_updated, 1);
        assert_eq!(result.visibility_value, value);
        assert_eq!(scene_flags, 0x0080_0040);
        assert_eq!(flags_ac, 0x1230);
        assert_eq!(registry.containers[0].candidates, vec![3, 4]);
        assert_eq!(
            registry.containers[0].candidate_descriptors[0].scene_flags,
            1
        );
        assert_eq!(
            registry.containers[0].candidate_descriptors[1].scene_flags,
            2
        );
        assert_eq!(registry.containers[0].candidate_descriptors[1].flag_8c, 1);
        assert_eq!(registry.containers[0].candidate_entries[0].id, -1);
        assert_eq!(registry.containers[0].candidate_entries[0].flags, 1);
        assert_eq!(
            registry.containers[0].candidate_entries[0].bounds_min,
            [f32::MAX; 2]
        );
        assert_eq!(
            registry.containers[0].candidate_entries[0].bounds_max,
            [-f32::MAX; 2]
        );
        let associated = &registry.visibility.objects[0].data.associated_objects[0];
        assert_eq!(associated.flags_13f4, 3);
        assert_eq!(associated.state_11d4, 1);
        assert_eq!(associated.attached_container, Some(0));
        assert!(associated.matrix.is_some());
        assert_eq!(bounds, registry.containers[0].bounds);
    }

    #[test]
    fn resolves_visibility_values_with_bitset_and_fallbacks() {
        let mut container = WmoSceneContainer {
            registry_key: 0,
            hash: 0,
            ref_count: 0,
            object_flags: WMO_SCENE_CONTAINER_OBJECT_FLAGS,
            bounds: WmoSceneListBounds {
                min: [0.0; 3],
                max: [0.0; 3],
            },
            scene_flag_word: 0,
            flag_dword_at_ac: 0,
            flag_byte: 0,
            payload_flag: 0,
            tail_word: 0,
            scale: 1.0,
            local_position: [0.0; 3],
            rotation_radians: [0.0; 3],
            forward_matrix: pinned_scene_container_transform([0.0; 3], 1.0).0,
            inverse_matrix: pinned_scene_container_transform([0.0; 3], 1.0).1,
            bitset_primary: [0; 4],
            bitset_secondary: [1 << 5, 0, 0, 0],
            visibility_key: 0,
            visibility_index: None,
            visibility_flags: 0,
            candidates: Vec::new(),
            visibility_value: [0.0; 3],
            candidate_descriptors: Vec::new(),
            candidate_entries: Vec::new(),
        };
        let mut visibility = WmoSceneContainerVisibility {
            value_count: 2,
            visibility_values: vec![
                WmoSceneVisibilityValue {
                    flags: 1,
                    vector: [1.0, 2.0, 3.0],
                    bit_index: 5,
                },
                WmoSceneVisibilityValue {
                    flags: 0,
                    vector: [4.0, 0.0, 0.0],
                    bit_index: 6,
                },
            ],
            value_index: 1,
            fallback_value: WmoSceneVisibilityValue {
                flags: 1,
                vector: [7.0, 8.0, 9.0],
                bit_index: 0,
            },
            ..WmoSceneContainerVisibility::default()
        };
        assert_eq!(
            pinned_scene_visibility_resolve(&container, &visibility),
            [1.0, 2.0, 3.0]
        );
        container.bitset_secondary = [0; 4];
        assert_eq!(
            pinned_scene_visibility_resolve(&container, &visibility),
            [1.0, 2.0, 3.0]
        );
        visibility.value_count = 0;
        assert_eq!(
            pinned_scene_visibility_resolve(&container, &visibility),
            [7.0, 8.0, 9.0]
        );
        visibility.value_index = 0;
        visibility.fallback_direct_bits = Some(2.5_f32.to_bits());
        assert_eq!(
            pinned_scene_visibility_resolve(&container, &visibility),
            [2.5, 2.5, 2.5]
        );
        visibility.fallback_direct_bits = None;
        assert_eq!(
            pinned_scene_visibility_resolve(&container, &visibility),
            [0.0, 0.0, 0.0]
        );
    }

    #[test]
    fn builds_forward_and_inverse_transform_matrices() {
        let (forward, inverse) = pinned_scene_container_transform([0.0; 3], 1.0);
        assert_eq!(
            forward,
            [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0
            ]
        );
        assert_eq!(forward, inverse);
        let (forward, inverse) = pinned_scene_container_transform([0.0, 0.0, 1.570_796_4], 2.0);
        assert_ne!(forward, inverse);
        assert!((forward[0] - 2.0).abs() < 1.0e-5);
        assert!((forward[6] - 2.0).abs() < 1.0e-5);
        assert!((forward[9] + 2.0).abs() < 1.0e-5);
        assert!((inverse[0] - 0.5).abs() < 1.0e-5);
        assert!((inverse[6] + 0.5).abs() < 1.0e-5);
        assert!((inverse[9] - 0.5).abs() < 1.0e-5);
        let transformed = pinned_scene_transform_bounds(
            WmoSceneListBounds {
                min: [-1.0, -1.0, -1.0],
                max: [1.0, 1.0, 1.0],
            },
            &forward,
        );
        assert!(transformed.min[0] <= transformed.max[0]);
        assert!((transformed.max[0] - 2.0).abs() < 1.0e-5);
    }

    #[test]
    fn transform_matrix_bits_match_pinned_trig_oracle() {
        let (forward, inverse) = pinned_scene_container_transform([0.7, -0.4, 1.1], 1.3);
        let forward_bits: Vec<u32> = forward.iter().map(|value| value.to_bits()).collect();
        assert_eq!(
            forward_bits,
            vec![
                0x3f6a_7247,
                0x3f45_78b1,
                0x3f01_9932,
                0x0000_0000,
                0xbf39_966b,
                0x3e24_34cb,
                0x3f88_972a,
                0x0000_0000,
                0x3f12_1c05,
                0xbf84_5be8,
                0x3f0b_0a57,
                0x0000_0000,
                0x0000_0000,
                0x0000_0000,
                0x0000_0000,
                0x3f80_0000,
            ]
        );
        let inverse_bits: Vec<u32> = inverse.iter().map(|value| value.to_bits()).collect();
        assert_eq!(
            inverse_bits,
            vec![
                0x3f0a_b9c7,
                0xbedb_a15b,
                0x3eac_e91e,
                0x0000_0000,
                0x3ee9_b1ae,
                0x3dc2_53b1,
                0xbf1c_a34d,
                0x0000_0000,
                0x3e99_5ef5,
                0x3f21_a544,
                0x3ea4_8b7c,
                0x0000_0000,
                0x8000_0000,
                0x0000_0000,
                0x0000_0000,
                0x3f80_0000,
            ]
        );
    }
}
