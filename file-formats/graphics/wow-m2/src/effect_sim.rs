//! Deterministic frame-stepped M2 particle and ribbon simulation.
//!
//! The update rules mirror the pinned 1.60.1 client routines:
//! - frame update scheduler `0x141a0e1c0` splits time at 0.1 s;
//! - spawn driver `0x141a0dac0` applies the movement fade (`bit 22` gate,
//!   `clamp(1 - (distance - 50) * 0.02, 0.25, 1)`), density gates and the
//!   continuous accumulator at emitter `+4`;
//! - motion update `0x141a0b2c0` integrates velocity/position, drag and tiny
//!   component clamps;
//! - ribbon update `0x1419732e0` ages the fixed 64-edge trail ring through
//!   `0x141a5ef30`, appends edges through `0x141a5d9c0`/`0x141a5f610`, and
//!   clamps edge lifetime to at least `0.25 s` (`0x141a5d620`).

use std::collections::VecDeque;
use std::sync::Arc;

use crate::animation::{AnimationManager, AnimationSkinner, Mat4};
use crate::chunks::material::M2BlendMode;
use crate::chunks::particle_emitter::M2ParticleEmitterType;
use crate::effects::{
    ParticleRng, ParticleSample, RibbonCurve, RibbonSample, animation_first_f32, curve3,
    curve_color, particle_ramp_array, particle_track_f32, particle_uv_cell, read_u16_array,
    scale_particle_spawn_rate, transform_particle_direction, transform_particle_point,
};
use crate::chunks::particle_emitter::{
    M2_PARTICLE_BONE_PARENT_BLEND, M2_PARTICLE_CLAMP_TAIL_TO_AGE,
    M2_PARTICLE_MULTITEX_USE_3_COLORS, M2_PARTICLE_MULTITEX_USE_MODX4, M2_PARTICLE_MULTI_TEXTURE,
    M2_PARTICLE_TAIL_STYLE, particle_texture_slots,
};
use crate::common::C3Vector;
use crate::model::{M2Model, ParticleTrackType};

/// Maximum sub-step length from the pinned `0x141a0e1c0` scheduler.
pub const PINNED_EFFECT_SUBSTEP_SECONDS: f32 = 0.1;
/// Ribbon trail ring capacity passed to `0x141a63200` (`edx = 0x40`).
pub const PINNED_RIBBON_EDGE_CAPACITY: usize = 64;
/// Minimum ribbon edge lifetime clamped by `maxss xmm6, 0.25`.
pub const PINNED_RIBBON_MIN_LIFETIME: f32 = 0.25;
/// Pinned continuous-spawn rate epsilon (`0x34800000` = 2^-22).
pub const PINNED_SPAWN_RATE_EPSILON: f32 = 2.384_185_8e-7;

/// Pinned scene-global wind callback result from `0x141a0e3d0`.
///
/// The scene callback fills a direction vector and a scalar intensity for the
/// emitter position and phase byte. `0x141a0e3d0` multiplies the vector by
/// `scalar * dt * 0.5` after optionally rotating it by the emitter matrix.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SceneWindSample {
    pub vector: [f32; 3],
    pub scalar: f32,
}

/// Scene-global wind hook consumed by the runtime-flags bit-30 branch of
/// `0x141a0e3d0` (`scene + 0x151e0` callback pointer).
pub trait SceneWindHook: Send + Sync + std::fmt::Debug {
    fn sample(&self, position: [f32; 3], phase: u8) -> SceneWindSample;
}

/// Convert the signed roll used by `0x141a1e570`/`0x141a18910` into the
/// per-particle lifetime key word.
#[must_use]
pub fn pinned_lifetime_seed(signed_roll: f32) -> i16 {
    if signed_roll >= 1.0 {
        32767
    } else if signed_roll <= -1.0 {
        -32767
    } else {
        (signed_roll * 32767.0 + 0.5) as i16
    }
}

/// Initial particle age from `0x141a1e570`: `fmodf(dt * random, lifetime)`.
#[must_use]
pub fn pinned_spawn_age(dt_fraction: f32, lifetime: f32) -> f32 {
    let lifetime = lifetime.max(0.001);
    if !dt_fraction.is_finite() || !lifetime.is_finite() {
        return 0.0;
    }
    dt_fraction % lifetime
}

/// Spherical direction used by the pinned plane/sphere shape initializers
/// (`0x141a18400`/`0x141a18630`): `[cos(phi) sin(theta), sin(phi) sin(theta),
/// cos(theta)]`.
#[must_use]
pub fn pinned_spherical_direction(theta: f32, phi: f32) -> [f32; 3] {
    let (sin_theta, cos_theta) = theta.sin_cos();
    let (sin_phi, cos_phi) = phi.sin_cos();
    [cos_phi * sin_theta, sin_phi * sin_theta, cos_theta]
}

/// Pinned spawn speed from `0x141a1e510`:
/// `(1 + signed_roll * variation) * base`.
#[must_use]
pub fn pinned_spawn_speed(base: f32, variation: f32, signed_roll: f32) -> f32 {
    (1.0 + signed_roll * variation) * base
}

/// Pinned mode-1 (`0x141a0ae80`) auxiliary values.
///
/// `rolls` are the three `[0, 1)` draws in call order (`+0x30`, `+0x34`,
/// `+0x38`). The client computes `x = tumble_min.x + roll0 * (max.x - min.x)`,
/// `y = (1 + roll1) * (max.y - min.y)`, and
/// `z = (1 + roll2) * (max.z - min.z)`. When runtime bit 16 (file flag
/// `0x200`) is set, three additional random LSBs flip the sign of `z`, `y`,
/// and `x` in that draw order.
#[must_use]
pub fn pinned_spawn_mode1_aux(
    tumble_min: [f32; 3],
    tumble_max: [f32; 3],
    rolls: [f32; 3],
    sign_rolls: [bool; 3],
    randomize_sign: bool,
) -> [f32; 3] {
    let mut values = [
        tumble_min[0] + rolls[0] * (tumble_max[0] - tumble_min[0]),
        (1.0 + rolls[1]) * (tumble_max[1] - tumble_min[1]),
        (1.0 + rolls[2]) * (tumble_max[2] - tumble_min[2]),
    ];
    if randomize_sign {
        let signs = [
            if sign_rolls[2] { 1.0 } else { -1.0 },
            if sign_rolls[1] { 1.0 } else { -1.0 },
            if sign_rolls[0] { 1.0 } else { -1.0 },
        ];
        for (value, sign) in values.iter_mut().zip(signs) {
            *value *= sign;
        }
    }
    values
}

/// Convert the packed sign-magnitude fixed `6.9` value used by
/// `0x141956af0` for `multi_tex_scroll_mid/range` fields.
#[must_use]
pub fn pinned_fixed_6_9_to_f32(value: u16) -> f32 {
    let negative = value & 0x8000 != 0;
    let magnitude = value & 0x7fff;
    let decoded = f32::from(magnitude >> 9) + f32::from(magnitude & 0x1ff) * (1.0 / 512.0);
    if negative { -decoded } else { decoded }
}

/// Decode the packed `3.5` fixed value in emitter `multi_tex_scale` bytes
/// (`0x14195b551`/`0x14195b5ec`): `hi3 + lo5 / 32`.
#[must_use]
pub fn pinned_decode_multi_tex_scale(value: i8) -> f32 {
    let byte = value as u8;
    f32::from(byte >> 5) + f32::from(byte & 0x1f) * (1.0 / 32.0)
}

/// Pinned mode-2 (`0x141a0b120`) auxiliary random values.
///
/// `ranges` holds the four `(min, max)` pairs read from runtime emitter fields
/// `+0x190/+0x1a0`, `+0x194/+0x1a4`, `+0x198/+0x1a8`, and `+0x19c/+0x1ac`.
/// `uniforms` are four `[0, 1)` draws stored at particle `+0x20..+0x2c`.
/// Two signed rolls drive the correlated pairs at particle `+0x30/+0x34` and
/// `+0x38/+0x3c`.
#[must_use]
pub fn pinned_spawn_mode2_aux(
    ranges: [[f32; 2]; 4],
    uniforms: [f32; 4],
    signed_rolls: [f32; 2],
) -> ([f32; 4], [f32; 4]) {
    let values = [
        ranges[0][0] + signed_rolls[0] * ranges[0][1],
        ranges[1][0] + signed_rolls[0] * ranges[1][1],
        ranges[2][0] + signed_rolls[1] * ranges[2][1],
        ranges[3][0] + signed_rolls[1] * ranges[3][1],
    ];
    (uniforms, values)
}

/// Pinned inverse-matrix scene wind rotation performed by `0x141a0e3d0`
/// through `0x143a3d100` when runtime bit 9 (file flag `0x10`) is set.
///
/// The client inverts the emitter transform matrix (`0x143a3d100`, identity
/// fallback below `1e-6` determinant) and dots the callback vector with each
/// result chunk (`[x, y, z, 1]`). For affine emitter matrices this is the
/// inverse-transpose of the linear basis.
#[must_use]
pub fn pinned_scene_wind_matrix_transform(matrix: &[f32; 16], vector: [f32; 3]) -> [f32; 3] {
    let inverse = invert_4x4_or_identity(matrix);
    let point = [vector[0], vector[1], vector[2], 1.0];
    [
        inverse[0] * point[0]
            + inverse[1] * point[1]
            + inverse[2] * point[2]
            + inverse[3] * point[3],
        inverse[4] * point[0]
            + inverse[5] * point[1]
            + inverse[6] * point[2]
            + inverse[7] * point[3],
        inverse[8] * point[0]
            + inverse[9] * point[1]
            + inverse[10] * point[2]
            + inverse[11] * point[3],
    ]
}

fn invert_4x4_or_identity(matrix: &[f32; 16]) -> [f32; 16] {
    let mut augmented = [[0.0_f64; 8]; 4];
    for row in 0..4 {
        for col in 0..4 {
            augmented[row][col] = f64::from(matrix[row * 4 + col]);
        }
        augmented[row][4 + row] = 1.0;
    }
    let mut determinant = 1.0_f64;
    for col in 0..4 {
        let mut pivot = col;
        for row in col + 1..4 {
            if augmented[row][col].abs() > augmented[pivot][col].abs() {
                pivot = row;
            }
        }
        if augmented[pivot][col].abs() < 1.0e-12 {
            return IDENTITY_4X4;
        }
        if pivot != col {
            augmented.swap(pivot, col);
            determinant = -determinant;
        }
        let pivot_value = augmented[col][col];
        determinant *= pivot_value;
        for value in &mut augmented[col] {
            *value /= pivot_value;
        }
        for row in 0..4 {
            if row == col {
                continue;
            }
            let factor = augmented[row][col];
            for index in 0..8 {
                augmented[row][index] -= factor * augmented[col][index];
            }
        }
    }
    if !determinant.is_finite() || determinant.abs() < 1.0e-6 {
        return IDENTITY_4X4;
    }
    let mut output = [0.0_f32; 16];
    for row in 0..4 {
        for col in 0..4 {
            output[row * 4 + col] = augmented[row][4 + col] as f32;
        }
    }
    output
}

const IDENTITY_4X4: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Pinned velocity delta for runtime flags bit 30 with a scene wind callback.
///
/// `0x141a0e3d0` multiplies the callback vector by its scalar and
/// `dt * 0.5`; runtime bit 9 additionally applies the pinned emitter-matrix
/// transform (`0x143a3d100`) before scaling. Without a callback the branch
/// leaves the vector zero.
#[must_use]
pub fn scene_wind_velocity_delta(flags: u64, sample: SceneWindSample, dt: f32) -> [f32; 3] {
    scene_wind_velocity_delta_with_matrix(flags, sample, dt, &IDENTITY_4X4)
}

/// Matrix-aware variant of [`scene_wind_velocity_delta`] for runtime flag
/// bit 9. `emitter_matrix` uses the client's column-major memory layout.
#[must_use]
pub fn scene_wind_velocity_delta_with_matrix(
    flags: u64,
    sample: SceneWindSample,
    dt: f32,
    emitter_matrix: &[f32; 16],
) -> [f32; 3] {
    if flags & (1 << 30) == 0 {
        return [0.0; 3];
    }
    let vector = if flags & (1 << 9) != 0 {
        pinned_scene_wind_matrix_transform(emitter_matrix, sample.vector)
    } else {
        sample.vector
    };
    let scale = sample.scalar * dt * 0.5;
    [vector[0] * scale, vector[1] * scale, vector[2] * scale]
}

