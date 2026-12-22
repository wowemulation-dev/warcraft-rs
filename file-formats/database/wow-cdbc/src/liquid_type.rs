//! Typed parsing for `LiquidType.dbc`.
//!
//! Vanilla and TBC use the original 4-field layout (`ID`, `Name`, `Type`,
//! `SpellID`). WotLK through MoP use the extended 45-field layout documented
//! by WoWDBDefs (textures, colors, material id, shader floats, etc.).
//!
//! Texture slots carry paths such as `XTextures\river\lake_a.%d.blp` where
//! `%d` is a 1-based frame number. [`expand_texture_template`] resolves that
//! template against a file-existence callback.

use crate::{DbcParser, Error, FieldType, Record, RecordSet, Result, Schema, SchemaField, Value};
use std::collections::HashMap;
use std::io::{Read, Seek};

/// Maximum number of animation frames resolved from a `%d` template.
///
/// Standard WoW liquid textures use at most 30 frames.
pub const MAX_LIQUID_ANIMATION_FRAMES: u32 = 30;

/// One `LiquidType.dbc` record.
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidTypeRecord {
    /// Record id referenced by MH2O `liquid_type`.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Basic liquid kind: `0` water, `1` ocean, `2` magma, `3` slime.
    ///
    /// For the legacy 4-field layout this is translated from the old
    /// `Magma=0, Slime=2, Water=3` enum. For WotLK+ it mirrors the field at
    /// index 3 (documented as `SoundBank` by WoWDBDefs and as `Type` by
    /// wowdev.wiki; the values line up with the basic liquid kinds).
    pub liquid_type: u8,
    /// Raw field at index 3 for extended records.
    pub sound_bank: u32,
    pub flags: u32,
    pub sound_id: u32,
    pub spell_id: u32,
    pub max_darken_depth: f32,
    pub fog_darken_intensity: f32,
    pub amb_darken_intensity: f32,
    pub dir_darken_intensity: f32,
    pub light_id: u32,
    pub particle_scale: f32,
    pub particle_movement: u32,
    pub particle_tex_slots: u32,
    /// LiquidMaterial.dbc reference selecting the shader/material.
    pub material_id: u32,
    /// Six texture slots from the DBC record.
    pub textures: [String; 6],
    pub colors: [u32; 2],
    pub floats: [f32; 18],
    pub ints: [u32; 4],
}

impl LiquidTypeRecord {
    fn new(id: u32, name: String, liquid_type: u8) -> Self {
        Self {
            id,
            name,
            liquid_type,
            sound_bank: 0,
            flags: 0,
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
            textures: std::array::from_fn(|_| String::new()),
            colors: [0; 2],
            floats: [0.0; 18],
            ints: [0; 4],
        }
    }

    /// First non-empty texture slot path, if any.
    #[must_use]
    pub fn primary_texture(&self) -> Option<&str> {
        self.textures
            .iter()
            .map(String::as_str)
            .find(|path| !path.is_empty())
    }

    /// Resolve the primary texture slot into existing animation frame paths.
    #[must_use]
    pub fn expand_primary_frames<F>(&self, max_frames: u32, file_exists: F) -> Vec<String>
    where
        F: FnMut(&str) -> bool,
    {
        match self.primary_texture() {
            Some(template) => expand_texture_template(template, max_frames, file_exists),
            None => Vec::new(),
        }
    }
}

/// Expand a liquid texture path into existing frame paths.
///
/// Paths containing `%d` are expanded for frame numbers `1..=max_frames` and
/// stop at the first missing frame. Static paths are returned only when they
/// exist. Missing paths produce an empty vector.
pub fn expand_texture_template<F>(
    template: &str,
    max_frames: u32,
    mut file_exists: F,
) -> Vec<String>
where
    F: FnMut(&str) -> bool,
{
    if template.is_empty() {
        return Vec::new();
    }
    if template.contains("%d") {
        let mut frames = Vec::new();
        for frame in 1..=max_frames {
            let path = template.replace("%d", &frame.to_string());
            if !file_exists(&path) {
                break;
            }
            frames.push(path);
        }
        frames
    } else if file_exists(template) {
        vec![template.to_string()]
    } else {
        Vec::new()
    }
}

