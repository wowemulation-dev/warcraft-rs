//! World of Warcraft WDT (World Data Table) parser library
//!
//! This library provides functionality to parse, validate, create, and convert
//! WDT files used in World of Warcraft for map data organization.
//!
//! # Features
//!
//! - Parse WDT files from any WoW version (Classic through modern)
//! - Validate WDT structure with version-aware rules
//! - Create new WDT files programmatically
//! - Convert WDT files between different WoW versions
//! - Support for all chunk types (MVER, MPHD, MAIN, MAID, MWMO, MODF)
//! - Coordinate system conversion utilities
//!
//! # Version Support
//!
//! Tested against 100+ real WDT files from:
//! - 1.12.1 (Classic)
//! - 2.4.3 (The Burning Crusade)
//! - 3.3.5a (Wrath of the Lich King)
//! - 4.3.4 (Cataclysm) - Breaking change: terrain maps lose MWMO chunks
//! - 5.4.8 (Mists of Pandaria)
//! - 8.x+ (Battle for Azeroth) - FileDataID support
//!
//! # Example
//!
//! ```no_run
//! use std::fs::File;
//! use std::io::BufReader;
//! use wow_wdt::{WdtReader, version::WowVersion};
//!
//! let file = File::open("path/to/map.wdt").unwrap();
//! let mut reader = WdtReader::new(BufReader::new(file), WowVersion::WotLK);
//! let wdt = reader.read().unwrap();
//!
//! println!("Map has {} tiles", wdt.count_existing_tiles());
//! ```

pub mod chunks;
pub mod conversion;
pub mod error;
pub mod semantic_diff;
pub mod version;

pub use semantic_diff::{WdtSemanticDiff, compare_wdt};

use crate::chunks::{
    Chunk, MaidChunk, Mai2Chunk, MainChunk, ModfChunk, MphdChunk, MverChunk, MwmoChunk,
    maid::MaidSection, mphd::FileDataIds,
};
use crate::error::{Error, Result};
use crate::version::{VersionConfig, WowVersion};
use std::io::{Read, Seek, SeekFrom, Write};

/// An unrecognized chunk preserved verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownChunk {
    /// Four-byte chunk magic as stored in the file (reversed ASCII).
    pub magic: [u8; 4],
    /// Raw chunk payload.
    pub data: Vec<u8>,
}

impl UnknownChunk {
    /// Build an unknown chunk from a logical four-character chunk name.
    pub fn from_fourcc(fourcc: &str, data: Vec<u8>) -> Result<Self> {
        Ok(Self {
            magic: parse_unknown_fourcc(fourcc)?,
            data,
        })
    }

    /// Return the logical four-character chunk name in file order.
    #[must_use]
    pub fn fourcc(&self) -> String {
        String::from_utf8_lossy(&[self.magic[3], self.magic[2], self.magic[1], self.magic[0]])
            .into_owned()
    }
}

/// A complete WDT file representation
#[derive(Debug, Clone, PartialEq)]
pub struct WdtFile {
    /// Version chunk (always required)
    pub mver: MverChunk,

    /// Map header chunk (always required)
    pub mphd: MphdChunk,

    /// Map area information (always required)
    pub main: MainChunk,

    /// FileDataIDs for map files (BfA+ only)
    pub maid: Option<MaidChunk>,

    /// Extended FileDataIDs (Forever+); first word is liquid-flow texture
    pub mai2: Option<Mai2Chunk>,

    /// Global WMO filename (WMO-only maps, or pre-4.x terrain maps)
    pub mwmo: Option<MwmoChunk>,

    /// Global WMO placement (WMO-only maps)
    pub modf: Option<ModfChunk>,

    /// Version configuration for validation
    pub version_config: VersionConfig,

    /// Unrecognized chunks preserved in file order.
    pub unknown_chunks: Vec<UnknownChunk>,
}

/// Resolved global WMO placement for a WMO-only map.
#[derive(Debug, Clone, Copy)]
pub struct GlobalWmo<'a> {
    /// Global WMO archive path.
    pub name: &'a str,
    /// Global MODF placement.
    pub placement: &'a chunks::ModfEntry,
}

