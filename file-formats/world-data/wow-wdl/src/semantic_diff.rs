//! Semantic comparison of parsed WDL files.

use crate::types::{HolesData, WdlFile};
use crate::version::WdlVersion;
use std::collections::HashSet;

/// Summary of semantic differences between two WDL files.
#[derive(Debug, Clone)]
pub struct WdlSemanticDiff {
    /// Source WDL version.
    pub source_version: WdlVersion,
    /// Target WDL version.
    pub target_version: WdlVersion,
    /// Tiles with a nonzero MAOF offset in the source.
    pub source_tiles: usize,
    /// Tiles with a nonzero MAOF offset in the target.
    pub target_tiles: usize,
    /// Whether tile presence matches.
    pub tile_presence_equal: bool,
    /// Tiles whose presence differs.
    pub tiles_differing: usize,
    /// Heightmap tile count in the source.
    pub source_heightmap_tiles: usize,
    /// Heightmap tile count in the target.
    pub target_heightmap_tiles: usize,
    /// Heightmap tiles whose outer/inner values differ.
    pub heightmap_differing: usize,
    /// Whether hole masks match (missing MAHO equals zero holes).
    pub holes_equal: bool,
    /// Hole entries whose masks differ.
    pub holes_differing: usize,
    /// Nonzero hole masks lost in the conversion.
    pub holes_lost_nonzero_mask: usize,
    /// Whether WMO filename tables match.
    pub wmo_filenames_equal: bool,
    /// Whether WMO offset tables match.
    pub wmo_indices_equal: bool,
    /// Whether pre-Legion WMO placements match.
    pub wmo_placements_equal: bool,
    /// Whether Legion+ M2 placements match.
    pub m2_placements_equal: bool,
    /// Whether Legion+ M2 visibility matches.
    pub m2_visibility_equal: bool,
    /// Whether Legion+ WMO placements match.
    pub wmo_legion_placements_equal: bool,
    /// Whether Legion+ WMO visibility matches.
    pub wmo_legion_visibility_equal: bool,
}

impl WdlSemanticDiff {
    /// True when tile presence, heightmap data, holes, WMO and M2/Legion
    /// placement data are preserved. A zero-mask MAHO added during TBC+
    /// conversion is equivalent to no holes.
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.tile_presence_equal
            && self.heightmap_differing == 0
            && self.holes_equal
            && self.holes_lost_nonzero_mask == 0
            && self.wmo_filenames_equal
            && self.wmo_indices_equal
            && self.wmo_placements_equal
            && self.m2_placements_equal
            && self.m2_visibility_equal
            && self.wmo_legion_placements_equal
            && self.wmo_legion_visibility_equal
    }

    /// Alias for conversion report consumers.
    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
    }
}

fn same_debug<T: std::fmt::Debug>(left: &T, right: &T) -> bool {
    format!("{left:?}") == format!("{right:?}")
}

fn hole_masks(file: &WdlFile, key: &(u32, u32)) -> [u16; 16] {
    file.holes_data
        .get(key)
        .map(|holes| holes.hole_masks)
        .unwrap_or_else(|| HolesData::new().hole_masks)
}

/// Compare two parsed WDL files.
#[must_use]
pub fn compare_wdl(source: &WdlFile, target: &WdlFile) -> WdlSemanticDiff {
    let mut tiles_differing = 0usize;
    let mut source_tiles = 0usize;
    let mut target_tiles = 0usize;
    for index in 0..source
        .map_tile_offsets
        .len()
        .min(target.map_tile_offsets.len())
    {
        let source_present = source.map_tile_offsets[index] != 0;
        let target_present = target.map_tile_offsets[index] != 0;
        source_tiles += usize::from(source_present);
        target_tiles += usize::from(target_present);
        if source_present != target_present {
            tiles_differing += 1;
        }
    }
    if source.map_tile_offsets.len() != target.map_tile_offsets.len() {
        tiles_differing += 1;
    }

    let keys: HashSet<(u32, u32)> = source
        .heightmap_tiles
        .keys()
        .chain(target.heightmap_tiles.keys())
        .copied()
        .collect();
    let mut heightmap_differing = 0usize;
    for key in &keys {
        let equal = match (
            source.heightmap_tiles.get(key),
            target.heightmap_tiles.get(key),
        ) {
            (Some(left), Some(right)) => {
                left.outer_values == right.outer_values && left.inner_values == right.inner_values
            }
            _ => false,
        };
        if !equal {
            heightmap_differing += 1;
        }
    }

    let hole_keys: HashSet<(u32, u32)> = source
        .holes_data
        .keys()
        .chain(target.holes_data.keys())
        .copied()
        .collect();
    let mut holes_differing = 0usize;
    let mut holes_lost_nonzero_mask = 0usize;
    for key in &hole_keys {
        let source_masks = hole_masks(source, key);
        let target_masks = hole_masks(target, key);
        if source_masks != target_masks {
            holes_differing += 1;
            if source.holes_data.contains_key(key) && source_masks.iter().any(|mask| *mask != 0) {
                holes_lost_nonzero_mask += 1;
            }
        }
    }

    WdlSemanticDiff {
        source_version: source.version,
        target_version: target.version,
        source_tiles,
        target_tiles,
        tile_presence_equal: tiles_differing == 0,
        tiles_differing,
        source_heightmap_tiles: source.heightmap_tiles.len(),
        target_heightmap_tiles: target.heightmap_tiles.len(),
        heightmap_differing,
        holes_equal: holes_differing == 0,
        holes_differing,
        holes_lost_nonzero_mask,
        wmo_filenames_equal: source.wmo_filenames == target.wmo_filenames,
        wmo_indices_equal: source.wmo_indices == target.wmo_indices,
        wmo_placements_equal: same_debug(&source.wmo_placements, &target.wmo_placements),
        m2_placements_equal: same_debug(&source.m2_placements, &target.m2_placements),
        m2_visibility_equal: same_debug(&source.m2_visibility, &target.m2_visibility),
        wmo_legion_placements_equal: same_debug(
            &source.wmo_legion_placements,
            &target.wmo_legion_placements,
        ),
        wmo_legion_visibility_equal: same_debug(
            &source.wmo_legion_visibility,
            &target.wmo_legion_visibility,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_wdl_files_compare_preserved() {
        let mut file = WdlFile::with_version(WdlVersion::Tbc);
        file.map_tile_offsets[0] = 32;
        let diff = compare_wdl(&file, &file);
        assert!(diff.content_preserved());
        assert_eq!(diff.source_tiles, 1);
    }

    #[test]
    fn default_zero_holes_equal_missing_holes() {
        let mut source = WdlFile::with_version(WdlVersion::Vanilla);
        let mut target = WdlFile::with_version(WdlVersion::Tbc);
        source.heightmap_tiles.insert((1, 1), Default::default());
        target.heightmap_tiles.insert((1, 1), Default::default());
        target.holes_data.insert((1, 1), HolesData::new());
        let diff = compare_wdl(&source, &target);
        assert!(diff.holes_equal);
        assert!(diff.content_preserved());
    }
}
