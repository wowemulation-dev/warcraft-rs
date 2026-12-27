//! WMO internal doodad resolution and placement transforms.

use crate::chunks::{ModdEntry, ModsEntry};
use crate::error::{Result, WmoError};
use crate::root_parser::WmoRoot;

/// A resolved WMO internal doodad placement in WMO-local space.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoDoodadPlacement {
    /// Model path from `MODN`.
    pub name: String,
    /// Placement position in WMO local coordinates.
    pub position: [f32; 3],
    /// Placement quaternion `[x, y, z, w]`.
    pub orientation: [f32; 4],
    /// Uniform scale.
    pub scale: f32,
    /// Vertex color from `MODD`.
    pub color: [u8; 4],
}

impl WmoDoodadPlacement {
    /// Transform a raw M2 model-space vertex into WMO-local space.
    pub fn transform_point(&self, raw: [f32; 3]) -> [f32; 3] {
        let scaled = [
            raw[0] * self.scale,
            raw[1] * self.scale,
            raw[2] * self.scale,
        ];
        let rotated = rotate_quaternion(scaled, self.orientation);
        [
            rotated[0] + self.position[0],
            rotated[1] + self.position[1],
            rotated[2] + self.position[2],
        ]
    }
}

fn rotate_quaternion(v: [f32; 3], q: [f32; 4]) -> [f32; 3] {
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if length < 1e-6 {
        return v;
    }
    let q = [q[0] / length, q[1] / length, q[2] / length, q[3] / length];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let qv = [q[0], q[1], q[2]];
    let uv = cross(qv, v);
    let uuv = cross(qv, uv);
    [
        v[0] + 2.0 * (q[3] * uv[0] + uuv[0]),
        v[1] + 2.0 * (q[3] * uv[1] + uuv[1]),
        v[2] + 2.0 * (q[3] * uv[2] + uuv[2]),
    ]
}

/// Result of reassigning one `MODD` doodad to a different `MODS` doodad set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoodadSetMembershipChange {
    /// Original `MODD` index of the reassigned doodad.
    pub doodad_index: usize,
    /// New `MODD` index after set-order normalization.
    pub new_index: usize,
    /// Source `MODS` set index.
    pub from_set: usize,
    /// Target `MODS` set index.
    pub to_set: usize,
    /// Old `MODD` index for each new index (`order[new] = old`).
    pub order: Vec<usize>,
}

/// Reassign one `MODD` doodad to a target `MODS` set while keeping all
/// `MODS` ranges contiguous.
///
/// `MODS` only stores start/count ranges, so an individual doodad cannot move
/// between set ranges in place. This function requires the sets to form a
/// contiguous partition of `doodad_defs`, removes the doodad from its source
/// set, appends it to the target set, reorders `doodad_defs` by set order, and
/// rewrites each set's `start_index`/`count`.
///
/// Returns `Ok(None)` when the doodad is already in the target set.
///
/// # Errors
///
/// Returns [`WmoError::ValidationError`] when indexes are out of bounds or
/// when the existing sets are not a contiguous partition of the definitions.
pub fn reassign_doodad_set_membership(
    doodad_defs: &mut [ModdEntry],
    doodad_sets: &mut [ModsEntry],
    doodad_index: usize,
    target_set_index: usize,
) -> Result<Option<DoodadSetMembershipChange>> {
    if target_set_index >= doodad_sets.len() {
        return Err(WmoError::ValidationError(format!(
            "WMO doodad set index {target_set_index} out of bounds for {} sets",
            doodad_sets.len()
        )));
    }
    if doodad_index >= doodad_defs.len() {
        return Err(WmoError::ValidationError(format!(
            "WMO doodad index {doodad_index} out of bounds for {} doodads",
            doodad_defs.len()
        )));
    }
    let mut cursor = 0usize;
    for (index, set) in doodad_sets.iter().enumerate() {
        if set.start_index as usize != cursor {
            return Err(WmoError::ValidationError(format!(
                "WMO doodad set {index} start {} is not contiguous (expected {cursor})",
                set.start_index
            )));
        }
        let end = cursor
            .checked_add(set.count as usize)
            .filter(|end| *end <= doodad_defs.len())
            .ok_or_else(|| {
                WmoError::ValidationError(format!(
                    "WMO doodad set {index} range {cursor}.. exceeds {} doodads",
                    doodad_defs.len()
                ))
            })?;
        cursor = end;
    }
    if cursor != doodad_defs.len() {
        return Err(WmoError::ValidationError(format!(
            "WMO doodad sets cover {cursor} of {} doodads; per-doodad reassignment requires a contiguous partition",
            doodad_defs.len()
        )));
    }
    let from_set = doodad_sets
        .iter()
        .position(|set| {
            let start = set.start_index as usize;
            let end = start + set.count as usize;
            doodad_index >= start && doodad_index < end
        })
        .expect("contiguous partition covers every doodad index");
    if from_set == target_set_index {
        return Ok(None);
    }
    let mut groups: Vec<Vec<usize>> = doodad_sets
        .iter()
        .map(|set| {
            let start = set.start_index as usize;
            (start..start + set.count as usize).collect()
        })
        .collect();
    let source_offset = doodad_index - doodad_sets[from_set].start_index as usize;
    let moved = groups[from_set].remove(source_offset);
    let new_index: usize = groups
        .iter()
        .take(target_set_index)
        .map(Vec::len)
        .sum::<usize>()
        + groups[target_set_index].len();
    groups[target_set_index].push(moved);
    let order: Vec<usize> = groups.iter().flatten().copied().collect();
    let reordered: Vec<ModdEntry> = order
        .iter()
        .map(|&old_index| doodad_defs[old_index].clone())
        .collect();
    for (destination, source) in doodad_defs.iter_mut().zip(reordered) {
        *destination = source;
    }
    let mut cursor = 0u32;
    for (set, group) in doodad_sets.iter_mut().zip(&groups) {
        set.start_index = cursor;
        set.count = group.len() as u32;
        cursor += set.count;
    }
    Ok(Some(DoodadSetMembershipChange {
        doodad_index,
        new_index,
        from_set,
        to_set: target_set_index,
        order,
    }))
}