impl WdtFile {
    /// Resolve the global WMO and placement for a WMO-only map.
    #[must_use]
    pub fn global_wmo(&self) -> Option<GlobalWmo<'_>> {
        let name = self.mwmo.as_ref()?.filenames.first()?.as_str();
        let placement = self.modf.as_ref()?.entries.first()?;
        Some(GlobalWmo { name, placement })
    }

    /// Create a new empty WDT file
    pub fn new(version: WowVersion) -> Self {
        Self {
            mver: MverChunk::new(),
            mphd: MphdChunk::new(),
            main: MainChunk::new(),
            maid: None,
            mai2: None,
            mwmo: None,
            modf: None,
            version_config: VersionConfig::new(version),
            unknown_chunks: Vec::new(),
        }
    }

    /// Create a new terrain map with version-appropriate chunks and flags.
    ///
    /// Pre-Cataclysm terrain WDT files carry an empty `MWMO` chunk. The
    /// default flags match the standard terrain shader setup used by the
    /// client for new pre-6.x maps.
    #[must_use]
    pub fn new_terrain(version: WowVersion) -> Self {
        let mut wdt = Self::new(version);
        wdt.mphd.flags = chunks::MphdFlags::ADT_HAS_MCCV;
        if version >= WowVersion::WotLK {
            wdt.mphd.flags |= chunks::MphdFlags::ADT_HAS_BIG_ALPHA
                | chunks::MphdFlags::ADT_HAS_DOODADREFS_SORTED_BY_SIZE_CAT;
        }
        if version >= WowVersion::Cataclysm {
            wdt.mphd.flags |= chunks::MphdFlags::UNK_FIRELANDS;
        }
        if version.has_terrain_mwmo() {
            wdt.mwmo = Some(MwmoChunk::new());
        }
        wdt
    }

    /// Create a new WMO-only map with one global WMO placement.
    pub fn new_wmo_only(version: WowVersion, wmo_name: impl Into<String>) -> Result<Self> {
        let name = validate_wmo_name(wmo_name.into())?;
        let mut wdt = Self::new_terrain(version);
        wdt.mphd.flags |= chunks::MphdFlags::WDT_USES_GLOBAL_MAP_OBJ;
        wdt.mwmo = Some(MwmoChunk {
            filenames: vec![name],
        });
        wdt.modf = Some(ModfChunk {
            entries: vec![chunks::ModfEntry::for_version(version)],
        });
        Ok(wdt)
    }

    /// Check if this is a WMO-only map
    pub fn is_wmo_only(&self) -> bool {
        self.mphd.is_wmo_only()
    }

    /// Replace the global WMO name and placement for a WMO-only map.
    pub fn set_global_wmo(
        &mut self,
        wmo_name: impl Into<String>,
        placement: chunks::ModfEntry,
    ) -> Result<()> {
        if !self.is_wmo_only() {
            return Err(Error::validation(
                "global WMO requires the WDT_USES_GLOBAL_MAP_OBJ flag",
            ));
        }
        let name = validate_wmo_name(wmo_name.into())?;
        self.mwmo = Some(MwmoChunk {
            filenames: vec![name],
        });
        self.modf = Some(ModfChunk {
            entries: vec![placement],
        });
        Ok(())
    }

    /// Remove the global WMO and return to a terrain map layout.
    pub fn remove_global_wmo(&mut self) {
        self.mphd
            .flags
            .remove(chunks::MphdFlags::WDT_USES_GLOBAL_MAP_OBJ);
        self.modf = None;
        self.mwmo = if self.version().has_terrain_mwmo() {
            Some(MwmoChunk::new())
        } else {
            None
        };
    }

    /// Add a global WMO placement, appending or reusing its `MWMO` name.
    ///
    /// Returns the placement index in `MODF`.
    pub fn add_global_wmo_placement(
        &mut self,
        wmo_name: impl Into<String>,
        mut placement: chunks::ModfEntry,
    ) -> Result<usize> {
        let name = validate_wmo_name(wmo_name.into())?;
        let mut filenames = self
            .mwmo
            .as_ref()
            .map_or_else(Vec::new, |chunk| chunk.filenames.clone());
        let name_index = if let Some(index) = filenames.iter().position(|item| item == &name) {
            index
        } else {
            filenames.push(name);
            filenames.len() - 1
        };
        placement.id = u32::try_from(name_index)
            .map_err(|_| Error::validation("global WMO name index exceeds u32"))?;
        self.mphd
            .flags
            .insert(chunks::MphdFlags::WDT_USES_GLOBAL_MAP_OBJ);
        self.mwmo = Some(MwmoChunk { filenames });
        let entries = &mut self.modf.get_or_insert_with(ModfChunk::new).entries;
        entries.push(placement);
        Ok(entries.len() - 1)
    }

    /// Remove a global WMO placement and compact unused `MWMO` names.
    ///
    /// Removing the last placement returns the map to terrain layout.
    pub fn remove_global_wmo_placement(&mut self, index: usize) -> Result<chunks::ModfEntry> {
        if !self.is_wmo_only() {
            return Err(Error::validation(
                "global WMO removal requires the WDT_USES_GLOBAL_MAP_OBJ flag",
            ));
        }
        let removed = {
            let entries = &mut self
                .modf
                .as_mut()
                .ok_or_else(|| Error::validation("WMO-only map is missing its MODF chunk"))?
                .entries;
            if index >= entries.len() {
                return Err(Error::validation(format!(
                    "global WMO placement index {index} is out of bounds for {} placements",
                    entries.len()
                )));
            }
            entries.remove(index)
        };
        if self
            .modf
            .as_ref()
            .is_some_and(|chunk| chunk.entries.is_empty())
        {
            self.remove_global_wmo();
            return Ok(removed);
        }
        let filenames = self
            .mwmo
            .as_ref()
            .ok_or_else(|| Error::validation("WMO-only map is missing its MWMO chunk"))?
            .filenames
            .clone();
        let entries = &mut self.modf.as_mut().expect("MODF present").entries;
        let mut used: Vec<u32> = entries.iter().map(|entry| entry.id).collect();
        used.sort_unstable();
        used.dedup();
        let mut remapped = Vec::with_capacity(used.len());
        let mut mapping = std::collections::BTreeMap::new();
        for old_id in used {
            let name = filenames.get(old_id as usize).ok_or_else(|| {
                Error::validation(format!(
                    "global WMO placement references missing name index {old_id}"
                ))
            })?;
            let new_id = u32::try_from(remapped.len())
                .map_err(|_| Error::validation("global WMO name index exceeds u32"))?;
            mapping.insert(old_id, new_id);
            remapped.push(name.clone());
        }
        for entry in entries {
            if let Some(&new_id) = mapping.get(&entry.id) {
                entry.id = new_id;
            }
        }
        self.mwmo = Some(MwmoChunk {
            filenames: remapped,
        });
        Ok(removed)
    }

    /// Replace one `MWMO` filename by index.
    pub fn set_global_wmo_filename(
        &mut self,
        wmo_id: usize,
        name: impl Into<String>,
    ) -> Result<()> {
        let name = validate_wmo_name(name.into())?;
        let mwmo = self
            .mwmo
            .as_mut()
            .ok_or_else(|| Error::validation("WDT has no MWMO filename table"))?;
        let count = mwmo.filenames.len();
        let slot = mwmo.filenames.get_mut(wmo_id).ok_or_else(|| {
            Error::validation(format!(
                "MWMO filename index {wmo_id} is out of bounds for {count} names"
            ))
        })?;
        *slot = name;
        Ok(())
    }

    /// Point one `MODF` placement at a named `MWMO` entry, appending it when new.
    pub fn set_global_wmo_placement_wmo_name(
        &mut self,
        index: usize,
        name: impl Into<String>,
    ) -> Result<()> {
        let name = validate_wmo_name(name.into())?;
        if !self.is_wmo_only() {
            return Err(Error::validation(
                "global WMO placement edit requires the WDT_USES_GLOBAL_MAP_OBJ flag",
            ));
        }
        let mut filenames = self
            .mwmo
            .as_ref()
            .ok_or_else(|| Error::validation("WMO-only map is missing its MWMO chunk"))?
            .filenames
            .clone();
        let name_index = if let Some(existing) = filenames.iter().position(|item| item == &name) {
            existing
        } else {
            filenames.push(name);
            filenames.len() - 1
        };
        let entries = &mut self
            .modf
            .as_mut()
            .ok_or_else(|| Error::validation("WMO-only map is missing its MODF chunk"))?
            .entries;
        let count = entries.len();
        let entry = entries.get_mut(index).ok_or_else(|| {
            Error::validation(format!(
                "global WMO placement index {index} is out of bounds for {count} placements"
            ))
        })?;
        entry.id = u32::try_from(name_index)
            .map_err(|_| Error::validation("global WMO name index exceeds u32"))?;
        self.mwmo = Some(MwmoChunk { filenames });
        Ok(())
    }

    /// Add or replace an unrecognized chunk by logical four-character name.
    pub fn set_unknown_chunk(&mut self, fourcc: &str, data: Vec<u8>) -> Result<()> {
        let chunk = UnknownChunk::from_fourcc(fourcc, data)?;
        if let Some(existing) = self
            .unknown_chunks
            .iter_mut()
            .find(|existing| existing.magic == chunk.magic)
        {
            existing.data = chunk.data;
        } else {
            self.unknown_chunks.push(chunk);
        }
        Ok(())
    }

    /// Remove an unrecognized chunk by logical four-character name.
    ///
    /// Returns `true` when a chunk was removed.
    pub fn remove_unknown_chunk(&mut self, fourcc: &str) -> Result<bool> {
        let magic = parse_unknown_fourcc(fourcc)?;
        let before = self.unknown_chunks.len();
        self.unknown_chunks.retain(|chunk| chunk.magic != magic);
        Ok(self.unknown_chunks.len() != before)
    }

    /// Mark a tile as present or absent in the `MAIN` table.
    pub fn set_tile_present(&mut self, x: usize, y: usize, present: bool) -> Result<()> {
        let entry = self.tile_entry_mut(x, y)?;
        entry.set_has_adt(present);
        Ok(())
    }

    /// Replace the flags and area value for an existing `MAIN` tile entry.
    pub fn set_tile_state(
        &mut self,
        x: usize,
        y: usize,
        present: bool,
        flags: u32,
        area_id: u32,
    ) -> Result<()> {
        let entry = self.tile_entry_mut(x, y)?;
        entry.flags = flags;
        entry.set_has_adt(present);
        entry.area_id = area_id;
        Ok(())
    }

    /// Set the per-tile area value in the `MAIN` table.
    pub fn set_tile_area_id(&mut self, x: usize, y: usize, area_id: u32) -> Result<()> {
        self.tile_entry_mut(x, y)?.area_id = area_id;
        Ok(())
    }

    /// Get a mutable `MAIN` entry with bounds checks.
    pub fn tile_entry_mut(&mut self, x: usize, y: usize) -> Result<&mut chunks::MainEntry> {
        self.main.get_mut(x, y).ok_or_else(|| {
            Error::invalid_data(
                "MAIN",
                format!(
                    "tile coordinates ({x}, {y}) are outside the {}x{} grid",
                    chunks::WDT_MAP_SIZE,
                    chunks::WDT_MAP_SIZE
                ),
            )
        })
    }

    /// List every `MAIN` entry that has ADT data.
    pub fn existing_tiles(&self) -> Vec<TileInfo> {
        let mut tiles = Vec::new();
        for y in 0..chunks::WDT_MAP_SIZE {
            for x in 0..chunks::WDT_MAP_SIZE {
                if let Some(tile) = self.get_tile(x, y)
                    && tile.has_adt
                {
                    tiles.push(tile);
                }
            }
        }
        tiles
    }

    /// Count tiles with ADT data
    pub fn count_existing_tiles(&self) -> usize {
        if let Some(ref maid) = self.maid
            && !maid.is_empty()
        {
            maid.count_existing_tiles()
        } else {
            self.main.count_existing_tiles()
        }
    }

    /// Get tile information at coordinates
    pub fn get_tile(&self, x: usize, y: usize) -> Option<TileInfo> {
        let main_entry = self.main.get(x, y)?;

        let has_adt = if let Some(ref maid) = self.maid
            && !maid.is_empty()
        {
            maid.has_tile(x, y)
        } else {
            main_entry.has_adt()
        };

        Some(TileInfo {
            x,
            y,
            has_adt,
            area_id: main_entry.area_id,
            flags: main_entry.flags,
        })
    }

    /// Get the detected WoW version
    pub fn version(&self) -> WowVersion {
        self.version_config.version
    }

    /// Install caller-supplied native Forever `MAID`/`MAI2` tables.
    ///
    /// Requires the Forever profile and an 8-section `MAID` table. The root
    /// ADT slot must match `MAIN` presence: present tiles require a non-zero
    /// root FileDataID and absent tiles require zero. Other `MAID` sections
    /// and `MAI2` liquid-flow words remain caller-owned and may be zero when
    /// those companion streams are not present; editors also preserve them
    /// when disabling a tile non-destructively.
    pub fn configure_forever_file_data_ids(
        &mut self,
        maid: MaidChunk,
        mai2: Option<Mai2Chunk>,
    ) -> Result<()> {
        if self.version() != WowVersion::Forever {
            return Err(Error::ConversionError {
                from: self.version().to_string(),
                to: WowVersion::Forever.to_string(),
                reason: "native MAID/MAI2 tables require the Forever profile".to_string(),
            });
        }
        let mai2 = mai2.unwrap_or_default();
        validate_forever_table_entries(&self.main, &maid, &mai2)?;
        let ids = FileDataIds {
            lgt: self.mphd.lgt_file_data_id.unwrap_or(self.mphd.something),
            occ: self.mphd.occ_file_data_id.unwrap_or(self.mphd.unused[0]),
            fogs: self.mphd.fogs_file_data_id.unwrap_or(self.mphd.unused[1]),
            mpv: self.mphd.mpv_file_data_id.unwrap_or(self.mphd.unused[2]),
            tex: self.mphd.tex_file_data_id.unwrap_or(self.mphd.unused[3]),
            wdl: self.mphd.wdl_file_data_id.unwrap_or(self.mphd.unused[4]),
            pd4: self.mphd.pd4_file_data_id.unwrap_or(self.mphd.unused[5]),
        };
        self.mphd.set_file_data_ids(ids);
        self.maid = Some(maid);
        self.mai2 = Some(mai2);
        Ok(())
    }

    /// Validate the native Forever `MAID`/`MAI2` tile tables against `MAIN`.
    pub fn validate_forever_file_data_ids(&self) -> Result<()> {
        if self.version() != WowVersion::Forever {
            return Err(Error::ConversionError {
                from: self.version().to_string(),
                to: WowVersion::Forever.to_string(),
                reason: "native MAID/MAI2 tables require the Forever profile".to_string(),
            });
        }
        let maid = self
            .maid
            .as_ref()
            .ok_or_else(|| Error::invalid_data("MAID", "native Forever layout requires MAID"))?;
        let mai2 = self
            .mai2
            .as_ref()
            .ok_or_else(|| Error::invalid_data("MAI2", "native Forever layout requires MAI2"))?;
        validate_forever_table_entries(&self.main, maid, mai2)
    }

    /// Structural checks that must pass before writing an edited WDT.
    pub fn validate_structure(&self) -> Result<()> {
        if self.mver.version != chunks::WDT_VERSION {
            return Err(Error::InvalidVersion(self.mver.version));
        }
        if self.main.entries.len() != chunks::WDT_MAP_SIZE
            || self
                .main
                .entries
                .iter()
                .any(|row| row.len() != chunks::WDT_MAP_SIZE)
        {
            return Err(Error::invalid_data(
                "MAIN",
                format!(
                    "expected {}x{} tile table, found {} row(s)",
                    chunks::WDT_MAP_SIZE,
                    chunks::WDT_MAP_SIZE,
                    self.main.entries.len()
                ),
            ));
        }
        if self.version() == WowVersion::Forever && self.maid.is_some() && self.mai2.is_some() {
            self.validate_forever_file_data_ids()?;
        }
        if let Some(mwmo) = &self.mwmo {
            for name in &mwmo.filenames {
                if name.is_empty() {
                    return Err(Error::invalid_data(
                        "MWMO",
                        "WMO filename must not be empty",
                    ));
                }
                if name.contains('\0') {
                    return Err(Error::invalid_data(
                        "MWMO",
                        "WMO filename must not contain a null character",
                    ));
                }
            }
        }
        if self.is_wmo_only() {
            let Some(mwmo) = &self.mwmo else {
                return Err(Error::invalid_data(
                    "MWMO",
                    "WMO-only map is missing the MWMO chunk",
                ));
            };
            if mwmo.is_empty() {
                return Err(Error::invalid_data(
                    "MWMO",
                    "WMO-only map has no WMO filename",
                ));
            }
            let Some(modf) = &self.modf else {
                return Err(Error::invalid_data(
                    "MODF",
                    "WMO-only map is missing the MODF chunk",
                ));
            };
            if modf.entries.is_empty() {
                return Err(Error::invalid_data(
                    "MODF",
                    "WMO-only map has no global WMO placement",
                ));
            }
            for entry in &modf.entries {
                if entry.id as usize >= mwmo.filenames.len() {
                    return Err(Error::invalid_data(
                        "MODF",
                        format!(
                            "placement references WMO id {} but MWMO has {} filename(s)",
                            entry.id,
                            mwmo.filenames.len()
                        ),
                    ));
                }
            }
        } else if self.modf.is_some() {
            return Err(Error::invalid_data(
                "MODF",
                "terrain map must not contain a MODF chunk",
            ));
        }
        Ok(())
    }

    /// Validate the WDT file structure
    pub fn validate(&self) -> Vec<String> {
        let mut warnings = Vec::new();

        // Version validation
        if self.mver.version != chunks::WDT_VERSION {
            warnings.push(format!(
                "Invalid WDT version: expected {}, found {}",
                chunks::WDT_VERSION,
                self.mver.version
            ));
        }

        // Flag validation
        warnings.extend(
            self.version_config
                .validate_mphd_flags(self.mphd.flags.bits()),
        );

        // MAIN table shape validation.
        if self.main.entries.len() != chunks::WDT_MAP_SIZE
            || self
                .main
                .entries
                .iter()
                .any(|row| row.len() != chunks::WDT_MAP_SIZE)
        {
            warnings.push(format!(
                "Invalid MAIN chunk: expected {}x{} tile table, found {} row(s)",
                chunks::WDT_MAP_SIZE,
                chunks::WDT_MAP_SIZE,
                self.main.entries.len()
            ));
        }

        if let Some(maid) = &self.maid
            && maid.section_count() == 0
        {
            warnings.push("Invalid MAID chunk: no FileDataID sections".to_string());
        }

        // Structure validation
        if self.is_wmo_only() {
            if self.mwmo.is_none() {
                warnings.push("WMO-only map missing MWMO chunk".to_string());
            } else if self.mwmo.as_ref().is_some_and(|mwmo| mwmo.is_empty()) {
                warnings.push("WMO-only map has empty MWMO chunk".to_string());
            }
            if self.modf.is_none() {
                warnings.push("WMO-only map missing MODF chunk".to_string());
            }
        } else {
            // Terrain map validations
            if self.modf.is_some() {
                warnings.push("Terrain map should not have MODF chunk".to_string());
            }

            // Check MWMO presence based on version
            let should_have_mwmo = self.version_config.should_have_chunk("MWMO", false);
            let has_mwmo = self.mwmo.is_some();

            if should_have_mwmo && !has_mwmo {
                warnings
                    .push("Terrain map missing expected MWMO chunk for this version".to_string());
            } else if !should_have_mwmo && has_mwmo {
                warnings.push("Terrain map has unexpected MWMO chunk for this version".to_string());
            }
        }

        // MAID validation
        if self.mphd.has_maid() && self.maid.is_none() {
            warnings
                .push("MPHD indicates MAID chunk should be present but it's missing".to_string());
        } else if !self.mphd.has_maid() && self.maid.is_some() {
            warnings.push("MAID chunk present but not indicated in MPHD flags".to_string());
        }
        if self.mai2.is_some() && self.maid.is_none() {
            warnings.push("MAI2 chunk present without MAID chunk".to_string());
        }

        for chunk in &self.unknown_chunks {
            warnings.push(format!(
                "Unknown chunk '{}' ({} bytes) preserved verbatim",
                chunk.fourcc(),
                chunk.data.len()
            ));
        }

        warnings
    }
}

