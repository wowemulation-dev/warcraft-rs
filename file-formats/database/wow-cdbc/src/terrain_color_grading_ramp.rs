//! Typed parsing for the shipped 1.60.1 `TerrainColorGradingRamp.db2` table.
//!
//! The detail-doodad loader (`0x141b6ed70`) resolves this table from
//! `GroundEffectDoodad.TerrainColorGradingRampID`, reads fields `0`/`1`
//! (`Min`/`Max`), clamps each to `6.103515625e-05` (`2^-14`), applies
//! `log2f` (`0x143b7c1b0`), computes the ramp scale `(max == min) ? 16384 :
//! 1 / (max_log - min_log)` and offset `-min_log * scale`, and binds fields
//! `2`/`3` (`Texture0`/`Texture1`) as the two ramp textures.

use crate::{Error, Result, Wdc5Table};

/// Shipped 1.60.1/71619 `TerrainColorGradingRamp` WDC5 layout hash
/// (`A22946B5`).
pub const TERRAIN_COLOR_GRADING_RAMP_LAYOUT_HASH: u32 = 0xa229_46b5;
/// Stored `TerrainColorGradingRamp` DB2 columns; `ID` is non-inline.
pub const TERRAIN_COLOR_GRADING_RAMP_FIELD_COUNT: usize = 4;

/// One shipped `TerrainColorGradingRamp` DB2 record (`Layout A22946B5`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TerrainColorGradingRampDb2Record {
    pub id: u32,
    pub min: u32,
    pub max: u32,
    pub texture0: u32,
    pub texture1: u32,
}

/// Minimum field clamp applied before the `log2f` conversion at
/// `0x141b6eedf`/`0x141b6ef0d` (`0x38800000` = `2^-14`).
pub const TERRAIN_COLOR_GRADING_RAMP_MIN_FIELD: f32 = f32::from_bits(0x3880_0000);
/// Fallback scale stored when the clamped `log2` bounds are equal.
pub const TERRAIN_COLOR_GRADING_RAMP_FALLBACK_SCALE: f32 = 16_384.0;

impl TerrainColorGradingRampDb2Record {
    /// Clamped `log2f` of the row `Min` bound.
    #[must_use]
    pub fn log2_min(&self) -> f32 {
        (self.min as f32)
            .max(TERRAIN_COLOR_GRADING_RAMP_MIN_FIELD)
            .log2()
    }

    /// Clamped `log2f` of the row `Max` bound.
    #[must_use]
    pub fn log2_max(&self) -> f32 {
        (self.max as f32)
            .max(TERRAIN_COLOR_GRADING_RAMP_MIN_FIELD)
            .log2()
    }

    /// Ramp scale stored by the client at detail state `+0x70`:
    /// `(max_log == min_log) ? 16384.0 : 1.0 / (max_log - min_log)`.
    #[must_use]
    pub fn ramp_scale(&self) -> f32 {
        let min_log = self.log2_min();
        let max_log = self.log2_max();
        if max_log == min_log {
            TERRAIN_COLOR_GRADING_RAMP_FALLBACK_SCALE
        } else {
            1.0 / (max_log - min_log)
        }
    }

    /// Ramp offset stored by the client at detail state `+0x74`:
    /// `-min_log * scale`.
    #[must_use]
    pub fn ramp_offset(&self) -> f32 {
        -self.log2_min() * self.ramp_scale()
    }
}

fn validate_table(table: &Wdc5Table) -> Result<()> {
    let header = table.header();
    if header.layout_hash != TERRAIN_COLOR_GRADING_RAMP_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "TerrainColorGradingRamp layout hash 0x{:08X} does not match 1.60.1 layout 0x{TERRAIN_COLOR_GRADING_RAMP_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != TERRAIN_COLOR_GRADING_RAMP_FIELD_COUNT {
        return Err(Error::InvalidHeader(format!(
            "TerrainColorGradingRamp has {} DB2 fields, expected {TERRAIN_COLOR_GRADING_RAMP_FIELD_COUNT}",
            header.field_count
        )));
    }
    Ok(())
}

fn decode_row(table: &Wdc5Table, row: usize, id: u32) -> Result<TerrainColorGradingRampDb2Record> {
    Ok(TerrainColorGradingRampDb2Record {
        id,
        min: table.read_u32(row, 0, 0)?,
        max: table.read_u32(row, 1, 0)?,
        texture0: table.read_u32(row, 2, 0)?,
        texture1: table.read_u32(row, 3, 0)?,
    })
}

/// Parse all `TerrainColorGradingRamp` records from a shipped WDC5 table,
/// including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `A22946B5` or a record field is out of bounds.
pub fn parse_terrain_color_grading_ramp_records(
    table: &Wdc5Table,
) -> Result<Vec<TerrainColorGradingRampDb2Record>> {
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

/// Shipped `TerrainColorGradingRamp` table with ID-indexed lookup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerrainColorGradingRampTable {
    records: Vec<TerrainColorGradingRampDb2Record>,
}

impl TerrainColorGradingRampTable {
    /// Parse a shipped 1.60.1 `TerrainColorGradingRamp.db2` file.
    ///
    /// # Errors
    ///
    /// Returns an error when the WDC5 container or layout is unsupported.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        let table = Wdc5Table::parse_bytes(bytes)?;
        Ok(Self {
            records: parse_terrain_color_grading_ramp_records(&table)?,
        })
    }

    /// All parsed records in WDC5 row/copy order.
    #[must_use]
    pub fn records(&self) -> &[TerrainColorGradingRampDb2Record] {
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
    pub fn get(&self, id: u32) -> Option<&TerrainColorGradingRampDb2Record> {
        self.records.iter().find(|record| record.id == id)
    }
}
