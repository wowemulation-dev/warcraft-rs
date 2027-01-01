//! Pinned 1.60.1/71619 `WorldMem` group-lighting state function
//! (`0x141bbe410..0x141bbebe1`, `Source/WorldClient2/WorldMem.cpp`).
//!
//! The function updates the runtime group lighting-state object in place:
//! engine render flags callbacks (`+0x48`/`+0x4c`), three ambient/light
//! vectors (`+0x8c`, `+0x98`, `+0xa4`), the sampled light color (`+0xb0`),
//! its gamma-linearized copy (`+0xc0`), and the cached light direction
//! (`+0xcc`). It consumes root `MOLT` records (`root+0x240`, count
//! `root+0x3ec`), a 4-row transform (`r8+0xe8..0x118`), an environment
//! fallback light position (`r9+0x9c..0xa4`), and group `MDAL` (`+0x1b0`).
//!
//! This module is a clean-room Rust transcription of the recovered scalar
//! algebra. It consumes typed light records; it does not execute client code.

use crate::wmo_types::WmoLight;

/// Default cached light direction written at function entry
/// (`[rdi+0xcc..0xd4]` from `0x1441c2b30`: `0xbe9dcf1b`, `0xbe9dcf1b`,
/// `0xbf666666`).
pub const WORLDMEM_DEFAULT_DIRECTION: [f32; 3] = [
    f32::from_bits(0xBE9D_CF1B),
    f32::from_bits(0xBE9D_CF1B),
    f32::from_bits(0xBF66_6666),
];

/// Direction-length squared threshold (`0x1443e1ee8` = `0x38d1b717`).
pub const WORLDMEM_DIRECTION_EPSILON_SQ: f32 = f32::from_bits(0x38D1_B717);

/// Light-channel scale (`0x1443e1ff0` = `0x3b808081`).
pub const WORLDMEM_ONE_OVER_255: f32 = f32::from_bits(0x3B80_8081);

/// Minimum HSV value enforced by the color helper (`0x1443e23f8` =
/// `0x3ee0e0e1`, `112/255`).
pub const WORLDMEM_HSV_VALUE_FLOOR: f32 = f32::from_bits(0x3EE0_E0E1);

/// Gamma exponent used when the global gamma-lighting flag bit 3 is set
/// (`0x1443e2ac4` = `0x400ccccd`).
pub const WORLDMEM_GAMMA_EXPONENT: f32 = f32::from_bits(0x400C_CCCD);

/// Internal render flag: sampled light color is initialized from the base
/// vector before light sampling (`+0x48` bit 25).
pub const WORLDMEM_FLAG_BASE_VECTOR: u32 = 0x0200_0000;
/// Internal render flag: sample a `MOLT` light when set (`+0x48` bit 24).
pub const WORLDMEM_FLAG_LIGHT_SAMPLE: u32 = 0x0100_0000;
/// Internal render flag: compute the final direction/MDAL branch (`+0x48`
/// bit 4).
pub const WORLDMEM_FLAG_FINAL_DIRECTION: u32 = 0x0000_0010;
/// Internal `flags2` bit 8: promote to `WORLDMEM_FLAG_LIGHT_SAMPLE`
/// (`+0x4c` bit 8).
pub const WORLDMEM_FLAGS2_PROMOTE_SAMPLE: u32 = 0x0000_0100;
/// Internal `flags2` bit 4: set when base-vector and light-sample flags are
/// both present (`+0x4c` bit 4).
pub const WORLDMEM_FLAGS2_BASE_SAMPLE: u32 = 0x0000_0010;
/// Internal `flags2` bit 2: `MDAL` replacement applied (`+0x4c` bit 2).
pub const WORLDMEM_FLAGS2_MDAL: u32 = 0x0000_0002;
/// Internal `flags2` bit 3: cached state complete (`+0x4c` bit 3).
pub const WORLDMEM_FLAGS2_CACHED: u32 = 0x0000_0008;
/// Internal render flag set by `MODD.flags & 0x20` (`+0x48` bit 29).
pub const WORLDMEM_FLAG_RENDER_2000_0000: u32 = 0x2000_0000;
/// Internal `flags2` bit 0 set by `MODD.flags & 0x10` (`+0x4c` bit 0).
pub const WORLDMEM_FLAGS2_RENDER_BIT0: u32 = 0x0000_0001;
/// Internal `flags2` bit 9 set by `MODD.flags & 0x80` (`+0x4c` bit 9).
pub const WORLDMEM_FLAGS2_RENDER_BIT9: u32 = 0x0000_0200;