fn validate_forever_table_entries(
    main: &MainChunk,
    maid: &MaidChunk,
    mai2: &Mai2Chunk,
) -> Result<()> {
    let expected_sections = MaidSection::all().len();
    if maid.section_count() != expected_sections {
        return Err(Error::invalid_data(
            "MAID",
            format!(
                "native Forever MAID requires {expected_sections} sections, found {}",
                maid.section_count()
            ),
        ));
    }
    for y in 0..chunks::WDT_MAP_SIZE {
        for x in 0..chunks::WDT_MAP_SIZE {
            let present = main.get(x, y).is_some_and(|entry| entry.has_adt());
            let entry = mai2.get(x, y).ok_or_else(|| {
                Error::invalid_data("MAI2", format!("missing MAI2 tile entry at ({x}, {y})"))
            })?;
            if present {
                let root = maid
                    .get(MaidSection::RootAdt, x, y)
                    .ok_or_else(|| Error::invalid_data("MAID", "missing section table"))?;
                if root == 0 {
                    return Err(Error::invalid_data(
                        "MAID",
                        format!(
                            "present MAIN tile ({x}, {y}) requires a non-zero root ADT FileDataID"
                        ),
                    ));
                }
            } else {
                let root = maid
                    .get(MaidSection::RootAdt, x, y)
                    .ok_or_else(|| Error::invalid_data("MAID", "missing section table"))?;
                if root != 0 {
                    return Err(Error::invalid_data(
                        "MAID",
                        format!(
                            "absent MAIN tile ({x}, {y}) has non-zero root ADT FileDataID {root}"
                        ),
                    ));
                }
                // Companion MAID sections and MAI2 liquid-flow words may stay
                // populated when an editor disables a tile non-destructively.
                let _ = entry;
            }
        }
    }
    Ok(())
}

