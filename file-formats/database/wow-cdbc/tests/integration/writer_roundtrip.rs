//! Round-trip tests for `DbcWriter`.

use std::io::Cursor;

use wow_cdbc::{DbcParser, DbcWriter, FieldType, RecordSet, Schema, SchemaField, Value};

fn value_to_string(value: &Value, records: &RecordSet) -> String {
    match value {
        Value::StringRef(r) => format!("s:{:?}", records.get_string(*r).unwrap()),
        Value::Array(values) => {
            let parts: Vec<_> = values.iter().map(|v| value_to_string(v, records)).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Float32(v) => format!("f:{:08x}", v.to_bits()),
        other => format!("{other:?}"),
    }
}

fn record_to_strings(records: &RecordSet) -> Vec<Vec<String>> {
    records
        .records()
        .iter()
        .map(|record| {
            record
                .values()
                .iter()
                .map(|value| value_to_string(value, records))
                .collect()
        })
        .collect()
}

fn test_schema() -> Schema {
    let mut schema = Schema::new("AllTypes");
    schema.add_field(SchemaField::new("ID", FieldType::UInt32));
    schema.add_field(SchemaField::new("Signed", FieldType::Int32));
    schema.add_field(SchemaField::new("Float", FieldType::Float32));
    schema.add_field(SchemaField::new("Name", FieldType::String));
    schema.add_field(SchemaField::new("Flag", FieldType::Bool));
    schema.add_field(SchemaField::new("U8", FieldType::UInt8));
    schema.add_field(SchemaField::new("I8", FieldType::Int8));
    schema.add_field(SchemaField::new("U16", FieldType::UInt16));
    schema.add_field(SchemaField::new("I16", FieldType::Int16));
    schema.add_field(SchemaField::new_array("Numbers", FieldType::UInt32, 3));
    schema.add_field(SchemaField::new_array("Names", FieldType::String, 2));
    schema.set_key_field("ID");
    schema
}

fn create_test_dbc() -> Vec<u8> {
    let schema = test_schema();
    let mut data = Vec::new();
    data.extend_from_slice(b"WDBC");
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(
        &(schema
            .fields
            .iter()
            .map(|f| if f.is_array { f.array_size.unwrap() } else { 1 })
            .sum::<usize>() as u32)
            .to_le_bytes(),
    );
    data.extend_from_slice(&(schema.record_size() as u32).to_le_bytes());
    // "Alpha\0Beta\0Alpha\0\0"
    let strings = b"Alpha\0Beta\0Alpha\0\0";
    data.extend_from_slice(&(strings.len() as u32).to_le_bytes());

    // Record 1
    data.extend_from_slice(&1u32.to_le_bytes()); // ID
    data.extend_from_slice(&(-42i32).to_le_bytes());
    data.extend_from_slice(&1.5f32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes()); // "Alpha"
    data.extend_from_slice(&1u32.to_le_bytes());
    data.push(7);
    data.push((-3i8) as u8);
    data.extend_from_slice(&1000u16.to_le_bytes());
    data.extend_from_slice(&(-123i16).to_le_bytes());
    for v in [10u32, 20, 30] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data.extend_from_slice(&6u32.to_le_bytes()); // "Beta"
    data.extend_from_slice(&11u32.to_le_bytes()); // "Alpha"

    // Record 2
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&99i32.to_le_bytes());
    data.extend_from_slice(&(-2.25f32).to_le_bytes());
    data.extend_from_slice(&11u32.to_le_bytes()); // "Alpha"
    data.extend_from_slice(&0u32.to_le_bytes());
    data.push(0);
    data.push(5);
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0i16.to_le_bytes());
    for v in [0u32, 1, 2] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data.extend_from_slice(&11u32.to_le_bytes()); // "Alpha"
    data.extend_from_slice(&6u32.to_le_bytes()); // "Beta"

    data.extend_from_slice(strings);
    data
}

#[test]
fn test_writer_roundtrip_all_field_types() {
    let schema = test_schema();
    let input = create_test_dbc();
    let parser = DbcParser::parse_bytes(&input)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema.clone())
        .write_records(&records)
        .unwrap();
    let bytes = output.into_inner();

    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema(schema)
        .unwrap();
    assert_eq!(parser2.header().record_count, 2);
    let records2 = parser2.parse_records().unwrap();
    let after = record_to_strings(&records2);
    assert_eq!(before, after);

    // Key lookup must still work after rewriting.
    let record = records2.get_record_by_key(2).unwrap();
    if let Some(Value::StringRef(r)) = record.get_value_by_name("Name") {
        assert_eq!(records2.get_string(*r).unwrap(), "Alpha");
    } else {
        panic!("expected string ref");
    }
}

