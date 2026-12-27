//! WDC5 DB2 table parsing for modern WoW clients (1.60.1+).
//!
//! WDC5 is the DB2 format used by the pinned 1.60.1/71619 client
//! (`WDC5` signature and version 5 in the decoded image). Layout follows
//! the published DB2 WDC5 structure: a 200-byte header, section headers,
//! field entries, 24-byte column metadata entries, pallet/common-data
//! blocks, encrypted section status blocks, and per-section record/string
//! data. Column values support all six WDC5 storage types: uncompressed,
//! immediate bitpacked, common data, pallet, pallet array, and signed
//! immediate bitpacked.

use crate::{Error, Result};
use std::collections::HashMap;
use std::io::Read;

/// WDC5 magic signature.
pub const WDC5_MAGIC: [u8; 4] = *b"WDC5";
/// Expected WDC5 numeric header version.
pub const WDC5_VERSION: u32 = 5;
/// Size of the fixed WDC5 header in bytes.
pub const WDC5_HEADER_SIZE: usize = 204;
/// Size of one WDC5 section header in bytes.
pub const WDC5_SECTION_HEADER_SIZE: usize = 40;
/// Size of one WDC5 field entry in bytes.
pub const WDC5_FIELD_ENTRY_SIZE: usize = 4;
/// Size of one WDC5 column metadata entry in bytes.
pub const WDC5_COLUMN_META_SIZE: usize = 24;

/// WDC5 column storage/compression type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wdc5ColumnCompression {
    /// Plain value stored at `bit_offset / 8` in each record.
    None,
    /// Unsigned bitpacked value in the packed-data region.
    Immediate,
    /// Value comes from a per-field common-data map or default.
    CommonData,
    /// Bitpacked index into a per-field pallet table.
    Pallet,
    /// Bitpacked index into a per-field array-valued pallet table.
    PalletArray,
    /// Signed bitpacked value in the packed-data region.
    SignedImmediate,
}

impl Wdc5ColumnCompression {
    /// Decode the raw WDC5 storage type dword.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidHeader`] for values above 5.
    pub fn from_u32(value: u32) -> Result<Self> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::Immediate),
            2 => Ok(Self::CommonData),
            3 => Ok(Self::Pallet),
            4 => Ok(Self::PalletArray),
            5 => Ok(Self::SignedImmediate),
            other => Err(Error::InvalidHeader(format!(
                "Unsupported WDC5 column compression type {other}"
            ))),
        }
    }
}

/// WDC5 table header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wdc5Header {
    pub magic: [u8; 4],
    pub version: u32,
    pub schema: [u8; 128],
    pub record_count: u32,
    pub field_count: u32,
    pub record_size: u32,
    pub string_table_size: u32,
    pub table_hash: u32,
    pub layout_hash: u32,
    pub min_id: u32,
    pub max_id: u32,
    pub locale: u32,
    pub flags: u16,
    pub index_field: i16,
    pub total_field_count: u32,
    pub packed_data_offset: u32,
    pub parent_lookup_count: u32,
    pub column_meta_size: u32,
    pub common_data_size: u32,
    pub pallet_data_size: u32,
    pub section_count: u32,
}

impl Wdc5Header {
    /// Parse a WDC5 header from raw bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidHeader`] for truncated data, bad magic, or an
    /// unsupported version.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < WDC5_HEADER_SIZE {
            return Err(Error::InvalidHeader(format!(
                "WDC5 header requires {WDC5_HEADER_SIZE} bytes, got {}",
                bytes.len()
            )));
        }
        let magic = [bytes[0], bytes[1], bytes[2], bytes[3]];
        if magic != WDC5_MAGIC {
            return Err(Error::InvalidHeader(format!(
                "Invalid WDC5 magic: {:?}",
                String::from_utf8_lossy(&magic)
            )));
        }
        let version = read_u32(bytes, 4)?;
        if version != WDC5_VERSION {
            return Err(Error::InvalidHeader(format!(
                "Unsupported WDC5 version {version} (expected {WDC5_VERSION})"
            )));
        }
        let mut schema = [0u8; 128];
        schema.copy_from_slice(&bytes[8..136]);
        let mut cursor = 136;
        let record_count = take_u32(bytes, &mut cursor)?;
        let field_count = take_u32(bytes, &mut cursor)?;
        let record_size = take_u32(bytes, &mut cursor)?;
        let string_table_size = take_u32(bytes, &mut cursor)?;
        let table_hash = take_u32(bytes, &mut cursor)?;
        let layout_hash = take_u32(bytes, &mut cursor)?;
        let min_id = take_u32(bytes, &mut cursor)?;
        let max_id = take_u32(bytes, &mut cursor)?;
        let locale = take_u32(bytes, &mut cursor)?;
        let flags = take_u16(bytes, &mut cursor)?;
        let index_field = take_i16(bytes, &mut cursor)?;
        let total_field_count = take_u32(bytes, &mut cursor)?;
        let packed_data_offset = take_u32(bytes, &mut cursor)?;
        let parent_lookup_count = take_u32(bytes, &mut cursor)?;
        let column_meta_size = take_u32(bytes, &mut cursor)?;
        let common_data_size = take_u32(bytes, &mut cursor)?;
        let pallet_data_size = take_u32(bytes, &mut cursor)?;
        let section_count = take_u32(bytes, &mut cursor)?;
        if cursor != WDC5_HEADER_SIZE {
            return Err(Error::InvalidHeader(format!(
                "WDC5 header parsing consumed {cursor} bytes, expected {WDC5_HEADER_SIZE}"
            )));
        }
        Ok(Self {
            magic,
            version,
            schema,
            record_count,
            field_count,
            record_size,
            string_table_size,
            table_hash,
            layout_hash,
            min_id,
            max_id,
            locale,
            flags,
            index_field,
            total_field_count,
            packed_data_offset,
            parent_lookup_count,
            column_meta_size,
            common_data_size,
            pallet_data_size,
            section_count,
        })
    }

    /// NUL-terminated schema/build string from the header.
    #[must_use]
    pub fn schema_string(&self) -> String {
        let end = self
            .schema
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(self.schema.len());
        String::from_utf8_lossy(&self.schema[..end]).into_owned()
    }

    /// Whether record IDs are read from a record field instead of the section
    /// ID table.
    #[must_use]
    pub const fn has_inline_index_field(&self) -> bool {
        self.index_field >= 0 && (self.flags & 0x0004) == 0
    }

    /// Whether records use the sparse offset-map layout.
    #[must_use]
    pub const fn has_offset_map(&self) -> bool {
        (self.flags & 0x0001) != 0
    }
}

/// WDC5 per-section header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wdc5SectionHeader {
    pub tact_id: u64,
    pub file_offset: u32,
    pub record_count: u32,
    pub string_table_size: u32,
    /// End of variable-length offset records (WDC3+ `offset_records_end`).
    pub offset_records_end: u32,
    pub id_table_size: u32,
    pub parent_lookup_data_size: u32,
    pub offset_map_id_count: u32,
    pub copy_table_count: u32,
}

impl Wdc5SectionHeader {
    fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < WDC5_SECTION_HEADER_SIZE {
            return Err(Error::InvalidHeader(
                "Truncated WDC5 section header".to_string(),
            ));
        }
        let mut cursor = 0;
        let tact_id = take_u64(bytes, &mut cursor)?;
        let file_offset = take_u32(bytes, &mut cursor)?;
        let record_count = take_u32(bytes, &mut cursor)?;
        let string_table_size = take_u32(bytes, &mut cursor)?;
        let offset_records_end = take_u32(bytes, &mut cursor)?;
        let id_table_size = take_u32(bytes, &mut cursor)?;
        let parent_lookup_data_size = take_u32(bytes, &mut cursor)?;
        let offset_map_id_count = take_u32(bytes, &mut cursor)?;
        let copy_table_count = take_u32(bytes, &mut cursor)?;
        Ok(Self {
            tact_id,
            file_offset,
            record_count,
            string_table_size,
            offset_records_end,
            id_table_size,
            parent_lookup_data_size,
            offset_map_id_count,
            copy_table_count,
        })
    }
}

/// State of a TACT key-flagged WDC5 section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wdc5EncryptedSectionState {
    /// Key-flagged section with readable record bytes; the storage layer
    /// decrypted the containing BLTE chunks before WDC5 parsing.
    Readable,
    /// Key-flagged section whose record bytes are all zero; the storage layer
    /// lacked the TACT key and shipped zero-filled records. Rows are skipped
    /// and the raw section payload is preserved for serialization.
    ZeroFilled,
}

/// Report for one TACT key-flagged WDC5 section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wdc5EncryptedSection {
    pub section_index: usize,
    pub tact_id: u64,
    pub record_count: u32,
    pub encrypted_ids: Vec<u32>,
    pub state: Wdc5EncryptedSectionState,
}

/// WDC5 relationship block (`count`, `min`, `max`, then `(parent, key)` pairs).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Wdc5RelationshipBlock {
    pub count: u32,
    pub min_value: u32,
    pub max_value: u32,
    /// `(parent value, key)` pairs. Without header flag `0x2` the key is the
    /// zero-based physical record ordinal in the section; with `0x2` it is the
    /// record ID.
    pub pairs: Vec<(u32, u32)>,
}

impl Wdc5RelationshipBlock {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < 12 {
            return Err(Error::InvalidHeader(
                "WDC5 relationship block is truncated".to_string(),
            ));
        }
        let count = read_u32(bytes, 0)?;
        let min_value = read_u32(bytes, 4)?;
        let max_value = read_u32(bytes, 8)?;
        let expected = 12usize
            .checked_add((count as usize).checked_mul(8).ok_or_else(|| {
                Error::InvalidHeader("WDC5 relationship block overflow".to_string())
            })?)
            .ok_or_else(|| Error::InvalidHeader("WDC5 relationship block overflow".to_string()))?;
        if expected != bytes.len() {
            return Err(Error::InvalidHeader(format!(
                "WDC5 relationship block size {} does not match count {count}",
                bytes.len()
            )));
        }
        let mut pairs = Vec::with_capacity(count as usize);
        for index in 0..count as usize {
            let parent = read_u32(bytes, 12 + index * 8)?;
            let key = read_u32(bytes, 16 + index * 8)?;
            pairs.push((parent, key));
        }
        Ok(Self {
            count,
            min_value,
            max_value,
            pairs,
        })
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + self.pairs.len() * 8);
        out.extend_from_slice(&(self.pairs.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.min_value.to_le_bytes());
        out.extend_from_slice(&self.max_value.to_le_bytes());
        for (parent, key) in &self.pairs {
            out.extend_from_slice(&parent.to_le_bytes());
            out.extend_from_slice(&key.to_le_bytes());
        }
        out
    }
}

/// WDC5 field entry (unused bits and byte offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wdc5FieldEntry {
    pub unused_bits: i16,
    pub offset: u16,
}

/// WDC5 bitpacked immediate metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wdc5ImmediateMeta {
    pub bit_offset: u32,
    pub bit_width: u32,
    pub flags: u32,
}

/// WDC5 pallet metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Wdc5PalletMeta {
    pub bit_offset: u32,
    pub bit_width: u32,
    pub array_size: u32,
}

/// WDC5 column metadata (24-byte `field_storage_info`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wdc5ColumnMeta {
    pub bit_offset: u16,
    pub bit_size: u16,
    pub additional_data_size: u32,
    pub compression: Wdc5ColumnCompression,
    pub immediate: Option<Wdc5ImmediateMeta>,
    pub common_default: u32,
    pub pallet: Option<Wdc5PalletMeta>,
}

impl Wdc5ColumnMeta {
    fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < WDC5_COLUMN_META_SIZE {
            return Err(Error::InvalidHeader(
                "Truncated WDC5 column metadata".to_string(),
            ));
        }
        let bit_offset = u16::from_le_bytes([bytes[0], bytes[1]]);
        let bit_size = u16::from_le_bytes([bytes[2], bytes[3]]);
        let additional_data_size = read_u32(bytes, 4)?;
        let compression = Wdc5ColumnCompression::from_u32(read_u32(bytes, 8)?)?;
        let tail0 = read_u32(bytes, 12)?;
        let tail1 = read_u32(bytes, 16)?;
        let tail2 = read_u32(bytes, 20)?;
        let mut immediate = None;
        let mut common_default = 0;
        let mut pallet = None;
        match compression {
            Wdc5ColumnCompression::Immediate | Wdc5ColumnCompression::SignedImmediate => {
                immediate = Some(Wdc5ImmediateMeta {
                    bit_offset: tail0,
                    bit_width: tail1,
                    flags: tail2,
                });
            }
            Wdc5ColumnCompression::CommonData => common_default = tail0,
            Wdc5ColumnCompression::Pallet => {
                pallet = Some(Wdc5PalletMeta {
                    bit_offset: tail0,
                    bit_width: tail1,
                    array_size: 1,
                });
            }
            Wdc5ColumnCompression::PalletArray => {
                pallet = Some(Wdc5PalletMeta {
                    bit_offset: tail0,
                    bit_width: tail1,
                    array_size: tail2.max(1),
                });
            }
            Wdc5ColumnCompression::None => {}
        }
        Ok(Self {
            bit_offset,
            bit_size,
            additional_data_size,
            compression,
            immediate,
            common_default,
            pallet,
        })
    }
}