/// Information about a specific tile
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileInfo {
    pub x: usize,
    pub y: usize,
    pub has_adt: bool,
    pub area_id: u32,
    pub flags: u32,
}

/// WDT file reader
pub struct WdtReader<R: Read + Seek> {
    reader: R,
    version: WowVersion,
}

impl<R: Read + Seek> WdtReader<R> {
    /// Create a new WDT reader
    pub fn new(reader: R, version: WowVersion) -> Self {
        Self { reader, version }
    }

    /// Read a complete WDT file
    pub fn read(&mut self) -> Result<WdtFile> {
        let mut wdt = WdtFile::new(self.version);

        // Track which chunks we've seen
        let mut has_mver = false;
        let mut has_mphd = false;
        let mut has_main = false;

        let stream_start = self.reader.stream_position()?;
        let file_end = self.reader.seek(SeekFrom::End(0))?;
        self.reader.seek(SeekFrom::Start(stream_start))?;

        // Read chunks until EOF
        loop {
            match self.read_chunk_header() {
                Ok((magic, size)) => {
                    let payload_pos = self.reader.stream_position()?;
                    let remaining = file_end.saturating_sub(payload_pos);
                    if size as u64 > remaining {
                        let reversed = [magic[3], magic[2], magic[1], magic[0]];
                        return Err(Error::InvalidChunkData {
                            chunk: String::from_utf8_lossy(&reversed).into_owned(),
                            message: format!(
                                "declared size {size} exceeds remaining {remaining} bytes"
                            ),
                        });
                    }
                    match &magic {
                        b"REVM" => {
                            wdt.mver = MverChunk::read(&mut self.reader, size)?;
                            has_mver = true;
                        }
                        b"DHPM" => {
                            wdt.mphd = MphdChunk::read(&mut self.reader, size)?;
                            has_mphd = true;
                        }
                        b"NIAM" => {
                            wdt.main = MainChunk::read(&mut self.reader, size)?;
                            has_main = true;
                        }
                        b"DIAM" => {
                            wdt.maid = Some(MaidChunk::read(&mut self.reader, size)?);
                        }
                        b"2IAM" => {
                            wdt.mai2 = Some(Mai2Chunk::read(&mut self.reader, size)?);
                        }
                        b"OMWM" => {
                            wdt.mwmo = Some(MwmoChunk::read(&mut self.reader, size)?);
                        }
                        b"FDOM" => {
                            wdt.modf = Some(ModfChunk::read(&mut self.reader, size)?);
                        }
                        _ => {
                            // Preserve unknown chunks verbatim.
                            let mut data = vec![0u8; size];
                            self.reader.read_exact(&mut data)?;
                            wdt.unknown_chunks.push(UnknownChunk { magic, data });
                        }
                    }
                }
                Err(e) => {
                    // Check if we hit EOF by matching on the Io variant
                    if let Error::Io(ref io_err) = e
                        && io_err.kind() == std::io::ErrorKind::UnexpectedEof
                    {
                        break;
                    }
                    return Err(e);
                }
            }
        }

        // Verify required chunks
        if !has_mver {
            return Err(Error::MissingChunk("MVER".to_string()));
        }
        if !has_mphd {
            return Err(Error::MissingChunk("MPHD".to_string()));
        }
        if !has_main {
            return Err(Error::MissingChunk("MAIN".to_string()));
        }

        // Detect actual version based on chunk presence and content
        let detected_version = self.detect_version(&wdt);

        // Update the WDT's version configuration with detected version
        wdt.version_config = VersionConfig::new(detected_version);

        Ok(wdt)
    }

