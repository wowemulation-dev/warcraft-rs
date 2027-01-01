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

fn validate_doodad_placement(position: [f32; 3], orientation: [f32; 4], scale: f32) -> Result<()> {
    if !position.iter().all(|value| value.is_finite()) {
        return Err(WmoError::ValidationError(
            "WMO doodad position must be finite".to_string(),
        ));
    }
    if !orientation.iter().all(|value| value.is_finite()) {
        return Err(WmoError::ValidationError(
            "WMO doodad orientation must be finite".to_string(),
        ));
    }
    let norm_squared = orientation.iter().map(|value| value * value).sum::<f32>();
    if norm_squared <= 1e-12 {
        return Err(WmoError::ValidationError(
            "WMO doodad orientation quaternion must be non-zero".to_string(),
        ));
    }
    if !scale.is_finite() || scale <= 0.0 || scale > 1_000.0 {
        return Err(WmoError::ValidationError(format!(
            "WMO doodad scale {scale} must be positive, finite, and <= 1000"
        )));
    }
    Ok(())
}

fn ensure_doodad_name_offsets(root: &mut WmoRoot) -> Result<()> {
    if root.doodad_names.len() == root.doodad_name_offsets.len() {
        return Ok(());
    }
    let mut offsets = Vec::with_capacity(root.doodad_names.len());
    let mut cursor = 0u32;
    for name in &root.doodad_names {
        offsets.push(cursor);
        let size = u32::try_from(name.len() + 1).map_err(|_| {
            WmoError::ValidationError("WMO doodad name length overflows u32".to_string())
        })?;
        cursor = cursor.checked_add(size).ok_or_else(|| {
            WmoError::ValidationError("WMO doodad name offsets overflow u32".to_string())
        })?;
    }
    root.doodad_name_offsets = offsets;
    Ok(())
}

fn resolve_or_append_doodad_name(root: &mut WmoRoot, name: &str) -> Result<u32> {
    if name.is_empty() || name.contains('\0') {
        return Err(WmoError::ValidationError(
            "WMO doodad name must be non-empty and contain no NUL".to_string(),
        ));
    }
    ensure_doodad_name_offsets(root)?;
    if let Some(index) = root
        .doodad_names
        .iter()
        .position(|existing| existing == name)
    {
        return Ok(root.doodad_name_offsets[index]);
    }
    let mut cursor = 0u32;
    for (existing, offset) in root.doodad_names.iter().zip(&root.doodad_name_offsets) {
        let size = u32::try_from(existing.len() + 1).map_err(|_| {
            WmoError::ValidationError("WMO doodad name length overflows u32".to_string())
        })?;
        let end = offset.checked_add(size).ok_or_else(|| {
            WmoError::ValidationError("WMO doodad name offsets overflow u32".to_string())
        })?;
        cursor = cursor.max(end);
    }
    if cursor > 0x00ff_ffff {
        return Err(WmoError::ValidationError(format!(
            "WMO MODN name offset {cursor} exceeds the 24-bit MODD name index"
        )));
    }
    root.doodad_names.push(name.to_string());
    root.doodad_name_offsets.push(cursor);
    root.n_doodad_names = u32::try_from(root.doodad_names.len()).unwrap_or(u32::MAX);
    Ok(cursor)
}

