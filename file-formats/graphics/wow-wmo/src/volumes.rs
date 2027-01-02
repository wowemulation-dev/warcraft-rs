//! Pinned 1.60.1/71619 WMO group volume-reference consumers.
//!
//! - `MAVR` (`group+0x110`, count `+0x188`) indexes root `MAVD` ambient
//!   volumes (`+0x2f8`, count `+0x41c`, stride 48) in
//!   `0x141baf810..0x141bb03da`;
//! - `MBVR` (`group+0x118`, count `+0x18c`) indexes root `MBVD` box
//!   volumes (`+0x300`, count `+0x420`, stride 128) in the same function;
//! - `MFVR` (`group+0x120`, count `+0x190`) selects root `MFOG` records
//!   (`+0x280`, count `+0x408`, stride 48) with `MFED` masking in
//!   `0x141bb3020..0x141bb35f5`; when absent the four `MOGP` fog IDs are
//!   used instead;
//! - `MPVR` (`group+0x108`, count `+0x180`) is the particulate-volume
//!   reference list resolved in `0x141c51c90..0x141c524ef`;
//! - `MFBR` (`group+0x128`, count `+0x194`) is stored by the dispatcher
//!   and copied by the packed block, but no CPU consumer reads it in the
//!   pinned 1.60.1 image (the chunk is documented as 12.2+).
//!
//! The helpers below are clean-room scalar transcriptions of the pinned
//! distance/plane weights, MFED filter gating, and reference resolution.

use crate::chunks::{MavdEntry, MbvdEntry, MpvdEntry, WMO_MPVD_RECORD_SIZE};
use crate::model_binding::WmoSceneObjectModelPlanBinding;

/// `MFBR` has no recovered consumer in the pinned 1.60.1 image.
pub const WMO_MFBR_CONSUMER_PRESENT: bool = false;

/// Pinned `MPVD` record header size before the inline group array.
pub const WMO_MPVD_HEADER_SIZE: usize = 0x30;
/// Maximum inline `WWFParticulateGroup` records in one `MPVD` record.
pub const WMO_MPVD_MAX_GROUPS: usize = 5;
/// Pinned `WWFParticulateGroup` stride in bytes (`0x34c`).
pub const WMO_MPVD_GROUP_SIZE: usize = 0x34c;
/// Pinned `MPVD` inline group count offset.
pub const WMO_MPVD_GROUP_COUNT_OFFSET: usize = 0x10ac;
/// Raw `MPVD` header flag selecting the static transform branch
/// (`0x141c114d8`).
pub const WMO_MPVD_FLAG_STATIC: u32 = 0x01;
/// Raw `MPVD` header size/scale vector offset (`runtime + 0x1c`).
pub const WMO_MPVD_SIZE_OFFSET: usize = 0x14;
/// Raw `MPVD` header Euler rotation offset (`runtime + 0x28`).
pub const WMO_MPVD_ROTATION_OFFSET: usize = 0x20;
/// Pinned static-scale squared-length gate (`2^-22`, `0x1443e1e58`).
pub const WMO_MPVD_STATIC_SCALE_EPSILON: f32 = 2.384_185_8e-7;
/// Raw `MPVD` header direction-transform mode offset (`runtime + 0xc`).
pub const WMO_MPVD_DIRECTION_MODE_OFFSET: usize = 0x04;
/// Raw inline group direction vector offset (`runtime group + 0x2e8`).
pub const WMO_MPVD_GROUP_DIRECTION_OFFSET: usize = 0x2b0;
/// Group flag bit selecting the group as a direction source (`0x40`).
pub const WMO_MPVD_GROUP_FLAG_DIRECTION_SOURCE: u32 = 0x40;
/// Group flag bit stopping the direction scan (`0x1000`).
pub const WMO_MPVD_GROUP_FLAG_DIRECTION_STOP: u32 = 0x1000;
/// Group flag bit enabling the linked auxiliary direction (`0x4000`).
pub const WMO_MPVD_GROUP_FLAG_DIRECTION_LINK: u32 = 0x4000;
/// Group flag bit required before adding the auxiliary direction
/// (`0x10000`).
pub const WMO_MPVD_GROUP_FLAG_DIRECTION_AUX: u32 = 0x10000;
/// Root flag mask required to create the `0xe8` weather record (`0x1c`).
pub const WMO_MPVD_ROOT_WEATHER_RECORD_MASK: u32 = 0x1c;
/// Allocated weather record size in bytes (`0xe8`).
pub const WMO_MPVD_WEATHER_RECORD_SIZE: usize = 0xe8;
/// Pinned weather-grid origin (`17066.666`, `0x1443e3278`).
pub const WMO_MPVD_WEATHER_GRID_ORIGIN: f32 = f32::from_bits(0x4685_5555);
/// Pinned weather-grid scale (`0.001875`, `0x1443e1f98`).
pub const WMO_MPVD_WEATHER_GRID_SCALE: f32 = f32::from_bits(0x3af5_c28f);
/// Pinned `u16` bitmap words per weather-grid cell (`256` bits).
pub const WMO_MPVD_WEATHER_GRID_WORDS_PER_CELL: usize = 16;
/// Pinned weather-grid reset interval in scene ticks (`0x78`).
pub const WMO_MPVD_WEATHER_RESET_TICKS: u32 = 0x78;
/// Pinned weather particle capacity lower clamp (`16`).
pub const WMO_MPVD_WEATHER_PARTICLE_MIN: u32 = 16;
/// Pinned weather particle capacity upper clamp (`512`).
pub const WMO_MPVD_WEATHER_PARTICLE_MAX: u32 = 512;
/// Pinned direction squared-length gate (`2^-22`, `0x1443e1e58`).
pub const WMO_MPVD_DIRECTION_EPSILON_SQ: f32 = f32::from_bits(0x3480_0000);
/// Pinned direction length gate (`2^-23`, `0x1443e1e54`).
pub const WMO_MPVD_DIRECTION_EPSILON: f32 = f32::from_bits(0x3400_0000);
/// Pinned auxiliary wind timer reset in seconds (`5.0`, `0x40a00000`).
pub const WMO_MPVD_WEATHER_AUX_TIMER: f32 = 5.0;
/// Pinned group-offset smoothing step cap (`0.2`, `0x1443e22f8`).
pub const WMO_MPVD_GROUP_SMOOTH_STEP_CAP: f32 = 0.2;
/// Pinned group-offset smoothing gain (`10.0`, `0x1443e2e34`).
pub const WMO_MPVD_GROUP_SMOOTH_GAIN: f32 = 10.0;
/// Raw render flag selecting scene list A (`0x30`, bit `2`).
pub const WMO_MPVD_RENDER_FLAG_LIST_A: u32 = 0x04;
/// Raw render flag selecting scene list B (`0x31`, bit `3`).
pub const WMO_MPVD_RENDER_FLAG_LIST_B: u32 = 0x08;
/// Raw render flag selecting scene list C (`0x32`, bit `4`).
pub const WMO_MPVD_RENDER_FLAG_LIST_C: u32 = 0x10;
/// Scene object flag gate for list A (`0x141c29f4a`).
pub const WMO_MPVD_SCENE_OBJECT_FLAG_A: u32 = 0x200;
/// Scene object flag mask for list B (`0x141c2a052`).
pub const WMO_MPVD_SCENE_OBJECT_FLAG_B_MASK: u32 = 0x18000;
/// Expanded Z extent for list A/B scene selection (`±64000.0`).
pub const WMO_MPVD_SCENE_Z_BOUND: f32 = 64000.0;
/// Runtime pointer to the per-group scene animation state array
/// (`runtime + 0x12b0`, stride `0x1c`).
pub const WMO_MPVD_SCENE_ANIMATION_STATE_PTR_OFFSET: usize = 0x12b0;
/// Per-group scene animation state stride (`0x1c` bytes).
pub const WMO_MPVD_SCENE_ANIMATION_STATE_STRIDE: usize = 0x1c;
/// Raw group animation-key offset (`runtime group + 0x48`).
pub const WMO_MPVD_SCENE_ANIMATION_KEY_OFFSET: usize = 0x10;
/// Raw group animation-key stride (`12` bytes: value A, value B, time).
pub const WMO_MPVD_SCENE_ANIMATION_KEY_STRIDE: usize = 12;
/// Maximum key count before the raw group `+0x1fc` update-speed field.
pub const WMO_MPVD_SCENE_ANIMATION_MAX_KEYS: usize = 41;
/// Runtime scene visibility matrix offset (`runtime + 0x1108`, 4x4).
pub const WMO_MPVD_SCENE_VISIBILITY_MATRIX_OFFSET: usize = 0x1108;
/// Runtime scene visibility/fade output at `runtime + 0x11c0`.
pub const WMO_MPVD_SCENE_VISIBILITY_FACTOR_OFFSET: usize = 0x11c0;
/// Runtime scene state id at `runtime + 0x11d4`.
pub const WMO_MPVD_SCENE_STATE_ID_OFFSET: usize = 0x11d4;
/// Runtime parent pointer at `runtime + 0x10b8`.
pub const WMO_MPVD_SCENE_PARENT_PTR_OFFSET: usize = 0x10b8;
/// Parent code dword at `[parent + 0x10c8]`.
pub const WMO_MPVD_SCENE_PARENT_CODE_OFFSET: usize = 0x10c8;
/// Scene flags bit applying the extra fade step (`runtime + 8`, `0x100`).
pub const WMO_MPVD_SCENE_FLAG_FADE_ADJUST: u32 = 0x100;
/// Raw group visibility radius pair offset (`runtime group + 0x31c`).
pub const WMO_MPVD_SCENE_FADE_EXTENT_OFFSET: usize = 0x2e4;
/// Distance scale for the pinned visibility fade (`100.0`, `0x1443e306c`).
pub const WMO_MPVD_SCENE_FADE_DISTANCE_SCALE: f32 = 100.0;
/// Minimum visibility fade radius (`0.5`, `0x1443e245c`).
pub const WMO_MPVD_SCENE_FADE_MIN_RADIUS: f32 = 0.5;
/// Visibility distance epsilon squared (`2^-23`, `0x34000000`).
pub const WMO_MPVD_SCENE_FADE_EPSILON_SQ: f32 = f32::from_bits(0x3400_0000);
/// Visibility adjustment multiplier (`0.1`, `0x1443e2240`).
pub const WMO_MPVD_SCENE_FADE_STEP_SCALE: f32 = 0.1;
/// Visibility adjustment multiplier for state id `2` (`0.2`, `0x1443e22f8`).
pub const WMO_MPVD_SCENE_FADE_STATE2_SCALE: f32 = 0.2;
/// MT19937-64 state word count (`0x138`) used by scene animation.
pub const WMO_MPVD_SCENE_ANIMATION_RNG_WORDS: usize = 0x138;
/// MT19937-64 middle-word offset (`156`).
pub const WMO_MPVD_SCENE_ANIMATION_RNG_MIDDLE: usize = 0x9c;
/// MT19937-64 twist matrix constant (`0xb5026f5aa96619e9`).
pub const WMO_MPVD_SCENE_ANIMATION_RNG_TWIST: u64 = 0xb502_6f5a_a966_19e9;
/// MT19937-64 upper twist mask (`0xffffffff80000000`).
pub const WMO_MPVD_SCENE_ANIMATION_RNG_UPPER_MASK: u64 = 0xffff_ffff_8000_0000;
/// Scene animation random unit scale (`2^-23`, `0x34000000`).
pub const WMO_MPVD_SCENE_ANIMATION_RANDOM_SCALE: f32 = f32::from_bits(0x3400_0000);

/// Scene list consumed by the `0x141c28c40` render branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoParticulateSceneList {
    A,
    B,
    C,
}

/// Row-major 4x4 row-vector transform (`p' = p * M`), matching the
/// pinned client matrix layout.
pub type WmoMatrix4 = [[f32; 4]; 4];

fn pinned_identity_matrix() -> WmoMatrix4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn pinned_matrix_multiply(left: &WmoMatrix4, right: &WmoMatrix4) -> WmoMatrix4 {
    let mut result = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            let mut value = 0.0f32;
            for inner in 0..4 {
                value += left[row][inner] * right[inner][column];
            }
            result[row][column] = value;
        }
    }
    result
}

/// Test an `MFED` filter id against the client `scene + 0x1f0` mask words.
/// A zero id admits the record; otherwise bit `id & 0x3f` of word
/// `id >> 6` must be set.
#[must_use]
pub fn pinned_scene_filter_allows(filter_id: u16, scene_mask: &[u64]) -> bool {
    if filter_id == 0 {
        return true;
    }
    let word = scene_mask
        .get(usize::from(filter_id >> 6))
        .copied()
        .unwrap_or(0);
    (word >> (filter_id & 0x3f)) & 1 != 0
}

/// Decoded `MPVD` particulate volume header and inline group records.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateVolume {
    /// Raw header flags dword at `MPVD + 0x00` (`runtime + 0x08`).
    pub flags: u32,
    /// Direction transform mode at `MPVD + 0x04` (`runtime + 0x0c`):
    /// `0` uses the placement matrix, `1` uses the raw group vector,
    /// other values yield zero.
    pub direction_mode: u32,
    /// Volume position at `MPVD + 0x08` (`runtime + 0x10`).
    pub position: [f32; 3],
    /// Static full-size vector at `MPVD + 0x14` (`runtime + 0x1c`).
    pub size: [f32; 3],
    /// Static Euler rotation in radians (X, Y, Z) at `MPVD + 0x20`
    /// (`runtime + 0x28`).
    pub rotation: [f32; 3],
    /// Declared group count at `MPVD + 0x10ac`.
    pub declared_group_count: u32,
    /// Decoded inline groups, at most [`WMO_MPVD_MAX_GROUPS`].
    pub groups: Vec<WmoParticulateGroup>,
}

/// One 12-byte scene-animation key at raw group `+0x10 + i*12`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoSceneAnimationKey {
    /// Value A at key `+0x00`.
    pub value_a: f32,
    /// Value B at key `+0x04`.
    pub value_b: f32,
    /// Key time at key `+0x08`.
    pub time: f32,
}

/// Decoded inline `WWFParticulateGroup` fields used by pinned consumers.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateGroup {
    pub index: usize,
    /// Group flags dword at `group + 0x00` (`runtime + 0x38 + i*0x34c`).
    pub flags: u32,
    /// Non-zero resource/texture gate at `group + 0x04`, tested by the
    /// `MPVR` consumer before time/fade activation.
    pub resource_word: u32,
    /// Response/update speed at `group + 0x1fc`, used by `0x141c121d0`
    /// position interpolation.
    pub update_speed: f32,
    /// Auxiliary state count at `group + 0x268` (`>= 3` gates runtime
    /// smoothing-state initialization in `0x141c10f50`).
    pub state_count: u32,
    /// Group size at `group + 0x2e0`, maxed by `0x141c151d0` and used for
    /// the AABB half extent in `0x141c114a0`.
    pub group_size: f32,
    /// Direction vector at `group + 0x2b0`, consumed by the
    /// `0x141c11600` wind-direction aggregation.
    pub direction: [f32; 3],
    /// Visibility radius pair at raw group `+0x2e4`/`+0x2e8`, averaged
    /// and maxed by `0x141c13c70` for the fade distance.
    pub fade_extents: [f32; 2],
    /// Animation keys at raw group `+0x10 + i*12` up to `state_count`.
    pub animation_keys: Vec<WmoSceneAnimationKey>,
}

/// Pinned `0xe8` particulate weather record state derived from an `MPVD`
/// volume and its bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateWeatherRecord {
    /// Minimum weather-grid cell indices `(x, y)`.
    pub grid_min: [i32; 2],
    /// Weather-grid cell counts `(x, y)`; negative when bounds invert.
    pub grid_counts: [i32; 2],
    /// Number of `u16` words in the `16` words-per-cell bitmap.
    pub bitmap_words: usize,
    /// Bitmap byte length (`bitmap_words * 2`).
    pub bitmap_bytes: usize,
    /// Particle capacity clamp from `0x141c287f0`
    /// (`clamp(trunc(2 * max(dx, dy)), 16, 512)`).
    pub particle_capacity: u32,
    /// Pinned grid reset interval in scene ticks (`0x78`).
    pub reset_ticks: u32,
    /// Constructor default direction `+0x14..+0x1c` (`[1, 0, 0]`).
    pub default_direction: [f32; 3],
    /// Constructor default scale/vector `+0x20..+0x28` (`[1, 1, 1]`).
    pub default_scale: [f32; 3],
    /// Constructor default flags bytes `+0x30..+0x32` (`[1, 1, 1]`).
    pub default_flags: [u8; 3],
}

/// One `MPVR` reference resolved to a decoded particulate volume.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateVolumeSelection {
    pub reference_index: usize,
    pub volume_index: usize,
    pub volume: WmoParticulateVolume,
    pub active_group_count: usize,
    /// True when at least one group has a non-zero `resource_word`.
    pub active: bool,
}