/// Result of normalizing `MODS` ranges into a contiguous `MODD` partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoodadSetNormalization {
    /// Original `MODD` index for each doodad in normalized set order.
    pub order: Vec<usize>,
    /// Original `(start_index, count)` pairs for each set.
    pub original_ranges: Vec<(u32, u32)>,
    /// Normalized `(start_index, count)` pairs for each set.
    pub normalized_ranges: Vec<(u32, u32)>,
}

/// Normalize overlapping or gapped `MODS` ranges into a contiguous partition.
///
/// Each `MODD` entry is assigned to the first set whose original range contains
/// it. Entries outside every set range are assigned to the nearest set range
/// (ties choose the lower set index). `MODD` is then reordered into set order
/// and each set receives a contiguous start/count range.
pub fn normalize_doodad_set_membership(
    doodad_defs: &mut [ModdEntry],
    doodad_sets: &mut [ModsEntry],
) -> DoodadSetNormalization {
    let doodad_count = doodad_defs.len();
    let set_count = doodad_sets.len();
    let original_ranges: Vec<(u32, u32)> = doodad_sets
        .iter()
        .map(|set| (set.start_index, set.count))
        .collect();
    if set_count == 0 {
        return DoodadSetNormalization {
            order: (0..doodad_count).collect(),
            original_ranges: original_ranges.clone(),
            normalized_ranges: original_ranges,
        };
    }
    let mut owners = vec![usize::MAX; doodad_count];
    for (index, owner) in owners.iter_mut().enumerate() {
        if let Some(set_index) = doodad_sets.iter().position(|set| {
            let start = set.start_index as usize;
            let end = start.saturating_add(set.count as usize).min(doodad_count);
            index >= start && index < end
        }) {
            *owner = set_index;
        }
    }
    for (index, owner) in owners.iter_mut().enumerate() {
        if *owner != usize::MAX {
            continue;
        }
        let mut best_set = 0usize;
        let mut best_distance = usize::MAX;
        for (set_index, set) in doodad_sets.iter().enumerate() {
            let start = (set.start_index as usize).min(doodad_count);
            let end = (set.start_index as usize)
                .saturating_add(set.count as usize)
                .min(doodad_count);
            let distance = if index < start {
                start - index
            } else if index >= end {
                index + 1 - end
            } else {
                0
            };
            if distance < best_distance {
                best_distance = distance;
                best_set = set_index;
            }
        }
        *owner = best_set;
    }
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); set_count];
    for (index, &owner) in owners.iter().enumerate() {
        groups[owner].push(index);
    }
    let order: Vec<usize> = groups.iter().flatten().copied().collect();
    let reordered: Vec<ModdEntry> = order
        .iter()
        .map(|&old_index| doodad_defs[old_index].clone())
        .collect();
    for (destination, source) in doodad_defs.iter_mut().zip(reordered) {
        *destination = source;
    }
    let mut cursor = 0u32;
    let mut normalized_ranges = Vec::with_capacity(set_count);
    for (set, group) in doodad_sets.iter_mut().zip(&groups) {
        set.start_index = cursor;
        set.count = u32::try_from(group.len()).unwrap_or(u32::MAX);
        normalized_ranges.push((set.start_index, set.count));
        cursor = cursor.saturating_add(set.count);
    }
    DoodadSetNormalization {
        order,
        original_ranges,
        normalized_ranges,
    }
}

