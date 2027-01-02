//! Pinned 1.60.1/71619 WMO group light-set range streams.
//!
//! Four `MapAnima.cpp` consumers iterate 8-byte range records stored in
//! `MLSP`, `MLSS`, `MLSK`, and `MLSO`:
//!
//! - `MLSP` (`+0x130`, count `+0x168`) -> `MOLP` (`+0xd0`, 44-byte
//!   records, kind `0`) at `0x141c53150..0x141c5356c`;
//! - `MLSS` (`+0x138`, count `+0x174`) -> `MOLS` (`+0xe0`, 56-byte
//!   records, kind `1`) at `0x141c53570..0x141c539c4`;
//! - `MLSK` (`+0x140`, count `+0x170`) -> `MOP2` (`+0xd8`, 96-byte
//!   records, kind `2`) at `0x141c539d0..0x141c53ec9`;
//! - `MLSO` (`+0x148`, count `+0x178`) -> `MOS2` (`+0xe8`, 108-byte
//!   records, kind `3`) at `0x141c53ed0..0x141c54348`.
//!
//! Each 8-byte record is `{u32 first, u32 count}`. The consumer treats
//! record index `0` as always visible and tests higher record indices
//! against a visibility bitmask at `job+0x1f0`.
//!
//! This module is a clean-room transcription of the recovered range
//! resolution and light-record field offsets. It does not execute client
//! code.

use crate::chunks::WmoGroupPairRecord;

/// Fixed 8-byte `MLSP`/`MLSS`/`MLSK`/`MLSO` range record size.
pub const WMO_LIGHT_SET_RANGE_SIZE: usize = 8;

/// Offset of the visibility bitmask array in the active job object.
pub const WMO_LIGHT_SET_VISIBILITY_OFFSET: usize = 0x1f0;

/// Pinned 8-byte `{first, count}` window into one group light array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WmoLightSetRange {
    pub first: u32,
    pub count: u32,
}

impl WmoLightSetRange {
    /// Decode one pinned 8-byte range record (`first` at `+0`, `count`
    /// at `+4`).
    #[must_use]
    pub fn from_record(record: &WmoGroupPairRecord) -> Self {
        Self::from_bytes(record)
    }

    /// Decode one pinned 8-byte range record from a byte slice.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let read_u32 = |offset: usize| -> u32 {
            u32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        Self {
            first: read_u32(0),
            count: read_u32(4),
        }
    }

    /// Saturating end index (`first + count`) as the consumer computes it.
    #[must_use]
    pub fn requested_end(self) -> u64 {
        u64::from(self.first).saturating_add(u64::from(self.count))
    }
}

/// One pinned group light stream pairing a range chunk with its source
/// light array.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WmoLightSetStream {
    /// `MLSP` ranges over 44-byte `MOLP` point lights (consumer kind 0).
    Molp,
    /// `MLSS` ranges over 56-byte `MOLS` spot lights (consumer kind 1).
    Mols,
    /// `MLSK` ranges over 96-byte `MOP2` animated point lights (kind 2).
    Mop2,
    /// `MLSO` ranges over 108-byte `MOS2` animated lights (kind 3).
    Mos2,
}

impl WmoLightSetStream {
    /// All four streams in pinned consumer kind order.
    pub const ALL: [Self; 4] = [Self::Molp, Self::Mols, Self::Mop2, Self::Mos2];

