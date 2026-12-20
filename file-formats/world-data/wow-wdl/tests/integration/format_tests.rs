//! Integration tests for WDL parser

use std::io::Cursor;

use wow_wdl::conversion::convert_wdl_file;
use wow_wdl::parser::WdlParser;
use wow_wdl::types::*;
use wow_wdl::validation::validate_wdl_file;
use wow_wdl::version::WdlVersion;

/// Creates a realistic WDL file for testing
fn create_test_wdl_file(version: WdlVersion) -> Vec<u8> {
    let mut file = WdlFile::with_version(version);

    // Add WMO filenames if the version supports it
    if version.has_wmo_chunks() {
        file.wmo_filenames
            .push("World/wmo/Azeroth/Buildings/Human_Farm/Farm.wmo".to_string());
        file.wmo_filenames
            .push("World/wmo/Azeroth/Buildings/Human_Tower/Human_Tower.wmo".to_string());
        file.wmo_indices.push(0);
        file.wmo_indices.push(1);

        // Add WMO placements
        for i in 0..2 {
            let placement = ModelPlacement {
                id: i + 1,
                wmo_id: i,
                position: Vec3d::new(100.0 * i as f32, 200.0, 50.0),
                rotation: Vec3d::new(0.0, 0.0, 0.0),
                bounds: BoundingBox {
                    min: Vec3d::new(-10.0, -10.0, -10.0),
                    max: Vec3d::new(10.0, 10.0, 10.0),
                },
                flags: 0,
                doodad_set: 0,
                name_set: 0,
                padding: 0,
            };
            file.wmo_placements.push(placement);
        }
    }

    // Add Legion model info if the version supports it
    if version.has_ml_chunks() {
        // Add M2 placements
        for i in 0..2 {
            let placement = M2Placement {
                id: i + 1,
                m2_id: 1000 + i,
                position: Vec3d::new(100.0 * i as f32, 200.0, 50.0),
                rotation: Vec3d::new(0.0, 0.0, 0.0),
                scale: 1024,
                flags: 0,
            };
            file.m2_placements.push(placement);

            // Add visibility info
            let visibility = M2VisibilityInfo {
                bounds: BoundingBox {
                    min: Vec3d::new(-10.0, -10.0, -10.0),
                    max: Vec3d::new(10.0, 10.0, 10.0),
                },
                radius: 17.32,
            };
            file.m2_visibility.push(visibility);
        }

        // Add WMO Legion placements
        for i in 0..2 {
            let placement = M2WmoPlacement {
                id: i + 10,
                wmo_id: 2000 + i,
                position: Vec3d::new(300.0 * i as f32, 400.0, 100.0),
                rotation: Vec3d::new(0.0, 0.0, 0.0),
                flags: 0,
                doodad_set: 0,
                name_set: 0,
                scale: 1024,
            };
            file.wmo_legion_placements.push(placement);

            // Add visibility info
            let visibility = M2VisibilityInfo {
                bounds: BoundingBox {
                    min: Vec3d::new(-20.0, -20.0, -20.0),
                    max: Vec3d::new(20.0, 20.0, 20.0),
                },
                radius: 34.64,
            };
            file.wmo_legion_visibility.push(visibility);
        }
    }

    // Add heightmap tiles
    for y in 0..4 {
        for x in 0..4 {
            let mut heightmap = HeightMapTile::new();

            // Set some height values
            for (i, value) in heightmap.outer_values.iter_mut().enumerate() {
                *value = ((x + y) * 10 + (i as u32 % 10)) as i16;
            }
            for (i, value) in heightmap.inner_values.iter_mut().enumerate() {
                *value = ((x + y) * 5 + (i as u32 % 10)) as i16;
            }

            file.heightmap_tiles.insert((x, y), heightmap);
            file.map_tile_offsets[(y * 64 + x) as usize] = 1; // Placeholder, will be calculated during write

            // Add holes if the version supports it
            if version.has_maho_chunk() {
                let mut holes = HolesData::new();

                // Create a checkerboard pattern of holes
                for hy in 0..16 {
                    for hx in 0..16 {
                        if (hx + hy) % 2 == 0 {
                            holes.set_hole(hx, hy, true);
                        }
                    }
                }

                file.holes_data.insert((x, y), holes);
            }
        }
    }

    // Write the file to a buffer
    let parser = WdlParser::with_version(version);
    let mut buffer = Vec::new();
    let mut cursor = Cursor::new(&mut buffer);
    parser.write(&mut cursor, &file).unwrap();

    buffer
}

