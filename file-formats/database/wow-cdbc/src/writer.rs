//! DBC file writing functionality

use crate::{DbcParser, DbcVersion, Error, FieldType, Record, RecordSet, Result, Schema, Value};
use std::collections::HashMap;
use std::io::{Cursor, Seek, SeekFrom, Write};

/// Header options for writing a WDB2 file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wdb2WriteOptions {
    /// Table hash.
    pub table_hash: u32,
    /// Client build number (values above 12880 use the extended header).
    pub build: u32,
    /// Timestamp stored in the basic header.
    pub timestamp: u32,
    /// Minimum record ID for the optional index table.
    pub min_index: i32,
    /// Maximum record ID (values > 0 emit index/length tables).
    pub max_index: i32,
    /// Locale flags.
    pub locale: i32,
    /// Copy table size.
    pub copy_table_size: u32,
}

/// Header options for writing a WDB5 file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wdb5WriteOptions {
    /// Table hash.
    pub table_hash: u32,
    /// Layout hash.
    pub layout_hash: u32,
    /// Minimum record ID.
    pub min_id: u32,
    /// Maximum record ID.
    pub max_id: u32,
    /// Locale flags.
    pub locale: u32,
    /// Header flags.
    pub flags: u16,
    /// ID index.
    pub id_index: u16,
}

/// Writer for DBC files
#[derive(Debug)]
pub struct DbcWriter<W: Write + Seek> {
    /// The output writer
    writer: W,
    /// The schema to use for writing
    schema: Option<Schema>,
}

struct PreparedRecords {
    schema: Schema,
    string_block: Vec<u8>,
    string_offsets: HashMap<String, u32>,
    record_count: u32,
    field_count: u32,
    record_size: u32,
    string_block_size: u32,
}

impl<W: Write + Seek> DbcWriter<W> {
    /// Create a new DBC writer
    pub fn new(writer: W) -> Self {
        Self {
            writer,
            schema: None,
        }
    }

    /// Set the schema for the writer
    pub fn with_schema(mut self, schema: Schema) -> Self {
        self.schema = Some(schema);
        self
    }

    /// Write a record set as a standard WDBC file.
    pub fn write_records(&mut self, record_set: &RecordSet) -> Result<()> {
        let prepared = self.prepare(record_set)?;

        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(&crate::header::DBC_MAGIC)?;
        self.writer
            .write_all(&prepared.record_count.to_le_bytes())?;
        self.writer.write_all(&prepared.field_count.to_le_bytes())?;
        self.writer.write_all(&prepared.record_size.to_le_bytes())?;
        self.writer
            .write_all(&prepared.string_block_size.to_le_bytes())?;

        self.write_payload(record_set, &prepared)
    }

    /// Write a record set using a WDB2 header.
    pub fn write_records_wdb2(
        &mut self,
        record_set: &RecordSet,
        options: Wdb2WriteOptions,
    ) -> Result<()> {
        let prepared = self.prepare(record_set)?;
        let has_extended_header =
            options.build > crate::versions::Wdb2Header::EXTENDED_BUILD_THRESHOLD;

        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(b"WDB2")?;
        self.writer
            .write_all(&prepared.record_count.to_le_bytes())?;
        self.writer.write_all(&prepared.field_count.to_le_bytes())?;
        self.writer.write_all(&prepared.record_size.to_le_bytes())?;
        self.writer
            .write_all(&prepared.string_block_size.to_le_bytes())?;
        self.writer.write_all(&options.table_hash.to_le_bytes())?;
        self.writer.write_all(&options.build.to_le_bytes())?;
        self.writer.write_all(&options.timestamp.to_le_bytes())?;

        if has_extended_header {
            self.writer.write_all(&options.min_index.to_le_bytes())?;
            self.writer.write_all(&options.max_index.to_le_bytes())?;
            self.writer.write_all(&options.locale.to_le_bytes())?;
            self.writer
                .write_all(&options.copy_table_size.to_le_bytes())?;

            if options.max_index > 0 {
                let diff = (options.max_index - options.min_index + 1).max(0) as usize;
                let key_field = prepared.schema.key_field_index.and_then(|index| {
                    prepared
                        .schema
                        .fields
                        .get(index)
                        .filter(|field| !field.is_array)
                        .map(|field| (index, field.field_type))
                });
                for id in options.min_index..=options.max_index {
                    let record_index = key_field
                        .and_then(|(index, field_type)| {
                            record_set.records().iter().position(|record| {
                                match (record.get_value(index), field_type) {
                                    (Some(Value::UInt32(key)), FieldType::UInt32) => {
                                        *key as i64 == id as i64
                                    }
                                    (Some(Value::Int32(key)), FieldType::Int32) => {
                                        *key as i64 == id as i64
                                    }
                                    _ => false,
                                }
                            })
                        })
                        .map(|index| index as u32)
                        .unwrap_or(0xFFFF_FFFF);
                    self.writer.write_all(&record_index.to_le_bytes())?;
                }
                // String length array (one u16 per indexed ID).
                for _ in 0..diff {
                    self.writer.write_all(&0u16.to_le_bytes())?;
                }
            }
        }

        self.write_payload(record_set, &prepared)
    }