    /// Four-character range chunk tag.
    #[must_use]
    pub const fn range_chunk(self) -> &'static str {
        match self {
            Self::Molp => "MLSP",
            Self::Mols => "MLSS",
            Self::Mop2 => "MLSK",
            Self::Mos2 => "MLSO",
        }
    }

    /// Four-character source light chunk tag.
    #[must_use]
    pub const fn source_chunk(self) -> &'static str {
        match self {
            Self::Molp => "MOLP",
            Self::Mols => "MOLS",
            Self::Mop2 => "MOP2",
            Self::Mos2 => "MOS2",
        }
    }

    /// Consumer entry kind byte stored at `entry+0x30`.
    #[must_use]
    pub const fn pinned_kind_code(self) -> u8 {
        match self {
            Self::Molp => 0,
            Self::Mols => 1,
            Self::Mop2 => 2,
            Self::Mos2 => 3,
        }
    }

    /// Pinned source light record size in bytes.
    #[must_use]
    pub const fn record_stride(self) -> usize {
        match self {
            Self::Molp => 0x2c,
            Self::Mols => 0x38,
            Self::Mop2 => 0x60,
            Self::Mos2 => 0x6c,
        }
    }

    /// Whether the source record carries the `+0x34` consumer parameter.
    #[must_use]
    pub const fn has_tail_parameter(self) -> bool {
        !matches!(self, Self::Molp)
    }

    /// Resolve a range chunk tag to its stream.
    #[must_use]
    pub fn from_range_chunk(chunk: &str) -> Option<Self> {
        match chunk {
            "MLSP" => Some(Self::Molp),
            "MLSS" => Some(Self::Mols),
            "MLSK" => Some(Self::Mop2),
            "MLSO" => Some(Self::Mos2),
            _ => None,
        }
    }

    /// Resolve a source light chunk tag to its stream.
    #[must_use]
    pub fn from_source_chunk(chunk: &str) -> Option<Self> {
        match chunk {
            "MOLP" => Some(Self::Molp),
            "MOLS" => Some(Self::Mols),
            "MOP2" => Some(Self::Mop2),
            "MOS2" => Some(Self::Mos2),
            _ => None,
        }
    }

    /// Decode the shared light fields consumed by the pinned light-set
    /// loops.
    ///
    /// The consumer reads the light index at `+0x00`, transforms the
    /// position at `+0x08..+0x14`, uses the attenuation/range value at
    /// `+0x18`, and reads the rotation vector at `+0x20..+0x2c`. The
    /// common light record header carries the BGRA color at `+0x04`,
    /// attenuation start at `+0x14`, and intensity at `+0x1c`; streams
    /// with larger records expose the `+0x34` parameter.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn decode_light(self, bytes: &[u8]) -> Option<WmoLightSetLight> {
        if bytes.len() < self.record_stride() {
            return None;
        }
        let read_f32 = |offset: usize| -> f32 {
            f32::from_le_bytes([
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ])
        };
        Some(WmoLightSetLight {
            light_index: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            color_bgra: [bytes[4], bytes[5], bytes[6], bytes[7]],
            position: [read_f32(0x08), read_f32(0x0c), read_f32(0x10)],
            attenuation_start: read_f32(0x14),
            attenuation_end: read_f32(0x18),
            intensity: read_f32(0x1c),
            rotation: [read_f32(0x20), read_f32(0x24), read_f32(0x28)],
            tail_parameter: self.has_tail_parameter().then(|| read_f32(0x34)),
        })
    }
}

/// Decoded shared fields of one pinned group light record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoLightSetLight {
    /// Light index/identifier at record `+0x00` (stored at entry `+0x28`).
    pub light_index: u32,
    /// BGRA color bytes at record `+0x04`.
    pub color_bgra: [u8; 4],
    /// Local light position at record `+0x08..+0x14`.
    pub position: [f32; 3],
    /// Attenuation start at record `+0x14`.
    pub attenuation_start: f32,
    /// Attenuation/range end at record `+0x18` (distance cull radius).
    pub attenuation_end: f32,
    /// Light intensity at record `+0x1c`.
    pub intensity: f32,
    /// Euler rotation vector at record `+0x20..+0x2c`.
    pub rotation: [f32; 3],
    /// Consumer parameter at record `+0x34` for `MOLS`/`MOP2`/`MOS2`.
    pub tail_parameter: Option<f32>,
}

/// Whether a pinned range record index passes the `job+0x1f0` visibility
/// bitmask test.
///
/// The consumer skips the bit test when the 16-bit record index is zero
/// (`test ax, ax`), so record index `0` is always visible. Higher record
/// indices select word `index >> 6` and bit `index & 0x3f`; a missing
/// mask word is treated as not visible.
#[must_use]
pub fn pinned_light_set_record_visible(record_index: usize, visible_masks: &[u64]) -> bool {
    let index = record_index & 0xffff;
    if index == 0 {
        return true;
    }
    let word = index >> 6;
    let bit = index & 0x3f;
    visible_masks
        .get(word)
        .is_some_and(|mask| mask & (1_u64 << bit) != 0)
}

