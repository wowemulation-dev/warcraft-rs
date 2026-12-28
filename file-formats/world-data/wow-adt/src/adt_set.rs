//! High-level API for loading complete ADT split file sets.
//!
//! This module provides convenient APIs for working with Cataclysm+ split ADT files
//! as a logical unit, handling discovery, loading, and merging automatically.
//!
//! ## Quick Start
//!
//! ```no_run
//! use std::path::Path;
//! use wow_adt::adt_set::AdtSet;
//!
//! # fn example() -> Result<(), Box<dyn std::error::Error>> {
//! // Load complete split file set
//! let adt_set = AdtSet::load_from_path("Azeroth_30_30.adt")?;
//!
//! // Merge primary components for read-only preview
//! let merged = adt_set.merge_primary()?;
//!
//! println!("Merged {} MCNK chunks", merged.mcnk_chunks.len());
//! println!("Textures: {}", merged.textures.len());
//! println!("Models: {}", merged.models.len());
//! // Edit/write flows must keep the AdtSet and use validate/to_files_checked/write_to_dir.
//! # Ok(())
//! # }
//! ```
//!
//! ## References
//!
//! - [wowdev.wiki ADT/v18](https://wowdev.wiki/ADT/v18) - Split file architecture
//! - `SPLIT_FILE_ARCHITECTURE.md` - Detailed documentation

use std::fs;
use std::io::{Cursor, Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::api::{LodAdt, Obj0Adt, RootAdt, Tex0Adt};
use crate::error::{AdtError, Result};
use crate::merger::merge_split_files;
use crate::split_set::SplitFileSet;
use crate::{BuiltAdt, ParsedAdt, parse_adt, parse_adt_with_version_hint};

/// Complete set of parsed ADT split files.
///
/// Represents all files that make up a Cataclysm+ ADT tile, with automatic
/// discovery and loading from the filesystem.
///
/// # Examples
///
/// ```no_run
/// use std::path::Path;
/// use wow_adt::adt_set::AdtSet;
///
/// # fn example() -> Result<(), Box<dyn std::error::Error>> {
/// // Load complete split file set
/// let adt_set = AdtSet::load_from_path("Azeroth_30_30.adt")?;
///
/// // Check what files were loaded
/// println!("Has texture file: {}", adt_set.texture.is_some());
/// println!("Has object file: {}", adt_set.object.is_some());
/// println!("Has LOD file: {}", adt_set.lod.is_some());
///
/// // Merge primary components for read-only preview
/// let merged = adt_set.merge_primary()?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct AdtSet {
    /// Root ADT with terrain geometry
    pub root: RootAdt,

    /// Primary texture file `_tex0.adt` (optional but expected for Cataclysm+)
    pub texture: Option<Tex0Adt>,

    /// Secondary/LOD1 texture file `_tex1.adt` (optional, Cataclysm+)
    pub texture_lod1: Option<Tex0Adt>,

    /// Primary object file `_obj0.adt` (optional but expected for Cataclysm+)
    pub object: Option<Obj0Adt>,

    /// Secondary/LOD1 object file `_obj1.adt` (optional, MoP+)
    pub object_lod1: Option<Obj0Adt>,

    /// Modern object-LOD `_obj1.adt` (`MLFD`/`MLDD`/`MLDX`/`MLDL`/`MLMD`/`MLMX`)
    pub object_lod: Option<LodAdt>,

    /// LOD file (optional, Legion+ only)
    pub lod: Option<LodAdt>,
}

/// Serialized bytes for all components loaded in an [`AdtSet`].
#[derive(Debug, Clone)]
pub struct AdtSetFiles {
    /// Root terrain ADT bytes.
    pub root: Vec<u8>,
    /// `_tex0.adt` bytes, if loaded.
    pub texture: Option<Vec<u8>>,
    /// `_tex1.adt` bytes, if loaded.
    pub texture_lod1: Option<Vec<u8>>,
    /// `_obj0.adt` bytes, if loaded.
    pub object: Option<Vec<u8>>,
    /// `_obj1.adt` bytes, if loaded.
    pub object_lod1: Option<Vec<u8>>,
    /// `_lod.adt` bytes, if loaded.
    pub lod: Option<Vec<u8>>,
}

