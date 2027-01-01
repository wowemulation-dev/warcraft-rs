//! Regression tests against shipped 1.60.1/71619
//! `GroundEffectDoodad.db2` (FDID 1308057, layout `CFD94A21`).

use std::path::PathBuf;
use wow_cdbc::{
    GROUND_EFFECT_DOODAD_DB2_FIELD_COUNT, GROUND_EFFECT_DOODAD_DB2_LAYOUT_HASH, Wdc5Table,
    parse_ground_effect_doodad_records,
};

fn shipped_table() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/shipped_1_60_1/GroundEffectDoodad.db2");
    std::fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn shipped_ground_effect_doodad_table_is_cfd94a21() {
    let original = shipped_table();
    let table = Wdc5Table::parse_bytes(&original).expect("parse GroundEffectDoodad");
    let header = table.header();
    assert_eq!(header.layout_hash, GROUND_EFFECT_DOODAD_DB2_LAYOUT_HASH);
    assert_eq!(
        header.field_count as usize,
        GROUND_EFFECT_DOODAD_DB2_FIELD_COUNT
    );
    assert_eq!(header.record_count, 428);
    let records = parse_ground_effect_doodad_records(&table).expect("typed records");
    assert_eq!(records.len(), 436);
    assert!(
        records
            .iter()
            .all(|record| record.terrain_color_grading_ramp_id == 0)
    );
    let first = *records.first().expect("first record");
    assert_eq!(first.id, 1);
    assert_eq!(first.model_file_data_id, 218_809);
    assert_eq!(first.flags, 0);
    assert_eq!(first.anim_scale, 1.0);
    assert_eq!(first.push_scale, 1.0);
    assert_eq!(first.size_variation_min, 0.67);
    assert_eq!(first.size_variation_max, 1.33);
    assert_eq!(first.rotation_variation_min, 0.0);
    assert_eq!(first.rotation_variation_max, 360.0);
    assert_eq!(first.terrain_color_grading_ramp_id, 0);
    assert!(first.size_variation_min <= first.size_variation_max);
    assert!(first.rotation_variation_min <= first.rotation_variation_max);
    // Copy row 14 is present with a resolved model row.
    let row14 = records
        .iter()
        .find(|record| record.id == 14)
        .expect("copy row 14");
    assert_eq!(row14.model_file_data_id, 218_811);
    let table_view = wow_cdbc::GroundEffectDoodadTable::parse_bytes(&original).expect("table");
    assert_eq!(table_view.len(), 436);
    assert!(table_view.get(1).is_some());
    assert!(table_view.get(999_999).is_none());
    let row5127 = table_view.get(5_127).expect("row 5127");
    assert!(row5127.aligns_to_normal());
    assert_eq!(row5127.model_file_data_id, 218_899);
    let row5151 = table_view.get(5_151).expect("row 5151");
    assert_eq!(row5151.flags, 1);
    assert_eq!(row5151.model_file_data_id, 8_164_375);
    let roundtrip = table.to_bytes().expect("rewrite table");
    assert_eq!(roundtrip, original);
}