    /// Write a record set using a WDB5 header.
    pub fn write_records_wdb5(
        &mut self,
        record_set: &RecordSet,
        options: Wdb5WriteOptions,
    ) -> Result<()> {
        let prepared = self.prepare(record_set)?;

        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(b"WDB5")?;
        self.writer
            .write_all(&prepared.record_count.to_le_bytes())?;
        self.writer.write_all(&prepared.field_count.to_le_bytes())?;
        self.writer.write_all(&prepared.record_size.to_le_bytes())?;
        self.writer
            .write_all(&prepared.string_block_size.to_le_bytes())?;
        self.writer.write_all(&options.table_hash.to_le_bytes())?;
        self.writer.write_all(&options.layout_hash.to_le_bytes())?;
        self.writer.write_all(&options.min_id.to_le_bytes())?;
        self.writer.write_all(&options.max_id.to_le_bytes())?;
        self.writer.write_all(&options.locale.to_le_bytes())?;
        self.writer.write_all(&options.flags.to_le_bytes())?;
        self.writer.write_all(&options.id_index.to_le_bytes())?;

        self.write_payload(record_set, &prepared)
    }

    fn checked_schema(&self, record_set: &RecordSet) -> Result<Schema> {
        if let Some(schema) = self.schema.as_ref() {
            Ok(schema.clone())
        } else if let Some(schema) = record_set.schema() {
            Ok(schema.clone())
        } else {
            Err(Error::InvalidRecord(
                "No schema provided for writing records".to_string(),
            ))
        }
    }

    fn validate_serialized_output(
        bytes: &[u8],
        expected_version: DbcVersion,
        schema: &Schema,
        expected: &RecordSet,
    ) -> Result<()> {
        let parser = DbcParser::parse_bytes(bytes)
            .map_err(|e| Error::ValidationFailed(format!("serialized DBC failed to parse: {e}")))?
            .with_schema(schema.clone())
            .map_err(|e| {
                Error::ValidationFailed(format!("serialized DBC failed schema validation: {e}"))
            })?;
        if parser.version() != expected_version {
            return Err(Error::ValidationFailed(format!(
                "serialized DBC version changed: expected {expected_version:?}, got {:?}",
                parser.version()
            )));
        }
        let actual = parser.parse_records().map_err(|e| {
            Error::ValidationFailed(format!("serialized DBC records failed to parse: {e}"))
        })?;
        if !record_sets_equivalent(expected, &actual) {
            return Err(Error::ValidationFailed(
                "serialized DBC records changed after reparse".to_string(),
            ));
        }
        Ok(())
    }

    /// Write a standard WDBC file after reparsing and validating the output.
    ///
    /// The underlying writer receives no bytes if validation fails.
    pub fn write_records_checked(&mut self, record_set: &RecordSet) -> Result<()> {
        let schema = self.checked_schema(record_set)?;
        let mut buffer = Cursor::new(Vec::new());
        DbcWriter::new(&mut buffer)
            .with_schema(schema.clone())
            .write_records(record_set)?;
        let bytes = buffer.into_inner();
        Self::validate_serialized_output(&bytes, DbcVersion::WDBC, &schema, record_set)?;
        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(&bytes)?;
        Ok(())
    }