/// One visible, non-empty resolved light-set range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WmoLightSetResolvedRange {
    /// Index in the range array (`MLSP`/`MLSS`/`MLSK`/`MLSO`).
    pub record_index: usize,
    /// Stored `first` (`+0`).
    pub first: u32,
    /// Stored `count` (`+4`).
    pub count: u32,
    /// Clamped start index into the source light array.
    pub resolved_first: usize,
    /// Number of source lights selected after clamping to the array.
    pub resolved_count: usize,
}

/// Result of resolving one pinned light-set stream against its source array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WmoLightSetResolution {
    pub stream: WmoLightSetStream,
    /// Total stored 8-byte range records.
    pub range_record_count: usize,
    /// Records passing the visibility test (including empty/out-of-range).
    pub visible_range_count: usize,
    /// Non-zero record indices rejected by the visibility bitmask.
    pub skipped_invisible: usize,
    /// Visible records with `count == 0`.
    pub empty_ranges: usize,
    /// Requested entries clamped off by the source array length.
    pub out_of_range_count: usize,
    /// Total selected source light entries including overlapping ranges.
    pub selected_light_count: usize,
    /// Visible, non-empty resolved ranges in record order.
    pub ranges: Vec<WmoLightSetResolvedRange>,
}

/// Resolve the pinned `MapAnima.cpp` light-set range loops.
///
/// The client iterates every range record, applies the visibility bitmask
/// to non-zero record indices, then spans `first..first+count` over the
/// source light array. The clean-room helper clamps the span to
/// `source_count` instead of reading past the array and reports the
/// clamped entries in `out_of_range_count`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn pinned_resolve_light_sets(
    stream: WmoLightSetStream,
    ranges: &[WmoLightSetRange],
    source_count: usize,
    visible_masks: &[u64],
) -> WmoLightSetResolution {
    let mut resolution = WmoLightSetResolution {
        stream,
        range_record_count: ranges.len(),
        visible_range_count: 0,
        skipped_invisible: 0,
        empty_ranges: 0,
        out_of_range_count: 0,
        selected_light_count: 0,
        ranges: Vec::new(),
    };
    for (record_index, range) in ranges.iter().copied().enumerate() {
        if !pinned_light_set_record_visible(record_index, visible_masks) {
            resolution.skipped_invisible += 1;
            continue;
        }
        resolution.visible_range_count += 1;
        if range.count == 0 {
            resolution.empty_ranges += 1;
            continue;
        }
        let first = range.first as usize;
        let count = range.count as usize;
        let resolved_first = first.min(source_count);
        let end = first.saturating_add(count).min(source_count);
        let resolved_count = end.saturating_sub(resolved_first);
        resolution.out_of_range_count += count.saturating_sub(resolved_count);
        resolution.selected_light_count += resolved_count;
        resolution.ranges.push(WmoLightSetResolvedRange {
            record_index,
            first: range.first,
            count: range.count,
            resolved_first,
            resolved_count,
        });
    }
    resolution
}

/// Clean-room consumer gain applied to one pinned light-set light record.
///
/// The client range consumers decode `MOLP`/`MOLS`/`MOP2`/`MOS2` records
/// and forward position/color/range/intensity fields; the final GPU light
/// algebra is not translated under the clean-room rule. This helper gives
/// the engine a deterministic linear falloff with the same shared fields:
/// `range = attenuation_end`, `start = attenuation_start`, diffuse
/// `max(dot(normal, normalize(light_position - vertex_position)), 0)`, and
/// the engine's existing point-light gain of 0.5.
pub const WMO_LIGHT_SET_LIGHT_GAIN: f32 = 0.5;

/// Pinned spot-cone half-angle scale in `0x141c5f440`.
///
/// The `MLSS`/`MLSO` consumers multiply the `+0x34` tail parameter by
/// `0.5` before calling `tan`, so the tail parameter is the full cone
/// aperture in radians.
pub const WMO_LIGHT_SET_SPOT_HALF_ANGLE_SCALE: f32 = 0.5;

/// Pinned spot-cone bounding-box padding in `0x141c5f440`.
///
/// The consumer computes `tan(tail * 0.5) * attenuation_end + 0.5` as the
/// local `x`/`y` half-extent of the light cone bounding box over local
/// `z = 0..attenuation_end`.
pub const WMO_LIGHT_SET_SPOT_BOUND_PADDING: f32 = 0.5;

