//! Integration tests for the WDT library

use std::io::Cursor;
use wow_wdt::chunks::maid::MaidSection;
use wow_wdt::{
    WdtFile, WdtReader, WdtWriter,
    chunks::{MaidChunk, Mai2Chunk, ModfEntry, MphdFlags, mphd::FileDataIds},
    conversion::{convert_wdt, get_conversion_summary},
    tile_to_world,
    version::WowVersion,
    world_to_tile,
};

/// Create a minimal valid WDT file in memory
fn create_minimal_wdt() -> Vec<u8> {
    let mut buffer = Vec::new();

    // MVER chunk
    buffer.extend(b"REVM"); // Magic
    buffer.extend(&4u32.to_le_bytes()); // Size
    buffer.extend(&18u32.to_le_bytes()); // Version

    // MPHD chunk
    buffer.extend(b"DHPM"); // Magic
    buffer.extend(&32u32.to_le_bytes()); // Size
    buffer.extend(&0u32.to_le_bytes()); // Flags
    buffer.extend(&[0u8; 28]); // Rest of MPHD

    // MAIN chunk
    buffer.extend(b"NIAM"); // Magic
    buffer.extend(&((64 * 64 * 8) as u32).to_le_bytes()); // Size
    buffer.extend(&vec![0u8; 64 * 64 * 8]); // Empty tile data

    buffer
}

#[test]
fn test_read_minimal_wdt() {
    let data = create_minimal_wdt();
    let mut reader = WdtReader::new(Cursor::new(data), WowVersion::Classic);
    let wdt = reader.read().unwrap();

    assert_eq!(wdt.mver.version, 18);
    assert_eq!(wdt.mphd.flags.bits(), 0);
    assert_eq!(wdt.count_existing_tiles(), 0);
    assert!(!wdt.is_wmo_only());
}

#[test]
fn test_write_and_read_terrain_map() {
    let mut wdt = WdtFile::new(WowVersion::WotLK);

    // Set some tiles as existing
    wdt.main.get_mut(10, 20).unwrap().set_has_adt(true);
    wdt.main.get_mut(10, 20).unwrap().area_id = 1519; // Stormwind
    wdt.main.get_mut(30, 40).unwrap().set_has_adt(true);
    wdt.main.get_mut(30, 40).unwrap().area_id = 1637; // Orgrimmar

    // Add empty MWMO (pre-Cataclysm terrain maps have this)
    wdt.mwmo = Some(wow_wdt::chunks::MwmoChunk::new());

    // Set some flags
    wdt.mphd.flags |= MphdFlags::ADT_HAS_MCCV | MphdFlags::ADT_HAS_BIG_ALPHA;

    // Write to buffer
    let mut buffer = Vec::new();
    let mut writer = WdtWriter::new(&mut buffer);
    writer.write(&wdt).unwrap();

    // Read back
    let mut reader = WdtReader::new(Cursor::new(buffer), WowVersion::WotLK);
    let read_wdt = reader.read().unwrap();

    // Verify
    assert_eq!(read_wdt.count_existing_tiles(), 2);
    assert_eq!(read_wdt.main.get(10, 20).unwrap().area_id, 1519);
    assert_eq!(read_wdt.main.get(30, 40).unwrap().area_id, 1637);
    assert!(read_wdt.mphd.flags.contains(MphdFlags::ADT_HAS_MCCV));
    assert!(read_wdt.mphd.flags.contains(MphdFlags::ADT_HAS_BIG_ALPHA));
    assert!(read_wdt.mwmo.is_some());
}

#[test]
fn test_write_and_read_wmo_only_map() {
    let mut wdt = WdtFile::new(WowVersion::Classic);

    // Set as WMO-only
    wdt.mphd.flags |= MphdFlags::WDT_USES_GLOBAL_MAP_OBJ;

    // Add WMO filename
    let mut mwmo = wow_wdt::chunks::MwmoChunk::new();
    mwmo.add_filename("World\\wmo\\Dungeon\\KL_Orgrimmar\\KL_Orgrimmar.wmo".to_string());
    wdt.mwmo = Some(mwmo);

    // Add MODF entry
    let mut modf = wow_wdt::chunks::ModfChunk::new();
    modf.add_entry(ModfEntry {
        id: 0,
        unique_id: 0xFFFFFFFF,
        position: [100.0, 200.0, 50.0],
        rotation: [0.0, 1.57, 0.0], // 90 degrees Y rotation
        lower_bounds: [-500.0, -500.0, -100.0],
        upper_bounds: [500.0, 500.0, 300.0],
        flags: 0,
        doodad_set: 0,
        name_set: 0,
        scale: 0, // Pre-Cataclysm scale
    });
    wdt.modf = Some(modf);

    // Write and read back
    let mut buffer = Vec::new();
    let mut writer = WdtWriter::new(&mut buffer);
    writer.write(&wdt).unwrap();

    let mut reader = WdtReader::new(Cursor::new(buffer), WowVersion::Classic);
    let read_wdt = reader.read().unwrap();

    // Verify
    assert!(read_wdt.is_wmo_only());
    assert!(read_wdt.mwmo.is_some());
    assert!(read_wdt.modf.is_some());

    let wmo_name = &read_wdt.mwmo.unwrap().filenames[0];
    assert!(wmo_name.contains("KL_Orgrimmar.wmo"));

    let modf_entry = &read_wdt.modf.unwrap().entries[0];
    assert_eq!(modf_entry.position[0], 100.0);
    assert_eq!(modf_entry.unique_id, 0xFFFFFFFF);
}