    /// Write a WDB2 file after reparsing and validating the output.
    ///
    /// The underlying writer receives no bytes if validation fails.
    pub fn write_records_wdb2_checked(
        &mut self,
        record_set: &RecordSet,
        options: Wdb2WriteOptions,
    ) -> Result<()> {
        let schema = self.checked_schema(record_set)?;
        let mut buffer = Cursor::new(Vec::new());
        DbcWriter::new(&mut buffer)
            .with_schema(schema.clone())
            .write_records_wdb2(record_set, options)?;
        let bytes = buffer.into_inner();
        Self::validate_serialized_output(&bytes, DbcVersion::WDB2, &schema, record_set)?;
        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(&bytes)?;
        Ok(())
    }

    /// Write a WDB5 file after reparsing and validating the output.
    ///
    /// The underlying writer receives no bytes if validation fails.
    pub fn write_records_wdb5_checked(
        &mut self,
        record_set: &RecordSet,
        options: Wdb5WriteOptions,
    ) -> Result<()> {
        let schema = self.checked_schema(record_set)?;
        let mut buffer = Cursor::new(Vec::new());
        DbcWriter::new(&mut buffer)
            .with_schema(schema.clone())
            .write_records_wdb5(record_set, options)?;
        let bytes = buffer.into_inner();
        Self::validate_serialized_output(&bytes, DbcVersion::WDB5, &schema, record_set)?;
        self.writer.seek(SeekFrom::Start(0))?;
        self.writer.write_all(&bytes)?;
        Ok(())
    }

    fn prepare(&self, record_set: &RecordSet) -> Result<PreparedRecords> {
        let schema = if let Some(schema) = self.schema.as_ref() {
            schema.clone()
        } else if let Some(schema) = record_set.schema() {
            schema.clone()
        } else {
            return Err(Error::InvalidRecord(
                "No schema provided for writing records".to_string(),
            ));
        };
        let (string_block, string_offsets) = self.build_string_block(record_set)?;
        let record_count = record_set.len() as u32;
        let field_count: u32 = schema
            .fields
            .iter()
            .map(|field| {
                if field.is_array {
                    field.array_size.unwrap_or(0)
                } else {
                    1
                }
            })
            .sum::<usize>() as u32;
        let record_size = schema.record_size() as u32;
        let string_block_size = string_block.len() as u32;
        Ok(PreparedRecords {
            schema,
            string_block,
            string_offsets,
            record_count,
            field_count,
            record_size,
            string_block_size,
        })
    }

    fn write_payload(&mut self, record_set: &RecordSet, prepared: &PreparedRecords) -> Result<()> {
        for record in record_set.records() {
            self.write_record(
                record,
                &prepared.schema,
                record_set,
                &prepared.string_offsets,
            )?;
        }
        self.writer.write_all(&prepared.string_block)?;
        Ok(())
    }

    /// Build a string block from a record set
    fn build_string_block(
        &self,
        record_set: &RecordSet,
    ) -> Result<(Vec<u8>, HashMap<String, u32>)> {
        let mut string_block = Vec::new();
        let mut string_offsets = HashMap::new();

        // First string is always empty
        string_block.push(0);
        string_offsets.insert(String::new(), 0);

        // Add all strings from the record set, including strings nested in
        // array fields.
        for record in record_set.records() {
            for value in record.values() {
                collect_strings(value, record_set, &mut string_block, &mut string_offsets)?;
            }
        }

        Ok((string_block, string_offsets))
    }

    /// Write a record to the output
    fn write_record(
        &mut self,
        record: &Record,
        schema: &Schema,
        record_set: &RecordSet,
        string_offsets: &HashMap<String, u32>,
    ) -> Result<()> {
        for (i, field) in schema.fields.iter().enumerate() {
            if let Some(value) = record.get_value(i) {
                self.write_value(value, field.field_type, record_set, string_offsets)?;
            } else {
                // Write default value for the field type
                match field.field_type {
                    FieldType::Int32 => self.writer.write_all(&0i32.to_le_bytes())?,
                    FieldType::UInt32 => self.writer.write_all(&0u32.to_le_bytes())?,
                    FieldType::Float32 => self.writer.write_all(&0.0f32.to_le_bytes())?,
                    FieldType::String => self.writer.write_all(&0u32.to_le_bytes())?,
                    FieldType::Bool => self.writer.write_all(&0u32.to_le_bytes())?,
                    FieldType::UInt8 => self.writer.write_all(&[0u8])?,
                    FieldType::Int8 => self.writer.write_all(&[0u8])?,
                    FieldType::UInt16 => self.writer.write_all(&0u16.to_le_bytes())?,
                    FieldType::Int16 => self.writer.write_all(&0i16.to_le_bytes())?,
                }
            }
        }

        Ok(())
    }

