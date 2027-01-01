//! Pinned scene-hierarchy container creation from `0x141b7f690`.
//!
//! `0x141b7f690` looks up a registry entry keyed by descriptor `+0x10`
//! (`payload_u32[0]`) using the splitmix64 hash in `+0x40`/`+0x44`/`+0x48`.
//! New `0x270`-byte containers are constructed by `0x141b4f350` and
//! initialized from the descriptor by `0x141b7f7c0`:
//!
//! - bounds copied from descriptor `+0x2c..+0x44` into container `+0xb0..+0xc8`;
//! - scene flag word `+0x10` receives bit `0x800000` for descriptor flags
//!   word bit `0x100` and bit `0x400` for slot flags bit `0x04`;
//! - flag dword `+0xac` starts at `0x1000` and receives bits `0x10`/`0x20`
//!   from descriptor flags word bits `0x10`/`0x20`;
//! - bounds, scale, tail word, payload flag, bitsets, local position and
//!   rotation inputs are derived from descriptor payload/context fields;
//! - visibility lookup is keyed by descriptor `+0x0c` (`key`), and candidate
//!   population (`0x141b507b0`) supplies candidates and sets drawable bit
//!   `0x40`.
//!
//! The typed model records the descriptor-derived fields and clean-room
//! candidate binding. Client visibility-object and 36-byte candidate entry
//! internals remain outside this pass.

use crate::scene_bucket::WmoSceneBucketContainerDescriptor;
use crate::scene_list::WmoSceneListBounds;
use std::collections::BTreeMap;

/// Container allocation size (`0x270`).
pub const WMO_SCENE_CONTAINER_SIZE: usize = 0x270;
/// Initial flag dword at container `+0xac` from constructor `0x141b4f350`.
pub const WMO_SCENE_CONTAINER_INITIAL_FLAG_DWORD: u32 = 0x1000;
/// Drawable bit set after candidate population (`0x141b507b0`).
pub const WMO_SCENE_CONTAINER_FLAG_DRAWABLE: u32 = 0x40;
/// Scene flag word bit set for box-mode slot flags `0x04`.
pub const WMO_SCENE_CONTAINER_FLAG_MODE_TWO: u32 = 0x400;
/// Scene flag word bit set for descriptor flags word bit `0x100`.
pub const WMO_SCENE_CONTAINER_FLAG_EXTRA_800000: u32 = 0x0080_0000;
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

/// Visibility lookup object fields consumed for container binding.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WmoSceneContainerVisibility {
    /// Visibility object flags at `+0x10` (bit `0x40` observed by
    /// `0x141b7f7c0`).
    pub flags: u32,
    /// Candidate indices associated with this visibility key.
    pub candidates: Vec<usize>,
}

/// Creation lookup inputs keyed by descriptor/visibility keys.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneContainerCreationContext {
    /// Visibility objects keyed by descriptor `key` (`+0x0c`).
    pub visibility: BTreeMap<u32, WmoSceneContainerVisibility>,
    /// Optional registry bitsets keyed by registry key; ORed into the
    /// second bitset at container `+0x1f0` (`manager+0x2f8` map).
    pub registry_bitsets: BTreeMap<u32, [u64; 4]>,
}

/// One created scene-hierarchy container.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneContainer {
    /// Registry key from descriptor `+0x10` (`payload_u32[0]`).
    pub registry_key: u32,
    /// Splitmix64 low dword hash stored at `+0x40`.
    pub hash: u32,
    /// Bounds copied from descriptor `+0x2c..+0x44` to `+0xb0..+0xc8`.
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
    /// Descriptor bitset copy at `+0x1d0`.
    pub bitset_primary: [u64; 4],
    /// Descriptor bitset copy plus registry bitset ORs at `+0x1f0`.
    pub bitset_secondary: [u64; 4],
    /// Visibility object lookup key from descriptor `+0x0c`.
    pub visibility_key: u32,
    /// Visibility object flags from the lookup entry.
    pub visibility_flags: u32,
    /// Candidate indices bound from the visibility lookup entry.
    pub candidates: Vec<usize>,
}

/// Mutable registry state keyed by container registry key.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoSceneContainerRegistry {
    pub containers: Vec<WmoSceneContainer>,
    pub index_by_key: BTreeMap<u32, usize>,
}

/// Outcome of one `0x141b7f690` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneContainerCreateResult {
    pub container: usize,
    pub reused: bool,
    pub scene_flag_word: u32,
    pub candidates: Vec<usize>,
}

/// Splitmix64 low dword hash used by the container registry lookup.
#[must_use]
pub fn pinned_scene_container_hash(key: u32) -> u32 {
    let composite = u64::from(key) << 32;
    let mut hash = composite ^ (composite >> 33);
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    (hash ^ (hash >> 33)) as u32
}

fn signed_bits(bits: u32) -> f32 {
    f32::from_bits(bits ^ 0x8000_0000)
}

