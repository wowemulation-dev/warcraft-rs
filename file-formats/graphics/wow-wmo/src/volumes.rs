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

use crate::chunks::{MavdEntry, MbvdEntry};

/// `MFBR` has no recovered consumer in the pinned 1.60.1 image.
pub const WMO_MFBR_CONSUMER_PRESENT: bool = false;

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
    let mut minimum = 1.0f32;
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
        Some(minimum.min(volume.end) / volume.end)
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
        // MBVD: plane distance is capped at 1.0, so min=1.0/end 2 => weight 0.5.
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
        assert_eq!(blend.weight_sum, 1.5);
        assert_eq!(blend.samples[0].weight, 1.0);
        assert_eq!(blend.samples[0].source, WmoAmbientVolumeSource::Mavd);
        assert!(blend.samples[0].use_secondary);
        assert_eq!(blend.samples[1].source, WmoAmbientVolumeSource::Mbvd);
        assert_eq!(blend.samples[1].weight, 0.5);
        assert!(!blend.samples[1].use_secondary);
        let expected_c1 = [
            (30.0 / 255.0 + 0.5 * 120.0 / 255.0) / 1.5,
            (20.0 / 255.0 + 0.5 * 110.0 / 255.0) / 1.5,
            (10.0 / 255.0 + 0.5 * 100.0 / 255.0) / 1.5,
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
            (boxed.samples[0].weight - 0.25).abs() < 1e-6,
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
}