static WRITE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn temporary_sibling(path: &Path, tag: &str, sequence: u64) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("adt");
    parent.join(format!(".{name}.{}.{}.{tag}", std::process::id(), sequence))
}

fn parse_serialized_files(files: &AdtSetFiles) -> Result<AdtSet> {
    let root = match parse_adt(&mut Cursor::new(&files.root))? {
        ParsedAdt::Root(root) => *root,
        other => {
            return Err(AdtError::ValidationFailed(format!(
                "serialized root ADT reparsed as {:?}",
                other.file_type()
            )));
        }
    };
    let parse_tex = |bytes: &[u8], label: &str| -> Result<Tex0Adt> {
        match parse_adt(&mut Cursor::new(bytes))? {
            ParsedAdt::Tex0(tex) | ParsedAdt::Tex1(tex) => Ok(tex),
            other => Err(AdtError::ValidationFailed(format!(
                "serialized {label} reparsed as {:?}",
                other.file_type()
            ))),
        }
    };
    let parse_obj = |bytes: &[u8], label: &str| -> Result<Obj0Adt> {
        match parse_adt(&mut Cursor::new(bytes))? {
            ParsedAdt::Obj0(obj) | ParsedAdt::Obj1(obj) => Ok(obj),
            other => Err(AdtError::ValidationFailed(format!(
                "serialized {label} reparsed as {:?}",
                other.file_type()
            ))),
        }
    };
    let texture = files
        .texture
        .as_deref()
        .map(|bytes| parse_tex(bytes, "_tex0.adt"))
        .transpose()?;
    let texture_lod1 = files
        .texture_lod1
        .as_deref()
        .map(|bytes| parse_tex(bytes, "_tex1.adt"))
        .transpose()?;
    let object = files
        .object
        .as_deref()
        .map(|bytes| parse_obj(bytes, "_obj0.adt"))
        .transpose()?;
    let (object_lod1, object_lod) = match files.object_lod1.as_deref() {
        None => (None, None),
        Some(bytes) => match parse_adt(&mut Cursor::new(bytes))? {
            ParsedAdt::Obj0(obj) | ParsedAdt::Obj1(obj) => (Some(obj), None),
            ParsedAdt::Lod(lod) => (None, Some(lod)),
            other => {
                return Err(AdtError::ValidationFailed(format!(
                    "serialized _obj1.adt reparsed as {:?}",
                    other.file_type()
                )));
            }
        },
    };
    let lod = files
        .lod
        .as_deref()
        .map(|bytes| match parse_adt(&mut Cursor::new(bytes))? {
            ParsedAdt::Lod(lod) => Ok(lod),
            other => Err(AdtError::ValidationFailed(format!(
                "serialized _lod.adt reparsed as {:?}",
                other.file_type()
            ))),
        })
        .transpose()?;
    Ok(AdtSet {
        root,
        texture,
        texture_lod1,
        object,
        object_lod1,
        object_lod,
        lod,
    })
}

impl AdtSet {
    /// Build a checked Cataclysm/MoP split set from a new root ADT.
    ///
    /// Generates the primary `_tex0.adt` and `_obj0.adt` companions from the
    /// root data, then reparses and validates every component. The root is
    /// expected to carry terrain geometry only; texture and object data are
    /// copied into their split owners by the serializer.
    pub fn from_split_root(root: RootAdt, version: crate::version::AdtVersion) -> Result<Self> {
        if version < crate::version::AdtVersion::Cataclysm {
            return Err(AdtError::ValidationFailed(format!(
                "split ADT sets require Cataclysm or newer, got {version:?}"
            )));
        }
        let built = BuiltAdt::from_new_root_adt(root, version);
        let split = built.to_split_files()?;
        let files = AdtSetFiles {
            root: split.root,
            texture: Some(split.texture),
            texture_lod1: None,
            object: Some(split.object),
            object_lod1: None,
            lod: None,
        };
        let set = parse_serialized_files(&files)?;
        let errors = set.validate();
        if !errors.is_empty() {
            return Err(AdtError::ValidationFailed(format!(
                "new split ADT set failed validation: {}",
                errors.join("; ")
            )));
        }
        Ok(set)
    }