/// Pinned `0x143a3db80` matrix-to-quaternion conversion used by spawn helper
/// `0x141a0ae80`. The normalized first column `v0` and the remaining two
/// columns `v1`/`v2` are packed as three contiguous rows before conversion;
/// the result is conjugated to match the client's quaternion convention.
#[must_use]
pub fn pinned_basis_quaternion(matrix: &[f32; 16]) -> [f32; 4] {
    let mut v0 = [matrix[0], matrix[1], matrix[2]];
    let length_squared = v0[0] * v0[0] + v0[1] * v0[1] + v0[2] * v0[2];
    if length_squared > 2.384_185_8e-7 {
        let inverse = length_squared.sqrt().recip();
        v0 = [v0[0] * inverse, v0[1] * inverse, v0[2] * inverse];
    }
    let m = [
        v0[0], v0[1], v0[2], matrix[4], matrix[5], matrix[6], matrix[8], matrix[9], matrix[10],
    ];
    let (m00, m01, m02) = (m[0], m[1], m[2]);
    let (m10, m11, m12) = (m[3], m[4], m[5]);
    let (m20, m21, m22) = (m[6], m[7], m[8]);
    let trace = m00 + m11 + m22;
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        ((m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s)
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        (0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s)
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        ((m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s)
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        ((m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s)
    };
    normalize_quaternion([-x, -y, -z, w])
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Movement-distance spawn fade factor applied by `0x141a0dac0`.
///
/// Emitter flags bit 22 (`0x0040_0000`) skips the fade. Otherwise the factor
/// is `clamp(1 - (distance - 50) * 0.02, 0.25, 1.0)`.
#[must_use]
pub fn particle_spawn_fade(flags: u32, distance: f32) -> f32 {
    if flags & (1 << 22) != 0 {
        return 1.0;
    }
    (1.0 - (distance - 50.0) * 0.02).clamp(0.25, 1.0)
}

/// Pinned particle lifetime conversion from `0x141a11a50`/`0x141a11d50`.
///
/// `word` is the signed 16-bit lifetime key, scaled by `header_scale` and
/// `1/32768`, offset by `header_base`, multiplied by `owner_factor`, and
/// clamped to at least `0.001`.
#[must_use]
pub fn pinned_particle_lifetime(
    word: i16,
    header_scale: f32,
    header_base: f32,
    owner_factor: f32,
) -> f32 {
    let lifetime = (f32::from(word) * header_scale * 3.051_851e-5 + header_base) * owner_factor;
    lifetime.max(0.001)
}

/// Pinned motion kill check from `0x141a0b2c0`.
///
/// Flags bit 12 enables the check. With bit 9 set, it tests the dot product
/// of `position` and `old_velocity * dt`; with bit 9 clear, it tests
/// `position - emitter_origin` instead. A strictly positive dot removes the
/// particle (`al = 0`); zero or negative retains it.
#[must_use]
pub fn motion_kill_dot(
    flags: u64,
    position: [f32; 3],
    old_velocity: [f32; 3],
    dt: f32,
    emitter_origin: [f32; 3],
) -> bool {
    if flags & (1 << 12) == 0 {
        return false;
    }
    let dt_velocity = [
        old_velocity[0] * dt,
        old_velocity[1] * dt,
        old_velocity[2] * dt,
    ];
    let dot = if flags & (1 << 9) != 0 {
        position[0] * dt_velocity[0] + position[1] * dt_velocity[1] + position[2] * dt_velocity[2]
    } else {
        let relative = [
            position[0] - emitter_origin[0],
            position[1] - emitter_origin[1],
            position[2] - emitter_origin[2],
        ];
        relative[0] * dt_velocity[0] + relative[1] * dt_velocity[1] + relative[2] * dt_velocity[2]
    };
    dot > 0.0
}

/// Pinned high-force velocity delta from `0x141a0e3d0`/`0x141a0b2c0`.
///
/// Runtime flags bit 31 uses the emitter wind vector, scaled by
/// `dt * 0.5`. Bit 30 uses the scene global-wind callback; the standalone
/// simulator has no scene callback and returns zero for that branch. Flags
/// without either high bit skip the block entirely.
#[must_use]
pub fn high_force_velocity_delta(flags: u64, wind_vector: [f32; 3], dt: f32) -> [f32; 3] {
    if flags & 0xC000_0000 == 0 || flags & (1 << 30) != 0 {
        return [0.0; 3];
    }
    let scale = dt * 0.5;
    [
        wind_vector[0] * scale,
        wind_vector[1] * scale,
        wind_vector[2] * scale,
    ]
}

/// Pinned emitter-follow displacement from `0x141a0d3e0` and the
/// `0x141a0b2c0` bit-19 branch.
///
/// The client interpolates `follow_scale` at the emitter movement speed
/// (`|delta| / dt`) between `follow_speed1`/`follow_scale1` and
/// `follow_speed2`/`follow_scale2`, clamps the factor to `0..=1`, and scales
/// the emitter movement delta by that factor.
#[must_use]
pub fn emitter_follow_vector(
    delta: [f32; 3],
    frame_dt: f32,
    follow_speed1: f32,
    follow_scale1: f32,
    follow_speed2: f32,
    follow_scale2: f32,
) -> [f32; 3] {
    if !frame_dt.is_finite() || frame_dt <= 0.0 {
        return [0.0; 3];
    }
    let speed = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt() / frame_dt;
    let (slope, intercept) = if (follow_speed2 - follow_speed1).abs() > f32::EPSILON {
        let slope = (follow_scale2 - follow_scale1) / (follow_speed2 - follow_speed1);
        (slope, follow_scale1 - follow_speed1 * slope)
    } else {
        (0.0, follow_scale1)
    };
    let factor = (speed * slope + intercept).clamp(0.0, 1.0);
    [delta[0] * factor, delta[1] * factor, delta[2] * factor]
}

/// Pinned ribbon gravity bounds extension from `0x141a5ef30`.
///
/// The age/prune routine skips gravity below `9.536743e-7`, multiplies the
/// edge lifetime squared by `gravity * 1.5`, and extends the positive Z bound
/// only when the result is positive.
#[must_use]
pub fn ribbon_gravity_bounds_extension(edge_lifetime: f32, gravity: f32) -> f32 {
    if gravity.abs() < 9.536_743e-7 {
        return 0.0;
    }
    let extension = edge_lifetime * edge_lifetime * gravity * 1.5;
    extension.max(0.0)
}

/// Compute the pinned ribbon edge midpoint from `0x141a5d9c0`.
///
/// Top = `position + up * height_above`; bottom =
/// `position - up * height_below`; the stored centerline midpoint is
/// `position + up * (height_above - height_below) * 0.5`.
#[must_use]
pub fn ribbon_edge_center(
    position: [f32; 3],
    up: [f32; 3],
    height_above: f32,
    height_below: f32,
) -> [f32; 3] {
    let offset = (height_above - height_below) * 0.5;
    [
        position[0] + up[0] * offset,
        position[1] + up[1] * offset,
        position[2] + up[2] * offset,
    ]
}

/// Pinned ribbon edge half-width vector from `0x141a5d9c0`.
///
/// The top endpoint is `position + up * height_above` and the bottom is
/// `position - up * height_below`, so the half-vector from the edge midpoint
/// to either endpoint is `up * (height_above + height_below) * 0.5`.
#[must_use]
pub fn ribbon_edge_offset(up: [f32; 3], height_above: f32, height_below: f32) -> [f32; 3] {
    let half = (height_above + height_below) * 0.5;
    [up[0] * half, up[1] * half, up[2] * half]
}

/// Squared-distance cutoff used by the ribbon arc helper `0x141a5e610`
/// (`comiss xmm3, 2.3841858e-7`).
pub const PINNED_RIBBON_ARC_SQRT_EPSILON: f32 = 2.384_185_8e-7;

fn ribbon_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn ribbon_scale(value: [f32; 3], factor: f32) -> [f32; 3] {
    [value[0] * factor, value[1] * factor, value[2] * factor]
}

fn ribbon_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn ribbon_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let delta = ribbon_sub(a, b);
    let squared = ribbon_dot(delta, delta);
    if squared > PINNED_RIBBON_ARC_SQRT_EPSILON {
        squared.sqrt()
    } else {
        0.0
    }
}

/// Pinned ribbon control-polygon arc estimate from `0x141a5e610`.
///
/// Returns the mean of the endpoint chord and the three-segment control
/// polygon: `0.5 * (d(p3, p0) + d(p3, p2) + d(p2, p1) + d(p1, p0))`.
#[must_use]
pub fn ribbon_curve_arc_length(controls: [[f32; 3]; 4]) -> f32 {
    0.5 * (ribbon_distance(controls[3], controls[0])
        + ribbon_distance(controls[3], controls[2])
        + ribbon_distance(controls[2], controls[1])
        + ribbon_distance(controls[1], controls[0]))
}

/// Mean arc length of the top and bottom Bézier control polygons.
#[must_use]
pub fn ribbon_curve_length(top: [[f32; 3]; 4], bottom: [[f32; 3]; 4]) -> f32 {
    0.5 * (ribbon_curve_arc_length(top) + ribbon_curve_arc_length(bottom))
}

fn normalize_ribbon_vector(value: [f32; 3]) -> [f32; 3] {
    let squared = ribbon_dot(value, value);
    if squared > 0.0 {
        let inverse = squared.sqrt().recip();
        ribbon_scale(value, inverse)
    } else {
        [0.0; 3]
    }
}

fn ribbon_blend_weight(dot: f32, high_on_positive: bool) -> f32 {
    let sign = if high_on_positive {
        if dot >= 0.0 { 1.0 } else { 0.0 }
    } else if dot > 0.0 {
        0.0
    } else {
        1.0
    };
    0.75 + (sign - 0.75) * dot * dot
}

/// Pinned ribbon subdivision smoothing factor from `0x141a615b0`.
///
/// The helper normalizes `p1-p0`, `p2-p3`, and `p3-p0` and the current and
/// adjacent edge width axes, derives four orientation weights using `0.75`,
/// and blends the length ratio with its `2.0`-clamped value.
#[must_use]
pub fn ribbon_smoothing_factor(
    centerline: [[f32; 3]; 4],
    current_pair: ([f32; 3], [f32; 3]),
    adjacent_pair: ([f32; 3], [f32; 3]),
    arc_length: f32,
    scale: f32,
) -> f32 {
    let v01 = normalize_ribbon_vector(ribbon_sub(centerline[1], centerline[0]));
    let v23 = normalize_ribbon_vector(ribbon_sub(centerline[2], centerline[3]));
    let v03 = normalize_ribbon_vector(ribbon_sub(centerline[3], centerline[0]));
    let dot_a = ribbon_dot(v01, v23);
    let dot_b = ribbon_dot(v23, v03);
    let dot_chord = ribbon_dot(v01, v03);
    let weight1 = ribbon_blend_weight(dot_a, true);
    let weight2 = ribbon_blend_weight(dot_b, true);
    let weight3 = ribbon_blend_weight(dot_chord, false);
    let current_width = normalize_ribbon_vector(ribbon_sub(current_pair.0, current_pair.1));
    let adjacent_width = normalize_ribbon_vector(ribbon_sub(adjacent_pair.0, adjacent_pair.1));
    let dot_width = ribbon_dot(current_width, adjacent_width);
    let weight4 = ribbon_blend_weight(dot_width, false);
    let max_weight = weight1.max(weight2).max(weight3).max(weight4);
    let ratio = arc_length / scale;
    ratio * max_weight + ratio.min(2.0) * (1.0 - max_weight)
}

/// Control points emitted by the pinned ribbon generator `0x141a5f790`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RibbonControlPoints {
    /// Newest edge segment: `p_new` to the midpoint toward `p_prev`.
    pub newest_top: [[f32; 3]; 4],
    /// Bottom side of the newest edge segment.
    pub newest_bottom: [[f32; 3]; 4],
    /// Previous edge segment: midpoint toward `p_new` to midpoint toward `p_old`.
    pub previous_top: [[f32; 3]; 4],
    /// Bottom side of the previous edge segment.
    pub previous_bottom: [[f32; 3]; 4],
}

fn ribbon_side_controls(
    newest: [f32; 3],
    previous: [f32; 3],
    older: [f32; 3],
) -> ([[f32; 3]; 4], [[f32; 3]; 4]) {
    let delta = ribbon_sub(newest, previous);
    let half = ribbon_scale(delta, 0.5);
    let newest_controls = [
        newest,
        ribbon_sub(newest, ribbon_scale(half, 1.0 / 3.0)),
        ribbon_sub(newest, ribbon_scale(half, 2.0 / 3.0)),
        ribbon_sub(newest, half),
    ];
    let previous_delta = ribbon_sub(previous, older);
    let previous_half = ribbon_scale(previous_delta, 0.5);
    let previous_controls = [
        newest_controls[3],
        ribbon_sub(newest_controls[3], ribbon_scale(half, 0.65)),
        ribbon_sub(previous, ribbon_scale(previous_half, 0.35)),
        ribbon_sub(previous, previous_half),
    ];
    (newest_controls, previous_controls)
}

/// Build the pinned top/bottom cubic Bézier control polygons for the newest
/// and previous output edges from the primary edge ring endpoints.
#[must_use]
pub fn ribbon_control_points(
    newest_top: [f32; 3],
    newest_bottom: [f32; 3],
    previous_top: [f32; 3],
    previous_bottom: [f32; 3],
    older_top: [f32; 3],
    older_bottom: [f32; 3],
) -> RibbonControlPoints {
    let (newest_top, previous_top) = ribbon_side_controls(newest_top, previous_top, older_top);
    let (newest_bottom, previous_bottom) =
        ribbon_side_controls(newest_bottom, previous_bottom, older_bottom);
    RibbonControlPoints {
        newest_top,
        newest_bottom,
        previous_top,
        previous_bottom,
    }
}

/// Convert four cubic Bézier control points into power-basis coefficients,
/// matching the ribbon transform helper `0x141a61b3c`:
/// `c0 = p0`, `c1 = 3(p1-p0)`, `c2 = 3(p0+p2) - 6p1`,
/// `c3 = p3 - 3p2 + 3p1 - p0`.
#[must_use]
pub fn ribbon_bezier_coefficients(controls: [[f32; 3]; 4]) -> [[f32; 3]; 4] {
    let p0 = controls[0];
    let p1 = controls[1];
    let p2 = controls[2];
    let p3 = controls[3];
    let c1 = [
        3.0 * (p1[0] - p0[0]),
        3.0 * (p1[1] - p0[1]),
        3.0 * (p1[2] - p0[2]),
    ];
    let c2 = [
        3.0 * (p0[0] + p2[0]) - 6.0 * p1[0],
        3.0 * (p0[1] + p2[1]) - 6.0 * p1[1],
        3.0 * (p0[2] + p2[2]) - 6.0 * p1[2],
    ];
    let c3 = [
        p3[0] - 3.0 * p2[0] + 3.0 * p1[0] - p0[0],
        p3[1] - 3.0 * p2[1] + 3.0 * p1[1] - p0[1],
        p3[2] - 3.0 * p2[2] + 3.0 * p1[2] - p0[2],
    ];
    [p0, c1, c2, c3]
}

/// Evaluate a pinned ribbon cubic Bézier at `t` in `[0, 1]`.
#[must_use]
pub fn ribbon_bezier_point(controls: [[f32; 3]; 4], t: f32) -> [f32; 3] {
    let coefficients = ribbon_bezier_coefficients(controls);
    let c0 = coefficients[0];
    let c1 = coefficients[1];
    let c2 = coefficients[2];
    let c3 = coefficients[3];
    [
        c0[0] + t * (c1[0] + t * (c2[0] + t * c3[0])),
        c0[1] + t * (c1[1] + t * (c2[1] + t * c3[1])),
        c0[2] + t * (c1[2] + t * (c2[2] + t * c3[2])),
    ]
}

/// Pinned ribbon draw subdivision count from `0x141a61f60`.
///
/// The draw routine scales the maximum entry subdivision factor by an LOD
/// factor, floors it, and clamps it to `2..=256`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn ribbon_tessellation_segments(subdivision_factor: f32, lod_scale: f32) -> usize {
    let scaled = (subdivision_factor * lod_scale).max(1.0);
    if !scaled.is_finite() {
        return 2;
    }
    scaled.floor().clamp(2.0, 256.0) as usize
}

/// Pinned ribbon draw minimum strip length (`0x141a62b89`, `0.2`).
pub const PINNED_RIBBON_DRAW_MIN_LENGTH: f32 = 0.2;
/// Distance beyond the bounding radius before LOD reduction starts
/// (`0x141a629bb`, `5.0`).
pub const PINNED_RIBBON_DRAW_LOD_DISTANCE: f32 = 5.0;
/// Distance per full LOD reduction (`0x141a629d9`, `1 / 65`).
pub const PINNED_RIBBON_DRAW_LOD_PER_LEVEL: f32 = 1.0 / 65.0;
/// Far LOD scale floor (`0x141a629ea`, `0.1`).
pub const PINNED_RIBBON_DRAW_LOD_FAR_SCALE: f32 = 0.1;
/// Gravity epsilon for both age bounds and draw packing (`9.536743e-7`).
pub const PINNED_RIBBON_GRAVITY_EPSILON: f32 = 9.536_743e-7;
/// Draw gravity time squared scale (`0x141a62c16`, `1.5`).
pub const PINNED_RIBBON_GRAVITY_TIME_SCALE: f32 = 1.5;
/// Terminal boundary scale epsilon (`0x141a62c06`, `1.0001`).
pub const PINNED_RIBBON_DRAW_TERMINAL_EPSILON: f32 = 1.0001;

/// Pinned cumulative ribbon UV parameters from `0x141a62b89..0x141a62bd6`.
///
/// Returns `(start_u, inverse_length)` for the active strip total length.
/// The draw routine clamps the normalizing length to `0.2`.
#[must_use]
pub fn ribbon_draw_u_parameters(total_length: f32) -> (f32, f32) {
    let denominator = total_length.max(PINNED_RIBBON_DRAW_MIN_LENGTH);
    let inverse_length = 1.0 / denominator;
    let clamped = total_length.min(PINNED_RIBBON_DRAW_MIN_LENGTH);
    let start = (PINNED_RIBBON_DRAW_MIN_LENGTH - clamped) * inverse_length;
    (start, inverse_length)
}

/// Pinned distance LOD scale from `0x141a62947..0x141a62a02`.
#[must_use]
pub fn ribbon_draw_lod_scale(distance: f32, bounding_radius: f32) -> f32 {
    let beyond = if distance > bounding_radius {
        distance - bounding_radius
    } else {
        0.0
    };
    if beyond <= PINNED_RIBBON_DRAW_LOD_DISTANCE {
        return 1.0;
    }
    let t =
        ((beyond - PINNED_RIBBON_DRAW_LOD_DISTANCE) * PINNED_RIBBON_DRAW_LOD_PER_LEVEL).min(1.0);
    (1.0 - t) + t * PINNED_RIBBON_DRAW_LOD_FAR_SCALE
}

/// Pinned ribbon tessellation count from `0x141a629c6..0x141a62a54`.
#[must_use]
pub fn ribbon_draw_segments(
    max_subdivision_factor: f32,
    distance: f32,
    bounding_radius: f32,
) -> usize {
    ribbon_tessellation_segments(
        max_subdivision_factor,
        ribbon_draw_lod_scale(distance, bounding_radius),
    )
}

/// Pinned per-entry draw gravity displacement from `0x141a62ccb..0x141a62cff`.
///
/// The draw routine skips gravity below `9.536743e-7` and otherwise returns
/// `(lifetime - remaining - time_offset)^2 * gravity * 1.5`.
#[must_use]
pub fn ribbon_draw_gravity_offset(
    lifetime: f32,
    remaining: f32,
    time_offset: f32,
    gravity: f32,
) -> f32 {
    if gravity.abs() < PINNED_RIBBON_GRAVITY_EPSILON {
        return 0.0;
    }
    let age = lifetime - remaining - time_offset;
    age * age * (gravity * PINNED_RIBBON_GRAVITY_TIME_SCALE)
}

/// Pinned terminal boundary scale packed by draw (`0x141a62dc7..0x141a62ded`).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn ribbon_draw_terminal_scale(visibility: f32, segments: usize) -> f32 {
    let denominator = segments.saturating_sub(1).max(1) as f32;
    visibility * (PINNED_RIBBON_DRAW_TERMINAL_EPSILON + 1.0 / denominator)
}