impl MpvdEntry {
    /// Decode the pinned `0x10b0` `MPVD` record view.
    #[must_use]
    pub fn pinned_particulate_volume(&self) -> Option<WmoParticulateVolume> {
        if self.raw.len() != WMO_MPVD_RECORD_SIZE {
            return None;
        }
        let raw = &self.raw;
        let read_u32 = |offset: usize| -> u32 {
            u32::from_le_bytes([
                raw[offset],
                raw[offset + 1],
                raw[offset + 2],
                raw[offset + 3],
            ])
        };
        let read_f32 = |offset: usize| -> f32 {
            f32::from_le_bytes([
                raw[offset],
                raw[offset + 1],
                raw[offset + 2],
                raw[offset + 3],
            ])
        };
        let declared_group_count = read_u32(WMO_MPVD_GROUP_COUNT_OFFSET);
        let group_count = usize::try_from(declared_group_count)
            .unwrap_or(usize::MAX)
            .min(WMO_MPVD_MAX_GROUPS);
        let mut groups = Vec::with_capacity(group_count);
        for index in 0..group_count {
            let base = WMO_MPVD_HEADER_SIZE + index * WMO_MPVD_GROUP_SIZE;
            if base + WMO_MPVD_GROUP_SIZE > raw.len() {
                return None;
            }
            let state_count = read_u32(base + 0x268);
            let key_count = (state_count as usize).min(WMO_MPVD_SCENE_ANIMATION_MAX_KEYS);
            let mut animation_keys = Vec::with_capacity(key_count);
            for key in 0..key_count {
                let offset = base
                    + WMO_MPVD_SCENE_ANIMATION_KEY_OFFSET
                    + key * WMO_MPVD_SCENE_ANIMATION_KEY_STRIDE;
                if offset + WMO_MPVD_SCENE_ANIMATION_KEY_STRIDE > raw.len() {
                    break;
                }
                animation_keys.push(WmoSceneAnimationKey {
                    value_a: read_f32(offset),
                    value_b: read_f32(offset + 4),
                    time: read_f32(offset + 8),
                });
            }
            groups.push(WmoParticulateGroup {
                index,
                flags: read_u32(base),
                resource_word: read_u32(base + 0x04),
                update_speed: read_f32(base + 0x1fc),
                state_count,
                group_size: read_f32(base + 0x2e0),
                direction: [
                    read_f32(base + WMO_MPVD_GROUP_DIRECTION_OFFSET),
                    read_f32(base + WMO_MPVD_GROUP_DIRECTION_OFFSET + 4),
                    read_f32(base + WMO_MPVD_GROUP_DIRECTION_OFFSET + 8),
                ],
                fade_extents: [
                    read_f32(base + WMO_MPVD_SCENE_FADE_EXTENT_OFFSET),
                    read_f32(base + WMO_MPVD_SCENE_FADE_EXTENT_OFFSET + 4),
                ],
                animation_keys,
            });
        }
        Some(WmoParticulateVolume {
            flags: read_u32(0),
            direction_mode: read_u32(WMO_MPVD_DIRECTION_MODE_OFFSET),
            position: [read_f32(0x08), read_f32(0x0c), read_f32(0x10)],
            size: [
                read_f32(WMO_MPVD_SIZE_OFFSET),
                read_f32(WMO_MPVD_SIZE_OFFSET + 4),
                read_f32(WMO_MPVD_SIZE_OFFSET + 8),
            ],
            rotation: [
                read_f32(WMO_MPVD_ROTATION_OFFSET),
                read_f32(WMO_MPVD_ROTATION_OFFSET + 4),
                read_f32(WMO_MPVD_ROTATION_OFFSET + 8),
            ],
            declared_group_count,
            groups,
        })
    }
}

/// Resolve `MPVR` references into typed particulate volumes.
///
/// Returns valid decoded selections in reference order and the count of
/// out-of-range/invalid references.
#[must_use]
pub fn pinned_resolve_particulate_volumes(
    entries: &[MpvdEntry],
    refs: &[u16],
) -> (Vec<WmoParticulateVolumeSelection>, usize) {
    let mut selections = Vec::new();
    let mut invalid_refs = 0usize;
    for (reference_index, &reference) in refs.iter().enumerate() {
        let volume_index = usize::from(reference);
        let Some(volume) = entries
            .get(volume_index)
            .and_then(MpvdEntry::pinned_particulate_volume)
        else {
            invalid_refs += 1;
            continue;
        };
        let active_group_count = volume
            .groups
            .iter()
            .filter(|group| group.resource_word > 0)
            .count();
        selections.push(WmoParticulateVolumeSelection {
            reference_index,
            volume_index,
            active: active_group_count > 0,
            active_group_count,
            volume,
        });
    }
    (selections, invalid_refs)
}

/// Pinned `0x141c151d0`/`0x141c114a0` AABB half extent for a decoded
/// particulate volume: `0.5 * sqrt(3) * max(group.group_size, 0)`.
#[must_use]
pub fn pinned_particulate_volume_half_extent(volume: &WmoParticulateVolume) -> f32 {
    let max_size = volume
        .groups
        .iter()
        .map(|group| group.group_size.max(0.0))
        .fold(0.0f32, f32::max);
    0.5 * 3.0f32.sqrt() * max_size
}

/// Pinned `0x1439a9150` fast-path `f32` sine (range reduction plus
/// degree-9 odd polynomial). Inputs outside `|x| <= 10000` use the
/// standard library fallback.
#[must_use]
pub fn pinned_sin_f32(x: f32) -> f32 {
    let bits = x.to_bits();
    let abs_x = f32::from_bits(bits & 0x7fff_ffff);
    if abs_x.is_nan() || abs_x > 10000.0 {
        return x.sin();
    }
    const INV_PI: f32 = f32::from_bits(0x3ea2_f983);
    const MAGIC: f32 = f32::from_bits(0x4b40_0000);
    const PI_HI: f32 = f32::from_bits(0x4049_0000);
    const PI_MID: f32 = f32::from_bits(0x3a7d_a000);
    const PI_LO: f32 = f32::from_bits(0x3422_2000);
    const PI_LO2: f32 = f32::from_bits(0x2cb4_611a);
    const POLY_0: f32 = f32::from_bits(0x362e_def8);
    const POLY_1: f32 = f32::from_bits(0xb94f_b7ff);
    const POLY_2: f32 = f32::from_bits(0x3c08_8766);
    const POLY_3: f32 = f32::from_bits(0xbe2a_aaa6);

    let biased = (abs_x * INV_PI) + MAGIC;
    let parity_mask = (biased.to_bits() & 1) << 31;
    let whole = biased - MAGIC;
    let mut reduced = abs_x - (PI_HI * whole);
    reduced -= PI_MID * whole;
    reduced -= PI_LO * whole;
    reduced -= PI_LO2 * whole;
    let signed_reduced = f32::from_bits(reduced.to_bits() ^ parity_mask);
    let squared = signed_reduced * signed_reduced;
    let mut polynomial = POLY_0 * squared;
    polynomial += POLY_1;
    polynomial *= squared;
    polynomial += POLY_2;
    polynomial *= squared;
    polynomial += POLY_3;
    let delta = (squared * polynomial) * signed_reduced;
    let result = signed_reduced + delta;
    f32::from_bits(result.to_bits() ^ (bits & 0x8000_0000))
}

/// Pinned `0x1439a8a80` scalar sine/cosine pair.
#[must_use]
pub fn pinned_sin_cos_f32(x: f32) -> (f32, f32) {
    const SMALL_LIMIT: f32 = f32::from_bits(0x3900_0000);
    const HALF: f32 = f32::from_bits(0x3f00_0000);
    const ONE: f32 = f32::from_bits(0x3f80_0000);
    const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);
    let bits = x.to_bits();
    let abs_x = f32::from_bits(bits & 0x7fff_ffff);
    if abs_x < SMALL_LIMIT {
        let cosine = ONE - ((x * x) * HALF);
        (x, cosine)
    } else {
        (pinned_sin_f32(x), pinned_sin_f32(abs_x + HALF_PI))
    }
}

/// Pinned `0x1439a8ac3` paired sine/cosine helper for two angles.
#[must_use]
pub fn pinned_sin_cos_pair_f32(first: f32, second: f32) -> ([f32; 2], [f32; 2]) {
    const HALF_PI: f32 = f32::from_bits(0x3fc9_0fdb);
    (
        [pinned_sin_f32(first), pinned_sin_f32(first + HALF_PI)],
        [pinned_sin_f32(second), pinned_sin_f32(second + HALF_PI)],
    )
}

/// Pinned `0x143a3df70` Euler-to-quaternion conversion.
///
/// Angles are `(X, Y, Z)` radians; each is halved and combined with the
/// pinned quaternion formula using the pinned pure-`f32` sine helpers.
#[must_use]
pub fn pinned_particulate_euler_quaternion(rotation: [f32; 3]) -> [f32; 4] {
    let (sin_x, cos_x) = pinned_sin_cos_f32(rotation[0] * 0.5);
    let ([sin_z, cos_z], [sin_y, cos_y]) =
        pinned_sin_cos_pair_f32(rotation[2] * 0.5, rotation[1] * 0.5);
    [
        sin_x * (cos_y * cos_z) - cos_x * (sin_y * sin_z),
        cos_x * (sin_y * cos_z) + sin_x * (cos_y * sin_z),
        cos_x * (cos_y * sin_z) - sin_x * (sin_y * cos_z),
        cos_x * (cos_y * cos_z) + sin_x * (sin_y * sin_z),
    ]
}

/// Pinned `0x143a3b340` quaternion-to-row-vector rotation matrix.
///
/// The quaternion is `(X, Y, Z, W)`; the upper 3x3 rotates row vectors.
#[must_use]
pub fn pinned_particulate_quaternion_matrix(quaternion: [f32; 4]) -> WmoMatrix4 {
    let [x, y, z, w] = quaternion;
    let two_x = x + x;
    let two_y = y + y;
    let two_z = z + z;
    let xz2 = two_z * x;
    let zw2 = two_z * w;
    let yw2 = two_y * w;
    let xy2 = two_y * x;
    let xw2 = two_x * w;
    let xx2 = two_x * x;
    let zz2 = two_z * z;
    let yy2 = two_y * y;
    let yz2 = two_z * y;
    [
        [1.0 - (zz2 + yy2), xy2 + zw2, xz2 - yw2, 0.0],
        [xy2 - zw2, 1.0 - (zz2 + xx2), yz2 + xw2, 0.0],
        [xz2 + yw2, yz2 - xw2, 1.0 - (yy2 + xx2), 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Pinned `0x141c142b0` static particulate-volume transform
/// (`S * R * T * placement`).
///
/// `S` is `diag(size * 0.5)` unless the squared length is at most the
/// pinned `2^-22` epsilon (then identity). `R` is the pinned Euler
/// rotation, `T` translates by `position`, and `placement` is the
/// runtime `+0x10c8` parent/map matrix copied by `0x141b50a1f`.
#[must_use]
pub fn pinned_particulate_static_transform(
    volume: &WmoParticulateVolume,
    placement: WmoMatrix4,
) -> WmoMatrix4 {
    let [sx, sy, sz] = volume.size;
    let length_squared = sx * sx + sy * sy + sz * sz;
    let diagonal = if length_squared > WMO_MPVD_STATIC_SCALE_EPSILON && length_squared.sqrt() > 0.0
    {
        [sx * 0.5, sy * 0.5, sz * 0.5]
    } else {
        [1.0, 1.0, 1.0]
    };
    let mut scale = pinned_identity_matrix();
    scale[0][0] = diagonal[0];
    scale[1][1] = diagonal[1];
    scale[2][2] = diagonal[2];

    let rotation_matrix =
        pinned_particulate_quaternion_matrix(pinned_particulate_euler_quaternion(volume.rotation));

    let mut translation = pinned_identity_matrix();
    translation[3][0] = volume.position[0];
    translation[3][1] = volume.position[1];
    translation[3][2] = volume.position[2];

    let scaled_rotation = pinned_matrix_multiply(&scale, &rotation_matrix);
    let rotated_translation = pinned_matrix_multiply(&scaled_rotation, &translation);
    pinned_matrix_multiply(&rotated_translation, &placement)
}

/// Pinned `0x143a41780` unit-box transform into min/max bounds.
#[must_use]
pub fn pinned_transform_unit_box(matrix: &WmoMatrix4) -> ([f32; 3], [f32; 3]) {
    let mut minimum = [matrix[3][0], matrix[3][1], matrix[3][2]];
    let mut maximum = minimum;
    for axis in 0..3 {
        for row in matrix.iter().take(3) {
            let coefficient = row[axis];
            let negative = -coefficient;
            let positive = coefficient;
            let (low, high) = if negative < positive {
                (negative, positive)
            } else {
                (positive, negative)
            };
            minimum[axis] += low;
            maximum[axis] += high;
        }
    }
    (minimum, maximum)
}

/// Pinned `0x141c11600` wind-direction aggregation for a decoded volume.
///
/// Groups with flag `0x40` contribute; bit `0x1000` stops the scan;
/// mode `0` transforms the group vector by the placement upper `3x3`,
/// mode `1` keeps it unchanged, and other modes contribute zero. When
/// both flags `0x4000` and `0x10000` occur, `aux_direction` (runtime
/// `+0x11ac..+0x11b4`) is added. The sum is normalized with the pinned
/// `2^-22` squared-length and `2^-23` length gates; a degenerate sum
/// returns `[0.0, 0.0, -1.0]`.
#[must_use]
pub fn pinned_particulate_wind_direction(
    volume: &WmoParticulateVolume,
    placement: WmoMatrix4,
    aux_direction: [f32; 3],
) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    for group in &volume.groups {
        if group.flags & WMO_MPVD_GROUP_FLAG_DIRECTION_SOURCE == 0 {
            continue;
        }
        if group.flags & WMO_MPVD_GROUP_FLAG_DIRECTION_STOP != 0 {
            break;
        }
        let vector = group.direction;
        let length_squared =
            (vector[1] * vector[1] + vector[0] * vector[0]) + vector[2] * vector[2];
        if length_squared <= WMO_MPVD_DIRECTION_EPSILON_SQ {
            continue;
        }
        let length = length_squared.sqrt();
        if length <= WMO_MPVD_DIRECTION_EPSILON {
            continue;
        }
        let transformed = match volume.direction_mode {
            0 => [
                (vector[1] * placement[1][0] + vector[0] * placement[0][0])
                    + vector[2] * placement[2][0],
                (vector[1] * placement[1][1] + vector[0] * placement[0][1])
                    + vector[2] * placement[2][1],
                (vector[1] * placement[1][2] + vector[0] * placement[0][2])
                    + vector[2] * placement[2][2],
            ],
            1 => vector,
            _ => [0.0, 0.0, 0.0],
        };
        for axis in 0..3 {
            sum[axis] += transformed[axis];
        }
    }
    let has_link = volume
        .groups
        .iter()
        .any(|group| group.flags & WMO_MPVD_GROUP_FLAG_DIRECTION_LINK != 0);
    let has_aux = volume
        .groups
        .iter()
        .any(|group| group.flags & WMO_MPVD_GROUP_FLAG_DIRECTION_AUX != 0);
    if has_link && has_aux {
        for axis in 0..3 {
            sum[axis] += aux_direction[axis];
        }
    }
    let length_squared = (sum[1] * sum[1] + sum[0] * sum[0]) + sum[2] * sum[2];
    if length_squared <= WMO_MPVD_DIRECTION_EPSILON_SQ {
        return [0.0, 0.0, -1.0];
    }
    let length = length_squared.sqrt();
    if length < WMO_MPVD_DIRECTION_EPSILON {
        return [0.0, 0.0, -1.0];
    }
    let inverse = 1.0 / length;
    [sum[0] * inverse, sum[1] * inverse, sum[2] * inverse]
}

/// Runtime state updated by `0x141c121d0`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateUpdateState {
    /// Fade time at `+0x11bc`.
    pub fade_time: f32,
    /// Fade rate/target at `+0x11c4`.
    pub fade_rate: f32,
    /// Fade upper limit at `+0x11c8`.
    pub fade_limit: f32,
    /// Latched active byte at `+0x11d0`.
    pub active: bool,
    /// Previous auxiliary wind at `+0x1194`.
    pub aux_previous: [f32; 3],
    /// Target auxiliary wind at `+0x11a0`.
    pub aux_target: [f32; 3],
    /// Current smoothed auxiliary wind at `+0x11ac`.
    pub aux_current: [f32; 3],
    /// Five-second auxiliary timer at `+0x11b8`.
    pub aux_timer: f32,
    /// Previous scene position at `+0x1188`.
    pub last_position: [f32; 3],
    /// Per-group smoothed offsets at `+0x1398` (`group + 0x34c`
    /// stride).
    pub group_offsets: Vec<[f32; 3]>,
    /// Last reset scene tick at `+0x13f0`.
    pub last_reset_tick: u32,
}

impl WmoParticulateUpdateState {
    /// Construct the pinned zero runtime state with factory fade clamp
    /// `clamp(initial_fade, 0, 1)`.
    #[must_use]
    pub fn new(group_count: usize, initial_fade: f32) -> Self {
        let fade_limit = initial_fade.clamp(0.0, 1.0);
        Self {
            fade_time: fade_limit,
            fade_rate: 0.0,
            fade_limit,
            active: false,
            aux_previous: [0.0; 3],
            aux_target: [0.0; 3],
            aux_current: [0.0; 3],
            aux_timer: 0.0,
            last_position: [0.0; 3],
            group_offsets: vec![[0.0; 3]; group_count],
            last_reset_tick: 0,
        }
    }

    /// Apply one `0x141c121d0` update step.
    ///
    /// `gate` is the `0x141c14e30` result; `group_speeds` are the
    /// decoded group `update_speed` values; `global_step` is the
    /// `0x143a2eb90` value. Returns the scene-position delta.
    pub fn update(
        &mut self,
        dt: f32,
        gate: bool,
        group_speeds: &[f32],
        position: [f32; 3],
        global_step: f32,
    ) -> [f32; 3] {
        let mut fade;
        if gate {
            self.active = true;
            if self.fade_rate != 0.0 {
                fade = self.fade_time + self.fade_rate * dt;
            } else {
                fade = self.fade_limit;
            }
        } else {
            fade = 0.0;
        }
        if self.fade_rate > 0.0 {
            if fade > self.fade_limit {
                fade = self.fade_limit;
            }
        } else if fade < 0.0 {
            fade = 0.0;
        }
        self.fade_time = fade;

        let mut smoothed = self.aux_current;
        for axis in 0..3 {
            smoothed[axis] =
                (self.aux_target[axis] - self.aux_current[axis]) * dt + self.aux_current[axis];
        }
        let timer = self.aux_timer - dt;
        if timer < 0.0 {
            self.aux_previous = smoothed;
            self.aux_current = self.aux_target;
            self.aux_timer = WMO_MPVD_WEATHER_AUX_TIMER;
        } else {
            self.aux_current = smoothed;
            self.aux_timer = timer;
        }

        let delta = [
            position[0] - self.last_position[0],
            position[1] - self.last_position[1],
            position[2] - self.last_position[2],
        ];
        for (index, offset) in self.group_offsets.iter_mut().enumerate() {
            let speed = group_speeds.get(index).copied().unwrap_or(0.0);
            if speed < WMO_MPVD_DIRECTION_EPSILON {
                *offset = delta;
            } else {
                let step = global_step.min(WMO_MPVD_GROUP_SMOOTH_STEP_CAP);
                let factor = (step * (speed * WMO_MPVD_GROUP_SMOOTH_GAIN)).min(1.0);
                for axis in 0..3 {
                    offset[axis] = offset[axis] + (delta[axis] - offset[axis]) * factor;
                }
            }
        }
        self.last_position = position;
        delta
    }

    /// Pinned `0x141c1252f` 120-tick reset due test.
    #[must_use]
    pub const fn grid_reset_due(&self, scene_tick: u32) -> bool {
        scene_tick.wrapping_sub(self.last_reset_tick) >= WMO_MPVD_WEATHER_RESET_TICKS
    }
}

/// Runtime `u16` weather-grid occupancy bitmap matching `0x141c29720`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoParticulateGridBitmap {
    pub grid_min: [i32; 2],
    pub grid_counts: [i32; 2],
    pub words: Vec<u16>,
}