#[test]
fn test_bfa_format_with_maid() {
    let mut wdt = WdtFile::new(WowVersion::BfA);

    // Enable MAID
    wdt.mphd.flags |= MphdFlags::WDT_HAS_MAID;
    wdt.mphd.set_file_data_ids(FileDataIds {
        lgt: 1000,
        occ: 1001,
        fogs: 1002,
        mpv: 1003,
        tex: 1004,
        wdl: 1005,
        pd4: 1006,
    });

    // Create MAID chunk
    let mut maid = MaidChunk::new();
    maid.set(MaidSection::RootAdt, 10, 20, 777332).unwrap();
    maid.set(MaidSection::Obj0Adt, 10, 20, 777333).unwrap();
    maid.set(MaidSection::Obj1Adt, 10, 20, 777334).unwrap();
    maid.set(MaidSection::Tex0Adt, 10, 20, 777335).unwrap();
    wdt.maid = Some(maid);

    // Also set the tile in MAIN
    wdt.main.get_mut(10, 20).unwrap().set_has_adt(true);

    // Write and read back
    let mut buffer = Vec::new();
    let mut writer = WdtWriter::new(&mut buffer);
    writer.write(&wdt).unwrap();

    let mut reader = WdtReader::new(Cursor::new(buffer), WowVersion::BfA);
    let read_wdt = reader.read().unwrap();

    // Verify
    assert!(read_wdt.mphd.has_maid());
    assert_eq!(read_wdt.mphd.lgt_file_data_id, Some(1000));
    assert_eq!(read_wdt.mphd.pd4_file_data_id, Some(1006));

    let maid = read_wdt.maid.unwrap();
    assert_eq!(maid.get(MaidSection::RootAdt, 10, 20), Some(777332));
    assert_eq!(maid.get(MaidSection::Tex0Adt, 10, 20), Some(777335));
}

#[test]
fn test_mai2_roundtrip() {
    let mut wdt = WdtFile::new(WowVersion::BfA);
    wdt.mphd.flags |= MphdFlags::WDT_HAS_MAID;
    wdt.maid = Some(MaidChunk::new());
    let mut mai2 = Mai2Chunk::new();
    mai2.set_liquid_flow_texture(32, 48, 7_771_414).unwrap();
    wdt.mai2 = Some(mai2);

    let mut buffer = Vec::new();
    WdtWriter::new(&mut buffer).write(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(buffer), WowVersion::BfA);
    let read_wdt = reader.read().unwrap();
    let read_mai2 = read_wdt.mai2.expect("MAI2 chunk");
    assert_eq!(read_mai2.liquid_flow_texture(32, 48), Some(7_771_414));
}

#[test]
fn test_version_conversion_wotlk_to_cata() {
    let mut wdt = WdtFile::new(WowVersion::WotLK);

    // Pre-Cata terrain map with empty MWMO
    wdt.mwmo = Some(wow_wdt::chunks::MwmoChunk::new());
    wdt.main.get_mut(5, 5).unwrap().set_has_adt(true);

    // Convert to Cataclysm
    convert_wdt(&mut wdt, WowVersion::WotLK, WowVersion::Cataclysm).unwrap();

    // Verify changes
    assert!(wdt.mwmo.is_none()); // MWMO removed for terrain maps
    assert!(wdt.mphd.flags.contains(MphdFlags::UNK_FIRELANDS)); // Universal flag added
}

#[test]
fn test_version_conversion_legion_to_bfa() {
    let mut wdt = WdtFile::new(WowVersion::Legion);

    // Pre-BfA format
    wdt.mphd.flags |= MphdFlags::ADT_HAS_LIGHTING_VERTICES;

    // Convert to BfA
    convert_wdt(&mut wdt, WowVersion::Legion, WowVersion::BfA).unwrap();

    // Verify changes
    assert!(wdt.maid.is_some()); // MAID added
    assert!(wdt.mphd.has_maid());
    assert!(
        !wdt.mphd
            .flags
            .contains(MphdFlags::ADT_HAS_LIGHTING_VERTICES)
    ); // Deprecated flag removed
}

