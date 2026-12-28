//! 1.60.1 `Lightning` WDC5 typed table reader.
//!
//! Layout `645F11FD` matches the shipped 1.60.1/71619 table: 34 stored fields
//! (excluding the non-inline `ID`), with packed two-value `BoltDirection` and
//! three-value `SoundKitID` fields followed by scalar strike, geometry, color,
//! and brightness parameters.

use crate::{Error, Result, Wdc5Table};

/// Shipped 1.60.1/71619 `Lightning` layout hash.
pub const LIGHTNING_LAYOUT_HASH: u32 = 0x645f_11fd;
/// Number of stored `Lightning` fields (excluding the non-inline `ID`).
pub const LIGHTNING_FIELD_COUNT: usize = 34;

/// 1.60.1 `Lightning` DB2 record (layout `645F11FD`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LightningDb2Record {
    pub id: u32,
    pub bolt_direction: [f32; 2],
    pub sound_kit_ids: [u32; 3],
    pub bolt_direction_variance: f32,
    pub min_divergence: f32,
    pub max_divergence: f32,
    pub min_convergence_speed: f32,
    pub max_convergence_speed: f32,
    pub segment_size: f32,
    pub min_bolt_width: f32,
    pub max_bolt_width: f32,
    pub min_bolt_height: f32,
    pub max_bolt_height: f32,
    pub max_segment_count: u32,
    pub min_strike_time: f32,
    pub max_strike_time: f32,
    pub min_end_time: f32,
    pub max_end_time: f32,
    pub min_fade_time: f32,
    pub max_fade_time: f32,
    pub min_interval_time: f32,
    pub max_interval_time: f32,
    pub flash_color: u32,
    pub bolt_color: u32,
    pub brightness: f32,
    pub min_cloud_depth: f32,
    pub max_cloud_depth: f32,
    pub min_fade_in_strength: f32,
    pub max_fade_in_strength: f32,
    pub min_strike_strength: f32,
    pub max_strike_strength: f32,
    pub ground_brightness_scalar: f32,
    pub bolt_brightness_scalar: f32,
    pub cloud_brightness_scalar: f32,
    pub sound_emitter_distance: f32,
}

fn validate_table(table: &Wdc5Table) -> Result<()> {
    let header = table.header();
    if header.layout_hash != LIGHTNING_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "Lightning layout hash {:08X} does not match expected {LIGHTNING_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != LIGHTNING_FIELD_COUNT
        || table.columns().len() != LIGHTNING_FIELD_COUNT
    {
        return Err(Error::InvalidHeader(format!(
            "Lightning field count {} does not match expected {LIGHTNING_FIELD_COUNT}",
            header.field_count
        )));
    }
    Ok(())
}

fn decode_lightning_row(table: &Wdc5Table, row: usize, id: u32) -> Result<LightningDb2Record> {
    let f32_field = |field: usize| table.read_f32(row, field, 0);
    let u32_field = |field: usize| table.read_u32(row, field, 0);
    Ok(LightningDb2Record {
        id,
        bolt_direction: [table.read_f32(row, 0, 0)?, table.read_f32(row, 0, 1)?],
        sound_kit_ids: [
            table.read_u32(row, 1, 0)?,
            table.read_u32(row, 1, 1)?,
            table.read_u32(row, 1, 2)?,
        ],
        bolt_direction_variance: f32_field(2)?,
        min_divergence: f32_field(3)?,
        max_divergence: f32_field(4)?,
        min_convergence_speed: f32_field(5)?,
        max_convergence_speed: f32_field(6)?,
        segment_size: f32_field(7)?,
        min_bolt_width: f32_field(8)?,
        max_bolt_width: f32_field(9)?,
        min_bolt_height: f32_field(10)?,
        max_bolt_height: f32_field(11)?,
        max_segment_count: u32_field(12)?,
        min_strike_time: f32_field(13)?,
        max_strike_time: f32_field(14)?,
        min_end_time: f32_field(15)?,
        max_end_time: f32_field(16)?,
        min_fade_time: f32_field(17)?,
        max_fade_time: f32_field(18)?,
        min_interval_time: f32_field(19)?,
        max_interval_time: f32_field(20)?,
        flash_color: u32_field(21)?,
        bolt_color: u32_field(22)?,
        brightness: f32_field(23)?,
        min_cloud_depth: f32_field(24)?,
        max_cloud_depth: f32_field(25)?,
        min_fade_in_strength: f32_field(26)?,
        max_fade_in_strength: f32_field(27)?,
        min_strike_strength: f32_field(28)?,
        max_strike_strength: f32_field(29)?,
        ground_brightness_scalar: f32_field(30)?,
        bolt_brightness_scalar: f32_field(31)?,
        cloud_brightness_scalar: f32_field(32)?,
        sound_emitter_distance: f32_field(33)?,
    })
}

/// Parse all `Lightning` records from a WDC5 table, including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `645F11FD` or a record field is out of bounds.
pub fn parse_lightning_records(table: &Wdc5Table) -> Result<Vec<LightningDb2Record>> {
    validate_table(table)?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_lightning_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_lightning_row(table, source_row, new_id)?);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightning_constants_match_pinned_1_60_1_layout() {
        assert_eq!(LIGHTNING_LAYOUT_HASH, 0x645f_11fd);
        assert_eq!(LIGHTNING_FIELD_COUNT, 34);
    }
}
