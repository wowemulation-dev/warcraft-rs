#[cfg(test)]
mod tests {
    use crate::chunk_discovery::discover_chunks;
    use crate::chunk_header::ChunkHeader;
    use crate::chunk_id::ChunkId;
    use crate::root_parser::parse_root_file;
    use binrw::BinWrite;
    use std::io::{Cursor, Seek, Write};

    #[test]
    fn test_motx_chunk_parsing() {
        // Create MOTX chunk with texture filenames
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk (always first)
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap(); // Version 17

        // Write MOHD chunk (required)
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap(); // Empty MOHD

        // Write MOTX chunk with texture data
        let textures = b"texture1.blp\0texture2.blp\0";
        let motx_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOTX"),
            size: textures.len() as u32,
        };
        motx_header.write(&mut cursor).unwrap();
        cursor.write_all(textures).unwrap();

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify textures were parsed correctly
        assert_eq!(root.textures.len(), 2);
        assert_eq!(root.textures[0], "texture1.blp");
        assert_eq!(root.textures[1], "texture2.blp");
    }

    #[test]
    fn test_mosb_chunk_parsing() {
        // Create MOSB chunk with skybox name
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        // Write MOHD chunk
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        // Write MOSB chunk with skybox data
        let skybox = b"skybox.blp\0";
        let mosb_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOSB"),
            size: skybox.len() as u32,
        };
        mosb_header.write(&mut cursor).unwrap();
        cursor.write_all(skybox).unwrap();

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify skybox was parsed correctly
        assert_eq!(root.skybox, Some("skybox.blp".to_string()));
    }

    #[test]
    fn test_mopv_chunk_parsing() {
        // Create MOPV chunk with portal vertices
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        // Write MOHD chunk
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        // Write MOPV chunk with vertices
        let mopv_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOPV"),
            size: 24, // 2 vertices * 12 bytes each
        };
        mopv_header.write(&mut cursor).unwrap();
        // Vertex 1: (1.0, 2.0, 3.0)
        cursor.write_all(&1.0f32.to_le_bytes()).unwrap();
        cursor.write_all(&2.0f32.to_le_bytes()).unwrap();
        cursor.write_all(&3.0f32.to_le_bytes()).unwrap();
        // Vertex 2: (4.0, 5.0, 6.0)
        cursor.write_all(&4.0f32.to_le_bytes()).unwrap();
        cursor.write_all(&5.0f32.to_le_bytes()).unwrap();
        cursor.write_all(&6.0f32.to_le_bytes()).unwrap();

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify portal vertices were parsed correctly
        assert_eq!(root.portal_vertices.len(), 2);
        assert_eq!(root.portal_vertices[0].x, 1.0);
        assert_eq!(root.portal_vertices[0].y, 2.0);
        assert_eq!(root.portal_vertices[0].z, 3.0);
        assert_eq!(root.portal_vertices[1].x, 4.0);
        assert_eq!(root.portal_vertices[1].y, 5.0);
        assert_eq!(root.portal_vertices[1].z, 6.0);
    }

    #[test]
    fn test_mopt_chunk_parsing() {
        // Create MOPT chunk with portal information
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        // Write MOHD chunk
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        // Write MOPT chunk with portal data
        let mopt_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOPT"),
            size: 20, // 1 portal * 20 bytes
        };
        mopt_header.write(&mut cursor).unwrap();
        // Portal: start_vertex=0, n_vertices=4, normal=(0,1,0), distance=10.0
        cursor.write_all(&0u16.to_le_bytes()).unwrap(); // start_vertex
        cursor.write_all(&4u16.to_le_bytes()).unwrap(); // n_vertices
        cursor.write_all(&0.0f32.to_le_bytes()).unwrap(); // normal.x
        cursor.write_all(&1.0f32.to_le_bytes()).unwrap(); // normal.y
        cursor.write_all(&0.0f32.to_le_bytes()).unwrap(); // normal.z
        cursor.write_all(&10.0f32.to_le_bytes()).unwrap(); // distance

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify portal was parsed correctly
        assert_eq!(root.portals.len(), 1);
        assert_eq!(root.portals[0].start_vertex, 0);
        assert_eq!(root.portals[0].n_vertices, 4);
        assert_eq!(root.portals[0].normal.y, 1.0);
        assert_eq!(root.portals[0].distance, 10.0);
    }

    #[test]
    fn test_mopr_chunk_parsing() {
        // Create MOPR chunk with portal references
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        // Write MOHD chunk
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        // Write MOPR chunk with references
        let mopr_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOPR"),
            size: 16, // 2 references * 8 bytes each
        };
        mopr_header.write(&mut cursor).unwrap();
        // Reference 1: portal_index=0, group_index=1, side=1
        cursor.write_all(&0u16.to_le_bytes()).unwrap(); // portal_index
        cursor.write_all(&1u16.to_le_bytes()).unwrap(); // group_index
        cursor.write_all(&1i16.to_le_bytes()).unwrap(); // side
        cursor.write_all(&0u16.to_le_bytes()).unwrap(); // padding
        // Reference 2: portal_index=1, group_index=2, side=-1
        cursor.write_all(&1u16.to_le_bytes()).unwrap(); // portal_index
        cursor.write_all(&2u16.to_le_bytes()).unwrap(); // group_index
        cursor.write_all(&(-1i16).to_le_bytes()).unwrap(); // side
        cursor.write_all(&0u16.to_le_bytes()).unwrap(); // padding

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify portal references were parsed correctly
        assert_eq!(root.portal_refs.len(), 2);
        assert_eq!(root.portal_refs[0].portal_index, 0);
        assert_eq!(root.portal_refs[0].group_index, 1);
        assert_eq!(root.portal_refs[0].side, 1);
        assert_eq!(root.portal_refs[1].portal_index, 1);
        assert_eq!(root.portal_refs[1].group_index, 2);
        assert_eq!(root.portal_refs[1].side, -1);
    }

    #[test]
    fn test_modn_chunk_parsing() {
        // Create MODN chunk with doodad names
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        // Write MVER chunk
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        // Write MOHD chunk
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        // Write MODN chunk with doodad names
        let names = b"doodad1.m2\0doodad2.m2\0";
        let modn_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MODN"),
            size: names.len() as u32,
        };
        modn_header.write(&mut cursor).unwrap();
        cursor.write_all(names).unwrap();

        // Parse the data - cursor goes out of scope
        // Create new cursor to read the data
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();

        // Verify doodad names were parsed correctly
        assert_eq!(root.doodad_names.len(), 2);
        assert_eq!(root.doodad_names[0], "doodad1.m2");
        assert_eq!(root.doodad_names[1], "doodad2.m2");
    }
    #[test]
    fn test_modern_root_file_data_resolution() {
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);

        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        let mut mohd = [0u8; 64];
        mohd[0..4].copy_from_slice(&1u32.to_le_bytes()); // n_materials
        mohd[16..20].copy_from_slice(&1u32.to_le_bytes()); // n_doodad_names
        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&mohd).unwrap();

        let mut momt = [0u8; 64];
        momt[12..16].copy_from_slice(&12345u32.to_le_bytes()); // texture_1 FileDataID
        let momt_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOMT"),
            size: 64,
        };
        momt_header.write(&mut cursor).unwrap();
        cursor.write_all(&momt).unwrap();

        let mut modi = Vec::new();
        for id in [0u32, 777u32, 0u32] {
            modi.extend_from_slice(&id.to_le_bytes());
        }
        let modi_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MODI"),
            size: modi.len() as u32,
        };
        modi_header.write(&mut cursor).unwrap();
        cursor.write_all(&modi).unwrap();

        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();
        assert!(root.uses_texture_file_data_ids());
        let material = root.resolve_material(0, 0.0).expect("resolved material");
        assert_eq!(material.texture_file_data_ids[0], 12345);
        assert_eq!(material.texture_name, None);
        assert_eq!(material.layers.len(), 1);
        assert_eq!(material.layers[0].texture_name, None);
        assert_eq!(material.layers[0].texture_file_data_id, Some(12345));
        assert_eq!(root.resolve_doodad_file_id(1), Some(777));
        assert_eq!(root.resolve_doodad_file_id(0), None);
        assert_eq!(root.resolve_doodad_file_id(2), None);
        let report = crate::validator::WmoValidator::new()
            .validate_parsed_root(&root)
            .unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }
    #[test]
    fn test_mfob_and_mfed_1601_chunks_round_trip() {
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);
        let mver_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MVER"),
            size: 4,
        };
        mver_header.write(&mut cursor).unwrap();
        cursor.write_all(&17u32.to_le_bytes()).unwrap();

        let mohd_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MOHD"),
            size: 64,
        };
        mohd_header.write(&mut cursor).unwrap();
        cursor.write_all(&[0u8; 64]).unwrap();

        let mut mfob = vec![0u8; 140];
        for (index, plane) in (0..6u32).enumerate() {
            for (axis, value) in plane.to_le_bytes().into_iter().enumerate() {
                mfob[index * 16 + axis] = value;
            }
        }
        // Put a recognizable bound/range and fog block at +0x60/+0x64.
        mfob[0x60..0x64].copy_from_slice(&3.5f32.to_le_bytes());
        mfob[0x64..0x68].copy_from_slice(&200.0f32.to_le_bytes());
        mfob[0x68..0x6c].copy_from_slice(&0.25f32.to_le_bytes());
        mfob[0x6c..0x70].copy_from_slice(&[10, 20, 30, 255]);
        mfob[0x70..0x74].copy_from_slice(&300.0f32.to_le_bytes());
        mfob[0x74..0x78].copy_from_slice(&0.5f32.to_le_bytes());
        mfob[0x78..0x7c].copy_from_slice(&[40, 50, 60, 255]);
        mfob[0x80..0x82].copy_from_slice(&0x1234u16.to_le_bytes());
        let mfob_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MFOB"),
            size: mfob.len() as u32,
        };
        mfob_header.write(&mut cursor).unwrap();
        cursor.write_all(&mfob).unwrap();

        let mut mfed = vec![0u8; 16];
        mfed[0..2].copy_from_slice(&0xBEEFu16.to_le_bytes());
        mfed[15] = 0xAA;
        let mfed_header = ChunkHeader {
            id: ChunkId::from_bytes(*b"MFED"),
            size: mfed.len() as u32,
        };
        mfed_header.write(&mut cursor).unwrap();
        cursor.write_all(&mfed).unwrap();

        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        assert_eq!(discovery.unknown_count(), 0);
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();
        assert_eq!(root.fog_volumes.len(), 1);
        assert_eq!(root.fog_volumes[0].range, 3.5);
        assert_eq!(root.fog_volumes[0].fog_end, 200.0);
        assert_eq!(root.fog_volumes[0].fog_color, [10, 20, 30, 255]);
        assert_eq!(root.fog_volumes[0].fog_filter_id, 0x1234);
        assert_eq!(root.fog_filters.len(), 1);
        assert_eq!(root.fog_filters[0].fog_filter_id, 0xBEEF);
        assert_eq!(root.fog_filters[0].reserved[13], 0xAA);

        let bytes = crate::to_bytes_parsed_root_checked(&root).expect("root roundtrip");
        let mut reparsed_cursor = Cursor::new(bytes);
        let reparsed = crate::parse_wmo(&mut reparsed_cursor).unwrap();
        let crate::ParsedWmo::Root(reparsed) = reparsed else {
            panic!("expected root");
        };
        assert_eq!(reparsed.fog_volumes, root.fog_volumes);
        assert_eq!(reparsed.fog_filters, root.fog_filters);
        assert!(reparsed.present_chunks.iter().any(|id| id == "MFOB"));
        assert!(reparsed.present_chunks.iter().any(|id| id == "MFED"));
        let diff = crate::compare_wmo_roots(&root, &reparsed);
        assert!(diff.content_fields_preserved());
        assert!(diff.fog_volumes_equal && diff.fog_filters_equal);
        let mut changed = reparsed.clone();
        changed.fog_volumes[0].range = 9.5;
        let changed_diff = crate::compare_wmo_roots(&root, &changed);
        assert!(!changed_diff.fog_volumes_equal);
        assert!(!changed_diff.content_fields_preserved());
    }

    #[test]
    fn resolves_nine_momt_texture_slots_from_pinned_shader_table() {
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);
        let write = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        write(&mut cursor, b"MVER", &17u32.to_le_bytes());
        write(&mut cursor, b"MOHD", &[0u8; 64]);

        let slots = [101u32, 202, 303, 404, 505, 606, 707, 808, 909];
        let mut momt = vec![0u8; 64];
        momt[4..8].copy_from_slice(&18u32.to_le_bytes());
        for (slot, offset) in crate::chunks::WMO_MOMT_TEXTURE_SLOT_OFFSETS
            .iter()
            .enumerate()
        {
            momt[*offset..*offset + 4].copy_from_slice(&slots[slot].to_le_bytes());
        }
        write(&mut cursor, b"MOMT", &momt);

        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();
        let material = root.resolve_material(0, 0.0).expect("resolved material");
        assert!(root.uses_texture_file_data_ids());
        assert_eq!(material.shader_texture_count, 3);
        assert_eq!(material.shader_combination, Some([3, 3, 2]));
        assert_eq!(material.texture_references, slots);
        assert_eq!(
            material
                .layers
                .iter()
                .map(|layer| layer.texture_file_data_id)
                .collect::<Vec<_>>(),
            vec![Some(101), Some(202), Some(303)]
        );
        assert_eq!(crate::wmo_shader_combination(23), Some([9, 5, 2]));
        assert_eq!(crate::wmo_shader_texture_count(18), 3);
        assert_eq!(crate::wmo_shader_texture_count(20), 3);
        assert_eq!(crate::wmo_shader_texture_count(21), 3);
        assert_eq!(crate::wmo_shader_texture_count(22), 6);
        assert_eq!(crate::wmo_shader_texture_count(23), 9);
        assert_eq!(crate::wmo_shader_texture_count(24), 3);
        assert_eq!(crate::wmo_shader_texture_count(99), 1);
    }

    #[test]
    fn momt_texture_slot_accessors_preserve_legacy_fields() {
        let mut entry = crate::chunks::MomtEntry {
            flags: 0,
            shader: 23,
            blend_mode: 0,
            texture_1: 11,
            emissive_color: [0; 4],
            frame_emissive_color: [0; 4],
            texture_2: 22,
            diff_color: [0; 4],
            ground_type: 0,
            texture_3: 33,
            color_2: 44,
            flags_2: 55,
            runtime_data: vec![0; 16],
        };
        assert!(entry.set_texture_reference(5, 66));
        assert!(entry.set_texture_reference(8, 99));
        assert_eq!(
            entry.texture_references(),
            [11, 22, 33, 44, 55, 66, 0, 0, 99]
        );
        assert!(!entry.set_texture_reference(9, 1));
        let material = crate::wmo_types::WmoMaterial {
            flags: crate::wmo_types::WmoMaterialFlags::empty(),
            shader: 23,
            blend_mode: 0,
            texture1: 1,
            emissive_color: Default::default(),
            sidn_color: Default::default(),
            framebuffer_blend: Default::default(),
            texture2: 2,
            diffuse_color: Default::default(),
            ground_type: 0,
            texture3: 3,
            color2: 4,
            flags2: 5,
            runtime_data: [0; 16],
        };
        let mut material = material;
        assert!(material.set_texture_reference(6, 700));
        assert_eq!(material.texture_reference(6), Some(700));
        assert_eq!(material.texture_references()[..5], [1, 2, 3, 4, 5]);
    }

    #[test]
    fn resolves_legacy_shader8_specular_and_zero_reference_policies() {
        let write = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        let build_root = |momt: &[u8], motx: Option<&[u8]>| {
            let mut data = Vec::new();
            let mut cursor = Cursor::new(&mut data);
            write(&mut cursor, b"MVER", &17u32.to_le_bytes());
            write(&mut cursor, b"MOHD", &[0u8; 64]);
            if let Some(motx) = motx {
                write(&mut cursor, b"MOTX", motx);
            }
            write(&mut cursor, b"MOMT", momt);
            let mut read_cursor = Cursor::new(data);
            let discovery = discover_chunks(&mut read_cursor).unwrap();
            read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
            parse_root_file(&mut read_cursor, discovery).unwrap()
        };

        assert_eq!(
            crate::wmo_specular_texture_name("DUNGEONS\\TEXTURES\\WALLS\\FOO.BLP"),
            "DUNGEONS\\TEXTURES\\WALLS\\FOO_s.blp"
        );
        assert_eq!(crate::wmo_specular_texture_name("FOO.BLP"), "FOO_s.blp");
        assert_eq!(
            crate::wmo_specular_texture_name("dir.with.dot/FOO"),
            "dir.with.dot/FOO_s.blp"
        );

        let motx = b"foo.BLP\0bar.BLP\0";
        let mut momt_legacy = vec![0u8; 64];
        momt_legacy[4..8].copy_from_slice(&8u32.to_le_bytes());
        momt_legacy[0x0C..0x10].copy_from_slice(&0u32.to_le_bytes());
        momt_legacy[0x18..0x1C].copy_from_slice(&8u32.to_le_bytes());
        let legacy = build_root(&momt_legacy, Some(motx));
        let legacy_material = legacy.resolve_material(0, 0.0).unwrap();
        assert_eq!(legacy_material.shader, 8);
        assert_eq!(legacy_material.effective_shader, 8);
        assert!(!legacy_material.shader_fallback_applied);
        assert_eq!(legacy_material.texture2_name.as_deref(), Some("bar_s.blp"));
        assert_eq!(
            legacy_material
                .layers
                .iter()
                .map(|layer| layer.texture_name.as_deref())
                .collect::<Vec<_>>(),
            vec![Some("foo.BLP"), Some("bar_s.blp")]
        );

        let mut momt_zero = vec![0u8; 64];
        momt_zero[4..8].copy_from_slice(&23u32.to_le_bytes());
        for (slot, offset) in crate::chunks::WMO_MOMT_TEXTURE_SLOT_OFFSETS
            .iter()
            .enumerate()
        {
            let value = if slot == 1 { 0 } else { 100 + slot as u32 };
            momt_zero[*offset..*offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let zero_root = build_root(&momt_zero, None);
        let zero_material = zero_root.resolve_material(0, 0.0).unwrap();
        assert!(zero_root.uses_texture_file_data_ids());
        assert_eq!(zero_material.shader_texture_count, 9);
        assert_eq!(zero_material.layers.len(), 9);
        assert_eq!(zero_material.layers[1].texture_file_data_id, None);
        assert_eq!(zero_material.effective_shader, 23);
        assert_eq!(zero_material.missing_texture_references, 0);
        assert!(!zero_material.shader_fallback_applied);

        let mut momt_missing = vec![0u8; 64];
        momt_missing[4..8].copy_from_slice(&18u32.to_le_bytes());
        momt_missing[0x0C..0x10].copy_from_slice(&101u32.to_le_bytes());
        momt_missing[0x18..0x1C].copy_from_slice(&0u32.to_le_bytes());
        momt_missing[0x24..0x28].copy_from_slice(&303u32.to_le_bytes());
        let missing_root = build_root(&momt_missing, None);
        let missing_material = missing_root.resolve_material(0, 0.0).unwrap();
        assert_eq!(missing_material.missing_texture_references, 1);
        assert_eq!(missing_material.effective_shader, 4);
        assert!(missing_material.shader_fallback_applied);
    }

    #[test]
    fn routes_secondary_mocv_and_moc2_streams_and_roundtrips() {
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);
        let write = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        write(&mut cursor, b"MVER", &17u32.to_le_bytes());

        let mut mogp = Vec::new();
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0x2a05u32.to_le_bytes());
        for _ in 0..6 {
            mogp.extend_from_slice(&0.0f32.to_le_bytes());
        }
        for _ in 0..6 {
            mogp.extend_from_slice(&0u16.to_le_bytes());
        }
        mogp.extend_from_slice(&[0u8; 4]);
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0i16.to_le_bytes());
        mogp.extend_from_slice(&0i16.to_le_bytes());
        assert_eq!(mogp.len(), 68);

        let mut nested = Vec::new();
        let write_nested = |out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| {
            let mut magic = *id;
            magic.reverse();
            out.extend_from_slice(&magic);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
        };
        write_nested(&mut nested, b"MOCV", &[10, 20, 30, 255]);
        write_nested(&mut nested, b"MOCV", &[1, 2, 3, 4]);
        write_nested(&mut nested, b"MOC2", &[5, 6, 7, 8]);
        mogp.extend_from_slice(&nested);
        write(&mut cursor, b"MOGP", &mogp);

        let mut read_cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut read_cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.vertex_colors.len(), 1);
        assert_eq!(group.vertex_colors[0].b, 10);
        assert_eq!(group.secondary_vertex_colors.len(), 1);
        assert_eq!(group.secondary_vertex_colors[0].a, 4);
        assert_eq!(group.moc2_colors.len(), 1);
        assert_eq!(group.moc2_colors[0].r, 7);

        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        let rewritten = written.into_inner();
        assert_eq!(rewritten, data);

        let mut reparsed_cursor = Cursor::new(rewritten);
        let crate::ParsedWmo::Group(reparsed) = crate::parse_wmo(&mut reparsed_cursor).unwrap()
        else {
            panic!("expected reparsed group");
        };
        let diff = crate::compare_wmo_groups(&group, &reparsed);
        assert!(diff.content_fields_preserved());
        assert!(diff.secondary_vertex_colors_equal && diff.moc2_colors_equal);

        let mut clear_flags = group.clone();
        clear_flags.flags &= !0x04;
        assert!(!clear_flags.has_vertex_colors());
    }

    #[test]
    fn computes_pinned_mocv_split_count_from_batches_or_flag() {
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);
        let write = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        write(&mut cursor, b"MVER", &17u32.to_le_bytes());
        let mut mogp = Vec::new();
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0x2a05u32.to_le_bytes());
        for _ in 0..6 {
            mogp.extend_from_slice(&0.0f32.to_le_bytes());
        }
        mogp.extend_from_slice(&0u16.to_le_bytes());
        mogp.extend_from_slice(&0u16.to_le_bytes());
        mogp.extend_from_slice(&1u16.to_le_bytes());
        for _ in 0..3 {
            mogp.extend_from_slice(&0u16.to_le_bytes());
        }
        mogp.extend_from_slice(&[0u8; 4]);
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0u32.to_le_bytes());
        mogp.extend_from_slice(&0i16.to_le_bytes());
        mogp.extend_from_slice(&0i16.to_le_bytes());
        assert_eq!(mogp.len(), 68);
        let mut movt = Vec::new();
        for _ in 0..2 {
            for _ in 0..3 {
                movt.extend_from_slice(&0.0f32.to_le_bytes());
            }
        }
        let mut nested = Vec::new();
        let write_nested = |out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]| {
            let mut magic = *id;
            magic.reverse();
            out.extend_from_slice(&magic);
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(body);
        };
        write_nested(&mut nested, b"MOVT", &movt);
        let mut moba = Vec::new();
        for (max_index, flags, high) in [(5u16, 0u8, 0u8), (3u16, 4u8, 1u8)] {
            let mut rec = vec![0u8; 24];
            rec[1] = high;
            rec[0x10..0x12].copy_from_slice(&6u16.to_le_bytes());
            rec[0x14..0x16].copy_from_slice(&max_index.to_le_bytes());
            rec[0x16] = flags;
            moba.extend_from_slice(&rec);
        }
        write_nested(&mut nested, b"MOBA", &moba);
        mogp.extend_from_slice(&nested);
        write(&mut cursor, b"MOGP", &mogp);

        let mut read_cursor = Cursor::new(data);
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut read_cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mocv_split_count(), 6);
        let mut extended = group;
        extended.trans_batch_count = 2;
        assert_eq!(extended.mocv_split_count(), 65_540);
        extended.flags |= 0x400;
        assert_eq!(extended.mocv_split_count(), 2);
    }
}