/// Pinned local spot-cone forward axis (`+Z`).
///
/// `0x141c5f440` builds the cone bounds from `[-v, -v, 0]` and
/// `[v, v, attenuation_end]`; the rotated local `+Z` column is the cone
/// axis transformed to world space by `0x143a3f8d0`.
pub const WMO_LIGHT_SET_SPOT_LOCAL_FORWARD: [f32; 3] = [0.0, 0.0, 1.0];

/// Pinned rotation matrix reconstructed by `0x143a3fdd0`.
///
/// The builder consumes the light record `rotation` at `+0x20..+0x2c`
/// as `(x, y, z)` radians and returns
/// `Rz(z) * Ry(y) * Rx(x)` in row-major order, using the matrix multiply
/// at `0x143a3f8d0`.
#[must_use]
pub fn pinned_light_set_rotation_matrix(rotation: [f32; 3]) -> [[f32; 3]; 3] {
    let (sin_x, cos_x) = rotation[0].sin_cos();
    let (sin_y, cos_y) = rotation[1].sin_cos();
    let (sin_z, cos_z) = rotation[2].sin_cos();
    let rx = [[1.0, 0.0, 0.0], [0.0, cos_x, -sin_x], [0.0, sin_x, cos_x]];
    let ry = [[cos_y, 0.0, sin_y], [0.0, 1.0, 0.0], [-sin_y, 0.0, cos_y]];
    let rz = [[cos_z, -sin_z, 0.0], [sin_z, cos_z, 0.0], [0.0, 0.0, 1.0]];
    pinned_light_set_matrix_multiply_3x3(rz, pinned_light_set_matrix_multiply_3x3(ry, rx))
}

/// Row-major 3x3 matrix product matching `0x143a3f8d0`.
#[must_use]
pub fn pinned_light_set_matrix_multiply_3x3(
    left: [[f32; 3]; 3],
    right: [[f32; 3]; 3],
) -> [[f32; 3]; 3] {
    let mut result = [[0.0f32; 3]; 3];
    for (row_out, row_left) in result.iter_mut().zip(left) {
        row_out[0] =
            row_left[0] * right[0][0] + row_left[1] * right[1][0] + row_left[2] * right[2][0];
        row_out[1] =
            row_left[0] * right[0][1] + row_left[1] * right[1][1] + row_left[2] * right[2][1];
        row_out[2] =
            row_left[0] * right[0][2] + row_left[1] * right[1][2] + row_left[2] * right[2][2];
    }
    result
}

/// Rotated local spot-cone forward axis (`rotation_matrix * +Z`).
#[must_use]
pub fn pinned_light_set_rotation_forward(rotation: [f32; 3]) -> [f32; 3] {
    let matrix = pinned_light_set_rotation_matrix(rotation);
    [
        matrix[0][2] * WMO_LIGHT_SET_SPOT_LOCAL_FORWARD[2],
        matrix[1][2] * WMO_LIGHT_SET_SPOT_LOCAL_FORWARD[2],
        matrix[2][2] * WMO_LIGHT_SET_SPOT_LOCAL_FORWARD[2],
    ]
}

/// Pinned cone half-angle (`tail * 0.5`) for streams with `+0x34`.
#[must_use]
pub fn pinned_light_set_cone_half_angle(light: &WmoLightSetLight) -> Option<f32> {
    light
        .tail_parameter
        .map(|tail| (tail * WMO_LIGHT_SET_SPOT_HALF_ANGLE_SCALE).max(0.0))
}

/// Pinned local cone bounds half-extent from `0x141c5f440`.
///
/// Returns `None` when the tail is absent/non-finite or the half-angle is
/// outside the tangent's positive branch `[0, pi/2)`.
#[must_use]
pub fn pinned_light_set_cone_bounds_radius(light: &WmoLightSetLight) -> Option<f32> {
    let half = pinned_light_set_cone_half_angle(light)?;
    if !half.is_finite() || half >= core::f32::consts::FRAC_PI_2 {
        return None;
    }
    let range = light.attenuation_end;
    if !range.is_finite() {
        return None;
    }
    let radius = half.tan() * range.max(0.0) + WMO_LIGHT_SET_SPOT_BOUND_PADDING;
    radius.is_finite().then_some(radius)
}

