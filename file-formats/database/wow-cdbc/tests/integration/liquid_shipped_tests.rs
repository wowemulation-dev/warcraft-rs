//! Regression tests against the shipped 1.60.1/71619 Liquid DB2 tables.

use std::fs;
use std::path::PathBuf;
use wow_cdbc::{
    LIQUID_MATERIAL_LAYOUT_HASH, LIQUID_OBJECT_LAYOUT_HASH, LIQUID_TYPE_LAYOUT_HASH, Wdc5Table,
    parse_liquid_material_records, parse_liquid_object_records, parse_liquid_type_records,
};

fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("tests/fixtures/shipped_1_60_1").join(name);
    fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

#[test]
fn shipped_liquid_tables_round_trip_byte_exact() {
    for name in ["LiquidType.db2", "LiquidObject.db2", "LiquidMaterial.db2"] {
        let original = fixture(name);
        let table = Wdc5Table::parse_bytes(&original).expect("parse shipped table");
        let rewritten = table.to_bytes().expect("write shipped table");
        assert_eq!(rewritten, original, "{name}");
    }
}

#[test]
fn shipped_liquid_tables_decode_typed_rows() {
    let type_table = Wdc5Table::parse_bytes(&fixture("LiquidType.db2")).expect("parse LiquidType");
    assert_eq!(type_table.header().layout_hash, LIQUID_TYPE_LAYOUT_HASH);
    let types = parse_liquid_type_records(&type_table).expect("parse LiquidType rows");
    assert_eq!(types.len(), 57);
    let water = types.iter().find(|row| row.id == 1).expect("row 1");
    assert_eq!(water.name, "Water");
    assert_eq!(water.textures[0], "XTextures\\river\\lake_a.%d.blp");
    assert_eq!(water.textures[2], "XTextures\\ocean\\newoceanbump.blp");
    assert_eq!(water.frame_counts[0], 30);
    assert_eq!(water.flags, 15);
    assert_eq!(water.sound_bank, 0);
    assert_eq!(water.sound_id, 1111);
    assert_eq!(water.material_id, 1);
    assert_eq!(water.colors, [0, 0, 0]);
    assert_eq!(water.floats[0], 1.0);
    assert_eq!(water.floats[4], 2.5);
    assert_eq!(water.floats[5], 90.0);
    assert_eq!(water.ints, [0, 1250, 0, 0]);
    let ocean = types.iter().find(|row| row.id == 2).expect("row 2");
    assert_eq!(ocean.name, "Ocean");
    assert_eq!(ocean.textures[0], "XTextures\\ocean\\ocean_h.%d.blp");
    assert_eq!(ocean.max_darken_depth, 30.0);
    assert_eq!(ocean.fog_darken_intensity, 0.5);
    assert_eq!(ocean.material_id, 1);
    let lake = types.iter().find(|row| row.id == 1240).expect("row 1240");
    assert_eq!(lake.name, "PBRWater - Generic - Lake");
    assert_eq!(lake.material_id, 130);
    assert_eq!(lake.flags, 4111);
    assert_eq!(lake.frame_counts, [0; 6]);
    assert_eq!(lake.colors[0], 0xff5f_b7d4);
    assert_eq!(lake.colors[1], 0xff9b_bfec);
    assert_eq!(lake.colors[2], 0xff71_b2dc);
    assert!(lake.coefficients.iter().any(|value| *value != 0.0));
    let river = types.iter().find(|row| row.id == 1288).expect("row 1288");
    assert_eq!(river.name, "PBRWater - Generic - River");
    assert_eq!(river.material_id, 130);
    assert_eq!(river.colors, lake.colors);

    let object_table =
        Wdc5Table::parse_bytes(&fixture("LiquidObject.db2")).expect("parse LiquidObject");
    assert_eq!(object_table.header().layout_hash, LIQUID_OBJECT_LAYOUT_HASH);
    let objects = parse_liquid_object_records(&object_table).expect("parse LiquidObject rows");
    assert_eq!(objects.len(), 1270);
    let first = objects.iter().find(|row| row.id == 5921).expect("row 5921");
    assert_eq!(first.liquid_type_id, 5);
    assert_eq!(first.fishable, 1);
    assert_eq!(first.reflection, 0);
    assert_eq!(first.flow_direction, 0.0);
    assert_eq!(first.flow_speed, 0.0);

    let material_table =
        Wdc5Table::parse_bytes(&fixture("LiquidMaterial.db2")).expect("parse LiquidMaterial");
    assert_eq!(
        material_table.header().layout_hash,
        LIQUID_MATERIAL_LAYOUT_HASH
    );
    let materials =
        parse_liquid_material_records(&material_table).expect("parse LiquidMaterial rows");
    assert_eq!(materials.len(), 5);
    let lookup = |id| {
        materials
            .iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("material {id}"))
    };
    assert_eq!((lookup(1).flags, lookup(1).lvf), (1, 0));
    assert_eq!((lookup(2).flags, lookup(2).lvf), (0, 1));
    assert_eq!((lookup(13).flags, lookup(13).lvf), (1, 3));
    assert_eq!((lookup(130).flags, lookup(130).lvf), (1, 0));
    assert_eq!((lookup(146).flags, lookup(146).lvf), (1, 1));
}
