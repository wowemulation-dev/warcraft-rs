//! 1.60.1 `LiquidType`, `LiquidObject`, and `LiquidMaterial` WDC5 readers.
//!
//! Layout hashes and field order match the shipped 1.60.1/71619 tables:
//! `LiquidType` layout `D1ECEEC9` (21 stored fields plus non-inline `ID`),
//! `LiquidObject` layout `CB0D39E8` (five stored fields plus non-inline `ID`),
//! and `LiquidMaterial` layout `98E5D7AA` (two stored fields plus non-inline
//! `ID`).

use crate::{Error, Result, Wdc5Table};

/// Shipped 1.60.1/71619 `LiquidType` layout hash.
pub const LIQUID_TYPE_LAYOUT_HASH: u32 = 0xd1ec_eec9;
/// Number of stored `LiquidType` fields (excluding the non-inline `ID`).
pub const LIQUID_TYPE_FIELD_COUNT: usize = 21;
/// Shipped 1.60.1/71619 `LiquidObject` layout hash.
pub const LIQUID_OBJECT_LAYOUT_HASH: u32 = 0xcb0d_39e8;
/// Number of stored `LiquidObject` fields (excluding the non-inline `ID`).
pub const LIQUID_OBJECT_FIELD_COUNT: usize = 5;
/// Shipped 1.60.1/71619 `LiquidMaterial` layout hash.
pub const LIQUID_MATERIAL_LAYOUT_HASH: u32 = 0x98e5_d7aa;
/// Number of stored `LiquidMaterial` fields (excluding the non-inline `ID`).
pub const LIQUID_MATERIAL_FIELD_COUNT: usize = 2;

/// 1.60.1 `LiquidType` DB2 record (layout `D1ECEEC9`).
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidTypeDb2Record {
    pub id: u32,
    pub name: String,
    pub textures: [String; 6],
    pub flags: u32,
    pub sound_bank: u8,
    pub sound_id: u32,
    pub spell_id: u32,
    pub max_darken_depth: f32,
    pub fog_darken_intensity: f32,
    pub amb_darken_intensity: f32,
    pub dir_darken_intensity: f32,
    pub light_id: u16,
    pub particle_scale: f32,
    pub particle_movement: u8,
    pub particle_tex_slots: u8,
    pub material_id: u8,
    pub minimap_static_col: u32,
    pub frame_counts: [u8; 6],
    pub colors: [u32; 3],
    pub floats: [f32; 38],
    pub ints: [u32; 4],
    pub coefficients: [f32; 4],
}

impl Default for LiquidTypeDb2Record {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            textures: std::array::from_fn(|_| String::new()),
            flags: 0,
            sound_bank: 0,
            sound_id: 0,
            spell_id: 0,
            max_darken_depth: 0.0,
            fog_darken_intensity: 0.0,
            amb_darken_intensity: 0.0,
            dir_darken_intensity: 0.0,
            light_id: 0,
            particle_scale: 0.0,
            particle_movement: 0,
            particle_tex_slots: 0,
            material_id: 0,
            minimap_static_col: 0,
            frame_counts: [0; 6],
            colors: [0; 3],
            floats: [0.0; 38],
            ints: [0; 4],
            coefficients: [0.0; 4],
        }
    }
}

/// 1.60.1 `LiquidObject` DB2 record (layout `CB0D39E8`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiquidObjectDb2Record {
    pub id: u32,
    pub flow_direction: f32,
    pub flow_speed: f32,
    pub liquid_type_id: u16,
    pub fishable: u8,
    pub reflection: u8,
}

/// 1.60.1 `LiquidMaterial` DB2 record (layout `98E5D7AA`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiquidMaterialDb2Record {
    pub id: u32,
    pub flags: u8,
    pub lvf: u8,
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