    /// Write a value to the output
    fn write_value(
        &mut self,
        value: &Value,
        field_type: FieldType,
        record_set: &RecordSet,
        string_offsets: &HashMap<String, u32>,
    ) -> Result<()> {
        match (value, field_type) {
            (Value::Int32(v), FieldType::Int32) => self.writer.write_all(&v.to_le_bytes())?,
            (Value::UInt32(v), FieldType::UInt32) => self.writer.write_all(&v.to_le_bytes())?,
            (Value::Float32(v), FieldType::Float32) => self.writer.write_all(&v.to_le_bytes())?,
            (Value::StringRef(v), FieldType::String) => {
                let offset = match record_set.get_string(*v) {
                    Ok(string) => *string_offsets.get(string).unwrap_or(&0),
                    // Preserve sentinel or otherwise unresolved offsets verbatim.
                    Err(_) => v.offset(),
                };
                self.writer.write_all(&offset.to_le_bytes())?;
            }
            (Value::Bool(v), FieldType::Bool) => self
                .writer
                .write_all(&(if *v { 1u32 } else { 0u32 }).to_le_bytes())?,
            (Value::UInt8(v), FieldType::UInt8) => self.writer.write_all(&[*v])?,
            (Value::Int8(v), FieldType::Int8) => self.writer.write_all(&[*v as u8])?,
            (Value::UInt16(v), FieldType::UInt16) => self.writer.write_all(&v.to_le_bytes())?,
            (Value::Int16(v), FieldType::Int16) => self.writer.write_all(&v.to_le_bytes())?,
            (Value::Array(vals), _) => {
                // Write each value in the array
                for val in vals {
                    self.write_value(val, field_type, record_set, string_offsets)?;
                }
            }
            _ => {
                return Err(Error::TypeConversion(format!(
                    "Type mismatch: {value:?} is not compatible with {field_type:?}"
                )));
            }
        }

        Ok(())
    }
}

/// Recursively register all strings referenced by a value.
fn collect_strings(
    value: &Value,
    record_set: &RecordSet,
    string_block: &mut Vec<u8>,
    string_offsets: &mut HashMap<String, u32>,
) -> Result<()> {
    match value {
        Value::StringRef(string_ref) => {
            // Unresolved offsets (sentinel values or invalid references) are
            // written back verbatim by `write_value` instead of failing.
            let Ok(string) = record_set.get_string(*string_ref) else {
                return Ok(());
            };
            if !string_offsets.contains_key(string) {
                let offset = string_block.len() as u32;
                string_offsets.insert(string.to_string(), offset);
                string_block.extend_from_slice(string.as_bytes());
                string_block.push(0);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_strings(value, record_set, string_block, string_offsets)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn values_equivalent(
    left: &Value,
    right: &Value,
    left_records: &RecordSet,
    right_records: &RecordSet,
) -> bool {
    match (left, right) {
        (Value::Int32(a), Value::Int32(b)) => a == b,
        (Value::UInt32(a), Value::UInt32(b)) => a == b,
        (Value::Float32(a), Value::Float32(b)) => a.to_bits() == b.to_bits(),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::UInt8(a), Value::UInt8(b)) => a == b,
        (Value::Int8(a), Value::Int8(b)) => a == b,
        (Value::UInt16(a), Value::UInt16(b)) => a == b,
        (Value::Int16(a), Value::Int16(b)) => a == b,
        (Value::StringRef(a), Value::StringRef(b)) => {
            match (left_records.get_string(*a), right_records.get_string(*b)) {
                (Ok(a), Ok(b)) => a == b,
                (Err(_), Err(_)) => a.offset() == b.offset(),
                _ => false,
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| values_equivalent(a, b, left_records, right_records))
        }
        _ => false,
    }
}

fn record_sets_equivalent(left: &RecordSet, right: &RecordSet) -> bool {
    left.len() == right.len()
        && left.records().iter().zip(right.records()).all(|(a, b)| {
            a.values().len() == b.values().len()
                && a.values()
                    .iter()
                    .zip(b.values())
                    .all(|(a, b)| values_equivalent(a, b, left, right))
        })
}