/// Parsed `LiquidType.dbc` table.
#[derive(Debug, Clone, Default)]
pub struct LiquidTypeTable {
    records: Vec<LiquidTypeRecord>,
    index: HashMap<u32, usize>,
}

impl LiquidTypeTable {
    /// Parse a `LiquidType.dbc` from a reader.
    pub fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        let parser = DbcParser::parse(reader)?;
        Self::from_parser(parser)
    }

    /// Parse a `LiquidType.dbc` from bytes.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        let parser = DbcParser::parse_bytes(bytes)?;
        Self::from_parser(parser)
    }

    fn from_parser(parser: DbcParser) -> Result<Self> {
        let field_count = parser.header().field_count;
        let schema = liquid_type_schema(field_count)?;
        let parser = parser.with_schema(schema)?;
        let record_set = parser.parse_records()?;
        let legacy = field_count == 4;
        let mut records = Vec::with_capacity(record_set.len());
        for record in record_set.records() {
            records.push(parse_liquid_type_record(record, &record_set, legacy));
        }
        let index = records
            .iter()
            .enumerate()
            .map(|(position, record)| (record.id, position))
            .collect();
        Ok(Self { records, index })
    }

    /// Look up a record by `LiquidType.dbc` id.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&LiquidTypeRecord> {
        self.index.get(&id).and_then(|&i| self.records.get(i))
    }

    /// All parsed records in file order.
    #[must_use]
    pub fn records(&self) -> &[LiquidTypeRecord] {
        &self.records
    }

    /// Number of records.
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// True when no records were parsed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

fn liquid_type_schema(field_count: u32) -> Result<Schema> {
    let mut schema = Schema::new("LiquidType");
    if field_count == 4 {
        schema.add_field(SchemaField::new("ID", FieldType::UInt32));
        schema.add_field(SchemaField::new("Name", FieldType::String));
        schema.add_field(SchemaField::new("Type", FieldType::UInt32));
        schema.add_field(SchemaField::new("SpellID", FieldType::UInt32));
        schema.set_key_field("ID");
        return Ok(schema);
    }
    if field_count < 45 {
        return Err(Error::InvalidHeader(format!(
            "Unsupported LiquidType.dbc field count: {field_count} (expected 4 or 45+)"
        )));
    }

    schema.add_field(SchemaField::new("ID", FieldType::UInt32));
    schema.add_field(SchemaField::new("Name", FieldType::String));
    schema.add_field(SchemaField::new("Flags", FieldType::UInt32));
    schema.add_field(SchemaField::new("SoundBank", FieldType::UInt32));
    schema.add_field(SchemaField::new("SoundID", FieldType::UInt32));
    schema.add_field(SchemaField::new("SpellID", FieldType::UInt32));
    schema.add_field(SchemaField::new("MaxDarkenDepth", FieldType::Float32));
    schema.add_field(SchemaField::new("FogDarkenIntensity", FieldType::Float32));
    schema.add_field(SchemaField::new("AmbDarkenIntensity", FieldType::Float32));
    schema.add_field(SchemaField::new("DirDarkenIntensity", FieldType::Float32));
    schema.add_field(SchemaField::new("LightID", FieldType::UInt32));
    schema.add_field(SchemaField::new("ParticleScale", FieldType::Float32));
    schema.add_field(SchemaField::new("ParticleMovement", FieldType::UInt32));
    schema.add_field(SchemaField::new("ParticleTexSlots", FieldType::UInt32));
    schema.add_field(SchemaField::new("MaterialID", FieldType::UInt32));
    for slot in 0..6 {
        schema.add_field(SchemaField::new(
            format!("Texture{slot}"),
            FieldType::String,
        ));
    }
    for color in 0..2 {
        schema.add_field(SchemaField::new(format!("Color{color}"), FieldType::UInt32));
    }
    for float in 0..18 {
        schema.add_field(SchemaField::new(
            format!("Float{float}"),
            FieldType::Float32,
        ));
    }
    for int in 0..4 {
        schema.add_field(SchemaField::new(format!("Int{int}"), FieldType::UInt32));
    }
    for extra in 45..field_count {
        schema.add_field(SchemaField::new(format!("Field{extra}"), FieldType::UInt32));
    }
    schema.set_key_field("ID");
    Ok(schema)
}