    /// Detect WoW version based on chunk presence and content
    fn detect_version(&self, wdt: &WdtFile) -> WowVersion {
        // Version detection based on chunk presence and content:
        // 1. MAID chunk (BfA+ 8.x+)
        // 2. MWMO presence rules (Cataclysm+ breaking change)
        // 3. Flag usage patterns

        // Check for MAI2 chunk (Forever+) before MAID (BfA+)
        if wdt.mai2.is_some() {
            return WowVersion::Forever;
        }
        if wdt.maid.is_some() {
            return WowVersion::BfA;
        }

        // Check MWMO presence rules
        let has_mwmo = wdt.mwmo.is_some();
        let is_wmo_only = wdt.is_wmo_only();

        // In Cataclysm+, terrain maps don't have MWMO chunks
        // Pre-Cataclysm, all maps have MWMO chunks (even if empty)
        if !is_wmo_only && !has_mwmo {
            // Terrain map without MWMO = Cataclysm+
            // Without other indicators, assume Cataclysm
            return WowVersion::Cataclysm;
        } else if !is_wmo_only && has_mwmo {
            // Terrain map with MWMO = pre-Cataclysm
            // Check flags to differentiate further
            let flags = wdt.mphd.flags.bits();

            // Advanced flags suggest later pre-Cata versions
            if (flags & 0x0002) != 0 || (flags & 0x0004) != 0 || (flags & 0x0008) != 0 {
                // These flags were more commonly used from WotLK
                return WowVersion::WotLK;
            } else if (flags & 0x0001) != 0 || flags > 1 {
                // Basic flags suggest TBC+
                return WowVersion::TBC;
            } else {
                // Minimal flags suggest Vanilla
                return WowVersion::Classic;
            }
        }

        // WMO-only maps should have both MWMO and MODF
        if is_wmo_only && wdt.modf.is_some() {
            // Both chunks present, check flag sophistication
            let flags = wdt.mphd.flags.bits();
            if (flags & 0x0040) != 0 {
                return WowVersion::Cataclysm;
            } else if flags > 0x000F {
                return WowVersion::WotLK;
            } else if flags > 1 {
                return WowVersion::TBC;
            } else {
                return WowVersion::Classic;
            }
        }

        // Default fallback based on initial version hint
        self.version
    }