impl WmoParticulateGridBitmap {
    /// Allocate the zeroed grid bitmap for a decoded weather record.
    #[must_use]
    pub fn new(record: &WmoParticulateWeatherRecord) -> Self {
        Self {
            grid_min: record.grid_min,
            grid_counts: record.grid_counts,
            words: vec![0; record.bitmap_words],
        }
    }

    /// Clear the bitmap (`0x141c28ba0` reset path).
    pub fn reset(&mut self) {
        self.words.fill(0);
    }

    fn word_and_bit(&self, grid_x: i32, grid_y: i32) -> Option<(usize, u32)> {
        let cell_x = (grid_x >> 4) - self.grid_min[0];
        let cell_y = (grid_y >> 4) - self.grid_min[1];
        if cell_x < 0
            || cell_y < 0
            || cell_x >= self.grid_counts[0]
            || cell_y >= self.grid_counts[1]
        {
            return None;
        }
        let cell = (cell_x as usize)
            .checked_mul(self.grid_counts[1] as usize)?
            .checked_add(cell_y as usize)?;
        let word = cell
            .checked_mul(WMO_MPVD_WEATHER_GRID_WORDS_PER_CELL)?
            .checked_add((grid_x & 0x0f) as usize)?;
        let bit = (grid_y & 0x0f) as u32;
        if word >= self.words.len() {
            return None;
        }
        Some((word, bit))
    }

    /// Mark the subcell encoded by runtime object coordinates
    /// `(grid_x = +0xd4, grid_y = +0xd0)`.
    pub fn mark_grid_coord(&mut self, grid_x: i32, grid_y: i32) -> bool {
        let Some((word, bit)) = self.word_and_bit(grid_x, grid_y) else {
            return false;
        };
        self.words[word] |= 1u16 << bit;
        true
    }

    /// Test a subcell bit without modifying the bitmap.
    #[must_use]
    pub fn test_grid_coord(&self, grid_x: i32, grid_y: i32) -> bool {
        let Some((word, bit)) = self.word_and_bit(grid_x, grid_y) else {
            return false;
        };
        (self.words[word] >> bit) & 1 != 0
    }

    /// Number of set subcell bits.
    #[must_use]
    pub fn occupied_bits(&self) -> usize {
        self.words
            .iter()
            .map(|word| usize::try_from(word.count_ones()).unwrap_or(0))
            .sum()
    }
}

/// Engine grid-coordinate projection for a live scene object position.
///
/// Cell indices map through the pinned `0x141c28610` scale; multiplying
/// by 16 produces the `+0xd4`/`+0xd0` high-cell and low-subcell format
/// consumed by the `0x141c29720` bitmap indexing.
#[must_use]
pub fn pinned_particulate_scene_grid_coordinate(position: [f32; 3]) -> [i32; 2] {
    let scale = WMO_MPVD_WEATHER_GRID_SCALE * 16.0;
    [
        ((WMO_MPVD_WEATHER_GRID_ORIGIN - position[0]) * scale) as i32,
        ((WMO_MPVD_WEATHER_GRID_ORIGIN - position[1]) * scale) as i32,
    ]
}

/// Return the enabled render branches from raw root flags bits `2..4`.
#[must_use]
pub const fn pinned_particulate_render_branches(flags: u32) -> [bool; 3] {
    [
        flags & WMO_MPVD_RENDER_FLAG_LIST_A != 0,
        flags & WMO_MPVD_RENDER_FLAG_LIST_B != 0,
        flags & WMO_MPVD_RENDER_FLAG_LIST_C != 0,
    ]
}

fn pinned_bounds_contains(
    volume_min: [f32; 3],
    volume_max: [f32; 3],
    object_min: [f32; 3],
    object_max: [f32; 3],
) -> bool {
    (0..3).all(|axis| object_min[axis] >= volume_min[axis] && object_max[axis] <= volume_max[axis])
}

/// Pinned `0x141c28c40`/`0x141c29720` scene-object selection.
///
/// List A requires raw flag bit `2` and object flag `0x200`; list B
/// requires raw flag bit `3` and object flags `0x18000`; both use the
/// `±64000` expanded Z bounds and mark/consume one grid bit. List C
/// requires raw flag bit `4` and uses the unexpanded volume bounds
/// without bitmap marking.
#[allow(clippy::too_many_arguments)]
pub fn pinned_particulate_select_scene_object(
    volume_flags: u32,
    volume_bounds_min: [f32; 3],
    volume_bounds_max: [f32; 3],
    object_bounds_min: [f32; 3],
    object_bounds_max: [f32; 3],
    object_flags: u32,
    object_grid_coord: [i32; 2],
    bitmap: &mut WmoParticulateGridBitmap,
    list: WmoParticulateSceneList,
) -> bool {
    let (selection_min, selection_max, flag_required, object_flag) = match list {
        WmoParticulateSceneList::A => (
            [
                volume_bounds_min[0],
                volume_bounds_min[1],
                -WMO_MPVD_SCENE_Z_BOUND,
            ],
            [
                volume_bounds_max[0],
                volume_bounds_max[1],
                WMO_MPVD_SCENE_Z_BOUND,
            ],
            WMO_MPVD_RENDER_FLAG_LIST_A,
            object_flags & WMO_MPVD_SCENE_OBJECT_FLAG_A != 0,
        ),
        WmoParticulateSceneList::B => (
            [
                volume_bounds_min[0],
                volume_bounds_min[1],
                -WMO_MPVD_SCENE_Z_BOUND,
            ],
            [
                volume_bounds_max[0],
                volume_bounds_max[1],
                WMO_MPVD_SCENE_Z_BOUND,
            ],
            WMO_MPVD_RENDER_FLAG_LIST_B,
            object_flags & WMO_MPVD_SCENE_OBJECT_FLAG_B_MASK == WMO_MPVD_SCENE_OBJECT_FLAG_B_MASK,
        ),
        WmoParticulateSceneList::C => (
            volume_bounds_min,
            volume_bounds_max,
            WMO_MPVD_RENDER_FLAG_LIST_C,
            true,
        ),
    };
    if volume_flags & flag_required == 0 || !object_flag {
        return false;
    }
    if !pinned_bounds_contains(
        selection_min,
        selection_max,
        object_bounds_min,
        object_bounds_max,
    ) {
        return false;
    }
    match list {
        WmoParticulateSceneList::A | WmoParticulateSceneList::B => {
            if bitmap.test_grid_coord(object_grid_coord[0], object_grid_coord[1]) {
                return false;
            }
            bitmap.mark_grid_coord(object_grid_coord[0], object_grid_coord[1])
        }
        WmoParticulateSceneList::C => true,
    }
}

/// MT19937-64 state used by the pinned scene-animation draw path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoSceneAnimationRng {
    pub state: [u64; WMO_MPVD_SCENE_ANIMATION_RNG_WORDS],
    pub index: u32,
}

impl WmoSceneAnimationRng {
    /// Build the standard MT19937-64 state from a seed and twist once.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        let mut state = [0u64; WMO_MPVD_SCENE_ANIMATION_RNG_WORDS];
        state[0] = seed;
        for index in 1..WMO_MPVD_SCENE_ANIMATION_RNG_WORDS {
            let previous = state[index - 1];
            state[index] = 6_364_136_223_846_793_005u64
                .wrapping_mul(previous ^ (previous >> 62))
                .wrapping_add(index as u64);
        }
        let mut rng = Self { state, index: 0 };
        rng.twist();
        rng
    }

    /// Build from an explicit already-twisted state and next-word index.
    #[must_use]
    pub fn from_state(state: [u64; WMO_MPVD_SCENE_ANIMATION_RNG_WORDS], index: u32) -> Self {
        Self { state, index }
    }

    /// Pinned MT19937-64 refill (`0x141c15fd0`).
    pub fn twist(&mut self) {
        let upper = WMO_MPVD_SCENE_ANIMATION_RNG_UPPER_MASK;
        let magic = WMO_MPVD_SCENE_ANIMATION_RNG_TWIST;
        let words = WMO_MPVD_SCENE_ANIMATION_RNG_WORDS;
        let middle = WMO_MPVD_SCENE_ANIMATION_RNG_MIDDLE;
        for i in 0..middle {
            let next = self.state[i + 1];
            let word = self.state[i];
            let x = ((next ^ word) & upper) ^ next;
            let mixed = (x >> 1) ^ if x & 1 != 0 { magic } else { 0 };
            self.state[i] = self.state[i + middle] ^ mixed;
        }
        for i in middle..(words - 1) {
            let next = self.state[i + 1];
            let word = self.state[i];
            let x = ((next ^ word) & upper) ^ next;
            let mixed = (x >> 1) ^ if x & 1 != 0 { magic } else { 0 };
            self.state[i] = self.state[i - middle] ^ mixed;
        }
        let first = self.state[0];
        let last = self.state[words - 1];
        let x = ((first ^ last) & upper) ^ first;
        let mixed = (x >> 1) ^ if x & 1 != 0 { magic } else { 0 };
        self.state[words - 1] = self.state[words - 1 - middle] ^ mixed;
        self.index = 0;
    }

    /// Draw one 23-bit random integer (`0x141c1411f..0x141c14165`).
    #[must_use]
    pub fn next_random_raw(&mut self) -> u32 {
        if self.index >= WMO_MPVD_SCENE_ANIMATION_RNG_WORDS as u32 {
            self.twist();
        }
        let mut y = self.state[self.index as usize];
        self.index += 1;
        y ^= (y >> 29) & 0x5555_5555_5555_5555;
        y ^= (y << 17) & 0x71d6_7fff_eda6_0000;
        y ^= (y << 37) & 0xfff7_eee0_0000_0000;
        y ^= y >> 43;
        (y & 0x7f_ffff) as u32
    }
}

/// Per-group runtime scene-animation record (`runtime + 0x12b0`).
#[derive(Debug, Clone, PartialEq)]
pub struct WmoParticulateGroupAnimationState {
    /// Active latch at record `+0x00`.
    pub active: bool,
    /// Accumulated time at record `+0x04`.
    pub time: f32,
    /// Interpolated output at record `+0x08`.
    pub value: f32,
    /// Previous random target at record `+0x0c`.
    pub previous_target: f32,
    /// Current random target at record `+0x10`.
    pub target: f32,
    /// Current key index at record `+0x14`.
    pub key_index: u32,
    /// Key/state count at record `+0x18`.
    pub key_count: u32,
}

impl Default for WmoParticulateGroupAnimationState {
    fn default() -> Self {
        Self {
            active: false,
            time: 0.0,
            value: 1.0,
            previous_target: 0.0,
            target: 0.0,
            key_index: 0,
            key_count: 0,
        }
    }
}

impl WmoParticulateGroupAnimationState {
    /// Pinned initialization from `0x141c10f50`.
    pub fn initialize(
        &mut self,
        keys: &[WmoSceneAnimationKey],
        active: bool,
        state_count: u32,
        rng: &mut WmoSceneAnimationRng,
    ) {
        if !active || state_count < 3 || keys.len() < 2 {
            self.active = false;
            self.value = 1.0;
            self.key_count = 0;
            return;
        }
        if self.active && self.key_count == state_count {
            return;
        }
        self.previous_target = scene_animation_sample(keys[0], rng.next_random_raw());
        self.target = scene_animation_sample(keys[1], rng.next_random_raw());
        self.active = true;
        self.time = 0.0;
        self.key_index = 0;
        self.key_count = state_count;
    }

    /// Apply one `0x141c13fe0` group animation step and return the output.
    #[allow(clippy::cast_precision_loss)]
    pub fn update(
        &mut self,
        keys: &[WmoSceneAnimationKey],
        dt: f32,
        rng: &mut WmoSceneAnimationRng,
    ) -> f32 {
        if !self.active || self.key_count < 2 || keys.len() < self.key_count as usize {
            return self.value;
        }
        self.time += dt;
        let next_index = self.key_index + 1;
        let next_time = keys
            .get(next_index as usize)
            .map_or(f32::INFINITY, |key| key.time);
        if self.time >= next_time {
            let divisor = self.key_count - 1;
            self.key_index = if divisor == 0 {
                0
            } else {
                next_index % divisor
            };
            if self.key_index == 0 {
                self.time -= keys[(self.key_count - 1) as usize].time;
            }
            self.previous_target = self.target;
            let key = keys[(self.key_index + 1) as usize];
            self.target = scene_animation_sample(key, rng.next_random_raw());
        }
        let index = self.key_index as usize;
        let Some(first) = keys.get(index) else {
            return self.value;
        };
        let Some(second) = keys.get(index + 1) else {
            return self.value;
        };
        let (minimum, maximum) = if second.time < first.time {
            (second.time, first.time)
        } else {
            (first.time, second.time)
        };
        let clamped = self.time.max(minimum).min(maximum);
        let denominator = maximum - minimum;
        let fraction = (clamped - minimum) / denominator;
        let output = ((fraction * (self.target - self.previous_target)) + self.previous_target)
            .clamp(0.0, 1.0);
        self.value = output;
        output
    }
}

#[must_use]
fn scene_animation_sample(key: WmoSceneAnimationKey, raw: u32) -> f32 {
    let raw_float = raw as f32;
    ((raw_float * (key.value_a - key.value_b)) * WMO_MPVD_SCENE_ANIMATION_RANDOM_SCALE)
        + key.value_b
}

/// Invert a row-major 4x4 matrix for the pinned scene visibility transform.
#[allow(
    clippy::needless_range_loop,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]
