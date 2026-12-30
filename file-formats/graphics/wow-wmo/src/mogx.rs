//! Pinned 1.60.1/71619 `MOGX` group-data consumer
//! (`0x141b34a90..0x141b34c6e`).
//!
//! The consumer selects a 16-bit group attribute:
//! - when `MOGX` flags2 bit `0x200` is set, the low byte of the second
//!   `MOGX` payload dword (`group+0x369`) is zero-extended;
//! - otherwise the word at `group+0x40` (the group index) is used.
//!
//! It then builds one `Vec<f32>` per `MOBA` batch containing each triangle's
//! surface area (`0.5 * |cross(p1-p0, p2-p0)|`) from `MOVI` indices and
//! `MOVT` positions. The caller passes the result to the asynchronous
//! callback `0x141b34db0`; this module implements only the recovered
//! synchronous consumer algebra and does not fabricate the callback's
//! downstream manager semantics.

use crate::chunks::{MobaEntry, MovtEntry};
use crate::group_parser::WmoGroup;

/// `flags2` bit selecting the low byte of `MOGX` second dword as attribute.
pub const MOGX_FLAGS2_ATTRIBUTE: u32 = 0x0000_0200;

/// Triangle surface-area scale (`0x1443e245c` = `0.5`).
pub const MOGX_TRIANGLE_AREA_SCALE: f32 = 0.5;

/// Select the pinned `MOGX` group attribute (`0x141b34ac2..0x141b34acf`).
///
/// When `flags2 & 0x200` is set, the low byte of
/// `query_face_second_word` is zero-extended (`0x0f b6` semantics). When
/// it is clear or the chunk is absent, the fallback is the 16-bit group
/// index stored at `group+0x40`.
#[must_use]
pub fn pinned_mogx_attribute(
    flags2: u32,
    query_face_second_word: Option<u32>,
    group_index: u16,
) -> u16 {
    if flags2 & MOGX_FLAGS2_ATTRIBUTE != 0 {
        u16::from(query_face_second_word.unwrap_or(0) as u8)
    } else {
        group_index
    }
}

/// Compute one triangle area in the pinned operation order.
#[must_use]
pub fn pinned_mogx_triangle_area(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3]) -> f32 {
    let ax = p1[0] - p0[0];
    let ay = p1[1] - p0[1];
    let az = p1[2] - p0[2];
    let bx = p2[0] - p0[0];
    let by = p2[1] - p0[1];
    let bz = p2[2] - p0[2];
    let cx = ay * bz - az * by;
    let cy = az * bx - ax * bz;
    let cz = ax * by - ay * bx;
    (cx * cx + cy * cy + cz * cz).sqrt() * MOGX_TRIANGLE_AREA_SCALE
}

/// Compute per-`MOBA`-batch triangle areas as the pinned consumer does at
/// `0x141b34b11..0x141b34c50`.
///
/// Each batch starts at `batch.start_index` in the 16-bit `MOVI` index
/// array and processes `batch.count / 3` triangles. A triangle with an
/// out-of-range index yields `0.0` so the output keeps one entry per
/// triangle. `MOGX` does not alter the index source: the client consumer
/// reads the 16-bit `+0x2a0` stream.
#[must_use]
pub fn pinned_mogx_batch_triangle_areas(
    batches: &[MobaEntry],
    indices: &[u16],
    positions: &[MovtEntry],
) -> Vec<Vec<f32>> {
    let mut result = Vec::with_capacity(batches.len());
    for batch in batches {
        let triangle_count = usize::from(batch.count) / 3;
        let mut areas = Vec::with_capacity(triangle_count);
        let start = batch.start_index as usize;
        for triangle in 0..triangle_count {
            let base = start.saturating_add(triangle.saturating_mul(3));
            let area = match (
                indices.get(base).copied(),
                indices.get(base + 1).copied(),
                indices.get(base + 2).copied(),
            ) {
                (Some(i0), Some(i1), Some(i2)) => {
                    match (
                        positions.get(usize::from(i0)),
                        positions.get(usize::from(i1)),
                        positions.get(usize::from(i2)),
                    ) {
                        (Some(p0), Some(p1), Some(p2)) => pinned_mogx_triangle_area(
                            [p0.x, p0.y, p0.z],
                            [p1.x, p1.y, p1.z],
                            [p2.x, p2.y, p2.z],
                        ),
                        _ => 0.0,
                    }
                }
                _ => 0.0,
            };
            areas.push(area);
        }
        result.push(areas);
    }
    result
}