    /// Read a chunk header (magic + size)
    fn read_chunk_header(&mut self) -> Result<([u8; 4], usize)> {
        let mut magic = [0u8; 4];
        self.reader.read_exact(&mut magic)?;

        let mut buf = [0u8; 4];
        self.reader.read_exact(&mut buf)?;
        let size = u32::from_le_bytes(buf) as usize;

        Ok((magic, size))
    }
}

/// WDT file writer
pub struct WdtWriter<W: Write> {
    writer: W,
}

impl<W: Write> WdtWriter<W> {
    /// Create a new WDT writer
    pub fn new(writer: W) -> Self {
        Self { writer }
    }

    /// Write a complete WDT file
    pub fn write(&mut self, wdt: &WdtFile) -> Result<()> {
        // Write required chunks in order
        wdt.mver.write_chunk(&mut self.writer)?;
        wdt.mphd.write_chunk(&mut self.writer)?;
        wdt.main.write_chunk(&mut self.writer)?;

        // Write optional chunks
        if let Some(ref maid) = wdt.maid {
            maid.write_chunk(&mut self.writer)?;
        }

        if let Some(ref mai2) = wdt.mai2 {
            mai2.write_chunk(&mut self.writer)?;
        }

        // Write MWMO only if appropriate for the version and map type
        if let Some(ref mwmo) = wdt.mwmo {
            let should_write = wdt
                .version_config
                .should_have_chunk("MWMO", wdt.is_wmo_only());
            if should_write {
                mwmo.write_chunk(&mut self.writer)?;
            }
        }

        if let Some(ref modf) = wdt.modf {
            modf.write_chunk(&mut self.writer)?;
        }

        for chunk in &wdt.unknown_chunks {
            self.writer.write_all(&chunk.magic)?;
            self.writer
                .write_all(&(chunk.data.len() as u32).to_le_bytes())?;
            self.writer.write_all(&chunk.data)?;
        }

        Ok(())
    }