    /// Load complete ADT set from filesystem.
    ///
    /// Given a root ADT file path, this method automatically discovers and loads
    /// all associated split files (texture, object, LOD). Files that don't exist
    /// are simply omitted (set to `None`).
    ///
    /// # Arguments
    ///
    /// * `root_path` - Path to the root ADT file (e.g., "Azeroth_30_30.adt")
    ///
    /// # Returns
    ///
    /// `AdtSet` with root file and any present split files loaded.
    ///
    /// # Errors
    ///
    /// Returns error if:
    /// - Root file doesn't exist or can't be read
    /// - Any present split file can't be parsed
    /// - File format is invalid
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::adt_set::AdtSet;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// // Load from filesystem
    /// let adt_set = AdtSet::load_from_path("World/Maps/Azeroth/Azeroth_30_30.adt")?;
    ///
    /// // Root is always present
    /// assert_eq!(adt_set.root.mcnk_chunks.len(), 256);
    ///
    /// // Split files may or may not be present
    /// if adt_set.texture.is_some() && adt_set.object.is_some() {
    ///     println!("Complete Cataclysm+ split file set");
    /// } else {
    ///     println!("Pre-Cataclysm monolithic file");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn load_from_path(root_path: impl AsRef<Path>) -> Result<Self> {
        Self::load_from_path_with_version(root_path, None)
    }

    /// Load a complete ADT set using an explicit format version hint.
    ///
    /// Split v18 ADT files from different profiles share the same chunk layout
    /// and not every Forever component carries `MDID`/`MHID`. Passing a hint
    /// keeps converted or profile-pinned sets identified as the intended
    /// target through edit and save cycles.
    pub fn load_from_path_with_version(
        root_path: impl AsRef<Path>,
        version_hint: Option<crate::version::AdtVersion>,
    ) -> Result<Self> {
        let root_path = root_path.as_ref();

        // Discover split file paths
        let file_set = SplitFileSet::discover(root_path);

        // Load root (required)
        let root_data = fs::read(&file_set.root)?;
        let mut cursor = Cursor::new(root_data);
        let root = match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
            ParsedAdt::Root(r) => *r,
            _ => {
                return Err(crate::error::AdtError::ChunkParseError {
                    chunk: crate::chunk_id::ChunkId::MVER,
                    offset: 0,
                    details: "Expected root ADT file but got different file type".to_string(),
                });
            }
        };

        // Load texture (optional but expected for Cataclysm+)
        let texture = if let Some(tex_path) = file_set.tex0.as_ref().filter(|p| p.exists()) {
            let tex_data = fs::read(tex_path)?;
            let mut cursor = Cursor::new(tex_data);
            match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
                ParsedAdt::Tex0(t) | ParsedAdt::Tex1(t) => Some(t),
                _ => None,
            }
        } else {
            None
        };

        let texture_lod1 = if let Some(tex_path) = file_set.tex1.as_ref().filter(|p| p.exists()) {
            let tex_data = fs::read(tex_path)?;
            let mut cursor = Cursor::new(tex_data);
            match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
                ParsedAdt::Tex0(t) | ParsedAdt::Tex1(t) => Some(t),
                _ => None,
            }
        } else {
            None
        };

        // Load object (optional but expected for Cataclysm+)
        let object = if let Some(obj_path) = file_set.obj0.as_ref().filter(|p| p.exists()) {
            let obj_data = fs::read(obj_path)?;
            let mut cursor = Cursor::new(obj_data);
            match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
                ParsedAdt::Obj0(o) | ParsedAdt::Obj1(o) => Some(o),
                _ => None,
            }
        } else {
            None
        };

        let (object_lod1, object_lod) =
            if let Some(obj_path) = file_set.obj1.as_ref().filter(|p| p.exists()) {
                let obj_data = fs::read(obj_path)?;
                let mut cursor = Cursor::new(obj_data);
                match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
                    ParsedAdt::Obj0(o) | ParsedAdt::Obj1(o) => (Some(o), None),
                    ParsedAdt::Lod(l) => (None, Some(l)),
                    _ => (None, None),
                }
            } else {
                (None, None)
            };

        // Load LOD (optional, Legion+)
        let lod = if let Some(lod_path) = file_set.lod.as_ref().filter(|p| p.exists()) {
            let lod_data = fs::read(lod_path)?;
            let mut cursor = Cursor::new(lod_data);
            match parse_adt_with_version_hint(&mut cursor, version_hint)?.0 {
                ParsedAdt::Lod(l) => Some(l),
                _ => None,
            }
        } else {
            None
        };

        Ok(AdtSet {
            root,
            texture,
            texture_lod1,
            object,
            object_lod1,
            object_lod,
            lod,
        })
    }

    /// Validate every loaded component and their cross-component structure.
    ///
    /// Returns a list of human-readable errors. An empty list means the set is
    /// structurally valid and safe to edit/serialize with `to_files_checked()`.
    #[must_use]
    pub fn validate(&self) -> Vec<String> {
        let mut errors = self.root.validate();
        let root_chunk_count = self.root.mcnk_chunks.len();

        for (label, texture) in [
            ("_tex0", self.texture.as_ref()),
            ("_tex1", self.texture_lod1.as_ref()),
        ] {
            let Some(texture) = texture else { continue };
            for error in texture.validate() {
                errors.push(format!("{label}: {error}"));
            }
            if root_chunk_count > 0
                && !texture.mcnk_textures.is_empty()
                && texture.mcnk_textures.len() != root_chunk_count
            {
                errors.push(format!(
                    "{label}: {} texture MCNK entries do not match {} root MCNK chunks",
                    texture.mcnk_textures.len(),
                    root_chunk_count
                ));
            }
            for (i, chunk) in texture.mcnk_textures.iter().enumerate() {
                if root_chunk_count > 0 && chunk.index >= root_chunk_count {
                    errors.push(format!(
                        "{label}: texture MCNK {i} index {} exceeds root MCNK count {root_chunk_count}",
                        chunk.index
                    ));
                }
            }
        }

        for (label, object) in [
            ("_obj0", self.object.as_ref()),
            ("_obj1", self.object_lod1.as_ref()),
        ] {
            let Some(object) = object else { continue };
            for error in object.validate() {
                errors.push(format!("{label}: {error}"));
            }
            if root_chunk_count > 0
                && !object.mcnk_objects.is_empty()
                && object.mcnk_objects.len() != root_chunk_count
            {
                errors.push(format!(
                    "{label}: {} object MCNK entries do not match {} root MCNK chunks",
                    object.mcnk_objects.len(),
                    root_chunk_count
                ));
            }
            for (i, chunk) in object.mcnk_objects.iter().enumerate() {
                if root_chunk_count > 0 && chunk.index >= root_chunk_count {
                    errors.push(format!(
                        "{label}: object MCNK {i} index {} exceeds root MCNK count {root_chunk_count}",
                        chunk.index
                    ));
                }
            }
        }

        if let Some(lod) = &self.object_lod {
            for error in lod.validate() {
                errors.push(format!("_obj1: {error}"));
            }
        }
        if let Some(lod) = &self.lod {
            for error in lod.validate() {
                errors.push(format!("_lod: {error}"));
            }
        }

        errors
    }

    /// Merge only the primary split components into a `RootAdt` for read-only
    /// preview/rendering.
    ///
    /// This intentionally ignores secondary `_tex1.adt` / `_obj1.adt`
    /// companions and `_lod.adt`. It must not be used to serialize an edited
    /// document; edit [`AdtSet`] components and use [`AdtSet::to_files_checked`]
    /// or [`AdtSet::write_to_dir`] instead.
    pub fn merge_primary(self) -> Result<RootAdt> {
        merge_split_files(self.root, self.texture, self.object)
    }

    /// Merge split files into unified RootAdt structure.
    ///
    /// Refuses sets with secondary `_tex1.adt` / `_obj1.adt` / `_lod.adt`
    /// companions because a `RootAdt` cannot represent them without data loss.
    /// Use [`AdtSet::merge_primary`] for previews or edit/write the `AdtSet`
    /// directly.
    ///
    /// # Errors
    ///
    /// Returns error if secondary companions are present or MCNK chunk counts
    /// don't match between primary files.
    pub fn merge(self) -> Result<RootAdt> {
        let mut discarded = Vec::new();
        if self.texture_lod1.is_some() {
            discarded.push("_tex1.adt");
        }
        if self.object_lod1.is_some() || self.object_lod.is_some() {
            discarded.push("_obj1.adt");
        }
        if self.lod.is_some() {
            discarded.push("_lod.adt");
        }
        if !discarded.is_empty() {
            return Err(AdtError::ValidationFailed(format!(
                "refusing lossy merge: split set contains {}; use merge_primary() for read-only preview or edit/write AdtSet directly",
                discarded.join(", ")
            )));
        }
        self.merge_primary()
    }

    /// Serialize every loaded component of this split set without dropping
    /// secondary `_tex1.adt` / `_obj1.adt` companions or `_lod.adt` data.
    pub fn to_files(&self) -> Result<AdtSetFiles> {
        let root =
            BuiltAdt::from_root_adt(self.root.clone(), Some(self.root.version)).to_bytes()?;
        let texture = self.texture.as_ref().map(Tex0Adt::to_bytes).transpose()?;
        let texture_lod1 = self
            .texture_lod1
            .as_ref()
            .map(Tex0Adt::to_bytes)
            .transpose()?;
        let object = self.object.as_ref().map(Obj0Adt::to_bytes).transpose()?;
        let object_lod1 = match (&self.object_lod1, &self.object_lod) {
            (Some(_), Some(_)) => {
                return Err(AdtError::ValidationFailed(
                    "_obj1.adt holds both object and object-LOD data".to_string(),
                ));
            }
            (Some(object), None) => Some(object.to_bytes()?),
            (None, Some(lod)) => Some(lod.to_bytes()?),
            (None, None) => None,
        };
        let lod = self.lod.as_ref().map(LodAdt::to_bytes).transpose()?;
        Ok(AdtSetFiles {
            root,
            texture,
            texture_lod1,
            object,
            object_lod1,
            lod,
        })
    }

    /// Serialize all loaded components after validating the set and
    /// reparsing the serialized output.
    ///
    /// This is the write gate for editing workflows: validation errors or an
    /// output that fails to reparse/validate refuse serialization instead of
    /// silently writing a damaged or lossy set.
    pub fn to_files_checked(&self) -> Result<AdtSetFiles> {
        let errors = self.validate();
        if !errors.is_empty() {
            return Err(AdtError::ValidationFailed(errors.join("; ")));
        }
        let files = self.to_files()?;
        let reparsed = parse_serialized_files(&files)?;
        let errors = reparsed.validate();
        if !errors.is_empty() {
            return Err(AdtError::ValidationFailed(format!(
                "serialized ADT set failed validation after reparse: {}",
                errors.join("; ")
            )));
        }
        Ok(files)
    }

    /// Validate and write the root ADT plus all loaded split companions.
    ///
    /// Companion filenames are derived from `root_path` (`_tex0.adt`,
    /// `_tex1.adt`, `_obj0.adt`, `_obj1.adt`, `_lod.adt`). The complete set is
    /// staged to temporary siblings and swapped in with rollback on failure.
    /// Stale companions that are no longer part of the set are removed as part
    /// of the same transaction.
    pub fn write_to_dir(&self, root_path: impl AsRef<Path>) -> Result<()> {
        let root_path = root_path.as_ref();
        let files = self.to_files_checked()?;
        let parent = root_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        let stem = root_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("terrain");

        let mut outputs: Vec<(PathBuf, &[u8])> = vec![(root_path.to_path_buf(), &files.root)];
        let companion_outputs = [
            ("tex0", &files.texture),
            ("tex1", &files.texture_lod1),
            ("obj0", &files.object),
            ("obj1", &files.object_lod1),
            ("lod", &files.lod),
        ];
        for (suffix, data) in companion_outputs {
            if let Some(data) = data {
                outputs.push((parent.join(format!("{stem}_{suffix}.adt")), data));
            }
        }
        let mut stale_paths = Vec::new();
        for (suffix, data) in companion_outputs {
            if data.is_none() {
                let path = parent.join(format!("{stem}_{suffix}.adt"));
                if path.is_file() {
                    stale_paths.push(path);
                }
            }
        }

        // Validate all destinations before touching existing files.
        for (path, _) in &outputs {
            if let Ok(metadata) = fs::symlink_metadata(path)
                && !metadata.file_type().is_file()
            {
                return Err(AdtError::Io(Error::new(
                    ErrorKind::InvalidInput,
                    format!(
                        "refusing to replace non-file target with ADT write: {}",
                        path.display()
                    ),
                )));
            }
        }

        let sequence = WRITE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let mut temporary: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(outputs.len());
        for (path, data) in &outputs {
            let tmp = temporary_sibling(path, "tmp", sequence);
            if let Err(error) = fs::write(&tmp, data) {
                let _ = fs::remove_file(&tmp);
                for (tmp, _) in &temporary {
                    let _ = fs::remove_file(tmp);
                }
                return Err(error.into());
            }
            temporary.push((path.clone(), tmp));
        }

        // Back up every existing destination, including stale companions.
        let mut backups: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        let mut backup_error = None;
        for path in outputs
            .iter()
            .map(|(path, _)| path.clone())
            .chain(stale_paths.iter().cloned())
        {
            if !path.exists() {
                backups.push((path, None));
                continue;
            }
            let backup = temporary_sibling(&path, "bak", sequence);
            match fs::rename(&path, &backup) {
                Ok(()) => backups.push((path, Some(backup))),
                Err(error) => {
                    backup_error = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = backup_error {
            for (path, backup) in backups.into_iter().rev() {
                if let Some(backup) = backup {
                    let _ = fs::rename(&backup, &path);
                }
            }
            for (_, tmp) in &temporary {
                let _ = fs::remove_file(tmp);
            }
            return Err(error.into());
        }

        let mut committed: Vec<(&PathBuf, bool)> = Vec::with_capacity(outputs.len());
        let mut rename_error = None;
        for (path, tmp) in &temporary {
            match fs::rename(tmp, path) {
                Ok(()) => committed.push((path, true)),
                Err(error) => {
                    rename_error = Some(error);
                    break;
                }
            }
        }
        if let Some(error) = rename_error {
            for (path, created) in committed.into_iter().rev() {
                if created {
                    let _ = fs::remove_file(path);
                }
            }
            for (path, backup) in backups.into_iter().rev() {
                if let Some(backup) = backup {
                    let _ = fs::rename(&backup, &path);
                }
            }
            for (_, tmp) in &temporary {
                let _ = fs::remove_file(tmp);
            }
            return Err(error.into());
        }

        // Success: drop backup files (this also completes stale companion removal).
        for (_, backup) in backups {
            if let Some(backup) = backup {
                let _ = fs::remove_file(backup);
            }
        }
        Ok(())
    }

    /// Check if this represents a complete Cataclysm+ split file set.
    ///
    /// A complete set requires root, texture, and object files.
    ///
    /// # Returns
    ///
    /// `true` if texture and object files are present.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::adt_set::AdtSet;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let adt_set = AdtSet::load_from_path("Azeroth_30_30.adt")?;
    ///
    /// if adt_set.is_complete() {
    ///     println!("Complete Cataclysm+ split file set");
    /// } else {
    ///     println!("Incomplete or pre-Cataclysm file");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn is_complete(&self) -> bool {
        self.texture.is_some() && self.object.is_some()
    }

    /// Get ADT version from root file.
    ///
    /// # Returns
    ///
    /// The WoW client version this ADT was created for.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::adt_set::AdtSet;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let adt_set = AdtSet::load_from_path("Azeroth_30_30.adt")?;
    /// println!("ADT version: {:?}", adt_set.version());
    /// # Ok(())
    /// # }
    /// ```
    pub fn version(&self) -> crate::version::AdtVersion {
        let mut version = self.root.version;
        if let Some(tex) = &self.texture {
            version = version.max(tex.version);
        }
        if let Some(tex) = &self.texture_lod1 {
            version = version.max(tex.version);
        }
        if let Some(obj) = &self.object {
            version = version.max(obj.version);
        }
        if let Some(obj) = &self.object_lod1 {
            version = version.max(obj.version);
        }
        if let Some(lod) = &self.object_lod {
            version = version.max(lod.version);
        }
        if let Some(lod) = &self.lod {
            version = version.max(lod.version);
        }
        version
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::McnkChunk;
    use crate::version::AdtVersion;

    fn create_test_mcnk() -> McnkChunk {
        McnkChunk::default()
    }

    fn create_test_root() -> RootAdt {
        RootAdt {
            version: AdtVersion::Cataclysm,
            mhdr: Default::default(),
            mcin: Default::default(),
            textures: vec![],
            models: vec![],
            model_indices: vec![],
            wmos: vec![],
            wmo_indices: vec![],
            doodad_placements: vec![],
            wmo_placements: vec![],
            mcnk_chunks: vec![create_test_mcnk(), create_test_mcnk()],
            flight_bounds: None,
            water_data: None,
            texture_flags: None,
            texture_amplifier: None,
            texture_params: None,
            blend_mesh_headers: None,
            blend_mesh_bounds: None,
            blend_mesh_vertices: None,
            blend_mesh_indices: None,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn create_test_tex() -> Tex0Adt {
        Tex0Adt {
            texture_file_data_ids: Vec::new(),
            height_file_data_ids: Vec::new(),
            version: AdtVersion::Cataclysm,
            textures: vec!["texture1.blp".to_string()],
            texture_amplifier: None,
            texture_params: None,
            texture_flags: None,
            mcnk_textures: vec![],
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn create_test_obj() -> Obj0Adt {
        Obj0Adt {
            version: AdtVersion::Cataclysm,
            models: vec!["model1.m2".to_string()],
            model_indices: vec![0],
            wmos: vec![],
            wmo_indices: vec![],
            doodad_placements: vec![],
            wmo_placements: vec![],
            mcnk_objects: vec![],
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    #[test]
    fn test_parse_serialized_files_rejects_unparseable_output() {
        let files = AdtSetFiles {
            root: vec![0x00; 32],
            texture: None,
            texture_lod1: None,
            object: None,
            object_lod1: None,
            lod: None,
        };
        assert!(parse_serialized_files(&files).is_err());
    }

    #[test]
    fn test_adt_set_complete() {
        let adt_set = AdtSet {
            root: create_test_root(),
            texture: Some(create_test_tex()),
            texture_lod1: None,
            object: Some(create_test_obj()),
            object_lod1: None,
            object_lod: None,
            lod: None,
        };

        assert!(adt_set.is_complete());
        assert_eq!(adt_set.version(), AdtVersion::Cataclysm);
    }

    #[test]
    fn test_adt_set_incomplete() {
        let adt_set = AdtSet {
            root: create_test_root(),
            texture: Some(create_test_tex()),
            texture_lod1: None,
            object: None,
            object_lod1: None,
            object_lod: None,
            lod: None,
        };

        assert!(!adt_set.is_complete());
    }

    #[test]
    fn test_adt_set_merge() {
        let adt_set = AdtSet {
            root: create_test_root(),
            texture: Some(create_test_tex()),
            texture_lod1: None,
            object: Some(create_test_obj()),
            object_lod1: None,
            object_lod: None,
            lod: None,
        };

        let result = adt_set.merge();
        assert!(result.is_ok());

        let merged = result.unwrap();
        assert_eq!(merged.textures.len(), 1);
        assert_eq!(merged.models.len(), 1);
    }

    #[test]
    fn test_adt_set_routes_object_lod_obj1() {
        use crate::api::{LodAdt, LodChunk, ParsedAdt, parse_adt};
        use crate::chunk_id::ChunkId;
        use crate::chunks::{Obj1LiquidHeights, Obj1LodLevels, Obj1M2Placement, Obj1VisibilityInfo};

        let levels = Obj1LodLevels {
            m2_lod_offset: [0, 0, 0],
            m2_lod_length: [1, 0, 0],
            wmo_lod_offset: [0, 0, 0],
            wmo_lod_length: [0, 0, 0],
        };
        let placement = Obj1M2Placement {
            m2_id: 187_112,
            id: 42,
            position: [1.0, 2.0, 3.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1024,
            flags: 0x8,
        };
        let visibility = Obj1VisibilityInfo {
            bounds_min: [-1.0, -1.0, -1.0],
            bounds_max: [1.0, 1.0, 1.0],
            radius: 2.0,
        };
        let heights = Obj1LiquidHeights {
            heights: vec![12.5],
        };
        let chunks = vec![
            LodChunk {
                id: ChunkId::MVER,
                data: 18u32.to_le_bytes().to_vec(),
            },
            LodChunk {
                id: ChunkId::MLFD,
                data: levels.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDD,
                data: placement.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDX,
                data: visibility.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDL,
                data: heights.to_bytes(),
            },
        ];
        let raw_lod = LodAdt {
            version: AdtVersion::Cataclysm,
            header: None,
            heights: None,
            indices: None,
            lod_levels: None,
            quad_tree: None,
            skirt_indices: None,
            liquid_headers: Vec::new(),
            liquid_indices: Vec::new(),
            liquid_vertices: Vec::new(),
            liquid_patches: None,
            shore_distance: None,
            object_lod_levels: None,
            m2_liquid_heights: None,
            m2_placements: Vec::new(),
            m2_visibility: Vec::new(),
            wmo_placements: Vec::new(),
            wmo_visibility: Vec::new(),
            chunks,
        }
        .to_bytes()
        .unwrap();
        let ParsedAdt::Lod(parsed_lod) =
            parse_adt(&mut Cursor::new(&raw_lod)).expect("parse object-LOD")
        else {
            panic!("object-LOD did not parse as Lod");
        };
        assert_eq!(parsed_lod.m2_placements.len(), 1);
        let set = AdtSet {
            root: create_test_root(),
            texture: Some(create_test_tex()),
            texture_lod1: None,
            object: Some(create_test_obj()),
            object_lod1: None,
            object_lod: Some(parsed_lod),
            lod: None,
        };
        let errors = set.validate();
        assert!(errors.is_empty(), "{errors:?}");
        let files = set.to_files_checked().unwrap();
        assert_eq!(files.object_lod1.as_deref(), Some(raw_lod.as_slice()));
        let reparsed = parse_serialized_files(&files).unwrap();
        assert!(reparsed.object_lod.is_some());
        assert!(reparsed.object_lod1.is_none());
        assert!(reparsed.clone().merge().is_err());
    }

    #[test]
    fn test_load_from_path_with_forever_version_hint() {
        let mut root = create_test_root();
        root.textures = vec!["terrain/grass.blp".to_string()];
        root.models = vec!["world/tree.m2".to_string()];
        let built = BuiltAdt::from_root_adt(root, Some(AdtVersion::Forever));
        let files = built.to_split_files().expect("split files");
        let dir = std::env::temp_dir().join(format!("wow_adt_forever_hint_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("scene.adt"), &files.root).unwrap();
        fs::write(dir.join("scene_tex0.adt"), &files.texture).unwrap();
        fs::write(dir.join("scene_obj0.adt"), &files.object).unwrap();

        let loaded =
            AdtSet::load_from_path_with_version(dir.join("scene.adt"), Some(AdtVersion::Forever))
                .expect("load Forever set with hint");
        assert_eq!(loaded.version(), AdtVersion::Forever);
        assert_eq!(loaded.root.version, AdtVersion::Forever);
        assert_eq!(
            loaded.texture.as_ref().map(|tex| tex.version),
            Some(AdtVersion::Forever)
        );
        assert_eq!(
            loaded.object.as_ref().map(|obj| obj.version),
            Some(AdtVersion::Forever)
        );
        let merged = loaded.merge_primary().expect("merge hinted set");
        assert_eq!(merged.version, AdtVersion::Forever);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_adt_set_merge_no_optional() {
        let adt_set = AdtSet {
            root: create_test_root(),
            texture: None,
            texture_lod1: None,
            object: None,
            object_lod1: None,
            object_lod: None,
            lod: None,
        };

        let result = adt_set.merge();
        assert!(result.is_ok());

        let merged = result.unwrap();
        assert_eq!(merged.textures.len(), 0);
        assert_eq!(merged.models.len(), 0);
    }
}