/// Translate the `MODD` record high-byte flags into the cached runtime
/// state `+0x48`/`+0x4c` flags built by the pinned `0x141b7eac0` cache
/// builder.
///
/// The caller derives the object from a 40-byte `MODD` doodad record:
/// byte `+3` is the high byte of `name_index_and_flags`. Bit 0 only sets
/// the unrelated render-state word `+0x10 |= 0x800`; bits 1..3 and 5 set
/// `+0x48` flags; bits 4, 6, and 7 set `+0x4c` flags.
#[must_use]
pub fn pinned_worldmem_flags_from_modd_flags(modd_flags: u8) -> (u32, u32) {
    let mut flags = 0u32;
    let mut flags2 = 0u32;
    if modd_flags & 0x02 != 0 {
        flags |= WORLDMEM_FLAG_FINAL_DIRECTION;
    }
    if modd_flags & 0x04 != 0 {
        flags |= WORLDMEM_FLAG_LIGHT_SAMPLE;
    }
    if modd_flags & 0x08 != 0 {
        flags |= WORLDMEM_FLAG_BASE_VECTOR;
    }
    if modd_flags & 0x10 != 0 {
        flags2 |= WORLDMEM_FLAGS2_RENDER_BIT0;
    }
    if modd_flags & 0x20 != 0 {
        flags |= WORLDMEM_FLAG_RENDER_2000_0000;
    }
    if modd_flags & 0x40 != 0 {
        flags2 |= WORLDMEM_FLAGS2_PROMOTE_SAMPLE;
    }
    if modd_flags & 0x80 != 0 {
        flags2 |= WORLDMEM_FLAGS2_RENDER_BIT9;
    }
    (flags, flags2)
}

/// Whether `MODD.flags` bit 0 requests the cached render-state `+0x10`
/// bit `0x800` (`0x141b7ecdb..0x141b7ecd4`).
#[must_use]
pub const fn pinned_modd_render_state_bit_800(modd_flags: u8) -> bool {
    modd_flags & 0x01 != 0
}

/// Select the initial WorldMem float light index from the view/light
/// record selector byte `+0x5d` bit 0 (`0x141bb3ea7..0x141bb3ebf`):
/// set selects `0.0`, clear selects `1.0`.
#[must_use]
pub const fn pinned_worldmem_light_index_from_selector(selector_bit: bool) -> f32 {
    if selector_bit { 0.0 } else { 1.0 }
}

/// Input state for one runtime group lighting-state update.
#[derive(Debug, Clone)]
pub struct WorldMemLightingInput<'a> {
    /// Engine internal render flags (`+0x48`).
    pub flags: u32,
    /// Engine internal render flags 2 (`+0x4c`).
    pub flags2: u32,
    /// Group bounding-box minimum (`+0x58`).
    pub bounds_min: [f32; 3],
    /// Group bounding-box maximum (`+0x64`).
    pub bounds_max: [f32; 3],
    /// Initial light/base color vector (`+0xb0..+0xb8`).
    pub base_color: [f32; 3],
    /// Float light index stored at `+0xbc`.
    pub light_index: f32,
    /// Root `MOLT` lights (`root+0x240`, count `root+0x3ec`).
    pub lights: &'a [WmoLight],
    /// Four affine transform rows (`r8+0xe8..0x118`) applied to light
    /// positions as `x*row0 + y*row1 + z*row2 + row3`.
    pub matrix_rows: [[f32; 4]; 4],
    /// Environment fallback light position (`r9+0x9c..0xa4`).
    pub fallback_light_position: [f32; 3],
    /// Group `MDAL` replacement RGB when present and not `0xffffffff`.
    pub mdal_rgb: Option<[u8; 3]>,
    /// Global gamma-lighting flag bit 3 (`0x144846bdc & 8`).
    pub gamma: bool,
}

