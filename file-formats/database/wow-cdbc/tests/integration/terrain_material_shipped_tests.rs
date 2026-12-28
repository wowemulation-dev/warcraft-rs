//! Regression tests against shipped 1.60.1/71619 `TerrainMaterial.db2` and
//! `LightParamsLightShaft.db2` WDC5 tables extracted from the live CDN build
//! (`BuildConfig` `2544a6cbf19971cf97258bcc87b3285c`).

use std::collections::HashSet;
use std::path::PathBuf;
use wow_cdbc::{
    LIGHT_PARAMS_LIGHT_SHAFT_LAYOUT_HASH, LIGHT_SHAFT_LAYOUT_HASH,
    TERRAIN_MATERIAL_DB2_LAYOUT_HASH, Wdc5Table, parse_light_data_records,
    parse_light_params_light_shaft_records, parse_light_shaft_records,
    parse_terrain_material_records,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/shipped_1_60_1")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn shipped_terrain_material_and_light_shaft_tables_round_trip_byte_exact() {
    for name in [
        "TerrainMaterial.db2",
        "LightParamsLightShaft.db2",
        "LightShaft.db2",
    ] {
        let original = fixture(name);
        let table = Wdc5Table::parse_bytes(&original).expect("parse shipped table");
        let rewritten = table.to_bytes().expect("write shipped table");
        assert_eq!(rewritten, original, "{name} writer output changed bytes");
    }
}

#[test]
fn shipped_terrain_material_wdc5_resolves_copies_and_env_maps() {
    let table =
        Wdc5Table::parse_bytes(&fixture("TerrainMaterial.db2")).expect("parse TerrainMaterial");
    let header = table.header();
    assert_eq!(header.layout_hash, TERRAIN_MATERIAL_DB2_LAYOUT_HASH);
    assert_eq!(header.layout_hash, 0xe1d9_583a);
    assert_eq!(header.field_count, 3);
    assert_eq!(header.record_count, 28);
    assert_eq!(header.record_size, 7);
    assert_eq!(table.copy_table().len(), 5);
    let records = parse_terrain_material_records(&table).expect("typed TerrainMaterial");
    assert_eq!(records.len(), 33);
    let ids: HashSet<u32> = records.iter().map(|row| row.id).collect();
    assert_eq!(ids.len(), 33);
    let row = |id: u32| {
        records
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("missing TerrainMaterial row {id}"))
    };
    assert_eq!(row(33).shader, 2);
    assert_eq!(row(33).env_map_diffuse_file_data_id, 355_692);
    assert_eq!(row(33).env_map_specular_file_data_id, 0);
    assert_eq!(row(61).shader, 0);
    assert_eq!(row(61).env_map_diffuse_file_data_id, 407_234);
    assert_eq!(row(61).env_map_specular_file_data_id, 407_235);
    assert_eq!(row(105).shader, 3);
    assert_eq!(row(105).env_map_diffuse_file_data_id, 971_115);
    assert_eq!(row(105).env_map_specular_file_data_id, 987_743);
    assert_eq!(row(108).shader, 3);
    assert_eq!(row(108).env_map_diffuse_file_data_id, 303_951);
    assert_eq!(row(109).shader, 2);
    assert_eq!(row(109).env_map_diffuse_file_data_id, 303_952);
    assert_eq!(
        *row(98),
        wow_cdbc::TerrainMaterialDb2Record { id: 98, ..*row(64) }
    );
    assert_eq!(
        *row(246),
        wow_cdbc::TerrainMaterialDb2Record {
            id: 246,
            ..*row(242)
        }
    );
    assert!(records.iter().all(|row| row.shader <= 3));
    assert_eq!(row(61).shader_variant(), Some(2));
    assert_eq!(row(64).shader_variant(), Some(3));
    assert_eq!(row(33).shader_variant(), Some(4));
    assert_eq!(row(108).shader_variant(), Some(5));
    assert!(row(33).uses_opaque_black_fallback());
    assert!(!row(61).uses_opaque_black_fallback());
    assert!(!row(120).uses_opaque_black_fallback());
    assert!(row(64).uses_opaque_black_fallback());
    assert!(row(117).uses_opaque_black_fallback());
    assert!(row(234).uses_opaque_black_fallback());
    assert!(row(36).uses_opaque_black_fallback());
    assert_eq!(row(117).env_map_diffuse_file_data_id, 0);
    assert_eq!(row(120).env_map_diffuse_file_data_id, 0);
    assert_eq!(row(36).env_map_diffuse_file_data_id, 355_555);
}