impl WmoGroup {
    /// Select the pinned `MOGX` attribute for this group.
    #[must_use]
    pub fn pinned_mogx_attribute(&self, group_index: u16) -> u16 {
        pinned_mogx_attribute(self.flags2, self.query_face_second_word, group_index)
    }

    /// Compute the pinned per-`MOBA`-batch triangle-area vectors.
    #[must_use]
    pub fn pinned_mogx_batch_triangle_areas(&self) -> Vec<Vec<f32>> {
        pinned_mogx_batch_triangle_areas(
            &self.render_batches,
            &self.vertex_indices,
            &self.vertex_positions,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(start_index: u32, count: u16) -> MobaEntry {
        MobaEntry {
            bounding_box_min: [0; 3],
            bounding_box_max: [0; 3],
            start_index,
            count,
            min_index: 0,
            max_index: 0,
            flags: 0,
            material_id: 0,
        }
    }

    fn vertex(x: f32, y: f32, z: f32) -> MovtEntry {
        MovtEntry { x, y, z }
    }

    #[test]
    fn attribute_uses_mogx_low_byte_only_when_flags2_bit_200_is_set() {
        assert_eq!(pinned_mogx_attribute(0x200, Some(0x1234_5678), 7), 0x78);
        assert_eq!(pinned_mogx_attribute(0x200, None, 7), 0);
        assert_eq!(pinned_mogx_attribute(0, Some(0x1234_5678), 7), 7);
        assert_eq!(pinned_mogx_attribute(0x100, Some(0x1234_5678), 7), 7);
    }

    #[test]
    fn triangle_area_matches_cross_product_half() {
        assert_eq!(
            pinned_mogx_triangle_area([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            0.5
        );
        assert_eq!(
            pinned_mogx_triangle_area([0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 3.0, 0.0]),
            3.0
        );
        assert_eq!(
            pinned_mogx_triangle_area([1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [2.0, 2.0, 2.0]),
            0.0
        );
    }

    #[test]
    fn batch_areas_follow_batch_start_count_and_missing_indices() {
        let batches = [batch(0, 6), batch(6, 3), batch(9, 3)];
        let indices = [0u16, 1, 2, 2, 3, 1, 0, 0, 0, 99, 0, 1];
        let positions = [
            vertex(0.0, 0.0, 0.0),
            vertex(2.0, 0.0, 0.0),
            vertex(0.0, 2.0, 0.0),
            vertex(0.0, 0.0, 4.0),
        ];
        let areas = pinned_mogx_batch_triangle_areas(&batches, &indices, &positions);
        assert_eq!(areas.len(), 3);
        assert_eq!(areas[0], vec![2.0, 6.0]);
        assert_eq!(areas[1], vec![0.0]);
        assert_eq!(areas[2], vec![0.0]);
    }

    #[test]
    fn non_multiple_of_three_count_drops_trailing_indices() {
        let batches = [batch(0, 5)];
        let indices = [0u16, 1, 2, 0, 1];
        let positions = [
            vertex(0.0, 0.0, 0.0),
            vertex(1.0, 0.0, 0.0),
            vertex(0.0, 1.0, 0.0),
        ];
        let areas = pinned_mogx_batch_triangle_areas(&batches, &indices, &positions);
        assert_eq!(areas, vec![vec![0.5]]);
    }
}
