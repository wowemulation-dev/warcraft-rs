//! Typed parsing for `TerrainMaterial.dbc`.
//!
//! Cataclysm+ terrain chunks reference a `TerrainMaterial.dbc` record through
//! their `MCMT` subchunk (`CMapChunk::m_materialId`, a little-endian `u32`).
//! Each record selects a terrain shader and an environment map path:
//!
//! ```text
//! struct TerrainMaterialRec {
//!     uint32 id;
//!     stringblock name;
//!     int32 shader;
//!     stringblock envMapPath;
//! }
//! ```

use crate::{DbcParser, Error, FieldType, Record, RecordSet, Result, Schema, SchemaField, Value};
use std::collections::HashMap;
use std::io::{Read, Seek};

/// One `TerrainMaterial.dbc` record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerrainMaterialRecord {
    /// Record id referenced by `MCMT`.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Terrain shader selector (`CMapChunk::m_shaderType = shader + 2`).
    pub shader: i32,
    /// Environment map BLP path, if any.
    pub env_map_path: String,
}

/// Parsed `TerrainMaterial.dbc` table.
#[derive(Debug, Clone, Default)]
pub struct TerrainMaterialTable {
    records: Vec<TerrainMaterialRecord>,
    index: HashMap<u32, usize>,
}

impl TerrainMaterialTable {
    /// Parse a `TerrainMaterial.dbc` from a reader.
    pub fn parse<R: Read + Seek>(reader: &mut R) -> Result<Self> {
        let parser = DbcParser::parse(reader)?;
        Self::from_parser(parser)
    }

    /// Parse a `TerrainMaterial.dbc` from bytes.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        let parser = DbcParser::parse_bytes(bytes)?;
        Self::from_parser(parser)
    }

    fn from_parser(parser: DbcParser) -> Result<Self> {
        let field_count = parser.header().field_count;
        if field_count < 4 {
            return Err(Error::InvalidHeader(format!(
                "Unsupported TerrainMaterial.dbc field count: {field_count} (expected 4+)"
            )));
        }
        let mut schema = Schema::new("TerrainMaterial");
        schema.add_field(SchemaField::new("ID", FieldType::UInt32));
        schema.add_field(SchemaField::new("Name", FieldType::String));
        schema.add_field(SchemaField::new("Shader", FieldType::Int32));
        schema.add_field(SchemaField::new("EnvMapPath", FieldType::String));
        for extra in 4..field_count {
            schema.add_field(SchemaField::new(format!("Field{extra}"), FieldType::UInt32));
        }
        schema.set_key_field("ID");
        let parser = parser.with_schema(schema)?;
        let record_set = parser.parse_records()?;
        let records: Vec<TerrainMaterialRecord> = record_set
            .records()
            .iter()
            .map(|record| parse_record(record, &record_set))
            .collect();
        let index = records
            .iter()
            .enumerate()
            .map(|(position, record)| (record.id, position))
            .collect();
        Ok(Self { records, index })
    }

    /// Look up a record by `TerrainMaterial.dbc` id.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&TerrainMaterialRecord> {
        self.index.get(&id).and_then(|&i| self.records.get(i))
    }

    /// All parsed records in file order.
    #[must_use]
    pub fn records(&self) -> &[TerrainMaterialRecord] {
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

fn parse_record(record: &Record, record_set: &RecordSet) -> TerrainMaterialRecord {
    TerrainMaterialRecord {
        id: u32_at(record, 0),
        name: string_at(record, record_set, 1),
        shader: match record.get_value(2) {
            Some(Value::Int32(value)) => *value,
            Some(Value::UInt32(value)) => *value as i32,
            _ => 0,
        },
        env_map_path: string_at(record, record_set, 3),
    }
}

fn u32_at(record: &Record, index: usize) -> u32 {
    match record.get_value(index) {
        Some(Value::UInt32(value)) => *value,
        Some(Value::Int32(value)) => *value as u32,
        _ => 0,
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

    fn build_dbc(records: &[[u32; 4]], string_block: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"WDBC");
        data.extend_from_slice(&(records.len() as u32).to_le_bytes());
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&16u32.to_le_bytes());
        data.extend_from_slice(&(string_block.len() as u32).to_le_bytes());
        for record in records {
            for value in record {
                data.extend_from_slice(&value.to_le_bytes());
            }
        }
        data.extend_from_slice(string_block);
        data
    }

    #[test]
    fn parses_records_and_strings() {
        let strings =
            b"\0Deepholmblack\0tileset\\terrain cube maps\\tcm_deepholmemineralb.blp\0BadLands\0red.blp\0";
        let offset = |value: &str| -> u32 {
            let pos = strings
                .windows(value.len())
                .position(|window| window == value.as_bytes())
                .unwrap();
            pos as u32
        };
        let bytes = build_dbc(
            &[
                [
                    33,
                    offset("Deepholmblack"),
                    2,
                    offset("tileset\\terrain cube maps\\tcm_deepholmemineralb.blp"),
                ],
                [36, offset("BadLands"), 2, offset("red.blp")],
            ],
            strings,
        );
        let table = TerrainMaterialTable::parse_bytes(&bytes).unwrap();
        assert_eq!(table.len(), 2);
        let deepholm = table.get(33).unwrap();
        assert_eq!(deepholm.name, "Deepholmblack");
        assert_eq!(deepholm.shader, 2);
        assert_eq!(
            deepholm.env_map_path,
            "tileset\\terrain cube maps\\tcm_deepholmemineralb.blp"
        );
        let badlands = table.get(36).unwrap();
        assert_eq!(badlands.name, "BadLands");
        assert_eq!(badlands.env_map_path, "red.blp");
        assert!(table.get(99).is_none());
    }

    #[test]
    fn rejects_short_records() {
        let mut bytes = build_dbc(&[[1, 0, 0, 0]], b"\0");
        bytes[8..12].copy_from_slice(&3u32.to_le_bytes());
        assert!(TerrainMaterialTable::parse_bytes(&bytes).is_err());
    }
}