fn assert_wdl_equal(a: &WdlFile, b: &WdlFile) {
    assert_eq!(a.version, b.version);
    assert_eq!(a.version_number, b.version_number);
    assert_eq!(a.map_tile_offsets, b.map_tile_offsets);
    assert_eq!(a.wmo_filenames, b.wmo_filenames);
    assert_eq!(a.wmo_indices, b.wmo_indices);
    assert_eq!(a.wmo_placements.len(), b.wmo_placements.len());
    for (x, y) in a.wmo_placements.iter().zip(&b.wmo_placements) {
        assert_eq!(x.id, y.id);
        assert_eq!(x.wmo_id, y.wmo_id);
        assert_eq!(x.position, y.position);
        assert_eq!(x.rotation, y.rotation);
        assert_eq!(x.bounds, y.bounds);
        assert_eq!(x.flags, y.flags);
        assert_eq!(x.doodad_set, y.doodad_set);
        assert_eq!(x.name_set, y.name_set);
        assert_eq!(x.padding, y.padding);
    }
    assert_eq!(a.heightmap_tiles.len(), b.heightmap_tiles.len());
    for (key, tile) in &a.heightmap_tiles {
        let other = b.heightmap_tiles.get(key).expect("heightmap missing");
        assert_eq!(tile.outer_values, other.outer_values);
        assert_eq!(tile.inner_values, other.inner_values);
    }
    assert_eq!(a.holes_data.len(), b.holes_data.len());
    for (key, holes) in &a.holes_data {
        let other = b.holes_data.get(key).expect("holes missing");
        assert_eq!(holes.hole_masks, other.hole_masks);
    }
    assert_eq!(a.wmo_legion_placements.len(), b.wmo_legion_placements.len());
    for (x, y) in a.wmo_legion_placements.iter().zip(&b.wmo_legion_placements) {
        assert_eq!(x.wmo_id, y.wmo_id);
        assert_eq!(x.id, y.id);
        assert_eq!(x.position, y.position);
        assert_eq!(x.rotation, y.rotation);
        assert_eq!(x.flags, y.flags);
        assert_eq!(x.doodad_set, y.doodad_set);
        assert_eq!(x.name_set, y.name_set);
        assert_eq!(x.scale, y.scale);
    }
    assert_eq!(a.m2_placements.len(), b.m2_placements.len());
    for (x, y) in a.m2_placements.iter().zip(&b.m2_placements) {
        assert_eq!(x.m2_id, y.m2_id);
        assert_eq!(x.id, y.id);
        assert_eq!(x.position, y.position);
        assert_eq!(x.rotation, y.rotation);
        assert_eq!(x.scale, y.scale);
        assert_eq!(x.flags, y.flags);
    }
}

#[test]
fn test_wotlk_file_roundtrip() {
    // Create a WotLK test file
    let buffer = create_test_wdl_file(WdlVersion::Wotlk);

    // Parse the file
    let mut cursor = Cursor::new(&buffer);
    let parser = WdlParser::with_version(WdlVersion::Wotlk);
    let file = parser.parse(&mut cursor).unwrap();

    // Verify the parsed file
    assert_eq!(file.version, WdlVersion::Wotlk);
    assert_eq!(file.wmo_filenames.len(), 2);
    assert_eq!(file.wmo_placements.len(), 2);
    assert_eq!(file.heightmap_tiles.len(), 16); // 4x4 grid
    assert_eq!(file.holes_data.len(), 16); // 4x4 grid

    // Validate the file
    assert!(validate_wdl_file(&file).is_ok());

    // Write the file again
    let mut output = Vec::new();
    let mut cursor = Cursor::new(&mut output);
    parser.write(&mut cursor, &file).unwrap();

    // Sizes should be similar (may not be identical due to padding/alignment)
    let size_diff = (buffer.len() as i64 - output.len() as i64).abs();
    assert!(size_diff < 1024, "Size difference too large: {}", size_diff);

    // Re-parse the rewritten file and compare semantic contents exactly.
    let mut reparsed_cursor = Cursor::new(output);
    let reparsed = parser.parse(&mut reparsed_cursor).unwrap();
    assert_wdl_equal(&file, &reparsed);
}