    /// Validate, serialize, reparse, and compare a WDT before writing it.
    ///
    /// The underlying writer receives no bytes if validation or reparsing fails.
    pub fn write_checked(&mut self, wdt: &WdtFile) -> Result<()> {
        wdt.validate_structure()?;
        let mut buffer = Vec::new();
        WdtWriter::new(&mut buffer).write(wdt)?;
        let mut reader = WdtReader::new(std::io::Cursor::new(&buffer), wdt.version());
        let reparsed = reader.read()?;
        let matches = wdt.mver == reparsed.mver
            && wdt.mphd == reparsed.mphd
            && wdt.main == reparsed.main
            && wdt.maid == reparsed.maid
            && wdt.mai2 == reparsed.mai2
            && wdt.mwmo == reparsed.mwmo
            && wdt.modf == reparsed.modf
            && wdt.unknown_chunks == reparsed.unknown_chunks;
        if !matches {
            return Err(Error::invalid_data(
                "WDT",
                "serialized WDT changed semantic fields after reparse",
            ));
        }
        self.writer.write_all(&buffer)?;
        Ok(())
    }
}

fn validate_wmo_name(name: String) -> Result<String> {
    if name.trim().is_empty() {
        return Err(Error::validation("global WMO name must not be empty"));
    }
    if name.contains('\0') {
        return Err(Error::validation(
            "global WMO name must not contain a null character",
        ));
    }
    Ok(name)
}