/// Insert a `MODD` doodad definition into a `MODS` set.
///
/// The new definition is placed at the end of the target set's range so all
/// `MODS` ranges remain contiguous; later sets shift forward by one. The name
/// is appended to `MODN` unless an identical name already exists. `flags`
/// occupies the high eight bits of `name_index_and_flags`.
///
/// Returns the new `MODD` index.
///
/// # Errors
///
/// Returns [`WmoError::ValidationError`] for invalid placement values, a
/// missing/out-of-bounds doodad set, invalid existing set ranges, or a MODN
/// offset beyond 24 bits.
#[allow(clippy::too_many_arguments)]
pub fn insert_doodad_definition(
    root: &mut WmoRoot,
    set_index: Option<usize>,
    name: &str,
    position: [f32; 3],
    orientation: [f32; 4],
    scale: f32,
    color: [u8; 4],
    flags: u8,
) -> Result<usize> {
    validate_doodad_placement(position, orientation, scale)?;
    if root.uses_doodad_file_data_ids() {
        return Err(WmoError::ValidationError(
            "WMO root uses MODI file data IDs; use insert_doodad_definition_with_file_id"
                .to_string(),
        ));
    }
    let definition_count = root.doodad_defs.len();
    for (index, set) in root.doodad_sets.iter().enumerate() {
        let end = (set.start_index as usize)
            .checked_add(set.count as usize)
            .filter(|end| *end <= definition_count)
            .ok_or_else(|| {
                WmoError::ValidationError(format!(
                    "WMO doodad set {index} range {}..{} exceeds {definition_count} doodads",
                    set.start_index,
                    set.start_index as usize + set.count as usize
                ))
            })?;
        let _ = end;
    }
    let target_set = if root.doodad_sets.is_empty() {
        if set_index.is_some() {
            return Err(WmoError::ValidationError(
                "WMO root has no doodad sets to insert into".to_string(),
            ));
        }
        None
    } else {
        let index = set_index.ok_or_else(|| {
            WmoError::ValidationError(
                "WMO doodad insertion requires a target doodad set".to_string(),
            )
        })?;
        if index >= root.doodad_sets.len() {
            return Err(WmoError::ValidationError(format!(
                "WMO doodad set index {index} out of bounds for {} sets",
                root.doodad_sets.len()
            )));
        }
        Some(index)
    };
    let insertion_index = match target_set {
        Some(index) => {
            let set = &root.doodad_sets[index];
            set.start_index as usize + set.count as usize
        }
        None => definition_count,
    };
    // Validate the MODN append before mutating MODD/MODS.
    let before_names_len = root.doodad_names.len();
    let before_offsets_len = root.doodad_name_offsets.len();
    let before_n_names = root.n_doodad_names;
    let name_offset = resolve_or_append_doodad_name(root, name).inspect_err(|_| {
        root.doodad_names.truncate(before_names_len);
        root.doodad_name_offsets.truncate(before_offsets_len);
        root.n_doodad_names = before_n_names;
    })?;
    if let Some(target) = target_set {
        for (index, set) in root.doodad_sets.iter_mut().enumerate() {
            if index != target && set.start_index as usize >= insertion_index {
                set.start_index = set.start_index.saturating_add(1);
            }
        }
        root.doodad_sets[target].count = root.doodad_sets[target].count.saturating_add(1);
    }
    let entry = ModdEntry {
        name_index_and_flags: name_offset | (u32::from(flags) << 24),
        position,
        orientation,
        scale,
        color,
    };
    root.doodad_defs.insert(insertion_index, entry);
    root.n_doodad_defs = u32::try_from(root.doodad_defs.len()).unwrap_or(u32::MAX);
    root.n_doodad_names = u32::try_from(root.doodad_names.len()).unwrap_or(u32::MAX);
    Ok(insertion_index)
}

fn validate_insertion_target(
    root: &WmoRoot,
    set_index: Option<usize>,
) -> Result<(Option<usize>, usize)> {
    let definition_count = root.doodad_defs.len();
    for (index, set) in root.doodad_sets.iter().enumerate() {
        let end = (set.start_index as usize)
            .checked_add(set.count as usize)
            .filter(|end| *end <= definition_count)
            .ok_or_else(|| {
                WmoError::ValidationError(format!(
                    "WMO doodad set {index} range {}..{} exceeds {definition_count} doodads",
                    set.start_index,
                    set.start_index as usize + set.count as usize
                ))
            })?;
        let _ = end;
    }
    let target_set = if root.doodad_sets.is_empty() {
        if set_index.is_some() {
            return Err(WmoError::ValidationError(
                "WMO root has no doodad sets to insert into".to_string(),
            ));
        }
        None
    } else {
        let index = set_index.ok_or_else(|| {
            WmoError::ValidationError(
                "WMO doodad insertion requires a target doodad set".to_string(),
            )
        })?;
        if index >= root.doodad_sets.len() {
            return Err(WmoError::ValidationError(format!(
                "WMO doodad set index {index} out of bounds for {} sets",
                root.doodad_sets.len()
            )));
        }
        Some(index)
    };
    let insertion_index = match target_set {
        Some(index) => {
            let set = &root.doodad_sets[index];
            set.start_index as usize + set.count as usize
        }
        None => definition_count,
    };
    Ok((target_set, insertion_index))
}