#[test]
fn test_legion_file_roundtrip() {
    // Create a Legion test file
    let buffer = create_test_wdl_file(WdlVersion::Legion);

    // Parse the file
    let mut cursor = Cursor::new(&buffer);
    let parser = WdlParser::with_version(WdlVersion::Legion);
    let file = parser.parse(&mut cursor).unwrap();

    // Verify the parsed file
    assert_eq!(file.version, WdlVersion::Legion);
    assert_eq!(file.wmo_filenames.len(), 0); // Legion doesn't use these
    assert_eq!(file.m2_placements.len(), 2);
    assert_eq!(file.m2_placements[0].m2_id, 1000);
    assert_eq!(file.m2_placements[0].scale, 1024);
    assert_eq!(file.wmo_legion_placements.len(), 2);
    assert_eq!(file.wmo_legion_placements[0].wmo_id, 2000);
    assert_eq!(file.wmo_legion_placements[0].scale, 1024);
    assert_eq!(file.heightmap_tiles.len(), 16); // 4x4 grid
    assert_eq!(file.holes_data.len(), 16); // 4x4 grid

    // Validate the file
    assert!(validate_wdl_file(&file).is_ok());

    // Write the file again
    let mut output = Vec::new();
    let mut cursor = Cursor::new(&mut output);
    parser.write(&mut cursor, &file).unwrap();

    // Sizes should be similar
    let size_diff = (buffer.len() as i64 - output.len() as i64).abs();
    assert!(size_diff < 1024, "Size difference too large: {}", size_diff);

    let mut reparsed_cursor = Cursor::new(output);
    let reparsed = parser.parse(&mut reparsed_cursor).unwrap();
    assert_wdl_equal(&file, &reparsed);
}

#[test]
fn test_unknown_chunk_roundtrip_and_conversion() {
    let mut data = create_test_wdl_file(WdlVersion::Wotlk);
    // Append an unrecognized top-level chunk in on-disk reversed form.
    let mut unknown = Vec::new();
    unknown.extend_from_slice(b"TSET");
    unknown.extend_from_slice(&(5u32).to_le_bytes());
    unknown.extend_from_slice(b"hello");
    data.extend_from_slice(&unknown);

    let parser = WdlParser::with_version(WdlVersion::Wotlk);
    let file = parser.parse(&mut Cursor::new(&data)).unwrap();
    let found = file
        .chunks
        .iter()
        .find(|chunk| chunk.magic == *b"TSET")
        .expect("unknown chunk missing after parse");
    assert_eq!(found.data, b"hello");

    let mut output = Vec::new();
    parser.write(&mut Cursor::new(&mut output), &file).unwrap();
    assert_eq!(output, data, "unknown WDL chunk was not preserved verbatim");

    let converted = convert_wdl_file(&file, WdlVersion::Legion).unwrap();
    assert!(
        converted
            .chunks
            .iter()
            .any(|chunk| chunk.magic == *b"TSET" && chunk.data == b"hello"),
        "unknown WDL chunk was dropped by conversion"
    );
    let mut converted_bytes = Vec::new();
    WdlParser::with_version(WdlVersion::Legion)
        .write(&mut Cursor::new(&mut converted_bytes), &converted)
        .unwrap();
    let reparsed = WdlParser::with_version(WdlVersion::Legion)
        .parse(&mut Cursor::new(&converted_bytes))
        .unwrap();
    let found = reparsed
        .chunks
        .iter()
        .find(|chunk| chunk.magic == *b"TSET")
        .expect("unknown chunk missing after conversion write");
    assert_eq!(found.data, b"hello");
}

#[test]
fn test_version_conversion() {
    // Create a WotLK test file
    let buffer = create_test_wdl_file(WdlVersion::Wotlk);

    // Parse the file
    let mut cursor = Cursor::new(&buffer);
    let parser = WdlParser::with_version(WdlVersion::Wotlk);
    let wotlk_file = parser.parse(&mut cursor).unwrap();

    // Convert to Legion
    let legion_file = convert_wdl_file(&wotlk_file, WdlVersion::Legion).unwrap();

    // Verify the conversion
    assert_eq!(legion_file.version, WdlVersion::Legion);
    assert_eq!(legion_file.wmo_filenames.len(), 0); // Legion doesn't use these
    assert_eq!(legion_file.wmo_placements.len(), 0); // Legion doesn't use these

    // Should have converted WMO placements to Legion format
    assert_eq!(legion_file.wmo_legion_placements.len(), 2);
    assert_eq!(legion_file.wmo_legion_visibility.len(), 2);

    // Heightmap data should be preserved
    assert_eq!(legion_file.heightmap_tiles.len(), 16);
    assert_eq!(legion_file.holes_data.len(), 16);

    // Validate the converted file
    assert!(validate_wdl_file(&legion_file).is_ok());

    // Now let's go back from Legion to WotLK
    let back_to_wotlk = convert_wdl_file(&legion_file, WdlVersion::Wotlk).unwrap();

    // Verify the conversion
    assert_eq!(back_to_wotlk.version, WdlVersion::Wotlk);
    assert!(!back_to_wotlk.wmo_filenames.is_empty());
    assert_eq!(back_to_wotlk.wmo_placements.len(), 2);

    // Validate the converted file
    assert!(validate_wdl_file(&back_to_wotlk).is_ok());
}