/// Unpack a packed M2 ARGB color with `0x1405e96c0` byte order into RGBA.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn ribbon_draw_unpack_color(packed: u32) -> [f32; 4] {
    let channel = |shift: u32| ((packed >> shift) & 0xff) as f32 / 255.0;
    [channel(16), channel(8), channel(0), channel(24)]
}

/// Pinned material blend-mode to ribbon shader family table
/// (`0x143da29e0`, values `[0, 0, 1, 0, 2, 0, 0, 0]`).
#[must_use]
pub fn ribbon_draw_shader_family(blend_mode: u16) -> u32 {
    match blend_mode {
        2 => 1,
        4 => 2,
        0 | 1 | 3 | 5 | 6 | 7 => 0,
        _ => 0,
    }
}

/// Pinned ribbon draw color packing from `0x141a62a54..0x141a62b7a`.
///
/// Returns the two RGBA constant-buffer colors (`+0xb0` and `+0xc0`).
/// Shader families `0` and `2` premultiply RGB by the clamped parameter alpha;
/// family `2` also forces the packed alpha to `1.0`.
#[must_use]
pub fn ribbon_draw_pack_colors(
    state_color_a: u32,
    state_color_b: u32,
    params_color: [f32; 4],
    shader_family: u32,
) -> ([f32; 4], [f32; 4]) {
    let alpha = params_color[3].clamp(0.0, 1.0);
    let mut rgb = params_color;
    let mut alpha_out = alpha;
    if shader_family == 0 || shader_family == 2 {
        rgb[0] *= alpha;
        rgb[1] *= alpha;
        rgb[2] *= alpha;
        if shader_family == 2 {
            alpha_out = 1.0;
        }
    }
    let mut primary = ribbon_draw_unpack_color(state_color_a);
    let mut secondary = ribbon_draw_unpack_color(state_color_b);
    for color in [&mut primary, &mut secondary] {
        color[0] *= rgb[0];
        color[1] *= rgb[1];
        color[2] *= rgb[2];
        color[3] *= alpha_out;
    }
    (primary, secondary)
}

/// Pinned visibility-collapse lifetime shift from `0x141a5f4e0`.
///
/// The routine scans active entries from oldest to newest, takes the first
/// positive remaining lifetime, and subtracts it from every entry. The
/// returned shift is stored at `state+0x84` so draw gravity age
/// `lifetime - remaining - shift` stays continuous.
#[must_use]
pub fn ribbon_visibility_collapse(remaining: &mut [f32]) -> f32 {
    let shift = remaining
        .iter()
        .copied()
        .find(|value| *value > 0.0)
        .unwrap_or(0.0);
    if shift != 0.0 {
        for value in remaining {
            *value -= shift;
        }
    }
    shift
}

fn normalize_or(value: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length_squared = value[0] * value[0] + value[1] * value[1] + value[2] * value[2];
    if length_squared > 2.384_185_8e-7 {
        let inverse = length_squared.sqrt().recip();
        [value[0] * inverse, value[1] * inverse, value[2] * inverse]
    } else {
        fallback
    }
}

fn spline_point(bytes: &[u8], index: usize) -> Option<[f32; 3]> {
    let offset = index.checked_mul(12)?;
    let slice = bytes.get(offset..offset + 12)?;
    Some([
        f32::from_le_bytes(slice[0..4].try_into().unwrap()),
        f32::from_le_bytes(slice[4..8].try_into().unwrap()),
        f32::from_le_bytes(slice[8..12].try_into().unwrap()),
    ])
}