/// Output state written by the pinned `WorldMem` lighting function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldMemLightingState {
    /// Updated engine flags (`+0x48`).
    pub flags: u32,
    /// Updated engine flags 2 (`+0x4c`).
    pub flags2: u32,
    /// Sampled/base light color (`+0xb0`).
    pub light_color: [f32; 3],
    /// Color after the saturation/value helper and gamma linearization
    /// (`+0xc0`).
    pub linear_color: [f32; 3],
    /// Three ambient/light vectors (`+0x8c`, `+0x98`, `+0xa4`).
    pub ambient_vectors: [[f32; 3]; 3],
    /// Cached light direction (`+0xcc`: center minus light position,
    /// normalized).
    pub direction: [f32; 3],
    /// Selected root `MOLT` record index when light sampling ran.
    pub sampled_light_index: Option<usize>,
    /// Whether the `MDAL` replacement color was applied.
    pub applied_mdal: bool,
}

fn transform_position(rows: &[[f32; 4]; 4], position: [f32; 3]) -> [f32; 3] {
    let mut result = [0.0f32; 3];
    for (lane, value) in result.iter_mut().enumerate() {
        *value = position[0] * rows[0][lane]
            + position[1] * rows[1][lane]
            + position[2] * rows[2][lane]
            + rows[3][lane];
    }
    result
}

fn bounds_center(min: [f32; 3], max: [f32; 3]) -> [f32; 3] {
    [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ]
}

fn update_direction(direction: &mut [f32; 3], center: [f32; 3], light_position: [f32; 3]) {
    let diff = [
        center[0] - light_position[0],
        center[1] - light_position[1],
        center[2] - light_position[2],
    ];
    let len_sq = diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2];
    if len_sq > WORLDMEM_DIRECTION_EPSILON_SQ {
        let inv = 1.0 / len_sq.sqrt();
        direction[0] = diff[0] * inv;
        direction[1] = diff[1] * inv;
        direction[2] = diff[2] * inv;
    }
}

fn gamma_linearize(color: [f32; 3], gamma: bool) -> [f32; 3] {
    if gamma {
        [
            color[0].powf(WORLDMEM_GAMMA_EXPONENT),
            color[1].powf(WORLDMEM_GAMMA_EXPONENT),
            color[2].powf(WORLDMEM_GAMMA_EXPONENT),
        ]
    } else {
        color
    }
}

/// Argmax by absolute value, matching helper `0x143a38920`.
fn argmax_abs(color: [f32; 3]) -> usize {
    let abs = [color[0].abs(), color[1].abs(), color[2].abs()];
    if abs[0] > abs[1] {
        if abs[0] > abs[2] { 0 } else { 2 }
    } else if abs[1] <= abs[2] {
        2
    } else {
        1
    }
}

fn normalize_light_color(mut color: [f32; 3]) -> [f32; 3] {
    let index = argmax_abs(color);
    let maximum = color[index];
    if maximum > 1.0 {
        let scale = 1.0 / maximum;
        for channel in &mut color {
            *channel = (*channel * scale).min(1.0);
        }
    }
    color
}