/// WDC5 schema field type for sparse inline-string and record-offset parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wdc5FieldType {
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Int64,
    UInt64,
    Float32,
    Bool,
    String,
}

impl Wdc5FieldType {
    /// Fixed byte size of one element, or `0` for variable-length strings.
    #[must_use]
    pub const fn element_size(self) -> usize {
        match self {
            Self::Int8 | Self::UInt8 => 1,
            Self::Int16 | Self::UInt16 => 2,
            Self::Int32 | Self::UInt32 | Self::Float32 | Self::Bool => 4,
            Self::Int64 | Self::UInt64 => 8,
            Self::String => 0,
        }
    }
}

/// WDC5 schema field descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wdc5FieldSchema {
    pub field_type: Wdc5FieldType,
    pub array_size: u32,
}

impl Wdc5FieldSchema {
    #[must_use]
    pub const fn scalar(field_type: Wdc5FieldType) -> Self {
        Self {
            field_type,
            array_size: 1,
        }
    }

    #[must_use]
    pub const fn array(field_type: Wdc5FieldType, array_size: u32) -> Self {
        Self {
            field_type,
            array_size,
        }
    }
}

/// Parsed WDC5 DB2 table.
#[derive(Debug, Clone, PartialEq)]
pub struct Wdc5Table {
    pub(crate) header: Wdc5Header,
    pub(crate) sections: Vec<Wdc5SectionHeader>,
    pub(crate) fields: Vec<Wdc5FieldEntry>,
    pub(crate) columns: Vec<Wdc5ColumnMeta>,
    pub(crate) pallet_values: Vec<Vec<u32>>,
    pub(crate) pallet_array_values: Vec<Vec<u32>>,
    pub(crate) common_values: Vec<HashMap<u32, u32>>,
    pub(crate) records: Vec<Vec<u8>>,
    pub(crate) inline_ids: Vec<Option<u32>>,
    pub(crate) non_inline_ids: Vec<u32>,
    pub(crate) string_table: Vec<u8>,
    pub(crate) copy_table: Vec<(u32, u32)>,
    pub(crate) sparse_record_offsets: Vec<Vec<usize>>,
    pub(crate) field_schema: Option<Vec<Wdc5FieldSchema>>,
    pub(crate) encrypted_section_ids: Vec<Option<Vec<u32>>>,
    pub(crate) encrypted_sections: Vec<Wdc5EncryptedSection>,
    pub(crate) skipped_section_payloads: Vec<Option<Vec<u8>>>,
    pub(crate) skipped_record_count: usize,
    pub(crate) record_blob_offsets: Vec<usize>,
    pub(crate) relationships: Vec<Option<Wdc5RelationshipBlock>>,
    pub(crate) relation_parents: Vec<Option<u32>>,
}