/// Create or reuse a scene-hierarchy container from a bucket slot descriptor
/// using pinned `0x141b7f690`/`0x141b7f7c0` rules.
///
/// Existing registry keys reuse the stored container and only apply the
/// box-mode flag `0x400` when descriptor slot flags bit `0x04` is set.
/// New containers copy descriptor bounds, derive scene/container flags,
/// payload flag, tail word, scale, local position, rotation inputs, and
/// bitsets, and bind candidates from the visibility lookup keyed by
/// descriptor `key`. Drawable bit `0x40` reflects candidate population
/// supplied by `0x141b507b0`.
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
            candidates: container.candidates.clone(),
        };
    }
    let visibility = context
        .visibility
        .get(&descriptor.key)
        .cloned()
        .unwrap_or_default();
    let mut scene_flag_word = WMO_SCENE_CONTAINER_FLAG_DRAWABLE;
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
        (f32::from(descriptor.tail_word_26)) * WMO_SCENE_CONTAINER_SCALE_STEP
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
        bounds: descriptor.bounds,
        scene_flag_word,
        flag_dword_at_ac,
        flag_byte,
        payload_flag: descriptor.payload_flag,
        tail_word: descriptor.tail_word_24,
        scale,
        local_position,
        rotation_radians,
        bitset_primary: descriptor.bitset,
        bitset_secondary,
        visibility_key: descriptor.key,
        visibility_flags: visibility.flags,
        candidates: visibility.candidates.clone(),
    };
    let candidates = container.candidates.clone();
    registry.containers.push(container);
    registry.index_by_key.insert(registry_key, index);
    WmoSceneContainerCreateResult {
        container: index,
        reused: false,
        scene_flag_word,
        candidates,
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
    fn hashes_registry_keys_with_splitmix64_low_dword() {
        assert_eq!(pinned_scene_container_hash(0), 0);
        assert_eq!(pinned_scene_container_hash(1), 0x0a5f_1419);
        assert_eq!(pinned_scene_container_hash(0x1234), 0xd577_b407);
        assert_eq!(pinned_scene_container_hash(0x1122_3344), 0x462d_f753);
        assert_eq!(pinned_scene_container_hash(0xffff_ffff), 0x0c52_8300);
    }

    #[test]
    fn creates_and_reuses_containers_from_descriptors() {
        let mut context = WmoSceneContainerCreationContext::default();
        context.visibility.insert(
            100,
            WmoSceneContainerVisibility {
                flags: 0x40,
                candidates: vec![3, 4],
            },
        );
        context
            .registry_bitsets
            .insert(0x1122_3344, [0x10, 0x20, 0, 0]);
        let mut registry = WmoSceneContainerRegistry::default();
        let first =
            pinned_scene_container_create(&descriptor(100, 0x1122_3344), &context, &mut registry);
        assert_eq!(first.container, 0);
        assert!(!first.reused);
        assert_eq!(first.candidates, vec![3, 4]);
        assert_eq!(first.scene_flag_word, 0x0080_0040);
        assert_eq!(registry.containers.len(), 1);
        let container = &registry.containers[0];
        assert_eq!(container.registry_key, 0x1122_3344);
        assert_eq!(container.hash, 0x462d_f753);
        assert_eq!(
            container.bounds,
            WmoSceneListBounds {
                min: [-1.0, -2.0, -3.0],
                max: [4.0, 5.0, 6.0],
            }
        );
        assert_eq!(container.flag_dword_at_ac, 0x1030);
        assert_eq!(container.flag_byte, 0x30);
        assert_eq!(container.payload_flag, 0x44);
        assert_eq!(container.tail_word, 0x1234);
        assert_eq!(container.scale, 2.0);
        assert_eq!(container.local_position, [1.0, 8.0, 18.0]);
        assert_eq!(container.rotation_radians[1], 30.0_f32.to_radians());
        assert_eq!(container.rotation_radians[2], 90.0_f32.to_radians());
        assert_eq!(
            container.rotation_radians[0],
            60.0_f32.to_radians() + WMO_SCENE_CONTAINER_PI
        );
        assert_eq!(container.bitset_primary, [1, 2, 4, 8]);
        assert_eq!(container.bitset_secondary, [0x11, 0x22, 4, 8]);
        assert_eq!(container.visibility_key, 100);
        assert_eq!(container.visibility_flags, 0x40);
        assert_eq!(container.candidates, vec![3, 4]);
        // Reusing the same registry key preserves first descriptor fields and
        // only applies box-mode bit 0x400.
        let mut reuse = descriptor(100, 0x1122_3344);
        reuse.slot_flags = 0x04;
        reuse.bounds.min = [99.0; 3];
        let second = pinned_scene_container_create(&reuse, &context, &mut registry);
        assert!(second.reused);
        assert_eq!(second.container, 0);
        assert_eq!(second.scene_flag_word, 0x0080_0440);
        assert_eq!(registry.containers[0].bounds.min, [-1.0, -2.0, -3.0]);
        assert_eq!(registry.containers.len(), 1);
        // A different registry key creates a second container with default
        // visibility and scale.
        let mut other = descriptor(200, 0x5566_7788);
        other.flags_word = 0;
        other.tail_word_26 = 0;
        let third = pinned_scene_container_create(&other, &context, &mut registry);
        assert!(!third.reused);
        assert_eq!(third.container, 1);
        assert_eq!(third.scene_flag_word, WMO_SCENE_CONTAINER_FLAG_DRAWABLE);
        assert_eq!(third.candidates, Vec::<usize>::new());
        let other_container = &registry.containers[1];
        assert_eq!(other_container.scale, 1.0);
        assert_eq!(other_container.flag_dword_at_ac, 0x1000);
        assert_eq!(other_container.bitset_secondary, [1, 2, 4, 8]);
        assert_eq!(other_container.visibility_flags, 0);
    }
}