#[test]
fn test_validate_rejects_mwid_offset_outside_mwmo() {
    let mut file = WdlFile::with_version(WdlVersion::Vanilla);
    file.wmo_filenames.push("World/Test.wmo".to_string());
    file.wmo_indices.push(999);
    file.chunks
        .push(Chunk::new(MWMO_MAGIC, b"World/Test.wmo\0".to_vec()));
    assert!(validate_wdl_file(&file).is_err());
}

#[test]
fn test_validate_rejects_malformed_fixed_chunk_sizes() {
    use wow_wdl::types::{Chunk, MAOF_MAGIC, MVER_MAGIC};

    let mut file = WdlFile::with_version(WdlVersion::Wotlk);
    // A valid chunk shape passes the structural checks.
    file.chunks
        .push(Chunk::new(MVER_MAGIC, 18u32.to_le_bytes().to_vec()));
    assert!(validate_wdl_file(&file).is_ok());

    let mut bad_mver = WdlFile::with_version(WdlVersion::Wotlk);
    bad_mver.chunks.push(Chunk::new(MVER_MAGIC, vec![18, 0, 0]));
    assert!(validate_wdl_file(&bad_mver).is_err());

    let mut bad_maof = WdlFile::with_version(WdlVersion::Wotlk);
    bad_maof.chunks.push(Chunk::new(MAOF_MAGIC, vec![0; 12]));
    assert!(validate_wdl_file(&bad_maof).is_err());
}

#[test]
fn test_parse_rejects_malformed_mwid_chunk() {
    // MVER + MWID whose payload is not a whole number of u32 offsets.
    let mut data = Vec::new();
    data.extend_from_slice(&MVER_MAGIC);
    data.extend_from_slice(&4u32.to_le_bytes());
    data.extend_from_slice(&18u32.to_le_bytes());
    data.extend_from_slice(&MWID_MAGIC);
    data.extend_from_slice(&3u32.to_le_bytes());
    data.extend_from_slice(&[1, 2, 3]);

    let parser = WdlParser::new();
    let err = parser.parse(&mut Cursor::new(&data)).unwrap_err();
    assert!(err.to_string().contains("MWID"), "unexpected error: {err}");
}

#[test]
fn test_wdl_write_checked_gates_invalid_mutations() {
    let data = create_test_wdl_file(WdlVersion::Wotlk);
    let parser = WdlParser::with_version(WdlVersion::Wotlk);
    let mut file = parser.parse(&mut Cursor::new(&data)).unwrap();
    let mut output = Vec::new();
    parser
        .write_checked(&mut Cursor::new(&mut output), &file)
        .unwrap();
    assert_eq!(output, data);

    let key = *file.heightmap_tiles.keys().next().unwrap();
    file.heightmap_tiles
        .get_mut(&key)
        .unwrap()
        .outer_values
        .pop();
    let mut rejected = Vec::new();
    assert!(
        parser
            .write_checked(&mut Cursor::new(&mut rejected), &file)
            .is_err()
    );
    assert!(rejected.is_empty(), "failed checked write emitted bytes");

    // Also catch structural chunk-shape mutations.
    let mut file2 = parser.parse(&mut Cursor::new(&data)).unwrap();
    let invalid_chunk = Chunk::new(MVER_MAGIC, vec![1, 2]);
    file2.chunks.push(invalid_chunk);
    let mut rejected = Vec::new();
    assert!(
        parser
            .write_checked(&mut Cursor::new(&mut rejected), &file2)
            .is_err()
    );
    assert!(rejected.is_empty());
}