#[test]
fn test_coordinate_conversions() {
    // Test multiple coordinate pairs
    let test_cases = vec![
        ((0, 0), (17066.66, 17066.66)),     // Top-left
        ((63, 63), (-16533.33, -16533.33)), // Bottom-right
        ((32, 32), (0.0, 0.0)),             // Center
        ((16, 48), (-8533.33, 8533.33)),    // Random positions
    ];

    for ((tile_x, tile_y), (expected_x, expected_y)) in test_cases {
        let (world_x, world_y) = tile_to_world(tile_x, tile_y);

        // Check conversion with some tolerance for float precision
        assert!(
            (world_x - expected_x).abs() < 0.1,
            "World X mismatch for tile ({}, {}): expected {}, got {}",
            tile_x,
            tile_y,
            expected_x,
            world_x
        );
        assert!(
            (world_y - expected_y).abs() < 0.1,
            "World Y mismatch for tile ({}, {}): expected {}, got {}",
            tile_x,
            tile_y,
            expected_y,
            world_y
        );

        // Test reverse conversion
        let (calc_x, calc_y) = world_to_tile(world_x, world_y);
        assert_eq!(calc_x, tile_x);
        assert_eq!(calc_y, tile_y);
    }
}

#[test]
fn test_wdt_validation() {
    // Test valid WDT - Pre-Cataclysm terrain maps should have MWMO
    let mut valid_wdt = WdtFile::new(WowVersion::Classic);
    valid_wdt.mwmo = Some(wow_wdt::chunks::MwmoChunk::new()); // Add empty MWMO for pre-Cata
    let warnings = valid_wdt.validate();
    assert!(warnings.is_empty());

    // Test WMO-only without MWMO
    let mut invalid_wdt = WdtFile::new(WowVersion::Classic);
    invalid_wdt.mphd.flags |= MphdFlags::WDT_USES_GLOBAL_MAP_OBJ;
    let warnings = invalid_wdt.validate();
    assert!(warnings.iter().any(|w| w.contains("missing MWMO")));

    // Test MAID flag without MAID chunk
    let mut invalid_wdt2 = WdtFile::new(WowVersion::BfA);
    invalid_wdt2.mphd.flags |= MphdFlags::WDT_HAS_MAID;
    let warnings = invalid_wdt2.validate();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("MAID chunk should be present"))
    );
}

#[test]
fn test_conversion_summary() {
    // Test conversion summary generation
    let summary = get_conversion_summary(WowVersion::WotLK, WowVersion::Cataclysm, false);
    assert!(summary.iter().any(|s| s.contains("Remove empty MWMO")));
    assert!(summary.iter().any(|s| s.contains("Add universal flag")));

    let summary2 = get_conversion_summary(WowVersion::Legion, WowVersion::BfA, false);
    assert!(summary2.iter().any(|s| s.contains("Add MAID chunk")));

    let summary3 = get_conversion_summary(WowVersion::Classic, WowVersion::Classic, false);
    assert!(summary3.iter().any(|s| s.contains("No conversion needed")));
}