fn pinned_scene_matrix4_inverse(matrix: &WmoMatrix4) -> Option<WmoMatrix4> {
    let mut augmented = [[0.0f64; 8]; 4];
    for row in 0..4 {
        for column in 0..4 {
            augmented[row][column] = f64::from(matrix[row][column]);
        }
        augmented[row][4 + row] = 1.0;
    }
    for column in 0..4 {
        let mut pivot = column;
        let mut best = augmented[column][column].abs();
        for row in (column + 1)..4 {
            let candidate = augmented[row][column].abs();
            if candidate > best {
                best = candidate;
                pivot = row;
            }
        }
        if best < 1.0e-12 {
            return None;
        }
        if pivot != column {
            augmented.swap(pivot, column);
        }
        let divisor = augmented[column][column];
        for entry in 0..8 {
            augmented[column][entry] /= divisor;
        }
        for row in 0..4 {
            if row == column {
                continue;
            }
            let factor = augmented[row][column];
            if factor != 0.0 {
                for entry in 0..8 {
                    augmented[row][entry] -= factor * augmented[column][entry];
                }
            }
        }
    }
    let mut result = [[0.0f32; 4]; 4];
    for row in 0..4 {
        for column in 0..4 {
            result[row][column] = augmented[row][4 + column] as f32;
        }
    }
    Some(result)
}

/// Pinned visibility/fade factor update (`0x141c13c70`).
///
/// `view_projection` is the row-major matrix at `runtime + 0x1108`; the
/// function inverts it, clamps the point in clip space to `[-1, 1]^3`,
/// maps the clamped point back, and computes a linear fade over
/// `100 * sqrt(max(avg_group_extent, 0.5))`. `scene_flags`, `state_id`,
/// `parent_code`, and `dt` apply the pinned post-fade adjustments.
#[must_use]
pub fn pinned_scene_visibility_fade(
    view_projection: WmoMatrix4,
    point: [f32; 3],
    group_extents: &[[f32; 2]],
    scene_flags: u32,
    state_id: u32,
    parent_code: Option<u32>,
    dt: f32,
) -> f32 {
    let Some(inverse) = pinned_scene_matrix4_inverse(&view_projection) else {
        return 1.0;
    };
    let clip = [
        point[0] * inverse[0][0]
            + point[1] * inverse[1][0]
            + point[2] * inverse[2][0]
            + inverse[3][0],
        point[0] * inverse[0][1]
            + point[1] * inverse[1][1]
            + point[2] * inverse[2][1]
            + inverse[3][1],
        point[0] * inverse[0][2]
            + point[1] * inverse[1][2]
            + point[2] * inverse[2][2]
            + inverse[3][2],
        point[0] * inverse[0][3]
            + point[1] * inverse[1][3]
            + point[2] * inverse[2][3]
            + inverse[3][3],
    ];
    let clamped = [
        clip[0].clamp(-1.0, 1.0),
        clip[1].clamp(-1.0, 1.0),
        clip[2].clamp(-1.0, 1.0),
        clip[3],
    ];
    let world = [
        clamped[0] * view_projection[0][0]
            + clamped[1] * view_projection[1][0]
            + clamped[2] * view_projection[2][0]
            + clamped[3] * view_projection[3][0],
        clamped[0] * view_projection[0][1]
            + clamped[1] * view_projection[1][1]
            + clamped[2] * view_projection[2][1]
            + clamped[3] * view_projection[3][1],
        clamped[0] * view_projection[0][2]
            + clamped[1] * view_projection[1][2]
            + clamped[2] * view_projection[2][2]
            + clamped[3] * view_projection[3][2],
    ];
    let dx = point[0] - world[0];
    let dy = point[1] - world[1];
    let dz = point[2] - world[2];
    let distance_sq = dx * dx + dy * dy + dz * dz;
    let mut factor = if distance_sq <= WMO_MPVD_SCENE_FADE_EPSILON_SQ {
        1.0
    } else {
        let mut max_extent = 0.0f32;
        for extent in group_extents {
            let average = (extent[0] + extent[1]) * 0.5;
            if average > max_extent {
                max_extent = average;
            }
        }
        let radius = max_extent.max(WMO_MPVD_SCENE_FADE_MIN_RADIUS);
        let limit = radius.sqrt() * WMO_MPVD_SCENE_FADE_DISTANCE_SCALE;
        ((limit - distance_sq.sqrt()) / limit).clamp(0.0, 1.0)
    };
    if state_id == 4 && matches!(parent_code, Some(0x222 | 0x225)) {
        let scale = (dt * WMO_MPVD_SCENE_FADE_STEP_SCALE).min(1.0);
        factor *= 1.0 - scale;
    }
    if scene_flags & WMO_MPVD_SCENE_FLAG_FADE_ADJUST != 0 {
        let step = if state_id == 2 {
            WMO_MPVD_SCENE_FADE_STATE2_SCALE
        } else {
            WMO_MPVD_SCENE_FADE_STEP_SCALE
        };
        let scale = (dt * step).min(1.0);
        factor *= 1.0 - scale;
    }
    factor
}

/// Pinned scene-object model draw-path constants (`0x141c29c60`).
pub const WMO_MPVD_SCENE_OBJECT_PARENT_PTR_OFFSET: usize = 0x18;
/// Parent/scene matrix row-0 offset (`+0xe8..+0x118` in `0x141c29c60`).
pub const WMO_MPVD_SCENE_OBJECT_SCENE_MATRIX_OFFSET: usize = 0xe8;
/// Model-instance index byte at `+0x1e0`.
pub const WMO_MPVD_MODEL_INSTANCE_INDEX_OFFSET: usize = 0x1e0;
/// Model-instance sub-index byte at `+0x1e1`.
pub const WMO_MPVD_MODEL_INSTANCE_SUB_INDEX_OFFSET: usize = 0x1e1;
/// Model-instance handle pointer at `+0x1b8`.
pub const WMO_MPVD_MODEL_INSTANCE_HANDLE_PTR_OFFSET: usize = 0x1b8;
/// Model-instance material pointer at `+0x1c0`.
pub const WMO_MPVD_MODEL_INSTANCE_MATERIAL_PTR_OFFSET: usize = 0x1c0;
/// Model-instance batch array pointer at `+0xc0`.
pub const WMO_MPVD_MODEL_INSTANCE_BATCH_PTR_OFFSET: usize = 0xc0;
/// Model-instance batch count at `+0x1a4`.
pub const WMO_MPVD_MODEL_INSTANCE_BATCH_COUNT_OFFSET: usize = 0x1a4;
/// Pinned batch-array header before the first record (`0xc` bytes).
pub const WMO_MPVD_MODEL_BATCH_HEADER_SIZE: usize = 0x0c;
/// Pinned model batch record stride (`0x18` bytes).
pub const WMO_MPVD_MODEL_BATCH_STRIDE: usize = 0x18;
/// Batch dword passed in `r9d` to renderer vtable `+0x1b0`.
pub const WMO_MPVD_MODEL_BATCH_DWORD_OFFSET: usize = 0x00;
/// Batch word passed in `edx` to renderer vtable `+0x1b0`.
pub const WMO_MPVD_MODEL_BATCH_WORD_OFFSET: usize = 0x04;
/// Full 24-byte record field offsets relative to the record base
/// (`raw + index * 0x18`). The `batch_dword`/`batch_word` view above
/// starts at record base `+0x0c`.
pub const WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET: usize = 0x0c;
pub const WMO_MPVD_MODEL_BATCH_COUNT_OFFSET: usize = 0x10;
pub const WMO_MPVD_MODEL_BATCH_MIN_INDEX_OFFSET: usize = 0x12;
pub const WMO_MPVD_MODEL_BATCH_MAX_INDEX_OFFSET: usize = 0x14;
pub const WMO_MPVD_MODEL_BATCH_FLAGS_OFFSET: usize = 0x16;
pub const WMO_MPVD_MODEL_BATCH_MATERIAL_OFFSET: usize = 0x17;
pub const WMO_MPVD_MODEL_BATCH_MATERIAL_WORD_OFFSET: usize = 0x0a;
/// Identity matrices written after the `+0x1c8` palette call (`8 * 16`).
pub const WMO_MPVD_MODEL_PALETTE_MATRICES: usize = 8;
/// Renderer vtable slot used after resolving the model handle (`0xb0`).
pub const WMO_MPVD_RENDERER_SLOT_MODEL_SELECT: usize = 0xb0;
/// Renderer vtable slot binding the instance material/sub-index (`0x188`).
pub const WMO_MPVD_RENDERER_SLOT_MODEL_BIND: usize = 0x188;
/// Renderer vtable slot submitting the model descriptor (`0x180`).
pub const WMO_MPVD_RENDERER_SLOT_MODEL_SUBMIT: usize = 0x180;
/// Renderer vtable slot acquiring the matrix palette (`0x1c8`).
pub const WMO_MPVD_RENDERER_SLOT_PALETTE_ACQUIRE: usize = 0x1c8;
/// Renderer vtable slot committing the palette (`0x1d0`).
pub const WMO_MPVD_RENDERER_SLOT_PALETTE_COMMIT: usize = 0x1d0;
/// Renderer vtable slot drawing one model batch (`0x1b0`).
pub const WMO_MPVD_RENDERER_SLOT_BATCH_DRAW: usize = 0x1b0;
/// `r9d` argument passed to the palette acquire slot (`0x80`).
pub const WMO_MPVD_RENDERER_PALETTE_RANGE: u32 = 0x80;
/// Stack argument passed to the palette acquire slot (`-1`).
pub const WMO_MPVD_RENDERER_PALETTE_INDEX: i32 = -1;

/// One decoded pinned scene-object model batch record (`0x141c29ed0`).
///
/// The 24-byte record has the `MOBA`/`MOPB` layout: bounding boxes at
/// `+0x00..+0x0b`, start index at `+0x0c`, count at `+0x10`, min/max
/// vertex indices at `+0x12/+0x14`, flags at `+0x16`, and material id
/// at `+0x17`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoSceneObjectModelBatch {
    /// Start index at record `+0x0c`, passed in `r9d` to vtable `+0x1b0`.
    pub batch_dword: u32,
    /// Index count at record `+0x10`, passed in `edx` to vtable `+0x1b0`.
    pub batch_word: u16,
    /// Bounding box minimum `i16` triplet at record `+0x00..+0x06`.
    pub bounding_box_min: [i16; 3],
    /// Bounding box maximum `i16` triplet at record `+0x06..+0x0c`;
    /// `bounding_box_max[2]` overlaps the flag-`0x02` material word.
    pub bounding_box_max: [i16; 3],
    /// Minimum vertex index at record `+0x12`.
    pub min_index: u16,
    /// Maximum vertex index at record `+0x14`.
    pub max_index: u16,
    /// Batch flags at record `+0x16`.
    pub flags: u8,
    /// Material id byte at record `+0x17` (used when flag `0x02` is clear).
    pub material_id: u8,
}

impl WmoSceneObjectModelBatch {
    /// Material id selected by the pinned batch rule: flag `0x02` uses
    /// the `u16` at `+0x0a`, otherwise byte `+0x17`.
    #[must_use]
    pub fn pinned_material_id(&self) -> u32 {
        if self.flags & 0x02 != 0 {
            u32::from(self.bounding_box_max[2] as u16)
        } else {
            u32::from(self.material_id)
        }
    }

    /// Minimum vertex index with the flag-`0x04` high byte at record
    /// byte `0x00`.
    #[must_use]
    pub fn pinned_min_index(&self) -> u32 {
        let low = u32::from(self.min_index);
        if self.flags & 0x04 != 0 {
            low | (u32::from((self.bounding_box_min[0] as u16) & 0x00FF) << 16)
        } else {
            low
        }
    }

    /// Maximum vertex index with the flag-`0x04` high byte at record
    /// byte `0x01`.
    #[must_use]
    pub fn pinned_max_index(&self) -> u32 {
        let low = u32::from(self.max_index);
        if self.flags & 0x04 != 0 {
            low | (u32::from((self.bounding_box_min[0] as u16) >> 8) << 16)
        } else {
            low
        }
    }
}

/// Ordered renderer/helper call represented by `0x141c29c60`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoSceneObjectDrawCall {
    /// `0x141c28550` resolves the model handle from the index byte.
    ResolveModelHandle { model_index: u8 },
    /// Renderer vtable `+0xb0` with the resolved model handle.
    SelectModel { model_index: u8 },
    /// Renderer vtable `+0x188` with material state and sub-index.
    BindModel { sub_index: u8 },
    /// Renderer vtable `+0x180` with the model descriptor.
    SubmitModel {
        model_index: u8,
        material_state: u32,
    },
    /// Store `input * scene` into the pinned model matrix (`0x1448dd8e0`).
    StoreModelMatrix,
    /// Renderer vtable `+0x1c8` palette acquire.
    AcquirePalette,
    /// Write identity 4x4 matrices into the returned palette.
    FillIdentityPalette { matrix_count: usize },
    /// Renderer vtable `+0x1d0` palette commit.
    CommitPalette,
    /// Renderer vtable `+0x1b0` batch draw.
    DrawBatch { batch_word: u16, batch_dword: u32 },
}

/// Typed plan reconstructed from `0x141c29c60`.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoSceneObjectDrawPlan {
    pub model_index: u8,
    pub sub_index: u8,
    pub material_state: u32,
    /// Pinned row-vector model matrix `input * scene`.
    pub model_matrix: WmoMatrix4,
    /// Number of identity 4x4 matrices written after palette acquire.
    pub palette_identity_matrices: usize,
    pub batches: Vec<WmoSceneObjectModelBatch>,
    pub calls: Vec<WmoSceneObjectDrawCall>,
    /// Typed model/material/submit binding attached to the draw plan.
    pub binding: WmoSceneObjectModelPlanBinding,
}

/// Decode the pinned model-instance 24-byte batch stream.
///
/// `raw` points at `[instance+0xc0]`. Record `index` starts at byte
/// `index * 0x18`; its `start_index`/`count` fields are at
/// `header(0x0c) + batch_dword/batch_word` offsets inside the record,
/// matching the view consumed by `0x141c29ed0`. The result is clamped to
/// complete 24-byte records available in `raw`.
#[must_use]
pub fn pinned_scene_object_model_batches(
    raw: &[u8],
    count: usize,
) -> Vec<WmoSceneObjectModelBatch> {
    let mut batches = Vec::new();
    for index in 0..count {
        let Some(record_base) = index.checked_mul(WMO_MPVD_MODEL_BATCH_STRIDE) else {
            break;
        };
        let Some(record_end) = record_base.checked_add(WMO_MPVD_MODEL_BATCH_STRIDE) else {
            break;
        };
        if record_end > raw.len() {
            break;
        }
        let read_i16 = |offset: usize| -> i16 {
            i16::from_le_bytes([raw[record_base + offset], raw[record_base + offset + 1]])
        };
        let read_u16 = |offset: usize| -> u16 {
            u16::from_le_bytes([raw[record_base + offset], raw[record_base + offset + 1]])
        };
        let dword = u32::from_le_bytes([
            raw[record_base + WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET],
            raw[record_base + WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET + 1],
            raw[record_base + WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET + 2],
            raw[record_base + WMO_MPVD_MODEL_BATCH_START_INDEX_OFFSET + 3],
        ]);
        batches.push(WmoSceneObjectModelBatch {
            batch_dword: dword,
            batch_word: read_u16(WMO_MPVD_MODEL_BATCH_COUNT_OFFSET),
            bounding_box_min: [read_i16(0), read_i16(2), read_i16(4)],
            bounding_box_max: [read_i16(6), read_i16(8), read_i16(10)],
            min_index: read_u16(WMO_MPVD_MODEL_BATCH_MIN_INDEX_OFFSET),
            max_index: read_u16(WMO_MPVD_MODEL_BATCH_MAX_INDEX_OFFSET),
            flags: raw[record_base + WMO_MPVD_MODEL_BATCH_FLAGS_OFFSET],
            material_id: raw[record_base + WMO_MPVD_MODEL_BATCH_MATERIAL_OFFSET],
        });
    }
    batches
}

/// Pinned scene-object model matrix product (`input * scene`).
///
/// `0x141c29cc1..0x141c29e36` loads the 4x4 scene matrix rows at
/// `[object+0x18]+0xe8..+0x118` and multiplies the caller matrix rows by
/// them in row-vector order.
#[must_use]
pub fn pinned_scene_object_model_matrix(input: WmoMatrix4, scene: WmoMatrix4) -> WmoMatrix4 {
    pinned_matrix_multiply(&input, &scene)
}