/// Derived pinned light orientation and spot-cone metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WmoLightSetOrientation {
    /// `Rz(z) * Ry(y) * Rx(x)` row-major rotation matrix.
    pub rotation_matrix: [[f32; 3]; 3],
    /// World-space cone forward axis (`rotation_matrix * +Z`).
    pub forward: [f32; 3],
    /// Pinned `tail * 0.5` cone half-angle in radians.
    pub cone_half_angle: Option<f32>,
    /// Cone radius at `attenuation_end` (`tan(half_angle) * range`).
    pub cone_radius_at_range: Option<f32>,
    /// Pinned cull-bounds half-extent (`tan(half_angle) * range + 0.5`).
    pub cone_bounds_radius: Option<f32>,
}

/// Compute the pinned orientation and spot-cone metadata for one light.
#[must_use]
pub fn pinned_light_set_orientation(light: &WmoLightSetLight) -> WmoLightSetOrientation {
    let rotation_matrix = pinned_light_set_rotation_matrix(light.rotation);
    let forward = [
        rotation_matrix[0][2],
        rotation_matrix[1][2],
        rotation_matrix[2][2],
    ];
    let cone_half_angle = pinned_light_set_cone_half_angle(light);
    let cone_radius_at_range = cone_half_angle.and_then(|half| {
        if !half.is_finite()
            || half >= core::f32::consts::FRAC_PI_2
            || !light.attenuation_end.is_finite()
        {
            return None;
        }
        let radius = half.tan() * light.attenuation_end.max(0.0);
        radius.is_finite().then_some(radius)
    });
    WmoLightSetOrientation {
        rotation_matrix,
        forward,
        cone_half_angle,
        cone_radius_at_range,
        cone_bounds_radius: pinned_light_set_cone_bounds_radius(light),
    }
}

/// Clean-room spot-cone response derived from pinned rotation/aperture.
///
/// Streams without a `+0x34` tail parameter are point lights and return
/// `1`. Tail-bearing lights use the pinned `rotation` Euler matrix and
/// local `+Z` forward axis with half-angle `tail * 0.5`; the edge response
/// linearly fades from `1` on the axis to `0` at the cone boundary. The
/// angular fade is a clean-room consumer because the client GPU light
/// algebra is not translated.
#[must_use]
pub fn pinned_light_set_light_cone_factor(
    light: &WmoLightSetLight,
    vertex_position: [f32; 3],
) -> f32 {
    let Some(half_angle) = pinned_light_set_cone_half_angle(light) else {
        return 1.0;
    };
    if !half_angle.is_finite() {
        return 0.0;
    }
    if half_angle >= core::f32::consts::PI {
        return 1.0;
    }
    let forward = pinned_light_set_rotation_forward(light.rotation);
    let to_vertex = [
        vertex_position[0] - light.position[0],
        vertex_position[1] - light.position[1],
        vertex_position[2] - light.position[2],
    ];
    let distance_sq =
        to_vertex[0] * to_vertex[0] + to_vertex[1] * to_vertex[1] + to_vertex[2] * to_vertex[2];
    if !distance_sq.is_finite() || distance_sq <= 1.0e-12 {
        return 0.0;
    }
    let distance = distance_sq.sqrt();
    let cos_angle =
        ((to_vertex[0] * forward[0] + to_vertex[1] * forward[1] + to_vertex[2] * forward[2])
            / distance)
            .clamp(-1.0, 1.0);
    let cos_half = half_angle.cos();
    if cos_angle <= cos_half {
        return 0.0;
    }
    let denominator = 1.0 - cos_half;
    if denominator <= 1.0e-6 {
        1.0
    } else {
        ((cos_angle - cos_half) / denominator).clamp(0.0, 1.0)
    }
}

/// Bounded linear attenuation for one pinned light-set light record.
#[must_use]
pub fn pinned_light_set_light_falloff(light: &WmoLightSetLight, distance: f32) -> f32 {
    if !distance.is_finite() || distance < 0.0 {
        return 0.0;
    }
    let start = light.attenuation_start;
    let end = light.attenuation_end;
    if !start.is_finite() || !end.is_finite() {
        return 0.0;
    }
    if end > start {
        (1.0 - (distance - start) / (end - start)).clamp(0.0, 1.0)
    } else if end > 0.0 && distance <= end {
        1.0
    } else {
        0.0
    }
}