#[test]
fn test_real_wdt_conversions() {
    use std::fs;
    use std::path::PathBuf;

    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data");
    let sources = [
        ("vanilla/Azeroth.wdt", WowVersion::Classic),
        ("tbc/Expansion01.wdt", WowVersion::TBC),
        ("wotlk/Northrend.wdt", WowVersion::WotLK),
        ("cataclysm/Azeroth.wdt", WowVersion::Cataclysm),
        ("mop/Azeroth.wdt", WowVersion::MoP),
    ];
    let targets = [
        WowVersion::Classic,
        WowVersion::TBC,
        WowVersion::WotLK,
        WowVersion::Cataclysm,
        WowVersion::MoP,
    ];
    let mut tested = 0usize;
    for (relative, source_version) in sources {
        let path = dir.join(relative);
        if !path.exists() {
            continue;
        }
        let data = fs::read(&path).unwrap();
        let mut reader = WdtReader::new(Cursor::new(&data), source_version);
        let source = reader.read().unwrap();
        for target in targets {
            let mut converted = source.clone();
            convert_wdt(&mut converted, source_version, target).unwrap();
            let mut output = Vec::new();
            WdtWriter::new(&mut output).write(&converted).unwrap();
            let mut reader = WdtReader::new(Cursor::new(&output), target);
            let reparsed = reader.read().unwrap();
            if target >= WowVersion::Cataclysm {
                assert!(
                    reparsed.version() >= WowVersion::Cataclysm,
                    "{} -> {target}: detected {:?}",
                    relative,
                    reparsed.version()
                );
            } else {
                assert!(
                    reparsed.version() < WowVersion::Cataclysm,
                    "{} -> {target}: detected {:?}",
                    relative,
                    reparsed.version()
                );
            }
            assert_eq!(
                reparsed.count_existing_tiles(),
                source.count_existing_tiles(),
                "{} -> {target}: tile count",
                relative
            );
            for y in 0..64 {
                for x in 0..64 {
                    let a = source.main.get(x, y).unwrap();
                    let b = reparsed.main.get(x, y).unwrap();
                    assert_eq!(a, b, "{} -> {target}: tile {x},{y}", relative);
                }
            }
            if target < WowVersion::Cataclysm && !source.is_wmo_only() {
                assert!(reparsed.mwmo.is_some(), "{} -> {target}: MWMO", relative);
            }
            if target >= WowVersion::Cataclysm && !source.is_wmo_only() {
                assert!(
                    reparsed.mwmo.is_none(),
                    "{} -> {target}: MWMO removed",
                    relative
                );
                assert!(
                    reparsed.mphd.flags.contains(MphdFlags::UNK_FIRELANDS),
                    "{} -> {target}: universal flag",
                    relative
                );
            }
            if target < WowVersion::Cataclysm {
                assert!(
                    !reparsed.mphd.flags.contains(MphdFlags::UNK_FIRELANDS),
                    "{} -> {target}: universal flag removed",
                    relative
                );
            }
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real WDT fixtures present under {}", dir.display());
    }
}

#[test]
fn test_unknown_chunk_roundtrip_and_conversion() {
    let mut data = create_minimal_wdt();
    // Append an unknown chunk ('TEST' in on-disk reversed form).
    data.extend(b"TSET");
    data.extend(&5u32.to_le_bytes());
    data.extend(b"hello");

    let mut reader = WdtReader::new(Cursor::new(&data), WowVersion::Classic);
    let mut wdt = reader.read().unwrap();
    assert_eq!(wdt.unknown_chunks.len(), 1);
    assert_eq!(wdt.unknown_chunks[0].magic, *b"TSET");
    assert_eq!(wdt.unknown_chunks[0].data, b"hello");

    let mut output = Vec::new();
    WdtWriter::new(&mut output).write(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(&output), WowVersion::Classic);
    let reparsed = reader.read().unwrap();
    assert_eq!(reparsed.unknown_chunks, wdt.unknown_chunks);
    assert!(
        reparsed
            .validate()
            .iter()
            .any(|w| w.contains("Unknown chunk"))
    );

    // Conversion retains the unknown chunk.
    convert_wdt(&mut wdt, WowVersion::Classic, WowVersion::WotLK).unwrap();
    assert_eq!(wdt.unknown_chunks.len(), 1);
    let mut converted = Vec::new();
    WdtWriter::new(&mut converted).write(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(&converted), WowVersion::WotLK);
    let reparsed = reader.read().unwrap();
    assert_eq!(reparsed.unknown_chunks[0].data, b"hello");
}

#[test]
fn test_wdt_reader_rejects_truncated_chunk() {
    let mut data = create_minimal_wdt();
    data.extend(b"TSET");
    data.extend(&100u32.to_le_bytes());
    data.extend(b"short");

    let mut reader = WdtReader::new(Cursor::new(&data), WowVersion::Classic);
    let err = reader.read().unwrap_err();
    assert!(
        err.to_string().contains("exceeds remaining"),
        "unexpected error: {err}"
    );
}

#[test]
fn test_wdt_validate_rejects_invalid_main_shape() {
    let mut wdt = WdtFile::new(WowVersion::WotLK);
    wdt.mwmo = Some(wow_wdt::chunks::MwmoChunk::new());
    wdt.main.entries.pop();

    let warnings = wdt.validate();
    assert!(
        warnings.iter().any(|w| w.contains("Invalid MAIN chunk")),
        "warnings: {warnings:?}"
    );
}

#[test]
fn test_wdt_validate_wmo_only_reports_empty_mwmo() {
    let mut wdt = WdtFile::new(WowVersion::Classic);
    wdt.mphd.flags |= MphdFlags::WDT_USES_GLOBAL_MAP_OBJ;
    wdt.mwmo = Some(wow_wdt::chunks::MwmoChunk::new());
    wdt.modf = Some(wow_wdt::chunks::ModfChunk::new());

    let warnings = wdt.validate();
    assert!(
        warnings.iter().any(|w| w.contains("empty MWMO chunk")),
        "warnings: {warnings:?}"
    );
}

#[test]
fn test_wdt_write_checked_gates_invalid_mutations() {
    let data = create_minimal_wdt();
    let mut reader = WdtReader::new(Cursor::new(&data), WowVersion::Classic);
    let wdt = reader.read().unwrap();
    let mut output = Vec::new();
    WdtWriter::new(&mut output).write_checked(&wdt).unwrap();
    assert_eq!(output, data);

    let mut bad = wdt.clone();
    bad.mver.version = 17;
    let mut rejected = Vec::new();
    assert!(WdtWriter::new(&mut rejected).write_checked(&bad).is_err());
    assert!(rejected.is_empty());

    let mut bad_table = wdt.clone();
    bad_table.main.entries.pop();
    let mut rejected = Vec::new();
    assert!(
        WdtWriter::new(&mut rejected)
            .write_checked(&bad_table)
            .is_err()
    );
    assert!(rejected.is_empty());

    // Confirm raw writer remains available for low-level/raw round-trip paths.
    let mut raw = Vec::new();
    WdtWriter::new(&mut raw).write(&wdt).unwrap();
    assert_eq!(raw, data);
}

#[test]
fn test_new_terrain_wdt_version_layout() {
    let wotlk = WdtFile::new_terrain(WowVersion::WotLK);
    assert!(wotlk.mwmo.is_some());
    assert!(wotlk.mwmo.as_ref().unwrap().is_empty());
    assert!(wotlk.mphd.flags.contains(MphdFlags::ADT_HAS_MCCV));
    assert!(wotlk.mphd.flags.contains(MphdFlags::ADT_HAS_BIG_ALPHA));
    assert!(
        wotlk
            .mphd
            .flags
            .contains(MphdFlags::ADT_HAS_DOODADREFS_SORTED_BY_SIZE_CAT)
    );
    assert!(!wotlk.mphd.flags.contains(MphdFlags::UNK_FIRELANDS));
    assert!(wotlk.validate_structure().is_ok());

    let cata = WdtFile::new_terrain(WowVersion::Cataclysm);
    assert!(cata.mwmo.is_none());
    assert!(cata.mphd.flags.contains(MphdFlags::UNK_FIRELANDS));
    assert!(cata.validate_structure().is_ok());
}

#[test]
fn test_new_wmo_only_wdt_roundtrip() {
    let mut wdt = WdtFile::new_wmo_only(
        WowVersion::WotLK,
        "World\\wmo\\Dungeon\\KL_Orgrimmar\\KL_Orgrimmar.wmo",
    )
    .unwrap();
    assert!(wdt.is_wmo_only());
    let global = wdt.global_wmo().unwrap();
    assert_eq!(global.placement.unique_id, 0xFFFFFFFF);
    assert_eq!(global.placement.scale, 0);

    let mut output = Vec::new();
    WdtWriter::new(&mut output).write_checked(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(&output), WowVersion::WotLK);
    let reparsed = reader.read().unwrap();
    assert!(reparsed.is_wmo_only());
    assert_eq!(
        reparsed.global_wmo().unwrap().name,
        "World\\wmo\\Dungeon\\KL_Orgrimmar\\KL_Orgrimmar.wmo"
    );
    assert!(WdtFile::new_wmo_only(WowVersion::WotLK, "").is_err());

    let mut entry = ModfEntry::for_version(WowVersion::WotLK);
    entry.position = [10.0, -20.0, 30.0];
    wdt.set_global_wmo("World\\wmo\\test.wmo", entry).unwrap();
    let mut output = Vec::new();
    WdtWriter::new(&mut output).write_checked(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(&output), WowVersion::WotLK);
    let reparsed = reader.read().unwrap();
    let global = reparsed.global_wmo().unwrap();
    assert_eq!(global.name, "World\\wmo\\test.wmo");
    assert_eq!(global.placement.position, [10.0, -20.0, 30.0]);

    wdt.remove_global_wmo();
    assert!(!wdt.is_wmo_only());
    assert!(wdt.modf.is_none());
    assert!(wdt.mwmo.as_ref().is_some_and(|chunk| chunk.is_empty()));
}

#[test]
fn test_multi_global_wmo_and_unknown_chunk_authoring() {
    let mut wdt = WdtFile::new_wmo_only(WowVersion::Forever, "World\\wmo\\one.wmo").unwrap();
    let mut second = ModfEntry::for_version(WowVersion::Forever);
    second.position = [50.0, -25.0, 10.0];
    second.scale = 2048;
    let index = wdt
        .add_global_wmo_placement("World\\wmo\\two.wmo", second)
        .unwrap();
    assert_eq!(index, 1);
    assert_eq!(
        wdt.mwmo.as_ref().unwrap().filenames,
        vec![
            "World\\wmo\\one.wmo".to_string(),
            "World\\wmo\\two.wmo".to_string()
        ]
    );
    assert_eq!(wdt.modf.as_ref().unwrap().entries.len(), 2);
    assert!(wdt.add_global_wmo_placement("", second).is_err());

    let mut third = ModfEntry::for_version(WowVersion::Forever);
    third.position = [100.0, 0.0, 0.0];
    let index = wdt
        .add_global_wmo_placement("World\\wmo\\three.wmo", third)
        .unwrap();
    assert_eq!(index, 2);
    wdt.set_global_wmo_filename(1, "World\\wmo\\renamed.wmo")
        .unwrap();
    assert!(wdt.set_global_wmo_filename(3, "X").is_err());
    wdt.set_global_wmo_placement_wmo_name(2, "World\\wmo\\one.wmo")
        .unwrap();
    assert_eq!(wdt.modf.as_ref().unwrap().entries[2].id, 0);
    assert_eq!(wdt.mwmo.as_ref().unwrap().filenames.len(), 3);
    assert!(wdt.set_global_wmo_placement_wmo_name(9, "X").is_err());

    let removed = wdt.remove_global_wmo_placement(1).unwrap();
    assert_eq!(removed.id, 1);
    assert_eq!(
        wdt.mwmo.as_ref().unwrap().filenames,
        vec!["World\\wmo\\one.wmo".to_string()]
    );
    assert!(
        wdt.modf
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .all(|entry| entry.id == 0)
    );
    assert!(wdt.remove_global_wmo_placement(9).is_err());
    wdt.remove_global_wmo_placement(1).unwrap();
    wdt.remove_global_wmo_placement(0).unwrap();
    assert!(!wdt.is_wmo_only());
    assert!(wdt.modf.is_none());
    assert!(wdt.mwmo.is_none());

    let mut terrain = WdtFile::new_terrain(WowVersion::Forever);
    terrain.set_unknown_chunk("TEST", vec![1, 2, 3, 4]).unwrap();
    terrain.set_unknown_chunk("TEST", vec![9, 8]).unwrap();
    terrain.set_unknown_chunk("ABCD", Vec::new()).unwrap();
    assert_eq!(terrain.unknown_chunks.len(), 2);
    assert_eq!(terrain.unknown_chunks[0].fourcc(), "TEST");
    assert_eq!(terrain.unknown_chunks[0].data, vec![9, 8]);
    assert!(terrain.set_unknown_chunk("MWMO", vec![1]).is_err());
    assert!(terrain.set_unknown_chunk("TOOLONG", vec![1]).is_err());
    assert!(!terrain.remove_unknown_chunk("NOPE").unwrap());
    assert!(terrain.remove_unknown_chunk("TEST").unwrap());

    let mut output = Vec::new();
    WdtWriter::new(&mut output).write_checked(&terrain).unwrap();
    let mut reader = WdtReader::new(Cursor::new(output), WowVersion::Forever);
    let reparsed = reader.read().unwrap();
    assert_eq!(reparsed.unknown_chunks, terrain.unknown_chunks);
    assert_eq!(reparsed.unknown_chunks[0].fourcc(), "ABCD");
}

#[test]
fn test_tile_editing_and_validation() {
    let mut wdt = WdtFile::new_terrain(WowVersion::WotLK);
    wdt.set_tile_state(32, 33, true, 1, 1519).unwrap();
    assert!(wdt.get_tile(32, 33).unwrap().has_adt);
    assert_eq!(wdt.get_tile(32, 33).unwrap().area_id, 1519);
    assert_eq!(wdt.existing_tiles().len(), 1);
    wdt.set_tile_area_id(32, 33, 1637).unwrap();
    assert_eq!(wdt.get_tile(32, 33).unwrap().area_id, 1637);
    wdt.set_tile_present(32, 33, false).unwrap();
    assert!(!wdt.get_tile(32, 33).unwrap().has_adt);
    assert!(wdt.set_tile_present(64, 0, true).is_err());
    assert!(wdt.set_tile_state(0, 64, true, 1, 0).is_err());

    let mut output = Vec::new();
    WdtWriter::new(&mut output).write_checked(&wdt).unwrap();

    let mut invalid = WdtFile::new(WowVersion::WotLK);
    invalid.mphd.flags |= MphdFlags::WDT_USES_GLOBAL_MAP_OBJ;
    assert!(invalid.validate_structure().is_err());
    let mut rejected = Vec::new();
    assert!(
        WdtWriter::new(&mut rejected)
            .write_checked(&invalid)
            .is_err()
    );
    assert!(rejected.is_empty());

    let mut terrain_with_modf = WdtFile::new_terrain(WowVersion::WotLK);
    terrain_with_modf.modf = Some(wow_wdt::chunks::ModfChunk {
        entries: vec![ModfEntry::for_version(WowVersion::WotLK)],
    });
    assert!(terrain_with_modf.validate_structure().is_err());
}

#[test]
fn test_forever_version_parsing_and_capabilities() {
    assert_eq!(
        WowVersion::from_expansion_name("1.60.1").unwrap(),
        WowVersion::Forever
    );
    assert_eq!(
        WowVersion::from_expansion_name("forever").unwrap(),
        WowVersion::Forever
    );
    assert_eq!(
        WowVersion::from_expansion_name("1.12.1").unwrap(),
        WowVersion::Classic
    );
    assert!(WowVersion::Forever.has_maid_chunk());
    assert!(WowVersion::Forever.has_mai2_chunk());
    assert!(!WowVersion::Forever.has_terrain_mwmo());
}

#[test]
fn test_forever_mai2_roundtrip_and_detection() {
    let mut wdt = WdtFile::new_terrain(WowVersion::Forever);
    wdt.mphd.flags |= MphdFlags::WDT_HAS_MAID
        | MphdFlags::ADT_HAS_MCCV
        | MphdFlags::ADT_HAS_BIG_ALPHA
        | MphdFlags::ADT_HAS_DOODADREFS_SORTED_BY_SIZE_CAT
        | MphdFlags::ADT_HAS_HEIGHT_TEXTURING;
    wdt.main.get_mut(32, 48).unwrap().set_has_adt(true);
    wdt.main.get_mut(32, 48).unwrap().area_id = 9;
    let mut maid = MaidChunk::new();
    maid.set(MaidSection::RootAdt, 32, 48, 778027).unwrap();
    maid.set(MaidSection::Tex0Adt, 32, 48, 778030).unwrap();
    wdt.maid = Some(maid);
    let mut mai2 = Mai2Chunk::new();
    mai2.set_liquid_flow_texture(31, 49, 7_878_620).unwrap();
    wdt.mai2 = Some(mai2);

    let mut bytes = Vec::new();
    WdtWriter::new(&mut bytes).write(&wdt).unwrap();

    let read = WdtReader::new(Cursor::new(&bytes), WowVersion::Classic)
        .read()
        .unwrap();
    assert_eq!(read.version_config.version, WowVersion::Forever);
    assert_eq!(
        read.maid
            .as_ref()
            .and_then(|chunk| chunk.get(MaidSection::RootAdt, 32, 48)),
        Some(778027)
    );
    assert_eq!(
        read.mai2
            .as_ref()
            .and_then(|chunk| chunk.liquid_flow_texture(31, 49)),
        Some(7_878_620)
    );
    assert_eq!(read.main.get(32, 48).unwrap().area_id, 9);
    assert!(
        !read
            .mphd
            .flags
            .contains(MphdFlags::ADT_HAS_LIGHTING_VERTICES)
    );

    let mut rewritten = Vec::new();
    WdtWriter::new(&mut rewritten).write(&read).unwrap();
    assert_eq!(bytes, rewritten);
}

#[test]
fn test_forever_conversion_adds_and_removes_mai2() {
    let mut wdt = WdtFile::new(WowVersion::Classic);
    wdt.main.get_mut(32, 48).unwrap().set_has_adt(true);
    convert_wdt(&mut wdt, WowVersion::Classic, WowVersion::Forever).unwrap();
    assert!(wdt.maid.is_some());
    assert!(wdt.mai2.is_some());
    assert!(wdt.mphd.flags.contains(MphdFlags::WDT_HAS_MAID));
    convert_wdt(&mut wdt, WowVersion::Forever, WowVersion::Classic).unwrap();
    assert!(wdt.maid.is_none());
    assert!(wdt.mai2.is_none());
    assert!(wdt.main.get(32, 48).unwrap().has_adt());
    let summary = get_conversion_summary(WowVersion::Classic, WowVersion::Forever, false);
    assert!(summary.iter().any(|line| line.contains("MAI2")));
}

#[test]
fn test_forever_native_tables_roundtrip_and_validation() {
    let mut wdt = WdtFile::new(WowVersion::Classic);
    wdt.main.get_mut(32, 48).unwrap().set_has_adt(true);
    wdt.main.get_mut(32, 48).unwrap().area_id = 9;
    let mut maid = MaidChunk::new();
    maid.set(MaidSection::RootAdt, 32, 48, 778027).unwrap();
    maid.set(MaidSection::Obj0Adt, 32, 48, 778028).unwrap();
    maid.set(MaidSection::Tex0Adt, 32, 48, 778030).unwrap();
    let mut mai2 = Mai2Chunk::new();
    mai2.set_liquid_flow_texture(32, 48, 7_771_414).unwrap();
    wow_wdt::conversion::convert_wdt_with_forever_tables(
        &mut wdt,
        WowVersion::Classic,
        WowVersion::Forever,
        maid.clone(),
        Some(mai2.clone()),
    )
    .unwrap();
    let mut bytes = Vec::new();
    WdtWriter::new(&mut bytes).write_checked(&wdt).unwrap();
    let mut reader = WdtReader::new(Cursor::new(&bytes), WowVersion::Classic);
    let parsed = reader.read().unwrap();
    assert_eq!(parsed.version(), WowVersion::Forever);
    assert_eq!(parsed.maid.as_ref(), Some(&maid));
    assert_eq!(parsed.mai2.as_ref(), Some(&mai2));
    parsed.validate_forever_file_data_ids().unwrap();

    let mut absent_value = maid.clone();
    absent_value.set(MaidSection::RootAdt, 0, 0, 1).unwrap();
    let mut bad = WdtFile::new(WowVersion::Classic);
    bad.main.get_mut(32, 48).unwrap().set_has_adt(true);
    assert!(
        wow_wdt::conversion::convert_wdt_with_forever_tables(
            &mut bad,
            WowVersion::Classic,
            WowVersion::Forever,
            absent_value,
            None,
        )
        .is_err()
    );
    let mut missing_root = WdtFile::new(WowVersion::Classic);
    missing_root.main.get_mut(32, 48).unwrap().set_has_adt(true);
    assert!(
        wow_wdt::conversion::convert_wdt_with_forever_tables(
            &mut missing_root,
            WowVersion::Classic,
            WowVersion::Forever,
            MaidChunk::new(),
            None,
        )
        .is_err()
    );
    let mut absent_root = MaidChunk::new();
    absent_root.set(MaidSection::RootAdt, 0, 0, 7).unwrap();
    let mut missing_absent = WdtFile::new(WowVersion::Classic);
    missing_absent
        .main
        .get_mut(32, 48)
        .unwrap()
        .set_has_adt(true);
    assert!(
        wow_wdt::conversion::convert_wdt_with_forever_tables(
            &mut missing_absent,
            WowVersion::Classic,
            WowVersion::Forever,
            absent_root,
            None,
        )
        .is_err()
    );
}

#[test]
fn test_forever_conversion_semantic_diff_preserves_content() {
    let mut source = WdtFile::new(WowVersion::Classic);
    source.main.get_mut(32, 48).unwrap().set_has_adt(true);
    source.main.get_mut(32, 48).unwrap().area_id = 9;
    let mut target = source.clone();
    convert_wdt(&mut target, WowVersion::Classic, WowVersion::Forever).unwrap();
    let diff = wow_wdt::compare_wdt(&source, &target);
    assert!(diff.maid_added_empty);
    assert!(diff.mai2_added_empty);
    assert!(diff.content_fields_preserved());

    let mut down = target.clone();
    convert_wdt(&mut down, WowVersion::Forever, WowVersion::Classic).unwrap();
    let diff_down = wow_wdt::compare_wdt(&target, &down);
    assert!(diff_down.maid_removed_empty);
    assert!(diff_down.mai2_removed_empty);
    assert!(diff_down.content_fields_preserved());

    assert_eq!(target.count_existing_tiles(), 1);
    assert!(target.get_tile(32, 48).is_some_and(|tile| tile.has_adt));
}

#[test]
fn test_semantic_diff_marks_nonempty_table_removal_as_lossy() {
    let mut source = WdtFile::new(WowVersion::Forever);
    source.maid = Some(MaidChunk::new());
    source.mai2 = Some(Mai2Chunk::new());
    source
        .maid
        .as_mut()
        .unwrap()
        .set(MaidSection::RootAdt, 32, 48, 778027)
        .unwrap();
    source
        .mai2
        .as_mut()
        .unwrap()
        .set_liquid_flow_texture(32, 48, 7_771_414)
        .unwrap();

    let mut bfa = source.clone();
    convert_wdt(&mut bfa, WowVersion::Forever, WowVersion::BfA).unwrap();
    let diff = wow_wdt::compare_wdt(&source, &bfa);
    assert!(diff.maid_equal);
    assert!(diff.mai2_removed_nonempty);
    assert!(!diff.mai2_removed_empty);
    assert!(!diff.content_fields_preserved());

    let mut classic = bfa.clone();
    convert_wdt(&mut classic, WowVersion::BfA, WowVersion::Classic).unwrap();
    let diff_down = wow_wdt::compare_wdt(&bfa, &classic);
    assert!(diff_down.maid_removed_nonempty);
    assert!(!diff_down.maid_removed_empty);
    assert!(!diff_down.content_fields_preserved());
}