fn animation_data_schema() -> Schema {
    let mut schema = Schema::new("AnimationData");
    schema.add_field(SchemaField::new("ID", FieldType::Int32));
    schema.add_field(SchemaField::new("Name", FieldType::String));
    schema.add_field(SchemaField::new("Weaponflags", FieldType::Int32));
    schema.add_field(SchemaField::new("Bodyflags", FieldType::Int32));
    schema.add_field(SchemaField::new("Field_0_7_0_3694_004", FieldType::Int32));
    schema.add_field(SchemaField::new("Flags", FieldType::Int32));
    schema.add_field(SchemaField::new("Fallback", FieldType::Int32));
    schema.set_key_field_index(0);
    schema
}

#[test]
fn test_real_vanilla_dbc_roundtrip() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/vanilla/AnimationData.dbc");
    if !path.exists() {
        eprintln!("skipping missing real DBC fixture: {}", path.display());
        return;
    }

    let data = std::fs::read(&path).unwrap();
    let schema = animation_data_schema();
    let parser = DbcParser::parse_bytes(&data)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema.clone())
        .write_records(&records)
        .unwrap();
    let bytes = output.into_inner();

    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema(schema)
        .unwrap();
    assert_eq!(parser2.header().record_count, parser.header().record_count);
    let records2 = parser2.parse_records().unwrap();
    assert_eq!(before, record_to_strings(&records2));
    let first = records2.get_record_by_key(0).unwrap();
    if let Some(Value::StringRef(r)) = first.get_value_by_name("Name") {
        assert_eq!(records2.get_string(*r).unwrap(), "Stand");
    } else {
        panic!("expected string ref in Name");
    }
}

#[test]
fn test_wdb2_basic_roundtrip() {
    use wow_cdbc::{DbcVersion, Wdb2WriteOptions};

    let schema = test_schema();
    let input = create_test_dbc();
    let parser = DbcParser::parse_bytes(&input)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema.clone())
        .write_records_wdb2(
            &records,
            Wdb2WriteOptions {
                table_hash: 0x12345678,
                build: 8125,
                timestamp: 0xCAFEBABE,
                ..Default::default()
            },
        )
        .unwrap();
    let bytes = output.into_inner();

    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema(schema)
        .unwrap();
    assert_eq!(parser2.version(), DbcVersion::WDB2);
    assert_eq!(parser2.header().record_count, 2);
    assert_eq!(parser2.header().field_count, 14);
    let records2 = parser2.parse_records().unwrap();
    assert_eq!(before, record_to_strings(&records2));
}

#[test]
fn test_wdb2_extended_header_and_index_roundtrip() {
    use wow_cdbc::{DbcVersion, Wdb2Header, Wdb2WriteOptions};

    let schema = test_schema();
    let input = create_test_dbc();
    let parser = DbcParser::parse_bytes(&input)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema.clone())
        .write_records_wdb2(
            &records,
            Wdb2WriteOptions {
                table_hash: 1,
                build: 15050,
                timestamp: 2,
                min_index: 1,
                max_index: 2,
                locale: -1,
                copy_table_size: 0,
            },
        )
        .unwrap();
    let bytes = output.into_inner();

    let header = Wdb2Header::parse(&mut Cursor::new(&bytes)).unwrap();
    assert!(header.has_extended_header);
    assert_eq!(header.min_index, 1);
    assert_eq!(header.max_index, 2);
    assert_eq!(header.index_array_size, 2 * 4 + 2 * 2);

    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema(schema)
        .unwrap();
    assert_eq!(parser2.version(), DbcVersion::WDB2);
    let records2 = parser2.parse_records().unwrap();
    assert_eq!(before, record_to_strings(&records2));
}

#[test]
fn test_wdb5_roundtrip() {
    use wow_cdbc::{DbcVersion, Wdb5WriteOptions};

    let schema = test_schema();
    let input = create_test_dbc();
    let parser = DbcParser::parse_bytes(&input)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema.clone())
        .write_records_wdb5(
            &records,
            Wdb5WriteOptions {
                table_hash: 0x11111111,
                layout_hash: 0x22222222,
                min_id: 1,
                max_id: 2,
                locale: 0,
                flags: 3,
                id_index: 0,
            },
        )
        .unwrap();
    let bytes = output.into_inner();

    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema(schema)
        .unwrap();
    assert_eq!(parser2.version(), DbcVersion::WDB5);
    assert_eq!(parser2.header().record_count, 2);
    let records2 = parser2.parse_records().unwrap();
    assert_eq!(before, record_to_strings(&records2));
}

