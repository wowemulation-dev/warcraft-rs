//! Regression tests against shipped 1.60.1/71619
//! `TerrainColorGradingRamp.db2` (FDID 3501705, layout `A22946B5`).

use std::path::PathBuf;
use wow_cdbc::{
    TERRAIN_COLOR_GRADING_RAMP_FIELD_COUNT, TERRAIN_COLOR_GRADING_RAMP_LAYOUT_HASH, Wdc5Table,
    parse_terrain_color_grading_ramp_records,
};

fn shipped_table() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/shipped_1_60_1/TerrainColorGradingRamp.db2");
    std::fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

fn table_view_get(
    records: &[wow_cdbc::TerrainColorGradingRampDb2Record],
    id: u32,
) -> wow_cdbc::TerrainColorGradingRampDb2Record {
    *records
        .iter()
        .find(|record| record.id == id)
        .unwrap_or_else(|| panic!("missing ramp row {id}"))
}

#[test]
fn shipped_terrain_color_grading_ramp_table_is_a22946b5() {
    let original = shipped_table();
    let table = Wdc5Table::parse_bytes(&original).expect("parse TerrainColorGradingRamp");
    let header = table.header();
    assert_eq!(header.layout_hash, TERRAIN_COLOR_GRADING_RAMP_LAYOUT_HASH);
    assert_eq!(
        header.field_count as usize,
        TERRAIN_COLOR_GRADING_RAMP_FIELD_COUNT
    );
    assert_eq!(header.record_count, 4);
    let records = parse_terrain_color_grading_ramp_records(&table).expect("typed records");
    assert_eq!(records.len(), 7);
    let row4 = table_view_get(&records, 4);
    assert_eq!(row4.min, 10);
    assert_eq!(row4.max, 300);
    assert_eq!(row4.texture0, 3_745_031);
    assert_eq!(row4.texture1, 3_723_732);
    let min_log = 10.0_f32.log2();
    let max_log = 300.0_f32.log2();
    let expected_scale = 1.0 / (max_log - min_log);
    assert!((row4.ramp_scale() - expected_scale).abs() < 1.0e-7);
    assert!((row4.ramp_offset() + min_log * expected_scale).abs() < 1.0e-6);
    let row13 = table_view_get(&records, 13);
    assert_eq!(row13.min, 0);
    assert_eq!(row13.max, 0);
    assert_eq!(row13.texture0, 0);
    assert_eq!(row13.texture1, 0);
    assert_eq!(row13.ramp_scale(), 16_384.0);
    let min_field_log = wow_cdbc::TERRAIN_COLOR_GRADING_RAMP_MIN_FIELD.log2();
    assert_eq!(min_field_log, -14.0);
    assert!((row13.ramp_offset() - (-min_field_log * 16_384.0)).abs() < 1.0);
    assert_eq!(table_view_get(&records, 7).texture0, 3_745_032);
    assert_eq!(table_view_get(&records, 10).texture0, 3_745_033);
    let table_view = wow_cdbc::TerrainColorGradingRampTable::parse_bytes(&original).expect("table");
    assert_eq!(table_view.len(), 7);
    assert!(!table_view.is_empty());
    assert!(table_view.get(4).is_some());
    assert!(table_view.get(999_999).is_none());
    let roundtrip = table.to_bytes().expect("rewrite table");
    assert_eq!(roundtrip, original);
}