#[test]
fn shipped_light_params_light_shaft_resolves_relationship_parents() {
    let table = Wdc5Table::parse_bytes(&fixture("LightParamsLightShaft.db2"))
        .expect("parse LightParamsLightShaft");
    let header = table.header();
    assert_eq!(header.layout_hash, LIGHT_PARAMS_LIGHT_SHAFT_LAYOUT_HASH);
    assert_eq!(header.layout_hash, 0xfbb1_13fa);
    assert_eq!(header.field_count, 2);
    assert_eq!(table.relation_parent(0), Some(6563));
    assert_eq!(table.relation_parent(6), Some(7300));
    assert_eq!(table.relation_parent(7), Some(7140));
    let records =
        parse_light_params_light_shaft_records(&table).expect("typed LightParamsLightShaft");
    assert_eq!(
        records
            .iter()
            .map(|row| (
                row.id,
                row.light_shaft_id,
                row.light_data_id,
                row.light_param_id
            ))
            .collect::<Vec<_>>(),
        vec![
            (801, 889, 65991, 6563),
            (871, 959, 66813, 6670),
            (872, 960, 66824, 6671),
            (992, 1082, 67056, 6691),
            (1091, 1187, 67217, 6705),
            (1443, 1546, 69709, 7153),
            (1512, 1616, 70790, 7300),
            (1714, 1818, 69645, 7140),
        ]
    );
    let light_data_table =
        Wdc5Table::parse_bytes(&fixture("LightData.db2")).expect("parse LightData");
    let light_data_ids: HashSet<u32> = parse_light_data_records(&light_data_table)
        .expect("typed LightData")
        .into_iter()
        .map(|row| row.id)
        .collect();
    let light_data_ids_from_table: HashSet<u32> = (0..light_data_table.record_count())
        .map(|row| light_data_table.record_id(row).expect("LightData id"))
        .collect();
    assert!(records.iter().all(|row| {
        light_data_ids.contains(&row.light_data_id)
            || light_data_ids_from_table.contains(&row.light_data_id)
    }));
}

#[test]
fn shipped_light_shaft_table_resolves_copies_and_shaft_values() {
    let table = Wdc5Table::parse_bytes(&fixture("LightShaft.db2")).expect("parse LightShaft");
    let header = table.header();
    assert_eq!(header.layout_hash, LIGHT_SHAFT_LAYOUT_HASH);
    assert_eq!(header.layout_hash, 0xc22f_4fd9);
    assert_eq!(header.field_count, 3);
    assert_eq!(header.record_count, 2);
    assert_eq!(table.copy_table().len(), 6);
    let records = parse_light_shaft_records(&table).expect("typed LightShaft");
    assert_eq!(records.len(), 8);
    let row = |id: u32| {
        records
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("missing LightShaft row {id}"))
    };
    assert_eq!(row(889).color, 0);
    assert_eq!(row(889).field_11_0_0_54210_001, 32.0);
    assert_eq!(row(889).field_11_0_0_54210_002, 0.75);
    assert_eq!(row(1818).color, 0);
    assert_eq!(row(1818).field_11_0_0_54210_001, 36.0);
    assert_eq!(row(1818).field_11_0_0_54210_002, 0.75);
    for copy in [959, 960, 1082, 1187, 1546, 1616] {
        assert_eq!(
            *row(copy),
            wow_cdbc::DayNightLightShaftRecord {
                id: copy,
                ..*row(889)
            }
        );
    }
    let relation_table = Wdc5Table::parse_bytes(&fixture("LightParamsLightShaft.db2"))
        .expect("parse LightParamsLightShaft");
    let relation = parse_light_params_light_shaft_records(&relation_table)
        .expect("typed LightParamsLightShaft");
    let shaft_ids: HashSet<u32> = records.iter().map(|row| row.id).collect();
    assert!(
        relation
            .iter()
            .all(|row| shaft_ids.contains(&row.light_shaft_id))
    );
}