impl Wdc5Table {
    /// Parse a WDC5 table from bytes.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidHeader`] or [`Error::OutOfBounds`] for
    /// malformed headers, metadata, sections, or sparse records.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self> {
        Self::parse_bytes_internal(bytes, None)
    }

    /// Parse a WDC5 table using a top-level field schema.
    ///
    /// The schema is required for sparse offset-map records containing
    /// inline NUL-terminated string fields; numeric-only tables accept the
    /// schema for validation and offset calculation as well.
    ///
    /// # Errors
    ///
    /// Returns schema, header, bounds, or string-termination errors.
    pub fn parse_bytes_with_schema(bytes: &[u8], schema: &[Wdc5FieldSchema]) -> Result<Self> {
        Self::parse_bytes_internal(bytes, Some(schema))
    }

    fn parse_bytes_internal(bytes: &[u8], schema: Option<&[Wdc5FieldSchema]>) -> Result<Self> {
        let header = Wdc5Header::parse(bytes)?;
        if let Some(schema) = schema
            && schema.len() != header.field_count as usize
        {
            return Err(Error::SchemaValidation(format!(
                "WDC5 schema has {} fields, header declares {}",
                schema.len(),
                header.field_count
            )));
        }
        let mut cursor = WDC5_HEADER_SIZE;
        let section_bytes = usize::try_from(header.section_count)
            .unwrap_or(usize::MAX)
            .checked_mul(WDC5_SECTION_HEADER_SIZE)
            .ok_or_else(|| Error::InvalidHeader("WDC5 section table overflow".to_string()))?;
        if bytes.len() < cursor + section_bytes {
            return Err(Error::InvalidHeader(
                "WDC5 section headers exceed file size".to_string(),
            ));
        }
        let mut sections = Vec::with_capacity(header.section_count as usize);
        for _ in 0..header.section_count {
            sections.push(Wdc5SectionHeader::parse(
                &bytes[cursor..cursor + WDC5_SECTION_HEADER_SIZE],
            )?);
            cursor += WDC5_SECTION_HEADER_SIZE;
        }

        let field_bytes = usize::try_from(header.field_count)
            .unwrap_or(usize::MAX)
            .checked_mul(WDC5_FIELD_ENTRY_SIZE)
            .ok_or_else(|| Error::InvalidHeader("WDC5 field table overflow".to_string()))?;
        if bytes.len() < cursor + field_bytes {
            return Err(Error::InvalidHeader(
                "WDC5 field entries exceed file size".to_string(),
            ));
        }
        let mut fields = Vec::with_capacity(header.field_count as usize);
        for _ in 0..header.field_count {
            let unused_bits = i16::from_le_bytes([bytes[cursor], bytes[cursor + 1]]);
            let offset = u16::from_le_bytes([bytes[cursor + 2], bytes[cursor + 3]]);
            fields.push(Wdc5FieldEntry {
                unused_bits,
                offset,
            });
            cursor += WDC5_FIELD_ENTRY_SIZE;
        }

        let column_meta_size = header.column_meta_size as usize;
        if !column_meta_size.is_multiple_of(WDC5_COLUMN_META_SIZE) {
            return Err(Error::InvalidHeader(format!(
                "WDC5 column metadata size {column_meta_size} is not a multiple of {WDC5_COLUMN_META_SIZE}"
            )));
        }
        let column_count = column_meta_size / WDC5_COLUMN_META_SIZE;
        if column_count < fields.len() {
            return Err(Error::InvalidHeader(format!(
                "WDC5 has {column_count} column entries for {} fields",
                fields.len()
            )));
        }
        if bytes.len() < cursor + column_meta_size {
            return Err(Error::InvalidHeader(
                "WDC5 column metadata exceeds file size".to_string(),
            ));
        }
        let mut columns = Vec::with_capacity(column_count);
        for index in 0..column_count {
            let start = cursor + index * WDC5_COLUMN_META_SIZE;
            columns.push(Wdc5ColumnMeta::parse(
                &bytes[start..start + WDC5_COLUMN_META_SIZE],
            )?);
        }
        cursor += column_meta_size;

        let mut pallet_values = vec![Vec::new(); column_count];
        let mut pallet_array_values = vec![Vec::new(); column_count];
        let mut common_values = vec![HashMap::new(); column_count];
        let mut pallet_bytes_total = 0usize;
        for (index, column) in columns.iter().enumerate() {
            if column.compression != Wdc5ColumnCompression::Pallet {
                continue;
            }
            let size = column.additional_data_size as usize;
            if !size.is_multiple_of(4) || bytes.len() < cursor + size {
                return Err(Error::InvalidHeader(format!(
                    "WDC5 pallet data for column {index} is invalid or truncated"
                )));
            }
            pallet_values[index] = (0..size / 4)
                .map(|word| read_u32(bytes, cursor + word * 4))
                .collect::<Result<Vec<_>>>()?;
            pallet_bytes_total += size;
            cursor += size;
        }
        for (index, column) in columns.iter().enumerate() {
            if column.compression != Wdc5ColumnCompression::PalletArray {
                continue;
            }
            let size = column.additional_data_size as usize;
            if !size.is_multiple_of(4) || bytes.len() < cursor + size {
                return Err(Error::InvalidHeader(format!(
                    "WDC5 pallet-array data for column {index} is invalid or truncated"
                )));
            }
            pallet_array_values[index] = (0..size / 4)
                .map(|word| read_u32(bytes, cursor + word * 4))
                .collect::<Result<Vec<_>>>()?;
            pallet_bytes_total += size;
            cursor += size;
        }
        if pallet_bytes_total != header.pallet_data_size as usize {
            return Err(Error::InvalidHeader(format!(
                "WDC5 pallet data size mismatch: header {}, parsed {pallet_bytes_total}",
                header.pallet_data_size
            )));
        }
        let mut common_bytes_total = 0usize;
        for (index, column) in columns.iter().enumerate() {
            if column.compression != Wdc5ColumnCompression::CommonData {
                continue;
            }
            let size = column.additional_data_size as usize;
            if !size.is_multiple_of(8) || bytes.len() < cursor + size {
                return Err(Error::InvalidHeader(format!(
                    "WDC5 common data for column {index} is invalid or truncated"
                )));
            }
            for entry in 0..size / 8 {
                let record_id = read_u32(bytes, cursor + entry * 8)?;
                let value = read_u32(bytes, cursor + entry * 8 + 4)?;
                common_values[index].insert(record_id, value);
            }
            common_bytes_total += size;
            cursor += size;
        }
        if common_bytes_total != header.common_data_size as usize {
            return Err(Error::InvalidHeader(format!(
                "WDC5 common data size mismatch: header {}, parsed {common_bytes_total}",
                header.common_data_size
            )));
        }

        let mut encrypted_section_ids = Vec::with_capacity(sections.len());
        for (section_index, section) in sections.iter().enumerate() {
            if section.tact_id == 0 {
                encrypted_section_ids.push(None);
                continue;
            }
            let count = read_u32(bytes, cursor)? as usize;
            cursor = cursor
                .checked_add(4 + count.saturating_mul(4))
                .ok_or_else(|| {
                    Error::InvalidHeader("WDC5 encrypted section overflow".to_string())
                })?;
            if cursor > bytes.len() {
                return Err(Error::InvalidHeader(format!(
                    "WDC5 encrypted section list for section {section_index} exceeds file size"
                )));
            }
            let start = cursor - count * 4;
            let ids = (0..count)
                .map(|index| read_u32(bytes, start + index * 4))
                .collect::<Result<Vec<_>>>()?;
            encrypted_section_ids.push(Some(ids));
        }

        let mut records = Vec::with_capacity(header.record_count as usize);
        let mut inline_ids = Vec::with_capacity(header.record_count as usize);
        let mut non_inline_ids = Vec::new();
        let mut string_table = Vec::with_capacity(header.string_table_size as usize);
        let mut copy_table = Vec::new();
        let mut skipped_section_payloads = Vec::with_capacity(sections.len());
        let mut relationships = Vec::with_capacity(sections.len());
        let mut skipped_record_count = 0usize;
        let mut record_blob_offsets = Vec::new();
        let mut original_record_index = 0usize;
        if header.has_offset_map() {
            for (section_index, section) in sections.iter().enumerate() {
                relationships.push(None);
                let catalog_start = section.offset_records_end as usize;
                if catalog_start > bytes.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 offset-map catalog offset exceeds file size".to_string(),
                    ));
                }
                let record_region_start = section.file_offset as usize;
                if record_region_start > catalog_start {
                    return Err(Error::InvalidHeader(
                        "WDC5 offset-map variable record region is inverted".to_string(),
                    ));
                }
                let count = section.offset_map_id_count as usize;
                let copy_count = section.copy_table_count as usize;
                let catalog_bytes = count
                    .checked_mul(4)
                    .and_then(|ids| {
                        copy_count
                            .checked_mul(8)
                            .and_then(|copies| ids.checked_add(copies))
                    })
                    .and_then(|header_part| {
                        count
                            .checked_mul(6)
                            .and_then(|entries| header_part.checked_add(entries))
                    })
                    .ok_or_else(|| {
                        Error::InvalidHeader("WDC5 offset-map catalog overflow".to_string())
                    })?;
                let catalog_end = catalog_start.checked_add(catalog_bytes).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 offset-map catalog overflow".to_string())
                })?;
                if catalog_end > bytes.len() {
                    return Err(Error::InvalidHeader(format!(
                        "WDC5 offset-map catalog for section {section_index} exceeds file size"
                    )));
                }
                let skipped = section.tact_id != 0
                    && bytes[record_region_start..catalog_start]
                        .iter()
                        .all(|&byte| byte == 0);
                if skipped {
                    skipped_section_payloads
                        .push(Some(bytes[record_region_start..catalog_end].to_vec()));
                    skipped_record_count =
                        skipped_record_count.checked_add(count).ok_or_else(|| {
                            Error::InvalidHeader("WDC5 skipped record count overflow".to_string())
                        })?;
                    continue;
                }
                skipped_section_payloads.push(None);
                let mut catalog_cursor = catalog_start;
                let mut catalog_ids = Vec::with_capacity(count);
                for _ in 0..count {
                    catalog_ids.push(read_u32(bytes, catalog_cursor)?);
                    catalog_cursor += 4;
                }
                for _ in 0..section.copy_table_count {
                    let new_id = read_u32(bytes, catalog_cursor)?;
                    let source_id = read_u32(bytes, catalog_cursor + 4)?;
                    copy_table.push((new_id, source_id));
                    catalog_cursor += 8;
                }
                for id in catalog_ids {
                    let record_offset = read_u32(bytes, catalog_cursor)? as usize;
                    let record_size = read_u16(bytes, catalog_cursor + 4)? as usize;
                    catalog_cursor += 6;
                    if record_offset < record_region_start
                        || record_offset
                            .checked_add(record_size)
                            .is_none_or(|record_end| record_end > catalog_start)
                    {
                        return Err(Error::InvalidHeader(format!(
                            "WDC5 offset-map record {id} exceeds variable record region"
                        )));
                    }
                    records.push(bytes[record_offset..record_offset + record_size].to_vec());
                    inline_ids.push(None);
                    non_inline_ids.push(id);
                }
            }
        } else {
            for section in &sections {
                let record_bytes = usize::try_from(section.record_count)
                    .unwrap_or(usize::MAX)
                    .checked_mul(header.record_size as usize)
                    .ok_or_else(|| {
                        Error::InvalidHeader("WDC5 section record overflow".to_string())
                    })?;
                let start = section.file_offset as usize;
                let record_end = start.checked_add(record_bytes).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 section record overflow".to_string())
                })?;
                if record_end > bytes.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 section records exceed file size".to_string(),
                    ));
                }
                let string_size = section.string_table_size as usize;
                let string_start = record_end;
                let string_end = string_start.checked_add(string_size).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 section string table overflow".to_string())
                })?;
                if string_end > bytes.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 section string table exceeds file size".to_string(),
                    ));
                }
                let id_size = section.id_table_size as usize;
                if !id_size.is_multiple_of(4) {
                    return Err(Error::InvalidHeader(
                        "WDC5 section ID table is invalid or truncated".to_string(),
                    ));
                }
                let id_end = string_end.checked_add(id_size).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 section ID table overflow".to_string())
                })?;
                if id_end > bytes.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 section ID table is invalid or truncated".to_string(),
                    ));
                }
                let copy_bytes =
                    section.copy_table_count.checked_mul(8).ok_or_else(|| {
                        Error::InvalidHeader("WDC5 copy table overflow".to_string())
                    })? as usize;
                let rel_size = section.parent_lookup_data_size as usize;
                let section_end = id_end
                    .checked_add(copy_bytes)
                    .and_then(|value| value.checked_add(rel_size))
                    .ok_or_else(|| {
                        Error::InvalidHeader("WDC5 section tail overflow".to_string())
                    })?;
                if section_end > bytes.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 section copy/relationship table exceeds file size".to_string(),
                    ));
                }
                let skipped =
                    section.tact_id != 0 && bytes[start..record_end].iter().all(|&byte| byte == 0);
                if skipped {
                    skipped_section_payloads.push(Some(bytes[start..section_end].to_vec()));
                    relationships.push(None);
                    skipped_record_count = skipped_record_count
                        .checked_add(section.record_count as usize)
                        .ok_or_else(|| {
                            Error::InvalidHeader("WDC5 skipped record count overflow".to_string())
                        })?;
                    original_record_index = original_record_index
                        .checked_add(section.record_count as usize)
                        .ok_or_else(|| {
                            Error::InvalidHeader("WDC5 record index overflow".to_string())
                        })?;
                    string_table.extend_from_slice(&bytes[string_start..string_end]);
                    continue;
                }
                skipped_section_payloads.push(None);
                for record in 0..section.record_count as usize {
                    let record_start = start + record * header.record_size as usize;
                    let blob_offset = original_record_index
                        .checked_mul(header.record_size as usize)
                        .ok_or_else(|| {
                            Error::InvalidHeader("WDC5 record blob offset overflow".to_string())
                        })?;
                    record_blob_offsets.push(blob_offset);
                    original_record_index =
                        original_record_index.checked_add(1).ok_or_else(|| {
                            Error::InvalidHeader("WDC5 record index overflow".to_string())
                        })?;
                    records.push(
                        bytes[record_start..record_start + header.record_size as usize].to_vec(),
                    );
                    inline_ids.push(None);
                }
                string_table.extend_from_slice(&bytes[string_start..string_end]);
                for word in 0..id_size / 4 {
                    non_inline_ids.push(read_u32(bytes, string_end + word * 4)?);
                }
                let mut section_cursor = id_end;
                for _ in 0..section.copy_table_count {
                    let new_id = read_u32(bytes, section_cursor)?;
                    let source_id = read_u32(bytes, section_cursor + 4)?;
                    copy_table.push((new_id, source_id));
                    section_cursor += 8;
                }
                let relationship = if rel_size > 0 {
                    Some(Wdc5RelationshipBlock::parse(
                        &bytes[section_cursor..section_cursor + rel_size],
                    )?)
                } else {
                    None
                };
                relationships.push(relationship);
            }
        }
        let total_record_count = records
            .len()
            .checked_add(skipped_record_count)
            .ok_or_else(|| Error::InvalidHeader("WDC5 record count overflow".to_string()))?;
        if total_record_count != header.record_count as usize {
            return Err(Error::InvalidHeader(format!(
                "WDC5 record count mismatch: header {}, sections {total_record_count} ({skipped_record_count} skipped)",
                header.record_count
            )));
        }
        if string_table.len() != header.string_table_size as usize {
            return Err(Error::InvalidHeader(format!(
                "WDC5 string table size mismatch: header {}, sections {}",
                header.string_table_size,
                string_table.len()
            )));
        }
        let encrypted_sections = sections
            .iter()
            .enumerate()
            .filter_map(|(section_index, section)| {
                if section.tact_id == 0 {
                    return None;
                }
                let state = if skipped_section_payloads
                    .get(section_index)
                    .is_some_and(Option::is_some)
                {
                    Wdc5EncryptedSectionState::ZeroFilled
                } else {
                    Wdc5EncryptedSectionState::Readable
                };
                Some(Wdc5EncryptedSection {
                    section_index,
                    tact_id: section.tact_id,
                    record_count: section.record_count,
                    encrypted_ids: encrypted_section_ids[section_index]
                        .clone()
                        .unwrap_or_default(),
                    state,
                })
            })
            .collect();
        let sparse_record_offsets = if header.has_offset_map() {
            let mut per_record = Vec::with_capacity(records.len());
            for record in &records {
                per_record.push(sparse_offsets_for_record(
                    record, schema, &columns, &fields,
                )?);
            }
            per_record
        } else {
            Vec::new()
        };

        let mut table = Self {
            header,
            sections,
            fields,
            columns,
            pallet_values,
            pallet_array_values,
            common_values,
            records,
            inline_ids,
            non_inline_ids,
            string_table,
            copy_table,
            sparse_record_offsets,
            field_schema: schema.map(ToOwned::to_owned),
            encrypted_section_ids,
            encrypted_sections,
            skipped_section_payloads,
            skipped_record_count,
            record_blob_offsets,
            relationships,
            relation_parents: Vec::new(),
        };
        if table.header.has_inline_index_field() {
            let index_field = table.header.index_field as usize;
            for record_index in 0..table.records.len() {
                let id = table.read_u32(record_index, index_field, 0)?;
                table.inline_ids[record_index] = Some(id);
            }
        }
        let mut relation_parents = vec![None; table.records.len()];
        let mut record_cursor = 0usize;
        for (section_index, section) in table.sections.iter().enumerate() {
            if table
                .skipped_section_payloads
                .get(section_index)
                .is_some_and(Option::is_some)
            {
                continue;
            }
            let start = record_cursor;
            record_cursor = record_cursor
                .checked_add(section.record_count as usize)
                .ok_or_else(|| Error::InvalidHeader("WDC5 record index overflow".to_string()))?;
            let Some(block) = table
                .relationships
                .get(section_index)
                .and_then(Option::as_ref)
            else {
                continue;
            };
            if (table.header.flags & 0x0002) == 0 {
                for &(parent, key) in &block.pairs {
                    let ordinal = key as usize;
                    if ordinal < section.record_count as usize {
                        relation_parents[start + ordinal] = Some(parent);
                    }
                }
            } else {
                let mut ids = HashMap::with_capacity(section.record_count as usize);
                for record_index in start..start + section.record_count as usize {
                    if let Ok(id) = table.record_id(record_index) {
                        ids.insert(id, record_index);
                    }
                }
                for &(parent, key) in &block.pairs {
                    if let Some(&record_index) = ids.get(&key) {
                        relation_parents[record_index] = Some(parent);
                    }
                }
            }
        }
        table.relation_parents = relation_parents;
        Ok(table)
    }

    /// Parse a WDC5 table from a reader.
    ///
    /// # Errors
    ///
    /// Returns I/O or parse errors from [`Self::parse_bytes`].
    pub fn parse<R: Read>(mut reader: R) -> Result<Self> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        Self::parse_bytes(&bytes)
    }

    /// Table header.
    pub const fn header(&self) -> &Wdc5Header {
        &self.header
    }

    /// Section headers.
    pub fn sections(&self) -> &[Wdc5SectionHeader] {
        &self.sections
    }

    /// Field entries.
    pub fn fields(&self) -> &[Wdc5FieldEntry] {
        &self.fields
    }

    /// Column metadata entries.
    pub fn columns(&self) -> &[Wdc5ColumnMeta] {
        &self.columns
    }

    /// Number of readable records (zero-filled encrypted rows are skipped).
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// TACT key-flagged sections with their decryption/write status.
    pub fn encrypted_sections(&self) -> &[Wdc5EncryptedSection] {
        &self.encrypted_sections
    }

    /// Encrypted record IDs in section order, preserved for serialization.
    pub fn encrypted_section_ids(&self) -> &[Option<Vec<u32>>] {
        &self.encrypted_section_ids
    }

    /// Number of rows skipped because their key-flagged section was zero-filled.
    pub fn skipped_record_count(&self) -> usize {
        self.skipped_record_count
    }

    /// Return one record's stable row ID.
    ///
    /// # Errors
    ///
    /// Returns [`Error::OutOfBounds`] for an invalid record index.
    pub fn record_id(&self, record_index: usize) -> Result<u32> {
        if record_index >= self.records.len() {
            return Err(Error::OutOfBounds(format!(
                "WDC5 record {record_index} exceeds {} records",
                self.records.len()
            )));
        }
        if self.header.has_inline_index_field() {
            self.inline_ids
                .get(record_index)
                .and_then(|value| *value)
                .ok_or_else(|| Error::InvalidRecord("WDC5 inline record ID missing".to_string()))
        } else {
            self.non_inline_ids
                .get(record_index)
                .copied()
                .ok_or_else(|| {
                    Error::OutOfBounds(format!(
                        "WDC5 non-inline ID table has no entry for record {record_index}"
                    ))
                })
        }
    }

    /// Read an unsigned 8-bit field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_u8(&self, record: usize, field: usize, array_index: usize) -> Result<u8> {
        Ok(self.read_raw(record, field, array_index, 1)? as u8)
    }

    /// Read an unsigned 16-bit field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_u16(&self, record: usize, field: usize, array_index: usize) -> Result<u16> {
        Ok(self.read_raw(record, field, array_index, 2)? as u16)
    }

    /// Read an unsigned 32-bit field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_u32(&self, record: usize, field: usize, array_index: usize) -> Result<u32> {
        Ok(self.read_raw(record, field, array_index, 4)? as u32)
    }

    /// Read a signed 32-bit field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_i32(&self, record: usize, field: usize, array_index: usize) -> Result<i32> {
        Ok(self.read_raw(record, field, array_index, 4)? as i32)
    }

    /// Read an unsigned 64-bit field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_u64(&self, record: usize, field: usize, array_index: usize) -> Result<u64> {
        self.read_raw(record, field, array_index, 8)
    }

    /// Read a 32-bit float field value.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_f32(&self, record: usize, field: usize, array_index: usize) -> Result<f32> {
        let bits = self.read_raw(record, field, array_index, 4)? as u32;
        Ok(f32::from_bits(bits))
    }

    /// Read a fixed-width none-compressed field as raw bytes.
    ///
    /// Used for wide inline values such as 16-byte `TactKey` keys.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_field_bytes(&self, record: usize, field: usize) -> Result<Vec<u8>> {
        let record_bytes = self.records.get(record).ok_or_else(|| {
            Error::OutOfBounds(format!(
                "WDC5 record {record} exceeds {} records",
                self.records.len()
            ))
        })?;
        let column = self.columns.get(field).ok_or_else(|| {
            Error::OutOfBounds(format!(
                "WDC5 field {field} exceeds {} columns",
                self.columns.len()
            ))
        })?;
        if column.compression != Wdc5ColumnCompression::None {
            return Err(Error::InvalidRecord(format!(
                "WDC5 field {field} is not a fixed-width none-compressed field"
            )));
        }
        if column.bit_size == 0 {
            return Err(Error::InvalidRecord(format!(
                "WDC5 field {field} has zero bit size"
            )));
        }
        let byte_len = usize::from(column.bit_size).div_ceil(8);
        let offset = usize::from(column.bit_offset / 8);
        let end = offset
            .checked_add(byte_len)
            .ok_or_else(|| Error::OutOfBounds("WDC5 field byte range overflow".to_string()))?;
        if end > record_bytes.len() {
            return Err(Error::OutOfBounds(format!(
                "WDC5 field {field} bytes {offset}..{end} exceed record size {}",
                record_bytes.len()
            )));
        }
        Ok(record_bytes[offset..end].to_vec())
    }

    /// Read a C string referenced by a string field.
    ///
    /// WDC2+ string values are relative offsets from the field location to
    /// the flattened record/string blob.
    ///
    /// # Errors
    ///
    /// Returns parse or bounds errors.
    pub fn read_string(
        &self,
        record: usize,
        field: usize,
        array_index: usize,
    ) -> Result<Option<String>> {
        if self.header.has_offset_map() {
            let schema = self.field_schema.as_ref().ok_or_else(|| {
                Error::InvalidRecord(
                    "WDC5 sparse inline string fields require a schema-aware reader".to_string(),
                )
            })?;
            let spec = schema.get(field).ok_or_else(|| {
                Error::OutOfBounds(format!("WDC5 schema field {field} out of range"))
            })?;
            if spec.field_type != Wdc5FieldType::String {
                return Err(Error::InvalidRecord(format!(
                    "WDC5 field {field} is not a string in the supplied schema"
                )));
            }
            let record_bytes = self
                .records
                .get(record)
                .ok_or_else(|| Error::OutOfBounds(format!("WDC5 record {record} out of range")))?;
            let offsets = self.sparse_record_offsets.get(record).ok_or_else(|| {
                Error::OutOfBounds(format!("WDC5 sparse offsets missing for record {record}"))
            })?;
            let mut offset = offsets.get(field).copied().ok_or_else(|| {
                Error::OutOfBounds(format!("WDC5 sparse field {field} out of range"))
            })?;
            for _ in 0..array_index {
                let remaining = record_bytes.get(offset..).ok_or_else(|| {
                    Error::OutOfBounds("WDC5 sparse string offset out of range".to_string())
                })?;
                let Some(end) = remaining.iter().position(|byte| *byte == 0) else {
                    return Err(Error::InvalidStringBlock(format!(
                        "WDC5 sparse string field {field} is not NUL-terminated"
                    )));
                };
                offset += end + 1;
            }
            let remaining = record_bytes.get(offset..).ok_or_else(|| {
                Error::OutOfBounds("WDC5 sparse string offset out of range".to_string())
            })?;
            let Some(end) = remaining.iter().position(|byte| *byte == 0) else {
                return Err(Error::InvalidStringBlock(format!(
                    "WDC5 sparse string field {field} is not NUL-terminated"
                )));
            };
            return Ok(Some(
                String::from_utf8_lossy(&remaining[..end]).into_owned(),
            ));
        }
        let raw = self.read_u32(record, field, array_index)?;
        if raw == 0 {
            return Ok(None);
        }
        let column = self
            .columns
            .get(field)
            .ok_or_else(|| Error::OutOfBounds(format!("WDC5 field {field} out of range")))?;
        let field_offset = usize::from(column.bit_offset / 8) + 4 * array_index;
        let record_blob = self
            .record_blob_offsets
            .get(record)
            .copied()
            .or_else(|| record.checked_mul(self.header.record_size as usize))
            .ok_or_else(|| Error::OutOfBounds("WDC5 record blob offset overflow".to_string()))?;
        let field_absolute = record_blob
            .checked_add(field_offset)
            .ok_or_else(|| Error::OutOfBounds("WDC5 string field offset overflow".to_string()))?;
        let records_size = (self.header.record_count as usize)
            .checked_mul(self.header.record_size as usize)
            .ok_or_else(|| Error::OutOfBounds("WDC5 record blob size overflow".to_string()))?;
        let target = field_absolute
            .checked_add(raw as usize)
            .ok_or_else(|| Error::OutOfBounds("WDC5 string reference overflow".to_string()))?;
        let string_offset = target.checked_sub(records_size).ok_or_else(|| {
            Error::OutOfBounds(format!(
                "WDC5 string reference {target} precedes string table at {records_size}"
            ))
        })?;
        if string_offset >= self.string_table.len() {
            return Err(Error::OutOfBounds(format!(
                "WDC5 string offset {string_offset} exceeds string table {} bytes",
                self.string_table.len()
            )));
        }
        let bytes = &self.string_table[string_offset..];
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        Ok(Some(String::from_utf8_lossy(&bytes[..end]).into_owned()))
    }

    /// Copy table entries `(new_row_id, source_row_id)` if present.
    pub fn copy_table(&self) -> &[(u32, u32)] {
        &self.copy_table
    }

    /// Relationship block for a section, if present.
    pub fn relationship(&self, section_index: usize) -> Option<&Wdc5RelationshipBlock> {
        self.relationships
            .get(section_index)
            .and_then(Option::as_ref)
    }

    /// Relationship parent value for a physical record, if the table has a
    /// relationship column and a block entry for that record.
    pub fn relation_parent(&self, record_index: usize) -> Option<u32> {
        self.relation_parents.get(record_index).copied().flatten()
    }

    /// Resolve copy-table entries to their terminal physical record index.
    ///
    /// Returns `(new_id, physical_record_index)` in copy-table order.
    /// Copy chains are followed up to depth 64. Cycles or missing sources are
    /// rejected so callers never silently decode a missing row.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidRecord`] for unresolved sources or cycles.
    pub fn copy_resolved_rows(&self) -> Result<Vec<(u32, usize)>> {
        let mut physical = HashMap::with_capacity(self.records.len());
        for record_index in 0..self.records.len() {
            let id = self.record_id(record_index)?;
            physical.entry(id).or_insert(record_index);
        }
        let mut copies = HashMap::with_capacity(self.copy_table.len());
        for &(new_id, source_id) in &self.copy_table {
            copies.insert(new_id, source_id);
        }
        let mut resolved = Vec::with_capacity(self.copy_table.len());
        for &(new_id, _) in &self.copy_table {
            let mut visited = Vec::new();
            let mut current = new_id;
            let mut depth = 0usize;
            loop {
                if let Some(&record_index) = physical.get(&current) {
                    resolved.push((new_id, record_index));
                    break;
                }
                if visited.contains(&current) || depth >= 64 {
                    return Err(Error::InvalidRecord(format!(
                        "WDC5 copy table cycle or depth limit at ID {new_id}"
                    )));
                }
                visited.push(current);
                let Some(&source) = copies.get(&current) else {
                    return Err(Error::InvalidRecord(format!(
                        "WDC5 copy table source {current} for ID {new_id} is missing"
                    )));
                };
                current = source;
                depth += 1;
            }
        }
        Ok(resolved)
    }

    /// Serialize this table back to WDC5 bytes.
    ///
    /// Regular sections preserve fixed records, per-section string tables,
    /// ID tables, and copy tables. Sparse sections write variable records,
    /// catalog IDs, copy entries, and `(offset, size)` catalog entries.
    ///
    /// # Errors
    ///
    /// Returns an error when section/record counts are inconsistent or a
    /// parsed table cannot be represented (for example a non-empty sparse
    /// string table).
    #[allow(clippy::too_many_lines)]
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut pallet_bytes = Vec::new();
        let mut pallet_array_bytes = Vec::new();
        let mut common_bytes = Vec::new();
        for (index, column) in self.columns.iter().enumerate() {
            if column.compression == Wdc5ColumnCompression::Pallet {
                for value in self.pallet_values.get(index).into_iter().flatten() {
                    pallet_bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        for (index, column) in self.columns.iter().enumerate() {
            if column.compression == Wdc5ColumnCompression::PalletArray {
                for value in self.pallet_array_values.get(index).into_iter().flatten() {
                    pallet_array_bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        for (index, column) in self.columns.iter().enumerate() {
            if column.compression != Wdc5ColumnCompression::CommonData {
                continue;
            }
            let mut entries: Vec<(u32, u32)> = self
                .common_values
                .get(index)
                .map(|values| values.iter().map(|(id, value)| (*id, *value)).collect())
                .unwrap_or_default();
            entries.sort_unstable_by_key(|(id, _)| *id);
            for (record_id, value) in entries {
                common_bytes.extend_from_slice(&record_id.to_le_bytes());
                common_bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let mut encrypted_bytes = Vec::new();
        for (section_index, section) in self.sections.iter().enumerate() {
            if section.tact_id != 0 {
                let ids = self
                    .encrypted_section_ids
                    .get(section_index)
                    .and_then(Option::as_deref)
                    .unwrap_or(&[]);
                encrypted_bytes.extend_from_slice(&(ids.len() as u32).to_le_bytes());
                for id in ids {
                    encrypted_bytes.extend_from_slice(&id.to_le_bytes());
                }
            }
        }
        let pallet_total = pallet_bytes.len() + pallet_array_bytes.len();
        if self.header.has_offset_map() && !self.string_table.is_empty() {
            return Err(Error::InvalidHeader(
                "WDC5 sparse writer does not support non-empty string tables".to_string(),
            ));
        }
        let metadata_len = WDC5_HEADER_SIZE
            + self.sections.len() * WDC5_SECTION_HEADER_SIZE
            + self.fields.len() * WDC5_FIELD_ENTRY_SIZE
            + self.columns.len() * WDC5_COLUMN_META_SIZE
            + pallet_total
            + common_bytes.len()
            + encrypted_bytes.len();
        let mut sections = self.sections.clone();
        let mut section_datas: Vec<Vec<u8>> = Vec::with_capacity(sections.len());
        let mut record_cursor = 0usize;
        let mut string_cursor = 0usize;
        let mut id_cursor = 0usize;
        let mut copy_cursor = 0usize;
        let mut file_cursor = metadata_len;
        for (section_index, section) in sections.iter_mut().enumerate() {
            let mut data = Vec::new();
            let skipped_payload = self
                .skipped_section_payloads
                .get(section_index)
                .and_then(Option::as_deref);
            if self.header.has_offset_map() {
                if let Some(payload) = skipped_payload {
                    let old_record_region_len = section
                        .offset_records_end
                        .checked_sub(section.file_offset)
                        .ok_or_else(|| {
                            Error::InvalidHeader(
                                "WDC5 skipped sparse section has inverted offsets".to_string(),
                            )
                        })? as usize;
                    if old_record_region_len > payload.len() {
                        return Err(Error::InvalidHeader(
                            "WDC5 skipped sparse payload is shorter than its record region"
                                .to_string(),
                        ));
                    }
                    let new_offset = u32::try_from(file_cursor).map_err(|_| {
                        Error::InvalidHeader("WDC5 section file offset overflows u32".to_string())
                    })?;
                    let new_catalog = file_cursor
                        .checked_add(old_record_region_len)
                        .and_then(|value| u32::try_from(value).ok())
                        .ok_or_else(|| {
                            Error::InvalidHeader(
                                "WDC5 skipped sparse catalog offset overflows u32".to_string(),
                            )
                        })?;
                    section.file_offset = new_offset;
                    section.offset_records_end = new_catalog;
                    data.extend_from_slice(payload);
                } else {
                    section.file_offset = u32::try_from(file_cursor).map_err(|_| {
                        Error::InvalidHeader("WDC5 section file offset overflows u32".to_string())
                    })?;
                    let count = section.offset_map_id_count as usize;
                    let record_end = record_cursor.checked_add(count).ok_or_else(|| {
                        Error::InvalidHeader("WDC5 sparse record count overflow".to_string())
                    })?;
                    if record_end > self.records.len() {
                        return Err(Error::InvalidHeader(format!(
                            "WDC5 sparse section needs {count} records at {record_cursor}, only {} available",
                            self.records.len()
                        )));
                    }
                    let records = &self.records[record_cursor..record_end];
                    record_cursor = record_end;
                    let mut catalog_entries = Vec::with_capacity(count);
                    for record in records {
                        let record_offset =
                            file_cursor.checked_add(data.len()).ok_or_else(|| {
                                Error::InvalidHeader("WDC5 record offset overflow".to_string())
                            })?;
                        let record_offset_u32 = u32::try_from(record_offset).map_err(|_| {
                            Error::InvalidHeader("WDC5 record offset overflows u32".to_string())
                        })?;
                        let record_size = u16::try_from(record.len()).map_err(|_| {
                            Error::InvalidHeader(
                                "WDC5 sparse record size overflows u16".to_string(),
                            )
                        })?;
                        data.extend_from_slice(record);
                        catalog_entries.push((record_offset_u32, record_size));
                    }
                    let catalog_offset = file_cursor.checked_add(data.len()).ok_or_else(|| {
                        Error::InvalidHeader("WDC5 catalog offset overflow".to_string())
                    })?;
                    section.offset_records_end = u32::try_from(catalog_offset).map_err(|_| {
                        Error::InvalidHeader("WDC5 catalog offset overflows u32".to_string())
                    })?;
                    let id_end = id_cursor.checked_add(count).ok_or_else(|| {
                        Error::InvalidHeader("WDC5 catalog ID count overflow".to_string())
                    })?;
                    if id_end > self.non_inline_ids.len() {
                        return Err(Error::InvalidHeader(format!(
                            "WDC5 sparse section needs {count} catalog IDs at {id_cursor}"
                        )));
                    }
                    for id in &self.non_inline_ids[id_cursor..id_end] {
                        data.extend_from_slice(&id.to_le_bytes());
                    }
                    id_cursor = id_end;
                    let copy_count = section.copy_table_count as usize;
                    let copy_end = copy_cursor.checked_add(copy_count).ok_or_else(|| {
                        Error::InvalidHeader("WDC5 copy table count overflow".to_string())
                    })?;
                    if copy_end > self.copy_table.len() {
                        return Err(Error::InvalidHeader(
                            "WDC5 copy table is shorter than section counts".to_string(),
                        ));
                    }
                    for (new_id, source_id) in &self.copy_table[copy_cursor..copy_end] {
                        data.extend_from_slice(&new_id.to_le_bytes());
                        data.extend_from_slice(&source_id.to_le_bytes());
                    }
                    copy_cursor = copy_end;
                    for (offset, size) in catalog_entries {
                        data.extend_from_slice(&offset.to_le_bytes());
                        data.extend_from_slice(&size.to_le_bytes());
                    }
                }
            } else if let Some(payload) = skipped_payload {
                let record_bytes = usize::try_from(section.record_count)
                    .unwrap_or(usize::MAX)
                    .checked_mul(self.header.record_size as usize)
                    .ok_or_else(|| {
                        Error::InvalidHeader("WDC5 section record overflow".to_string())
                    })?;
                let string_size = section.string_table_size as usize;
                let expected_len = record_bytes
                    .checked_add(string_size)
                    .and_then(|len| len.checked_add(section.id_table_size as usize))
                    .and_then(|len| {
                        section
                            .copy_table_count
                            .checked_mul(8)
                            .and_then(|copies| len.checked_add(copies as usize))
                    })
                    .and_then(|len| len.checked_add(section.parent_lookup_data_size as usize))
                    .ok_or_else(|| {
                        Error::InvalidHeader("WDC5 skipped section size overflow".to_string())
                    })?;
                if payload.len() != expected_len {
                    return Err(Error::InvalidHeader(format!(
                        "WDC5 skipped section payload is {} bytes, expected {expected_len}",
                        payload.len()
                    )));
                }
                let tail_start = record_bytes + string_size;
                let string_end = string_cursor.checked_add(string_size).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 string table size overflow".to_string())
                })?;
                if string_end > self.string_table.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 string table is shorter than section sizes".to_string(),
                    ));
                }
                section.file_offset = u32::try_from(file_cursor).map_err(|_| {
                    Error::InvalidHeader("WDC5 section file offset overflows u32".to_string())
                })?;
                data.extend_from_slice(&payload[..record_bytes]);
                data.extend_from_slice(&self.string_table[string_cursor..string_end]);
                data.extend_from_slice(&payload[tail_start..]);
                string_cursor = string_end;
            } else {
                section.file_offset = u32::try_from(file_cursor).map_err(|_| {
                    Error::InvalidHeader("WDC5 section file offset overflows u32".to_string())
                })?;
                let count = section.record_count as usize;
                let record_end = record_cursor.checked_add(count).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 record count overflow".to_string())
                })?;
                if record_end > self.records.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 section record count exceeds parsed records".to_string(),
                    ));
                }
                for record in &self.records[record_cursor..record_end] {
                    if record.len() != self.header.record_size as usize {
                        return Err(Error::InvalidHeader(format!(
                            "WDC5 regular record length {} differs from header record size {}",
                            record.len(),
                            self.header.record_size
                        )));
                    }
                    data.extend_from_slice(record);
                }
                record_cursor = record_end;
                let string_size = section.string_table_size as usize;
                let string_end = string_cursor.checked_add(string_size).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 string table size overflow".to_string())
                })?;
                if string_end > self.string_table.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 string table is shorter than section sizes".to_string(),
                    ));
                }
                data.extend_from_slice(&self.string_table[string_cursor..string_end]);
                string_cursor = string_end;
                let id_count = section.id_table_size as usize / 4;
                let id_end = id_cursor.checked_add(id_count).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 section ID count overflow".to_string())
                })?;
                if id_end > self.non_inline_ids.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 non-inline ID table is shorter than section sizes".to_string(),
                    ));
                }
                for id in &self.non_inline_ids[id_cursor..id_end] {
                    data.extend_from_slice(&id.to_le_bytes());
                }
                id_cursor = id_end;
                let copy_count = section.copy_table_count as usize;
                let copy_end = copy_cursor.checked_add(copy_count).ok_or_else(|| {
                    Error::InvalidHeader("WDC5 copy table count overflow".to_string())
                })?;
                if copy_end > self.copy_table.len() {
                    return Err(Error::InvalidHeader(
                        "WDC5 copy table is shorter than section counts".to_string(),
                    ));
                }
                for (new_id, source_id) in &self.copy_table[copy_cursor..copy_end] {
                    data.extend_from_slice(&new_id.to_le_bytes());
                    data.extend_from_slice(&source_id.to_le_bytes());
                }
                copy_cursor = copy_end;
                let relationship_count = section.parent_lookup_data_size as usize;
                let relationship_result = match self
                    .relationships
                    .get(section_index)
                    .and_then(Option::as_ref)
                {
                    Some(block) => {
                        let bytes = block.to_bytes();
                        if bytes.len() != relationship_count {
                            Err(Error::InvalidHeader(format!(
                                "WDC5 relationship block is {} bytes, section expects {relationship_count}",
                                bytes.len()
                            )))
                        } else {
                            data.extend_from_slice(&bytes);
                            Ok(())
                        }
                    }
                    None if relationship_count == 0 => Ok(()),
                    None => Err(Error::InvalidHeader(
                        "WDC5 section expects a relationship block but none was parsed".to_string(),
                    )),
                };
                relationship_result?;
            }
            file_cursor = file_cursor
                .checked_add(data.len())
                .ok_or_else(|| Error::InvalidHeader("WDC5 file size overflow".to_string()))?;
            section_datas.push(data);
        }
        if record_cursor != self.records.len() {
            return Err(Error::InvalidHeader(format!(
                "WDC5 writer consumed {record_cursor} of {} records",
                self.records.len()
            )));
        }
        let mut header = self.header.clone();
        header.record_count = u32::try_from(self.records.len() + self.skipped_record_count)
            .map_err(|_| Error::InvalidHeader("WDC5 record count overflows u32".to_string()))?;
        header.field_count = u32::try_from(self.fields.len())
            .map_err(|_| Error::InvalidHeader("WDC5 field count overflows u32".to_string()))?;
        header.total_field_count = u32::try_from(self.columns.len())
            .map_err(|_| Error::InvalidHeader("WDC5 column count overflows u32".to_string()))?;
        header.string_table_size = u32::try_from(self.string_table.len()).map_err(|_| {
            Error::InvalidHeader("WDC5 string table size overflows u32".to_string())
        })?;
        header.column_meta_size = u32::try_from(self.columns.len() * WDC5_COLUMN_META_SIZE)
            .map_err(|_| Error::InvalidHeader("WDC5 column metadata overflows u32".to_string()))?;
        header.common_data_size = u32::try_from(common_bytes.len())
            .map_err(|_| Error::InvalidHeader("WDC5 common data overflows u32".to_string()))?;
        header.pallet_data_size = u32::try_from(pallet_total)
            .map_err(|_| Error::InvalidHeader("WDC5 pallet data overflows u32".to_string()))?;
        header.section_count = u32::try_from(sections.len())
            .map_err(|_| Error::InvalidHeader("WDC5 section count overflows u32".to_string()))?;

        let mut out = Vec::with_capacity(file_cursor);
        out.extend_from_slice(&header.magic);
        out.extend_from_slice(&header.version.to_le_bytes());
        out.extend_from_slice(&header.schema);
        for value in [
            header.record_count,
            header.field_count,
            header.record_size,
            header.string_table_size,
            header.table_hash,
            header.layout_hash,
            header.min_id,
            header.max_id,
            header.locale,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&header.flags.to_le_bytes());
        out.extend_from_slice(&header.index_field.to_le_bytes());
        for value in [
            header.total_field_count,
            header.packed_data_offset,
            header.parent_lookup_count,
            header.column_meta_size,
            header.common_data_size,
            header.pallet_data_size,
            header.section_count,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for section in &sections {
            out.extend_from_slice(&section.tact_id.to_le_bytes());
            for value in [
                section.file_offset,
                section.record_count,
                section.string_table_size,
                section.offset_records_end,
                section.id_table_size,
                section.parent_lookup_data_size,
                section.offset_map_id_count,
                section.copy_table_count,
            ] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        for field in &self.fields {
            out.extend_from_slice(&field.unused_bits.to_le_bytes());
            out.extend_from_slice(&field.offset.to_le_bytes());
        }
        for column in &self.columns {
            out.extend_from_slice(&column.bit_offset.to_le_bytes());
            out.extend_from_slice(&column.bit_size.to_le_bytes());
            out.extend_from_slice(&column.additional_data_size.to_le_bytes());
            let compression = match column.compression {
                Wdc5ColumnCompression::None => 0u32,
                Wdc5ColumnCompression::Immediate => 1,
                Wdc5ColumnCompression::CommonData => 2,
                Wdc5ColumnCompression::Pallet => 3,
                Wdc5ColumnCompression::PalletArray => 4,
                Wdc5ColumnCompression::SignedImmediate => 5,
            };
            out.extend_from_slice(&compression.to_le_bytes());
            let (tail0, tail1, tail2) = match column.compression {
                Wdc5ColumnCompression::Immediate | Wdc5ColumnCompression::SignedImmediate => {
                    column.immediate.map_or((0, 0, 0), |meta| {
                        (meta.bit_offset, meta.bit_width, meta.flags)
                    })
                }
                Wdc5ColumnCompression::CommonData => (column.common_default, 0, 0),
                Wdc5ColumnCompression::Pallet => column
                    .pallet
                    .map_or((0, 0, 0), |meta| (meta.bit_offset, meta.bit_width, 0)),
                Wdc5ColumnCompression::PalletArray => column.pallet.map_or((0, 0, 0), |meta| {
                    (meta.bit_offset, meta.bit_width, meta.array_size)
                }),
                Wdc5ColumnCompression::None => (0, 0, 0),
            };
            out.extend_from_slice(&tail0.to_le_bytes());
            out.extend_from_slice(&tail1.to_le_bytes());
            out.extend_from_slice(&tail2.to_le_bytes());
        }
        out.extend_from_slice(&pallet_bytes);
        out.extend_from_slice(&pallet_array_bytes);
        out.extend_from_slice(&common_bytes);
        out.extend_from_slice(&encrypted_bytes);
        for data in &section_datas {
            out.extend_from_slice(data);
        }
        Ok(out)
    }

    fn read_raw(
        &self,
        record_index: usize,
        field: usize,
        array_index: usize,
        byte_width: usize,
    ) -> Result<u64> {
        let record_bytes = self.records.get(record_index).ok_or_else(|| {
            Error::OutOfBounds(format!(
                "WDC5 record {record_index} exceeds {} records",
                self.records.len()
            ))
        })?;
        let column = self.columns.get(field).ok_or_else(|| {
            Error::OutOfBounds(format!(
                "WDC5 field {field} exceeds {} columns",
                self.columns.len()
            ))
        })?;
        if self.header.has_offset_map() {
            if let Some(schema) = &self.field_schema {
                let spec = schema.get(field).ok_or_else(|| {
                    Error::OutOfBounds(format!("WDC5 schema field {field} out of range"))
                })?;
                if spec.field_type == Wdc5FieldType::String {
                    return Err(Error::InvalidRecord(format!(
                        "WDC5 sparse field {field} is a string; use read_string"
                    )));
                }
            }
            let base = self
                .sparse_record_offsets
                .get(record_index)
                .and_then(|offsets| offsets.get(field))
                .copied()
                .ok_or_else(|| {
                    Error::OutOfBounds(format!("WDC5 sparse field {field} out of range"))
                })?;
            let offset = base + byte_width * array_index;
            if offset + byte_width > record_bytes.len() {
                return Err(Error::OutOfBounds(format!(
                    "WDC5 sparse field {field} array {array_index} exceeds record size {}",
                    record_bytes.len()
                )));
            }
            let mut value = 0u64;
            for (byte_index, byte) in record_bytes[offset..offset + byte_width].iter().enumerate() {
                value |= u64::from(*byte) << (byte_index * 8);
            }
            return Ok(value);
        }
        match column.compression {
            Wdc5ColumnCompression::None => {
                let offset = usize::from(column.bit_offset / 8) + byte_width * array_index;
                if offset + byte_width > record_bytes.len() {
                    return Err(Error::OutOfBounds(format!(
                        "WDC5 field {field} array {array_index} exceeds record size {}",
                        record_bytes.len()
                    )));
                }
                let mut value = 0u64;
                for (byte_index, byte) in
                    record_bytes[offset..offset + byte_width].iter().enumerate()
                {
                    value |= u64::from(*byte) << (byte_index * 8);
                }
                Ok(value)
            }
            Wdc5ColumnCompression::Immediate | Wdc5ColumnCompression::SignedImmediate => {
                let meta = column.immediate.ok_or_else(|| {
                    Error::InvalidRecord(format!("WDC5 field {field} lacks immediate metadata"))
                })?;
                let packed_little =
                    self.extract_bits(record_bytes, meta.bit_offset, meta.bit_width)?;
                if column.compression == Wdc5ColumnCompression::SignedImmediate
                    && meta.bit_width > 0
                    && meta.bit_width < 64
                {
                    let sign_bit = 1u64 << (meta.bit_width - 1);
                    Ok((packed_little ^ sign_bit).wrapping_sub(sign_bit))
                } else {
                    Ok(packed_little)
                }
            }
            Wdc5ColumnCompression::CommonData => {
                let id = self.record_id(record_index)?;
                Ok(self
                    .common_values
                    .get(field)
                    .and_then(|values| values.get(&id).copied())
                    .unwrap_or(column.common_default) as u64)
            }
            Wdc5ColumnCompression::Pallet => {
                let meta = column.pallet.ok_or_else(|| {
                    Error::InvalidRecord(format!("WDC5 field {field} lacks pallet metadata"))
                })?;
                let index =
                    self.extract_bits(record_bytes, meta.bit_offset, meta.bit_width)? as usize;
                self.pallet_values
                    .get(field)
                    .and_then(|values| values.get(index).copied())
                    .map(u64::from)
                    .ok_or_else(|| {
                        Error::OutOfBounds(format!(
                            "WDC5 field {field} pallet index {index} out of range"
                        ))
                    })
            }
            Wdc5ColumnCompression::PalletArray => {
                let meta = column.pallet.ok_or_else(|| {
                    Error::InvalidRecord(format!("WDC5 field {field} lacks pallet metadata"))
                })?;
                let index =
                    self.extract_bits(record_bytes, meta.bit_offset, meta.bit_width)? as usize;
                let entry = index
                    .checked_mul(meta.array_size as usize)
                    .and_then(|base| base.checked_add(array_index))
                    .ok_or_else(|| {
                        Error::OutOfBounds("WDC5 pallet array index overflow".to_string())
                    })?;
                self.pallet_array_values
                    .get(field)
                    .and_then(|values| values.get(entry).copied())
                    .map(u64::from)
                    .ok_or_else(|| {
                        Error::OutOfBounds(format!(
                            "WDC5 field {field} pallet-array index {entry} out of range"
                        ))
                    })
            }
        }
    }

    fn extract_bits(&self, record: &[u8], bit_offset: u32, bit_width: u32) -> Result<u64> {
        if bit_width == 0 || bit_width > 64 {
            return Err(Error::InvalidRecord(format!(
                "WDC5 packed bit width {bit_width} is out of range"
            )));
        }
        let packed_base = self.header.packed_data_offset as usize * 8;
        let absolute_bit = packed_base
            .checked_add(bit_offset as usize)
            .ok_or_else(|| Error::OutOfBounds("WDC5 packed bit offset overflow".to_string()))?;
        let end_bit = absolute_bit
            .checked_add(bit_width as usize)
            .ok_or_else(|| Error::OutOfBounds("WDC5 packed bit range overflow".to_string()))?;
        if end_bit > record.len() * 8 {
            return Err(Error::OutOfBounds(format!(
                "WDC5 packed field at bit {absolute_bit} width {bit_width} exceeds record size {}",
                record.len()
            )));
        }
        let mut value = 0u64;
        for index in 0..bit_width as usize {
            let bit_index = absolute_bit + index;
            let bit = (record[bit_index / 8] >> (bit_index % 8)) & 1;
            value |= u64::from(bit) << index;
        }
        Ok(value)
    }
}