/// Clean-room vertex contribution from one decoded pinned light record.
///
/// `color_bgra` is converted from BGRA to linear RGB by `1/255`, scaled by
/// `intensity`, bounded linear attenuation, and clamped diffuse N·L.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn pinned_light_set_light_contribution(
    light: &WmoLightSetLight,
    vertex_position: [f32; 3],
    normal: [f32; 3],
) -> [f32; 3] {
    let delta = [
        light.position[0] - vertex_position[0],
        light.position[1] - vertex_position[1],
        light.position[2] - vertex_position[2],
    ];
    let distance_sq = delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
    if !distance_sq.is_finite() || distance_sq <= 1.0e-12 {
        return [0.0; 3];
    }
    let distance = distance_sq.sqrt();
    let falloff = pinned_light_set_light_falloff(light, distance);
    if falloff <= 0.0 {
        return [0.0; 3];
    }
    let cone = pinned_light_set_light_cone_factor(light, vertex_position);
    if cone <= 0.0 {
        return [0.0; 3];
    }
    let ndotl = ((normal[0] * delta[0] + normal[1] * delta[1] + normal[2] * delta[2]) / distance)
        .clamp(0.0, 1.0);
    let weight =
        intensity_scale(light.intensity) * falloff * ndotl * cone * WMO_LIGHT_SET_LIGHT_GAIN;
    [
        f32::from(light.color_bgra[2]) / 255.0 * weight,
        f32::from(light.color_bgra[1]) / 255.0 * weight,
        f32::from(light.color_bgra[0]) / 255.0 * weight,
    ]
}

