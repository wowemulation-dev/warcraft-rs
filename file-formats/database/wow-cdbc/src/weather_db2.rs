//! 1.60.1 `Weather` and `WeatherXParticulate` WDC5 typed table readers.
//!
//! Layout hashes and field order match the pinned 1.60.1/71619 image and the
//! shipped DB2 files: `Weather` layout `1628B83C` (23 stored fields plus the
//! non-inline `ID`), and `WeatherXParticulate` layout `568F5BC4` (one stored
//! `FileDataID` field plus the `ParentWeatherID` relation).

use crate::{Error, Result, Wdc5Table};

/// Shipped 1.60.1/71619 `Weather` layout hash.
pub const WEATHER_LAYOUT_HASH: u32 = 0x1628_b83c;
/// Number of stored `Weather` fields (excluding the non-inline `ID`).
pub const WEATHER_FIELD_COUNT: usize = 23;
/// Shipped 1.60.1/71619 `WeatherXParticulate` layout hash.
pub const WEATHER_X_PARTICULATE_LAYOUT_HASH: u32 = 0x568f_5bc4;
/// Number of stored `WeatherXParticulate` fields (`FileDataID`).
pub const WEATHER_X_PARTICULATE_FIELD_COUNT: usize = 1;

/// 1.60.1 `Weather` DB2 record (layout `1628B83C`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WeatherDb2Record {
    pub id: u32,
    pub weather_type: u8,
    pub field_9_0_1_33978_001: u8,
    pub transition_skybox: f32,
    pub ambience_id: u32,
    pub sound_ambience_id: u16,
    pub effect_type: u8,
    pub effect_texture_file_data_id: u32,
    pub wind_settings_id: u8,
    pub scale: f32,
    pub volatility: f32,
    pub twinkle_intensity: f32,
    pub fall_modifier: f32,
    pub rotational_speed: f32,
    pub particulate_file_data_id: u32,
    pub volume_edge_fade_start: f32,
    pub override_color: u32,
    pub override_color_intensity: f32,
    pub override_count: f32,
    pub override_opacity: f32,
    pub volume_flags: u32,
    pub lightning_id: u32,
    pub intensity: [f32; 2],
    pub effect_color: [f32; 3],
}

/// 1.60.1 `WeatherXParticulate` DB2 record (layout `568F5BC4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WeatherXParticulateDb2Record {
    pub id: u32,
    pub file_data_id: u32,
    pub parent_weather_id: u32,
}

fn validate_table(table: &Wdc5Table, name: &str, layout_hash: u32, fields: usize) -> Result<()> {
    let header = table.header();
    if header.layout_hash != layout_hash {
        return Err(Error::InvalidHeader(format!(
            "{name} layout hash {:08X} does not match expected {layout_hash:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != fields || table.columns().len() != fields {
        return Err(Error::InvalidHeader(format!(
            "{name} field count {} does not match expected {fields}",
            header.field_count
        )));
    }
    Ok(())
}

fn decode_weather_row(table: &Wdc5Table, row: usize, id: u32) -> Result<WeatherDb2Record> {
    Ok(WeatherDb2Record {
        id,
        weather_type: table.read_u8(row, 0, 0)?,
        field_9_0_1_33978_001: table.read_u8(row, 1, 0)?,
        transition_skybox: table.read_f32(row, 2, 0)?,
        ambience_id: table.read_u32(row, 3, 0)?,
        sound_ambience_id: table.read_u16(row, 4, 0)?,
        effect_type: table.read_u8(row, 5, 0)?,
        effect_texture_file_data_id: table.read_u32(row, 6, 0)?,
        wind_settings_id: table.read_u8(row, 7, 0)?,
        scale: table.read_f32(row, 8, 0)?,
        volatility: table.read_f32(row, 9, 0)?,
        twinkle_intensity: table.read_f32(row, 10, 0)?,
        fall_modifier: table.read_f32(row, 11, 0)?,
        rotational_speed: table.read_f32(row, 12, 0)?,
        particulate_file_data_id: table.read_u32(row, 13, 0)?,
        volume_edge_fade_start: table.read_f32(row, 14, 0)?,
        override_color: table.read_u32(row, 15, 0)?,
        override_color_intensity: table.read_f32(row, 16, 0)?,
        override_count: table.read_f32(row, 17, 0)?,
        override_opacity: table.read_f32(row, 18, 0)?,
        volume_flags: table.read_u32(row, 19, 0)?,
        lightning_id: table.read_u32(row, 20, 0)?,
        intensity: [table.read_f32(row, 21, 0)?, table.read_f32(row, 21, 1)?],
        effect_color: [
            table.read_f32(row, 22, 0)?,
            table.read_f32(row, 22, 1)?,
            table.read_f32(row, 22, 2)?,
        ],
    })
}

/// Parse all `Weather` records from a WDC5 table, including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `1628B83C` or a record field is out of bounds.
pub fn parse_weather_records(table: &Wdc5Table) -> Result<Vec<WeatherDb2Record>> {
    validate_table(table, "Weather", WEATHER_LAYOUT_HASH, WEATHER_FIELD_COUNT)?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_weather_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_weather_row(table, source_row, new_id)?);
    }
    Ok(records)
}

/// Parse all `WeatherXParticulate` records from a WDC5 table, including copy
/// rows and the non-inline `ParentWeatherID` relation.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `568F5BC4` or a record field is out of bounds.
pub fn parse_weather_x_particulate_records(
    table: &Wdc5Table,
) -> Result<Vec<WeatherXParticulateDb2Record>> {
    validate_table(
        table,
        "WeatherXParticulate",
        WEATHER_X_PARTICULATE_LAYOUT_HASH,
        WEATHER_X_PARTICULATE_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(WeatherXParticulateDb2Record {
            id,
            file_data_id: table.read_u32(row, 0, 0)?,
            parent_weather_id: table.relation_parent(row).unwrap_or(0),
        });
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(WeatherXParticulateDb2Record {
            id: new_id,
            file_data_id: table.read_u32(source_row, 0, 0)?,
            parent_weather_id: table.relation_parent(source_row).unwrap_or(0),
        });
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_constants_match_pinned_1_60_1_layouts() {
        assert_eq!(WEATHER_LAYOUT_HASH, 0x1628_b83c);
        assert_eq!(WEATHER_FIELD_COUNT, 23);
        assert_eq!(WEATHER_X_PARTICULATE_LAYOUT_HASH, 0x568f_5bc4);
        assert_eq!(WEATHER_X_PARTICULATE_FIELD_COUNT, 1);
    }
}
