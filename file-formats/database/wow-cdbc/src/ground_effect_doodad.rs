//! Typed parsing for the shipped 1.60.1 `GroundEffectDoodad.db2` table.
//!
//! `MDDL` detail-doodad entries store a low-24-bit `GroundEffectDoodadRec`
//! ID. The shipped 1.60.1 layout (`CFD94A21`) stores model selection,
//! scale/rotation variation ranges, and flags.

use crate::{Error, Result, Wdc5Table};

/// Shipped 1.60.1/71619 `GroundEffectDoodad` WDC5 layout hash
/// (`CFD94A21`, WoWDBDefs build 71619).
pub const GROUND_EFFECT_DOODAD_DB2_LAYOUT_HASH: u32 = 0xcfd9_4a21;
/// Stored `GroundEffectDoodad` DB2 columns; `ID` is non-inline.
pub const GROUND_EFFECT_DOODAD_DB2_FIELD_COUNT: usize = 9;

/// One shipped 1.60.1 `GroundEffectDoodad` DB2 record
/// (`Layout CFD94A21`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundEffectDoodadDb2Record {
    /// Non-inline row ID referenced by `MDDL` detail-doodad entries
    /// after `value & 0x00ff_ffff`.
    pub id: u32,
    /// Model `FileDataID` for the detail doodad.
    pub model_file_data_id: u32,
    /// Placement flags (`0x1` aligns the model to the surface normal).
    pub flags: u32,
    /// Animation scale.
    pub anim_scale: f32,
    /// Push scale.
    pub push_scale: f32,
    /// Minimum random scale variation.
    pub size_variation_min: f32,
    /// Maximum random scale variation.
    pub size_variation_max: f32,
    /// Minimum random rotation variation in degrees.
    pub rotation_variation_min: f32,
    /// Maximum random rotation variation in degrees.
    pub rotation_variation_max: f32,
    /// Optional terrain color grading ramp ID.
    pub terrain_color_grading_ramp_id: u32,
}

impl Default for GroundEffectDoodadDb2Record {
    fn default() -> Self {
        Self {
            id: 0,
            model_file_data_id: 0,
            flags: 0,
            anim_scale: 1.0,
            push_scale: 1.0,
            size_variation_min: 1.0,
            size_variation_max: 1.0,
            rotation_variation_min: 0.0,
            rotation_variation_max: 0.0,
            terrain_color_grading_ramp_id: 0,
        }
    }
}

impl GroundEffectDoodadDb2Record {
    /// Whether the detail model up axis aligns to the surface normal
    /// (`GroundEffectDoodad.Flags` bit `0x1`).
    #[must_use]
    pub const fn aligns_to_normal(&self) -> bool {
        self.flags & 0x1 != 0
    }
}

fn validate_table(table: &Wdc5Table) -> Result<()> {
    let header = table.header();
    if header.layout_hash != GROUND_EFFECT_DOODAD_DB2_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "GroundEffectDoodad layout hash 0x{:08X} does not match 1.60.1 layout 0x{GROUND_EFFECT_DOODAD_DB2_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != GROUND_EFFECT_DOODAD_DB2_FIELD_COUNT {
        return Err(Error::InvalidHeader(format!(
            "GroundEffectDoodad has {} DB2 fields, expected {GROUND_EFFECT_DOODAD_DB2_FIELD_COUNT}",
            header.field_count
        )));
    }
    Ok(())
}

fn decode_row(table: &Wdc5Table, row: usize, id: u32) -> Result<GroundEffectDoodadDb2Record> {
    Ok(GroundEffectDoodadDb2Record {
        id,
        model_file_data_id: table.read_u32(row, 0, 0)?,
        flags: table.read_u32(row, 1, 0)?,
        anim_scale: table.read_f32(row, 2, 0)?,
        push_scale: table.read_f32(row, 3, 0)?,
        size_variation_min: table.read_f32(row, 4, 0)?,
        size_variation_max: table.read_f32(row, 5, 0)?,
        rotation_variation_min: table.read_f32(row, 6, 0)?,
        rotation_variation_max: table.read_f32(row, 7, 0)?,
        terrain_color_grading_ramp_id: table.read_u32(row, 8, 0)?,
    })
}

/// Parse all `GroundEffectDoodad` records from a shipped WDC5 table,
/// including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `CFD94A21` or a record field is out of bounds.
pub fn parse_ground_effect_doodad_records(
    table: &Wdc5Table,
) -> Result<Vec<GroundEffectDoodadDb2Record>> {
    validate_table(table)?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_row(table, source_row, new_id)?);
    }
    Ok(records)
}

/// Shipped `GroundEffectDoodad` table with ID-indexed lookup.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroundEffectDoodadTable {
    records: Vec<GroundEffectDoodadDb2Record>,
}

impl GroundEffectDoodadTable {
    /// Parse a shipped 1.60.1 `GroundEffectDoodad.db2` file.
    ///
    /// # Errors
    ///
    /// Returns an error when the WDC5 container or layout is unsupported.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        let table = Wdc5Table::parse_bytes(bytes)?;
        Ok(Self {
            records: parse_ground_effect_doodad_records(&table)?,
        })
    }

    /// All parsed records in WDC5 row/copy order.
    #[must_use]
    pub fn records(&self) -> &[GroundEffectDoodadDb2Record] {
        &self.records
    }

    /// Number of parsed records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// Whether the table has no records.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Look up one record by its non-inline ID.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&GroundEffectDoodadDb2Record> {
        self.records.iter().find(|record| record.id == id)
    }
}