fn intensity_scale(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(first: u32, count: u32) -> WmoLightSetRange {
        WmoLightSetRange { first, count }
    }

    #[test]
    fn streams_map_chunk_tags_kinds_strides_and_tail_parameters() {
        assert_eq!(WmoLightSetStream::ALL.len(), 4);
        assert_eq!(
            WmoLightSetStream::ALL.map(WmoLightSetStream::range_chunk),
            ["MLSP", "MLSS", "MLSK", "MLSO"]
        );
        assert_eq!(
            WmoLightSetStream::ALL.map(WmoLightSetStream::source_chunk),
            ["MOLP", "MOLS", "MOP2", "MOS2"]
        );
        assert_eq!(
            WmoLightSetStream::ALL.map(WmoLightSetStream::record_stride),
            [44, 56, 96, 108]
        );
        for (kind, stream) in WmoLightSetStream::ALL.into_iter().enumerate() {
            assert_eq!(stream.pinned_kind_code() as usize, kind);
            assert_eq!(
                WmoLightSetStream::from_range_chunk(stream.range_chunk()),
                Some(stream)
            );
            assert_eq!(
                WmoLightSetStream::from_source_chunk(stream.source_chunk()),
                Some(stream)
            );
        }
        for stream in WmoLightSetStream::ALL {
            assert_eq!(
                stream.has_tail_parameter(),
                stream != WmoLightSetStream::Molp
            );
        }
        assert_eq!(WmoLightSetStream::from_range_chunk("MOLP"), None);
        assert_eq!(WmoLightSetStream::from_source_chunk("MLSP"), None);
    }

    #[test]
    fn range_record_and_visibility_follow_pinned_layout() {
        let record: WmoGroupPairRecord = [3, 0, 0, 0, 5, 0, 0, 0];
        let decoded = WmoLightSetRange::from_record(&record);
        assert_eq!(decoded, range(3, 5));
        assert_eq!(decoded.requested_end(), 8);
        assert_eq!(range(u32::MAX, 2).requested_end(), u64::from(u32::MAX) + 2);
        assert!(pinned_light_set_record_visible(0, &[]));
        assert!(pinned_light_set_record_visible(0, &[0]));
        assert!(!pinned_light_set_record_visible(1, &[]));
        assert!(!pinned_light_set_record_visible(1, &[0x1]));
        assert!(pinned_light_set_record_visible(1, &[0x2]));
        assert!(pinned_light_set_record_visible(65, &[0, 0x2]));
        assert!(!pinned_light_set_record_visible(129, &[0, 0x2]));
    }

    #[test]
    fn decode_light_reads_shared_fields_per_stream() {
        let mut bytes = [0u8; 108];
        bytes[0..4].copy_from_slice(&7u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&[10, 20, 30, 40]);
        bytes[8..12].copy_from_slice(&1.5f32.to_le_bytes());
        bytes[12..16].copy_from_slice(&(-2.5f32).to_le_bytes());
        bytes[16..20].copy_from_slice(&3.5f32.to_le_bytes());
        bytes[0x14..0x18].copy_from_slice(&0.25f32.to_le_bytes());
        bytes[0x18..0x1c].copy_from_slice(&6.0f32.to_le_bytes());
        bytes[0x1c..0x20].copy_from_slice(&2.0f32.to_le_bytes());
        bytes[0x20..0x24].copy_from_slice(&0.5f32.to_le_bytes());
        bytes[0x24..0x28].copy_from_slice(&(-0.25f32).to_le_bytes());
        bytes[0x28..0x2c].copy_from_slice(&1.25f32.to_le_bytes());
        bytes[0x34..0x38].copy_from_slice(&0.75f32.to_le_bytes());
        for stream in WmoLightSetStream::ALL {
            assert!(
                stream
                    .decode_light(&bytes[..stream.record_stride() - 1])
                    .is_none()
            );
            let light = stream
                .decode_light(&bytes[..stream.record_stride()])
                .expect("record decodes");
            assert_eq!(light.light_index, 7);
            assert_eq!(light.color_bgra, [10, 20, 30, 40]);
            assert_eq!(light.position, [1.5, -2.5, 3.5]);
            assert_eq!(light.attenuation_start, 0.25);
            assert_eq!(light.attenuation_end, 6.0);
            assert_eq!(light.intensity, 2.0);
            assert_eq!(light.rotation, [0.5, -0.25, 1.25]);
            assert_eq!(
                light.tail_parameter,
                (stream != WmoLightSetStream::Molp).then_some(0.75)
            );
        }
    }

    #[test]
    fn resolution_filters_visibility_clamps_and_counts() {
        let ranges = [range(1, 2), range(2, 3), range(9, 2), range(0, 0)];
        let all_visible =
            pinned_resolve_light_sets(WmoLightSetStream::Molp, &ranges, 5, &[u64::MAX]);
        assert_eq!(all_visible.range_record_count, 4);
        assert_eq!(all_visible.visible_range_count, 4);
        assert_eq!(all_visible.skipped_invisible, 0);
        assert_eq!(all_visible.empty_ranges, 1);
        assert_eq!(all_visible.out_of_range_count, 2);
        assert_eq!(all_visible.selected_light_count, 5);
        assert_eq!(
            all_visible.ranges,
            vec![
                WmoLightSetResolvedRange {
                    record_index: 0,
                    first: 1,
                    count: 2,
                    resolved_first: 1,
                    resolved_count: 2,
                },
                WmoLightSetResolvedRange {
                    record_index: 1,
                    first: 2,
                    count: 3,
                    resolved_first: 2,
                    resolved_count: 3,
                },
                WmoLightSetResolvedRange {
                    record_index: 2,
                    first: 9,
                    count: 2,
                    resolved_first: 5,
                    resolved_count: 0,
                },
            ]
        );

        // Clearing bit 0 does not hide record index 0; glitch-clearing bit 1 hides range 1.
        let filtered = pinned_resolve_light_sets(WmoLightSetStream::Molp, &ranges, 5, &[!0b11]);
        assert_eq!(filtered.visible_range_count, 3);
        assert_eq!(filtered.skipped_invisible, 1);
        assert_eq!(filtered.selected_light_count, 2);
        assert_eq!(filtered.empty_ranges, 1);
        assert_eq!(filtered.out_of_range_count, 2);
        assert_eq!(filtered.ranges.len(), 2);
    }

    #[test]
    fn light_set_contribution_uses_bgra_fields_and_bounded_attenuation() {
        let light = WmoLightSetLight {
            light_index: 7,
            color_bgra: [32, 64, 255, 255],
            position: [0.0, 0.0, 0.0],
            attenuation_start: 1.0,
            attenuation_end: 5.0,
            intensity: 2.0,
            rotation: [0.0; 3],
            tail_parameter: None,
        };
        let contribution =
            pinned_light_set_light_contribution(&light, [3.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
        let expected_weight = 2.0 * 0.5 * 0.5;
        assert!((contribution[0] - expected_weight).abs() < 1e-6);
        assert!((contribution[1] - 64.0 / 255.0 * expected_weight).abs() < 1e-6);
        assert!((contribution[2] - 32.0 / 255.0 * expected_weight).abs() < 1e-6);
        assert_eq!(
            pinned_light_set_light_contribution(&light, [3.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            [0.0; 3]
        );
        assert_eq!(
            pinned_light_set_light_contribution(&light, [5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            [0.0; 3]
        );
    }

    #[test]
    fn euler_rotation_matrix_matches_pinned_order_and_forward_axis() {
        let identity = pinned_light_set_rotation_matrix([0.0; 3]);
        assert_eq!(
            identity,
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
        assert_eq!(pinned_light_set_rotation_forward([0.0; 3]), [0.0, 0.0, 1.0]);

        // Rz * Ry * Rx: Rx(+90deg) maps local +Z to -Y, Ry leaves -Y
        // unchanged, and Rz(+90deg) maps -Y to +X.
        let quarter = core::f32::consts::FRAC_PI_2;
        let combined = pinned_light_set_rotation_matrix([quarter, quarter, quarter]);
        let expected = pinned_light_set_matrix_multiply_3x3(
            [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            pinned_light_set_matrix_multiply_3x3(
                [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
                [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
            ),
        );
        for row in 0..3 {
            for column in 0..3 {
                assert!((combined[row][column] - expected[row][column]).abs() < 1.0e-5);
            }
        }
        let forward = pinned_light_set_rotation_forward([quarter, quarter, quarter]);
        assert!((forward[0] - 1.0).abs() < 1.0e-5);
        assert!((forward[1] - 0.0).abs() < 1.0e-5);
        assert!((forward[2] - 0.0).abs() < 1.0e-5);
    }

    #[test]
    fn spot_cone_uses_pinned_tail_aperture_and_rotation() {
        let half_turn = core::f32::consts::FRAC_PI_2;
        let mut light = WmoLightSetLight {
            light_index: 9,
            color_bgra: [255, 255, 255, 255],
            position: [0.0, 0.0, 0.0],
            attenuation_start: 0.0,
            attenuation_end: 4.0,
            intensity: 2.0,
            rotation: [0.0; 3],
            tail_parameter: Some(half_turn),
        };
        let orientation = pinned_light_set_orientation(&light);
        assert!(
            (orientation.cone_half_angle.unwrap() - core::f32::consts::FRAC_PI_4).abs() < 1.0e-5
        );
        assert_eq!(orientation.forward, [0.0, 0.0, 1.0]);
        assert!((orientation.cone_bounds_radius.unwrap() - 4.5).abs() < 1.0e-5);
        assert!((orientation.cone_radius_at_range.unwrap() - 4.0).abs() < 1.0e-5);
        assert!((pinned_light_set_light_cone_factor(&light, [0.0, 0.0, 2.0]) - 1.0).abs() < 1e-6);
        assert_eq!(
            pinned_light_set_light_cone_factor(&light, [2.0, 0.0, 0.0]),
            0.0
        );
        assert!(
            (pinned_light_set_light_contribution(&light, [0.0, 0.0, 2.0], [0.0, 0.0, -1.0])[0]
                - 0.5)
                .abs()
                < 1.0e-6
        );
        assert_eq!(
            pinned_light_set_light_contribution(&light, [2.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
            [0.0; 3]
        );

        // Rotate the cone +90deg around Y so +X becomes the forward axis.
        light.rotation = [0.0, half_turn, 0.0];
        let rotated = pinned_light_set_rotation_forward(light.rotation);
        assert!(rotated[0] > 0.999);
        assert!(pinned_light_set_light_cone_factor(&light, [2.0, 0.0, 0.0]) > 0.999);
        assert_eq!(
            pinned_light_set_light_cone_factor(&light, [0.0, 0.0, 2.0]),
            0.0
        );
    }
}