#[test]
fn test_real_wdb2_item_roundtrip() {
    use wow_cdbc::{DbcVersion, Wdb2Header, Wdb2WriteOptions};

    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/mop/Item.db2");
    if !path.exists() {
        eprintln!("skipping missing real WDB2 fixture: {}", path.display());
        return;
    }
    let data = std::fs::read(&path).unwrap();
    let header = Wdb2Header::parse(&mut Cursor::new(&data)).unwrap();
    let mut schema = Schema::new("Item");
    for i in 0..header.field_count {
        schema.add_field(SchemaField::new(format!("Field{i}"), FieldType::UInt32));
    }
    let parser = DbcParser::parse_bytes(&data)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    assert_eq!(parser.version(), DbcVersion::WDB2);
    let records = parser.parse_records().unwrap();
    let before = record_to_strings(&records);

    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema)
        .write_records_wdb2(
            &records,
            Wdb2WriteOptions {
                table_hash: header.table_hash,
                build: header.build,
                timestamp: header.timestamp,
                min_index: header.min_index,
                max_index: header.max_index,
                locale: header.locale,
                copy_table_size: header.copy_table_size,
            },
        )
        .unwrap();
    let bytes = output.into_inner();
    let parser2 = DbcParser::parse_bytes(&bytes)
        .unwrap()
        .with_schema({
            let mut schema = Schema::new("Item");
            for i in 0..header.field_count {
                schema.add_field(SchemaField::new(format!("Field{i}"), FieldType::UInt32));
            }
            schema
        })
        .unwrap();
    assert_eq!(parser2.version(), DbcVersion::WDB2);
    assert_eq!(parser2.header().record_count, header.record_count);
    let records2 = parser2.parse_records().unwrap();
    assert_eq!(before, record_to_strings(&records2));
}

#[test]
fn test_real_dbc_version_conversions() {
    use wow_cdbc::{DbcVersion, Wdb2WriteOptions, Wdb5WriteOptions};

    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let vanilla_path = dir.join("vanilla/AnimationData.dbc");
    let item_path = dir.join("mop/Item.db2");
    let mut tested = 0usize;

    if vanilla_path.exists() {
        let data = std::fs::read(&vanilla_path).unwrap();
        let schema = animation_data_schema();
        let parser = DbcParser::parse_bytes(&data)
            .unwrap()
            .with_schema(schema.clone())
            .unwrap();
        let records = parser.parse_records().unwrap();
        let before = record_to_strings(&records);

        let convert_and_check = |version: DbcVersion, bytes: Vec<u8>| {
            let reparsed = DbcParser::parse_bytes(&bytes)
                .unwrap()
                .with_schema(schema.clone())
                .unwrap();
            assert_eq!(reparsed.version(), version, "AnimationData version");
            assert_eq!(
                reparsed.header().record_count,
                parser.header().record_count,
                "AnimationData record count"
            );
            let after_records = reparsed.parse_records().unwrap();
            assert_eq!(
                before,
                record_to_strings(&after_records),
                "AnimationData records after -> {version:?}"
            );
        };

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records(&records)
            .unwrap();
        convert_and_check(DbcVersion::WDBC, out.into_inner());

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records_wdb2(
                &records,
                Wdb2WriteOptions {
                    table_hash: 0x12345678,
                    build: 8125,
                    timestamp: 0xAABBCCDD,
                    ..Default::default()
                },
            )
            .unwrap();
        convert_and_check(DbcVersion::WDB2, out.into_inner());

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records_wdb2(
                &records,
                Wdb2WriteOptions {
                    table_hash: 0x12345678,
                    build: 15050,
                    timestamp: 0xAABBCCDD,
                    min_index: 0,
                    max_index: 0,
                    locale: 0,
                    copy_table_size: 0,
                },
            )
            .unwrap();
        convert_and_check(DbcVersion::WDB2, out.into_inner());

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records_wdb5(
                &records,
                Wdb5WriteOptions {
                    table_hash: 0x11111111,
                    layout_hash: 0x22222222,
                    min_id: 0,
                    max_id: 0,
                    locale: 0,
                    flags: 0,
                    id_index: 0,
                },
            )
            .unwrap();
        convert_and_check(DbcVersion::WDB5, out.into_inner());
        tested += 1;
    } else {
        eprintln!(
            "skipping missing real DBC fixture: {}",
            vanilla_path.display()
        );
    }

    if item_path.exists() {
        let data = std::fs::read(&item_path).unwrap();
        let mut schema = Schema::new("Item");
        for i in 0..8 {
            schema.add_field(SchemaField::new(format!("Field{i}"), FieldType::UInt32));
        }
        let parser = DbcParser::parse_bytes(&data)
            .unwrap()
            .with_schema(schema.clone())
            .unwrap();
        assert_eq!(parser.version(), DbcVersion::WDB2);
        let records = parser.parse_records().unwrap();
        let before = record_to_strings(&records);

        let convert_and_check = |version: DbcVersion, bytes: Vec<u8>| {
            let reparsed = DbcParser::parse_bytes(&bytes)
                .unwrap()
                .with_schema(schema.clone())
                .unwrap();
            assert_eq!(reparsed.version(), version, "Item version");
            assert_eq!(
                reparsed.header().record_count,
                parser.header().record_count,
                "Item record count"
            );
            let after_records = reparsed.parse_records().unwrap();
            assert_eq!(
                before,
                record_to_strings(&after_records),
                "Item records after -> {version:?}"
            );
        };

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records(&records)
            .unwrap();
        convert_and_check(DbcVersion::WDBC, out.into_inner());

        let mut out = Cursor::new(Vec::new());
        DbcWriter::new(&mut out)
            .with_schema(schema.clone())
            .write_records_wdb5(
                &records,
                Wdb5WriteOptions {
                    table_hash: 0x33333333,
                    layout_hash: 0x44444444,
                    min_id: 0,
                    max_id: 0,
                    locale: 0,
                    flags: 0,
                    id_index: 0,
                },
            )
            .unwrap();
        convert_and_check(DbcVersion::WDB5, out.into_inner());
        tested += 1;
    } else {
        eprintln!("skipping missing real DBC fixture: {}", item_path.display());
    }

    if tested == 0 {
        eprintln!("no real DBC fixtures present under {}", dir.display());
    }
}