impl WmoRoot {
    /// Resolve a `MODD` name byte offset against `MODN`.
    #[must_use]
    pub fn resolve_doodad_name(&self, name_offset: u32) -> Option<&str> {
        if let Some(index) = self
            .doodad_name_offsets
            .iter()
            .position(|&offset| offset == name_offset)
            && let Some(name) = self.doodad_names.get(index)
        {
            return Some(name.as_str());
        }
        self.doodad_names
            .get(name_offset as usize)
            .map(String::as_str)
    }

    /// Resolve the doodads for a `MODS` set index.
    ///
    /// When the set exists, its `start_index`/`count` range is used. If no
    /// matching set exists (or the WMO has no sets), all `MODD` definitions
    /// are returned.
    #[must_use]
    pub fn doodad_placements_for_set(&self, set_index: u16) -> Vec<WmoDoodadPlacement> {
        let indices: Vec<usize> = if let Some(set) = self.doodad_sets.get(set_index as usize) {
            let start = set.start_index as usize;
            let end = start.saturating_add(set.count as usize);
            (start..end.min(self.doodad_defs.len())).collect()
        } else {
            (0..self.doodad_defs.len()).collect()
        };
        indices
            .into_iter()
            .filter_map(|index| self.resolve_doodad_placement(index))
            .collect()
    }

    fn resolve_doodad_placement(&self, index: usize) -> Option<WmoDoodadPlacement> {
        let definition = self.doodad_defs.get(index)?;
        let name = self
            .resolve_doodad_name(definition.name_index())?
            .to_string();
        Some(WmoDoodadPlacement {
            name,
            position: definition.position,
            orientation: definition.orientation,
            scale: definition.scale,
            color: definition.color,
        })
    }
}