fn apply_insertion_sets(root: &mut WmoRoot, target_set: Option<usize>, insertion_index: usize) {
    if let Some(target) = target_set {
        for (index, set) in root.doodad_sets.iter_mut().enumerate() {
            if index != target && set.start_index as usize >= insertion_index {
                set.start_index = set.start_index.saturating_add(1);
            }
        }
        root.doodad_sets[target].count = root.doodad_sets[target].count.saturating_add(1);
    }
}

/// Insert a `MODD` doodad definition using the modern `MODI` FileDataID table.
///
/// The root must be ID-backed (`MODN` name table empty and `MODI` in use).
/// Existing matching FileDataIDs are reused; otherwise a new `MODI` slot is
/// appended. `n_doodad_names` tracks the nonzero `MODI` count so validation
/// and writer round-trips match the sparse client table. Remaining MODD/MODS
/// insertion semantics match [`insert_doodad_definition`].
///
/// Returns the new `MODD` index.
///
/// # Errors
///
/// Returns [`WmoError::ValidationError`] for invalid placement values, a
/// zero FileDataID, a root that uses `MODN` names, missing/out-of-bounds sets,
/// or a name-index value beyond 24 bits.
#[allow(clippy::too_many_arguments)]
pub fn insert_doodad_definition_with_file_id(
    root: &mut WmoRoot,
    set_index: Option<usize>,
    file_data_id: u32,
    position: [f32; 3],
    orientation: [f32; 4],
    scale: f32,
    color: [u8; 4],
    flags: u8,
) -> Result<usize> {
    validate_doodad_placement(position, orientation, scale)?;
    if file_data_id == 0 {
        return Err(WmoError::ValidationError(
            "WMO doodad FileDataID must be non-zero".to_string(),
        ));
    }
    if !root.doodad_names.is_empty() || !root.doodad_name_offsets.is_empty() {
        return Err(WmoError::ValidationError(
            "WMO root uses MODN names; use insert_doodad_definition".to_string(),
        ));
    }
    let (target_set, insertion_index) = validate_insertion_target(root, set_index)?;
    let slot = if let Some(index) = root
        .doodad_ids
        .iter()
        .position(|&existing| existing == file_data_id)
    {
        index
    } else {
        let index = root.doodad_ids.len();
        if index > 0x00ff_ffff {
            return Err(WmoError::ValidationError(
                "WMO MODI doodad index exceeds the 24-bit MODD name index".to_string(),
            ));
        }
        root.doodad_ids.push(file_data_id);
        index
    };
    apply_insertion_sets(root, target_set, insertion_index);
    root.doodad_defs.insert(
        insertion_index,
        ModdEntry {
            name_index_and_flags: u32::try_from(slot).unwrap_or(0) | (u32::from(flags) << 24),
            position,
            orientation,
            scale,
            color,
        },
    );
    root.n_doodad_defs = u32::try_from(root.doodad_defs.len()).unwrap_or(u32::MAX);
    root.n_doodad_names =
        u32::try_from(root.doodad_ids.iter().filter(|&&id| id != 0).count()).unwrap_or(u32::MAX);
    Ok(insertion_index)
}