/// Build the typed render plan and vtable call order for `0x141c29c60`.
#[must_use]
pub fn pinned_scene_object_draw_plan(
    model_index: u8,
    sub_index: u8,
    material_state: u32,
    input_matrix: WmoMatrix4,
    scene_matrix: WmoMatrix4,
    batches: &[WmoSceneObjectModelBatch],
) -> WmoSceneObjectDrawPlan {
    pinned_scene_object_draw_plan_with_model_binding(
        model_index,
        sub_index,
        material_state,
        input_matrix,
        scene_matrix,
        batches,
        WmoSceneObjectModelPlanBinding::Unspecified,
    )
}

/// Build the draw plan with an attached typed model/material/submit
/// binding (`0x141bd2eb0` bind+submit or `0x141bd2f50` submit-only).
#[must_use]
pub fn pinned_scene_object_draw_plan_with_model_binding(
    model_index: u8,
    sub_index: u8,
    material_state: u32,
    input_matrix: WmoMatrix4,
    scene_matrix: WmoMatrix4,
    batches: &[WmoSceneObjectModelBatch],
    binding: WmoSceneObjectModelPlanBinding,
) -> WmoSceneObjectDrawPlan {
    let mut calls = vec![
        WmoSceneObjectDrawCall::ResolveModelHandle { model_index },
        WmoSceneObjectDrawCall::SelectModel { model_index },
    ];
    if !matches!(binding, WmoSceneObjectModelPlanBinding::SubmitOnly(_)) {
        calls.push(WmoSceneObjectDrawCall::BindModel { sub_index });
    }
    calls.extend([
        WmoSceneObjectDrawCall::SubmitModel {
            model_index,
            material_state,
        },
        WmoSceneObjectDrawCall::StoreModelMatrix,
        WmoSceneObjectDrawCall::AcquirePalette,
        WmoSceneObjectDrawCall::FillIdentityPalette {
            matrix_count: WMO_MPVD_MODEL_PALETTE_MATRICES,
        },
        WmoSceneObjectDrawCall::CommitPalette,
    ]);
    for batch in batches {
        calls.push(WmoSceneObjectDrawCall::DrawBatch {
            batch_word: batch.batch_word,
            batch_dword: batch.batch_dword,
        });
    }
    WmoSceneObjectDrawPlan {
        model_index,
        sub_index,
        material_state,
        model_matrix: pinned_scene_object_model_matrix(input_matrix, scene_matrix),
        palette_identity_matrices: WMO_MPVD_MODEL_PALETTE_MATRICES,
        batches: batches.to_vec(),
        calls,
        binding,
    }
}

/// Pinned `0x141c28610`/`0x141c287f0` weather-record state for a volume.
///
/// The record is created only when raw flags contain any of `0x1c` and
/// at least one group has flag `0x40`. Grid counts come from the
/// `0x141c114a0` bounds with look direction `[1, 0, 0]`;
/// [`pinned_particulate_wind_direction`] supplies the stored direction.
#[must_use]
pub fn pinned_particulate_weather_record(
    volume: &WmoParticulateVolume,
    placement: WmoMatrix4,
) -> Option<WmoParticulateWeatherRecord> {
    if volume.flags & WMO_MPVD_ROOT_WEATHER_RECORD_MASK == 0
        || !volume
            .groups
            .iter()
            .any(|group| group.flags & WMO_MPVD_GROUP_FLAG_DIRECTION_SOURCE != 0)
    {
        return None;
    }
    let (bounds_min, bounds_max) =
        pinned_particulate_volume_bounds_with_placement(volume, [1.0, 0.0, 0.0], placement);
    let grid_index = |coordinate: f32| -> i32 {
        ((WMO_MPVD_WEATHER_GRID_ORIGIN - coordinate) * WMO_MPVD_WEATHER_GRID_SCALE) as i32
    };
    let grid_min = [grid_index(bounds_max[0]), grid_index(bounds_max[1])];
    let grid_counts = [
        grid_index(bounds_min[0]) - grid_min[0] + 1,
        grid_index(bounds_min[1]) - grid_min[1] + 1,
    ];
    let (bitmap_words, bitmap_bytes) = if grid_counts[0] > 0 && grid_counts[1] > 0 {
        let words = (grid_counts[0] as usize)
            .saturating_mul(grid_counts[1] as usize)
            .saturating_mul(WMO_MPVD_WEATHER_GRID_WORDS_PER_CELL);
        (words, words.saturating_mul(2))
    } else {
        (0, 0)
    };
    let dx = bounds_max[0] - bounds_min[0];
    let dy = bounds_max[1] - bounds_min[1];
    let particle_capacity = ((dx.max(dy) * 2.0) as i32).clamp(
        WMO_MPVD_WEATHER_PARTICLE_MIN as i32,
        WMO_MPVD_WEATHER_PARTICLE_MAX as i32,
    ) as u32;
    Some(WmoParticulateWeatherRecord {
        grid_min,
        grid_counts,
        bitmap_words,
        bitmap_bytes,
        particle_capacity,
        reset_ticks: WMO_MPVD_WEATHER_RESET_TICKS,
        default_direction: [1.0, 0.0, 0.0],
        default_scale: [1.0, 1.0, 1.0],
        default_flags: [1, 1, 1],
    })
}

/// Pinned `0x141c114a0` particulate-volume bounds with the given parent
/// placement matrix.
///
/// Static volumes (`flags & 1`) transform the unit box `[-1,1]^3` by
/// [`pinned_particulate_static_transform`]; non-static volumes use the
/// raw position, optional group-0 look-direction offset, and symmetric
/// group-size half extent.
#[must_use]
pub fn pinned_particulate_volume_bounds_with_placement(
    volume: &WmoParticulateVolume,
    look_direction: [f32; 3],
    placement: WmoMatrix4,
) -> ([f32; 3], [f32; 3]) {
    if volume.flags & WMO_MPVD_FLAG_STATIC != 0 {
        let matrix = pinned_particulate_static_transform(volume, placement);
        return pinned_transform_unit_box(&matrix);
    }
    let mut center = volume.position;
    if let Some(first) = volume.groups.first()
        && first.flags & 0x02 != 0
    {
        let offset = first.group_size * 0.5;
        for axis in 0..3 {
            center[axis] += look_direction[axis] * offset;
        }
    }
    let half = pinned_particulate_volume_half_extent(volume);
    (
        [center[0] - half, center[1] - half, center[2] - half],
        [center[0] + half, center[1] + half, center[2] + half],
    )
}

/// Pinned `0x141c114a0` particulate-volume bounds for the non-static
/// (`flags & 1 == 0`) raw-record path.
///
/// When group 0 has flag bit `0x02`, the group size times `0.5` is added
/// along `look_direction` before the symmetric half-extent box is built.
#[must_use]
pub fn pinned_particulate_volume_bounds(
    volume: &WmoParticulateVolume,
    look_direction: [f32; 3],
) -> ([f32; 3], [f32; 3]) {
    pinned_particulate_volume_bounds_with_placement(
        volume,
        look_direction,
        pinned_identity_matrix(),
    )
}

/// Which volume table produced an ambient-volume sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmoAmbientVolumeSource {
    /// `MAVR` -> `MAVD` ambient volume.
    Mavd,
    /// `MBVR` -> `MBVD` six-plane box volume.
    Mbvd,
}

/// One ambient volume sample accumulated for the camera position.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoAmbientVolumeSample {
    pub source: WmoAmbientVolumeSource,
    /// Index in the group `MAVR`/`MBVR` reference list.
    pub reference_index: usize,
    /// Index into the root `MAVD`/`MBVD` array.
    pub volume_index: usize,
    pub filter_id: u16,
    pub weight: f32,
    pub color1: [u8; 4],
    pub color2: [u8; 4],
    pub color3: [u8; 4],
    pub use_secondary: bool,
}

/// Aggregated result of the pinned `MAVR`/`MBVR` ambient-volume loop.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WmoAmbientVolumeBlend {
    pub samples: Vec<WmoAmbientVolumeSample>,
    pub weight_sum: f32,
    pub color1_sum: [f32; 3],
    pub color2_sum: [f32; 3],
    pub color3_sum: [f32; 3],
    pub color1_blend: Option<[f32; 3]>,
    pub color2_blend: Option<[f32; 3]>,
    pub color3_blend: Option<[f32; 3]>,
    pub out_of_range_refs: usize,
    pub filtered_refs: usize,
}

fn bgra_rgb(color: [u8; 4]) -> [f32; 3] {
    [
        f32::from(color[2]) / 255.0,
        f32::from(color[1]) / 255.0,
        f32::from(color[0]) / 255.0,
    ]
}

fn mavd_weight(volume: &MavdEntry, eye_local: [f32; 3]) -> Option<f32> {
    let delta = [
        volume.position[0] - eye_local[0],
        volume.position[1] - eye_local[1],
        volume.position[2] - eye_local[2],
    ];
    let distance = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if !distance.is_finite() || distance >= volume.end {
        return None;
    }
    let clamped = distance.min(volume.end);
    if clamped < volume.start {
        return Some(1.0);
    }
    let span = volume.end - volume.start;
    if span <= 0.0 {
        return None;
    }
    Some((1.0 - (clamped - volume.start) / span).clamp(0.0, 1.0))
}

fn mbvd_weight(volume: &MbvdEntry, eye_local: [f32; 3]) -> Option<f32> {
    // Pinned `0x141BAFE28` initializes the running minimum to FLT_MAX;
    // it is not capped at 1.0. A minimum above `end` gives full weight.
    let mut minimum = f32::MAX;
    for plane in &volume.planes {
        let value =
            eye_local[0] * plane[0] + eye_local[1] * plane[1] + eye_local[2] * plane[2] + plane[3];
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        minimum = minimum.min(value);
    }
    if minimum <= 0.0 {
        return None;
    }
    if minimum > volume.end {
        Some(1.0)
    } else if volume.end > 0.0 {
        Some(minimum / volume.end)
    } else {
        Some(1.0)
    }
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn accumulate_volume(
    source: WmoAmbientVolumeSource,
    reference_index: usize,
    volume_index: usize,
    filter_id: u16,
    weight: f32,
    color1: [u8; 4],
    color2: [u8; 4],
    color3: [u8; 4],
    use_secondary: bool,
    blend: &mut WmoAmbientVolumeBlend,
) {
    if weight <= 0.0 || !weight.is_finite() {
        return;
    }
    let c1 = bgra_rgb(color1);
    let (c2, c3) = if use_secondary {
        (bgra_rgb(color2), bgra_rgb(color3))
    } else {
        (c1, c1)
    };
    for channel in 0..3 {
        blend.color1_sum[channel] += c1[channel] * weight;
        blend.color2_sum[channel] += c2[channel] * weight;
        blend.color3_sum[channel] += c3[channel] * weight;
    }
    blend.weight_sum += weight;
    blend.samples.push(WmoAmbientVolumeSample {
        source,
        reference_index,
        volume_index,
        filter_id,
        weight,
        color1,
        color2,
        color3,
        use_secondary,
    });
}

/// Evaluate the pinned group ambient/box volume loops for one camera
/// position and scene mask.
///
/// `MAVR` references are resolved as indices into `mavd` and `MBVR`
/// references into `mbvd`. Out-of-range references are counted and
/// skipped rather than reading past the root arrays. `MFED` filter ids use
/// the pinned `scene + 0x1f0` mask test.
#[must_use]
pub fn pinned_evaluate_ambient_volumes(
    mavd: &[MavdEntry],
    mbvd: &[MbvdEntry],
    mavr_refs: &[u16],
    mbvr_refs: &[u16],
    eye_local: [f32; 3],
    scene_mask: &[u64],
) -> WmoAmbientVolumeBlend {
    let mut blend = WmoAmbientVolumeBlend::default();
    for (reference_index, &reference) in mavr_refs.iter().enumerate() {
        let Some(volume) = mavd.get(usize::from(reference)) else {
            blend.out_of_range_refs += 1;
            continue;
        };
        if !pinned_scene_filter_allows(volume.filter_id, scene_mask) {
            blend.filtered_refs += 1;
            continue;
        }
        let Some(weight) = mavd_weight(volume, eye_local) else {
            continue;
        };
        accumulate_volume(
            WmoAmbientVolumeSource::Mavd,
            reference_index,
            usize::from(reference),
            volume.filter_id,
            weight,
            volume.color1,
            volume.color2,
            volume.color3,
            volume.flags & 1 != 0,
            &mut blend,
        );
    }
    for (reference_index, &reference) in mbvr_refs.iter().enumerate() {
        let Some(volume) = mbvd.get(usize::from(reference)) else {
            blend.out_of_range_refs += 1;
            continue;
        };
        if !pinned_scene_filter_allows(volume.filter_id, scene_mask) {
            blend.filtered_refs += 1;
            continue;
        }
        let Some(weight) = mbvd_weight(volume, eye_local) else {
            continue;
        };
        accumulate_volume(
            WmoAmbientVolumeSource::Mbvd,
            reference_index,
            usize::from(reference),
            volume.filter_id,
            weight,
            volume.color1,
            volume.color2,
            volume.color3,
            volume.flags & 1 != 0,
            &mut blend,
        );
    }
    if blend.weight_sum > 0.0 {
        let inv = 1.0 / blend.weight_sum;
        blend.color1_blend = Some([
            blend.color1_sum[0] * inv,
            blend.color1_sum[1] * inv,
            blend.color1_sum[2] * inv,
        ]);
        blend.color2_blend = Some([
            blend.color2_sum[0] * inv,
            blend.color2_sum[1] * inv,
            blend.color2_sum[2] * inv,
        ]);
        blend.color3_blend = Some([
            blend.color3_sum[0] * inv,
            blend.color3_sum[1] * inv,
            blend.color3_sum[2] * inv,
        ]);
    }
    blend
}

/// Result of the pinned ambient-volume color accumulation and packer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoAmbientPackedColorResult {
    /// Final three BGRA packed colors written to view `+0x320..+0x32b`.
    pub packed_colors: [[u8; 4]; 3],
    /// Packed colors after volume accumulation/fallback but before base blend.
    pub computed_colors: [[u8; 4]; 3],
    /// Base three BGRA colors supplied by the caller (`[+0x264..+0x26c]`).
    pub base_colors: [[u8; 4]; 3],
    /// `0x141b64d90` weight byte (0 = computed, 255 = base).
    pub base_blend_weight: u8,
    /// Weight filled from base colors when `weight_sum < 1.0` (else 0).
    pub fallback_weight: f32,
    /// Final divisor `max(weight_sum, 1.0)`.
    pub divisor: f32,
}

/// Pinned `0x141b64d90` per-channel 8-bit color lerp.
///
/// `weight == 0` leaves the destination unchanged. `weight == 255` copies
/// RGB from the target. Intermediate weights use
/// `dst + ((target - dst) * weight >> 8)` per channel and preserve the
/// destination alpha byte.
#[must_use]
pub fn pinned_pack_color_lerp_bgra(dst: [u8; 4], weight: u8, target: [u8; 4]) -> [u8; 4] {
    if weight == 0 {
        return dst;
    }
    if weight == 255 {
        return [target[0], target[1], target[2], dst[3]];
    }
    let mut out = dst;
    let weight = i32::from(weight);
    for channel in 0..3 {
        let delta = i32::from(target[channel]) - i32::from(dst[channel]);
        let step = (delta * weight) >> 8;
        out[channel] = dst[channel].wrapping_add(step as u8);
    }
    out
}

/// Pinned `0x141bb0304..0x141bb034c` base blend weight.
///
/// A valid selected group contributes minimum portal distance (or
/// infinity when no portal is found); an invalid group uses distance 0.
/// The byte is `trunc(clamp((10 - distance) * 0.1, 0, 1) * 255)`.
#[must_use]
pub fn pinned_ambient_base_blend_weight(portal_distance: Option<f32>, has_valid_group: bool) -> u8 {
    let distance = if has_valid_group {
        portal_distance.unwrap_or(f32::MAX)
    } else {
        0.0
    };
    let scaled = (10.0 - distance) * 0.1;
    let clamped = if scaled.is_nan() || scaled < 0.0 {
        0.0
    } else if scaled > 1.0 {
        1.0
    } else {
        scaled
    };
    (clamped * 255.0) as u8
}

fn pack_ambient_color_bytes(blue: f32, green: f32, red: f32) -> [u8; 4] {
    let channel = |value: f32| -> u8 {
        if value.is_nan() {
            return 0;
        }
        let clamped = value.clamp(0.0, 1.0);
        (clamped * 255.0) as u8
    };
    [channel(blue), channel(green), channel(red), 255]
}