#[test]
fn test_writer_preserves_unresolved_string_offsets() {
    let mut data = Vec::new();
    data.extend_from_slice(b"WDBC");
    data.extend_from_slice(&3u32.to_le_bytes()); // record_count
    data.extend_from_slice(&2u32.to_le_bytes()); // field_count
    data.extend_from_slice(&8u32.to_le_bytes()); // record_size
    data.extend_from_slice(&7u32.to_le_bytes()); // string_block_size
    for (id, name_offset) in [(1u32, 1u32), (2, 0xFFFF_FFFF), (3, 0xFFFF_FFE3)] {
        data.extend_from_slice(&id.to_le_bytes());
        data.extend_from_slice(&name_offset.to_le_bytes());
    }
    data.extend_from_slice(b"\0Alpha\0");

    let mut schema = Schema::new("Unresolved");
    schema.add_field(SchemaField::new("ID", FieldType::UInt32));
    schema.add_field(SchemaField::new("Name", FieldType::String));
    schema.set_key_field("ID");

    let parser = DbcParser::parse_bytes(&data)
        .unwrap()
        .with_schema(schema.clone())
        .unwrap();
    let records = parser.parse_records().unwrap();
    let mut output = Cursor::new(Vec::new());
    DbcWriter::new(&mut output)
        .with_schema(schema)
        .write_records(&records)
        .unwrap();
    assert_eq!(data, output.into_inner());
}

#[test]
fn test_raw_parse_rejects_mixed_width_records() {
    let mut data = Vec::new();
    data.extend_from_slice(b"WDBC");
    data.extend_from_slice(&1u32.to_le_bytes()); // record_count
    data.extend_from_slice(&2u32.to_le_bytes()); // field_count
    data.extend_from_slice(&6u32.to_le_bytes()); // record_size (not field_count * 4)
    data.extend_from_slice(&1u32.to_le_bytes()); // string_block_size
    data.extend_from_slice(&[0u8; 6]);
    data.push(0);

    let parser = DbcParser::parse_bytes(&data).unwrap();
    let err = parser.parse_records().unwrap_err();
    assert!(
        matches!(err, wow_cdbc::Error::InvalidHeader(_)),
        "expected InvalidHeader, got {err:?}"
    );
}