/// Resolve a single `MODD` definition.
#[must_use]
pub fn resolve_doodad_placement(
    root: &WmoRoot,
    definition: &ModdEntry,
) -> Option<WmoDoodadPlacement> {
    let name = root
        .resolve_doodad_name(definition.name_index())?
        .to_string();
    Some(WmoDoodadPlacement {
        name,
        position: definition.position,
        orientation: definition.orientation,
        scale: definition.scale,
        color: definition.color,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_with_scale_translation_and_quaternion() {
        let placement = WmoDoodadPlacement {
            name: "doodad.m2".to_string(),
            position: [1.0, 2.0, 3.0],
            orientation: [0.0, 0.0, 0.0, 1.0],
            scale: 2.0,
            color: [0, 0, 0, 255],
        };
        assert_eq!(placement.transform_point([1.0, -1.0, 0.5]), [3.0, 0.0, 4.0]);
    }

    #[test]
    fn reassigns_single_doodad_between_contiguous_sets() {
        let def = |name_index: u32| ModdEntry {
            name_index_and_flags: name_index,
            position: [name_index as f32, 0.0, 0.0],
            orientation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            color: [255, 255, 255, 255],
        };
        let mut defs: Vec<ModdEntry> = (0..6).map(def).collect();
        let set = |start_index: u32, count: u32| ModsEntry {
            name: [0; 20],
            start_index,
            count,
            padding: 0,
        };
        let mut sets = vec![set(0, 4), set(4, 2)];
        let change = reassign_doodad_set_membership(&mut defs, &mut sets, 1, 1)
            .expect("reassign doodad")
            .expect("membership changed");
        assert_eq!(change.doodad_index, 1);
        assert_eq!(change.new_index, 5);
        assert_eq!(change.from_set, 0);
        assert_eq!(change.to_set, 1);
        assert_eq!(change.order, vec![0, 2, 3, 4, 5, 1]);
        assert_eq!(
            defs.iter()
                .map(|entry| entry.name_index())
                .collect::<Vec<_>>(),
            vec![0, 2, 3, 4, 5, 1]
        );
        assert_eq!((sets[0].start_index, sets[0].count), (0, 3));
        assert_eq!((sets[1].start_index, sets[1].count), (3, 3));
        assert!(
            reassign_doodad_set_membership(&mut defs, &mut sets, 4, 1)
                .expect("noop membership")
                .is_none()
        );
    }

    #[test]
    fn reassign_rejects_non_partition_sets_and_invalid_indexes() {
        let defs_entry = ModdEntry {
            name_index_and_flags: 0,
            position: [0.0; 3],
            orientation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            color: [0; 4],
        };
        let mut defs = vec![defs_entry; 4];
        let set = |start_index: u32, count: u32| ModsEntry {
            name: [0; 20],
            start_index,
            count,
            padding: 0,
        };
        let mut gap = vec![set(0, 2), set(3, 1)];
        assert!(
            reassign_doodad_set_membership(&mut defs, &mut gap, 0, 1)
                .expect_err("gap must reject")
                .to_string()
                .contains("not contiguous")
        );
        let mut short = vec![set(0, 2)];
        assert!(
            reassign_doodad_set_membership(&mut defs, &mut short, 0, 0)
                .expect_err("uncovered doodads must reject")
                .to_string()
                .contains("cover 2 of 4")
        );
        let mut valid = vec![set(0, 2), set(2, 2)];
        assert!(
            reassign_doodad_set_membership(&mut defs, &mut valid, 9, 0)
                .expect_err("bad doodad index")
                .to_string()
                .contains("out of bounds for 4 doodads")
        );
        assert!(
            reassign_doodad_set_membership(&mut defs, &mut valid, 0, 9)
                .expect_err("bad set index")
                .to_string()
                .contains("out of bounds for 2 sets")
        );
    }

    #[test]
    fn normalizes_overlapping_and_gapped_doodad_sets() {
        let mut defs: Vec<ModdEntry> = (0..6)
            .map(|index| ModdEntry {
                name_index_and_flags: index as u32,
                position: [index as f32, 0.0, 0.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                color: [255, 255, 255, 255],
            })
            .collect();
        let make_sets = |ranges: &[(u32, u32)]| -> Vec<ModsEntry> {
            ranges
                .iter()
                .enumerate()
                .map(|(index, &(start_index, count))| {
                    let mut name = [0u8; 20];
                    let label = format!("set{index}");
                    name[..label.len()].copy_from_slice(label.as_bytes());
                    ModsEntry {
                        name,
                        start_index,
                        count,
                        padding: 0,
                    }
                })
                .collect()
        };
        // Overlap + gap: set0 0..4, set1 3..5 overlaps 3, gap 5 is nearest set1.
        let mut sets = make_sets(&[(0, 4), (3, 2)]);
        let result = normalize_doodad_set_membership(&mut defs, &mut sets);
        assert_eq!(result.original_ranges, vec![(0, 4), (3, 2)]);
        assert_eq!(result.normalized_ranges, vec![(0, 4), (4, 2)]);
        assert_eq!(result.order, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(sets[0].start_index, 0);
        assert_eq!(sets[0].count, 4);
        assert_eq!(sets[1].start_index, 4);
        assert_eq!(sets[1].count, 2);

        // Gap only: set0 0..80, set1 90..122 over 122 doodads; gap 80..90
        // splits by nearest range (80..85 -> set0, 85..90 -> set1).
        let mut defs: Vec<ModdEntry> = (0..122)
            .map(|index| ModdEntry {
                name_index_and_flags: index as u32,
                position: [index as f32, 0.0, 0.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                color: [255, 255, 255, 255],
            })
            .collect();
        let mut sets = make_sets(&[(0, 80), (90, 32)]);
        let result = normalize_doodad_set_membership(&mut defs, &mut sets);
        assert_eq!(result.normalized_ranges, vec![(0, 85), (85, 37)]);
        assert_eq!(
            defs.iter()
                .map(|def| def.name_index_and_flags)
                .collect::<Vec<_>>(),
            (0..122).collect::<Vec<_>>()
        );
        // Reassignment now succeeds on the normalized partition.
        let change = reassign_doodad_set_membership(&mut defs, &mut sets, 0, 1)
            .expect("reassign after normalization")
            .expect("membership changed");
        assert_eq!(change.from_set, 0);
        assert_eq!(change.to_set, 1);
        assert_eq!(sets[0].count, 84);
        assert_eq!(sets[1].start_index, 84);
        assert_eq!(sets[1].count, 38);

        // Already contiguous partitions are left unchanged.
        let mut clean = make_sets(&[(0, 3), (3, 3)]);
        let mut clean_defs: Vec<ModdEntry> = (0..6)
            .map(|index| ModdEntry {
                name_index_and_flags: index as u32,
                position: [index as f32, 0.0, 0.0],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                color: [255, 255, 255, 255],
            })
            .collect();
        let result = normalize_doodad_set_membership(&mut clean_defs, &mut clean);
        assert_eq!(result.order, (0..6).collect::<Vec<_>>());
        assert_eq!(result.normalized_ranges, vec![(0, 3), (3, 3)]);
    }
}