/// Remove the `MODD` entry at `doodad_index` and shrink/shift `MODS` ranges.
///
/// The containing set loses one doodad and later sets shift backward by one.
/// Unused `MODN` names are preserved so the edit stays lossless on undo.
///
/// # Errors
///
/// Returns [`WmoError::ValidationError`] when the index is out of bounds.
pub fn remove_doodad_definition(root: &mut WmoRoot, doodad_index: usize) -> Result<ModdEntry> {
    if doodad_index >= root.doodad_defs.len() {
        return Err(WmoError::ValidationError(format!(
            "WMO doodad index {doodad_index} out of bounds for {} doodads",
            root.doodad_defs.len()
        )));
    }
    let removed = root.doodad_defs.remove(doodad_index);
    for set in &mut root.doodad_sets {
        let start = set.start_index as usize;
        let end = start.saturating_add(set.count as usize);
        if start <= doodad_index && doodad_index < end {
            set.count = set.count.saturating_sub(1);
        } else if start > doodad_index {
            set.start_index = set.start_index.saturating_sub(1);
        }
    }
    root.n_doodad_defs = u32::try_from(root.doodad_defs.len()).unwrap_or(u32::MAX);
    root.n_doodad_names = if root.uses_doodad_file_data_ids() {
        u32::try_from(root.doodad_ids.iter().filter(|&&id| id != 0).count()).unwrap_or(u32::MAX)
    } else {
        u32::try_from(root.doodad_names.len()).unwrap_or(u32::MAX)
    };
    Ok(removed)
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
    #[test]
    fn inserts_and_removes_doodads_with_modi_file_data_ids() {
        let mut root = WmoRoot {
            version: 17,
            n_materials: 0,
            n_groups: 0,
            n_portals: 0,
            n_lights: 0,
            n_doodad_names: 2,
            n_doodad_defs: 2,
            n_doodad_sets: 2,
            ambient_color: [128, 128, 128, 255],
            wmo_id: 0,
            bounding_box_min: [0.0; 3],
            bounding_box_max: [0.0; 3],
            flags: 0,
            num_lod: 0,
            textures: Vec::new(),
            texture_offset_index_map: std::collections::HashMap::new(),
            texture_offsets: Vec::new(),
            materials: Vec::new(),
            group_names: Vec::new(),
            group_name_offsets: Vec::new(),
            group_info: Vec::new(),
            skybox: None,
            portal_vertices: Vec::new(),
            portals: Vec::new(),
            portal_refs: Vec::new(),
            visible_vertices: Vec::new(),
            visible_blocks: Vec::new(),
            lights: Vec::new(),
            doodad_sets: vec![
                ModsEntry {
                    name: [0; 20],
                    start_index: 0,
                    count: 1,
                    padding: 0,
                },
                ModsEntry {
                    name: [0; 20],
                    start_index: 1,
                    count: 1,
                    padding: 0,
                },
            ],
            doodad_names: Vec::new(),
            doodad_name_offsets: Vec::new(),
            doodad_defs: vec![
                ModdEntry {
                    name_index_and_flags: 0,
                    position: [0.0; 3],
                    orientation: [0.0, 0.0, 0.0, 1.0],
                    scale: 1.0,
                    color: [255; 4],
                },
                ModdEntry {
                    name_index_and_flags: 2,
                    position: [1.0, 0.0, 0.0],
                    orientation: [0.0, 0.0, 0.0, 1.0],
                    scale: 1.0,
                    color: [255; 4],
                },
            ],
            fogs: Vec::new(),
            fog_volumes: Vec::new(),
            fog_filters: Vec::new(),
            ambient_volumes: Vec::new(),
            ambient_group_volumes: Vec::new(),
            box_volumes: Vec::new(),
            particulate_volumes: Vec::new(),
            convex_volume_planes: Vec::new(),
            uv_transforms: Vec::new(),
            portal_extras: Vec::new(),
            light_extensions: Vec::new(),
            doodad_ids: vec![100, 0, 200],
            new_materials: Vec::new(),
            node_layers: Vec::new(),
            group_file_ids: Vec::new(),
            raw_string_chunks: Box::new(crate::root_parser::RawStringChunks::default()),
            raw_extra_chunks: Vec::new(),
            present_chunks: Vec::new(),
        };
        assert!(root.uses_doodad_file_data_ids());
        assert_eq!(root.resolve_doodad_file_id(2), Some(200));
        assert_eq!(root.resolve_doodad_file_id(1), None);

        // A new FileDataID appends a MODI slot and stores its index.
        let index = insert_doodad_definition_with_file_id(
            &mut root,
            Some(0),
            300,
            [1.0, 2.0, 3.0],
            [0.0, 0.0, 0.0, 1.0],
            2.0,
            [1, 2, 3, 4],
            0x03,
        )
        .expect("insert fdid doodad");
        assert_eq!(index, 1);
        assert_eq!(root.doodad_ids, vec![100, 0, 200, 300]);
        assert_eq!(root.n_doodad_names, 3);
        assert_eq!(root.n_doodad_defs, 3);
        assert_eq!(
            (root.doodad_sets[0].start_index, root.doodad_sets[0].count),
            (0, 2)
        );
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (2, 1)
        );
        assert_eq!(root.doodad_defs[1].name_index(), 3);
        assert_eq!(root.doodad_defs[1].name_index_and_flags >> 24, 0x03);
        assert_eq!(root.resolve_doodad_file_id(3), Some(300));

        // Reusing an existing FileDataID keeps MODI unchanged.
        let reused = insert_doodad_definition_with_file_id(
            &mut root,
            Some(1),
            200,
            [0.0; 3],
            [0.0, 0.0, 0.0, 1.0],
            1.0,
            [255; 4],
            0,
        )
        .expect("insert reused fdid");
        assert_eq!(reused, 3);
        assert_eq!(root.doodad_ids, vec![100, 0, 200, 300]);
        assert_eq!(root.doodad_defs[3].name_index(), 2);
        assert_eq!(root.n_doodad_names, 3);
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (2, 2)
        );

        let removed = remove_doodad_definition(&mut root, 1).expect("remove fdid doodad");
        assert_eq!(removed.name_index(), 3);
        assert_eq!(root.n_doodad_names, 3);
        assert_eq!(root.n_doodad_defs, 3);
        assert_eq!(root.doodad_ids, vec![100, 0, 200, 300]);
        assert_eq!(
            (root.doodad_sets[0].start_index, root.doodad_sets[0].count),
            (0, 1)
        );
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (1, 2)
        );

        // Cross-mode and value validation reject without mutation.
        let ids_before = root.doodad_ids.clone();
        let defs_before = root.doodad_defs.len();
        assert!(
            insert_doodad_definition(
                &mut root,
                Some(0),
                "a.m2",
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .expect_err("name insert on MODI root")
            .to_string()
            .contains("MODI file data IDs")
        );
        assert!(
            insert_doodad_definition_with_file_id(
                &mut root,
                Some(0),
                0,
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .is_err()
        );
        assert_eq!(root.doodad_ids, ids_before);
        assert_eq!(root.doodad_defs.len(), defs_before);

        let mut named = root.clone();
        named.doodad_names = vec!["a.m2".to_string()];
        named.doodad_name_offsets = vec![0];
        assert!(
            insert_doodad_definition_with_file_id(
                &mut named,
                Some(0),
                400,
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .expect_err("fdid insert on MODN root")
            .to_string()
            .contains("MODN names")
        );
    }

    #[test]
    fn inserts_and_removes_doodads_with_set_ranges_and_names() {
        let make_root = || {
            let entry = |name_index: u32| ModdEntry {
                name_index_and_flags: name_index,
                position: [0.0; 3],
                orientation: [0.0, 0.0, 0.0, 1.0],
                scale: 1.0,
                color: [255, 255, 255, 255],
            };
            let mut root = WmoRoot {
                version: 17,
                n_materials: 0,
                n_groups: 0,
                n_portals: 0,
                n_lights: 0,
                n_doodad_names: 2,
                n_doodad_defs: 2,
                n_doodad_sets: 2,
                ambient_color: [128, 128, 128, 255],
                wmo_id: 0,
                bounding_box_min: [0.0; 3],
                bounding_box_max: [0.0; 3],
                flags: 0,
                num_lod: 0,
                textures: Vec::new(),
                texture_offset_index_map: std::collections::HashMap::new(),
                texture_offsets: Vec::new(),
                materials: Vec::new(),
                group_names: Vec::new(),
                group_name_offsets: Vec::new(),
                group_info: Vec::new(),
                skybox: None,
                portal_vertices: Vec::new(),
                portals: Vec::new(),
                portal_refs: Vec::new(),
                visible_vertices: Vec::new(),
                visible_blocks: Vec::new(),
                lights: Vec::new(),
                doodad_sets: vec![
                    ModsEntry {
                        name: [0; 20],
                        start_index: 0,
                        count: 1,
                        padding: 0,
                    },
                    ModsEntry {
                        name: [0; 20],
                        start_index: 1,
                        count: 1,
                        padding: 0,
                    },
                ],
                doodad_names: vec!["a.mdx".to_string(), "b.mdx".to_string()],
                doodad_name_offsets: vec![0, 6],
                doodad_defs: vec![entry(0), entry(6)],
                fogs: Vec::new(),
                fog_volumes: Vec::new(),
                fog_filters: Vec::new(),
                ambient_volumes: Vec::new(),
                ambient_group_volumes: Vec::new(),
                box_volumes: Vec::new(),
                particulate_volumes: Vec::new(),
                convex_volume_planes: Vec::new(),
                uv_transforms: Vec::new(),
                portal_extras: Vec::new(),
                light_extensions: Vec::new(),
                doodad_ids: Vec::new(),
                new_materials: Vec::new(),
                node_layers: Vec::new(),
                group_file_ids: Vec::new(),
                raw_string_chunks: Box::new(crate::root_parser::RawStringChunks::default()),
                raw_extra_chunks: Vec::new(),
                present_chunks: Vec::new(),
            };
            root.n_doodad_names = u32::try_from(root.doodad_names.len()).unwrap_or(0);
            root
        };
        let mut root = make_root();
        let index = insert_doodad_definition(
            &mut root,
            Some(0),
            "c.mdx",
            [1.0, 2.0, 3.0],
            [0.0, 0.0, 0.0, 1.0],
            2.0,
            [1, 2, 3, 4],
            0x03,
        )
        .expect("insert doodad");
        assert_eq!(index, 1);
        assert_eq!(
            root.doodad_names,
            vec![
                "a.mdx".to_string(),
                "b.mdx".to_string(),
                "c.mdx".to_string()
            ]
        );
        assert_eq!(root.doodad_name_offsets, vec![0, 6, 12]);
        assert_eq!(root.n_doodad_names, 3);
        assert_eq!(root.n_doodad_defs, 3);
        assert_eq!(
            (root.doodad_sets[0].start_index, root.doodad_sets[0].count),
            (0, 2)
        );
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (2, 1)
        );
        assert_eq!(root.doodad_defs[1].name_index(), 12);
        assert_eq!(root.doodad_defs[1].name_index_and_flags >> 24, 0x03);
        assert_eq!(
            resolve_doodad_placement(&root, &root.doodad_defs[1])
                .expect("resolved inserted doodad")
                .name,
            "c.mdx"
        );

        // Reusing an existing name keeps MODN unchanged.
        let reused = insert_doodad_definition(
            &mut root,
            Some(1),
            "b.mdx",
            [0.0; 3],
            [0.0, 0.0, 0.0, 1.0],
            1.0,
            [255; 4],
            0,
        )
        .expect("insert with reused name");
        assert_eq!(reused, 3);
        assert_eq!(root.doodad_names.len(), 3);
        assert_eq!(root.doodad_defs[3].name_index(), 6);
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (2, 2)
        );

        let removed = remove_doodad_definition(&mut root, 1).expect("remove doodad");
        assert_eq!(removed.name_index(), 12);
        assert_eq!(root.n_doodad_defs, 3);
        assert_eq!(
            (root.doodad_sets[0].start_index, root.doodad_sets[0].count),
            (0, 1)
        );
        assert_eq!(
            (root.doodad_sets[1].start_index, root.doodad_sets[1].count),
            (1, 2)
        );
        assert_eq!(
            root.doodad_defs
                .iter()
                .map(ModdEntry::name_index)
                .collect::<Vec<_>>(),
            vec![0, 6, 6]
        );

        // Validation failures leave the root unchanged.
        let snapshot_names = root.doodad_names.clone();
        let snapshot_defs = root.doodad_defs.len();
        assert!(
            insert_doodad_definition(
                &mut root,
                Some(0),
                "bad\0name",
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .is_err()
        );
        assert!(
            insert_doodad_definition(
                &mut root,
                Some(9),
                "c.mdx",
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .is_err()
        );
        assert!(
            insert_doodad_definition(
                &mut root,
                Some(0),
                "c.mdx",
                [f32::NAN, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
                1.0,
                [255; 4],
                0,
            )
            .is_err()
        );
        assert!(remove_doodad_definition(&mut root, 9).is_err());
        assert_eq!(root.doodad_names, snapshot_names);
        assert_eq!(root.doodad_defs.len(), snapshot_defs);
    }
}