fn parse_liquid_type_record(
    record: &Record,
    record_set: &RecordSet,
    legacy: bool,
) -> LiquidTypeRecord {
    let id = u32_at(record, 0);
    let name = string_at(record, record_set, 1);
    if legacy {
        let mut out = LiquidTypeRecord::new(id, name, legacy_liquid_type(u32_at(record, 2)));
        out.spell_id = u32_at(record, 3);
        return out;
    }

    let sound_bank = u32_at(record, 3);
    let mut out = LiquidTypeRecord::new(id, name, sound_bank.min(3) as u8);
    out.flags = u32_at(record, 2);
    out.sound_bank = sound_bank;
    out.sound_id = u32_at(record, 4);
    out.spell_id = u32_at(record, 5);
    out.max_darken_depth = f32_at(record, 6);
    out.fog_darken_intensity = f32_at(record, 7);
    out.amb_darken_intensity = f32_at(record, 8);
    out.dir_darken_intensity = f32_at(record, 9);
    out.light_id = u32_at(record, 10);
    out.particle_scale = f32_at(record, 11);
    out.particle_movement = u32_at(record, 12);
    out.particle_tex_slots = u32_at(record, 13);
    out.material_id = u32_at(record, 14);
    for (slot, value) in out.textures.iter_mut().enumerate() {
        *value = string_at(record, record_set, 15 + slot);
    }
    for (color, value) in out.colors.iter_mut().enumerate() {
        *value = u32_at(record, 21 + color);
    }
    for (float, value) in out.floats.iter_mut().enumerate() {
        *value = f32_at(record, 23 + float);
    }
    for (int, value) in out.ints.iter_mut().enumerate() {
        *value = u32_at(record, 41 + int);
    }
    out
}

fn legacy_liquid_type(value: u32) -> u8 {
    match value {
        0 => 2, // Magma
        1 => 1, // Ocean
        2 => 3, // Slime
        3 => 0, // Water (legacy Ocean alias)
        _ => 0,
    }
}

fn u32_at(record: &Record, index: usize) -> u32 {
    match record.get_value(index) {
        Some(Value::UInt32(value)) => *value,
        Some(Value::Int32(value)) => *value as u32,
        _ => 0,
    }
}

fn f32_at(record: &Record, index: usize) -> f32 {
    match record.get_value(index) {
        Some(Value::Float32(value)) => *value,
        Some(Value::UInt32(value)) => f32::from_bits(*value),
        _ => 0.0,
    }
}