fn decode_liquid_type_row(table: &Wdc5Table, row: usize, id: u32) -> Result<LiquidTypeDb2Record> {
    let string_field = |field: usize, index: usize| -> Result<String> {
        Ok(table.read_string(row, field, index)?.unwrap_or_default())
    };
    let mut textures: [String; 6] = std::array::from_fn(|_| String::new());
    for (index, texture) in textures.iter_mut().enumerate() {
        *texture = string_field(1, index)?;
    }
    let mut frame_counts = [0u8; 6];
    for (index, value) in frame_counts.iter_mut().enumerate() {
        *value = table.read_u8(row, 16, index)?;
    }
    let mut colors = [0u32; 3];
    for (index, value) in colors.iter_mut().enumerate() {
        *value = table.read_u32(row, 17, index)?;
    }
    let mut floats = [0.0f32; 38];
    for (index, value) in floats.iter_mut().enumerate() {
        *value = table.read_f32(row, 18, index)?;
    }
    let mut ints = [0u32; 4];
    for (index, value) in ints.iter_mut().enumerate() {
        *value = table.read_u32(row, 19, index)?;
    }
    let mut coefficients = [0.0f32; 4];
    for (index, value) in coefficients.iter_mut().enumerate() {
        *value = table.read_f32(row, 20, index)?;
    }
    Ok(LiquidTypeDb2Record {
        id,
        name: string_field(0, 0)?,
        textures,
        flags: table.read_u32(row, 2, 0)?,
        sound_bank: table.read_u8(row, 3, 0)?,
        sound_id: table.read_u32(row, 4, 0)?,
        spell_id: table.read_u32(row, 5, 0)?,
        max_darken_depth: table.read_f32(row, 6, 0)?,
        fog_darken_intensity: table.read_f32(row, 7, 0)?,
        amb_darken_intensity: table.read_f32(row, 8, 0)?,
        dir_darken_intensity: table.read_f32(row, 9, 0)?,
        light_id: table.read_u16(row, 10, 0)?,
        particle_scale: table.read_f32(row, 11, 0)?,
        particle_movement: table.read_u8(row, 12, 0)?,
        particle_tex_slots: table.read_u8(row, 13, 0)?,
        material_id: table.read_u8(row, 14, 0)?,
        minimap_static_col: table.read_u32(row, 15, 0)?,
        frame_counts,
        colors,
        floats,
        ints,
        coefficients,
    })
}

/// Parse all `LiquidType` records from a WDC5 table, including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `D1ECEEC9` or a record field is out of bounds.
pub fn parse_liquid_type_records(table: &Wdc5Table) -> Result<Vec<LiquidTypeDb2Record>> {
    validate_table(
        table,
        "LiquidType",
        LIQUID_TYPE_LAYOUT_HASH,
        LIQUID_TYPE_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_liquid_type_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_liquid_type_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_liquid_object_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<LiquidObjectDb2Record> {
    Ok(LiquidObjectDb2Record {
        id,
        flow_direction: table.read_f32(row, 0, 0)?,
        flow_speed: table.read_f32(row, 1, 0)?,
        liquid_type_id: table.read_u16(row, 2, 0)?,
        fishable: table.read_u8(row, 3, 0)?,
        reflection: table.read_u8(row, 4, 0)?,
    })
}

/// Parse all `LiquidObject` records from a WDC5 table, including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `CB0D39E8` or a record field is out of bounds.
pub fn parse_liquid_object_records(table: &Wdc5Table) -> Result<Vec<LiquidObjectDb2Record>> {
    validate_table(
        table,
        "LiquidObject",
        LIQUID_OBJECT_LAYOUT_HASH,
        LIQUID_OBJECT_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_liquid_object_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_liquid_object_row(table, source_row, new_id)?);
    }
    Ok(records)
}

fn decode_liquid_material_row(
    table: &Wdc5Table,
    row: usize,
    id: u32,
) -> Result<LiquidMaterialDb2Record> {
    Ok(LiquidMaterialDb2Record {
        id,
        flags: table.read_u8(row, 0, 0)?,
        lvf: table.read_u8(row, 1, 0)?,
    })
}

/// Parse all `LiquidMaterial` records from a WDC5 table, including copy rows.
///
/// # Errors
///
/// Returns an error when the layout hash/field count differs from 1.60.1
/// layout `98E5D7AA` or a record field is out of bounds.
pub fn parse_liquid_material_records(table: &Wdc5Table) -> Result<Vec<LiquidMaterialDb2Record>> {
    validate_table(
        table,
        "LiquidMaterial",
        LIQUID_MATERIAL_LAYOUT_HASH,
        LIQUID_MATERIAL_FIELD_COUNT,
    )?;
    let mut records = Vec::with_capacity(table.record_count());
    for row in 0..table.record_count() {
        let id = table.record_id(row)?;
        records.push(decode_liquid_material_row(table, row, id)?);
    }
    for (new_id, source_row) in table.copy_resolved_rows()? {
        records.push(decode_liquid_material_row(table, source_row, new_id)?);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_constants_match_pinned_1_60_1_layouts() {
        assert_eq!(LIQUID_TYPE_LAYOUT_HASH, 0xd1ec_eec9);
        assert_eq!(LIQUID_TYPE_FIELD_COUNT, 21);
        assert_eq!(LIQUID_OBJECT_LAYOUT_HASH, 0xcb0d_39e8);
        assert_eq!(LIQUID_OBJECT_FIELD_COUNT, 5);
        assert_eq!(LIQUID_MATERIAL_LAYOUT_HASH, 0x98e5_d7aa);
        assert_eq!(LIQUID_MATERIAL_FIELD_COUNT, 2);
    }
}
