//! Rust-side edit transaction state for the Blender bridge.
//!
//! The transaction keeps the editable `AdtSet` and an untouched snapshot.
//! Mutations are staged in memory, validated and serialized through the
//! format's checked write path, and only then committed to disk.

use std::path::{Path, PathBuf};

use wow_adt::AdtSet;
use wow_adt::adt_set::AdtSetFiles;
use wow_adt::chunks::McvtChunk;

/// Error returned by transaction operations.
#[derive(Debug, thiserror::Error)]
pub enum TransactionError {
    /// Caller passed an invalid argument.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    /// ADT parsing, validation, or writing failed.
    #[error("ADT transaction error: {0}")]
    Adt(#[from] wow_adt::AdtError),
}

/// Summary of one MCNK chunk exposed to the UI layer.
#[derive(Debug, Clone)]
pub struct AdtChunkSummary {
    /// Chunk index in the root MCNK list.
    pub index: usize,
    /// Tile X index from the MCNK header.
    pub x: u32,
    /// Tile Y index from the MCNK header.
    pub y: u32,
    /// Area ID from the MCNK header.
    pub area_id: u32,
    /// World-space chunk position from the MCNK header.
    pub position: [f32; 3],
    /// Whether the chunk currently has MCVT heights.
    pub has_heights: bool,
    /// Minimum height value, if heights are present.
    pub min_height: Option<f32>,
    /// Maximum height value, if heights are present.
    pub max_height: Option<f32>,
}

/// Editable ADT split-set transaction.
#[derive(Debug, Clone)]
pub struct AdtTransaction {
    source_path: PathBuf,
    set: AdtSet,
    snapshot: AdtSet,
    dirty: bool,
}

impl AdtTransaction {
    /// Open an ADT split set from its root file path.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, TransactionError> {
        let source_path = path.as_ref().to_path_buf();
        let set = AdtSet::load_from_path(&source_path)?;
        Ok(Self {
            snapshot: set.clone(),
            set,
            source_path,
            dirty: false,
        })
    }

    /// Root ADT path that will be updated by default on commit.
    #[must_use]
    pub fn source_path(&self) -> &Path {
        &self.source_path
    }

    /// Whether staged edits differ from the last opened/committed state.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Debug name of the detected ADT version.
    #[must_use]
    pub fn version_name(&self) -> String {
        format!("{:?}", self.set.version())
    }

