//! 1.60.1 DayNight DB2 layouts and WDC5 typed table readers.
//!
//! Layout hashes and field indices match the pinned 1.60.1/71619 REA
//! evidence: `LightData` `360DA016` (63 fields), `LightParams` `A7F31923`
//! (39 data getter fields plus non-inline ID), `WorldShadow` `FAF1FC05`,
//! `SSAOSettings` `367173B6`, and `LightWorldShadow` `59642561`.

use crate::{Error, Result, Wdc5Table};

pub const LIGHT_DATA_LAYOUT_HASH: u32 = 0x360d_a016;
pub const LIGHT_PARAMS_LAYOUT_HASH: u32 = 0xa7f3_1923;
pub const WORLD_SHADOW_LAYOUT_HASH: u32 = 0xfaf1_fc05;
pub const SSAO_SETTINGS_LAYOUT_HASH: u32 = 0x3671_73b6;
/// Shipped 1.60.1/71619 `LightWorldShadow` layout hash (`WoWDBDefs` build 71619).
pub const LIGHT_WORLD_SHADOW_LAYOUT_HASH: u32 = 0xa909_cb00;
/// Pre-1.60 layout hash previously recorded from REA; the synthetic fixtures
/// still use it and it shares the same stored columns.
pub const LIGHT_WORLD_SHADOW_LEGACY_LAYOUT_HASH: u32 = 0x5964_2561;

pub const LIGHT_DATA_FIELD_COUNT: usize = 63;
pub const LIGHT_PARAMS_FIELD_COUNT: usize = 39;
pub const WORLD_SHADOW_FIELD_COUNT: usize = 4;
pub const SSAO_SETTINGS_FIELD_COUNT: usize = 8;
pub const LIGHT_WORLD_SHADOW_FIELD_COUNT: usize = 2;
pub const LIGHT_WORLD_SHADOW_LEGACY_FIELD_COUNT: usize = 3;
/// Shipped 1.60.1/71619 `LightParamsLightShaft` layout hash (`FBB113FA`).
pub const LIGHT_PARAMS_LIGHT_SHAFT_LAYOUT_HASH: u32 = 0xfbb1_13fa;
pub const LIGHT_PARAMS_LIGHT_SHAFT_FIELD_COUNT: usize = 2;
/// Shipped 1.60.1/71619 `LightShaft` layout hash (`C22F4FD9`).
pub const LIGHT_SHAFT_LAYOUT_HASH: u32 = 0xc22f_4fd9;
pub const LIGHT_SHAFT_FIELD_COUNT: usize = 3;

/// 1.60.1 `LightData` DB2 record (`Layout 360DA016`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayNightLightDataRecord {
    pub id: u32,
    pub light_param_id: u16,
    pub time: u16,
    pub direct_color: u32,
    pub ambient_color: u32,
    pub sky_top_color: u32,
    pub sky_middle_color: u32,
    pub sky_band1_color: u32,
    pub sky_band2_color: u32,
    pub sky_smog_color: u32,
    pub sky_fog_color: u32,
    pub sun_color: u32,
    pub cloud_sun_color: u32,
    pub cloud_emissive_color: u32,
    pub cloud_layer1_ambient_color: u32,
    pub cloud_layer2_ambient_color: u32,
    pub ocean_close_color: u32,
    pub ocean_far_color: u32,
    pub river_close_color: u32,
    pub river_far_color: u32,
    pub shadow_opacity: u32,
    pub fog_end: f32,
    pub fog_scaler: f32,
    pub fog_density: f32,
    pub fog_height: f32,
    pub fog_height_scaler: f32,
    pub fog_height_density: f32,
    pub fog_z_scalar: f32,
    pub main_fog_start_dist: f32,
    pub main_fog_end_dist: f32,
    pub sun_fog_angle: f32,
    pub cloud_density: f32,
    pub color_grading_file_data_id: u32,
    pub darker_color_grading_file_data_id: u32,
    pub horizon_ambient_color: u32,
    pub ground_ambient_color: u32,
    pub end_fog_color: u32,
    pub end_fog_color_distance: f32,
    pub fog_start_offset: f32,
    pub sun_fog_color: u32,
    pub sun_fog_strength: f32,
    pub fog_height_color: u32,
    pub end_fog_height_color: u32,
    pub field_10_0_0_44649_042: u32,
    pub field_12_0_0_63854_043: f32,
    pub field_1_60_1_69876_045: u32,
    pub field_1_60_1_69876_046: u32,
    pub field_1_60_1_69876_047: u32,
    pub field_1_60_1_69876_048: f32,
    pub field_1_60_1_69876_049: f32,
    pub field_1_60_1_69876_050: f32,
    pub field_1_60_1_69876_051: f32,
    pub field_1_60_1_69876_052: f32,
    pub field_1_60_1_69876_053: f32,
    pub field_1_60_1_69876_054: u32,
    pub field_1_60_1_69876_055: u32,
    pub field_1_60_1_69876_056: u32,
    pub field_1_60_1_69876_057: u32,
    pub field_1_60_1_69876_058: f32,
    pub field_1_60_1_69876_059: f32,
    pub fog_height_coefficients: [f32; 4],
    pub main_fog_coefficients: [f32; 4],
    pub height_density_fog_coeff: [f32; 4],
}