fn sparse_offsets_for_record(
    record: &[u8],
    schema: Option<&[Wdc5FieldSchema]>,
    columns: &[Wdc5ColumnMeta],
    fields: &[Wdc5FieldEntry],
) -> Result<Vec<usize>> {
    let mut offsets = Vec::new();
    let mut offset = 0usize;
    if let Some(schema) = schema {
        for (index, spec) in schema.iter().enumerate() {
            offsets.push(offset);
            if spec.field_type == Wdc5FieldType::String {
                for _ in 0..spec.array_size.max(1) {
                    let remaining = record.get(offset..).ok_or_else(|| {
                        Error::OutOfBounds(format!(
                            "WDC5 sparse string field {index} offset {offset} exceeds record"
                        ))
                    })?;
                    let Some(end) = remaining.iter().position(|byte| *byte == 0) else {
                        return Err(Error::InvalidStringBlock(format!(
                            "WDC5 sparse string field {index} is not NUL-terminated"
                        )));
                    };
                    offset += end + 1;
                }
            } else {
                let bytes = spec
                    .field_type
                    .element_size()
                    .saturating_mul(spec.array_size.max(1) as usize);
                if offset.saturating_add(bytes) > record.len() {
                    return Err(Error::OutOfBounds(format!(
                        "WDC5 sparse field {index} ({bytes} bytes at {offset}) exceeds record size {}",
                        record.len()
                    )));
                }
                offset += bytes;
            }
        }
        return Ok(offsets);
    }
    for (index, column) in columns.iter().enumerate() {
        offsets.push(offset);
        let total_bits = column.bit_size as usize;
        let bytes = if total_bits > 0 {
            total_bits.div_ceil(8)
        } else {
            let unused = fields.get(index).map_or(0, |field| field.unused_bits);
            usize::try_from(4 - i32::from(unused) / 8)
                .unwrap_or(0)
                .max(1)
        };
        offset = offset.saturating_add(bytes);
    }
    Ok(offsets)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| Error::OutOfBounds(format!("WDC5 read u16 at {offset} out of bounds")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_i16(bytes: &[u8], offset: usize) -> Result<i16> {
    Ok(read_u16(bytes, offset)? as i16)
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| Error::OutOfBounds(format!("WDC5 read u32 at {offset} out of bounds")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| Error::OutOfBounds(format!("WDC5 read u64 at {offset} out of bounds")))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn take_u16(bytes: &[u8], cursor: &mut usize) -> Result<u16> {
    let value = read_u16(bytes, *cursor)?;
    *cursor += 2;
    Ok(value)
}

fn take_i16(bytes: &[u8], cursor: &mut usize) -> Result<i16> {
    let value = read_i16(bytes, *cursor)?;
    *cursor += 2;
    Ok(value)
}

fn take_u32(bytes: &[u8], cursor: &mut usize) -> Result<u32> {
    let value = read_u32(bytes, *cursor)?;
    *cursor += 4;
    Ok(value)
}

fn take_u64(bytes: &[u8], cursor: &mut usize) -> Result<u64> {
    let value = read_u64(bytes, *cursor)?;
    *cursor += 8;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::too_many_arguments)]
    fn write_header(
        record_count: u32,
        field_count: u32,
        record_size: u32,
        string_table_size: u32,
        layout_hash: u32,
        flags: u16,
        index_field: i16,
        total_field_count: u32,
        packed_data_offset: u32,
        column_meta_count: u32,
        common_data_size: u32,
        pallet_data_size: u32,
        section_count: u32,
    ) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"WDC5");
        data.extend_from_slice(&5u32.to_le_bytes());
        let mut schema = [0u8; 128];
        schema[..16].copy_from_slice(b"WowStatic_1_60_1");
        data.extend_from_slice(&schema);
        for value in [
            record_count,
            field_count,
            record_size,
            string_table_size,
            0x1111_2222,
            layout_hash,
            1,
            record_count + 1,
            1,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&flags.to_le_bytes());
        data.extend_from_slice(&index_field.to_le_bytes());
        for value in [
            total_field_count,
            packed_data_offset,
            0,
            column_meta_count * WDC5_COLUMN_META_SIZE as u32,
            common_data_size,
            pallet_data_size,
            section_count,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        assert_eq!(data.len(), WDC5_HEADER_SIZE);
        data
    }

    #[allow(clippy::too_many_arguments)]
    fn write_column(
        data: &mut Vec<u8>,
        bit_offset: u16,
        bit_size: u16,
        additional_data_size: u32,
        compression: u32,
        tail0: u32,
        tail1: u32,
        tail2: u32,
    ) {
        data.extend_from_slice(&bit_offset.to_le_bytes());
        data.extend_from_slice(&bit_size.to_le_bytes());
        data.extend_from_slice(&additional_data_size.to_le_bytes());
        data.extend_from_slice(&compression.to_le_bytes());
        data.extend_from_slice(&tail0.to_le_bytes());
        data.extend_from_slice(&tail1.to_le_bytes());
        data.extend_from_slice(&tail2.to_le_bytes());
    }

    fn wdc5_fixture() -> Vec<u8> {
        let record_size = 36u32;
        let packed_offset = 4u32;
        let string_table = b"\0Hello\0";
        let header_size = WDC5_HEADER_SIZE;
        let field_bytes = 9 * WDC5_FIELD_ENTRY_SIZE;
        let column_bytes = 9 * WDC5_COLUMN_META_SIZE;
        let pallet_size = 3 * 4 + 4 * 4;
        let common_size = 2 * 8;
        let section_offset = header_size
            + WDC5_SECTION_HEADER_SIZE
            + field_bytes
            + column_bytes
            + pallet_size
            + common_size;
        let mut data = write_header(
            2,
            9,
            record_size,
            string_table.len() as u32,
            0x360d_a016,
            0,
            0,
            9,
            packed_offset,
            9,
            common_size as u32,
            pallet_size as u32,
            1,
        );
        let mut section = Vec::new();
        section.extend_from_slice(&0u64.to_le_bytes());
        for value in [
            section_offset as u32,
            2,
            string_table.len() as u32,
            0,
            0,
            0,
            0,
            0,
        ] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&section);
        for index in 0..9u16 {
            data.extend_from_slice(&0i16.to_le_bytes());
            data.extend_from_slice(&(index * 4).to_le_bytes());
        }
        // 0: plain u32 ID at byte 0.
        write_column(&mut data, 0, 32, 0, 0, 0, 0, 0);
        // 1: immediate u16 at packed bit 0 width 5.
        write_column(&mut data, 0, 16, 0, 1, 0, 5, 0);
        // 2: signed immediate at packed bit 5 width 5.
        write_column(&mut data, 5, 32, 0, 5, 5, 5, 0);
        // 3: common data default 77 with two entries.
        write_column(&mut data, 0, 32, 16, 2, 77, 0, 0);
        // 4: pallet 3 entries at packed bit 10 width 2.
        write_column(&mut data, 10, 32, 12, 3, 10, 2, 0);
        // 5: pallet-array 2 arrays of 2 u32 at packed bit 12 width 1.
        write_column(&mut data, 12, 64, 16, 4, 12, 1, 2);
        // 6: plain float[2] at byte 16.
        write_column(&mut data, 128, 64, 0, 0, 0, 0, 0);
        // 7: plain string offset at byte 24.
        write_column(&mut data, 192, 32, 0, 0, 0, 0, 0);
        // 8: plain u32 at byte 28.
        write_column(&mut data, 224, 32, 0, 0, 0, 0, 0);
        for value in [100u32, 200, 300] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [1u32, 2, 3, 4] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for (record_id, value) in [(10u32, 999u32), (11, 888)] {
            data.extend_from_slice(&record_id.to_le_bytes());
            data.extend_from_slice(&value.to_le_bytes());
        }
        assert_eq!(data.len(), section_offset);
        let records_size = 72usize;
        let hello_blob_offset = records_size + 1;
        for (record_index, (id, f1, f2, pallet_idx, parr_idx, f6a, f6b, f8)) in [
            (10u32, 21u64, -3i64, 1u64, 0u64, 1.5f32, 2.5f32, 42u32),
            (11u32, 7u64, 5i64, 2u64, 1u64, -1.0f32, 3.0f32, 43u32),
        ]
        .into_iter()
        .enumerate()
        {
            let record_base = record_index * record_size as usize;
            let mut rec = vec![0u8; record_size as usize];
            rec[0..4].copy_from_slice(&id.to_le_bytes());
            rec[16..20].copy_from_slice(&f6a.to_le_bytes());
            rec[20..24].copy_from_slice(&f6b.to_le_bytes());
            let string_offset = hello_blob_offset - (record_base + 24);
            rec[24..28].copy_from_slice(&(string_offset as u32).to_le_bytes());
            rec[28..32].copy_from_slice(&f8.to_le_bytes());
            let packed = f1 | ((f2 as u64 & 0x1f) << 5) | (pallet_idx << 10) | (parr_idx << 12);
            rec[packed_offset as usize..packed_offset as usize + 8]
                .copy_from_slice(&packed.to_le_bytes());
            data.extend_from_slice(&rec);
        }
        data.extend_from_slice(string_table);
        data
    }

    #[test]
    fn parses_wdc5_header_and_schema() {
        let data = wdc5_fixture();
        let header = Wdc5Header::parse(&data).expect("parse header");
        assert_eq!(header.magic, WDC5_MAGIC);
        assert_eq!(header.version, 5);
        assert_eq!(header.schema_string(), "WowStatic_1_60_1");
        assert_eq!(header.layout_hash, 0x360d_a016);
        assert_eq!(header.field_count, 9);
        assert_eq!(header.total_field_count, 9);
        assert_eq!(header.section_count, 1);
        assert!(header.has_inline_index_field());
        assert!(!header.has_offset_map());
    }

    #[test]
    fn parses_all_wdc5_column_storage_types() {
        let data = wdc5_fixture();
        let table = Wdc5Table::parse_bytes(&data).expect("parse table");
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.record_id(0).expect("id0"), 10);
        assert_eq!(table.record_id(1).expect("id1"), 11);
        assert_eq!(table.read_u32(0, 0, 0).expect("id field"), 10);
        assert_eq!(table.read_u16(0, 1, 0).expect("immediate u16"), 21);
        assert_eq!(table.read_u16(1, 1, 0).expect("immediate u16"), 7);
        assert_eq!(table.read_i32(0, 2, 0).expect("signed immediate"), -3);
        assert_eq!(table.read_i32(1, 2, 0).expect("signed immediate"), 5);
        assert_eq!(table.read_u32(0, 3, 0).expect("common data"), 999);
        assert_eq!(table.read_u32(1, 3, 0).expect("common data"), 888);
        assert_eq!(table.read_u32(0, 4, 0).expect("pallet"), 200);
        assert_eq!(table.read_u32(1, 4, 0).expect("pallet"), 300);
        assert_eq!(table.read_u32(0, 5, 0).expect("pallet array 0"), 1);
        assert_eq!(table.read_u32(0, 5, 1).expect("pallet array 1"), 2);
        assert_eq!(table.read_u32(1, 5, 0).expect("pallet array 0"), 3);
        assert_eq!(table.read_u32(1, 5, 1).expect("pallet array 1"), 4);
        assert_eq!(table.read_f32(0, 6, 0).expect("float 0"), 1.5);
        assert_eq!(table.read_f32(0, 6, 1).expect("float 1"), 2.5);
        assert_eq!(
            table.read_string(0, 7, 0).expect("string 0"),
            Some("Hello".to_string())
        );
        assert_eq!(
            table.read_string(1, 7, 0).expect("string 1"),
            Some("Hello".to_string())
        );
        assert_eq!(table.read_u32(0, 8, 0).expect("plain u32"), 42);
        assert_eq!(table.read_u32(1, 8, 0).expect("plain u32"), 43);
        assert_eq!(table.sections().len(), 1);
        assert_eq!(table.columns().len(), 9);
    }

    #[test]
    fn rejects_invalid_wdc5_inputs() {
        let mut data = wdc5_fixture();
        data[0..4].copy_from_slice(b"WDC4");
        assert!(Wdc5Table::parse_bytes(&data).is_err());
        let mut data = wdc5_fixture();
        data[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert!(Wdc5Table::parse_bytes(&data).is_err());
    }

    #[test]
    fn parses_sparse_offset_map_numeric_records() {
        let field_count = 3u32;
        let record_count = 2u32;
        let header_size = WDC5_HEADER_SIZE;
        let section_header_size = WDC5_SECTION_HEADER_SIZE;
        let field_bytes = field_count as usize * WDC5_FIELD_ENTRY_SIZE;
        let column_bytes = field_count as usize * WDC5_COLUMN_META_SIZE;
        let metadata_end = header_size + section_header_size + field_bytes + column_bytes;
        let record_start = metadata_end;
        let mut data = write_header(
            record_count,
            field_count,
            12,
            0,
            0xfaf1_fc05,
            1,
            -1,
            field_count,
            0,
            field_count,
            0,
            0,
            1,
        );
        let catalog_offset = metadata_end + 24;
        let mut section = Vec::new();
        section.extend_from_slice(&0u64.to_le_bytes());
        for value in [
            record_start as u32,
            record_count,
            0,
            catalog_offset as u32,
            0,
            0,
            record_count,
            0,
        ] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&section);
        for index in 0..field_count as u16 {
            data.extend_from_slice(&0i16.to_le_bytes());
            data.extend_from_slice(&(index * 4).to_le_bytes());
        }
        for index in 0..field_count {
            write_column(&mut data, (index * 32) as u16, 32, 0, 0, 0, 0, 0);
        }
        assert_eq!(data.len(), record_start);
        data.extend_from_slice(&10u32.to_le_bytes());
        data.extend_from_slice(&200u32.to_le_bytes());
        data.extend_from_slice(&3000u32.to_le_bytes());
        data.extend_from_slice(&11u32.to_le_bytes());
        data.extend_from_slice(&201u32.to_le_bytes());
        data.extend_from_slice(&3001u32.to_le_bytes());
        data.extend_from_slice(&10u32.to_le_bytes());
        data.extend_from_slice(&11u32.to_le_bytes());
        for (offset, size) in [(record_start as u32, 12u16), (record_start as u32 + 12, 12)] {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }
        let table = Wdc5Table::parse_bytes(&data).expect("parse sparse WDC5");
        assert!(table.header().has_offset_map());
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.record_id(0).expect("id 0"), 10);
        assert_eq!(table.record_id(1).expect("id 1"), 11);
        assert_eq!(table.read_u32(0, 0, 0).expect("field 0"), 10);
        assert_eq!(table.read_u32(0, 1, 0).expect("field 1"), 200);
        assert_eq!(table.read_u32(0, 2, 0).expect("field 2"), 3000);
        assert_eq!(table.read_u32(1, 0, 0).expect("field 0"), 11);
        assert_eq!(table.read_u32(1, 1, 0).expect("field 1"), 201);
        assert_eq!(table.read_u32(1, 2, 0).expect("field 2"), 3001);
        assert!(table.read_string(0, 0, 0).is_err());
    }

    fn sparse_string_fixture() -> Vec<u8> {
        let field_count = 3u32;
        let record_count = 2u32;
        let header_size = WDC5_HEADER_SIZE;
        let section_header_size = WDC5_SECTION_HEADER_SIZE;
        let field_bytes = field_count as usize * WDC5_FIELD_ENTRY_SIZE;
        let column_bytes = field_count as usize * WDC5_COLUMN_META_SIZE;
        let metadata_end = header_size + section_header_size + field_bytes + column_bytes;
        let r0: Vec<u8> = [
            10u32.to_le_bytes().as_slice(),
            b"alpha\0",
            42u32.to_le_bytes().as_slice(),
        ]
        .concat();
        let r1: Vec<u8> = [
            11u32.to_le_bytes().as_slice(),
            b"beta\0",
            99u32.to_le_bytes().as_slice(),
        ]
        .concat();
        let catalog_offset = metadata_end + r0.len() + r1.len();
        let mut data = write_header(
            record_count,
            field_count,
            (r0.len().max(r1.len())) as u32,
            0,
            0x360d_a016,
            1,
            0,
            field_count,
            0,
            field_count,
            0,
            0,
            1,
        );
        let mut section = Vec::new();
        section.extend_from_slice(&0u64.to_le_bytes());
        for value in [
            metadata_end as u32,
            record_count,
            0,
            catalog_offset as u32,
            0,
            0,
            record_count,
            0,
        ] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&section);
        for index in 0..field_count as u16 {
            data.extend_from_slice(&0i16.to_le_bytes());
            data.extend_from_slice(&(index * 4).to_le_bytes());
        }
        for _ in 0..field_count {
            write_column(&mut data, 0, 32, 0, 0, 0, 0, 0);
        }
        assert_eq!(data.len(), metadata_end);
        data.extend_from_slice(&r0);
        data.extend_from_slice(&r1);
        data.extend_from_slice(&10u32.to_le_bytes());
        data.extend_from_slice(&11u32.to_le_bytes());
        for (offset, size) in [
            (metadata_end as u32, r0.len() as u16),
            ((metadata_end + r0.len()) as u32, r1.len() as u16),
        ] {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }
        data
    }

    #[test]
    fn parses_sparse_schema_aware_inline_strings() {
        let data = sparse_string_fixture();
        let schema = [
            Wdc5FieldSchema::scalar(Wdc5FieldType::UInt32),
            Wdc5FieldSchema::scalar(Wdc5FieldType::String),
            Wdc5FieldSchema::scalar(Wdc5FieldType::UInt32),
        ];
        let table = Wdc5Table::parse_bytes_with_schema(&data, &schema).expect("parse schema");
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.record_id(0).expect("id 0"), 10);
        assert_eq!(table.record_id(1).expect("id 1"), 11);
        assert_eq!(
            table.read_string(0, 1, 0).expect("r0 string"),
            Some("alpha".to_string())
        );
        assert_eq!(
            table.read_string(1, 1, 0).expect("r1 string"),
            Some("beta".to_string())
        );
        assert_eq!(table.read_u32(0, 2, 0).expect("r0 u32"), 42);
        assert_eq!(table.read_u32(1, 2, 0).expect("r1 u32"), 99);
        assert!(table.read_u32(0, 1, 0).is_err());
        let no_schema = Wdc5Table::parse_bytes(&data).expect("parse numeric offsets");
        assert!(no_schema.read_string(0, 1, 0).is_err());
        let rewritten = table.to_bytes().expect("write sparse strings");
        assert_eq!(rewritten, data);
        let reparsed =
            Wdc5Table::parse_bytes_with_schema(&rewritten, &schema).expect("reparse schema");
        assert_eq!(reparsed, table);
        let wrong_schema = [Wdc5FieldSchema::scalar(Wdc5FieldType::UInt32)];
        assert!(Wdc5Table::parse_bytes_with_schema(&data, &wrong_schema).is_err());
    }

    fn encrypted_regular_fixture(section_tact_id: u64, readable: bool) -> Vec<u8> {
        let field_count = 1u32;
        let record_size = 4u32;
        let record_count = 4u32;
        let skipped_string_size = if section_tact_id != 0 { 4u32 } else { 0 };
        let encrypted_status_size = if section_tact_id != 0 { 12usize } else { 0 };
        let metadata_len = WDC5_HEADER_SIZE
            + 2 * WDC5_SECTION_HEADER_SIZE
            + WDC5_FIELD_ENTRY_SIZE
            + WDC5_COLUMN_META_SIZE
            + encrypted_status_size;
        let section0_len = 2 * 4 + 2 * 4;
        let section0_offset = metadata_len;
        let section1_offset = section0_offset + section0_len;
        let mut data = write_header(
            record_count,
            field_count,
            record_size,
            skipped_string_size,
            0x360d_a016,
            0x0004,
            -1,
            field_count,
            0,
            field_count,
            0,
            0,
            2,
        );
        data.extend_from_slice(&0u64.to_le_bytes());
        for value in [section0_offset as u32, 2, 0, 0, 8, 0, 0, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&section_tact_id.to_le_bytes());
        for value in [
            section1_offset as u32,
            2,
            skipped_string_size,
            0,
            8,
            0,
            0,
            0,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&0i16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        write_column(&mut data, 0, 32, 0, 0, 0, 0, 0);
        if section_tact_id != 0 {
            data.extend_from_slice(&2u32.to_le_bytes());
            data.extend_from_slice(&7u32.to_le_bytes());
            data.extend_from_slice(&8u32.to_le_bytes());
        }
        assert_eq!(data.len(), section0_offset);
        for value in [1000u32, 2000] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [10u32, 11] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in if readable { [3000u32, 4000] } else { [0u32, 0] } {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&vec![0u8; skipped_string_size as usize]);
        for value in [20u32, 21] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data
    }

    fn encrypted_sparse_fixture(readable: bool) -> Vec<u8> {
        let field_count = 1u32;
        let record_count = 4u32;
        let metadata_len = WDC5_HEADER_SIZE
            + 2 * WDC5_SECTION_HEADER_SIZE
            + WDC5_FIELD_ENTRY_SIZE
            + WDC5_COLUMN_META_SIZE
            + 12;
        let section0_offset = metadata_len;
        let section0_catalog = section0_offset + 8;
        let section1_offset = section0_catalog + 20;
        let section1_catalog = section1_offset + 8;
        let mut data = write_header(
            record_count,
            field_count,
            4,
            0,
            0x360d_a016,
            0x0001,
            -1,
            field_count,
            0,
            field_count,
            0,
            0,
            2,
        );
        data.extend_from_slice(&0u64.to_le_bytes());
        for value in [
            section0_offset as u32,
            2,
            0,
            section0_catalog as u32,
            0,
            0,
            2,
            0,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes());
        for value in [
            section1_offset as u32,
            2,
            0,
            section1_catalog as u32,
            0,
            0,
            2,
            0,
        ] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&0i16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        write_column(&mut data, 0, 32, 0, 0, 0, 0, 0);
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&7u32.to_le_bytes());
        data.extend_from_slice(&8u32.to_le_bytes());
        assert_eq!(data.len(), section0_offset);
        for value in [10u32, 11] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [10u32, 11] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for (offset, size) in [
            (section0_offset as u32, 4u16),
            (section0_offset as u32 + 4, 4),
        ] {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }
        for value in if readable { [20u32, 21] } else { [0u32, 0] } {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [20u32, 21] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for (offset, size) in [
            (section1_offset as u32, 4u16),
            (section1_offset as u32 + 4, 4),
        ] {
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }
        data
    }

    #[test]
    fn skips_zero_filled_encrypted_section_and_round_trips() {
        let data = encrypted_regular_fixture(0x1122_3344_5566_7788, false);
        let table = Wdc5Table::parse_bytes(&data).expect("parse encrypted WDC5");
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.skipped_record_count(), 2);
        assert_eq!(table.header().record_count, 4);
        assert_eq!(table.record_id(0).expect("id0"), 10);
        assert_eq!(table.record_id(1).expect("id1"), 11);
        assert_eq!(table.read_u32(0, 0, 0).expect("field0"), 1000);
        assert_eq!(table.read_u32(1, 0, 0).expect("field1"), 2000);
        let sections = table.encrypted_sections();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].section_index, 1);
        assert_eq!(sections[0].tact_id, 0x1122_3344_5566_7788);
        assert_eq!(sections[0].record_count, 2);
        assert_eq!(sections[0].encrypted_ids, vec![7, 8]);
        assert_eq!(sections[0].state, Wdc5EncryptedSectionState::ZeroFilled);
        let encoded = table.to_bytes().expect("write encrypted WDC5");
        assert_eq!(encoded, data);
        let reparsed = Wdc5Table::parse_bytes(&encoded).expect("reparse encrypted WDC5");
        assert_eq!(reparsed, table);
    }

    #[test]
    fn parses_readable_key_flagged_section_and_round_trips() {
        let data = encrypted_regular_fixture(0x1122_3344_5566_7788, true);
        let table = Wdc5Table::parse_bytes(&data).expect("parse readable encrypted WDC5");
        assert_eq!(table.record_count(), 4);
        assert_eq!(table.skipped_record_count(), 0);
        assert_eq!(
            (0..4)
                .map(|index| table.record_id(index).expect("record id"))
                .collect::<Vec<_>>(),
            vec![10, 11, 20, 21]
        );
        assert_eq!(
            (0..4)
                .map(|index| table.read_u32(index, 0, 0).expect("field value"))
                .collect::<Vec<_>>(),
            vec![1000, 2000, 3000, 4000]
        );
        assert_eq!(
            table.encrypted_sections()[0].state,
            Wdc5EncryptedSectionState::Readable
        );
        let encoded = table.to_bytes().expect("write readable encrypted WDC5");
        assert_eq!(encoded, data);
        assert_eq!(
            Wdc5Table::parse_bytes(&encoded).expect("reparse readable encrypted WDC5"),
            table
        );
    }

    #[test]
    fn resolves_string_references_across_a_skipped_encrypted_section() {
        let metadata_len = WDC5_HEADER_SIZE
            + 2 * WDC5_SECTION_HEADER_SIZE
            + WDC5_FIELD_ENTRY_SIZE
            + WDC5_COLUMN_META_SIZE
            + 12;
        let section0_offset = metadata_len;
        let section1_offset = section0_offset + 20;
        let mut data = write_header(4, 1, 4, 8, 0x360d_a016, 0x0004, -1, 1, 0, 1, 0, 0, 2);
        data.extend_from_slice(&0xfeed_face_dead_beefu64.to_le_bytes());
        for value in [section0_offset as u32, 2, 4, 0, 8, 0, 0, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&0u64.to_le_bytes());
        for value in [section1_offset as u32, 2, 4, 0, 8, 0, 0, 0] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(&0i16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        write_column(&mut data, 0, 32, 0, 0, 0, 0, 0);
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&7u32.to_le_bytes());
        data.extend_from_slice(&8u32.to_le_bytes());
        assert_eq!(data.len(), section0_offset);
        data.extend_from_slice(&[0u8; 12]);
        for value in [30u32, 31] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        for value in [13u32, 9] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        data.extend_from_slice(b"\0Hi\0");
        for value in [20u32, 21] {
            data.extend_from_slice(&value.to_le_bytes());
        }
        let table = Wdc5Table::parse_bytes(&data).expect("parse string encrypted WDC5");
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.skipped_record_count(), 2);
        assert_eq!(table.record_id(0).expect("id0"), 20);
        assert_eq!(table.record_id(1).expect("id1"), 21);
        assert_eq!(
            table.read_string(0, 0, 0).expect("record 0 string"),
            Some("Hi".to_string())
        );
        assert_eq!(
            table.read_string(1, 0, 0).expect("record 1 string"),
            Some("Hi".to_string())
        );
        assert_eq!(table.to_bytes().expect("write string encrypted"), data);
    }

    #[test]
    fn zero_filled_unflagged_section_is_not_skipped() {
        let data = encrypted_regular_fixture(0, false);
        let table = Wdc5Table::parse_bytes(&data).expect("parse zero unflagged WDC5");
        assert_eq!(table.record_count(), 4);
        assert_eq!(table.skipped_record_count(), 0);
        assert!(table.encrypted_sections().is_empty());
        assert_eq!(table.record_id(3).expect("last id"), 21);
        assert_eq!(table.read_u32(2, 0, 0).expect("zero field"), 0);
        assert_eq!(table.to_bytes().expect("write zero unflagged"), data);
    }

    #[test]
    fn skips_zero_filled_sparse_encrypted_section_and_round_trips() {
        let data = encrypted_sparse_fixture(false);
        let table = Wdc5Table::parse_bytes(&data).expect("parse sparse encrypted WDC5");
        assert_eq!(table.record_count(), 2);
        assert_eq!(table.skipped_record_count(), 2);
        assert_eq!(
            (0..2)
                .map(|index| table.record_id(index).expect("sparse id"))
                .collect::<Vec<_>>(),
            vec![10, 11]
        );
        assert_eq!(
            table.encrypted_sections()[0].state,
            Wdc5EncryptedSectionState::ZeroFilled
        );
        let encoded = table.to_bytes().expect("write sparse encrypted WDC5");
        assert_eq!(encoded, data);
        assert_eq!(
            Wdc5Table::parse_bytes(&encoded).expect("reparse sparse encrypted WDC5"),
            table
        );
    }

    #[test]
    fn parses_readable_sparse_encrypted_section() {
        let data = encrypted_sparse_fixture(true);
        let table = Wdc5Table::parse_bytes(&data).expect("parse readable sparse encrypted WDC5");
        assert_eq!(table.record_count(), 4);
        assert_eq!(table.skipped_record_count(), 0);
        assert_eq!(
            (0..4)
                .map(|index| table.record_id(index).expect("sparse id"))
                .collect::<Vec<_>>(),
            vec![10, 11, 20, 21]
        );
        assert_eq!(
            table.encrypted_sections()[0].state,
            Wdc5EncryptedSectionState::Readable
        );
        assert_eq!(table.to_bytes().expect("write readable sparse"), data);
    }

    #[test]
    fn round_trips_wdc5_regular_and_sparse_tables() {
        let regular = Wdc5Table::parse_bytes(&wdc5_fixture()).expect("regular parse");
        let regular_bytes = regular.to_bytes().expect("regular write");
        let regular_reparsed = Wdc5Table::parse_bytes(&regular_bytes).expect("regular reparse");
        assert_eq!(regular_reparsed, regular);

        let sparse = Wdc5Table::parse_bytes(&{
            let mut data = wdc5_fixture();
            // Reuse the dedicated sparse fixture builder below by calling its
            // inline construction via a separate sparse table test path.
            let _ = &mut data;
            let field_count = 3u32;
            let record_count = 2u32;
            let header_size = WDC5_HEADER_SIZE;
            let section_header_size = WDC5_SECTION_HEADER_SIZE;
            let metadata_end = header_size
                + section_header_size
                + field_count as usize * WDC5_FIELD_ENTRY_SIZE
                + field_count as usize * WDC5_COLUMN_META_SIZE;
            let record_start = metadata_end;
            let mut sparse = write_header(
                record_count,
                field_count,
                12,
                0,
                0xfaf1_fc05,
                1,
                -1,
                field_count,
                0,
                field_count,
                0,
                0,
                1,
            );
            let catalog_offset = metadata_end + 24;
            sparse.extend_from_slice(&0u64.to_le_bytes());
            for value in [
                record_start as u32,
                record_count,
                0,
                catalog_offset as u32,
                0,
                0,
                record_count,
                0,
            ] {
                sparse.extend_from_slice(&value.to_le_bytes());
            }
            for index in 0..field_count as u16 {
                sparse.extend_from_slice(&0i16.to_le_bytes());
                sparse.extend_from_slice(&(index * 4).to_le_bytes());
            }
            for index in 0..field_count {
                write_column(&mut sparse, (index * 32) as u16, 32, 0, 0, 0, 0, 0);
            }
            sparse.extend_from_slice(&10u32.to_le_bytes());
            sparse.extend_from_slice(&200u32.to_le_bytes());
            sparse.extend_from_slice(&3000u32.to_le_bytes());
            sparse.extend_from_slice(&11u32.to_le_bytes());
            sparse.extend_from_slice(&201u32.to_le_bytes());
            sparse.extend_from_slice(&3001u32.to_le_bytes());
            sparse.extend_from_slice(&10u32.to_le_bytes());
            sparse.extend_from_slice(&11u32.to_le_bytes());
            for (offset, size) in [(record_start as u32, 12u16), (record_start as u32 + 12, 12)] {
                sparse.extend_from_slice(&offset.to_le_bytes());
                sparse.extend_from_slice(&size.to_le_bytes());
            }
            sparse
        })
        .expect("sparse parse");
        let sparse_bytes = sparse.to_bytes().expect("sparse write");
        let sparse_reparsed = Wdc5Table::parse_bytes(&sparse_bytes).expect("sparse reparse");
        assert_eq!(sparse_reparsed, sparse);
    }
}