fn rgb_to_hsv(rgb: [f32; 3]) -> [f32; 3] {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if max == rgb[0] {
        ((rgb[1] - rgb[2]) / delta).rem_euclid(6.0)
    } else if max == rgb[1] {
        (rgb[2] - rgb[0]) / delta + 2.0
    } else {
        (rgb[0] - rgb[1]) / delta + 4.0
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    [hue * (1.0 / 6.0), saturation, max]
}

fn hsv_to_rgb(hsv: [f32; 3]) -> [f32; 3] {
    let hue = (hsv[0].rem_euclid(1.0)) * 6.0;
    let saturation = hsv[1];
    let value = hsv[2];
    let sector = hue.floor();
    let fraction = hue - sector;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let t = value * (1.0 - saturation * (1.0 - fraction));
    match sector as i32 {
        0 => [value, t, p],
        1 => [q, value, p],
        2 => [p, value, t],
        3 => [p, q, value],
        4 => [t, p, value],
        _ => [value, p, q],
    }
}

/// Enforce the HSV value floor used by helper `0x141bbe360`.
fn floor_hsv_value(color: [f32; 3]) -> [f32; 3] {
    let index = argmax_abs(color);
    let maximum = color[index].max(WORLDMEM_ONE_OVER_255);
    if maximum >= WORLDMEM_HSV_VALUE_FLOOR {
        return color;
    }
    let mut hsv = rgb_to_hsv(color);
    hsv[2] *= WORLDMEM_HSV_VALUE_FLOOR / maximum;
    hsv_to_rgb(hsv)
}

fn clamped_light_index(raw: f32, light_count: usize) -> u32 {
    let index = (raw.trunc() as i64) as u32;
    if (index as usize) < light_count {
        index
    } else {
        0
    }
}

/// Apply the pinned `WorldMem` group-lighting state update
/// (`0x141bbe410..0x141bbebe1`).
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
#[must_use]
pub fn apply_pinned_worldmem_group_lighting(
    input: &WorldMemLightingInput<'_>,
) -> WorldMemLightingState {
    let mut flags = input.flags;
    let mut flags2 = input.flags2;
    let mut direction = WORLDMEM_DEFAULT_DIRECTION;
    let mut light_color = input.base_color;
    let mut linear_color = [0.0f32; 3];
    let mut ambient_vectors = [[0.0f32; 3]; 3];
    let mut sampled_light_index = None;
    let mut applied_mdal = false;

    if flags2 & WORLDMEM_FLAGS2_PROMOTE_SAMPLE != 0 {
        flags |= WORLDMEM_FLAG_LIGHT_SAMPLE;
    }

    if flags & WORLDMEM_FLAG_BASE_VECTOR != 0 {
        let base = gamma_linearize(input.base_color, input.gamma);
        ambient_vectors = [base, base, base];
    }

    let center = bounds_center(input.bounds_min, input.bounds_max);
    let raw_index = (input.light_index.trunc() as i64) as u32;

    if flags & WORLDMEM_FLAG_LIGHT_SAMPLE != 0 {
        if flags & WORLDMEM_FLAG_BASE_VECTOR != 0 {
            flags2 |= WORLDMEM_FLAGS2_BASE_SAMPLE;
        }
        if flags2 & WORLDMEM_FLAGS2_PROMOTE_SAMPLE != 0 {
            light_color = [0.0; 3];
            linear_color = gamma_linearize(light_color, input.gamma);
        } else if raw_index != 0xFF
            && let Some(light) = input
                .lights
                .get(clamped_light_index(input.light_index, input.lights.len()) as usize)
        {
            sampled_light_index =
                Some(clamped_light_index(input.light_index, input.lights.len()) as usize);
            let light_position = transform_position(
                &input.matrix_rows,
                [light.position.x, light.position.y, light.position.z],
            );
            update_direction(&mut direction, center, light_position);
            let intensity = light.intensity;
            let raw_color = [
                f32::from(light.color.r) * WORLDMEM_ONE_OVER_255 * intensity,
                f32::from(light.color.g) * WORLDMEM_ONE_OVER_255 * intensity,
                f32::from(light.color.b) * WORLDMEM_ONE_OVER_255 * intensity,
            ];
            let sampled = if input.gamma {
                gamma_linearize(raw_color, true)
            } else {
                normalize_light_color(raw_color)
            };
            light_color = sampled;
            let mut adjusted = sampled;
            if flags & WORLDMEM_FLAG_FINAL_DIRECTION == 0 {
                adjusted = floor_hsv_value(adjusted);
            }
            linear_color = gamma_linearize(light_color, input.gamma);
            let _ = adjusted;
        }
    }

    if flags & WORLDMEM_FLAG_FINAL_DIRECTION != 0 {
        let light_position = if raw_index == 0xFF {
            input.fallback_light_position
        } else if let Some(light) = input
            .lights
            .get(clamped_light_index(input.light_index, input.lights.len()) as usize)
        {
            transform_position(
                &input.matrix_rows,
                [light.position.x, light.position.y, light.position.z],
            )
        } else {
            input.fallback_light_position
        };
        if flags & WORLDMEM_FLAG_BASE_VECTOR == 0
            && let Some(rgb) = input.mdal_rgb
        {
            let mut replacement = [
                f32::from(rgb[0]) * WORLDMEM_ONE_OVER_255,
                f32::from(rgb[1]) * WORLDMEM_ONE_OVER_255,
                f32::from(rgb[2]) * WORLDMEM_ONE_OVER_255,
            ];
            if input.gamma {
                replacement = gamma_linearize(replacement, true);
            }
            ambient_vectors = [replacement, replacement, replacement];
            flags2 |= WORLDMEM_FLAGS2_MDAL;
            applied_mdal = true;
        }
        update_direction(&mut direction, center, light_position);
    }

    flags2 |= WORLDMEM_FLAGS2_CACHED;
    WorldMemLightingState {
        flags,
        flags2,
        light_color,
        linear_color,
        ambient_vectors,
        direction,
        sampled_light_index,
        applied_mdal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Color, Vec3};
    use crate::wmo_types::{WmoLightProperties, WmoLightType};

    const IDENTITY_MATRIX: [[f32; 4]; 4] = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    fn light(position: [f32; 3], color: [u8; 3], intensity: f32) -> WmoLight {
        WmoLight {
            light_type: WmoLightType::Omni,
            position: Vec3 {
                x: position[0],
                y: position[1],
                z: position[2],
            },
            color: Color {
                b: color[2],
                g: color[1],
                r: color[0],
                a: 255,
            },
            intensity,
            rotation: [0.0, 0.0, 0.0, 1.0],
            attenuation_start: 0.0,
            attenuation_end: 0.0,
            use_attenuation: false,
            properties: WmoLightProperties::Omni,
        }
    }

    fn input<'a>(lights: &'a [WmoLight]) -> WorldMemLightingInput<'a> {
        WorldMemLightingInput {
            flags: 0,
            flags2: 0,
            bounds_min: [-2.0, -2.0, -2.0],
            bounds_max: [2.0, 2.0, 2.0],
            base_color: [0.25, 0.5, 0.75],
            light_index: 0.0,
            lights,
            matrix_rows: IDENTITY_MATRIX,
            fallback_light_position: [0.0, 0.0, 0.0],
            mdal_rgb: None,
            gamma: false,
        }
    }

    #[test]
    fn default_flags_only_initialize_direction_and_cache() {
        let lights = [];
        let state = apply_pinned_worldmem_group_lighting(&input(&lights));
        assert_eq!(state.flags, 0);
        assert_eq!(state.flags2, WORLDMEM_FLAGS2_CACHED);
        assert_eq!(state.direction, WORLDMEM_DEFAULT_DIRECTION);
        assert_eq!(state.light_color, [0.25, 0.5, 0.75]);
        assert_eq!(state.ambient_vectors, [[0.0; 3]; 3]);
        assert_eq!(state.sampled_light_index, None);
        assert!(!state.applied_mdal);
    }

    #[test]
    fn light_sample_transforms_position_normalizes_color_and_direction() {
        let lights = [light([4.0, 4.0, 2.0], [255, 128, 0], 2.0)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_LIGHT_SAMPLE | WORLDMEM_FLAG_FINAL_DIRECTION;
        values.light_index = 7.0; // clamps to index 0 when count is 1
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_eq!(state.sampled_light_index, Some(0));
        // Raw color = (2.0, 256/255, 0) -> max normalize to (1.0, 128/255, 0)
        assert!((state.light_color[0] - 1.0).abs() < 1e-6);
        assert!((state.light_color[1] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(state.light_color[2], 0.0);
        assert_eq!(state.linear_color, state.light_color);
        // Center (0,0,0) minus light position (4,4,2) normalized.
        let expected_len = (16.0f32 + 16.0 + 4.0).sqrt();
        assert!((state.direction[0] + 4.0 / expected_len).abs() < 1e-6);
        assert!((state.direction[1] + 4.0 / expected_len).abs() < 1e-6);
        assert!((state.direction[2] + 2.0 / expected_len).abs() < 1e-6);
        assert_eq!(state.flags2, WORLDMEM_FLAGS2_CACHED);
    }

    #[test]
    fn light_index_255_skips_sampling_and_uses_fallback_direction() {
        let lights = [light([4.0, 4.0, 2.0], [255, 255, 255], 1.0)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_LIGHT_SAMPLE | WORLDMEM_FLAG_FINAL_DIRECTION;
        values.light_index = 255.0;
        values.fallback_light_position = [0.0, 0.0, -4.0];
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_eq!(state.sampled_light_index, None);
        assert_eq!(state.light_color, values.base_color);
        assert_eq!(state.direction, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn base_vector_flag_linearizes_and_duplicates_vectors() {
        let lights = [];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_BASE_VECTOR;
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_eq!(state.ambient_vectors, [values.base_color; 3]);
        values.gamma = true;
        let gamma_state = apply_pinned_worldmem_group_lighting(&values);
        let expected = [
            values.base_color[0].powf(WORLDMEM_GAMMA_EXPONENT),
            values.base_color[1].powf(WORLDMEM_GAMMA_EXPONENT),
            values.base_color[2].powf(WORLDMEM_GAMMA_EXPONENT),
        ];
        assert_eq!(gamma_state.ambient_vectors, [expected; 3]);
    }

    #[test]
    fn flags2_promote_marks_base_sample_and_zeroes_sampled_color() {
        let lights = [light([1.0, 0.0, 0.0], [255, 255, 255], 1.0)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_BASE_VECTOR | WORLDMEM_FLAG_FINAL_DIRECTION;
        values.flags2 = WORLDMEM_FLAGS2_PROMOTE_SAMPLE;
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_ne!(state.flags & WORLDMEM_FLAG_LIGHT_SAMPLE, 0);
        assert_ne!(state.flags2 & WORLDMEM_FLAGS2_BASE_SAMPLE, 0);
        assert_eq!(state.light_color, [0.0; 3]);
        assert_eq!(state.linear_color, [0.0; 3]);
        assert_eq!(state.sampled_light_index, None);
    }

    #[test]
    fn mdal_override_respects_base_vector_gate() {
        let lights = [];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_FINAL_DIRECTION;
        values.mdal_rgb = Some([64, 128, 192]);
        let state = apply_pinned_worldmem_group_lighting(&values);
        let expected = [
            64.0 * WORLDMEM_ONE_OVER_255,
            128.0 * WORLDMEM_ONE_OVER_255,
            192.0 * WORLDMEM_ONE_OVER_255,
        ];
        assert_eq!(state.ambient_vectors, [expected; 3]);
        assert_eq!(state.flags2, WORLDMEM_FLAGS2_MDAL | WORLDMEM_FLAGS2_CACHED);
        assert!(state.applied_mdal);

        values.flags |= WORLDMEM_FLAG_BASE_VECTOR;
        let skipped = apply_pinned_worldmem_group_lighting(&values);
        assert!(!skipped.applied_mdal);
        assert_eq!(skipped.ambient_vectors, [values.base_color; 3]);
    }

    #[test]
    fn matrix_rows_transform_light_position() {
        let lights = [light([1.0, 2.0, 3.0], [255, 255, 255], 1.0)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_FINAL_DIRECTION;
        values.matrix_rows = [
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [10.0, 20.0, 30.0, 1.0],
        ];
        let state = apply_pinned_worldmem_group_lighting(&values);
        let transformed = [
            1.0 * 0.0 - 2.0 + 3.0 * 0.0 + 10.0,
            1.0 * 1.0 + 2.0 * 0.0 + 3.0 * 0.0 + 20.0,
            1.0 * 0.0 + 2.0 * 0.0 + 3.0 * 1.0 + 30.0,
        ];
        let diff: [f32; 3] = [-transformed[0], -transformed[1], -transformed[2]];
        let len = (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();
        assert!((state.direction[0] - diff[0] / len).abs() < 1e-6);
        assert!((state.direction[1] - diff[1] / len).abs() < 1e-6);
        assert!((state.direction[2] - diff[2] / len).abs() < 1e-6);
    }

    #[test]
    fn tiny_direction_length_keeps_default_direction() {
        let lights = [light([0.0, 0.0, 0.0], [255, 255, 255], 1.0)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_LIGHT_SAMPLE | WORLDMEM_FLAG_FINAL_DIRECTION;
        values.bounds_min = [0.0; 3];
        values.bounds_max = [0.0; 3];
        values.light_index = 255.0;
        values.fallback_light_position = [0.0; 3];
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_eq!(state.direction, WORLDMEM_DEFAULT_DIRECTION);
        // Hitting the exact threshold leaves the default as well.
        values.bounds_max = [0.02, 0.0, 0.0];
        let state = apply_pinned_worldmem_group_lighting(&values);
        assert_eq!(state.direction, WORLDMEM_DEFAULT_DIRECTION);
    }

    #[test]
    fn gamma_mode_pow_linearizes_sampled_and_mdal_colors() {
        let lights = [light([2.0, 0.0, 0.0], [128, 64, 32], 1.5)];
        let mut values = input(&lights);
        values.flags = WORLDMEM_FLAG_LIGHT_SAMPLE;
        values.gamma = true;
        let state = apply_pinned_worldmem_group_lighting(&values);
        let raw: [f32; 3] = [128.0 / 255.0 * 1.5, 64.0 / 255.0 * 1.5, 32.0 / 255.0 * 1.5];
        for channel in 0..3 {
            let expected = raw[channel].powf(WORLDMEM_GAMMA_EXPONENT);
            assert!((state.light_color[channel] - expected).abs() < 1e-5);
            // The final helper linearizes +0xb0 again into +0xc0.
            let double_gamma = expected.powf(WORLDMEM_GAMMA_EXPONENT);
            assert!((state.linear_color[channel] - double_gamma).abs() < 1e-5);
        }
    }

    #[test]
    fn hsv_value_floor_raises_dark_colors_to_112_over_255() {
        let floored = floor_hsv_value([0.1, 0.05, 0.0]);
        let max = floored[0].max(floored[1]).max(floored[2]);
        assert!((max - WORLDMEM_HSV_VALUE_FLOOR).abs() < 1e-5);
        assert!(floored[0] > floored[1]);
        assert_eq!(floored[2], 0.0);
        let untouched = floor_hsv_value([0.6, 0.3, 0.1]);
        assert_eq!(untouched, [0.6, 0.3, 0.1]);
    }

    #[test]
    fn modd_flags_translate_to_pinned_runtime_flags() {
        assert_eq!(pinned_worldmem_flags_from_modd_flags(0), (0, 0));
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x02),
            (WORLDMEM_FLAG_FINAL_DIRECTION, 0)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x04),
            (WORLDMEM_FLAG_LIGHT_SAMPLE, 0)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x08),
            (WORLDMEM_FLAG_BASE_VECTOR, 0)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x10),
            (0, WORLDMEM_FLAGS2_RENDER_BIT0)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x20),
            (WORLDMEM_FLAG_RENDER_2000_0000, 0)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x40),
            (0, WORLDMEM_FLAGS2_PROMOTE_SAMPLE)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0x80),
            (0, WORLDMEM_FLAGS2_RENDER_BIT9)
        );
        assert_eq!(
            pinned_worldmem_flags_from_modd_flags(0xfe),
            (
                WORLDMEM_FLAG_FINAL_DIRECTION
                    | WORLDMEM_FLAG_LIGHT_SAMPLE
                    | WORLDMEM_FLAG_BASE_VECTOR
                    | WORLDMEM_FLAG_RENDER_2000_0000,
                WORLDMEM_FLAGS2_RENDER_BIT0
                    | WORLDMEM_FLAGS2_PROMOTE_SAMPLE
                    | WORLDMEM_FLAGS2_RENDER_BIT9
            )
        );
        assert!(pinned_modd_render_state_bit_800(1));
        assert!(!pinned_modd_render_state_bit_800(0xfe));
        assert_eq!(pinned_worldmem_light_index_from_selector(true), 0.0);
        assert_eq!(pinned_worldmem_light_index_from_selector(false), 1.0);
    }
}