/// Exact pinned ambient-volume secondary/tertiary accumulation, fallback
/// fill, and `0x141b64d90` packer.
///
/// Colors are BGRA bytes. `base_colors` are the three input packed colors
/// used both for the `weight_sum < 1.0` fallback and as the target of the
/// final base blend. `has_valid_group` controls the no-group base weight.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn pinned_evaluate_ambient_packed_colors(
    mavd: &[MavdEntry],
    mbvd: &[MbvdEntry],
    mavr_refs: &[u16],
    mbvr_refs: &[u16],
    eye_local: [f32; 3],
    scene_mask: &[u64],
    base_colors: [[u8; 4]; 3],
    portal_distance: Option<f32>,
    has_valid_group: bool,
) -> WmoAmbientPackedColorResult {
    let blend =
        pinned_evaluate_ambient_volumes(mavd, mbvd, mavr_refs, mbvr_refs, eye_local, scene_mask);
    let mut accum = [[0.0f32; 3]; 3];
    let mut weight_sum = 0.0f32;
    for sample in &blend.samples {
        let weight = sample.weight;
        if !weight.is_finite() || weight <= 0.0 {
            continue;
        }
        weight_sum += weight;
        let colors = if sample.use_secondary {
            [sample.color1, sample.color2, sample.color3]
        } else {
            [sample.color1, sample.color1, sample.color1]
        };
        for color_index in 0..3 {
            for channel in 0..3 {
                accum[color_index][channel] +=
                    f32::from(colors[color_index][channel]) / 255.0 * weight;
            }
        }
    }
    let (fallback_weight, divisor) = if weight_sum < 1.0 {
        let fallback = 1.0 - weight_sum;
        for color_index in 0..3 {
            for channel in 0..3 {
                accum[color_index][channel] +=
                    f32::from(base_colors[color_index][channel]) / 255.0 * fallback;
            }
        }
        (fallback, 1.0)
    } else {
        (0.0, weight_sum)
    };
    let mut computed_colors = [[0u8; 4]; 3];
    for color_index in 0..3 {
        computed_colors[color_index] = pack_ambient_color_bytes(
            accum[color_index][0] / divisor,
            accum[color_index][1] / divisor,
            accum[color_index][2] / divisor,
        );
    }
    let base_blend_weight = pinned_ambient_base_blend_weight(portal_distance, has_valid_group);
    let mut packed_colors = [[0u8; 4]; 3];
    for color_index in 0..3 {
        packed_colors[color_index] = pinned_pack_color_lerp_bgra(
            computed_colors[color_index],
            base_blend_weight,
            base_colors[color_index],
        );
    }
    WmoAmbientPackedColorResult {
        packed_colors,
        computed_colors,
        base_colors,
        base_blend_weight,
        fallback_weight,
        divisor,
    }
}

/// Effective group fog reference list used by `0x141bb3020`.
///
/// A non-empty `MFVR` list overrides the four `MOGP` fog IDs; zero ids are
/// skipped in both paths.
#[must_use]
pub fn pinned_group_fog_refs(mfvr_refs: &[u16], mogp_fog_ids: [u8; 4]) -> Vec<u16> {
    if !mfvr_refs.is_empty() {
        mfvr_refs.iter().copied().filter(|&id| id != 0).collect()
    } else {
        mogp_fog_ids
            .into_iter()
            .filter(|&id| id != 0)
            .map(u16::from)
            .collect()
    }
}