fn parse_unknown_fourcc(fourcc: &str) -> Result<[u8; 4]> {
    let bytes = fourcc.as_bytes();
    if bytes.len() != 4 || !bytes.iter().all(u8::is_ascii_graphic) {
        return Err(Error::validation(
            "unknown chunk name must be exactly four printable ASCII characters",
        ));
    }
    let magic = [bytes[3], bytes[2], bytes[1], bytes[0]];
    if matches!(
        &magic,
        b"REVM" | b"DHPM" | b"NIAM" | b"DIAM" | b"2IAM" | b"OMWM" | b"FDOM"
    ) {
        return Err(Error::validation(
            "unknown chunk name conflicts with a known WDT chunk",
        ));
    }
    Ok(magic)
}

/// Convert ADT tile coordinates to world coordinates
pub fn tile_to_world(tile_x: u32, tile_y: u32) -> (f32, f32) {
    const MAP_SIZE: f32 = 533.333_3;
    const MAP_OFFSET: f32 = 32.0 * MAP_SIZE;

    let world_x = MAP_OFFSET - (tile_y as f32 * MAP_SIZE);
    let world_y = MAP_OFFSET - (tile_x as f32 * MAP_SIZE);

    (world_x, world_y)
}

/// Convert world coordinates to ADT tile coordinates
pub fn world_to_tile(world_x: f32, world_y: f32) -> (u32, u32) {
    const MAP_SIZE: f32 = 533.333_3;
    const MAP_OFFSET: f32 = 32.0 * MAP_SIZE;

    let tile_x = ((MAP_OFFSET - world_y) / MAP_SIZE) as u32;
    let tile_y = ((MAP_OFFSET - world_x) / MAP_SIZE) as u32;

    (tile_x.min(63), tile_y.min(63))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_empty_wdt() {
        let wdt = WdtFile::new(WowVersion::Classic);
        assert_eq!(wdt.count_existing_tiles(), 0);
        assert!(!wdt.is_wmo_only());
    }

    #[test]
    fn test_wdt_read_write() {
        let mut wdt = WdtFile::new(WowVersion::BfA);

        // Set up some test data
        wdt.mphd.flags |= chunks::MphdFlags::ADT_HAS_HEIGHT_TEXTURING;
        wdt.main.get_mut(10, 20).unwrap().set_has_adt(true);
        wdt.main.get_mut(10, 20).unwrap().area_id = 1234;

        // Write to buffer
        let mut buffer = Vec::new();
        let mut writer = WdtWriter::new(&mut buffer);
        writer.write(&wdt).unwrap();

        // Read back
        let mut reader = WdtReader::new(Cursor::new(buffer), WowVersion::BfA);
        let read_wdt = reader.read().unwrap();

        // Verify
        assert_eq!(read_wdt.mphd.flags, wdt.mphd.flags);
        assert_eq!(read_wdt.main.get(10, 20).unwrap().area_id, 1234);
        assert!(read_wdt.main.get(10, 20).unwrap().has_adt());
    }

    #[test]
    fn test_coordinate_conversion() {
        // Test center of map
        let (wx, wy) = tile_to_world(32, 32);
        assert!((wx - 0.0).abs() < 0.1);
        assert!((wy - 0.0).abs() < 0.1);

        // Test reverse conversion
        let (tx, ty) = world_to_tile(wx, wy);
        assert_eq!(tx, 32);
        assert_eq!(ty, 32);
    }
}
