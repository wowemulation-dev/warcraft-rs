//! Semantic comparison of parsed WDT files.

use crate::chunks::MaidChunk;
use crate::chunks::Mai2Chunk;
use crate::chunks::ModfChunk;
use crate::WdtFile;

/// Summary of semantic differences between two WDT files.
#[derive(Debug, Clone)]
pub struct WdtSemanticDiff {
    pub source_tiles: usize,
    pub target_tiles: usize,
    pub tiles_equal: bool,
    pub tiles_differing: usize,
    pub source_flags: u32,
    pub target_flags: u32,
    pub flags_changed: bool,
    pub source_mwmo_present: bool,
    pub target_mwmo_present: bool,
    pub mwmo_removed_empty: bool,
    pub mwmo_equal: bool,
    pub modf_equal: bool,
    pub maid_equal: bool,
    pub maid_removed_empty: bool,
    pub maid_removed_nonempty: bool,
    pub maid_added_empty: bool,
    pub maid_added_nonempty: bool,
    pub mai2_equal: bool,
    pub mai2_removed_empty: bool,
    pub mai2_removed_nonempty: bool,
    pub mai2_added_empty: bool,
    pub mai2_added_nonempty: bool,
}

impl WdtSemanticDiff {
    /// True when map tile data, WMO names, placements and MAID/MAI2 file IDs
    /// are preserved. Version flag changes and removal of an empty MWMO are
    /// treated as expected container changes.
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        let maid_preserved = self.maid_equal || self.maid_removed_empty || self.maid_added_empty;
        let mai2_preserved = self.mai2_equal || self.mai2_removed_empty || self.mai2_added_empty;
        self.tiles_equal && self.mwmo_equal && self.modf_equal && maid_preserved && mai2_preserved
    }

    /// Alias used by conversion reports; WDT has no other lossy fields.
    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
    }
}

fn same_debug<T: std::fmt::Debug>(left: &T, right: &T) -> bool {
    format!("{left:?}") == format!("{right:?}")
}

fn normalized_mwmo(wdt: &WdtFile) -> Vec<String> {
    wdt.mwmo
        .as_ref()
        .map(|chunk| chunk.filenames.clone())
        .unwrap_or_default()
}

fn maid_equal(source: Option<&MaidChunk>, target: Option<&MaidChunk>) -> bool {
    match (source, target) {
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
        (Some(left), Some(right)) => {
            for y in 0..64 {
                for x in 0..64 {
                    for &section in crate::chunks::maid::MaidSection::all() {
                        if left.get(section, x, y) != right.get(section, x, y) {
                            return false;
                        }
                    }
                }
            }
            true
        }
    }
}

fn mai2_equal(source: Option<&Mai2Chunk>, target: Option<&Mai2Chunk>) -> bool {
    match (source, target) {
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
        (Some(left), Some(right)) => {
            for y in 0..64 {
                for x in 0..64 {
                    if left.get(x, y) != right.get(x, y) {
                        return false;
                    }
                }
            }
            true
        }
    }
}

fn modf_equal(source: Option<&ModfChunk>, target: Option<&ModfChunk>) -> bool {
    match (source, target) {
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
        (Some(left), Some(right)) => same_debug(left, right),
    }
}

/// Compare two parsed WDT files.
#[must_use]
pub fn compare_wdt(source: &WdtFile, target: &WdtFile) -> WdtSemanticDiff {
    let mut tiles_differing = 0usize;
    let rows = source.main.entries.len().max(target.main.entries.len());
    for y in 0..rows {
        let source_row = source.main.entries.get(y);
        let target_row = target.main.entries.get(y);
        let cols = source_row
            .map_or(0, Vec::len)
            .max(target_row.map_or(0, Vec::len));
        for x in 0..cols {
            let source_entry = source_row.and_then(|row| row.get(x));
            let target_entry = target_row.and_then(|row| row.get(x));
            match (source_entry, target_entry) {
                (Some(left), Some(right))
                    if left.flags == right.flags && left.area_id == right.area_id => {}
                _ => tiles_differing += 1,
            }
        }
    }
    let source_mwmo = normalized_mwmo(source);
    let target_mwmo = normalized_mwmo(target);
    let source_mwmo_present = source.mwmo.is_some();
    let target_mwmo_present = target.mwmo.is_some();
    let mwmo_removed_empty = source_mwmo_present && !target_mwmo_present && source_mwmo.is_empty();
    let source_maid = source.maid.as_ref();
    let target_maid = target.maid.as_ref();
    let maid_removed_empty = source_maid.is_some_and(MaidChunk::is_empty) && target_maid.is_none();
    let maid_removed_nonempty =
        source_maid.is_some_and(|chunk| !chunk.is_empty()) && target_maid.is_none();
    let maid_added_empty = source_maid.is_none() && target_maid.is_some_and(MaidChunk::is_empty);
    let maid_added_nonempty =
        source_maid.is_none() && target_maid.is_some_and(|chunk| !chunk.is_empty());
    let source_mai2 = source.mai2.as_ref();
    let target_mai2 = target.mai2.as_ref();
    let mai2_removed_empty = source_mai2.is_some_and(Mai2Chunk::is_empty) && target_mai2.is_none();
    let mai2_removed_nonempty =
        source_mai2.is_some_and(|chunk| !chunk.is_empty()) && target_mai2.is_none();
    let mai2_added_empty = source_mai2.is_none() && target_mai2.is_some_and(Mai2Chunk::is_empty);
    let mai2_added_nonempty =
        source_mai2.is_none() && target_mai2.is_some_and(|chunk| !chunk.is_empty());
    let source_flags = source.mphd.flags.bits();
    let target_flags = target.mphd.flags.bits();
    WdtSemanticDiff {
        source_tiles: source.main.count_existing_tiles(),
        target_tiles: target.main.count_existing_tiles(),
        tiles_equal: tiles_differing == 0,
        tiles_differing,
        source_flags,
        target_flags,
        flags_changed: source_flags != target_flags,
        source_mwmo_present,
        target_mwmo_present,
        mwmo_removed_empty,
        mwmo_equal: source_mwmo == target_mwmo,
        modf_equal: modf_equal(source.modf.as_ref(), target.modf.as_ref()),
        maid_equal: maid_equal(source_maid, target_maid),
        maid_removed_empty,
        maid_removed_nonempty,
        maid_added_empty,
        maid_added_nonempty,
        mai2_equal: mai2_equal(source_mai2, target_mai2),
        mai2_removed_empty,
        mai2_removed_nonempty,
        mai2_added_empty,
        mai2_added_nonempty,
    }
}