/// 1.60.1 `LightParams` DB2 record (`Layout A7F31923`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayNightLightParamsRecord {
    pub id: u32,
    pub override_celestial_sphere: [f32; 3],
    pub override_sun_position: [f32; 3],
    pub highlight_sky: u8,
    pub light_skybox_id: u16,
    pub cloud_type_id: u8,
    pub glow: f32,
    pub water_shallow_alpha: f32,
    pub water_deep_alpha: f32,
    pub ocean_shallow_alpha: f32,
    pub ocean_deep_alpha: f32,
    pub flags: u32,
    pub ssao_settings_id: u32,
    pub sun_polar: f32,
    pub sun_azimuth: f32,
    pub sun_attenuation_start: f32,
    pub sun_attenuation_end: f32,
    pub field_12_0_0_63534_016: f32,
    pub field_12_0_0_63534_017: f32,
    pub field_12_0_0_63534_018: f32,
    pub field_12_0_0_63534_019: f32,
    pub field_12_0_0_63534_020: f32,
    pub field_12_0_0_63534_021: f32,
    pub field_12_0_0_63534_022: f32,
    pub field_12_0_0_63534_023: f32,
    pub field_12_0_0_63534_024: f32,
    pub field_12_0_0_63534_025: f32,
    pub field_12_0_0_63534_026: f32,
    pub field_12_0_0_63534_027: u32,
    pub field_12_0_0_63534_028: f32,
    pub field_12_0_0_63534_029: f32,
    pub field_12_0_1_65617_030: f32,
    pub field_12_0_1_65617_031: f32,
    pub field_1_60_1_69876_032: f32,
    pub field_1_60_1_69876_033: f32,
    pub field_1_60_1_69876_034: f32,
    pub field_1_60_1_69876_035: u32,
    pub field_1_60_1_69876_036: f32,
    pub field_1_60_1_69876_037: f32,
    pub field_1_60_1_69876_038: f32,
}

/// 1.60.1 `WorldShadow` DB2 record (`Layout FAF1FC05`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayNightWorldShadowRecord {
    pub id: u32,
    pub field_10_0_2_46144_000: [f32; 2],
    pub texture_id: u32,
    pub field_10_0_2_46144_002: u32,
    pub field_10_0_2_46144_003: f32,
}

/// 1.60.1 `SSAOSettings` DB2 record (`Layout 367173B6`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayNightSsaoSettingsRecord {
    pub id: u32,
    pub field_8_2_0_30080_001: f32,
    pub field_8_2_0_30080_002: f32,
    pub field_8_2_0_30080_003: f32,
    pub radius: f32,
    pub shadow_mult: f32,
    pub shadow_power: f32,
    pub shadow_clamp: f32,
    pub field_12_0_0_63534_007: f32,
}

/// 1.60.1 `LightWorldShadow` DB2 record (`Layout 59642561`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayNightLightWorldShadowRecord {
    pub id: u32,
    pub world_shadow_id: u32,
    pub light_data_id: u32,
    pub light_param_id: u32,
}

/// 1.60.1 `LightShaft` DB2 record (`Layout C22F4FD9`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DayNightLightShaftRecord {
    pub id: u32,
    /// Packed color field (`0` on the two shipped physical rows).
    pub color: u32,
    /// Raw 1.60.1 field `Field_11_0_0_54210_001` (32.0 and 36.0 shipped).
    pub field_11_0_0_54210_001: f32,
    /// Raw 1.60.1 field `Field_11_0_0_54210_002` (0.75 shipped).
    pub field_11_0_0_54210_002: f32,
}

/// 1.60.1 `LightParamsLightShaft` DB2 record (`Layout FBB113FA`).
///
/// Stored columns are `LightShaftID` and `LightDataID`; `LightParamID` is a
/// non-inline relation column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayNightLightParamsLightShaftRecord {
    pub id: u32,
    pub light_shaft_id: u32,
    pub light_data_id: u32,
    pub light_param_id: u32,
}

