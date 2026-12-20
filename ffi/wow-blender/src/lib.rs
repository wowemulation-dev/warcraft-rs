//! `PyO3` bindings for the Blender `WoW` editing transaction layer.
//!
//! The Python classes are intentionally thin: all validation and write-gating
//! semantics live in the Rust format crates and `transaction` module.

use std::path::PathBuf;

use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};

mod transaction;

use transaction::{AdtChunkSummary, AdtTransaction, TransactionError};

fn map_error(error: TransactionError) -> PyErr {
    match error {
        TransactionError::InvalidArgument(message) => PyValueError::new_err(message),
        TransactionError::Adt(error) => PyRuntimeError::new_err(error.to_string()),
    }
}

/// Summary of one ADT MCNK terrain chunk.
#[pyclass(name = "AdtChunk")]
#[derive(Debug)]
struct PyAdtChunk {
    #[pyo3(get)]
    index: usize,
    #[pyo3(get)]
    x: u32,
    #[pyo3(get)]
    y: u32,
    #[pyo3(get)]
    area_id: u32,
    #[pyo3(get)]
    position: [f32; 3],
    #[pyo3(get)]
    has_heights: bool,
    #[pyo3(get)]
    min_height: Option<f32>,
    #[pyo3(get)]
    max_height: Option<f32>,
}

impl From<AdtChunkSummary> for PyAdtChunk {
    fn from(summary: AdtChunkSummary) -> Self {
        Self {
            index: summary.index,
            x: summary.x,
            y: summary.y,
            area_id: summary.area_id,
            position: summary.position,
            has_heights: summary.has_heights,
            min_height: summary.min_height,
            max_height: summary.max_height,
        }
    }
}

/// Transactional editor for a root ADT and its split companion set.
///
/// Edits are staged in memory. `preview_files` runs the checked serialize and
/// reparse gate without touching disk. `commit` validates and atomically swaps
/// the complete split set; on failure the transaction stays dirty and existing
/// files remain unchanged. `rollback` restores the last opened/committed state.
#[pyclass(name = "AdtTransaction")]
struct PyAdtTransaction {
    inner: AdtTransaction,
}

#[pymethods]
impl PyAdtTransaction {
    /// Open a root ADT path and discover its split companions.
    #[staticmethod]
    fn open(path: PathBuf) -> PyResult<Self> {
        AdtTransaction::open(path)
            .map(|inner| Self { inner })
            .map_err(map_error)
    }

    #[getter]
    fn source_path(&self) -> String {
        self.inner.source_path().display().to_string()
    }

    #[getter]
    fn dirty(&self) -> bool {
        self.inner.is_dirty()
    }

    #[getter]
    fn version(&self) -> String {
        self.inner.version_name()
    }

    #[getter]
    fn complete(&self) -> bool {
        self.inner.is_complete()
    }

    #[getter]
    fn chunk_count(&self) -> usize {
        self.inner.chunk_count()
    }

    #[getter]
    fn components(&self) -> Vec<String> {
        self.inner.component_names()
    }

    /// Return validation errors; an empty list means the set is write-safe.
    fn validate(&self) -> Vec<String> {
        self.inner.validate()
    }

    /// Return metadata for every root MCNK chunk.
    fn chunks(&self) -> Vec<PyAdtChunk> {
        self.inner
            .chunks()
            .into_iter()
            .map(PyAdtChunk::from)
            .collect()
    }

    /// Return the 145 MCVT height values for a chunk.
    fn get_heights(&self, chunk_index: usize) -> PyResult<Vec<f32>> {
        self.inner.heights(chunk_index).map_err(map_error)
    }

    /// Replace all 145 MCVT height values for a chunk.
    #[allow(clippy::needless_pass_by_value)]
    fn set_heights(&mut self, chunk_index: usize, values: Vec<f32>) -> PyResult<()> {
        self.inner
            .set_heights(chunk_index, &values)
            .map_err(map_error)
    }

    /// Set one raw MCVT height value.
    fn set_height(&mut self, chunk_index: usize, vertex_index: usize, value: f32) -> PyResult<()> {
        self.inner
            .set_height(chunk_index, vertex_index, value)
            .map_err(map_error)
    }

    /// Set an outer-grid (9x9) height value.
    fn set_outer_height(
        &mut self,
        chunk_index: usize,
        x: usize,
        y: usize,
        value: f32,
    ) -> PyResult<()> {
        self.inner
            .set_outer_height(chunk_index, x, y, value)
            .map_err(map_error)
    }

    /// Set an inner-grid (8x8) height value.
    fn set_inner_height(
        &mut self,
        chunk_index: usize,
        x: usize,
        y: usize,
        value: f32,
    ) -> PyResult<()> {
        self.inner
            .set_inner_height(chunk_index, x, y, value)
            .map_err(map_error)
    }

    /// Run the checked serialize-and-reparse gate and return staged file bytes.
    fn preview_files<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let files = self.inner.preview_files().map_err(map_error)?;
        let result = PyDict::new(py);
        result.set_item("root", PyBytes::new(py, &files.root))?;
        if let Some(bytes) = &files.texture {
            result.set_item("tex0", PyBytes::new(py, bytes))?;
        }
        if let Some(bytes) = &files.texture_lod1 {
            result.set_item("tex1", PyBytes::new(py, bytes))?;
        }
        if let Some(bytes) = &files.object {
            result.set_item("obj0", PyBytes::new(py, bytes))?;
        }
        if let Some(bytes) = &files.object_lod1 {
            result.set_item("obj1", PyBytes::new(py, bytes))?;
        }
        if let Some(bytes) = &files.lod {
            result.set_item("lod", PyBytes::new(py, bytes))?;
        }
        Ok(result)
    }

    /// Validate and atomically commit to the source path or a new root path.
    #[allow(clippy::needless_pass_by_value)]
    fn commit(&mut self, destination: Option<PathBuf>) -> PyResult<String> {
        self.inner
            .commit(destination.as_deref())
            .map(|path| path.display().to_string())
            .map_err(map_error)
    }

    /// Discard staged edits and restore the last opened/committed state.
    fn rollback(&mut self) -> bool {
        self.inner.rollback()
    }
}

/// Open an ADT split set as a staged editing transaction.
#[pyfunction]
fn open_adt(path: PathBuf) -> PyResult<PyAdtTransaction> {
    PyAdtTransaction::open(path)
}

/// `WoW` Blender transaction bridge module.
#[pymodule]
fn wow_blender(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyAdtTransaction>()?;
    m.add_class::<PyAdtChunk>()?;
    m.add_function(wrap_pyfunction!(open_adt, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