    /// Whether the loaded set has both primary split companions.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.set.is_complete()
    }

    /// Number of root MCNK terrain chunks.
    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.set.root.mcnk_chunks.len()
    }

    /// Names of loaded components in the set.
    #[must_use]
    pub fn component_names(&self) -> Vec<String> {
        let mut names = vec!["root".to_string()];
        if self.set.texture.is_some() {
            names.push("tex0".to_string());
        }
        if self.set.texture_lod1.is_some() {
            names.push("tex1".to_string());
        }
        if self.set.object.is_some() {
            names.push("obj0".to_string());
        }
        if self.set.object_lod1.is_some() {
            names.push("obj1".to_string());
        }
        if self.set.lod.is_some() {
            names.push("lod".to_string());
        }
        names
    }

    /// Run all cross-component validation checks without writing.
    #[must_use]
    pub fn validate(&self) -> Vec<String> {
        self.set.validate()
    }

    /// Return summaries for every root MCNK chunk.
    #[must_use]
    pub fn chunks(&self) -> Vec<AdtChunkSummary> {
        self.set
            .root
            .mcnk_chunks
            .iter()
            .enumerate()
            .map(|(index, chunk)| {
                let (has_heights, min_height, max_height) = match &chunk.heights {
                    Some(heights) => (
                        true,
                        heights
                            .heights
                            .iter()
                            .copied()
                            .filter(|value| !value.is_nan())
                            .reduce(f32::min),
                        heights
                            .heights
                            .iter()
                            .copied()
                            .filter(|value| !value.is_nan())
                            .reduce(f32::max),
                    ),
                    None => (false, None, None),
                };
                AdtChunkSummary {
                    index,
                    x: chunk.header.index_x,
                    y: chunk.header.index_y,
                    area_id: chunk.header.area_id,
                    position: chunk.header.position,
                    has_heights,
                    min_height,
                    max_height,
                }
            })
            .collect()
    }

    fn checked_chunk_index(&self, chunk_index: usize) -> Result<usize, TransactionError> {
        let count = self.set.root.mcnk_chunks.len();
        if chunk_index >= count {
            return Err(TransactionError::InvalidArgument(format!(
                "chunk index {chunk_index} out of range (chunk count {count})"
            )));
        }
        Ok(chunk_index)
    }

    /// Read the 145 MCVT height values of one chunk.
    pub fn heights(&self, chunk_index: usize) -> Result<Vec<f32>, TransactionError> {
        let chunk_index = self.checked_chunk_index(chunk_index)?;
        let chunk = &self.set.root.mcnk_chunks[chunk_index];
        match &chunk.heights {
            Some(heights) => Ok(heights.heights.clone()),
            None => Err(TransactionError::InvalidArgument(format!(
                "chunk {chunk_index} has no MCVT height data"
            ))),
        }
    }

    /// Replace all 145 MCVT height values of one chunk.
    pub fn set_heights(
        &mut self,
        chunk_index: usize,
        values: &[f32],
    ) -> Result<(), TransactionError> {
        let chunk_index = self.checked_chunk_index(chunk_index)?;
        if values.len() != McvtChunk::VERTEX_COUNT {
            return Err(TransactionError::InvalidArgument(format!(
                "expected {} height values, got {}",
                McvtChunk::VERTEX_COUNT,
                values.len()
            )));
        }
        if let Some(invalid) = values.iter().position(|value| !value.is_finite()) {
            return Err(TransactionError::InvalidArgument(format!(
                "height value at index {invalid} is not finite"
            )));
        }
        let chunk = &mut self.set.root.mcnk_chunks[chunk_index];
        if chunk
            .heights
            .as_ref()
            .is_some_and(|heights| heights.heights == values)
        {
            return Ok(());
        }
        chunk.heights = Some(McvtChunk {
            heights: values.to_vec(),
        });
        self.dirty = true;
        Ok(())
    }

    /// Update a single MCVT height value by raw interleaved vertex index.
    pub fn set_height(
        &mut self,
        chunk_index: usize,
        vertex_index: usize,
        value: f32,
    ) -> Result<(), TransactionError> {
        let chunk_index = self.checked_chunk_index(chunk_index)?;
        if vertex_index >= McvtChunk::VERTEX_COUNT {
            return Err(TransactionError::InvalidArgument(format!(
                "vertex index {vertex_index} out of range (vertex count {})",
                McvtChunk::VERTEX_COUNT
            )));
        }
        if !value.is_finite() {
            return Err(TransactionError::InvalidArgument(
                "height value is not finite".to_string(),
            ));
        }
        let chunk = &mut self.set.root.mcnk_chunks[chunk_index];
        let heights = chunk.heights.get_or_insert_with(|| McvtChunk {
            heights: vec![0.0; McvtChunk::VERTEX_COUNT],
        });
        if heights.heights[vertex_index].to_bits() == value.to_bits() {
            return Ok(());
        }
        heights.heights[vertex_index] = value;
        self.dirty = true;
        Ok(())
    }

    /// Update an outer-grid height (9x9 outer vertices).
    pub fn set_outer_height(
        &mut self,
        chunk_index: usize,
        x: usize,
        y: usize,
        value: f32,
    ) -> Result<(), TransactionError> {
        if x >= 9 || y >= 9 {
            return Err(TransactionError::InvalidArgument(format!(
                "outer grid coordinate ({x}, {y}) out of range (expected 0..9)"
            )));
        }
        let vertex_index = y * 17 + x;
        self.set_height(chunk_index, vertex_index, value)
    }

    /// Update an inner-grid height (8x8 inner vertices).
    pub fn set_inner_height(
        &mut self,
        chunk_index: usize,
        x: usize,
        y: usize,
        value: f32,
    ) -> Result<(), TransactionError> {
        if x >= 8 || y >= 8 {
            return Err(TransactionError::InvalidArgument(format!(
                "inner grid coordinate ({x}, {y}) out of range (expected 0..8)"
            )));
        }
        let vertex_index = y * 17 + 9 + x;
        self.set_height(chunk_index, vertex_index, value)
    }

    /// Serialize and reparse the staged set with the checked write gate.
    pub fn preview_files(&self) -> Result<AdtSetFiles, TransactionError> {
        Ok(self.set.to_files_checked()?)
    }

    /// Validate and atomically commit the staged set.
    ///
    /// When `destination` is `None`, the original root path is replaced.
    /// The transaction remains dirty and unchanged if validation or any file
    /// operation fails.
    pub fn commit(&mut self, destination: Option<&Path>) -> Result<PathBuf, TransactionError> {
        let target = destination.map_or_else(|| self.source_path.clone(), Path::to_path_buf);
        self.set.write_to_dir(&target)?;
        self.source_path.clone_from(&target);
        self.snapshot = self.set.clone();
        self.dirty = false;
        Ok(target)
    }

    /// Discard staged edits and restore the last opened/committed state.
    pub fn rollback(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        self.set = self.snapshot.clone();
        self.dirty = false;
        true
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::len_zero,
    // Heights round-trip bit-exactly through the ADT files, so the test
    // assertions compare floats for exact equality on purpose.
    clippy::float_cmp
)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture_path() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../file-formats/world-data/wow-adt/tests/data/vanilla/Azeroth_30_48.adt")
    }

    fn copy_fixture_to_temp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("Azeroth_30_48.adt");
        fs::copy(fixture_path(), &target).expect("copy ADT fixture");
        (dir, target)
    }

    #[test]
    fn staged_edit_requires_commit_and_rolls_back() {
        let (_dir, path) = copy_fixture_to_temp();
        let mut tx = AdtTransaction::open(&path).expect("open transaction");
        assert!(!tx.is_dirty());
        assert!(tx.chunk_count() > 0);
        assert_eq!(tx.validate(), Vec::<String>::new());

        let original = tx.heights(0).expect("heights");
        assert_eq!(original.len(), McvtChunk::VERTEX_COUNT);
        tx.set_height(0, 17, 1234.5).expect("set height");
        assert!(tx.is_dirty());
        assert_eq!(tx.heights(0).unwrap()[17], 1234.5);
        let preview = tx.preview_files().expect("checked preview");
        assert_ne!(preview.root.len(), 0);
        assert_eq!(
            AdtSet::load_from_path(&path).unwrap().root.mcnk_chunks[0]
                .heights
                .as_ref()
                .unwrap()
                .heights[17],
            original[17],
            "staged edit must not touch source files before commit"
        );

        assert!(tx.rollback());
        assert!(!tx.is_dirty());
        assert_eq!(tx.heights(0).unwrap()[17], original[17]);
        assert!(!tx.rollback());
    }

    #[test]
    fn commit_writes_checked_split_set_and_rejects_bad_arguments() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("source.adt");
        fs::copy(fixture_path(), &source).expect("copy fixture");
        let mut tx = AdtTransaction::open(&source).expect("open");
        tx.set_outer_height(0, 3, 4, 777.0).expect("outer height");
        assert_eq!(tx.heights(0).unwrap()[4 * 17 + 3], 777.0);

        let destination = dir.path().join("edited").join("Azeroth_30_48.adt");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        let committed = tx.commit(Some(&destination)).expect("commit");
        assert_eq!(committed, destination);
        assert!(!tx.is_dirty());
        let reloaded = AdtSet::load_from_path(&destination).unwrap();
        assert_eq!(
            reloaded.root.mcnk_chunks[0]
                .heights
                .as_ref()
                .unwrap()
                .heights[4 * 17 + 3],
            777.0
        );

        let before = fs::read(&destination).unwrap();
        let bad_destination = dir.path().join("not-a-file.adt");
        fs::create_dir(&bad_destination).unwrap();
        tx.set_height(0, 0, 888.0).unwrap();
        assert!(tx.commit(Some(&bad_destination)).is_err());
        assert!(tx.is_dirty());
        assert_eq!(fs::read(&destination).unwrap(), before);

        assert!(tx.set_heights(0, &[1.0; 3]).is_err());
        assert!(tx.set_height(0, 145, 1.0).is_err());
        assert!(tx.set_height(0, 0, f32::NAN).is_err());
        assert!(tx.set_outer_height(0, 9, 0, 1.0).is_err());
        assert!(tx.set_inner_height(0, 8, 0, 1.0).is_err());
        assert!(tx.heights(usize::MAX).is_err());
    }
}