fn string_at(record: &Record, record_set: &RecordSet, index: usize) -> String {
    match record.get_value(index) {
        Some(Value::StringRef(string_ref)) => record_set
            .get_string(*string_ref)
            .map(ToOwned::to_owned)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_dbc(field_count: u32, records: &[Vec<u32>], string_block: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"WDBC");
        data.extend_from_slice(&(records.len() as u32).to_le_bytes());
        data.extend_from_slice(&field_count.to_le_bytes());
        data.extend_from_slice(&(field_count * 4).to_le_bytes());
        data.extend_from_slice(&(string_block.len() as u32).to_le_bytes());
        for record in records {
            assert_eq!(record.len(), field_count as usize);
            for value in record {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        data.extend_from_slice(string_block);
        data
    }

    #[test]
    fn parses_legacy_four_field_records() {
        let bytes = build_dbc(
            4,
            &[vec![1, 0, 3, 0], vec![3, 6, 0, 123]],
            b"Water\0Magma\0",
        );
        let table = LiquidTypeTable::parse_bytes(&bytes).unwrap();
        assert_eq!(table.len(), 2);
        let water = table.get(1).unwrap();
        assert_eq!(water.name, "Water");
        assert_eq!(water.liquid_type, 0);
        assert_eq!(water.spell_id, 0);
        assert_eq!(
            water.textures,
            std::array::from_fn::<_, 6, _>(|_| String::new())
        );
        let magma = table.get(3).unwrap();
        assert_eq!(magma.name, "Magma");
        assert_eq!(magma.liquid_type, 2);
        assert_eq!(magma.spell_id, 123);
    }

    #[test]
    fn parses_extended_records() {
        let mut fields = vec![0u32; 45];
        fields[0] = 1;
        fields[1] = 0; // "Water"
        fields[2] = 15;
        fields[3] = 0;
        fields[4] = 1111;
        fields[5] = 42;
        fields[11] = 1.0f32.to_bits();
        fields[14] = 1;
        fields[15] = 6; // template string offset
        fields[21] = 0x1122_3344;
        fields[22] = 0x5566_7788;
        fields[23] = 1.0f32.to_bits();
        fields[24] = 0.5f32.to_bits();
        fields[41] = 1;
        fields[42] = 1250;
        let bytes = build_dbc(45, &[fields], b"Water\0XTextures\\river\\lake_a.%d.blp\0");
        let table = LiquidTypeTable::parse_bytes(&bytes).unwrap();
        let water = table.get(1).unwrap();
        assert_eq!(water.name, "Water");
        assert_eq!(water.liquid_type, 0);
        assert_eq!(water.flags, 15);
        assert_eq!(water.sound_id, 1111);
        assert_eq!(water.spell_id, 42);
        assert_eq!(water.material_id, 1);
        assert_eq!(water.textures[0], "XTextures\\river\\lake_a.%d.blp");
        assert_eq!(
            water.primary_texture(),
            Some("XTextures\\river\\lake_a.%d.blp")
        );
        assert_eq!(water.colors, [0x1122_3344, 0x5566_7788]);
        assert_eq!(water.floats[0], 1.0);
        assert_eq!(water.floats[1], 0.5);
        assert_eq!(water.ints[0], 1);
        assert_eq!(water.ints[1], 1250);
    }

    #[test]
    fn expands_template_until_first_missing_frame() {
        let template = "XTextures\\river\\lake_a.%d.blp";
        let frames = expand_texture_template(template, 5, |path| {
            path.ends_with(".1.blp") || path.ends_with(".2.blp") || path.ends_with(".3.blp")
        });
        assert_eq!(
            frames,
            vec![
                "XTextures\\river\\lake_a.1.blp".to_string(),
                "XTextures\\river\\lake_a.2.blp".to_string(),
                "XTextures\\river\\lake_a.3.blp".to_string(),
            ]
        );
    }

    #[test]
    fn expands_static_texture_only_when_present() {
        let present = expand_texture_template("Textures\\Water.blp", 30, |_| true);
        assert_eq!(present, vec!["Textures\\Water.blp".to_string()]);
        let missing = expand_texture_template("Textures\\Water.blp", 30, |_| false);
        assert!(missing.is_empty());
        let missing_first = expand_texture_template("lake_a.%d.blp", 30, |_| false);
        assert!(missing_first.is_empty());
    }

    #[test]
    fn rejects_unknown_field_count() {
        let bytes = build_dbc(3, &[vec![1, 0, 0]], b"\0");
        assert!(LiquidTypeTable::parse_bytes(&bytes).is_err());
    }
}