fn validate_table(
    table: &Wdc5Table,
    name: &str,
    layout_hash: u32,
    field_count: usize,
) -> Result<()> {
    let header = table.header();
    if header.layout_hash != layout_hash {
        return Err(Error::InvalidHeader(format!(
            "{name} layout hash 0x{:08X} does not match 1.60.1 layout 0x{layout_hash:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != field_count {
        return Err(Error::InvalidHeader(format!(
            "{name} has {} DB2 fields, expected {field_count}",
            header.field_count
        )));
    }
    Ok(())
}

/// Parse all `LightData` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `360DA016` or a record field is out of bounds.
pub fn parse_light_data_records(table: &Wdc5Table) -> Result<Vec<DayNightLightDataRecord>> {
    validate_table(
        table,
        "LightData",
        LIGHT_DATA_LAYOUT_HASH,
        LIGHT_DATA_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_light_data_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_light_data_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_light_data_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<DayNightLightDataRecord> {
    let u32_field = |field: usize| table.read_u32(row, field, 0);
    let f32_field = |field: usize| table.read_f32(row, field, 0);
    let mut record = DayNightLightDataRecord {
        id,
        light_param_id: table.read_u16(row, 1, 0)?,
        time: table.read_u16(row, 2, 0)?,
        direct_color: u32_field(3)?,
        ambient_color: u32_field(4)?,
        sky_top_color: u32_field(5)?,
        sky_middle_color: u32_field(6)?,
        sky_band1_color: u32_field(7)?,
        sky_band2_color: u32_field(8)?,
        sky_smog_color: u32_field(9)?,
        sky_fog_color: u32_field(10)?,
        sun_color: u32_field(11)?,
        cloud_sun_color: u32_field(12)?,
        cloud_emissive_color: u32_field(13)?,
        cloud_layer1_ambient_color: u32_field(14)?,
        cloud_layer2_ambient_color: u32_field(15)?,
        ocean_close_color: u32_field(16)?,
        ocean_far_color: u32_field(17)?,
        river_close_color: u32_field(18)?,
        river_far_color: u32_field(19)?,
        shadow_opacity: u32_field(20)?,
        fog_end: f32_field(21)?,
        fog_scaler: f32_field(22)?,
        fog_density: f32_field(23)?,
        fog_height: f32_field(24)?,
        fog_height_scaler: f32_field(25)?,
        fog_height_density: f32_field(26)?,
        fog_z_scalar: f32_field(27)?,
        main_fog_start_dist: f32_field(28)?,
        main_fog_end_dist: f32_field(29)?,
        sun_fog_angle: f32_field(30)?,
        cloud_density: f32_field(31)?,
        color_grading_file_data_id: u32_field(32)?,
        darker_color_grading_file_data_id: u32_field(33)?,
        horizon_ambient_color: u32_field(34)?,
        ground_ambient_color: u32_field(35)?,
        end_fog_color: u32_field(36)?,
        end_fog_color_distance: f32_field(37)?,
        fog_start_offset: f32_field(38)?,
        sun_fog_color: u32_field(39)?,
        sun_fog_strength: f32_field(40)?,
        fog_height_color: u32_field(41)?,
        end_fog_height_color: u32_field(42)?,
        field_10_0_0_44649_042: u32_field(43)?,
        field_12_0_0_63854_043: f32_field(44)?,
        field_1_60_1_69876_045: u32_field(45)?,
        field_1_60_1_69876_046: u32_field(46)?,
        field_1_60_1_69876_047: u32_field(47)?,
        field_1_60_1_69876_048: f32_field(48)?,
        field_1_60_1_69876_049: f32_field(49)?,
        field_1_60_1_69876_050: f32_field(50)?,
        field_1_60_1_69876_051: f32_field(51)?,
        field_1_60_1_69876_052: f32_field(52)?,
        field_1_60_1_69876_053: f32_field(53)?,
        field_1_60_1_69876_054: u32_field(54)?,
        field_1_60_1_69876_055: u32_field(55)?,
        field_1_60_1_69876_056: u32_field(56)?,
        field_1_60_1_69876_057: u32_field(57)?,
        field_1_60_1_69876_058: f32_field(58)?,
        field_1_60_1_69876_059: f32_field(59)?,
        ..DayNightLightDataRecord::default()
    };
    let coefficient = |field: usize| -> Result<[f32; 4]> {
        Ok([
            table.read_f32(row, field, 0)?,
            table.read_f32(row, field, 1)?,
            table.read_f32(row, field, 2)?,
            table.read_f32(row, field, 3)?,
        ])
    };
    record.fog_height_coefficients = coefficient(60)?;
    record.main_fog_coefficients = coefficient(61)?;
    record.height_density_fog_coeff = coefficient(62)?;
    Ok(record)
}

/// Parse all `LightParams` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `A7F31923` or a record field is out of bounds.
pub fn parse_light_params_records(table: &Wdc5Table) -> Result<Vec<DayNightLightParamsRecord>> {
    validate_table(
        table,
        "LightParams",
        LIGHT_PARAMS_LAYOUT_HASH,
        LIGHT_PARAMS_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_light_params_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_light_params_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_light_params_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<DayNightLightParamsRecord> {
    let u32_field = |field: usize| table.read_u32(row, field, 0);
    let f32_field = |field: usize| table.read_f32(row, field, 0);
    Ok(DayNightLightParamsRecord {
        id,
        override_celestial_sphere: [
            f32_field(0)?,
            table.read_f32(row, 0, 1)?,
            table.read_f32(row, 0, 2)?,
        ],
        override_sun_position: [
            f32_field(1)?,
            table.read_f32(row, 1, 1)?,
            table.read_f32(row, 1, 2)?,
        ],
        highlight_sky: table.read_u8(row, 2, 0)?,
        light_skybox_id: table.read_u16(row, 3, 0)?,
        cloud_type_id: table.read_u8(row, 4, 0)?,
        glow: f32_field(5)?,
        water_shallow_alpha: f32_field(6)?,
        water_deep_alpha: f32_field(7)?,
        ocean_shallow_alpha: f32_field(8)?,
        ocean_deep_alpha: f32_field(9)?,
        flags: u32_field(10)?,
        ssao_settings_id: u32_field(11)?,
        sun_polar: f32_field(12)?,
        sun_azimuth: f32_field(13)?,
        sun_attenuation_start: f32_field(14)?,
        sun_attenuation_end: f32_field(15)?,
        field_12_0_0_63534_016: f32_field(16)?,
        field_12_0_0_63534_017: f32_field(17)?,
        field_12_0_0_63534_018: f32_field(18)?,
        field_12_0_0_63534_019: f32_field(19)?,
        field_12_0_0_63534_020: f32_field(20)?,
        field_12_0_0_63534_021: f32_field(21)?,
        field_12_0_0_63534_022: f32_field(22)?,
        field_12_0_0_63534_023: f32_field(23)?,
        field_12_0_0_63534_024: f32_field(24)?,
        field_12_0_0_63534_025: f32_field(25)?,
        field_12_0_0_63534_026: f32_field(26)?,
        field_12_0_0_63534_027: u32_field(27)?,
        field_12_0_0_63534_028: f32_field(28)?,
        field_12_0_0_63534_029: f32_field(29)?,
        field_12_0_1_65617_030: f32_field(30)?,
        field_12_0_1_65617_031: f32_field(31)?,
        field_1_60_1_69876_032: f32_field(32)?,
        field_1_60_1_69876_033: f32_field(33)?,
        field_1_60_1_69876_034: f32_field(34)?,
        field_1_60_1_69876_035: u32_field(35)?,
        field_1_60_1_69876_036: f32_field(36)?,
        field_1_60_1_69876_037: f32_field(37)?,
        field_1_60_1_69876_038: f32_field(38)?,
    })
}

/// Parse all `WorldShadow` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `FAF1FC05` or a record field is out of bounds.
pub fn parse_world_shadow_records(table: &Wdc5Table) -> Result<Vec<DayNightWorldShadowRecord>> {
    validate_table(
        table,
        "WorldShadow",
        WORLD_SHADOW_LAYOUT_HASH,
        WORLD_SHADOW_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_world_shadow_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_world_shadow_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_world_shadow_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<DayNightWorldShadowRecord> {
    Ok(DayNightWorldShadowRecord {
        id,
        field_10_0_2_46144_000: [table.read_f32(row, 0, 0)?, table.read_f32(row, 0, 1)?],
        texture_id: table.read_u32(row, 1, 0)?,
        field_10_0_2_46144_002: table.read_u32(row, 2, 0)?,
        field_10_0_2_46144_003: table.read_f32(row, 3, 0)?,
    })
}

/// Parse all `SSAOSettings` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `367173B6` or a record field is out of bounds.
pub fn parse_ssao_settings_records(table: &Wdc5Table) -> Result<Vec<DayNightSsaoSettingsRecord>> {
    let header = table.header();
    if header.layout_hash != SSAO_SETTINGS_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "SSAOSettings layout hash 0x{:08X} does not match 1.60.1 layout 0x{SSAO_SETTINGS_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    let field_count = header.field_count as usize;
    let (data_offset, accepted) = match field_count {
        SSAO_SETTINGS_FIELD_COUNT => (0usize, true),
        // Older synthetic fixtures carried an extra leading column.
        9 => (1usize, true),
        _ => (0usize, false),
    };
    if !accepted {
        return Err(Error::InvalidHeader(format!(
            "SSAOSettings has {field_count} DB2 fields, expected {SSAO_SETTINGS_FIELD_COUNT}"
        )));
    }
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_ssao_settings_row(table, row, id, data_offset)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_ssao_settings_row(
            table,
            source_row,
            new_id,
            data_offset,
        )?);
    }
    Ok(records)
}

fn decode_ssao_settings_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
    data_offset: usize,
) -> Result<DayNightSsaoSettingsRecord> {
    let field = |index: usize| table.read_f32(row, data_offset + index, 0);
    Ok(DayNightSsaoSettingsRecord {
        id,
        field_8_2_0_30080_001: field(0)?,
        field_8_2_0_30080_002: field(1)?,
        field_8_2_0_30080_003: field(2)?,
        radius: field(3)?,
        shadow_mult: field(4)?,
        shadow_power: field(5)?,
        shadow_clamp: field(6)?,
        field_12_0_0_63534_007: field(7)?,
    })
}

/// Parse all `LightWorldShadow` records from a WDC5 table.
///
/// Shipped 1.60.1 uses layout `A909CB00` with two stored columns
/// (`WorldShadowID`, `LightDataID`) and a non-inline relationship column
/// (`LightParamID`). The earlier synthetic layout `59642561` stored
/// `LightParamID` as a third field and remains accepted.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from the
/// accepted layouts or a record field is out of bounds.
pub fn parse_light_world_shadow_records(
    table: &Wdc5Table,
) -> Result<Vec<DayNightLightWorldShadowRecord>> {
    let header = table.header();
    let layout_hash = header.layout_hash;
    let field_count = header.field_count as usize;
    let (relation_inline, accepted) = match (layout_hash, field_count) {
        (LIGHT_WORLD_SHADOW_LAYOUT_HASH, LIGHT_WORLD_SHADOW_FIELD_COUNT) => (false, true),
        (LIGHT_WORLD_SHADOW_LEGACY_LAYOUT_HASH, LIGHT_WORLD_SHADOW_FIELD_COUNT) => (false, true),
        (LIGHT_WORLD_SHADOW_LEGACY_LAYOUT_HASH, LIGHT_WORLD_SHADOW_LEGACY_FIELD_COUNT) => {
            (true, true)
        }
        _ => (false, false),
    };
    if !accepted {
        return Err(Error::InvalidHeader(format!(
            "LightWorldShadow layout hash 0x{layout_hash:08X} / {field_count} fields does not match 1.60.1 layout 0x{LIGHT_WORLD_SHADOW_LAYOUT_HASH:08X} (or legacy 0x{LIGHT_WORLD_SHADOW_LEGACY_LAYOUT_HASH:08X})"
        )));
    }
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_light_world_shadow_row(
            table,
            row,
            id,
            relation_inline,
        )?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_light_world_shadow_row(
            table,
            source_row,
            new_id,
            relation_inline,
        )?);
    }
    Ok(records)
}

fn decode_light_world_shadow_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
    relation_inline: bool,
) -> Result<DayNightLightWorldShadowRecord> {
    let light_param_id = if relation_inline {
        table.read_u32(row, 2, 0)?
    } else {
        table.relation_parent(row).unwrap_or(0)
    };
    Ok(DayNightLightWorldShadowRecord {
        id,
        world_shadow_id: table.read_u32(row, 0, 0)?,
        light_data_id: table.read_u32(row, 1, 0)?,
        light_param_id,
    })
}

/// Parse all `LightShaft` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `C22F4FD9` or a record field is out of bounds.
pub fn parse_light_shaft_records(table: &Wdc5Table) -> Result<Vec<DayNightLightShaftRecord>> {
    let header = table.header();
    if header.layout_hash != LIGHT_SHAFT_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "LightShaft layout hash 0x{:08X} does not match 1.60.1 layout 0x{LIGHT_SHAFT_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != LIGHT_SHAFT_FIELD_COUNT {
        return Err(Error::InvalidHeader(format!(
            "LightShaft has {} DB2 fields, expected {LIGHT_SHAFT_FIELD_COUNT}",
            header.field_count
        )));
    }
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_light_shaft_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_light_shaft_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_light_shaft_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<DayNightLightShaftRecord> {
    Ok(DayNightLightShaftRecord {
        id,
        color: table.read_u32(row, 0, 0)?,
        field_11_0_0_54210_001: table.read_f32(row, 1, 0)?,
        field_11_0_0_54210_002: table.read_f32(row, 2, 0)?,
    })
}

/// Parse all `LightParamsLightShaft` records from a WDC5 table.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `FBB113FA` or a record field is out of bounds.
pub fn parse_light_params_light_shaft_records(
    table: &Wdc5Table,
) -> Result<Vec<DayNightLightParamsLightShaftRecord>> {
    let header = table.header();
    if header.layout_hash != LIGHT_PARAMS_LIGHT_SHAFT_LAYOUT_HASH {
        return Err(Error::InvalidHeader(format!(
            "LightParamsLightShaft layout hash 0x{:08X} does not match 1.60.1 layout 0x{LIGHT_PARAMS_LIGHT_SHAFT_LAYOUT_HASH:08X}",
            header.layout_hash
        )));
    }
    if header.field_count as usize != LIGHT_PARAMS_LIGHT_SHAFT_FIELD_COUNT {
        return Err(Error::InvalidHeader(format!(
            "LightParamsLightShaft has {} DB2 fields, expected {LIGHT_PARAMS_LIGHT_SHAFT_FIELD_COUNT}",
            header.field_count
        )));
    }
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(DayNightLightParamsLightShaftRecord {
            id,
            light_shaft_id: table.read_u32(row, 0, 0)?,
            light_data_id: table.read_u32(row, 1, 0)?,
            light_param_id: table.relation_parent(row).unwrap_or(0),
        });
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(DayNightLightParamsLightShaftRecord {
            id: new_id,
            light_shaft_id: table.read_u32(source_row, 0, 0)?,
            light_data_id: table.read_u32(source_row, 1, 0)?,
            light_param_id: table.relation_parent(source_row).unwrap_or(0),
        });
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use crate::{Wdc5ColumnCompression, Wdc5ColumnMeta, Wdc5FieldEntry, Wdc5Header, Wdc5SectionHeader};

    fn plain_table(layout_hash: u32, field_count: usize, index_field: i16) -> Wdc5Table {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"WDC5");
        bytes.extend_from_slice(&5u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 128]);
        for value in [
            0u32,
            field_count as u32,
            (field_count * 4) as u32,
            0,
            1,
            layout_hash,
            1,
            1,
            1,
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&index_field.to_le_bytes());
        for value in [field_count as u32, 0, 0, (field_count * 24) as u32, 0, 0, 1] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let section_offset = bytes.len() + 40 + field_count * 4 + field_count * 24;
        bytes.extend_from_slice(&0u64.to_le_bytes());
        for value in [section_offset as u32, 0, 0, 0, 0, 0, 0, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for field in 0..field_count {
            bytes.extend_from_slice(&0i16.to_le_bytes());
            bytes.extend_from_slice(&((field * 4) as u16).to_le_bytes());
        }
        for field in 0..field_count {
            bytes.extend_from_slice(&((field * 32) as u16).to_le_bytes());
            bytes.extend_from_slice(&32u16.to_le_bytes());
            bytes.extend_from_slice(&0u32.to_le_bytes());
            bytes.extend_from_slice(&0u32.to_le_bytes());
            for _ in 0..3 {
                bytes.extend_from_slice(&0u32.to_le_bytes());
            }
        }
        // Construct directly to keep the test focused on column readers.
        let columns = (0..field_count)
            .map(|field| Wdc5ColumnMeta {
                bit_offset: (field * 32) as u16,
                bit_size: 32,
                additional_data_size: 0,
                compression: Wdc5ColumnCompression::None,
                immediate: None,
                common_default: 0,
                pallet: None,
            })
            .collect();
        let fields = (0..field_count)
            .map(|field| Wdc5FieldEntry {
                unused_bits: 0,
                offset: (field * 4) as u16,
            })
            .collect();
        let header = Wdc5Header {
            magic: *b"WDC5",
            version: 5,
            schema: [0u8; 128],
            record_count: 0,
            field_count: field_count as u32,
            record_size: (field_count * 4) as u32,
            string_table_size: 0,
            table_hash: 1,
            layout_hash,
            min_id: 1,
            max_id: 1,
            locale: 1,
            flags: 0,
            index_field,
            total_field_count: field_count as u32,
            packed_data_offset: 0,
            parent_lookup_count: 0,
            column_meta_size: (field_count * 24) as u32,
            common_data_size: 0,
            pallet_data_size: 0,
            section_count: 1,
        };
        let _ = bytes;
        Wdc5Table {
            header,
            sections: vec![Wdc5SectionHeader::default()],
            fields,
            columns,
            pallet_values: vec![Vec::new(); field_count],
            pallet_array_values: vec![Vec::new(); field_count],
            common_values: vec![HashMap::new(); field_count],
            records: Vec::new(),
            inline_ids: Vec::new(),
            non_inline_ids: Vec::new(),
            string_table: Vec::new(),
            copy_table: Vec::new(),
            sparse_record_offsets: Vec::new(),
            field_schema: None,
            encrypted_section_ids: Vec::new(),
            encrypted_sections: Vec::new(),
            skipped_section_payloads: Vec::new(),
            skipped_record_count: 0,
            record_blob_offsets: Vec::new(),
            relationships: Vec::new(),
            relation_parents: Vec::new(),
        }
    }

    #[test]
    fn parses_light_data_fields_and_coefficient_arrays() {
        let mut table = plain_table(LIGHT_DATA_LAYOUT_HASH, LIGHT_DATA_FIELD_COUNT, 0);
        let mut values = vec![0u32; LIGHT_DATA_FIELD_COUNT];
        values[0] = 10;
        values[1] = 42;
        values[2] = 360;
        values[3] = 0x00ff_8040;
        values[23] = 0.001f32.to_bits();
        values[39] = 0x00ff_e0c0;
        values[40] = 0.5f32.to_bits();
        let record_size = 288usize;
        table.header.record_size = record_size as u32;
        for (field, byte_offset) in [(60usize, 240usize), (61, 256), (62, 272)] {
            table.columns[field].bit_offset = (byte_offset * 8) as u16;
            table.columns[field].bit_size = 128;
        }
        let mut record = vec![0u8; record_size];
        for (index, value) in values[..60].iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (base, coeffs) in [
            (240usize, [1.0f32, 2.0, 3.0, 4.0]),
            (256, [5.0, 6.0, 7.0, 8.0]),
            (272, [9.0, 10.0, 11.0, 12.0]),
        ] {
            for (index, value) in coeffs.iter().enumerate() {
                record[base + index * 4..base + index * 4 + 4]
                    .copy_from_slice(&value.to_bits().to_le_bytes());
            }
        }
        table.records.push(record);
        table.inline_ids.push(Some(10));
        let parsed = parse_light_data_records(&table).expect("parse LightData");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, 10);
        assert_eq!(parsed[0].light_param_id, 42);
        assert_eq!(parsed[0].time, 360);
        assert_eq!(parsed[0].direct_color, 0x00ff_8040);
        assert!((parsed[0].fog_density - 0.001).abs() < f32::EPSILON);
        assert_eq!(parsed[0].sun_fog_color, 0x00ff_e0c0);
        assert!((parsed[0].sun_fog_strength - 0.5).abs() < f32::EPSILON);
        assert_eq!(parsed[0].fog_height_coefficients, [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(parsed[0].main_fog_coefficients, [5.0, 6.0, 7.0, 8.0]);
        assert_eq!(parsed[0].height_density_fog_coeff, [9.0, 10.0, 11.0, 12.0]);
    }

    #[test]
    fn parses_light_params_world_shadow_ssao_and_override() {
        let mut params = plain_table(LIGHT_PARAMS_LAYOUT_HASH, LIGHT_PARAMS_FIELD_COUNT, -1);
        let record_size = 24 + (LIGHT_PARAMS_FIELD_COUNT - 2) * 4;
        params.header.record_size = record_size as u32;
        for (field, column) in params
            .columns
            .iter_mut()
            .enumerate()
            .take(LIGHT_PARAMS_FIELD_COUNT)
        {
            let byte_offset = match field {
                0 => 0,
                1 => 12,
                other => 24 + (other - 2) * 4,
            };
            column.bit_offset = (byte_offset * 8) as u16;
            column.bit_size = if field < 2 { 96 } else { 32 };
        }
        let mut record = vec![0u8; record_size];
        for (index, value) in [0.5f32, 0.25, 0.125, 0.75, 0.5, 0.125].iter().enumerate() {
            record[index * 4..index * 4 + 4].copy_from_slice(&value.to_bits().to_le_bytes());
        }
        record[24..25].copy_from_slice(&[1u8]);
        record[28..30].copy_from_slice(&2u16.to_le_bytes());
        record[32..33].copy_from_slice(&[3u8]);
        record[36..40].copy_from_slice(&0.75f32.to_bits().to_le_bytes());
        record[56..60].copy_from_slice(&0x16u32.to_le_bytes());
        record[60..64].copy_from_slice(&7u32.to_le_bytes());
        params.non_inline_ids.push(42);
        params.records.push(record.clone());
        params.inline_ids.push(None);
        let parsed_params = parse_light_params_records(&params).expect("parse LightParams");
        assert_eq!(parsed_params.len(), 1);
        assert_eq!(parsed_params[0].id, 42);
        assert_eq!(
            parsed_params[0].override_celestial_sphere,
            [0.5, 0.25, 0.125]
        );
        assert_eq!(parsed_params[0].highlight_sky, 1);
        assert!((parsed_params[0].glow - 0.75).abs() < f32::EPSILON);
        assert_eq!(parsed_params[0].flags, 0x16);
        assert_eq!(parsed_params[0].ssao_settings_id, 7);

        let mut shadow = plain_table(WORLD_SHADOW_LAYOUT_HASH, WORLD_SHADOW_FIELD_COUNT, -1);
        let shadow_size = 5 * 4;
        shadow.header.record_size = shadow_size as u32;
        shadow.columns[0].bit_offset = 0;
        shadow.columns[0].bit_size = 64;
        shadow.columns[1].bit_offset = 64;
        shadow.columns[2].bit_offset = 96;
        shadow.columns[3].bit_offset = 128;
        let mut record = vec![0u8; shadow_size];
        record[0..4].copy_from_slice(&0.5f32.to_bits().to_le_bytes());
        record[4..8].copy_from_slice(&0.25f32.to_bits().to_le_bytes());
        record[8..12].copy_from_slice(&501u32.to_le_bytes());
        record[12..16].copy_from_slice(&9u32.to_le_bytes());
        record[16..20].copy_from_slice(&0.75f32.to_bits().to_le_bytes());
        shadow.non_inline_ids.push(5);
        shadow.records.push(record);
        shadow.inline_ids.push(None);
        let parsed_shadow = parse_world_shadow_records(&shadow).expect("parse WorldShadow");
        assert_eq!(parsed_shadow[0].id, 5);
        assert_eq!(parsed_shadow[0].field_10_0_2_46144_000, [0.5, 0.25]);
        assert_eq!(parsed_shadow[0].texture_id, 501);
        assert_eq!(parsed_shadow[0].field_10_0_2_46144_002, 9);
        assert!((parsed_shadow[0].field_10_0_2_46144_003 - 0.75).abs() < f32::EPSILON);

        let mut ssao = plain_table(SSAO_SETTINGS_LAYOUT_HASH, SSAO_SETTINGS_FIELD_COUNT, -1);
        let ssao_size = SSAO_SETTINGS_FIELD_COUNT * 4;
        ssao.header.record_size = ssao_size as u32;
        let mut record = vec![0u8; ssao_size];
        for field in 0..SSAO_SETTINGS_FIELD_COUNT {
            record[field * 4..field * 4 + 4]
                .copy_from_slice(&((field as u32 + 1) << 16).to_le_bytes());
        }
        ssao.records.push(record);
        ssao.inline_ids.push(None);
        ssao.non_inline_ids.push(3);
        ssao.relation_parents.push(None);
        let parsed_ssao = parse_ssao_settings_records(&ssao).expect("parse SSAO");
        assert_eq!(parsed_ssao[0].id, 3);
        assert_eq!(
            parsed_ssao[0].field_8_2_0_30080_001,
            f32::from_bits(1 << 16)
        );
        assert_eq!(parsed_ssao[0].shadow_clamp, f32::from_bits(7 << 16));

        let mut lws = plain_table(
            LIGHT_WORLD_SHADOW_LAYOUT_HASH,
            LIGHT_WORLD_SHADOW_FIELD_COUNT,
            -1,
        );
        let lws_size = LIGHT_WORLD_SHADOW_FIELD_COUNT * 4;
        lws.header.record_size = lws_size as u32;
        lws.records.push(
            [501u32, 10]
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        );
        lws.inline_ids.push(None);
        lws.non_inline_ids.push(1);
        lws.relation_parents.push(Some(42));
        let parsed_lws = parse_light_world_shadow_records(&lws).expect("parse LightWorldShadow");
        assert_eq!(parsed_lws[0].id, 1);
        assert_eq!(parsed_lws[0].world_shadow_id, 501);
        assert_eq!(parsed_lws[0].light_data_id, 10);
        assert_eq!(parsed_lws[0].light_param_id, 42);
    }
}