/// Resolve `u16` group volume references against a root volume count.
/// Returns the valid in-range indices in reference order and the number of
/// out-of-range references.
#[must_use]
pub fn pinned_resolve_volume_refs(refs: &[u16], volume_count: usize) -> (Vec<usize>, usize) {
    let mut valid = Vec::new();
    let mut out_of_range = 0usize;
    for &reference in refs {
        let index = usize::from(reference);
        if index < volume_count {
            valid.push(index);
        } else {
            out_of_range += 1;
        }
    }
    (valid, out_of_range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mavd() -> MavdEntry {
        MavdEntry {
            position: [0.0, 0.0, 0.0],
            start: 2.0,
            end: 6.0,
            color1: [10, 20, 30, 255],
            color2: [40, 50, 60, 255],
            color3: [70, 80, 90, 255],
            flags: 1,
            filter_id: 3,
            reserved: [0; 10],
        }
    }

    fn mbvd() -> MbvdEntry {
        let mut planes = [[0.0f32; 4]; 6];
        planes[0] = [1.0, 0.0, 0.0, 4.0];
        planes[1] = [-1.0, 0.0, 0.0, 4.0];
        planes[2] = [0.0, 1.0, 0.0, 4.0];
        planes[3] = [0.0, -1.0, 0.0, 4.0];
        planes[4] = [0.0, 0.0, 1.0, 4.0];
        planes[5] = [0.0, 0.0, -1.0, 4.0];
        MbvdEntry {
            planes,
            end: 2.0,
            color1: [100, 110, 120, 255],
            color2: [130, 140, 150, 255],
            color3: [160, 170, 180, 255],
            flags: 0,
            filter_id: 0,
            reserved: [0; 10],
        }
    }

    #[test]
    fn scene_filter_zero_and_bit_words_follow_pinned_mask() {
        assert!(pinned_scene_filter_allows(0, &[]));
        assert!(!pinned_scene_filter_allows(1, &[]));
        assert!(!pinned_scene_filter_allows(3, &[0b10]));
        assert!(pinned_scene_filter_allows(3, &[0b1000]));
        assert!(pinned_scene_filter_allows(66, &[0, 0b100]));
        assert!(!pinned_scene_filter_allows(66, &[0b1]));
    }

    #[test]
    fn ambient_and_box_volumes_accumulate_pinned_weights_and_colors() {
        let mavd = mavd();
        let mbvd = mbvd();
        // MAVD: eye at x=0 is inside start radius => weight 1; filter id 3 set.
        // MBVD: pinned running minimum starts at FLT_MAX; min=4.0 > end 2
        // => full weight 1.0 (not capped at 1.0).
        let blend = pinned_evaluate_ambient_volumes(
            std::slice::from_ref(&mavd),
            std::slice::from_ref(&mbvd),
            &[0, 5],
            &[0, 7],
            [0.0, 0.0, 0.0],
            &[1 << 3],
        );
        assert_eq!(blend.samples.len(), 2);
        assert_eq!(blend.out_of_range_refs, 2);
        assert_eq!(blend.filtered_refs, 0);
        assert_eq!(blend.weight_sum, 2.0);
        assert_eq!(blend.samples[0].weight, 1.0);
        assert_eq!(blend.samples[0].source, WmoAmbientVolumeSource::Mavd);
        assert!(blend.samples[0].use_secondary);
        assert_eq!(blend.samples[1].source, WmoAmbientVolumeSource::Mbvd);
        assert_eq!(blend.samples[1].weight, 1.0);
        assert!(!blend.samples[1].use_secondary);
        let expected_c1 = [
            (30.0 / 255.0 + 120.0 / 255.0) / 2.0,
            (20.0 / 255.0 + 110.0 / 255.0) / 2.0,
            (10.0 / 255.0 + 100.0 / 255.0) / 2.0,
        ];
        let blend1 = blend.color1_blend.expect("blend");
        for (actual, expected) in blend1.iter().zip(expected_c1) {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert_ne!(blend.color2_blend, blend.color3_blend);
    }

    #[test]
    fn ambient_falloff_filter_and_box_plane_gate_match_consumers() {
        let mut mavd = mavd();
        mavd.start = 2.0;
        mavd.end = 6.0;
        // At x=-4: distance 4 between start/end => weight 1-(4-2)/4=0.5.
        let blend = pinned_evaluate_ambient_volumes(
            std::slice::from_ref(&mavd),
            &[],
            &[0],
            &[],
            [-4.0, 0.0, 0.0],
            &[1 << 3],
        );
        assert_eq!(blend.samples.len(), 1);
        assert!((blend.samples[0].weight - 0.5).abs() < 1e-6);
        let filtered = pinned_evaluate_ambient_volumes(
            std::slice::from_ref(&mavd),
            &[],
            &[0],
            &[],
            [0.0, 0.0, 0.0],
            &[],
        );
        assert_eq!(filtered.samples.len(), 0);
        assert_eq!(filtered.filtered_refs, 1);

        let mut mbvd = mbvd();
        mbvd.end = 4.0;
        let boxed = pinned_evaluate_ambient_volumes(
            &[],
            std::slice::from_ref(&mbvd),
            &[],
            &[0],
            [1.0, 0.0, 0.0],
            &[],
        );
        assert_eq!(boxed.samples.len(), 1);
        assert!(
            (boxed.samples[0].weight - 0.75).abs() < 1e-6,
            "weight={}",
            boxed.samples[0].weight
        );
        let outside = pinned_evaluate_ambient_volumes(
            &[],
            std::slice::from_ref(&mbvd),
            &[],
            &[0],
            [5.0, 0.0, 0.0],
            &[],
        );
        assert!(outside.samples.is_empty());
    }

    #[test]
    fn fog_refs_mfvr_override_and_mpvr_reference_resolution() {
        assert_eq!(pinned_group_fog_refs(&[], [2, 0, 7, 1]), vec![2, 7, 1]);
        assert_eq!(pinned_group_fog_refs(&[0, 9, 4], [2, 0, 7, 1]), vec![9, 4]);
        assert_eq!(pinned_resolve_volume_refs(&[0, 1, 4], 3), (vec![0, 1], 1));
        let _ = WMO_MFBR_CONSUMER_PRESENT;
    }

    #[allow(clippy::too_many_arguments)]
    fn raw_mpvd(
        flags: u32,
        mode: u32,
        position: [f32; 3],
        size: [f32; 3],
        rotation: [f32; 3],
        groups: &[(u32, [f32; 3], f32)],
    ) -> Vec<u8> {
        let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
        raw[0..4].copy_from_slice(&flags.to_le_bytes());
        raw[4..8].copy_from_slice(&mode.to_le_bytes());
        for (offset, values) in [
            (0x08usize, position),
            (WMO_MPVD_SIZE_OFFSET, size),
            (WMO_MPVD_ROTATION_OFFSET, rotation),
        ] {
            for (index, value) in values.into_iter().enumerate() {
                let start = offset + index * 4;
                raw[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        raw[WMO_MPVD_GROUP_COUNT_OFFSET..WMO_MPVD_GROUP_COUNT_OFFSET + 4]
            .copy_from_slice(&(groups.len() as u32).to_le_bytes());
        for (index, (group_flags, direction, group_size)) in groups.iter().enumerate() {
            let base = WMO_MPVD_HEADER_SIZE + index * WMO_MPVD_GROUP_SIZE;
            raw[base..base + 4].copy_from_slice(&group_flags.to_le_bytes());
            for (axis, value) in direction.iter().enumerate() {
                let start = base + WMO_MPVD_GROUP_DIRECTION_OFFSET + axis * 4;
                raw[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
            raw[base + 0x2e0..base + 0x2e4].copy_from_slice(&group_size.to_le_bytes());
        }
        raw
    }

    #[test]
    fn decodes_mpvd_header_groups_and_resolves_mpvr_selections() {
        let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
        raw[0] = 0x0c;
        raw[4..8].copy_from_slice(&1u32.to_le_bytes());
        raw[0x08..0x0c].copy_from_slice(&1.5f32.to_le_bytes());
        raw[0x0c..0x10].copy_from_slice(&(-2.0f32).to_le_bytes());
        raw[0x10..0x14].copy_from_slice(&3.25f32.to_le_bytes());
        raw[WMO_MPVD_SIZE_OFFSET..WMO_MPVD_SIZE_OFFSET + 4].copy_from_slice(&4.0f32.to_le_bytes());
        raw[WMO_MPVD_SIZE_OFFSET + 4..WMO_MPVD_SIZE_OFFSET + 8]
            .copy_from_slice(&2.0f32.to_le_bytes());
        raw[WMO_MPVD_SIZE_OFFSET + 8..WMO_MPVD_SIZE_OFFSET + 12]
            .copy_from_slice(&6.0f32.to_le_bytes());
        raw[WMO_MPVD_ROTATION_OFFSET..WMO_MPVD_ROTATION_OFFSET + 4]
            .copy_from_slice(&0.25f32.to_le_bytes());
        raw[WMO_MPVD_ROTATION_OFFSET + 4..WMO_MPVD_ROTATION_OFFSET + 8]
            .copy_from_slice(&(-0.5f32).to_le_bytes());
        raw[WMO_MPVD_ROTATION_OFFSET + 8..WMO_MPVD_ROTATION_OFFSET + 12]
            .copy_from_slice(&1.0f32.to_le_bytes());
        raw[WMO_MPVD_GROUP_COUNT_OFFSET..WMO_MPVD_GROUP_COUNT_OFFSET + 4]
            .copy_from_slice(&2u32.to_le_bytes());
        let group0 = WMO_MPVD_HEADER_SIZE;
        raw[group0..group0 + 4].copy_from_slice(&0x40u32.to_le_bytes());
        raw[group0 + 0x04..group0 + 0x08].copy_from_slice(&777u32.to_le_bytes());
        raw[group0 + 0x1fc..group0 + 0x200].copy_from_slice(&1.25f32.to_le_bytes());
        raw[group0 + 0x268..group0 + 0x26c].copy_from_slice(&4u32.to_le_bytes());
        raw[group0 + 0x2e0..group0 + 0x2e4].copy_from_slice(&2.0f32.to_le_bytes());
        for (axis, value) in [0.25f32, -0.5, 0.75].into_iter().enumerate() {
            let start = group0 + WMO_MPVD_GROUP_DIRECTION_OFFSET + axis * 4;
            raw[start..start + 4].copy_from_slice(&value.to_le_bytes());
        }
        let group1 = group0 + WMO_MPVD_GROUP_SIZE;
        raw[group1..group1 + 4].copy_from_slice(&0x01u32.to_le_bytes());
        raw[group1 + 0x04..group1 + 0x08].copy_from_slice(&0u32.to_le_bytes());
        raw[group1 + 0x1fc..group1 + 0x200].copy_from_slice(&0.25f32.to_le_bytes());
        raw[group1 + 0x268..group1 + 0x26c].copy_from_slice(&3u32.to_le_bytes());
        raw[group1 + 0x2e0..group1 + 0x2e4].copy_from_slice(&4.0f32.to_le_bytes());
        let entry = MpvdEntry { raw: raw.clone() };
        let volume = entry.pinned_particulate_volume().expect("decoded MPVD");
        assert_eq!(volume.flags, 0x0c);
        assert_eq!(volume.direction_mode, 1);
        assert_eq!(volume.position, [1.5, -2.0, 3.25]);
        assert_eq!(volume.size, [4.0, 2.0, 6.0]);
        assert_eq!(volume.rotation, [0.25, -0.5, 1.0]);
        assert_eq!(volume.declared_group_count, 2);
        assert_eq!(volume.groups.len(), 2);
        assert_eq!(volume.groups[0].flags, 0x40);
        assert_eq!(volume.groups[0].resource_word, 777);
        assert_eq!(volume.groups[0].update_speed, 1.25);
        assert_eq!(volume.groups[0].state_count, 4);
        assert_eq!(volume.groups[0].group_size, 2.0);
        assert_eq!(volume.groups[0].direction, [0.25, -0.5, 0.75]);
        assert_eq!(volume.groups[1].resource_word, 0);

        let mut raw_inactive = raw;
        raw_inactive[group0 + 0x04..group0 + 0x08].copy_from_slice(&0u32.to_le_bytes());
        let entries = vec![entry, MpvdEntry { raw: raw_inactive }];
        let (selections, invalid) = pinned_resolve_particulate_volumes(&entries, &[0, 2, 1]);
        assert_eq!(invalid, 1);
        assert_eq!(selections.len(), 2);
        assert_eq!(selections[0].volume_index, 0);
        assert_eq!(selections[0].reference_index, 0);
        assert!(selections[0].active);
        assert_eq!(selections[0].active_group_count, 1);
        assert_eq!(selections[1].volume_index, 1);
        assert_eq!(selections[1].reference_index, 2);
        assert!(!selections[1].active);

        let half = pinned_particulate_volume_half_extent(&volume);
        assert!((half - 2.0 * 3.0f32.sqrt()).abs() < 1.0e-5);
        let (min, max) = pinned_particulate_volume_bounds(&volume, [0.0, 0.0, 0.0]);
        assert_eq!(min, [1.5 - half, -2.0 - half, 3.25 - half]);
        assert_eq!(max, [1.5 + half, -2.0 + half, 3.25 + half]);
        let (min_look, _) = pinned_particulate_volume_bounds(&volume, [0.0, 0.0, 1.0]);
        assert!((min_look[2] - (3.25 - half)).abs() < 1.0e-5);
        let mut shifted = volume.clone();
        shifted.groups[0].flags |= 0x02;
        let (min_shift, _) = pinned_particulate_volume_bounds(&shifted, [0.0, 0.0, 1.0]);
        assert!((min_shift[2] - (3.25 - half + 1.0)).abs() < 1.0e-5);
    }

    #[test]
    fn static_particulate_volume_uses_pinned_transform_branch() {
        let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
        raw[0] = WMO_MPVD_FLAG_STATIC as u8;
        raw[0x08..0x0c].copy_from_slice(&1.0f32.to_le_bytes());
        raw[0x0c..0x10].copy_from_slice(&2.0f32.to_le_bytes());
        raw[0x10..0x14].copy_from_slice(&3.0f32.to_le_bytes());
        for (offset, value) in [(0x14, 4.0f32), (0x18, 2.0), (0x1c, 6.0)] {
            raw[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        raw[WMO_MPVD_GROUP_COUNT_OFFSET..WMO_MPVD_GROUP_COUNT_OFFSET + 4]
            .copy_from_slice(&1u32.to_le_bytes());
        let group0 = WMO_MPVD_HEADER_SIZE;
        raw[group0..group0 + 4].copy_from_slice(&0x02u32.to_le_bytes());
        raw[group0 + 0x2e0..group0 + 0x2e4].copy_from_slice(&2.0f32.to_le_bytes());
        let volume = MpvdEntry { raw }
            .pinned_particulate_volume()
            .expect("decoded static MPVD");
        assert_eq!(volume.flags & WMO_MPVD_FLAG_STATIC, 1);

        let (min, max) = pinned_particulate_volume_bounds(&volume, [0.0, 0.0, 1.0]);
        for axis in 0..3 {
            let expected_half = [2.0, 1.0, 3.0][axis];
            let expected_center = [1.0, 2.0, 3.0][axis];
            assert!((min[axis] - (expected_center - expected_half)).abs() < 1e-5);
            assert!((max[axis] - (expected_center + expected_half)).abs() < 1e-5);
        }

        // 90 degrees around Z rotates the local X size into world Y.
        let mut rotated = volume.clone();
        rotated.rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
        let (min, max) = pinned_particulate_volume_bounds(&rotated, [0.0; 3]);
        let half = [
            (max[0] - min[0]) * 0.5,
            (max[1] - min[1]) * 0.5,
            (max[2] - min[2]) * 0.5,
        ];
        assert!((half[0] - 1.0).abs() < 1e-5);
        assert!((half[1] - 2.0).abs() < 1e-5);
        assert!((half[2] - 3.0).abs() < 1e-5);

        // Parent placement composes on the right (S * R * T * placement).
        let mut placement = pinned_identity_matrix();
        placement[3][0] = 10.0;
        let (min, max) =
            pinned_particulate_volume_bounds_with_placement(&volume, [0.0; 3], placement);
        assert!((min[0] - 9.0).abs() < 1e-5);
        assert!((max[0] - 13.0).abs() < 1e-5);

        // Zero size uses the identity scale and still transforms the unit box.
        let mut zero_size = volume.clone();
        zero_size.size = [0.0; 3];
        zero_size.position = [0.0; 3];
        zero_size.rotation = [0.0; 3];
        let (min, max) = pinned_particulate_volume_bounds(&zero_size, [0.0; 3]);
        assert_eq!(min, [-1.0, -1.0, -1.0]);
        assert_eq!(max, [1.0, 1.0, 1.0]);
    }

    #[test]
    fn particulate_wind_direction_matches_pinned_aggregation() {
        let raw = raw_mpvd(
            0x04,
            0,
            [0.0; 3],
            [2.0; 3],
            [0.0; 3],
            &[(0x40, [0.0, 3.0, 4.0], 1.0), (0x00, [9.0, 9.0, 9.0], 1.0)],
        );
        let volume = MpvdEntry { raw }
            .pinned_particulate_volume()
            .expect("decoded MPVD");
        let placement = [
            [0.0, 1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let direction = pinned_particulate_wind_direction(&volume, placement, [0.0; 3]);
        assert!((direction[0] - 0.6).abs() < 1e-6);
        assert!((direction[1]).abs() < 1e-6);
        assert!((direction[2] - 0.8).abs() < 1e-6);

        let direct = MpvdEntry {
            raw: raw_mpvd(
                0x04,
                1,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[(0x40, [0.0, 3.0, 4.0], 1.0)],
            ),
        };
        let volume = direct.pinned_particulate_volume().expect("decoded MPVD");
        let direction = pinned_particulate_wind_direction(&volume, placement, [0.0; 3]);
        assert!((direction[1] - 0.6).abs() < 1e-6);
        assert!((direction[2] - 0.8).abs() < 1e-6);

        let stop = MpvdEntry {
            raw: raw_mpvd(
                0x04,
                1,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[
                    (0x40, [1.0, 0.0, 0.0], 1.0),
                    (0x1040, [9.0, 0.0, 0.0], 1.0),
                    (0x40, [0.0, 1.0, 0.0], 1.0),
                ],
            ),
        };
        let volume = stop.pinned_particulate_volume().expect("decoded MPVD");
        assert_eq!(
            pinned_particulate_wind_direction(&volume, placement, [0.0; 3]),
            [1.0, 0.0, 0.0]
        );

        let zero = MpvdEntry {
            raw: raw_mpvd(
                0x04,
                2,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[(0x40, [1.0, 0.0, 0.0], 1.0)],
            ),
        };
        let volume = zero.pinned_particulate_volume().expect("decoded MPVD");
        assert_eq!(
            pinned_particulate_wind_direction(&volume, placement, [0.0; 3]),
            [0.0, 0.0, -1.0]
        );

        let linked = MpvdEntry {
            raw: raw_mpvd(
                0x04,
                1,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[
                    (0x40, [0.0, 3.0, 4.0], 1.0),
                    (0x4000, [0.0; 3], 1.0),
                    (0x10000, [0.0; 3], 1.0),
                ],
            ),
        };
        let volume = linked.pinned_particulate_volume().expect("decoded MPVD");
        let direction = pinned_particulate_wind_direction(&volume, placement, [0.0, -6.0, -8.0]);
        assert!((direction[0]).abs() < 1e-6);
        assert!((direction[1] + 0.6).abs() < 1e-6);
        assert!((direction[2] + 0.8).abs() < 1e-6);
    }

    #[test]
    fn particulate_weather_record_matches_creation_gate_and_grid() {
        let static_volume = MpvdEntry {
            raw: raw_mpvd(
                0x05,
                0,
                [10.0, 20.0, 30.0],
                [2.0, 4.0, 6.0],
                [0.0; 3],
                &[(0x40, [0.0, 1.0, 0.0], 1.0)],
            ),
        };
        let volume = static_volume
            .pinned_particulate_volume()
            .expect("decoded MPVD");
        let placement = pinned_identity_matrix();
        let record =
            pinned_particulate_weather_record(&volume, placement).expect("weather record created");
        assert_eq!(record.grid_min, [31, 31]);
        assert_eq!(record.grid_counts, [1, 1]);
        assert_eq!(record.bitmap_words, 16);
        assert_eq!(record.bitmap_bytes, 32);
        assert_eq!(record.particle_capacity, 16);
        assert_eq!(record.reset_ticks, 0x78);
        assert_eq!(record.default_direction, [1.0, 0.0, 0.0]);
        assert_eq!(record.default_scale, [1.0, 1.0, 1.0]);
        assert_eq!(record.default_flags, [1, 1, 1]);

        let large_volume = MpvdEntry {
            raw: raw_mpvd(
                0x09,
                0,
                [10.0, 20.0, 30.0],
                [600.0, 600.0, 10.0],
                [0.0; 3],
                &[(0x40, [0.0, 1.0, 0.0], 1.0)],
            ),
        };
        let volume = large_volume
            .pinned_particulate_volume()
            .expect("decoded MPVD");
        let record =
            pinned_particulate_weather_record(&volume, placement).expect("weather record created");
        assert_eq!(record.grid_counts, [2, 2]);
        assert_eq!(record.bitmap_words, 64);
        assert_eq!(record.bitmap_bytes, 128);
        assert_eq!(record.particle_capacity, 512);

        let no_gate = MpvdEntry {
            raw: raw_mpvd(
                0x01,
                0,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[(0x40, [0.0, 1.0, 0.0], 1.0)],
            ),
        };
        let volume = no_gate.pinned_particulate_volume().expect("decoded MPVD");
        assert!(pinned_particulate_weather_record(&volume, placement).is_none());

        let no_group_gate = MpvdEntry {
            raw: raw_mpvd(
                0x04,
                0,
                [0.0; 3],
                [2.0; 3],
                [0.0; 3],
                &[(0x00, [0.0, 1.0, 0.0], 1.0)],
            ),
        };
        let volume = no_group_gate
            .pinned_particulate_volume()
            .expect("decoded MPVD");
        assert!(pinned_particulate_weather_record(&volume, placement).is_none());
    }

    #[test]
    fn particulate_update_state_matches_target_timer_and_group_smoothing() {
        let mut state = WmoParticulateUpdateState::new(2, 2.0);
        assert_eq!(state.fade_limit, 1.0);
        let delta = state.update(0.016, true, &[0.0, 1.0], [0.0; 3], 0.016);
        assert!(state.active);
        assert_eq!(state.fade_time, 1.0);
        assert_eq!(state.aux_timer, 5.0);
        assert_eq!(delta, [0.0; 3]);
        assert_eq!(state.aux_current, [0.0; 3]);
        assert_eq!(state.group_offsets, [[0.0; 3], [0.0; 3]]);

        state.aux_target = [1.0, 2.0, 3.0];
        state.update(0.016, true, &[0.0, 1.0], [10.0, 0.0, 0.0], 0.016);
        for (actual, expected) in state.aux_current.iter().zip([0.016, 0.032, 0.048]) {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert!((state.aux_timer - 4.984).abs() < 1e-5);
        assert_eq!(state.group_offsets[0], [10.0, 0.0, 0.0]);
        let expected_smoothed = 10.0 * 0.016 * 10.0;
        assert!((state.group_offsets[1][0] - expected_smoothed).abs() < 1e-5);

        state.aux_timer = 0.01;
        let before = state.aux_current;
        let expected_previous = [
            before[0] + (state.aux_target[0] - before[0]) * 0.016,
            before[1] + (state.aux_target[1] - before[1]) * 0.016,
            before[2] + (state.aux_target[2] - before[2]) * 0.016,
        ];
        state.update(0.016, true, &[0.0, 1.0], [10.0, 0.0, 0.0], 0.016);
        assert_eq!(state.aux_current, state.aux_target);
        for (actual, expected) in state.aux_previous.iter().zip(expected_previous) {
            assert!((actual - expected).abs() < 1e-6);
        }
        assert_eq!(state.aux_timer, 5.0);
        assert!(state.grid_reset_due(0x78));
        assert!(!state.grid_reset_due(0x77));
        state.update(0.016, false, &[0.0, 1.0], [10.0, 0.0, 0.0], 0.016);
        assert_eq!(state.fade_time, 0.0);
    }

    #[test]
    fn particulate_grid_bitmap_matches_scene_cell_indexing() {
        let volume = MpvdEntry {
            raw: raw_mpvd(
                0x09,
                0,
                [10.0, 20.0, 30.0],
                [600.0, 600.0, 10.0],
                [0.0; 3],
                &[(0x40, [0.0, 1.0, 0.0], 1.0)],
            ),
        }
        .pinned_particulate_volume()
        .expect("decoded MPVD");
        let record = pinned_particulate_weather_record(&volume, pinned_identity_matrix())
            .expect("weather record");
        let mut bitmap = WmoParticulateGridBitmap::new(&record);
        assert_eq!(bitmap.words.len(), 64);
        let x0 = (record.grid_min[0] << 4) + 3;
        let y0 = (record.grid_min[1] << 4) + 7;
        let x1 = ((record.grid_min[0] + 1) << 4) + 5;
        let y1 = ((record.grid_min[1] + 1) << 4) + 2;
        assert!(bitmap.mark_grid_coord(x0, y0));
        assert!(bitmap.mark_grid_coord(x1, y1));
        assert!(bitmap.test_grid_coord(x0, y0));
        assert!(bitmap.test_grid_coord(x1, y1));
        assert!(!bitmap.test_grid_coord(x0, y1));
        assert_eq!(bitmap.occupied_bits(), 2);
        assert!(!bitmap.mark_grid_coord((record.grid_min[0] << 4) - 1, y0));
        assert!(!bitmap.mark_grid_coord((record.grid_min[0] + record.grid_counts[0]) << 4, y0));
        bitmap.reset();
        assert_eq!(bitmap.occupied_bits(), 0);
        assert!(!bitmap.test_grid_coord(x0, y0));
    }

    #[test]
    fn particulate_scene_object_selection_matches_render_branches() {
        let volume = MpvdEntry {
            raw: raw_mpvd(
                0x05,
                0,
                [10.0, 20.0, 30.0],
                [600.0, 600.0, 10.0],
                [0.0; 3],
                &[(0x40, [0.0, 1.0, 0.0], 1.0)],
            ),
        }
        .pinned_particulate_volume()
        .expect("decoded MPVD");
        let record = pinned_particulate_weather_record(&volume, pinned_identity_matrix())
            .expect("weather record");
        let mut bitmap = WmoParticulateGridBitmap::new(&record);
        let bounds_min = [10.0 - 300.0, 20.0 - 300.0, 30.0 - 5.0];
        let bounds_max = [10.0 + 300.0, 20.0 + 300.0, 30.0 + 5.0];
        let center = [10.0, 20.0, 30.0];
        let grid_coord = pinned_particulate_scene_grid_coordinate(center);
        let object_min = [0.0, 0.0, 0.0];
        let object_max = [1.0, 1.0, 1.0];
        assert_eq!(
            pinned_particulate_render_branches(0x04),
            [true, false, false]
        );
        assert_eq!(
            pinned_particulate_render_branches(0x18),
            [false, true, true]
        );

        // List A requires flag 0x200 and marks a grid bit once.
        assert!(pinned_particulate_select_scene_object(
            0x04,
            bounds_min,
            bounds_max,
            object_min,
            object_max,
            0x200,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::A,
        ));
        assert_eq!(bitmap.occupied_bits(), 1);
        assert!(!pinned_particulate_select_scene_object(
            0x04,
            bounds_min,
            bounds_max,
            object_min,
            object_max,
            0x200,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::A,
        ));
        assert!(!pinned_particulate_select_scene_object(
            0x04,
            bounds_min,
            bounds_max,
            object_min,
            object_max,
            0x0,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::A,
        ));

        // List B requires both 0x10000 and 0x8000, and uses expanded Z.
        bitmap.reset();
        assert!(pinned_particulate_select_scene_object(
            0x08,
            bounds_min,
            bounds_max,
            object_min,
            object_max,
            0x18000,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::B,
        ));
        assert!(!pinned_particulate_select_scene_object(
            0x08,
            bounds_min,
            bounds_max,
            object_min,
            object_max,
            0x10000,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::B,
        ));

        // List C uses exact Z bounds and does not consume the bitmap.
        let outside_z = [-1.0, -1.0, 100.0];
        let outside_z_max = [1.0, 1.0, 101.0];
        assert!(!pinned_particulate_select_scene_object(
            0x10,
            bounds_min,
            bounds_max,
            outside_z,
            outside_z_max,
            0,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::C,
        ));
        let inside_min = [10.0, 20.0, 30.0];
        let inside_max = [11.0, 21.0, 31.0];
        assert!(pinned_particulate_select_scene_object(
            0x10,
            bounds_min,
            bounds_max,
            inside_min,
            inside_max,
            0,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::C,
        ));
        assert!(!pinned_particulate_select_scene_object(
            0x04,
            bounds_min,
            bounds_max,
            [-400.0, 0.0, 0.0],
            [-399.0, 1.0, 1.0],
            0x200,
            grid_coord,
            &mut bitmap,
            WmoParticulateSceneList::A,
        ));
    }

    #[test]
    fn pinned_sin_matches_fast_path_bits() {
        for (input, expected_bits) in [
            (0.0f32, 0x0000_0000u32),
            (0.15, 0x3e19_0650),
            (-0.7, 0xbf24_eb73),
            (std::f32::consts::FRAC_PI_2, 0x3f7f_ffff),
            (std::f32::consts::PI, 0xb3bb_bd2e),
            (100.0, 0xbf01_a12e),
        ] {
            let actual = pinned_sin_f32(input);
            assert_eq!(actual.to_bits(), expected_bits, "input={input}");
            assert!((actual - input.sin()).abs() < 2e-7);
        }
        let (sin, cos) = pinned_sin_cos_f32(1.0e-6);
        assert_eq!(sin, 1.0e-6);
        assert_eq!(cos, 1.0f32 - 0.5f32 * 1.0e-6f32 * 1.0e-6f32);
    }

    #[test]
    fn static_particulate_transform_matches_emulated_pinned_matrix() {
        let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
        raw[0] = WMO_MPVD_FLAG_STATIC as u8;
        for (offset, values) in [
            (0x08usize, [1.2f32, -2.3, 0.7]),
            (0x14, [2.0, 3.0, 4.0]),
            (0x20, [0.3, -0.5, 0.8]),
        ] {
            for (index, value) in values.into_iter().enumerate() {
                let start = offset + index * 4;
                raw[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let volume = MpvdEntry { raw }
            .pinned_particulate_volume()
            .expect("decoded static MPVD");
        let placement: WmoMatrix4 = pinned_identity_matrix();
        let matrix = pinned_particulate_static_transform(&volume, placement);
        for (row, expected) in matrix.iter().zip([
            [0.611_42f32, 0.629_54, 0.479_43, 0.0],
            [-1.176_04, 0.845_93, 0.389_02, 0.0],
            [-0.214_21, -1.068_9, 1.676_77, 0.0],
            [1.2, -2.3, 0.7, 1.0],
        ]) {
            for (actual, expected) in row.iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 2e-4,
                    "actual={actual} expected={expected}"
                );
            }
        }
        let expected_bounds = pinned_transform_unit_box(&matrix);
        let via_bounds =
            pinned_particulate_volume_bounds_with_placement(&volume, [0.0; 3], placement);
        assert_eq!(via_bounds, expected_bounds);
    }

    #[test]
    fn ambient_packer_lerp_matches_pinned_byte_rules() {
        let dst = [10u8, 200, 50, 255];
        let target = [220u8, 20, 180, 33];
        assert_eq!(pinned_pack_color_lerp_bgra(dst, 0, target), dst);
        assert_eq!(
            pinned_pack_color_lerp_bgra(dst, 255, target),
            [220, 20, 180, 255]
        );
        for weight in 0..=255u8 {
            let result = pinned_pack_color_lerp_bgra(dst, weight, target);
            assert_eq!(result[3], 255);
            for channel in 0..3 {
                let delta = i32::from(target[channel]) - i32::from(dst[channel]);
                let expected = if weight == 0 {
                    dst[channel]
                } else if weight == 255 {
                    target[channel]
                } else {
                    dst[channel].wrapping_add(((delta * i32::from(weight)) >> 8) as u8)
                };
                assert_eq!(
                    result[channel], expected,
                    "weight={weight} channel={channel}"
                );
            }
        }
    }

    #[test]
    fn ambient_base_blend_weight_matches_portal_thresholds() {
        assert_eq!(pinned_ambient_base_blend_weight(None, false), 255);
        assert_eq!(pinned_ambient_base_blend_weight(Some(5.0), false), 255);
        assert_eq!(pinned_ambient_base_blend_weight(None, true), 0);
        assert_eq!(pinned_ambient_base_blend_weight(Some(0.0), true), 255);
        assert_eq!(pinned_ambient_base_blend_weight(Some(5.0), true), 127);
        assert_eq!(pinned_ambient_base_blend_weight(Some(10.0), true), 0);
        assert_eq!(pinned_ambient_base_blend_weight(Some(20.0), true), 0);
        assert_eq!(pinned_ambient_base_blend_weight(Some(f32::NAN), true), 0);
    }

    #[test]
    fn ambient_packed_colors_match_secondary_tertiary_fallback_and_base_blend() {
        let mavd = mavd();
        let mbvd = mbvd();
        let base_colors = [[9u8, 19, 29, 255], [39, 49, 59, 255], [69, 79, 89, 255]];
        let result = pinned_evaluate_ambient_packed_colors(
            std::slice::from_ref(&mavd),
            std::slice::from_ref(&mbvd),
            &[0],
            &[0],
            [0.0, 0.0, 0.0],
            &[1 << 3],
            base_colors,
            None,
            true,
        );
        assert_eq!(result.divisor, 2.0);
        assert_eq!(result.fallback_weight, 0.0);
        assert_eq!(result.base_blend_weight, 0);
        assert_eq!(result.computed_colors[0], [55, 65, 75, 255]);
        assert_eq!(result.computed_colors[1], [70, 80, 90, 255]);
        assert_eq!(result.computed_colors[2], [85, 95, 105, 255]);
        assert_eq!(result.packed_colors, result.computed_colors);

        let blended = pinned_evaluate_ambient_packed_colors(
            std::slice::from_ref(&mavd),
            std::slice::from_ref(&mbvd),
            &[0],
            &[0],
            [0.0, 0.0, 0.0],
            &[1 << 3],
            base_colors,
            Some(5.0),
            true,
        );
        assert_eq!(blended.base_blend_weight, 127);
        for index in 0..3 {
            assert_eq!(
                blended.packed_colors[index],
                pinned_pack_color_lerp_bgra(
                    blended.computed_colors[index],
                    127,
                    base_colors[index]
                )
            );
        }

        // Fallback when weight sum < 1: use only half-falloff MAVD.
        let mut half = mavd;
        half.start = 2.0;
        half.end = 6.0;
        let fallback = pinned_evaluate_ambient_packed_colors(
            std::slice::from_ref(&half),
            &[],
            &[0],
            &[],
            [-4.0, 0.0, 0.0],
            &[1 << 3],
            base_colors,
            None,
            true,
        );
        assert!((fallback.divisor - 1.0).abs() < 1e-6);
        assert!((fallback.fallback_weight - 0.5).abs() < 1e-6);
        assert_eq!(fallback.computed_colors[0], [9, 19, 29, 255]);
        assert_eq!(fallback.computed_colors[1], [39, 49, 59, 255]);
        assert_eq!(fallback.computed_colors[2], [69, 79, 89, 255]);
    }

    #[test]
    fn scene_animation_rng_matches_mt19937_64_seed_and_twist() {
        let mut rng = WmoSceneAnimationRng::from_seed(4242);
        let draws: Vec<u32> = (0..8).map(|_| rng.next_random_raw()).collect();
        assert_eq!(
            draws,
            vec![
                3_731_368, 1_361_977, 4_625_140, 5_382_727, 2_677_246, 4_134_252, 1_640_500,
                7_865_469
            ]
        );
        assert_eq!(rng.index, 8);
        // Crossing the 0x138 word limit twists and resets the index.
        let mut state = [0u64; WMO_MPVD_SCENE_ANIMATION_RNG_WORDS];
        state[0] = 1;
        let mut short = WmoSceneAnimationRng::from_state(state, 0x137);
        let _ = short.next_random_raw();
        assert_eq!(short.index, 0x138);
        let _ = short.next_random_raw();
        assert_eq!(short.index, 1);
    }

    #[test]
    fn scene_animation_state_initializes_and_interpolates_pinned_keyframes() {
        let keys = [
            WmoSceneAnimationKey {
                value_a: 0.8,
                value_b: 0.2,
                time: 0.0,
            },
            WmoSceneAnimationKey {
                value_a: 0.9,
                value_b: 0.3,
                time: 0.5,
            },
            WmoSceneAnimationKey {
                value_a: 0.6,
                value_b: 0.1,
                time: 1.25,
            },
        ];
        let mut rng = WmoSceneAnimationRng::from_seed(123);
        let mut state = WmoParticulateGroupAnimationState::default();
        state.initialize(&keys, true, 3, &mut rng);
        assert!(state.active);
        assert_eq!(state.key_count, 3);
        assert_eq!(state.key_index, 0);
        assert!((state.previous_target - 0.799_345_43).abs() < 1.0e-6);
        assert!((state.target - 0.669_541_95).abs() < 1.0e-6);
        let expected = [
            0.757_808_3,
            0.716_271_2,
            0.674_734_1,
            0.566_751_5,
            0.449_276_7,
            0.331_801_9,
            0.214_327_1,
            0.141_688_6,
            0.263_341_7,
            0.384_994_8,
            0.500_246_7,
            0.519_479_7,
        ];
        for (step, wanted) in expected.into_iter().enumerate() {
            let value = state.update(&keys, 0.16, &mut rng);
            assert!(
                (value - wanted).abs() < 1.0e-5,
                "step {}: actual={value} expected={wanted}",
                step + 1
            );
        }
        assert_eq!(rng.index, 5);
        // Inactive or under-keyed groups clear their latch.
        let mut inactive = WmoParticulateGroupAnimationState::default();
        inactive.initialize(&keys, true, 2, &mut rng);
        assert!(!inactive.active);
        assert_eq!(inactive.value, 1.0);
        assert_eq!(inactive.key_count, 0);
    }

    #[test]
    #[allow(clippy::needless_range_loop)]
    fn scene_visibility_fade_matches_clamped_transform_and_adjustments() {
        let matrix = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 2.0, 0.0, 0.0],
            [0.0, 0.0, 2.0, 0.0],
            [1.0, 2.0, 3.0, 1.0],
        ];
        let inverse = pinned_scene_matrix4_inverse(&matrix).expect("invertible");
        for row in 0..4 {
            for column in 0..4 {
                let value: f32 = (0..4)
                    .map(|inner| matrix[row][inner] * inverse[inner][column])
                    .sum();
                let wanted = if row == column { 1.0 } else { 0.0 };
                assert!((value - wanted).abs() < 1.0e-5);
            }
        }
        let extents = [[2.0, 4.0], [1.0, 1.0]];
        assert_eq!(
            pinned_scene_visibility_fade(matrix, [1.0, 2.0, 3.0], &extents, 0, 0, None, 0.016),
            1.0
        );
        let expected = 1.0 - 8.0f32.sqrt() / (3.0f32.sqrt() * 100.0);
        let base =
            pinned_scene_visibility_fade(matrix, [5.0, 1.0, -1.0], &extents, 0, 0, None, 0.016);
        assert!(
            (base - expected).abs() < 1.0e-5,
            "base={base} expected={expected}"
        );
        let state4 = pinned_scene_visibility_fade(
            matrix,
            [5.0, 1.0, -1.0],
            &extents,
            0,
            4,
            Some(0x222),
            0.5,
        );
        assert!((state4 - expected * 0.95).abs() < 1.0e-5);
        let adjusted = pinned_scene_visibility_fade(
            matrix,
            [5.0, 1.0, -1.0],
            &extents,
            0x100,
            2,
            Some(0x225),
            0.5,
        );
        assert!((adjusted - expected * 0.9).abs() < 1.0e-5);
        let combined = pinned_scene_visibility_fade(
            matrix,
            [5.0, 1.0, -1.0],
            &extents,
            0x100,
            4,
            Some(0x225),
            0.5,
        );
        assert!((combined - expected * 0.95 * 0.95).abs() < 1.0e-5);
    }

    #[test]
    fn particulate_group_decodes_animation_keys_and_fade_extents() {
        let mut raw = vec![0u8; WMO_MPVD_RECORD_SIZE];
        raw[0x10ac..0x10b0].copy_from_slice(&1u32.to_le_bytes());
        let base = WMO_MPVD_HEADER_SIZE;
        raw[base + 0x268..base + 0x26c].copy_from_slice(&3u32.to_le_bytes());
        raw[base + 0x2e4..base + 0x2e8].copy_from_slice(&2.5f32.to_le_bytes());
        raw[base + 0x2e8..base + 0x2ec].copy_from_slice(&4.5f32.to_le_bytes());
        for key in 0..3usize {
            let offset = base + WMO_MPVD_SCENE_ANIMATION_KEY_OFFSET + key * 12;
            raw[offset..offset + 4].copy_from_slice(&(1.0f32 + key as f32).to_le_bytes());
            raw[offset + 4..offset + 8].copy_from_slice(&(0.25f32 * key as f32).to_le_bytes());
            raw[offset + 8..offset + 12].copy_from_slice(&(0.5f32 * key as f32).to_le_bytes());
        }
        let volume = MpvdEntry { raw }
            .pinned_particulate_volume()
            .expect("decodes");
        let group = &volume.groups[0];
        assert_eq!(group.fade_extents, [2.5, 4.5]);
        assert_eq!(group.animation_keys.len(), 3);
        assert_eq!(
            group.animation_keys[1],
            WmoSceneAnimationKey {
                value_a: 2.0,
                value_b: 0.25,
                time: 0.5,
            }
        );
    }

    #[test]
    fn scene_object_model_batches_decode_pinned_record_and_material_binding() {
        let mut raw = vec![0u8; 0x0c + 2 * 0x18 + 3];
        for (offset, value) in [
            (0usize, 0i16),
            (2, -2),
            (4, 3),
            (6, 4),
            (8, -5),
            (10, 0x0201),
        ] {
            raw[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        raw[0x0c..0x10].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        raw[0x10..0x12].copy_from_slice(&0x9abcu16.to_le_bytes());
        raw[0x12..0x14].copy_from_slice(&0x1111u16.to_le_bytes());
        raw[0x14..0x16].copy_from_slice(&0x2222u16.to_le_bytes());
        raw[0x16] = 0x06;
        raw[0x17] = 0x44;
        let second = 0x18;
        let bbox_min0 = 0x1234i16;
        raw[second..second + 2].copy_from_slice(&bbox_min0.to_le_bytes());
        raw[second + 10..second + 12].copy_from_slice(&7i16.to_le_bytes());
        raw[second + 0x0c..second + 0x10].copy_from_slice(&7u32.to_le_bytes());
        raw[second + 0x10..second + 0x12].copy_from_slice(&3u16.to_le_bytes());
        raw[second + 0x12..second + 0x14].copy_from_slice(&0x2222u16.to_le_bytes());
        raw[second + 0x14..second + 0x16].copy_from_slice(&0x3333u16.to_le_bytes());
        raw[second + 0x16] = 0x04;
        raw[second + 0x17] = 0x55;
        let decoded = pinned_scene_object_model_batches(&raw, 2);
        assert_eq!(
            decoded,
            vec![
                WmoSceneObjectModelBatch {
                    batch_dword: 0x1234_5678,
                    batch_word: 0x9abc,
                    bounding_box_min: [0, -2, 3],
                    bounding_box_max: [4, -5, 0x0201],
                    min_index: 0x1111,
                    max_index: 0x2222,
                    flags: 0x06,
                    material_id: 0x44,
                },
                WmoSceneObjectModelBatch {
                    batch_dword: 7,
                    batch_word: 3,
                    bounding_box_min: [bbox_min0, 0, 0],
                    bounding_box_max: [0, 0, 7],
                    min_index: 0x2222,
                    max_index: 0x3333,
                    flags: 0x04,
                    material_id: 0x55,
                },
            ]
        );
        assert_eq!(decoded[0].pinned_material_id(), 0x0201);
        assert_eq!(decoded[1].pinned_material_id(), 0x55);
        assert_eq!(decoded[0].pinned_min_index(), 0x1111);
        assert_eq!(decoded[0].pinned_max_index(), 0x2222);
        assert_eq!(decoded[1].pinned_min_index(), 0x34_2222);
        assert_eq!(decoded[1].pinned_max_index(), 0x12_3333);
        assert_eq!(
            pinned_scene_object_model_batches(&raw[..0x0c + 0x17], 2).len(),
            1
        );
        assert!(pinned_scene_object_model_batches(&raw[..0x0c], 4).is_empty());
        assert!(pinned_scene_object_model_batches(&raw, 0).is_empty());
    }

    #[test]
    fn scene_object_draw_plan_multiplies_input_by_scene_and_lists_pinned_calls() {
        let input = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [1.0, 2.0, 3.0, 1.0],
        ];
        let scene = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [4.0, 5.0, 6.0, 1.0],
        ];
        let matrix = pinned_scene_object_model_matrix(input, scene);
        // Row-vector input * scene: translation is scaled/translated and
        // the upper 3x3 is composed in input-then-scene order.
        assert_eq!(matrix[0], [0.0, 2.0, 0.0, 0.0]);
        assert_eq!(matrix[1], [-1.0, 0.0, 0.0, 0.0]);
        assert_eq!(matrix[2], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(matrix[3], [2.0, 6.0, 9.0, 1.0]);
        let batches = [
            WmoSceneObjectModelBatch {
                batch_dword: 11,
                batch_word: 22,
                ..WmoSceneObjectModelBatch::default()
            },
            WmoSceneObjectModelBatch {
                batch_dword: 33,
                batch_word: 44,
                ..WmoSceneObjectModelBatch::default()
            },
        ];
        let plan = pinned_scene_object_draw_plan(5, 2, 0x100, input, scene, &batches);
        assert_eq!(plan.model_index, 5);
        assert_eq!(plan.sub_index, 2);
        assert_eq!(plan.material_state, 0x100);
        assert_eq!(plan.model_matrix, matrix);
        assert_eq!(plan.palette_identity_matrices, 8);
        assert_eq!(plan.binding, WmoSceneObjectModelPlanBinding::Unspecified);
        assert_eq!(
            plan.calls,
            vec![
                WmoSceneObjectDrawCall::ResolveModelHandle { model_index: 5 },
                WmoSceneObjectDrawCall::SelectModel { model_index: 5 },
                WmoSceneObjectDrawCall::BindModel { sub_index: 2 },
                WmoSceneObjectDrawCall::SubmitModel {
                    model_index: 5,
                    material_state: 0x100,
                },
                WmoSceneObjectDrawCall::StoreModelMatrix,
                WmoSceneObjectDrawCall::AcquirePalette,
                WmoSceneObjectDrawCall::FillIdentityPalette { matrix_count: 8 },
                WmoSceneObjectDrawCall::CommitPalette,
                WmoSceneObjectDrawCall::DrawBatch {
                    batch_word: 22,
                    batch_dword: 11,
                },
                WmoSceneObjectDrawCall::DrawBatch {
                    batch_word: 44,
                    batch_dword: 33,
                },
            ]
        );
    }
}
