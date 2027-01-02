//! Regression tests against the shipped 1.60.1/71619 DayNight WDC5 tables
//! extracted from the live CDN build (`BuildConfig`
//! `2544a6cbf19971cf97258bcc87b3285c`, `CDNConfig`
//! `3a7c581f9d4f0c94f5a827e378f3dfc1`).

use std::collections::HashSet;
use std::path::PathBuf;
use wow_cdbc::{
    Wdc5Table, parse_light_data_records, parse_light_params_records,
    parse_light_world_shadow_records, parse_ssao_settings_records, parse_world_shadow_records,
};

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/shipped_1_60_1")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn shipped_daynight_tables_round_trip_byte_exact() {
    for name in [
        "LightData.db2",
        "LightParams.db2",
        "LightWorldShadow.db2",
        "SSAOSettings.db2",
        "WorldShadow.db2",
        "TactKey.db2",
        "TactKeyLookup.db2",
    ] {
        let original = fixture(name);
        let table = Wdc5Table::parse_bytes(&original).expect("parse shipped table");
        let rewritten = table.to_bytes().expect("write shipped table");
        assert_eq!(rewritten, original, "{name} writer output changed bytes");
    }
}

#[test]
fn shipped_daynight_typed_tables_resolve_copies_and_relations() {
    let light_data_table =
        Wdc5Table::parse_bytes(&fixture("LightData.db2")).expect("parse LightData");
    let light_params_table =
        Wdc5Table::parse_bytes(&fixture("LightParams.db2")).expect("parse LightParams");
    let world_shadow_table =
        Wdc5Table::parse_bytes(&fixture("WorldShadow.db2")).expect("parse WorldShadow");
    let ssao_table =
        Wdc5Table::parse_bytes(&fixture("SSAOSettings.db2")).expect("parse SSAOSettings");
    let lws_table =
        Wdc5Table::parse_bytes(&fixture("LightWorldShadow.db2")).expect("parse LightWorldShadow");

    assert_eq!(light_data_table.header().record_count, 6057);
    assert_eq!(light_data_table.header().field_count, 63);
    assert_eq!(light_data_table.header().layout_hash, 0x360d_a016);
    assert_eq!(
        light_data_table.sections()[0].parent_lookup_data_size,
        48_468
    );
    let relationship = light_data_table
        .relationship(0)
        .expect("LightData relationship block");
    assert_eq!(relationship.count, 6057);
    assert_eq!(relationship.pairs.len(), 6057);
    assert_eq!(light_data_table.relation_parent(0), Some(500));

    let light_data = parse_light_data_records(&light_data_table).expect("typed LightData");
    assert_eq!(light_data.len(), 6057);
    assert_eq!(light_data[0].id, 22783);
    assert_eq!(light_data[0].light_param_id, 500);
    assert_eq!(light_data[0].time, 0);
    assert_eq!(light_data[0].direct_color, 0x00f2_a471);
    assert_eq!(light_data[0].ambient_color, 0x002d_5a87);
    assert!((light_data[0].fog_density - 4.5).abs() < f32::EPSILON);
    assert!((light_data[0].fog_end - 16000.0).abs() < f32::EPSILON);
    let last = light_data.last().expect("last LightData");
    assert_eq!(last.id, 76872);
    assert_eq!(last.light_param_id, 7930);
    assert_eq!(last.time, 2580);
    assert!(
        light_data
            .iter()
            .find(|row| row.id == 43309)
            .is_some_and(|row| row.light_param_id == 226
                && row.time == 1440
                && row.shadow_opacity == 0x0087_8787)
    );

    let params = parse_light_params_records(&light_params_table).expect("typed LightParams");
    assert_eq!(light_params_table.record_count(), 405);
    assert_eq!(light_params_table.copy_table().len(), 482);
    assert_eq!(params.len(), 887);
    let ids: HashSet<u32> = params.iter().map(|row| row.id).collect();
    assert_eq!(ids.len(), 887);
    let params_6 = params
        .iter()
        .find(|row| row.id == 6)
        .expect("LightParams row 6");
    let params_7 = params
        .iter()
        .find(|row| row.id == 7)
        .expect("LightParams copy 7");
    assert_eq!(params_7.light_skybox_id, params_6.light_skybox_id);
    assert_eq!(params_7.glow, params_6.glow);
    assert!(
        params
            .iter()
            .any(|row| row.id == 1 && row.light_skybox_id == 3)
    );
    assert!(params.iter().any(|row| row.id == 6802
        && row.ssao_settings_id == 116
        && row.flags == 524
        && (row.glow - 0.05).abs() < 1e-6));
    let light_param_ids: HashSet<u32> = light_data
        .iter()
        .map(|row| u32::from(row.light_param_id))
        .collect();
    assert!(light_param_ids.iter().all(|id| ids.contains(id)));

    let world_shadow = parse_world_shadow_records(&world_shadow_table).expect("typed shadows");
    assert_eq!(world_shadow_table.record_count(), 1);
    assert_eq!(world_shadow_table.copy_table().len(), 6);
    assert_eq!(world_shadow.len(), 7);
    assert_eq!(
        world_shadow.iter().map(|row| row.id).collect::<Vec<_>>(),
        vec![404, 467, 470, 593, 706, 1057, 1132]
    );
    for row in &world_shadow {
        assert_eq!(row.field_10_0_2_46144_000, [0.0, 0.0]);
        assert_eq!(row.texture_id, 0);
        assert_eq!(row.field_10_0_2_46144_002, 1000);
        assert!((row.field_10_0_2_46144_003 - 1.0).abs() < f32::EPSILON);
    }

    let ssao = parse_ssao_settings_records(&ssao_table).expect("typed SSAO");
    assert_eq!(ssao_table.record_count(), 7);
    assert_eq!(ssao_table.copy_table(), &[(117, 116)]);
    assert_eq!(ssao.len(), 8);
    let ssao_117 = ssao
        .iter()
        .find(|row| row.id == 117)
        .expect("SSAO copy 117");
    assert!((ssao_117.radius - 1.0).abs() < f32::EPSILON);
    assert!((ssao_117.shadow_mult - 3.0).abs() < f32::EPSILON);
    assert!((ssao_117.shadow_power - 3.0).abs() < f32::EPSILON);
    assert!((ssao_117.shadow_clamp - 1.0).abs() < f32::EPSILON);

    let lws = parse_light_world_shadow_records(&lws_table).expect("typed LightWorldShadow");
    assert_eq!(lws_table.header().layout_hash, 0xa909_cb00);
    assert_eq!(lws_table.header().field_count, 2);
    assert_eq!(
        lws.iter()
            .map(|row| (
                row.id,
                row.world_shadow_id,
                row.light_data_id,
                row.light_param_id
            ))
            .collect::<Vec<_>>(),
        vec![
            (367, 404, 65991, 6563),
            (429, 467, 66813, 6670),
            (432, 470, 66824, 6671),
            (553, 593, 67056, 6691),
            (659, 706, 67217, 6705),
            (1001, 1057, 69709, 7153),
            (1073, 1132, 70790, 7300),
        ]
    );
    let light_data_ids: HashSet<u32> = light_data.iter().map(|row| row.id).collect();
    let world_shadow_ids: HashSet<u32> = world_shadow.iter().map(|row| row.id).collect();
    assert!(
        lws.iter()
            .all(|row| light_data_ids.contains(&row.light_data_id)
                && world_shadow_ids.contains(&row.world_shadow_id)
                && ids.contains(&row.light_param_id))
    );
}

#[test]
fn shipped_tactkey_table_reads_wide_keys() {
    let table = Wdc5Table::parse_bytes(&fixture("TactKey.db2")).expect("parse TactKey");
    assert_eq!(table.record_count(), 71);
    assert_eq!(table.record_id(0).expect("id"), 15);
    let key = table.read_field_bytes(0, 0).expect("wide TactKey bytes");
    assert_eq!(key.len(), 16);
    assert_eq!(
        key.iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        "bdc51862abed79b2de48c8e7e66c6200"
    );
}