/// Evaluate a uniform Catmull-Rom path over the raw `spline_points` array and
/// return the point and normalized tangent. `0x141a18910` queries the spline
/// object at `t` and its derivative through the virtual spline methods.
#[must_use]
pub fn pinned_spline_sample(spline_points: &[u8], t: f32) -> ([f32; 3], [f32; 3]) {
    let count = spline_points.len() / 12;
    if count == 0 {
        return ([0.0; 3], [0.0, 0.0, 1.0]);
    }
    let t = t.clamp(0.0, 1.0);
    if count == 1 {
        return (
            spline_point(spline_points, 0).unwrap_or([0.0; 3]),
            [0.0, 0.0, 1.0],
        );
    }
    let scaled = t * (count - 1) as f32;
    let segment = (scaled.floor() as usize).min(count - 2);
    let local = scaled - segment as f32;
    let point = |index: isize| -> [f32; 3] {
        let clamped = index.clamp(0, count as isize - 1) as usize;
        spline_point(spline_points, clamped).unwrap_or([0.0; 3])
    };
    let p0 = point(segment as isize - 1);
    let p1 = point(segment as isize);
    let p2 = point(segment as isize + 1);
    let p3 = point(segment as isize + 2);
    let mut position = [0.0; 3];
    let mut tangent = [0.0; 3];
    for axis in 0..3 {
        let p0 = p0[axis];
        let p1 = p1[axis];
        let p2 = p2[axis];
        let p3 = p3[axis];
        let local_sq = local * local;
        let local_cu = local_sq * local;
        position[axis] = 0.5
            * ((2.0 * p1)
                + (-p0 + p2) * local
                + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * local_sq
                + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * local_cu);
        tangent[axis] = 0.5
            * ((-p0 + p2)
                + 2.0 * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * local
                + 3.0 * (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * local_sq);
    }
    (position, normalize_or(tangent, [0.0, 0.0, 1.0]))
}

fn rotate_around_axis(vector: [f32; 3], axis: [f32; 3], angle: f32) -> [f32; 3] {
    let (sin_angle, cos_angle) = angle.sin_cos();
    let cross = [
        axis[1] * vector[2] - axis[2] * vector[1],
        axis[2] * vector[0] - axis[0] * vector[2],
        axis[0] * vector[1] - axis[1] * vector[0],
    ];
    let dot = axis[0] * vector[0] + axis[1] * vector[1] + axis[2] * vector[2];
    [
        vector[0] * cos_angle + cross[0] * sin_angle + axis[0] * dot * (1.0 - cos_angle),
        vector[1] * cos_angle + cross[1] * sin_angle + axis[1] * dot * (1.0 - cos_angle),
        vector[2] * cos_angle + cross[2] * sin_angle + axis[2] * dot * (1.0 - cos_angle),
    ]
}

/// Pinned shape initializer used by spawn helper `0x141a0a990` through the
/// virtual shape methods `0x141a18400` (plane), `0x141a18630` (sphere),
/// `0x141a18910` (spline), and `0x141a18e30` (bone). Returns local
/// `(position, velocity)`.
#[allow(clippy::too_many_arguments)]
/// Pinned geometry epsilon (`0x1443e1e58`, `2^-22`).
const PINNED_BONE_GEOMETRY_EPSILON: f32 = 2.384_185_8e-7;

/// One active bone entry built by the pinned bound-model geometry pass
/// (`0x141a19190`). `frame_a`/`frame_b` are the orthonormal offset basis
/// stored in each 0x1c-byte runtime entry, and `bone_index` is its `+0x18`
/// word.
#[derive(Debug, Clone, Copy)]
struct BoneGeometryEntry {
    bone_index: usize,
    parent_index: Option<usize>,
    pivot: [f32; 3],
    parent_pivot: Option<[f32; 3]>,
    frame_a: [f32; 3],
    frame_b: [f32; 3],
}

fn pinned_normalize3(value: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length_sq = value[0] * value[0] + value[1] * value[1] + value[2] * value[2];
    if length_sq > PINNED_BONE_GEOMETRY_EPSILON {
        let inverse = length_sq.sqrt().recip();
        [value[0] * inverse, value[1] * inverse, value[2] * inverse]
    } else {
        fallback
    }
}

/// Build the bound geometry model's active-bone sample table.
///
/// Clean-room counterpart of `0x141a19190`, which marks bones referenced by
/// the active skin (excluding flag `0x800`), allocates one 0x1c-byte entry
/// per active bone, and stores a frame derived from the bone pivot delta plus
/// the bone index at `+0x18`. When the skin lookup is absent this falls back
/// to all non-`0x800` bones so standalone fixtures remain bindable.
fn pinned_bone_geometry_entries(model: &M2Model) -> Vec<BoneGeometryEntry> {
    if model.bones.is_empty() {
        return Vec::new();
    }
    let mut active = vec![false; model.bones.len()];
    let raw_max = model
        .vertices
        .iter()
        .flat_map(|vertex| {
            vertex
                .bone_indices
                .iter()
                .zip(vertex.bone_weights.iter())
                .filter(|(_, weight)| **weight > 0)
                .map(|(index, _)| usize::from(*index))
        })
        .max();
    let use_lookup = raw_max.is_some_and(|index| index >= model.bones.len())
        && !model.raw_data.bone_lookup_table.is_empty();
    let mut any = false;
    for vertex in &model.vertices {
        for (slot, weight) in vertex.bone_weights.iter().enumerate() {
            if *weight == 0 {
                continue;
            }
            let Some(&raw) = vertex.bone_indices.get(slot) else {
                continue;
            };
            let index = if use_lookup {
                model
                    .raw_data
                    .bone_lookup_table
                    .get(usize::from(raw))
                    .copied()
                    .map(usize::from)
            } else {
                Some(usize::from(raw))
            };
            if let Some(index) = index
                && let Some(bone) = model.bones.get(index)
                && bone.flags.bits() & 0x800 == 0
            {
                active[index] = true;
                any = true;
            }
        }
    }
    if !any {
        for (index, bone) in model.bones.iter().enumerate() {
            if bone.flags.bits() & 0x800 == 0 {
                active[index] = true;
                any = true;
            }
        }
    }
    if !any {
        return Vec::new();
    }
    let mut entries = Vec::new();
    for (bone_index, bone) in model.bones.iter().enumerate() {
        if !active[bone_index] {
            continue;
        }
        let pivot = [bone.pivot.x, bone.pivot.y, bone.pivot.z];
        let parent_index = if bone.parent_bone >= 0 {
            let parent = usize::try_from(bone.parent_bone).ok();
            parent.filter(|index| *index < model.bones.len())
        } else {
            None
        };
        let parent_pivot = parent_index.map(|index| {
            let parent = &model.bones[index];
            [parent.pivot.x, parent.pivot.y, parent.pivot.z]
        });
        let (frame_a, frame_b) = if let Some(parent_pivot) = parent_pivot {
            let delta = [
                pivot[0] - parent_pivot[0],
                pivot[1] - parent_pivot[1],
                pivot[2] - parent_pivot[2],
            ];
            let len_xz_sq = delta[0] * delta[0] + delta[2] * delta[2];
            let frame_a = if len_xz_sq > PINNED_BONE_GEOMETRY_EPSILON {
                let inverse = len_xz_sq.sqrt().recip();
                [delta[2] * inverse, 0.0, -delta[0] * inverse]
            } else {
                [1.0, 0.0, 0.0]
            };
            let cross = [
                delta[1] * frame_a[2] - delta[2] * frame_a[1],
                delta[2] * frame_a[0] - delta[0] * frame_a[2],
                delta[0] * frame_a[1] - delta[1] * frame_a[0],
            ];
            let frame_b = pinned_normalize3(cross, [0.0, 0.0, 1.0]);
            (frame_a, frame_b)
        } else {
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        };
        entries.push(BoneGeometryEntry {
            bone_index,
            parent_index,
            pivot,
            parent_pivot,
            frame_a,
            frame_b,
        });
    }
    entries
}

fn pinned_transform_bone_pivot(
    skinner: Option<&AnimationSkinner>,
    bone_index: usize,
    pivot: [f32; 3],
) -> [f32; 3] {
    let Some(skinner) = skinner else {
        return pivot;
    };
    let transformed = skinner.transform_bone_point(
        bone_index,
        C3Vector {
            x: pivot[0],
            y: pivot[1],
            z: pivot[2],
        },
    );
    [transformed.x, transformed.y, transformed.z]
}

#[allow(clippy::too_many_arguments)]
fn pinned_shape_spawn(
    emitter_type: M2ParticleEmitterType,
    speed: f32,
    speed_variation: f32,
    vertical_range: f32,
    horizontal_range: f32,
    area_length: f32,
    area_width: f32,
    z_source: f32,
    flags: u32,
    spline_points: &[u8],
    bone_geometry: &[BoneGeometryEntry],
    skinner: Option<&AnimationSkinner>,
    rng: &mut ParticleRng,
) -> ([f32; 3], [f32; 3]) {
    match emitter_type {
        M2ParticleEmitterType::Plane => {
            // `0x141a18400`: y uses shape +0x3c, x uses shape +0x38.
            let y = rng.signed() * area_width * 0.5;
            let x = rng.signed() * area_length * 0.5;
            let position = [x, y, 0.0];
            let direction = if z_source > 0.001 {
                normalize_or([x, y, -z_source], [0.0, 0.0, 1.0])
            } else {
                let theta = rng.signed() * vertical_range;
                let phi = rng.signed() * horizontal_range;
                pinned_spherical_direction(theta, phi)
            };
            let speed = pinned_spawn_speed(speed, speed_variation, rng.signed());
            (
                position,
                [
                    direction[0] * speed,
                    direction[1] * speed,
                    direction[2] * speed,
                ],
            )
        }
        M2ParticleEmitterType::Sphere => {
            // `0x141a18630`: radius interpolates shape +0x38..+0x3c; angles
            // come from shape +0x40/+0x44; shape +0x60 emits along +Z.
            let radius = area_length + rng.unit() * (area_width - area_length);
            let theta = rng.signed() * vertical_range;
            let phi = rng.signed() * horizontal_range;
            let radial = pinned_spherical_direction(theta, phi);
            let position = [radial[0] * radius, radial[1] * radius, radial[2] * radius];
            let direction = if z_source > 0.001 {
                normalize_or(
                    [position[0], position[1], position[2] - z_source],
                    [0.0, 0.0, 1.0],
                )
            } else if flags & 0x100 != 0 {
                [0.0, 0.0, 1.0]
            } else {
                radial
            };
            let speed = pinned_spawn_speed(speed, speed_variation, rng.signed());
            (
                position,
                [
                    direction[0] * speed,
                    direction[1] * speed,
                    direction[2] * speed,
                ],
            )
        }
        M2ParticleEmitterType::Spline => {
            // `0x141a18910`: `t` is chosen in the clamped start/end bounds,
            // the spline is sampled at `t`, velocity rotates the tangent by a
            // signed angle and adds a radial offset when configured.
            let start = area_length.clamp(0.0, 1.0);
            let end = area_width.clamp(0.0, 1.0);
            let t = if end > start {
                start + rng.unit() * (end - start)
            } else {
                end
            };
            let (mut position, tangent) = pinned_spline_sample(spline_points, t);
            let speed = pinned_spawn_speed(speed, speed_variation, rng.signed());
            let direction = if z_source > 0.001 {
                normalize_or(
                    [position[0], position[1], position[2] - z_source],
                    [0.0, 0.0, 1.0],
                )
            } else {
                let axis = normalize_or([-tangent[1], tangent[0], 0.0], [1.0, 0.0, 0.0]);
                let angle = rng.signed() * vertical_range;
                let rotated = rotate_around_axis(tangent, axis, angle);
                if horizontal_range > 0.001 {
                    let perpendicular = normalize_or(
                        [
                            tangent[1] * axis[2] - tangent[2] * axis[1],
                            tangent[2] * axis[0] - tangent[0] * axis[2],
                            tangent[0] * axis[1] - tangent[1] * axis[0],
                        ],
                        [1.0, 0.0, 0.0],
                    );
                    let offset = rng.unit() * horizontal_range;
                    for axis in 0..3 {
                        position[axis] += perpendicular[axis] * offset;
                    }
                }
                rotated
            };
            (
                position,
                [
                    direction[0] * speed,
                    direction[1] * speed,
                    direction[2] * speed,
                ],
            )
        }
        M2ParticleEmitterType::Bone => {
            // `0x141a18e30` + `0x141a198f0`/`0x141a199f0` + `0x141a19060`:
            // sample an active bone entry from the bound geometry model
            // (`shape+0x60`), transform its pivot through the current pose,
            // optionally blend with the parent bone pivot under flag
            // `0x01000000`, then add the pinned frame-based random offset.
            let speed = pinned_spawn_speed(speed, speed_variation, rng.signed());
            if bone_geometry.is_empty() {
                let direction = if z_source > 0.001 {
                    [0.0, 0.0, -1.0]
                } else {
                    [0.0, 0.0, 1.0]
                };
                return (
                    [0.0; 3],
                    [
                        direction[0] * speed,
                        direction[1] * speed,
                        direction[2] * speed,
                    ],
                );
            }
            let sample = (rng.unit() * bone_geometry.len() as f32).floor() as usize;
            let entry = bone_geometry[sample.min(bone_geometry.len() - 1)];
            let child = pinned_transform_bone_pivot(skinner, entry.bone_index, entry.pivot);
            let mut position = child;
            if flags & M2_PARTICLE_BONE_PARENT_BLEND != 0
                && let (Some(parent_index), Some(parent_pivot)) =
                    (entry.parent_index, entry.parent_pivot)
            {
                let parent = pinned_transform_bone_pivot(skinner, parent_index, parent_pivot);
                let fraction = rng.unit();
                for axis in 0..3 {
                    position[axis] = child[axis] + (parent[axis] - child[axis]) * fraction;
                }
            }
            let radius = area_length + rng.unit() * (area_width - area_length);
            let angle = rng.unit() * std::f32::consts::TAU;
            let (sin_angle, cos_angle) = angle.sin_cos();
            for axis in 0..3 {
                position[axis] +=
                    radius * (sin_angle * entry.frame_a[axis] + cos_angle * entry.frame_b[axis]);
            }
            let direction = if z_source > 0.001 {
                pinned_normalize3(
                    [position[0], position[1], position[2] - z_source],
                    [0.0, 0.0, 1.0],
                )
            } else {
                [0.0, 0.0, 1.0]
            };
            (
                position,
                [
                    direction[0] * speed,
                    direction[1] * speed,
                    direction[2] * speed,
                ],
            )
        }
        M2ParticleEmitterType::Point => {
            let theta = rng.signed() * vertical_range;
            let phi = rng.signed() * horizontal_range;
            let direction = pinned_spherical_direction(theta, phi);
            let speed = pinned_spawn_speed(speed, speed_variation, rng.signed());
            (
                [0.0; 3],
                [
                    direction[0] * speed,
                    direction[1] * speed,
                    direction[2] * speed,
                ],
            )
        }
    }
}

fn normalize_quaternion(q: [f32; 4]) -> [f32; 4] {
    let length_squared = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if length_squared <= 1e-12 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inverse = length_squared.sqrt().recip();
    [
        q[0] * inverse,
        q[1] * inverse,
        q[2] * inverse,
        q[3] * inverse,
    ]
}

/// Deterministic frame-stepped particle and ribbon simulation state.
#[derive(Debug, Clone)]
pub struct M2EffectSimulator {
    emitters: Vec<SimEmitter>,
    ribbons: Vec<RibbonSimState>,
    particles: Vec<SimParticle>,
    max_particles: usize,
    instance_flags: u32,
    bone_geometry: Vec<BoneGeometryEntry>,
    scene_wind_hook: Option<Arc<dyn SceneWindHook>>,
    scene_wind_phase: u8,
}

#[derive(Debug, Clone)]
struct SimEmitter {
    accumulator: f32,
    flags: u64,
    rng: ParticleRng,
    previous_position: Option<[f32; 3]>,
    follow_vector: [f32; 3],
}

#[derive(Debug, Clone)]
struct SimParticle {
    emitter_index: usize,
    age: f32,
    lifetime: f32,
    position: [f32; 3],
    velocity: [f32; 3],
    drag: f32,
    gravity: f32,
    rotation0: f32,
    spin_speed: f32,
    scale_mult: [f32; 2],
    scale_keys: [f32; 3],
    color_keys: [[u8; 4]; 3],
    mid_point: f32,
    cell: u16,
    rows: u16,
    cols: u16,
    texture_slot: usize,
    texture_slots: [Option<usize>; 3],
    multi_texture: bool,
    blend_mode: M2BlendMode,
    mode: u8,
    orientation: [f32; 4],
    aux: [f32; 4],
    scroll_phase: [f32; 4],
    scroll_scale: [f32; 2],
    tail_style: bool,
    clamp_tail_to_age: bool,
    tail_length: f32,
    multitex_use_modx4: bool,
    multitex_use3_colors: bool,
}

#[derive(Debug, Clone)]
struct RibbonSimState {
    points: VecDeque<SimRibbonPoint>,
    entries: VecDeque<SimRibbonEntry>,
    gravity_bounds_extension: f32,
    time_offset: f32,
    visible: bool,
    tail_visibility: f32,
}

#[derive(Debug, Clone, Copy)]
struct SimRibbonPoint {
    top: [f32; 3],
    bottom: [f32; 3],
    remaining: f32,
}

#[derive(Debug, Clone, Copy)]
struct SimRibbonEntry {
    top_controls: [[f32; 3]; 4],
    bottom_controls: [[f32; 3]; 4],
    arc_length: f32,
    subdivision_factor: f32,
    remaining: f32,
}

impl M2EffectSimulator {
    /// Create an empty simulator seeded deterministically from `seed`.
    #[must_use]
    pub fn new(model: &M2Model, seed: u64) -> Self {
        let emitters = (0..model.particle_emitters.len())
            .map(|index| {
                let emitter_seed = seed ^ ((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                SimEmitter {
                    accumulator: 0.0,
                    flags: model
                        .particle_emitters
                        .get(index)
                        .map_or(0, |emitter| runtime_particle_flags(emitter.flags.bits())),
                    rng: ParticleRng::new(emitter_seed),
                    previous_position: None,
                    follow_vector: [0.0; 3],
                }
            })
            .collect();
        let ribbons = (0..model.ribbon_emitters.len())
            .map(|_| RibbonSimState {
                points: VecDeque::new(),
                entries: VecDeque::new(),
                gravity_bounds_extension: 0.0,
                time_offset: 0.0,
                visible: true,
                tail_visibility: 1.0,
            })
            .collect();
        Self {
            emitters,
            ribbons,
            particles: Vec::new(),
            max_particles: 256,
            instance_flags: 0,
            bone_geometry: pinned_bone_geometry_entries(model),
            scene_wind_hook: None,
            scene_wind_phase: 0,
        }
    }

    /// Set the pinned M2 instance creation flags (`instance+0x84`).
    ///
    /// Bit `0x800` selects runtime particle spawn mode `4` for every emitter
    /// (`0x14195aa89`).
    pub fn set_instance_flags(&mut self, instance_flags: u32) {
        self.instance_flags = instance_flags;
    }

    /// Return the pinned M2 instance creation flags.
    #[must_use]
    pub const fn instance_flags(&self) -> u32 {
        self.instance_flags
    }

    /// Install or clear the scene-global wind callback used by runtime flags
    /// bit 30 (`0x141a0e3d0` scene `+0x151e0` hook).
    pub fn set_scene_wind_hook(&mut self, hook: Option<Arc<dyn SceneWindHook>>) {
        self.scene_wind_hook = hook;
    }

    /// Set the phase byte passed to the scene wind callback (`emitter+0x2e0`).
    pub fn set_scene_wind_phase(&mut self, phase: u8) {
        self.scene_wind_phase = phase;
    }

    /// Whether a scene-global wind hook is installed.
    #[must_use]
    pub fn has_scene_wind_hook(&self) -> bool {
        self.scene_wind_hook.is_some()
    }

    /// Advance particles and ribbons by one frame of `dt_seconds`.
    pub fn step(
        &mut self,
        model: &M2Model,
        animation: Option<&AnimationManager>,
        dt_seconds: f32,
        density: f32,
        mt_density: f32,
        max_particles: usize,
    ) {
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
            return;
        }
        self.max_particles = max_particles.max(1);
        let skinner = animation.map(AnimationSkinner::from_animation);
        self.step_ribbons(model, animation, &skinner, dt_seconds);
        self.step_particles(model, &skinner, dt_seconds, density, mt_density);
    }

    /// Number of live simulated particles.
    #[must_use]
    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    /// Number of live ribbon edges across all emitters.
    #[must_use]
    pub fn ribbon_edge_count(&self) -> usize {
        self.ribbons.iter().map(|state| state.entries.len()).sum()
    }

    /// Continuous spawn accumulators for all particle emitters.
    #[must_use]
    pub fn emitter_accumulators(&self) -> Vec<f32> {
        self.emitters
            .iter()
            .map(|emitter| emitter.accumulator)
            .collect()
    }

    /// Pinned per-ribbon gravity bounds extensions computed by the age loop.
    #[must_use]
    pub fn ribbon_gravity_bounds_extensions(&self) -> Vec<f32> {
        self.ribbons
            .iter()
            .map(|state| state.gravity_bounds_extension)
            .collect()
    }

    /// Pinned per-ribbon visibility-collapse time offsets (`state+0x84`).
    #[must_use]
    pub fn ribbon_time_offsets(&self) -> Vec<f32> {
        self.ribbons.iter().map(|state| state.time_offset).collect()
    }

    /// Toggle ribbon visibility through the pinned collapse path
    /// (`0x141a5f4e0`). Returns the time offset stored in `state+0x84`.
    pub fn set_ribbon_visibility(&mut self, index: usize, visible: bool) -> f32 {
        self.ribbons.get_mut(index).map_or(0.0, |state| {
            let shift = apply_ribbon_visibility(state, visible);
            prune_ribbon_state(state, 0.0);
            shift
        })
    }

    /// Render-ready particle samples from the current simulation state.
    #[must_use]
    pub fn particle_samples(&self) -> Vec<ParticleSample> {
        let mut out = Vec::with_capacity(self.particles.len());
        for particle in &self.particles {
            let life_t = (particle.age / particle.lifetime.max(0.001)).clamp(0.0, 1.0);
            let (mut size_x, mut size_y) = if particle.scale_keys.iter().all(|&v| v <= 0.0) {
                (1.0, 1.0)
            } else {
                let scale = curve3(particle.scale_keys, particle.mid_point, life_t);
                (scale, scale)
            };
            size_x *= particle.scale_mult[0];
            size_y *= particle.scale_mult[1];
            let colors = if particle
                .color_keys
                .iter()
                .all(|c| c.iter().all(|&v| v == 0))
            {
                [[255, 255, 255, 255]; 3]
            } else {
                particle.color_keys
            };
            let color = curve_color(colors, particle.mid_point, life_t);
            // Input legacy color keys are BGRA; expose RGB.
            let rgb = [color[2], color[1], color[0]];
            let alpha = color[3];
            if alpha <= 0.001 || size_x <= 0.001 || size_y <= 0.001 {
                continue;
            }
            let (uv_min, uv_max) = particle_uv_cell(particle.rows, particle.cols, particle.cell);
            out.push(ParticleSample {
                position: particle.position,
                size: size_x,
                size_y,
                rotation: particle.rotation0 + particle.spin_speed * particle.age,
                uv_min,
                uv_max,
                color: rgb,
                alpha,
                texture_slot: particle.texture_slot,
                texture_slots: particle.texture_slots,
                multi_texture: particle.multi_texture,
                blend_mode: particle.blend_mode,
                mode: particle.mode,
                orientation: particle.orientation,
                aux: particle.aux,
                scroll_phase: particle.scroll_phase,
                scroll_scale: particle.scroll_scale,
                velocity: particle.velocity,
                age: particle.age,
                tail_style: particle.tail_style,
                clamp_tail_to_age: particle.clamp_tail_to_age,
                tail_length: particle.tail_length,
                multitex_use_modx4: particle.multitex_use_modx4,
                multitex_use3_colors: particle.multitex_use3_colors,
            });
        }
        out
    }

    /// Render-ready ribbon samples from the current trail edges.
    #[must_use]
    pub fn ribbon_samples(
        &self,
        model: &M2Model,
        data: &[u8],
        base_animation: Option<&AnimationManager>,
        animation: Option<&AnimationManager>,
    ) -> Vec<RibbonSample> {
        let mut segments = Vec::new();
        for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
            let Some(state) = self.ribbons.get(index) else {
                continue;
            };
            if state.entries.len() < 2 {
                continue;
            }
            let Some(visual) = ribbon_visual(model, data, ribbon, index, base_animation, animation)
            else {
                continue;
            };
            if visual.alpha <= 0.001 {
                continue;
            }
            let total_length: f32 = state.entries.iter().map(|entry| entry.arc_length).sum();
            let (mut u_cursor, inverse_length) = ribbon_draw_u_parameters(total_length);
            let max_subdivision_factor = state
                .entries
                .iter()
                .map(|entry| entry.subdivision_factor)
                .fold(1.0_f32, f32::max);
            let lifetime = ribbon.edge_lifetime.max(PINNED_RIBBON_MIN_LIFETIME);
            let ribbon_group = u32::try_from(index).unwrap_or(u32::MAX);
            let cell_u = visual.uv_end[0] - visual.uv_start[0];
            let half_width = (visual.height_above + visual.height_below).max(0.01) * 0.5;
            let shader_family = ribbon_draw_shader_family(visual.blend_mode.bits());
            let (packed_primary, _) = ribbon_draw_pack_colors(
                u32::MAX,
                u32::MAX,
                [
                    visual.color[0],
                    visual.color[1],
                    visual.color[2],
                    visual.alpha,
                ],
                shader_family,
            );
            let packed_color = [packed_primary[0], packed_primary[1], packed_primary[2]];
            let packed_alpha = packed_primary[3];
            for entry in state.entries.iter().rev() {
                let u_start = u_cursor;
                let u_end = u_start + entry.arc_length * inverse_length;
                let top_start = entry.top_controls[0];
                let bottom_start = entry.bottom_controls[0];
                let top_end = entry.top_controls[3];
                let bottom_end = entry.bottom_controls[3];
                segments.push(RibbonSample {
                    start: ribbon_scale(
                        [
                            top_start[0] + bottom_start[0],
                            top_start[1] + bottom_start[1],
                            top_start[2] + bottom_start[2],
                        ],
                        0.5,
                    ),
                    end: ribbon_scale(
                        [
                            top_end[0] + bottom_end[0],
                            top_end[1] + bottom_end[1],
                            top_end[2] + bottom_end[2],
                        ],
                        0.5,
                    ),
                    start_offset: ribbon_scale(ribbon_sub(top_start, bottom_start), 0.5),
                    end_offset: ribbon_scale(ribbon_sub(top_end, bottom_end), 0.5),
                    half_width,
                    height_above: visual.height_above,
                    height_below: visual.height_below,
                    uv_start: [visual.uv_start[0] + u_start * cell_u, visual.uv_start[1]],
                    uv_end: [visual.uv_start[0] + u_end * cell_u, visual.uv_end[1]],
                    color: packed_color,
                    alpha: packed_alpha,
                    texture_slot: visual.texture_slot,
                    blend_mode: visual.blend_mode,
                    curve: Some(RibbonCurve {
                        top: entry.top_controls,
                        bottom: entry.bottom_controls,
                        arc_length: entry.arc_length,
                        subdivision_factor: entry.subdivision_factor,
                        draw_subdivision_factor: max_subdivision_factor,
                        ribbon_group,
                        remaining: entry.remaining,
                        gravity_offset: ribbon_draw_gravity_offset(
                            lifetime,
                            entry.remaining,
                            state.time_offset,
                            ribbon.gravity,
                        ),
                        gravity_axis: [0.0, 0.0, 1.0],
                        tail_visibility: state.tail_visibility,
                    }),
                });
                u_cursor = u_end;
            }
        }
        segments
    }

    fn step_particles(
        &mut self,
        model: &M2Model,
        skinner: &Option<AnimationSkinner>,
        dt_seconds: f32,
        density: f32,
        mt_density: f32,
    ) {
        let substeps = (dt_seconds / PINNED_EFFECT_SUBSTEP_SECONDS).floor() as usize;
        let remainder = dt_seconds - substeps as f32 * PINNED_EFFECT_SUBSTEP_SECONDS;
        // Match `0x141a0e1c0`: bulk call at 0.1 s then remainder call.
        let emitter_origins = emitter_origins(model, skinner);
        let emitter_matrices: Vec<[f32; 16]> = model
            .particle_emitters
            .iter()
            .map(|emitter| emitter_matrix_for(skinner, emitter.bone_index))
            .collect();
        if substeps > 0 {
            for emitter_index in 0..model.particle_emitters.len() {
                self.spawn_emitter(
                    model,
                    emitter_index,
                    skinner,
                    PINNED_EFFECT_SUBSTEP_SECONDS,
                    dt_seconds,
                    density,
                    mt_density,
                );
            }
            let follow_steps: Vec<[f32; 3]> = self
                .emitters
                .iter()
                .map(|emitter| {
                    let scale = 1.0 / (substeps as f32 + 1.0);
                    [
                        emitter.follow_vector[0] * scale,
                        emitter.follow_vector[1] * scale,
                        emitter.follow_vector[2] * scale,
                    ]
                })
                .collect();
            for _ in 0..substeps {
                self.update_particles(
                    model,
                    &emitter_origins,
                    &emitter_matrices,
                    &follow_steps,
                    PINNED_EFFECT_SUBSTEP_SECONDS,
                );
            }
            if remainder > 0.0 {
                for emitter_index in 0..model.particle_emitters.len() {
                    self.spawn_emitter(
                        model,
                        emitter_index,
                        skinner,
                        remainder,
                        dt_seconds,
                        density,
                        mt_density,
                    );
                }
                self.update_particles(
                    model,
                    &emitter_origins,
                    &emitter_matrices,
                    &follow_steps,
                    remainder,
                );
            }
        } else if remainder > 0.0 {
            for emitter_index in 0..model.particle_emitters.len() {
                self.spawn_emitter(
                    model,
                    emitter_index,
                    skinner,
                    remainder,
                    dt_seconds,
                    density,
                    mt_density,
                );
            }
            let follow_steps: Vec<[f32; 3]> = self
                .emitters
                .iter()
                .map(|emitter| emitter.follow_vector)
                .collect();
            self.update_particles(
                model,
                &emitter_origins,
                &emitter_matrices,
                &follow_steps,
                remainder,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_emitter(
        &mut self,
        model: &M2Model,
        emitter_index: usize,
        skinner: &Option<AnimationSkinner>,
        dt: f32,
        frame_dt: f32,
        density: f32,
        mt_density: f32,
    ) {
        let Some(emitter) = model.particle_emitters.get(emitter_index) else {
            return;
        };
        let Some(state) = self.emitters.get(emitter_index) else {
            return;
        };
        let base_position = transform_particle_point(
            skinner.as_ref(),
            emitter.bone_index,
            [emitter.position.x, emitter.position.y, emitter.position.z],
        );
        let delta = state.previous_position.map_or([0.0; 3], |previous| {
            [
                base_position[0] - previous[0],
                base_position[1] - previous[1],
                base_position[2] - previous[2],
            ]
        });
        let distance = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        let follow_vector = emitter_follow_vector(
            delta,
            frame_dt,
            emitter.follow_speed1,
            emitter.follow_scale1,
            emitter.follow_speed2,
            emitter.follow_scale2,
        );
        let flags = state.flags;
        let lifespan = particle_track_f32(model, emitter_index, ParticleTrackType::Lifespan)
            .or_else(|| animation_first_f32(&emitter.lifespan_animation))
            .unwrap_or(emitter.lifetime)
            .max(0.001);
        let rate_base = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionRate)
            .or_else(|| animation_first_f32(&emitter.emission_rate_animation))
            .unwrap_or(emitter.emission_rate)
            .max(0.0);
        let multi_texture = emitter
            .texture_file_data_ids
            .as_ref()
            .is_some_and(|ids| ids.count > 0);
        let rate_scaled = scale_particle_spawn_rate(
            emitter.emitter_type,
            multi_texture,
            flags as u32,
            rate_base,
            density,
            mt_density,
        );
        let rate = rate_scaled * particle_spawn_fade(flags as u32, distance);

        let mut burst_count = 0usize;
        let mut continuous_count = 0usize;
        let mut new_accumulator = 0.0_f32;
        let state = &mut self.emitters[emitter_index];
        state.previous_position = Some(base_position);
        state.follow_vector = follow_vector;
        // Burst path: flags bits 0x40 and 0x2, floor(rate), then clear 0x40.
        if state.flags & 0x40 != 0 && state.flags & 2 != 0 {
            burst_count = rate.floor() as usize;
            state.flags &= !0x40;
        }
        // Continuous path: mask 0x1000_0003 all set, accumulator at +4.
        if state.flags & 0x1_0000_0003 == 0x1_0000_0003 && rate.abs() >= PINNED_SPAWN_RATE_EPSILON {
            state.accumulator += rate * dt;
            new_accumulator = state.accumulator;
            if state.accumulator >= 1.0 {
                continuous_count = state.accumulator.floor() as usize;
                state.accumulator -= continuous_count as f32;
                new_accumulator = state.accumulator;
            }
        }
        let _ = new_accumulator;
        let max_particles = self.max_particles;
        let instance_flags = self.instance_flags;
        for _ in 0..burst_count {
            Self::spawn_particle(
                model,
                emitter_index,
                skinner,
                base_position,
                lifespan,
                0.0,
                &mut self.emitters,
                &mut self.particles,
                &self.bone_geometry,
                max_particles,
                instance_flags,
            );
        }
        let mut spawned = 0usize;
        for _ in 0..continuous_count {
            if self.particles.len() >= max_particles {
                break;
            }
            Self::spawn_particle(
                model,
                emitter_index,
                skinner,
                base_position,
                lifespan,
                dt,
                &mut self.emitters,
                &mut self.particles,
                &self.bone_geometry,
                max_particles,
                instance_flags,
            );
            spawned += 1;
        }
        if spawned < continuous_count {
            // Pinned loop increments only for particles actually allocated;
            // retain the fractional remainder when the cap is reached.
            self.emitters[emitter_index].accumulator += (continuous_count - spawned) as f32;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_particle(
        model: &M2Model,
        emitter_index: usize,
        skinner: &Option<AnimationSkinner>,
        base_position: [f32; 3],
        lifespan: f32,
        age_dt: f32,
        emitters: &mut [SimEmitter],
        particles: &mut Vec<SimParticle>,
        bone_geometry: &[BoneGeometryEntry],
        max_particles: usize,
        instance_flags: u32,
    ) {
        if particles.len() >= max_particles {
            return;
        }
        let Some(emitter) = model.particle_emitters.get(emitter_index) else {
            return;
        };
        let Some(state) = emitters.get_mut(emitter_index) else {
            return;
        };
        let texture_slots = particle_texture_slots(
            emitter.flags.bits(),
            emitter.texture_index,
            model.textures.len(),
        );
        let Some(texture_slot) = texture_slots[0] else {
            return;
        };
        let multi_texture = emitter.flags.bits() & M2_PARTICLE_MULTI_TEXTURE != 0;
        let speed = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionSpeed)
            .or_else(|| animation_first_f32(&emitter.emission_speed_animation))
            .unwrap_or(emitter.emission_velocity);
        let speed_variation =
            particle_track_f32(model, emitter_index, ParticleTrackType::SpeedVariation)
                .or_else(|| animation_first_f32(&emitter.speed_variation_animation))
                .unwrap_or(emitter.speed_variation);
        let vertical_range =
            particle_track_f32(model, emitter_index, ParticleTrackType::VerticalRange)
                .or_else(|| animation_first_f32(&emitter.vertical_range_animation))
                .unwrap_or(emitter.vertical_range);
        let horizontal_range =
            particle_track_f32(model, emitter_index, ParticleTrackType::HorizontalRange)
                .or_else(|| animation_first_f32(&emitter.horizontal_range_animation))
                .unwrap_or(emitter.horizontal_range);
        let z_source = particle_track_f32(model, emitter_index, ParticleTrackType::ZSource)
            .or_else(|| animation_first_f32(&emitter.z_source_animation))
            .unwrap_or(0.0);
        let gravity = particle_track_f32(model, emitter_index, ParticleTrackType::Gravity)
            .or_else(|| animation_first_f32(&emitter.gravity_animation))
            .unwrap_or(emitter.gravity);
        let area_length = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionArea)
            .or_else(|| animation_first_f32(&emitter.emission_area_animation))
            .unwrap_or(emitter.emission_area_length);
        let area_width = particle_track_f32(model, emitter_index, ParticleTrackType::ZScale)
            .or_else(|| animation_first_f32(&emitter.z_scale_animation))
            .unwrap_or(emitter.emission_area_width)
            .max(0.0);
        let legacy_scales = if emitter.scale_values.iter().all(|&v| v <= 0.0) {
            [1.0, 1.0, 1.0]
        } else {
            emitter.scale_values
        };
        let legacy_colors = if emitter
            .color_values
            .iter()
            .all(|c| c.iter().all(|&v| v == 0))
        {
            [[255, 255, 255, 255]; 3]
        } else {
            emitter.color_values
        };
        // `0x141a1e570`: random age fraction, lifetime key word, and random
        // seed word are drawn before the shape-specific initializer.
        let age_fraction = state.rng.unit();
        let lifetime_seed = pinned_lifetime_seed(state.rng.signed());
        let _random_seed = (state.rng.unit() * 65535.0) as u16;
        let lifetime =
            pinned_particle_lifetime(lifetime_seed, emitter.lifespan_variation, lifespan, 1.0);
        let initial_age = pinned_spawn_age(age_fraction * age_dt, lifetime);
        let spline_points =
            particle_ramp_array(model, emitter_index, ParticleTrackType::SplinePoints);
        let (local_position, local_velocity) = pinned_shape_spawn(
            emitter.emitter_type,
            speed,
            speed_variation,
            vertical_range,
            horizontal_range,
            area_length,
            area_width,
            z_source,
            emitter.flags.bits(),
            spline_points,
            bone_geometry,
            skinner.as_ref(),
            &mut state.rng,
        );
        let geometry_absolute =
            emitter.emitter_type == M2ParticleEmitterType::Bone && !bone_geometry.is_empty();
        let spawn_offset = local_position;
        let velocity = local_velocity;
        let model_geometry = emitter.model_filename.count > 1
            || emitter
                .fallback_model_filename
                .as_ref()
                .is_some_and(|array| array.count > 1);
        // `0x14195aa89` runtime spawn mode: instance flag `0x800` forces
        // mode 4; otherwise multi-texture flags select 2/3, model geometry
        // selects 1, and legacy sprites select 0. Modes 2..=4 share spawn
        // helper `0x141a0b120`.
        let mode = runtime_particle_mode(emitter.flags.bits(), model_geometry, instance_flags);
        let runtime_flags = state.flags;
        let (orientation, aux, scroll_phase, scroll_scale) = match mode {
            1 => {
                let orientation = if runtime_flags & (1 << 9) == 0 {
                    pinned_basis_quaternion(&emitter_matrix_for(skinner, emitter.bone_index))
                } else {
                    [0.0, 0.0, 0.0, 1.0]
                };
                let aux = pinned_spawn_mode1_aux(
                    emitter.tumble_min,
                    emitter.tumble_max,
                    [state.rng.unit(), state.rng.unit(), state.rng.unit()],
                    [
                        state.rng.unit() >= 0.5,
                        state.rng.unit() >= 0.5,
                        state.rng.unit() >= 0.5,
                    ],
                    runtime_flags & (1 << 16) != 0,
                );
                (
                    orientation,
                    [aux[0], aux[1], aux[2], 0.0],
                    [0.0; 4],
                    [0.0; 2],
                )
            }
            2..=4 => {
                let scroll_phase = [
                    state.rng.unit(),
                    state.rng.unit(),
                    state.rng.unit(),
                    state.rng.unit(),
                ];
                let signed_rolls = [state.rng.signed(), state.rng.signed()];
                let convert = pinned_fixed_6_9_to_f32;
                let ranges = [
                    [
                        convert(emitter.multi_tex_scroll_mid[0][0]),
                        convert(emitter.multi_tex_scroll_range[0][0]),
                    ],
                    [
                        convert(emitter.multi_tex_scroll_mid[0][1]),
                        convert(emitter.multi_tex_scroll_range[0][1]),
                    ],
                    [
                        convert(emitter.multi_tex_scroll_mid[1][0]),
                        convert(emitter.multi_tex_scroll_range[1][0]),
                    ],
                    [
                        convert(emitter.multi_tex_scroll_mid[1][1]),
                        convert(emitter.multi_tex_scroll_range[1][1]),
                    ],
                ];
                let (phases, range_values) =
                    pinned_spawn_mode2_aux(ranges, scroll_phase, signed_rolls);
                (
                    [0.0, 0.0, 0.0, 1.0],
                    range_values,
                    phases,
                    [
                        pinned_decode_multi_tex_scale(emitter.multi_tex_scale[0]),
                        pinned_decode_multi_tex_scale(emitter.multi_tex_scale[1]),
                    ],
                )
            }
            _ => ([0.0, 0.0, 0.0, 1.0], [0.0; 4], [0.0; 4], [0.0; 2]),
        };
        let (spawn_offset, velocity) = if geometry_absolute {
            (spawn_offset, velocity)
        } else {
            (
                transform_particle_direction(skinner.as_ref(), emitter.bone_index, spawn_offset),
                transform_particle_direction(skinner.as_ref(), emitter.bone_index, velocity),
            )
        };
        let position = if geometry_absolute {
            spawn_offset
        } else {
            [
                base_position[0] + spawn_offset[0],
                base_position[1] + spawn_offset[1],
                base_position[2] + spawn_offset[2],
            ]
        };
        let independent_scale_variation = emitter.flags.bits() & 0x80000 != 0;
        let mut scale_mult = [1.0_f32, 1.0_f32];
        if emitter.scale_vary.x != 0.0 || emitter.scale_vary.y != 0.0 {
            if independent_scale_variation {
                scale_mult[0] *= 1.0 + emitter.scale_vary.x * state.rng.signed();
                scale_mult[1] *= 1.0 + emitter.scale_vary.y * state.rng.signed();
            } else {
                let scale = 1.0 + emitter.scale_vary.x * state.rng.signed();
                scale_mult = [scale, scale];
            }
        }
        let mut rotation = emitter.base_spin;
        if emitter.base_spin_variation != 0.0 {
            rotation += emitter.base_spin_variation * state.rng.signed();
        }
        let mut spin_speed = emitter.spin_speed;
        if emitter.spin_speed_variation != 0.0 {
            spin_speed += emitter.spin_speed_variation * state.rng.signed();
        }
        let rows = emitter.texture_rows.max(1);
        let cols = emitter.texture_columns.max(1);
        let cells = u32::from(rows) * u32::from(cols);
        let cell = if cells > 1 && emitter.flags.bits() & 0x10000 != 0 {
            (state.rng.unit() * cells as f32).floor() as u16
        } else {
            0
        };
        let drag = emitter.drag;
        particles.push(SimParticle {
            emitter_index,
            age: initial_age,
            lifetime,
            position,
            velocity,
            drag,
            gravity,
            rotation0: rotation,
            spin_speed,
            scale_mult,
            scale_keys: legacy_scales,
            color_keys: legacy_colors,
            mid_point: emitter.mid_point,
            cell,
            rows,
            cols,
            texture_slot,
            texture_slots,
            multi_texture,
            blend_mode: M2BlendMode::from_bits_retain(u16::from(emitter.blending_type)),
            mode,
            orientation,
            aux,
            scroll_phase,
            scroll_scale,
            tail_style: emitter.flags.bits() & M2_PARTICLE_TAIL_STYLE != 0,
            clamp_tail_to_age: emitter.flags.bits() & M2_PARTICLE_CLAMP_TAIL_TO_AGE != 0,
            tail_length: emitter.tail_length,
            multitex_use_modx4: emitter.flags.bits() & M2_PARTICLE_MULTITEX_USE_MODX4 != 0,
            multitex_use3_colors: emitter.flags.bits() & M2_PARTICLE_MULTITEX_USE_3_COLORS != 0,
        });
    }

    fn update_particles(
        &mut self,
        model: &M2Model,
        origins: &[[f32; 3]],
        emitter_matrices: &[[f32; 16]],
        follow_steps: &[[f32; 3]],
        dt: f32,
    ) {
        let scene_wind_hook = self.scene_wind_hook.clone();
        let scene_wind_phase = self.scene_wind_phase;
        let mut index = 0usize;
        while index < self.particles.len() {
            let emitter_index = self.particles[index].emitter_index;
            let flags = self
                .emitters
                .get(emitter_index)
                .map_or(0, |emitter| emitter.flags);
            let origin = origins.get(emitter_index).copied().unwrap_or([0.0; 3]);
            let follow = follow_steps.get(emitter_index).copied().unwrap_or([0.0; 3]);
            let wind_vector = model
                .particle_emitters
                .get(emitter_index)
                .map_or([0.0; 3], |emitter| emitter.wind_vector);
            let particle = &mut self.particles[index];
            particle.age += dt;
            if particle.age >= particle.lifetime {
                // Pinned `0x141a11a50` remove path: swap with tail and keep
                // the same index for the replacement.
                self.particles.swap_remove(index);
                continue;
            }
            update_particle_mode(particle, dt);
            if flags & (1 << 19) != 0 && 2.0 * dt < particle.age {
                particle.position[0] += follow[0];
                particle.position[1] += follow[1];
                particle.position[2] += follow[2];
            }
            let emitter_matrix = emitter_matrices.get(emitter_index).unwrap_or(&IDENTITY_4X4);
            let wind_delta = if flags & (1 << 30) != 0 {
                if let Some(hook) = &scene_wind_hook {
                    scene_wind_velocity_delta_with_matrix(
                        flags,
                        hook.sample(origin, scene_wind_phase),
                        dt,
                        emitter_matrix,
                    )
                } else {
                    [0.0; 3]
                }
            } else {
                high_force_velocity_delta(flags, wind_vector, dt)
            };
            for (velocity, delta) in particle.velocity.iter_mut().zip(wind_delta) {
                *velocity += delta;
                if velocity.abs() < 1e-8 {
                    *velocity = 0.0;
                }
            }
            let old_velocity = particle.velocity;
            integrate_particle(particle, dt);
            if motion_kill_dot(flags, particle.position, old_velocity, dt, origin) {
                self.particles.swap_remove(index);
                continue;
            }
            index += 1;
        }
    }

    fn step_ribbons(
        &mut self,
        model: &M2Model,
        animation: Option<&AnimationManager>,
        skinner: &Option<AnimationSkinner>,
        dt: f32,
    ) {
        for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
            let Some(visual) = ribbon_visual(model, &[], ribbon, index, animation, animation)
            else {
                continue;
            };
            let Some(state) = self.ribbons.get_mut(index) else {
                continue;
            };
            let visible = visual.visibility > 0.001;
            apply_ribbon_visibility(state, visible);
            prune_ribbon_state(state, dt);
            if !visible || visual.alpha <= 0.001 {
                continue;
            }
            let base_position = match skinner {
                Some(skinner) => {
                    let transformed =
                        skinner.transform_bone_point(ribbon.bone_index as usize, ribbon.position);
                    [transformed.x, transformed.y, transformed.z]
                }
                None => [ribbon.position.x, ribbon.position.y, ribbon.position.z],
            };
            let up = match skinner {
                Some(skinner) => {
                    let transformed = skinner.transform_bone_direction(
                        ribbon.bone_index as usize,
                        crate::common::C3Vector {
                            x: 0.0,
                            y: 0.0,
                            z: 1.0,
                        },
                    );
                    let direction = [transformed.x, transformed.y, transformed.z];
                    let length = (direction[0] * direction[0]
                        + direction[1] * direction[1]
                        + direction[2] * direction[2])
                        .sqrt();
                    if length > 1e-6 {
                        [
                            direction[0] / length,
                            direction[1] / length,
                            direction[2] / length,
                        ]
                    } else {
                        [0.0, 0.0, 1.0]
                    }
                }
                None => [0.0, 0.0, 1.0],
            };
            let center =
                ribbon_edge_center(base_position, up, visual.height_above, visual.height_below);
            let offset = ribbon_edge_offset(up, visual.height_above, visual.height_below);
            let top = [
                center[0] + offset[0],
                center[1] + offset[1],
                center[2] + offset[2],
            ];
            let bottom = [
                center[0] - offset[0],
                center[1] - offset[1],
                center[2] - offset[2],
            ];
            let duplicate = state.points.back().is_some_and(|last| {
                let last_center = ribbon_scale(
                    [
                        last.top[0] + last.bottom[0],
                        last.top[1] + last.bottom[1],
                        last.top[2] + last.bottom[2],
                    ],
                    0.5,
                );
                let delta = ribbon_sub(center, last_center);
                ribbon_dot(delta, delta) < 1e-8
            });
            if duplicate {
                continue;
            }
            let lifetime = ribbon.edge_lifetime.max(PINNED_RIBBON_MIN_LIFETIME);
            state.gravity_bounds_extension =
                ribbon_gravity_bounds_extension(lifetime, ribbon.gravity);
            state.points.push_back(SimRibbonPoint {
                top,
                bottom,
                remaining: lifetime,
            });
            state.entries.push_back(SimRibbonEntry {
                top_controls: [[0.0; 3]; 4],
                bottom_controls: [[0.0; 3]; 4],
                arc_length: 0.0,
                subdivision_factor: 1.0,
                remaining: lifetime,
            });
            while state.points.len() > PINNED_RIBBON_EDGE_CAPACITY {
                state.points.pop_front();
            }
            while state.entries.len() > PINNED_RIBBON_EDGE_CAPACITY {
                state.entries.pop_front();
            }
            let point_count = state.points.len();
            if point_count >= 2 && state.entries.len() >= 2 {
                let newest = state.points[point_count - 1];
                let previous = state.points[point_count - 2];
                let older = if point_count > 2 {
                    state.points[point_count - 3]
                } else {
                    previous
                };
                let controls = ribbon_control_points(
                    newest.top,
                    newest.bottom,
                    previous.top,
                    previous.bottom,
                    older.top,
                    older.bottom,
                );
                let newest_centerline = std::array::from_fn::<_, 4, _>(|index| {
                    ribbon_scale(
                        [
                            controls.newest_top[index][0] + controls.newest_bottom[index][0],
                            controls.newest_top[index][1] + controls.newest_bottom[index][1],
                            controls.newest_top[index][2] + controls.newest_bottom[index][2],
                        ],
                        0.5,
                    )
                });
                let previous_centerline = std::array::from_fn::<_, 4, _>(|index| {
                    ribbon_scale(
                        [
                            controls.previous_top[index][0] + controls.previous_bottom[index][0],
                            controls.previous_top[index][1] + controls.previous_bottom[index][1],
                            controls.previous_top[index][2] + controls.previous_bottom[index][2],
                        ],
                        0.5,
                    )
                });
                let newest_length =
                    ribbon_curve_length(controls.newest_top, controls.newest_bottom);
                let previous_length =
                    ribbon_curve_length(controls.previous_top, controls.previous_bottom);
                let newest_factor = ribbon_smoothing_factor(
                    newest_centerline,
                    (newest.top, newest.bottom),
                    (previous.top, previous.bottom),
                    newest_length,
                    1.0,
                );
                let previous_factor = ribbon_smoothing_factor(
                    previous_centerline,
                    (previous.top, previous.bottom),
                    (older.top, older.bottom),
                    previous_length,
                    1.0,
                );
                let entry_count = state.entries.len();
                let newest_entry = &mut state.entries[entry_count - 1];
                newest_entry.top_controls = controls.newest_top;
                newest_entry.bottom_controls = controls.newest_bottom;
                newest_entry.arc_length = newest_length;
                newest_entry.subdivision_factor = newest_factor;
                let previous_entry = &mut state.entries[entry_count - 2];
                previous_entry.top_controls = controls.previous_top;
                previous_entry.bottom_controls = controls.previous_bottom;
                previous_entry.arc_length = previous_length;
                previous_entry.subdivision_factor = previous_factor;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct RibbonVisual {
    uv_start: [f32; 2],
    uv_end: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    visibility: f32,
    height_above: f32,
    height_below: f32,
    texture_slot: usize,
    blend_mode: M2BlendMode,
}

fn apply_ribbon_visibility(state: &mut RibbonSimState, visible: bool) -> f32 {
    if state.visible == visible {
        return 0.0;
    }
    state.visible = visible;
    if visible || state.entries.is_empty() {
        return 0.0;
    }
    let mut remaining: Vec<f32> = state.entries.iter().map(|entry| entry.remaining).collect();
    let shift = ribbon_visibility_collapse(&mut remaining);
    for (entry, value) in state.entries.iter_mut().zip(&remaining) {
        entry.remaining = *value;
    }
    for point in &mut state.points {
        point.remaining -= shift;
    }
    state.time_offset = shift;
    shift
}

fn prune_ribbon_state(state: &mut RibbonSimState, dt: f32) -> f32 {
    for point in &mut state.points {
        point.remaining -= dt;
    }
    while state
        .points
        .front()
        .is_some_and(|point| point.remaining <= 0.0)
    {
        state.points.pop_front();
    }
    for entry in &mut state.entries {
        entry.remaining -= dt;
    }
    let mut last_expired = None;
    while state
        .entries
        .front()
        .is_some_and(|entry| entry.remaining <= 0.0)
    {
        last_expired = state.entries.pop_front().map(|entry| entry.remaining);
    }
    let visibility = match (last_expired, state.entries.front()) {
        (Some(expired), Some(active)) if active.remaining > 0.0 => {
            active.remaining / (active.remaining - expired)
        }
        _ => 1.0,
    }
    .clamp(0.0, 1.0);
    state.tail_visibility = visibility;
    visibility
}

fn ribbon_visual(
    model: &M2Model,
    data: &[u8],
    ribbon: &crate::chunks::ribbon_emitter::M2RibbonEmitter,
    index: usize,
    base_animation: Option<&AnimationManager>,
    animation: Option<&AnimationManager>,
) -> Option<RibbonVisual> {
    let texture_indices = if data.is_empty() {
        Vec::new()
    } else {
        read_u16_array(data, &ribbon.texture_indices)
    };
    let material_indices = if data.is_empty() {
        Vec::new()
    } else {
        read_u16_array(data, &ribbon.material_indices)
    };
    let texture_slot = if texture_indices.is_empty() {
        0
    } else {
        texture_indices[0] as usize
    };
    if texture_slot >= model.textures.len() {
        return None;
    }
    let material_index = material_indices.first().copied().unwrap_or(0) as usize;
    let blend_mode = M2BlendMode::from_bits_retain(
        model
            .materials
            .get(material_index)
            .map_or(4, |material| material.blend_mode.bits()),
    );
    let (color, alpha, visibility, height_above, height_below) =
        if let (Some(_base), Some(anim)) = (base_animation, animation) {
            let c = anim.get_ribbon_color(index);
            let visibility = anim.get_ribbon_visibility(index);
            let a = anim.get_ribbon_alpha(index) * visibility;
            (
                [c.r, c.g, c.b],
                a,
                visibility,
                anim.get_ribbon_height_above(index),
                anim.get_ribbon_height_below(index),
            )
        } else {
            let c = ribbon
                .color_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(crate::chunks::color_animation::M2Color {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                });
            let a = ribbon
                .alpha_animation
                .track
                .values
                .data
                .first()
                .map_or(1.0, |&value| f32::from(value) / 32767.0);
            let above = ribbon
                .height_above_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(0.0);
            let below = ribbon
                .height_below_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(0.0);
            ([c.r, c.g, c.b], a, 1.0, above, below)
        };
    let alpha = alpha.clamp(0.0, 1.0);
    let visibility = visibility.clamp(0.0, 1.0);
    let height_above = height_above.abs().max(0.0);
    let height_below = height_below.abs().max(0.0);
    let slot = animation.map_or(0, |anim| anim.get_ribbon_texture_slot(index));
    let rows = ribbon.texture_rows.max(1);
    let cols = ribbon.texture_cols.max(1);
    let slot = slot % rows.saturating_mul(cols).max(1);
    let cell_col = slot % cols;
    let cell_row = slot / cols;
    let u_min = cell_col as f32 / cols as f32;
    let u_max = (cell_col + 1) as f32 / cols as f32;
    let v_min = cell_row as f32 / rows as f32;
    let v_max = (cell_row + 1) as f32 / rows as f32;
    Some(RibbonVisual {
        uv_start: [u_min, v_min],
        uv_end: [u_max, v_max],
        color,
        alpha,
        visibility,
        height_above,
        height_below,
        texture_slot,
        blend_mode,
    })
}

fn emitter_matrix_for(skinner: &Option<AnimationSkinner>, bone_index: u16) -> [f32; 16] {
    skinner
        .as_ref()
        .and_then(|skinner| skinner.bone_transforms().get(bone_index as usize))
        .map_or(Mat4::IDENTITY.data, |matrix| *matrix.as_array())
}

fn update_particle_mode(particle: &mut SimParticle, dt: f32) {
    match particle.mode {
        1 => {
            let angular = [particle.aux[0], particle.aux[1], particle.aux[2]];
            let magnitude_squared =
                angular[0] * angular[0] + angular[1] * angular[1] + angular[2] * angular[2];
            let magnitude = magnitude_squared.sqrt();
            if magnitude > 1.0e-4 {
                let angle = magnitude * dt * 0.5;
                let (sin_angle, cos_angle) = angle.sin_cos();
                let scale = sin_angle / magnitude;
                let delta = [
                    angular[0] * scale,
                    angular[1] * scale,
                    angular[2] * scale,
                    cos_angle,
                ];
                particle.orientation = normalize_quaternion(quat_mul(particle.orientation, delta));
            }
        }
        2..=4 => {
            for index in 0..4 {
                let value = particle.scroll_phase[index] + particle.aux[index] * dt;
                particle.scroll_phase[index] = value - value.floor();
            }
        }
        _ => {}
    }
}

fn integrate_particle(particle: &mut SimParticle, dt: f32) {
    // Pinned `0x141a0b2c0`: integrate velocity/position, then drag and clamp
    // components below 1e-8 to zero.
    let old_velocity = particle.velocity;
    let acceleration = [0.0, 0.0, -particle.gravity];
    for ((velocity, position), (old_velocity, acceleration)) in particle
        .velocity
        .iter_mut()
        .zip(particle.position.iter_mut())
        .zip(old_velocity.into_iter().zip(acceleration))
    {
        *velocity += acceleration * dt;
        *position += old_velocity * dt + 0.5 * acceleration * dt * dt;
    }
    let drag_dt = (particle.drag * dt).clamp(0.0, 1.0);
    for velocity in &mut particle.velocity {
        *velocity -= *velocity * drag_dt;
        if velocity.abs() < 1e-8 {
            *velocity = 0.0;
        }
    }
}

/// Pinned M2 instance flag (`instance+0x84` bit 11) that forces particle
/// spawn mode `4` in `0x14195aa89`.
pub const M2_INSTANCE_FLAG_MODE4: u32 = 0x800;

/// Select the runtime particle spawn mode from `0x14195aa89`.
///
/// The instance creation flag `0x800` has highest priority and forces mode
/// `4`. Otherwise multi-texture emitter flags select mode `2` when bit 28 is
/// set and mode `3` when it is clear; model geometry selects mode `1`; all
/// other emitters use legacy mode `0`.
#[must_use]
pub fn runtime_particle_mode(emitter_flags: u32, model_geometry: bool, instance_flags: u32) -> u8 {
    if instance_flags & M2_INSTANCE_FLAG_MODE4 != 0 {
        4
    } else if emitter_flags & 0x1010_0000 != 0 {
        if emitter_flags & 0x1000_0000 != 0 {
            2
        } else {
            3
        }
    } else if model_geometry {
        1
    } else {
        0
    }
}

/// Translate 32-bit file emitter flags into the runtime 64-bit flag word
/// built by `0x14195aa89` (shared runtime bits 1/2/32, plus record mappings).
#[must_use]
pub fn runtime_particle_flags(file_flags: u32) -> u64 {
    let mut flags = 0x1_0000_0006_u64;
    if file_flags & 0x8000 == 0 {
        flags |= 1;
    }
    let mappings = [
        (0x10, 9),
        (0x40, 11),
        (0x20, 10),
        (0x800, 13),
        (0x1000, 14),
        (0x80, 12),
        (0x200, 16),
        (0x2000, 18),
        (0x4000, 19),
        (0x80000, 23),
        (0x2000000, 28),
        (0x4000000, 22),
        (0x8000000, 29),
        (0x20000, 2),
        (0x40000, 3),
        (0x400, 17),
        (0x2, 5),
        (0x4, 21),
    ];
    for (record_bit, runtime_bit) in mappings {
        if file_flags & record_bit != 0 {
            flags |= 1_u64 << runtime_bit;
        }
    }
    if file_flags & 0x8000_0000 != 0 {
        flags |= 1_u64 << 30;
    } else {
        flags |= 1_u64 << 31;
    }
    flags
}

fn emitter_origins(model: &M2Model, skinner: &Option<AnimationSkinner>) -> Vec<[f32; 3]> {
    model
        .particle_emitters
        .iter()
        .map(|emitter| {
            transform_particle_point(
                skinner.as_ref(),
                emitter.bone_index,
                [emitter.position.x, emitter.position.y, emitter.position.z],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_fade_matches_pinned_formula_and_flag_gate() {
        assert!((particle_spawn_fade(0, 50.0) - 1.0).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 62.5) - 0.75).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 200.0) - 0.25).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 0.0) - 1.0).abs() < 1e-6);
        assert!((particle_spawn_fade(1 << 22, 200.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pinned_lifetime_and_ribbon_limits_match_re() {
        assert!((pinned_particle_lifetime(0, 1.0, 0.5, 2.0) - 1.0).abs() < 1e-6);
        assert_eq!(pinned_particle_lifetime(i16::MIN, 1.0, 0.0, 1.0), 0.001);
        assert_eq!(PINNED_EFFECT_SUBSTEP_SECONDS, 0.1);
        assert_eq!(PINNED_RIBBON_EDGE_CAPACITY, 64);
        assert_eq!(PINNED_RIBBON_MIN_LIFETIME, 0.25);
    }

    #[test]
    fn motion_kill_dot_matches_pinned_bit12_and_bit9_branch() {
        let no_flag = 1 << 9;
        assert!(!motion_kill_dot(
            no_flag,
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [0.0, 0.0, 0.0]
        ));
        let bit12_bit9 = (1 << 12) | (1 << 9);
        assert!(motion_kill_dot(
            bit12_bit9,
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_bit9,
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_bit9,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [0.0, 0.0, 0.0]
        ));
        let bit12_only = 1 << 12;
        assert!(motion_kill_dot(
            bit12_only,
            [11.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_only,
            [9.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
    }

    #[test]
    fn pinned_spawn_common_and_shape_helpers_match_re() {
        assert_eq!(pinned_lifetime_seed(1.0), 32767);
        assert_eq!(pinned_lifetime_seed(-1.0), -32767);
        assert_eq!(pinned_lifetime_seed(0.0), 0);
        assert_eq!(pinned_lifetime_seed(0.5), 16384);
        assert_eq!(pinned_lifetime_seed(-0.5), -16383);
        assert!((pinned_spawn_age(0.05, 2.0) - 0.05).abs() < 1e-6);
        assert!((pinned_spawn_age(0.09, 0.1) - 0.09).abs() < 1e-6);
        assert!((pinned_spawn_age(0.0005, 0.0) - 0.0005).abs() < 1e-9);
        let up = pinned_spherical_direction(0.0, 0.0);
        assert!((up[0]).abs() < 1e-6 && (up[1]).abs() < 1e-6 && (up[2] - 1.0).abs() < 1e-6);
        let x = pinned_spherical_direction(std::f32::consts::FRAC_PI_2, 0.0);
        assert!((x[0] - 1.0).abs() < 1e-6 && x[1].abs() < 1e-6 && x[2].abs() < 1e-6);
        let y =
            pinned_spherical_direction(std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_2);
        assert!(y[0].abs() < 1e-6 && (y[1] - 1.0).abs() < 1e-6 && y[2].abs() < 1e-6);
        assert!((pinned_spawn_speed(2.0, 0.5, 0.5) - 2.5).abs() < 1e-6);
        let mode1 = pinned_spawn_mode1_aux(
            [1.0, 2.0, 3.0],
            [4.0, 5.0, 7.0],
            [0.5, 0.25, 0.75],
            [true, false, true],
            true,
        );
        assert!((mode1[0] - 2.5).abs() < 1e-6);
        assert!((mode1[1] + 3.75).abs() < 1e-6);
        assert!((mode1[2] - 7.0).abs() < 1e-6);
        assert!((pinned_fixed_6_9_to_f32(0x0200) - 1.0).abs() < 1e-6);
        assert!((pinned_fixed_6_9_to_f32(0x8200) + 1.0).abs() < 1e-6);
        assert!((pinned_fixed_6_9_to_f32(0x0010) - 0.03125).abs() < 1e-6);
        assert!((pinned_decode_multi_tex_scale(0x20) - 1.0).abs() < 1e-6);
        assert!((pinned_decode_multi_tex_scale(0x01) - 0.03125).abs() < 1e-6);
        let (uniforms, values) = pinned_spawn_mode2_aux(
            [[1.0, 1.0], [2.0, 1.0], [3.0, 1.0], [4.0, 1.0]],
            [0.1, 0.2, 0.3, 0.4],
            [0.5, -0.5],
        );
        assert_eq!(uniforms, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(values, [1.5, 2.5, 2.5, 3.5]);
    }

    #[test]
    fn mode2_aux_fields_reach_particle_samples() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                texture_index: 0,
                flags: crate::chunks::particle_emitter::M2ParticleFlags::from_bits_retain(
                    0x1010_0000,
                ),
                emitter_type: M2ParticleEmitterType::Plane,
                lifetime: 1.0,
                emission_rate: 10.0,
                ..Default::default()
            });
        let mut sim = M2EffectSimulator::new(&model, 11);
        for _ in 0..5 {
            sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        }
        let samples = sim.particle_samples();
        assert!(!samples.is_empty());
        assert!(samples.iter().any(|sample| {
            sample.mode == 2
                && sample.orientation == [0.0, 0.0, 0.0, 1.0]
                && sample.scroll_phase.iter().any(|value| *value != 0.0)
        }));
    }

    #[test]
    fn mode1_orientation_and_tumble_aux_are_integrated() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                texture_index: 0,
                emitter_type: M2ParticleEmitterType::Point,
                model_filename: crate::common::M2Array::new(2, 0),
                lifetime: 1.0,
                emission_rate: 10.0,
                tumble_min: [0.0, 0.0, 0.0],
                tumble_max: [1.0, 1.0, 1.0],
                ..Default::default()
            });
        let mut sim = M2EffectSimulator::new(&model, 19);
        for _ in 0..4 {
            sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        }
        let samples = sim.particle_samples();
        assert!(!samples.is_empty());
        assert!(samples.iter().all(|sample| sample.mode == 1));
        assert!(samples.iter().any(|sample| {
            sample.aux[0] >= 0.0
                && sample.aux[0] <= 1.0
                && sample.aux[1] >= 1.0
                && sample.aux[1] <= 2.0
                && sample.aux[2] >= 1.0
                && sample.aux[2] <= 2.0
        }));
        assert!(
            samples
                .iter()
                .any(|sample| sample.orientation != [0.0, 0.0, 0.0, 1.0])
        );
    }

    #[test]
    fn mode2_scroll_phases_and_velocities_follow_pinned_aux_ranges() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                texture_index: 0,
                flags: crate::chunks::particle_emitter::M2ParticleFlags::from_bits_retain(
                    0x1000_0000,
                ),
                emitter_type: M2ParticleEmitterType::Point,
                lifetime: 1.0,
                emission_rate: 10.0,
                multi_tex_scroll_mid: [[0x0400, 0x0200], [0x0100, 0x0300]],
                multi_tex_scroll_range: [[0x0100, 0x0080], [0x0040, 0x0200]],
                multi_tex_scale: [0x21, 0x42],
                ..Default::default()
            });
        let mut sim = M2EffectSimulator::new(&model, 23);
        sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        let first = sim.particle_samples();
        assert!(!first.is_empty());
        assert!(first.iter().all(|sample| sample.mode == 2));
        assert!(first.iter().all(|sample| {
            (sample.scroll_scale[0] - (1.0 + 1.0 / 32.0)).abs() < 1e-6
                && (sample.scroll_scale[1] - (2.0 + 2.0 / 32.0)).abs() < 1e-6
        }));
        assert!(first.iter().all(|sample| sample.aux[0] >= 1.5
            && sample.aux[0] <= 2.5
            && sample.aux[1] >= 0.75
            && sample.aux[1] <= 1.25
            && sample.aux[2] >= 0.375
            && sample.aux[2] <= 0.625
            && sample.aux[3] >= 0.5
            && sample.aux[3] <= 2.5));
        let phases_before: Vec<_> = first.iter().map(|sample| sample.scroll_phase).collect();
        sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        let second = sim.particle_samples();
        assert!(
            second
                .iter()
                .zip(phases_before.iter())
                .any(|(sample, before)| sample.scroll_phase != *before)
        );
        assert!(second.iter().all(|sample| {
            sample
                .scroll_phase
                .iter()
                .all(|phase| (0.0..1.0).contains(phase))
        }));
    }

    #[test]
    fn runtime_particle_mode_selects_mode4_from_instance_flag() {
        assert_eq!(runtime_particle_mode(0, false, 0), 0);
        assert_eq!(runtime_particle_mode(0, true, 0), 1);
        assert_eq!(runtime_particle_mode(0x1000_0000, false, 0), 2);
        assert_eq!(runtime_particle_mode(0x1000_0000, true, 0), 2);
        assert_eq!(runtime_particle_mode(0x0010_0000, false, 0), 3);
        assert_eq!(runtime_particle_mode(0x0010_0000, true, 0), 3);
        assert_eq!(runtime_particle_mode(0, false, M2_INSTANCE_FLAG_MODE4), 4);
        assert_eq!(runtime_particle_mode(0, true, M2_INSTANCE_FLAG_MODE4), 4);
        assert_eq!(
            runtime_particle_mode(0x1000_0000, false, M2_INSTANCE_FLAG_MODE4),
            4
        );
        assert_eq!(
            runtime_particle_mode(0x0010_0000, false, M2_INSTANCE_FLAG_MODE4),
            4
        );
        assert_eq!(runtime_particle_mode(0, false, 0x2000), 0);
    }

    #[test]
    fn mode4_instance_flag_overrides_emitter_mode_selection() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        for flags in [0x1000_0000, 0] {
            model
                .particle_emitters
                .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                    texture_index: 0,
                    flags: crate::chunks::particle_emitter::M2ParticleFlags::from_bits_retain(
                        flags,
                    ),
                    emitter_type: M2ParticleEmitterType::Point,
                    lifetime: 1.0,
                    emission_rate: 10.0,
                    multi_tex_scale: [0x21, 0x42],
                    ..Default::default()
                });
        }
        let mut default_sim = M2EffectSimulator::new(&model, 29);
        assert_eq!(default_sim.instance_flags(), 0);
        default_sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        let default_samples = default_sim.particle_samples();
        let mut default_modes: Vec<u8> = default_samples.iter().map(|s| s.mode).collect();
        default_modes.sort_unstable();
        assert_eq!(default_modes, [0, 2]);

        let mut sim = M2EffectSimulator::new(&model, 29);
        sim.set_instance_flags(M2_INSTANCE_FLAG_MODE4);
        assert_eq!(sim.instance_flags(), M2_INSTANCE_FLAG_MODE4);
        sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        let samples = sim.particle_samples();
        assert!(!samples.is_empty());
        assert!(samples.iter().all(|sample| sample.mode == 4));
        assert!(samples.iter().all(|sample| {
            sample
                .scroll_phase
                .iter()
                .all(|phase| (0.0..1.0).contains(phase))
                && (sample.scroll_scale[0] - (1.0 + 1.0 / 32.0)).abs() < 1e-6
                && (sample.scroll_scale[1] - (2.0 + 2.0 / 32.0)).abs() < 1e-6
        }));
    }

    #[test]
    fn particle_texture_slots_unpack_multi_texture_indices() {
        assert_eq!(particle_texture_slots(0, 3, 8), [Some(3), None, None]);
        assert_eq!(particle_texture_slots(0, 9, 8), [None, None, None]);
        let packed = 3 | (1 << 5) | (2 << 10);
        assert_eq!(
            particle_texture_slots(M2_PARTICLE_MULTI_TEXTURE, packed, 4),
            [Some(3), Some(1), Some(2)]
        );
        let invalid = 3 | (9 << 5);
        assert_eq!(
            particle_texture_slots(M2_PARTICLE_MULTI_TEXTURE, invalid, 4),
            [Some(3), None, Some(0)]
        );
    }

    #[test]
    fn multi_texture_emitter_samples_packed_slots_and_scroll_layers() {
        let mut model = M2Model::default();
        for _ in 0..4 {
            model.textures.push(crate::chunks::texture::M2Texture::new(
                crate::chunks::texture::M2TextureType::Hardcoded,
                crate::common::M2ArrayString::default(),
            ));
        }
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                texture_index: 3 | (1 << 5) | (2 << 10),
                flags: crate::chunks::particle_emitter::M2ParticleFlags::from_bits_retain(
                    M2_PARTICLE_MULTI_TEXTURE,
                ),
                emitter_type: M2ParticleEmitterType::Point,
                lifetime: 1.0,
                emission_rate: 10.0,
                multi_tex_scale: [0x21, 0x42],
                multi_tex_scroll_mid: [[0x0400, 0x0200], [0x0100, 0x0300]],
                multi_tex_scroll_range: [[0x0100, 0x0080], [0x0040, 0x0200]],
                ..Default::default()
            });
        let mut sim = M2EffectSimulator::new(&model, 31);
        sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        let samples = sim.particle_samples();
        assert!(!samples.is_empty());
        assert!(samples.iter().all(|sample| {
            sample.mode == 2
                && sample.multi_texture
                && sample.texture_slot == 3
                && sample.texture_slots == [Some(3), Some(1), Some(2)]
                && (sample.scroll_scale[0] - (1.0 + 1.0 / 32.0)).abs() < 1e-6
                && (sample.scroll_scale[1] - (2.0 + 2.0 / 32.0)).abs() < 1e-6
        }));
    }

    #[test]
    fn pinned_spline_sampling_matches_catmull_rom_endpoints_and_tangent() {
        let mut bytes = Vec::new();
        for point in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]] {
            for value in point {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let (start, tangent_start) = pinned_spline_sample(&bytes, 0.0);
        assert_eq!(start, [0.0, 0.0, 0.0]);
        assert!(tangent_start[0] > 0.0);
        let (end, tangent_end) = pinned_spline_sample(&bytes, 1.0);
        assert!((end[0] - 2.0).abs() < 1e-6 && (end[1] - 1.0).abs() < 1e-6);
        assert!(tangent_end[0] > 0.0);
        let (mid, _) = pinned_spline_sample(&bytes, 0.5);
        assert!((mid[0] - 1.0).abs() < 1e-5);
        let (empty, empty_tangent) = pinned_spline_sample(&[], 0.5);
        assert_eq!(empty, [0.0; 3]);
        assert_eq!(empty_tangent, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn basis_quaternion_matches_pinned_matrix_conversion() {
        let angle = std::f32::consts::FRAC_PI_6;
        let (sin, cos) = angle.sin_cos();
        let matrix = [
            cos, -sin, 0.0, 0.0, sin, cos, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        let q = pinned_basis_quaternion(&matrix);
        let half = angle * 0.5;
        assert!(q[0].abs() < 1e-5);
        assert!(q[1].abs() < 1e-5);
        assert!((q[2] + half.sin()).abs() < 1e-5);
        assert!((q[3] - half.cos()).abs() < 1e-5);
    }

    #[test]
    fn scene_wind_bit30_branch_matches_pinned_scaling_and_hook() {
        let sample = SceneWindSample {
            vector: [2.0, -4.0, 6.0],
            scalar: 0.5,
        };
        assert_eq!(
            scene_wind_velocity_delta(1 << 30, sample, 1.0),
            [0.5, -1.0, 1.5]
        );
        assert_eq!(scene_wind_velocity_delta(0, sample, 1.0), [0.0; 3]);
        let matrix = [
            2.0_f32, 0.5, 0.0, 0.0, 0.0, 3.0, 1.0, 0.0, 0.0, 0.0, 4.0, 0.0, 10.0, 20.0, 30.0, 1.0,
        ];
        let rotated = scene_wind_velocity_delta_with_matrix(
            (1 << 30) | (1 << 9),
            SceneWindSample {
                vector: [0.0, 1.0, 0.0],
                scalar: 2.0,
            },
            1.0,
            &matrix,
        );
        assert!((rotated[0] + 0.083_333_3).abs() < 1e-5);
        assert!((rotated[1] - 0.333_333_3).abs() < 1e-5);
        assert!(rotated[2].abs() < 1e-6);
        let singular = [0.0_f32; 16];
        assert_eq!(
            pinned_scene_wind_matrix_transform(&singular, [1.0, 2.0, 3.0]),
            [1.0, 2.0, 3.0]
        );
        assert_eq!(
            high_force_velocity_delta(1 << 30, [2.0, -4.0, 6.0], 1.0),
            [0.0; 3]
        );

        #[derive(Debug)]
        struct ConstantWind;
        impl SceneWindHook for ConstantWind {
            fn sample(&self, position: [f32; 3], phase: u8) -> SceneWindSample {
                assert_eq!(phase, 7);
                assert_eq!(position, [1.0, 2.0, 3.0]);
                SceneWindSample {
                    vector: [1.0, 2.0, 3.0],
                    scalar: 2.0,
                }
            }
        }

        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        model
            .particle_emitters
            .push(crate::chunks::particle_emitter::M2ParticleEmitter {
                texture_index: 0,
                flags: crate::chunks::particle_emitter::M2ParticleFlags::from_bits_retain(
                    0x8000_0000,
                ),
                emitter_type: M2ParticleEmitterType::Point,
                position: crate::common::C3Vector {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
                lifetime: 1.0,
                emission_rate: 10.0,
                ..Default::default()
            });
        let mut sim = M2EffectSimulator::new(&model, 7);
        assert!(!sim.has_scene_wind_hook());
        sim.set_scene_wind_phase(7);
        sim.set_scene_wind_hook(Some(Arc::new(ConstantWind)));
        assert!(sim.has_scene_wind_hook());
        for _ in 0..5 {
            sim.step(&model, None, 0.1, 1.0, 1.0, 32);
        }
        assert!(sim.particle_count() > 0);
    }

    #[test]
    fn ribbon_gravity_bounds_and_edge_center_match_pinned_math() {
        let extension = ribbon_gravity_bounds_extension(0.5, 4.0);
        assert!((extension - 1.5).abs() < 1e-6);
        assert_eq!(ribbon_gravity_bounds_extension(0.5, -4.0), 0.0);
        assert_eq!(ribbon_gravity_bounds_extension(0.5, 1e-8), 0.0);
        let center = ribbon_edge_center([1.0, 2.0, 3.0], [0.0, 0.0, 1.0], 0.75, 0.25);
        assert_eq!(center, [1.0, 2.0, 3.25]);
        let offset = ribbon_edge_offset([0.0, 0.0, 1.0], 0.75, 0.25);
        assert_eq!(offset, [0.0, 0.0, 0.5]);
    }

    #[test]
    fn ribbon_generator_helpers_match_pinned_math() {
        let linear = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
        ];
        assert!((ribbon_curve_arc_length(linear) - 3.0).abs() < 1e-6);
        assert!(ribbon_curve_arc_length([[0.0; 3]; 4]).abs() < 1e-6);

        let controls = ribbon_control_points(
            [2.0, 0.0, 0.0],
            [2.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, -1.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
        );
        let newest_x: Vec<f32> = controls.newest_top.iter().map(|point| point[0]).collect();
        for (actual, expected) in newest_x.iter().zip([2.0, 1.833_333_4, 1.666_666_7, 1.5]) {
            assert!((actual - expected).abs() < 1e-5);
        }
        let previous_x: Vec<f32> = controls.previous_top.iter().map(|point| point[0]).collect();
        for (actual, expected) in previous_x.iter().zip([1.5, 1.175, 0.825, 0.5]) {
            assert!((actual - expected).abs() < 1e-5);
        }
        let newest_length = ribbon_curve_length(controls.newest_top, controls.newest_bottom);
        let previous_length = ribbon_curve_length(controls.previous_top, controls.previous_bottom);
        assert!((newest_length - 0.5).abs() < 1e-5);
        assert!((previous_length - 1.0).abs() < 1e-5);

        let centerline = [
            [2.0, 0.0, 0.0],
            [1.833_333_4, 0.0, 0.0],
            [1.666_666_7, 0.0, 0.0],
            [1.5, 0.0, 0.0],
        ];
        let factor = ribbon_smoothing_factor(
            centerline,
            ([2.0, 0.0, 0.0], [2.0, 0.0, -1.0]),
            ([1.0, 0.0, 0.0], [1.0, 0.0, -1.0]),
            5.0,
            1.0,
        );
        assert!((factor - 2.0).abs() < 1e-6);

        let coefficients = ribbon_bezier_coefficients(controls.newest_top);
        assert!((coefficients[0][0] - 2.0).abs() < 1e-6);
        assert!((coefficients[1][0] + 0.5).abs() < 1e-5);
        assert!(coefficients[2][0].abs() < 1e-5);
        assert!(coefficients[3][0].abs() < 1e-5);
        let midpoint = ribbon_bezier_point(controls.newest_top, 0.5);
        assert!((midpoint[0] - 1.75).abs() < 1e-5);

        assert_eq!(ribbon_tessellation_segments(0.5, 1.0), 2);
        assert_eq!(ribbon_tessellation_segments(5.9, 1.0), 5);
        assert_eq!(ribbon_tessellation_segments(1000.0, 1.0), 256);

        let (u_start, inverse) = ribbon_draw_u_parameters(1.0);
        assert!(u_start.abs() < 1e-6);
        assert!((inverse - 1.0).abs() < 1e-6);
        let (u_start, inverse) = ribbon_draw_u_parameters(0.1);
        assert!((u_start - 0.5).abs() < 1e-6);
        assert!((inverse - 5.0).abs() < 1e-6);
        assert!((ribbon_draw_lod_scale(5.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((ribbon_draw_lod_scale(38.5, 1.0) - 0.55).abs() < 1e-5);
        assert!((ribbon_draw_lod_scale(1000.0, 1.0) - 0.1).abs() < 1e-6);
        assert_eq!(ribbon_draw_segments(10.0, 1.0, 1.0), 10);
        assert_eq!(ribbon_draw_segments(5.0, 1000.0, 1.0), 2);
        assert_eq!(ribbon_draw_gravity_offset(1.0, 0.5, 0.0, 1e-8), 0.0);
        assert!((ribbon_draw_gravity_offset(1.0, 0.5, 0.0, 4.0) - 1.5).abs() < 1e-6);
        assert!((ribbon_draw_gravity_offset(1.0, 0.5, 0.25, 4.0) - 0.375).abs() < 1e-6);
        assert!((ribbon_draw_gravity_offset(1.0, 0.5, 0.0, -4.0) + 1.5).abs() < 1e-6);
        assert!((ribbon_draw_terminal_scale(1.0, 2) - 2.0001).abs() < 1e-4);
        assert!((ribbon_draw_terminal_scale(0.5, 2) - 1.00005).abs() < 1e-4);
        let unpacked = ribbon_draw_unpack_color(0x1122_3344);
        assert!((unpacked[0] - 34.0 / 255.0).abs() < 1e-6);
        assert!((unpacked[1] - 51.0 / 255.0).abs() < 1e-6);
        assert!((unpacked[2] - 68.0 / 255.0).abs() < 1e-6);
        assert!((unpacked[3] - 17.0 / 255.0).abs() < 1e-6);
        let params = [0.5, 0.25, 1.0, 0.5];
        let (alpha_family, secondary) = ribbon_draw_pack_colors(u32::MAX, u32::MAX, params, 0);
        assert_eq!(alpha_family, secondary);
        assert!((alpha_family[0] - 0.25).abs() < 1e-6);
        assert!((alpha_family[1] - 0.125).abs() < 1e-6);
        assert!((alpha_family[2] - 0.5).abs() < 1e-6);
        assert!((alpha_family[3] - 0.5).abs() < 1e-6);
        let (opaque_family, _) = ribbon_draw_pack_colors(u32::MAX, u32::MAX, params, 2);
        assert!((opaque_family[0] - 0.25).abs() < 1e-6);
        assert!((opaque_family[3] - 1.0).abs() < 1e-6);
        let (additive_family, _) = ribbon_draw_pack_colors(u32::MAX, u32::MAX, params, 3);
        assert!((additive_family[0] - 0.5).abs() < 1e-6);
        assert!((additive_family[3] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn ribbon_simulator_generates_curves_and_cumulative_uv() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        let mut emitter = crate::chunks::ribbon_emitter::M2RibbonEmitter::new();
        emitter.edge_lifetime = 1.0;
        emitter.gravity = 4.0;
        emitter.texture_rows = 1;
        emitter.texture_cols = 1;
        model.ribbon_emitters.push(emitter);
        let mut simulator = M2EffectSimulator::new(&model, 7);
        for step in 0..4 {
            model.ribbon_emitters[0].position.x = step as f32;
            simulator.step(&model, None, 0.1, 1.0, 1.0, 1);
        }
        let samples = simulator.ribbon_samples(&model, &[], None, None);
        assert_eq!(samples.len(), 4);
        assert!(samples.iter().all(|sample| sample.curve.is_some()));
        assert!(samples[0].uv_start[0].abs() < 1e-5);
        assert!((samples[3].uv_end[0] - 1.0).abs() < 1e-5);
        for pair in samples.windows(2) {
            assert!((pair[0].uv_end[0] - pair[1].uv_start[0]).abs() < 1e-5);
        }
        let max_factor = samples
            .iter()
            .map(|sample| sample.curve.unwrap().subdivision_factor)
            .fold(1.0_f32, f32::max);
        for sample in &samples {
            let curve = sample.curve.unwrap();
            assert!(curve.arc_length > 0.0);
            assert!(curve.draw_subdivision_factor >= max_factor);
            assert_eq!(curve.ribbon_group, 0);
            assert_eq!(curve.gravity_axis, [0.0, 0.0, 1.0]);
            assert!(curve.remaining > 0.0);
        }
        assert!(
            samples
                .iter()
                .any(|sample| sample.curve.unwrap().gravity_offset > 0.0)
        );
        let before: Vec<f32> = samples
            .iter()
            .map(|sample| sample.curve.unwrap().gravity_offset)
            .collect();
        let oldest_remaining = samples[3].curve.unwrap().remaining;
        let shift = simulator.set_ribbon_visibility(0, false);
        assert!((shift - oldest_remaining).abs() < 1e-5);
        assert!((simulator.ribbon_time_offsets()[0] - shift).abs() < 1e-5);
        let after = simulator.ribbon_samples(&model, &[], None, None);
        assert_eq!(after.len(), 3);
        for (after_sample, before_offset) in after.iter().zip(&before) {
            assert!((after_sample.curve.unwrap().gravity_offset - before_offset).abs() < 1e-5);
        }
    }

    #[test]
    fn ribbon_visibility_collapse_matches_pinned_shift() {
        let mut remaining = [0.1, 0.3, 0.5];
        let shift = ribbon_visibility_collapse(&mut remaining);
        assert!((shift - 0.1).abs() < 1e-6);
        assert!(remaining[0].abs() < 1e-6);
        assert!((remaining[1] - 0.2).abs() < 1e-6);
        assert!((remaining[2] - 0.4).abs() < 1e-6);
        let mut empty = [0.0, -1.0];
        assert_eq!(ribbon_visibility_collapse(&mut empty), 0.0);
    }

    #[test]
    fn ribbon_tail_visibility_fades_after_expiry() {
        let mut model = M2Model::default();
        model.textures.push(crate::chunks::texture::M2Texture::new(
            crate::chunks::texture::M2TextureType::Hardcoded,
            crate::common::M2ArrayString::default(),
        ));
        let mut emitter = crate::chunks::ribbon_emitter::M2RibbonEmitter::new();
        emitter.edge_lifetime = 1.0;
        emitter.texture_rows = 1;
        emitter.texture_cols = 1;
        model.ribbon_emitters.push(emitter);
        let mut simulator = M2EffectSimulator::new(&model, 11);
        for step in 0..5 {
            model.ribbon_emitters[0].position.x = step as f32;
            simulator.step(&model, None, 0.3, 1.0, 1.0, 1);
        }
        let samples = simulator.ribbon_samples(&model, &[], None, None);
        let tail = samples
            .last()
            .and_then(|sample| sample.curve)
            .expect("ribbon curve");
        assert!((tail.tail_visibility - 1.0 / 3.0).abs() < 1e-4);
        assert!(
            samples
                .iter()
                .any(|sample| sample.curve.unwrap().tail_visibility > 0.0)
        );
    }

    #[test]
    fn high_force_and_follow_match_pinned_branches() {
        let wind = [2.0, -4.0, 6.0];
        assert_eq!(
            high_force_velocity_delta(1 << 31, wind, 0.5),
            [0.5, -1.0, 1.5]
        );
        assert_eq!(high_force_velocity_delta(1 << 30, wind, 0.5), [0.0; 3]);
        assert_eq!(high_force_velocity_delta(0, wind, 0.5), [0.0; 3]);
        let follow = emitter_follow_vector([7.0, 0.0, 0.0], 1.0, 2.5, 0.7, 7.0, 0.9);
        assert!((follow[0] - 6.3).abs() < 1e-5);
        assert_eq!(follow[1], 0.0);
        let clamped = emitter_follow_vector([100.0, 0.0, 0.0], 1.0, 2.5, 0.7, 7.0, 0.9);
        assert_eq!(clamped[0], 100.0);
        let parallel = emitter_follow_vector([4.0, 0.0, 0.0], 1.0, 5.0, 0.5, 5.0, 0.5);
        assert!((parallel[0] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn bone_geometry_entries_build_pinned_frames_and_parent_links() {
        let mut model = M2Model::default();
        let mut root = crate::chunks::bone::M2Bone::new(0, -1);
        root.pivot = C3Vector {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let mut child = crate::chunks::bone::M2Bone::new(1, 0);
        child.pivot = C3Vector {
            x: 0.0,
            y: 0.0,
            z: 2.0,
        };
        let mut excluded = crate::chunks::bone::M2Bone::new(2, 0);
        excluded.flags = crate::chunks::bone::M2BoneFlags::from_bits_retain(0x800);
        model.bones = vec![root, child, excluded];
        let entries = pinned_bone_geometry_entries(&model);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].bone_index, 0);
        assert_eq!(entries[0].parent_index, None);
        assert_eq!(entries[0].frame_a, [1.0, 0.0, 0.0]);
        assert_eq!(entries[0].frame_b, [0.0, 0.0, 1.0]);
        assert_eq!(entries[1].bone_index, 1);
        assert_eq!(entries[1].parent_index, Some(0));
        assert_eq!(entries[1].parent_pivot, Some([0.0, 0.0, 0.0]));
        assert_eq!(entries[1].frame_a, [1.0, 0.0, 0.0]);
        assert_eq!(entries[1].frame_b, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn bone_shape_spawn_samples_geometry_parent_blend_and_frame_offset() {
        let entry = BoneGeometryEntry {
            bone_index: 1,
            parent_index: Some(0),
            pivot: [0.0, 0.0, 2.0],
            parent_pivot: Some([0.0, 0.0, 0.0]),
            frame_a: [1.0, 0.0, 0.0],
            frame_b: [0.0, 1.0, 0.0],
        };
        let geometry = [entry];
        let mut rng = ParticleRng::new(7);
        let (position, velocity) = pinned_shape_spawn(
            M2ParticleEmitterType::Bone,
            3.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0,
            &[],
            &geometry,
            None,
            &mut rng,
        );
        assert_eq!(position, [0.0, 0.0, 2.0]);
        assert_eq!(velocity, [0.0, 0.0, 3.0]);

        let mut rng = ParticleRng::new(7);
        let (blended, _) = pinned_shape_spawn(
            M2ParticleEmitterType::Bone,
            3.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            M2_PARTICLE_BONE_PARENT_BLEND,
            &[],
            &geometry,
            None,
            &mut rng,
        );
        assert!(blended[2] >= 0.0 && blended[2] <= 2.0);
        assert!((blended[2] - 2.0).abs() > 1e-4);

        let mut rng = ParticleRng::new(9);
        let (offset, _) = pinned_shape_spawn(
            M2ParticleEmitterType::Bone,
            1.0,
            0.0,
            0.0,
            0.0,
            1.0,
            1.0,
            0.0,
            0,
            &[],
            &geometry,
            None,
            &mut rng,
        );
        let dx = offset[0];
        let dy = offset[1];
        let dz = offset[2] - 2.0;
        assert!((dx * dx + dy * dy + dz * dz - 1.0).abs() < 1e-4);
    }

    #[test]
    fn runtime_flags_map_continuous_and_effect_bits() {
        let base = runtime_particle_flags(0);
        assert_eq!(base & 0x1_0000_0003, 0x1_0000_0003);
        assert_eq!(base & (1 << 28), 0);
        assert_eq!(runtime_particle_flags(0x200_0000) & (1 << 28), 1 << 28);
        assert_eq!(runtime_particle_flags(0x400_0000) & (1 << 22), 1 << 22);
        assert_eq!(runtime_particle_flags(0x8000) & 1, 0);
        assert_eq!(runtime_particle_flags(0x800) & (1 << 13), 1 << 13);
    }
}
