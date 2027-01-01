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

    #[test]
    fn applies_pinned_antiportal_group_path_and_mogi_mutation() {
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
        let mogn = b"\0\0antiportal\0";
        write(&mut cursor, b"MOGN", mogn);
        let mut mogi = vec![0u8; 32];
        mogi[0x1c..0x20].copy_from_slice(&(-1i32).to_le_bytes());
        write(&mut cursor, b"MOGI", &mogi);
        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let mut root = parse_root_file(&mut read_cursor, discovery).unwrap();
        assert_eq!(root.group_name_at_offset(2), Some("antiportal"));
        let mut flags = 0x2a05u32;
        assert!(crate::apply_wmo_antiportal_group_path(
            &mut flags, 0, 2, &mut root, 0
        ));
        assert_eq!(flags, 0x0400_2a85);
        assert_eq!(root.group_info[0].flags, 0x0400_0080);

        let mut normal_flags = 0x2a05u32;
        assert!(!crate::apply_wmo_antiportal_group_path(
            &mut normal_flags,
            0,
            0,
            &mut root,
            0,
        ));
        assert_eq!(normal_flags, 0x2a05);

        let mut skip_flags = 0x2a05u32;
        assert!(crate::apply_wmo_antiportal_group_path(
            &mut skip_flags,
            0x100,
            2,
            &mut root,
            0,
        ));
        assert_eq!(skip_flags, 0x2a05);
    }

    fn synth_group_with_nested(nested_chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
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
        for (id, body) in nested_chunks {
            let mut magic = **id;
            magic.reverse();
            mogp.extend_from_slice(&magic);
            mogp.extend_from_slice(&(body.len() as u32).to_le_bytes());
            mogp.extend_from_slice(body);
        }
        write(&mut cursor, b"MOGP", &mogp);
        data
    }

    #[test]
    fn parses_remaining_pinned_dispatcher_group_chunks() {
        let mut nested: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
        let pairs: Vec<(&[u8; 4], Vec<u16>)> = vec![
            (b"MNLR", vec![0x1111, 0x2222]),
            (b"MFBR", vec![0x3333, 0x4444, 0x5555]),
            (b"MFVR", vec![0x6666]),
            (b"MAVR", vec![0x7777, 0x8888]),
            (b"MBVR", vec![0x9999]),
            (b"MPVR", vec![0xaaaa, 0xbbbb]),
        ];
        for (id, values) in &pairs {
            let mut body = Vec::new();
            for value in values {
                body.extend_from_slice(&value.to_le_bytes());
            }
            nested.push((*id, body));
        }
        for (id, size) in [
            (b"MLSP", 8usize),
            (b"MLSO", 8),
            (b"MLSS", 8),
            (b"MLSK", 8),
            (b"MOLP", 44),
            (b"MOLS", 56),
            (b"MOP2", 96),
            (b"MOPL", 16),
            (b"MOS2", 108),
        ] {
            let count = 2usize;
            let mut body = Vec::with_capacity(count * size);
            for index in 0..count {
                for byte in 0..size {
                    body.push(
                        (index as u8)
                            .wrapping_mul(37)
                            .wrapping_add(byte as u8)
                            .wrapping_add(id[3]),
                    );
                }
            }
            nested.push((id, body));
        }
        let mut mopb = Vec::new();
        let mut batch = vec![0u8; 24];
        batch[0x10..0x12].copy_from_slice(&7u16.to_le_bytes());
        batch[0x14..0x16].copy_from_slice(&42u16.to_le_bytes());
        batch[0x16] = 3;
        batch[0x17] = 9;
        mopb.extend_from_slice(&batch);
        nested.push((b"MOPB", mopb));
        nested.push((b"MDAL", 0x1234_5678u32.to_le_bytes().to_vec()));
        nested.push((
            b"MOGX",
            [0x89ab_cdefu32.to_le_bytes(), 0x42u32.to_le_bytes()].concat(),
        ));
        let mut bvh = Vec::new();
        bvh.extend_from_slice(&0x3148_4243u32.to_le_bytes());
        bvh.extend_from_slice(&4u32.to_le_bytes());
        bvh.extend_from_slice(&2u32.to_le_bytes());
        bvh.extend_from_slice(&0x55aa_55aau32.to_le_bytes());
        for value in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0] {
            bvh.extend_from_slice(&value.to_le_bytes());
        }
        bvh.extend(std::iter::repeat_n(0x11u8, 32));
        bvh.extend(std::iter::repeat_n(0x22u8, 32));
        nested.push((b"MBVH", bvh.clone()));

        let data = synth_group_with_nested(&nested);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mnlr_refs, vec![0x1111, 0x2222]);
        assert_eq!(group.mfbr_refs, vec![0x3333, 0x4444, 0x5555]);
        assert_eq!(group.mfvr_refs, vec![0x6666]);
        assert_eq!(group.mavr_refs, vec![0x7777, 0x8888]);
        assert_eq!(group.mbvr_refs, vec![0x9999]);
        assert_eq!(group.mpvr_refs, vec![0xaaaa, 0xbbbb]);
        assert_eq!(group.mlsp_records.len(), 2);
        assert_eq!(group.mlso_records.len(), 2);
        assert_eq!(group.mlss_records.len(), 2);
        assert_eq!(group.mlsk_records.len(), 2);
        assert_eq!(group.molp_records.len(), 2);
        assert_eq!(group.mols_records.len(), 2);
        assert_eq!(group.mop2_records.len(), 2);
        assert_eq!(group.mopl_records.len(), 2);
        assert_eq!(group.mos2_records.len(), 2);
        assert_eq!(group.mopb_batches.len(), 1);
        assert_eq!(group.mopb_batches[0].max_index, 42);
        assert_eq!(group.mopb_batches[0].flags, 3);
        assert_eq!(group.mopb_batches[0].material_id, 9);
        assert_eq!(group.mdal_value, Some(0x1234_5678));
        assert_eq!(group.query_face_start, Some(0x89ab_cdef));
        assert_eq!(group.query_face_second_word, Some(0x42));
        let parsed_bvh = group.bvh.as_ref().expect("valid MBVH");
        assert_eq!(parsed_bvh.magic, 0x3148_4243);
        assert_eq!(parsed_bvh.version, 4);
        assert_eq!(parsed_bvh.count, 2);
        assert_eq!(parsed_bvh.reserved, 0x55aa_55aa);
        assert_eq!(parsed_bvh.bounds_min, [1.0, 2.0, 3.0]);
        assert_eq!(parsed_bvh.bounds_extent, [4.0, 5.0, 6.0]);
        assert_eq!(parsed_bvh.bounds_max(), [5.0, 7.0, 9.0]);
        assert_eq!(parsed_bvh.nodes[0], [0x11u8; 32]);
        assert_eq!(parsed_bvh.nodes[1], [0x22u8; 32]);
        for (id, _) in &nested {
            let id = std::str::from_utf8(*id).unwrap();
            assert!(
                !group.raw_extra_chunks.iter().any(|(cid, _)| cid == id),
                "{id} should be parsed, not preserved raw"
            );
            assert!(group.present_chunks.iter().any(|cid| cid == id));
        }

        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);
    }

    #[test]
    fn preserves_invalid_mbvh_payload_verbatim() {
        let mut invalid = Vec::new();
        invalid.extend_from_slice(&0x3148_4243u32.to_le_bytes());
        invalid.extend_from_slice(&3u32.to_le_bytes());
        invalid.extend_from_slice(&0u32.to_le_bytes());
        invalid.extend_from_slice(&[0u8; 0x1c]);
        assert_eq!(invalid.len(), 0x28);
        let data = synth_group_with_nested(&[(b"MBVH", invalid.clone())]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert!(group.bvh.is_none());
        assert_eq!(group.raw_extra_chunks, vec![("MBVH".to_string(), invalid)]);
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);
    }

    #[test]
    fn retains_every_motv_stream_and_round_trips() {
        let stream0: Vec<u8> = [0.25f32, 0.5, 0.75, 1.0]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let stream1: Vec<u8> = [1.25f32, 1.5, 1.75, 2.0]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let stream2: Vec<u8> = [2.25f32, 2.5, 2.75, 3.0]
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        let data =
            synth_group_with_nested(&[(b"MOTV", stream0), (b"MOTV", stream1), (b"MOTV", stream2)]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.texture_coord_streams.len(), 3);
        assert_eq!(group.pinned_texture_coord_stream_count(), 3);
        assert_eq!(group.texture_coords.len(), 2);
        assert_eq!(
            (group.texture_coords[0].u, group.texture_coords[0].v),
            (0.25, 0.5)
        );
        assert_eq!(
            (group.texture_coords[1].u, group.texture_coords[1].v),
            (0.75, 1.0)
        );
        assert_eq!(group.texture_coord_stream(1).unwrap().len(), 2);
        assert_eq!(group.texture_coord_stream(1).unwrap()[1].u, 1.75);
        assert_eq!(group.texture_coord_stream(2).unwrap()[0].v, 2.5);
        assert!(group.raw_extra_chunks.is_empty());
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);
    }

    fn mopl_test_vertices() -> [[f32; 3]; crate::MOPL_TERRAIN_VERTEX_COUNT] {
        let mut vertices = Vec::with_capacity(crate::MOPL_TERRAIN_VERTEX_COUNT);
        for row in 0..9usize {
            for col in 0..9usize {
                vertices.push([row as f32, col as f32, 0.0]);
            }
            if row < 8 {
                for col in 0..8usize {
                    vertices.push([row as f32 + 0.5, col as f32 + 0.5, 0.0]);
                }
            }
        }
        vertices.try_into().expect("145 MOPL test vertices")
    }

    fn mopl_plane(normal: [f32; 3], distance: f32) -> crate::WmoCutPlane {
        crate::WmoCutPlane { normal, distance }
    }

    fn mopl_box_planes(min: [f32; 3], max: [f32; 3]) -> [crate::WmoCutPlane; 6] {
        [
            mopl_plane([1.0, 0.0, 0.0], -min[0]),
            mopl_plane([-1.0, 0.0, 0.0], max[0]),
            mopl_plane([0.0, 1.0, 0.0], -min[1]),
            mopl_plane([0.0, -1.0, 0.0], max[1]),
            mopl_plane([0.0, 0.0, 1.0], -min[2]),
            mopl_plane([0.0, 0.0, -1.0], max[2]),
        ]
    }

    #[test]
    fn clips_pinned_mopl_terrain_hole_masks() {
        let vertices = mopl_test_vertices();
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert_eq!(
            crate::pinned_mopl_terrain_hole_mask(&[], &vertices, &identity),
            0
        );
        let single = mopl_box_planes([1.1, 2.1, -1.0], [1.9, 2.9, 1.0]);
        assert_eq!(
            crate::pinned_mopl_terrain_hole_mask(&single, &vertices, &identity),
            1_u64 << 10
        );
        let all = mopl_box_planes([-1.0, -1.0, -1.0], [10.0, 10.0, 1.0]);
        assert_eq!(
            crate::pinned_mopl_terrain_hole_mask(&all, &vertices, &identity),
            u64::MAX
        );
        let outside = mopl_box_planes([10.0, 10.0, -1.0], [11.0, 11.0, 1.0]);
        assert_eq!(
            crate::pinned_mopl_terrain_hole_mask(&outside, &vertices, &identity),
            0
        );
        let translated = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [5.0, 7.0, 0.0, 1.0],
        ];
        let shifted = mopl_box_planes([6.1, 9.1, -1.0], [6.9, 9.9, 1.0]);
        assert_eq!(
            crate::pinned_mopl_terrain_hole_mask(&shifted, &vertices, &translated),
            1_u64 << 10
        );
        let record: [u8; 16] = [
            0x00, 0x00, 0x80, 0x3f, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x40, 0x40, 0x00, 0x00,
            0x80, 0x3f,
        ];
        let plane = crate::WmoCutPlane::from_record(&record);
        assert_eq!(plane.normal, [1.0, 2.0, 3.0]);
        assert_eq!(plane.distance, 1.0);
        assert!((plane.signed_distance([1.0, 1.0, 1.0]) - 7.0).abs() < 1e-6);
    }

    #[test]
    fn decodes_mopl_records_and_group_mask() {
        let planes = mopl_box_planes([1.1, 2.1, -1.0], [1.9, 2.9, 1.0]);
        let mut payload = Vec::new();
        for plane in planes {
            let mut record = [0u8; 16];
            for (index, value) in plane
                .normal
                .iter()
                .chain(std::iter::once(&plane.distance))
                .enumerate()
            {
                record[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
            }
            payload.extend_from_slice(&record);
        }
        let parsed = crate::parse_wmo(&mut Cursor::new(synth_group_with_nested(&[(
            b"MOPL", payload,
        )])))
        .unwrap();
        let crate::ParsedWmo::Group(group) = parsed else {
            panic!("expected group");
        };
        let decoded = group.pinned_mopl_planes();
        assert_eq!(decoded.len(), 6);
        assert_eq!(decoded[0].normal, [1.0, 0.0, 0.0]);
        assert_eq!(decoded[0].distance, -1.1);
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert_eq!(
            group.pinned_mopl_terrain_hole_mask(&mopl_test_vertices(), &identity),
            1_u64 << 10
        );
    }

    #[test]
    fn derives_pinned_collision_filter_mask() {
        assert_eq!(crate::pinned_collision_filter_mask(0), 0x8001ac);
        assert_eq!(crate::pinned_collision_filter_mask(0x20), 0x800188);
        assert_eq!(crate::pinned_collision_filter_mask(0xff), 0xa001ca);
        assert_eq!(
            crate::pinned_collision_filter_mask(0x1e2feb89414c343c) & 0xff7f,
            0x100
        );
        assert_eq!(
            crate::pinned_collision_filter_mask(0xe8e5b4617589a82b) & 0xff7f,
            0x108
        );
    }

    #[test]
    fn expands_mopy_and_overrides_with_mpy2_shared_material_table() {
        let mopy: Vec<u8> = vec![
            0x20, 0xff, // render, sentinel material
            0x08, 5, // collision, material 5
            0x04, 7, // detail, material 7
            0x81, 0, // collide-hit/unk + material 0
        ];
        let mut mpy2 = Vec::new();
        for (flags, material) in [
            (0x0008u16, 0x0002u16),
            (0x0020u16, 0xffffu16),
            (0x1234u16, 0xabcd_u16),
            (0x0004u16, 0x0000u16),
        ] {
            mpy2.extend_from_slice(&flags.to_le_bytes());
            mpy2.extend_from_slice(&material.to_le_bytes());
        }
        let data = synth_group_with_nested(&[(b"MOPY", mopy), (b"MPY2", mpy2)]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.material_info.len(), 4);
        assert_eq!(group.material_info[0].flags, 0x20);
        assert_eq!(group.material_info[0].material_id, 0xff);
        assert_eq!(group.material_info[1].flags, 0x08);
        assert_eq!(group.material_info[1].material_id, 5);
        assert_eq!(
            crate::chunks::WmoTriangleMaterial::from_mopy(0x20, 0xff),
            crate::chunks::WmoTriangleMaterial {
                flags: 0x20,
                material_id: 0xffff
            }
        );
        assert_eq!(
            crate::chunks::WmoTriangleMaterial::from_mopy(0x08, 5).material_index(),
            Some(5)
        );
        assert_eq!(group.pinned_triangle_material_count(), 4);
        assert_eq!(
            group.pinned_triangle_material(0),
            Some(crate::chunks::WmoTriangleMaterial {
                flags: 0x0008,
                material_id: 0x0002
            })
        );
        assert_eq!(
            group.pinned_triangle_material(1).unwrap().material_index(),
            None
        );
        // MPY2 appeared after MOPY, so it wins the shared table while the
        // MOPY expansion marker remains set (pinned +0x368).
        assert_eq!(
            group.pinned_triangle_material_source,
            Some(crate::chunks::WmoTriangleMaterialSource::Mpy2)
        );
        assert!(group.mopy_expansion_marker);
        assert_eq!(
            group.pinned_triangle_materials,
            vec![
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x0008,
                    material_id: 0x0002
                },
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x0020,
                    material_id: 0xffff
                },
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x1234,
                    material_id: 0xabcd
                },
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x0004,
                    material_id: 0x0000
                },
            ]
        );
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);

        // Reversed chunk order: MOPY after MPY2 must win the shared table.
        let reversed = synth_group_with_nested(&[
            (
                b"MPY2",
                [
                    0x0008u16.to_le_bytes(),
                    0x0002u16.to_le_bytes(),
                    0x0020u16.to_le_bytes(),
                    0xffffu16.to_le_bytes(),
                    0x1234u16.to_le_bytes(),
                    0xabcd_u16.to_le_bytes(),
                    0x0004u16.to_le_bytes(),
                    0x0000u16.to_le_bytes(),
                ]
                .concat(),
            ),
            (
                b"MOPY",
                vec![0x02, 0x03, 0x20, 0xff, 0x04, 0x07, 0x81, 0x00],
            ),
        ]);
        let mut cursor = Cursor::new(reversed.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(
            group.pinned_triangle_material_source,
            Some(crate::chunks::WmoTriangleMaterialSource::Mopy)
        );
        assert!(group.mopy_expansion_marker);
        assert_eq!(
            group.pinned_triangle_material(0),
            Some(crate::chunks::WmoTriangleMaterial {
                flags: 0x02,
                material_id: 3
            })
        );
        assert_eq!(
            group.pinned_triangle_material(1),
            Some(crate::chunks::WmoTriangleMaterial {
                flags: 0x20,
                material_id: 0xffff
            })
        );
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), reversed);
    }

    #[test]
    fn duplicate_mopy_and_mpy2_update_table_without_losing_roundtrip() {
        let mopy1 = vec![0x20, 0xff, 0x08, 1];
        let mopy2 = vec![0x04, 9, 0x02, 3];
        let mut mpy2a = Vec::new();
        for (flags, material) in [(0x0008u16, 0x0002u16), (0x0020u16, 0x0003u16)] {
            mpy2a.extend_from_slice(&flags.to_le_bytes());
            mpy2a.extend_from_slice(&material.to_le_bytes());
        }
        let mut mpy2b = Vec::new();
        for (flags, material) in [(0x0002u16, 0x0004u16), (0x0000u16, 0x0005u16)] {
            mpy2b.extend_from_slice(&flags.to_le_bytes());
            mpy2b.extend_from_slice(&material.to_le_bytes());
        }
        let data = synth_group_with_nested(&[
            (b"MOPY", mopy1),
            (b"MPY2", mpy2a),
            (b"MOPY", mopy2),
            (b"MPY2", mpy2b),
        ]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.material_info.len(), 2);
        assert_eq!(group.extended_materials.len(), 2);
        assert_eq!(group.raw_extra_chunks.len(), 2);
        assert_eq!(
            group.pinned_triangle_material_source,
            Some(crate::chunks::WmoTriangleMaterialSource::Mpy2)
        );
        assert!(group.mopy_expansion_marker);
        assert_eq!(
            group.pinned_triangle_materials,
            vec![
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x0002,
                    material_id: 0x0004
                },
                crate::chunks::WmoTriangleMaterial {
                    flags: 0x0000,
                    material_id: 0x0005
                },
            ]
        );
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);
    }

    #[test]
    fn resolves_mota_ranges_for_merged_batches_and_duplicate_last_wins() {
        let batches = [
            moba_record(1, 0, 3, 0, 2, 0, 0, 0),
            moba_record(2, 3, 2, 0, 4, 0, 0, 0),
        ];
        let mut moba = Vec::new();
        for record in &batches {
            moba.extend_from_slice(record);
        }
        let tangents = [
            [0.0f32, 0.0, 0.0, 1.0],
            [1.0f32, 0.0, 0.0, 1.0],
            [2.0f32, 0.0, 0.0, 1.0],
            [3.0f32, 0.0, 0.0, 1.0],
            [4.0f32, 0.0, 0.0, 1.0],
        ];
        let mut mota = Vec::new();
        mota.extend_from_slice(&0u16.to_le_bytes());
        mota.extend_from_slice(&3u16.to_le_bytes());
        for tangent in tangents {
            for value in tangent {
                mota.extend_from_slice(&value.to_le_bytes());
            }
        }
        let data = synth_group_with_nested(&[(b"MOBA", moba), (b"MOTA", mota.clone())]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mota_chunk_count, 1);
        assert_eq!(group.mota_first_payload.as_deref(), Some(mota.as_slice()));
        assert_eq!(group.pinned_mota_batch_span(0), Some((0, 3)));
        assert_eq!(group.pinned_mota_batch_span(1), Some((3, 5)));
        let first = group.pinned_mota_range_tangents(0, 3).unwrap();
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].tangent, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(first[2].tangent, [2.0, 0.0, 0.0, 1.0]);
        let crossing = group.pinned_mota_range_tangents(2, 3).unwrap();
        assert_eq!(crossing.len(), 3);
        assert_eq!(crossing[0].tangent, [2.0, 0.0, 0.0, 1.0]);
        assert_eq!(crossing[2].tangent, [4.0, 0.0, 0.0, 1.0]);
        let merged = group.pinned_mota_range_tangents(0, 5).unwrap();
        assert_eq!(merged.len(), 5);
        assert_eq!(merged[4].tangent, [4.0, 0.0, 0.0, 1.0]);
        assert!(group.pinned_mota_range_tangents(4, 3).is_none());
        assert!(group.pinned_mota_range_tangents(0, 6).is_none());

        let mut mota2 = Vec::new();
        mota2.extend_from_slice(&0u16.to_le_bytes());
        mota2.extend_from_slice(&0xffffu16.to_le_bytes());
        for tangent in [
            [9.0f32, 8.0, 7.0, -1.0],
            [6.0f32, 5.0, 4.0, -1.0],
            [3.0f32, 2.0, 1.0, -1.0],
        ] {
            for value in tangent {
                mota2.extend_from_slice(&value.to_le_bytes());
            }
        }
        let duplicate = synth_group_with_nested(&[
            (
                b"MOBA",
                batches[0]
                    .clone()
                    .into_iter()
                    .chain(batches[1].iter().copied())
                    .collect(),
            ),
            (b"MOTA", mota.clone()),
            (b"MOTA", mota2.clone()),
        ]);
        let mut cursor = Cursor::new(duplicate.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mota_chunk_count, 2);
        assert_eq!(group.mota_first_payload.as_deref(), Some(mota.as_slice()));
        assert_eq!(
            group.raw_extra_chunks,
            vec![("MOTA".to_string(), mota2.clone())]
        );
        assert_eq!(group.tangent_arrays.len(), 3);
        assert_eq!(group.tangent_arrays[0].tangent, [9.0, 8.0, 7.0, -1.0]);
        assert_eq!(group.tangent_arrays[1].tangent, [6.0, 5.0, 4.0, -1.0]);
        assert_eq!(group.tangent_arrays[2].tangent, [3.0, 2.0, 1.0, -1.0]);
        assert_eq!(group.pinned_mota_batch_span(0), Some((0, 3)));
        assert_eq!(group.pinned_mota_batch_span(1), None);
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), duplicate);
    }

    #[test]
    fn parses_pinned_mota_first_indices_and_c4_tangents() {
        let batches = [
            moba_record(1, 0, 3, 0, 2, 0, 0, 0),
            moba_record(2, 3, 2, 0, 2, 0, 0, 0),
        ];
        let mut moba = Vec::new();
        for record in &batches {
            moba.extend_from_slice(record);
        }
        let mut mota = Vec::new();
        mota.extend_from_slice(&1u16.to_le_bytes());
        mota.extend_from_slice(&0xffffu16.to_le_bytes());
        for tangent in [
            [0.25f32, 0.5, 0.75, 1.0],
            [1.25f32, 1.5, 1.75, -1.0],
            [2.25f32, 2.5, 2.75, 1.0],
            [3.25f32, 3.5, 3.75, -1.0],
        ] {
            for value in tangent {
                mota.extend_from_slice(&value.to_le_bytes());
            }
        }
        mota.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
        let data = synth_group_with_nested(&[(b"MOBA", moba), (b"MOTA", mota)]);
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert!(group.has_pinned_mota());
        assert_eq!(group.mota_first_indices, vec![1, 0xffff]);
        assert_eq!(group.tangent_arrays.len(), 4);
        assert_eq!(group.tangent_arrays[0].tangent, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!(group.tangent_arrays[3].tangent, [3.25, 3.5, 3.75, -1.0]);
        assert_eq!(group.mota_trailing_bytes, vec![0xAA, 0xBB, 0xCC]);
        assert_eq!(group.pinned_mota_batch_span(0), Some((1, 4)));
        assert_eq!(group.pinned_mota_batch_tangents(0).unwrap().len(), 3);
        assert_eq!(
            group.pinned_mota_batch_tangents(0).unwrap()[0].tangent,
            [1.25, 1.5, 1.75, -1.0]
        );
        assert_eq!(group.pinned_mota_batch_span(1), None);
        assert!(group.pinned_mota_batch_tangents(1).is_none());
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);
    }

    #[test]
    fn routes_duplicate_mocv_and_moc2_chunks_with_last_secondary_winner() {
        let mocv1 = vec![1u8, 2, 3, 255];
        let mocv2 = vec![4u8, 5, 6, 254];
        let mocv3 = vec![7u8, 8, 9, 253];
        let moc2x = vec![10u8, 11, 12, 252];
        let moc2y = vec![13u8, 14, 15, 251];
        let nested = vec![
            (b"MOCV", mocv1.clone()),
            (b"MOCV", mocv2.clone()),
            (b"MOCV", mocv3.clone()),
            (b"MOC2", moc2x.clone()),
            (b"MOC2", moc2y.clone()),
        ];
        let data = synth_group_with_nested(&nested);
        assert_eq!(&data[12..16], b"PGOM");
        let mut cursor = Cursor::new(data.clone());
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mocv_streams.len(), 3);
        assert_eq!(group.moc2_chunks.len(), 2);
        assert!(group.raw_extra_chunks.is_empty());
        assert_eq!(group.vertex_colors.len(), 1);
        assert_eq!(
            [
                group.vertex_colors[0].b,
                group.vertex_colors[0].g,
                group.vertex_colors[0].r,
                group.vertex_colors[0].a
            ],
            [1, 2, 3, 255]
        );
        assert_eq!(
            [
                group.secondary_vertex_colors[0].b,
                group.secondary_vertex_colors[0].g,
                group.secondary_vertex_colors[0].r,
                group.secondary_vertex_colors[0].a,
            ],
            [7, 8, 9, 253]
        );
        assert_eq!(
            [
                group.moc2_colors[0].b,
                group.moc2_colors[0].g,
                group.moc2_colors[0].r,
                group.moc2_colors[0].a
            ],
            [13, 14, 15, 251]
        );
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &group).unwrap();
        assert_eq!(written.into_inner(), data);

        let mut cleared = data.clone();
        let flags = u32::from_le_bytes(cleared[28..32].try_into().unwrap()) & !0x04;
        cleared[28..32].copy_from_slice(&flags.to_le_bytes());
        let mut cursor = Cursor::new(cleared.clone());
        let crate::ParsedWmo::Group(cleared_group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert!(cleared_group.vertex_colors.is_empty());
        assert_eq!(cleared_group.mocv_streams.len(), 3);
        assert_eq!(
            [
                cleared_group.secondary_vertex_colors[0].b,
                cleared_group.secondary_vertex_colors[0].g,
                cleared_group.secondary_vertex_colors[0].r,
                cleared_group.secondary_vertex_colors[0].a,
            ],
            [7, 8, 9, 253]
        );
        let mut written = Cursor::new(Vec::new());
        crate::write_parsed_group(&mut written, &cleared_group).unwrap();
        assert_eq!(written.into_inner(), cleared);
    }

    #[allow(clippy::too_many_arguments)]
    fn moba_record(
        material_id: u8,
        start_index: u32,
        count: u16,
        min_index: u16,
        max_index: u16,
        flags: u8,
        min_high: u8,
        max_high: u8,
    ) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(24);
        bytes.extend_from_slice(
            &((min_high as u16 | ((max_high as u16) << 8)) as i16).to_le_bytes(),
        );
        bytes.extend_from_slice(&[0u8; 4]);
        bytes.extend_from_slice(&[0u8; 6]);
        bytes.extend_from_slice(&start_index.to_le_bytes());
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(&min_index.to_le_bytes());
        bytes.extend_from_slice(&max_index.to_le_bytes());
        bytes.push(flags);
        bytes.push(material_id);
        assert_eq!(bytes.len(), 24);
        bytes
    }

    fn momt_entry(flags: u32, shader: u32, blend_mode: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 64];
        bytes[0..4].copy_from_slice(&flags.to_le_bytes());
        bytes[4..8].copy_from_slice(&shader.to_le_bytes());
        bytes[8..12].copy_from_slice(&blend_mode.to_le_bytes());
        bytes
    }

    fn mnld_record(file_data_id: u32) -> Vec<u8> {
        let mut record = vec![0u8; crate::chunks::WMO_MNLD_RECORD_SIZE];
        record[0x64..0x68].copy_from_slice(&file_data_id.to_le_bytes());
        record
    }

    #[test]
    fn synthesizes_pinned_mopb_batches_and_consumes_mnlr() {
        let mut moba = Vec::new();
        // Two mergeable batches for material 0 (flag 0x04 high bytes).
        moba.extend_from_slice(&moba_record(0, 0, 3, 1, 5, 0x04, 1, 1));
        moba.extend_from_slice(&moba_record(0, 3, 4, 2, 10, 0x04, 1, 2));
        // Material 1 shader 10 is omitted and flushes the current batch.
        moba.extend_from_slice(&moba_record(1, 7, 2, 0, 1, 0, 0, 0));
        // Material 2 has flags bit 0x04, so its merge key differs.
        moba.extend_from_slice(&moba_record(2, 10, 2, 0, 1, 0, 0, 0));
        // Blend mode 1 forces a unique key per batch (no merge).
        moba.extend_from_slice(&moba_record(3, 12, 1, 0, 0, 0, 0, 0));
        moba.extend_from_slice(&moba_record(3, 13, 1, 0, 0, 0, 0, 0));
        // Blend mode > 1 is omitted.
        moba.extend_from_slice(&moba_record(4, 14, 1, 0, 0, 0, 0, 0));

        let group_bytes = synth_group_with_nested(&[(b"MOBA", moba)]);
        let mut group_cursor = Cursor::new(group_bytes);
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut group_cursor).unwrap() else {
            panic!("expected group");
        };

        let mut root_bytes = Vec::new();
        let mut root_cursor = Cursor::new(&mut root_bytes);
        let write_root = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        write_root(&mut root_cursor, b"MVER", &17u32.to_le_bytes());
        write_root(&mut root_cursor, b"MOHD", &[0u8; 64]);
        let mut momt = Vec::new();
        momt.extend_from_slice(&momt_entry(0, 0, 0));
        momt.extend_from_slice(&momt_entry(0, 10, 0));
        momt.extend_from_slice(&momt_entry(4, 0, 0));
        momt.extend_from_slice(&momt_entry(0, 0, 1));
        momt.extend_from_slice(&momt_entry(0, 0, 2));
        write_root(&mut root_cursor, b"MOMT", &momt);
        let mut mnld = Vec::new();
        mnld.extend_from_slice(&mnld_record(129268));
        mnld.extend_from_slice(&mnld_record(0));
        mnld.extend_from_slice(&mnld_record(130081));
        write_root(&mut root_cursor, b"MNLD", &mnld);
        let mut root_cursor = Cursor::new(root_bytes.clone());
        let crate::ParsedWmo::Root(root) = crate::parse_wmo(&mut root_cursor).unwrap() else {
            panic!("expected root");
        };
        assert_eq!(root.node_layers.len(), 3);
        assert_eq!(root.node_layers[0].image_file_data_id(), 129268);
        let mut written_root = Cursor::new(Vec::new());
        crate::write_parsed_root(&mut written_root, &root).unwrap();
        assert_eq!(written_root.into_inner(), root_bytes);

        let batches = group.pinned_mopb_batches(&root);
        assert_eq!(batches.len(), 4);
        assert_eq!(batches[0].flags, 6);
        assert_eq!(batches[0].pinned_material_id(), 0);
        assert_eq!(batches[0].start_index, 0);
        assert_eq!(batches[0].count, 7);
        assert_eq!(batches[0].min_index, 1);
        assert_eq!(batches[0].max_index, 10);
        assert_eq!(batches[0].pinned_min_index(), 0x10001);
        assert_eq!(batches[0].pinned_max_index(), 0x2000a);
        assert_eq!(batches[1].pinned_material_id(), 2);
        assert_eq!(batches[1].start_index, 10);
        assert_eq!(batches[2].pinned_material_id(), 3);
        assert_eq!(batches[2].start_index, 12);
        assert_eq!(batches[3].pinned_material_id(), 3);
        assert_eq!(batches[3].start_index, 13);

        let mut explicit_mopb = Vec::new();
        let mut merged = vec![0u8; 24];
        merged[0x0a..0x0c].copy_from_slice(&300u16.to_le_bytes());
        merged[0x14..0x16].copy_from_slice(&7u16.to_le_bytes());
        merged[0x16] = 0x02;
        explicit_mopb.extend_from_slice(&merged);
        let explicit_bytes =
            synth_group_with_nested(&[(b"MOBA", Vec::new()), (b"MOPB", explicit_mopb)]);
        let mut explicit_cursor = Cursor::new(explicit_bytes);
        let crate::ParsedWmo::Group(explicit_group) =
            crate::parse_wmo(&mut explicit_cursor).unwrap()
        else {
            panic!("expected group");
        };
        let effective = explicit_group.pinned_mopb_batches(&root);
        assert_eq!(effective.len(), 1);
        assert_eq!(effective[0].pinned_material_id(), 300);
        assert_eq!(effective[0].flags, 0x02);

        let mnlr_payload: Vec<u8> = [0u16, 0, 2, 1, 99]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut moba_for_mnlr = Vec::new();
        moba_for_mnlr.extend_from_slice(&moba_record(0, 0, 3, 1, 5, 0x04, 1, 1));
        let mnlr_bytes =
            synth_group_with_nested(&[(b"MOBA", moba_for_mnlr), (b"MNLR", mnlr_payload)]);
        let mut mnlr_cursor = Cursor::new(mnlr_bytes);
        let crate::ParsedWmo::Group(mnlr_group) = crate::parse_wmo(&mut mnlr_cursor).unwrap()
        else {
            panic!("expected group");
        };
        assert_eq!(mnlr_group.mnlr_refs, vec![0, 0, 2, 1, 99]);
        let preloads = mnlr_group.pinned_mnlr_preloads(&root);
        assert_eq!(preloads.len(), 2);
        assert_eq!(preloads[0].index, 0);
        assert_eq!(preloads[0].file_data_id, 129268);
        assert_eq!(preloads[0].reference_count, 2);
        assert_eq!(preloads[1].index, 2);
        assert_eq!(preloads[1].file_data_id, 130081);
        assert_eq!(preloads[1].reference_count, 1);
    }

    #[test]
    fn synthesizes_pinned_mobs_batches_and_packs_chunks() {
        let mut root_bytes = Vec::new();
        let mut root_cursor = Cursor::new(&mut root_bytes);
        let write_root = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        write_root(&mut root_cursor, b"MVER", &17u32.to_le_bytes());
        write_root(&mut root_cursor, b"MOHD", &[0u8; 64]);
        let mut momt = Vec::new();
        momt.extend_from_slice(&momt_entry(0, 0, 0));
        momt.extend_from_slice(&momt_entry(4, 0, 0));
        momt.extend_from_slice(&momt_entry(0, 0, 1));
        momt.extend_from_slice(&momt_entry(0x100, 0, 0));
        write_root(&mut root_cursor, b"MOMT", &momt);
        let mut root_cursor = Cursor::new(root_bytes);
        let crate::ParsedWmo::Root(root) = crate::parse_wmo(&mut root_cursor).unwrap() else {
            panic!("expected root");
        };

        let mut moba = Vec::new();
        moba.extend_from_slice(&moba_record(0, 0, 2, 0, 1, 0, 0, 0));
        moba.extend_from_slice(&moba_record(0, 2, 3, 2, 4, 0, 0, 0));
        moba.extend_from_slice(&moba_record(1, 5, 2, 5, 6, 0, 0, 0));
        moba.extend_from_slice(&moba_record(2, 7, 1, 7, 7, 0, 0, 0));
        moba.extend_from_slice(&moba_record(3, 8, 1, 8, 8, 0, 0, 0));
        moba.extend_from_slice(&moba_record(0, 9, 1, 9, 9, 0, 0, 0));
        let group_bytes = synth_group_with_nested(&[(b"MOBA", moba)]);
        let mut group_cursor = Cursor::new(group_bytes);
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut group_cursor).unwrap() else {
            panic!("expected group");
        };
        let mobs = group.pinned_mobs_batches(&root, 0);
        assert_eq!(mobs.len(), 3);
        assert_eq!(mobs[0].flags, 0x86);
        assert_eq!(mobs[0].pinned_material_id(), 0);
        assert_eq!(mobs[0].start_index, 0);
        assert_eq!(mobs[0].count, 5);
        assert_eq!(mobs[0].min_index, 0);
        assert_eq!(mobs[0].max_index, 4);
        assert_eq!(mobs[1].pinned_material_id(), 1);
        assert_eq!(mobs[1].flags, 0x86);
        assert_eq!(mobs[1].start_index, 5);
        assert_eq!(mobs[2].pinned_material_id(), 2);
        assert_eq!(mobs[2].flags, 0x06);
        assert_eq!(mobs[2].start_index, 7);

        let explicit_mobs = crate::parse_wmo(&mut Cursor::new(synth_group_with_nested(&[
            (b"MOBA", Vec::new()),
            (b"MOBS", moba_record(0, 0, 4, 0, 3, 0, 0, 0)),
        ])))
        .unwrap();
        let crate::ParsedWmo::Group(explicit_group) = explicit_mobs else {
            panic!("expected group");
        };
        // Enabled synthesis overwrites explicit MOBS (and empty MOBA yields 0).
        assert!(explicit_group.pinned_mobs_batches(&root, 0).is_empty());
        let mut disabled = explicit_group.clone();
        disabled.flags2 = 0x20;
        let explicit = disabled.pinned_mobs_batches(&root, 0);
        assert_eq!(explicit.len(), 1);
        assert_eq!(explicit[0].count, 4);
        assert_eq!(explicit[0].pinned_material_id(), 0);
        let mut disabled_by_root_and_flag = explicit_group.clone();
        disabled_by_root_and_flag.flags |= 0x400;
        disabled_by_root_and_flag.flags2 = 0;
        assert!(!disabled_by_root_and_flag.pinned_mobs_synthesis_enabled(0x08));
        assert_eq!(
            disabled_by_root_and_flag
                .pinned_mobs_batches(&root, 0x08)
                .len(),
            1
        );
        assert!(explicit_group.pinned_mobs_synthesis_enabled(0x08));

        let mut mop2 = vec![0u8; 96];
        mop2[0] = 7;
        let mut mopl = vec![0u8; 16];
        mopl[0] = 8;
        let mut molp = vec![0u8; 44];
        molp[0] = 9;
        let mut mols = vec![0u8; 56];
        mols[0] = 10;
        let mut mos2 = vec![0u8; 108];
        mos2[0] = 11;
        let mut bvh = Vec::new();
        bvh.extend_from_slice(&0x3148_4243u32.to_le_bytes());
        bvh.extend_from_slice(&4u32.to_le_bytes());
        bvh.extend_from_slice(&1u32.to_le_bytes());
        bvh.extend_from_slice(&0u32.to_le_bytes());
        for value in [-10.0f32, -20.0, -30.0, 20.0, 40.0, 60.0] {
            bvh.extend_from_slice(&value.to_le_bytes());
        }
        bvh.extend(std::iter::repeat_n(0x33u8, 32));
        let packed_group = crate::parse_wmo(&mut Cursor::new(synth_group_with_nested(&[
            (b"MOLP", molp),
            (b"MOP2", mop2),
            (b"MOLS", mols),
            (b"MOS2", mos2),
            (
                b"MNLR",
                [1u16, 2].into_iter().flat_map(u16::to_le_bytes).collect(),
            ),
            (b"MOPL", mopl),
            (b"MOBA", moba_record(0, 0, 2, 0, 1, 0, 0, 0)),
            (b"MBVH", bvh),
        ])))
        .unwrap();
        let crate::ParsedWmo::Group(packed_group) = packed_group else {
            panic!("expected group");
        };
        assert!(packed_group.raw_extra_chunks.is_empty());
        let packed = packed_group.pinned_packed_data();
        assert_eq!(
            packed
                .spans
                .iter()
                .map(|span| (span.id, span.offset, span.length))
                .collect::<Vec<_>>(),
            vec![
                ("MOLP", 0, 44),
                ("MOP2", 44, 96),
                ("MOLS", 140, 56),
                ("MOS2", 196, 108),
                ("MNLR", 304, 4),
                ("MOPL", 308, 16),
                ("MOBA", 324, 24),
            ]
        );
        assert_eq!(packed.bytes.len(), 348);
        assert_eq!(packed.bytes[0], 9);
        assert_eq!(packed.bytes[44], 7);
        assert_eq!(packed.bytes[140], 10);
        assert_eq!(packed.bytes[196], 11);
        let parsed_bvh = packed_group.bvh.as_ref().expect("valid MBVH");
        assert_eq!(parsed_bvh.node_count(), 1);
        assert_eq!(
            parsed_bvh.bounds(),
            ([-10.0, -20.0, -30.0], [10.0, 20.0, 30.0])
        );
        assert!(parsed_bvh.contains_point([0.0, 0.0, 0.0]));
        assert!(!parsed_bvh.contains_point([11.0, 0.0, 0.0]));
        let descriptor = parsed_bvh.pinned_block_descriptor();
        assert_eq!(descriptor.flags, 1);
        assert_eq!(descriptor.node_count, 1);
        assert_eq!(descriptor.node_bytes_len, 32);
        assert_eq!(descriptor.bounds_min, [-10.0, -20.0, -30.0]);
        assert_eq!(descriptor.bounds_extent, [20.0, 40.0, 60.0]);
        assert_eq!(descriptor.bounds_max(), [10.0, 20.0, 30.0]);
        assert_eq!(parsed_bvh.node_bytes(), vec![0x33u8; 32]);
        let hit = parsed_bvh
            .ray_interval([-20.0, 0.0, 0.0], [1.0, 0.0, 0.0])
            .expect("ray hit");
        assert!((hit.0 - 10.0).abs() < 1e-6);
        assert!((hit.1 - 30.0).abs() < 1e-6);
        assert!(parsed_bvh.intersects_ray([-20.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
        assert!(!parsed_bvh.intersects_ray([-20.0, 50.0, 0.0], [1.0, 0.0, 0.0]));
        assert!(!parsed_bvh.intersects_ray([20.0, 0.0, 0.0], [1.0, 0.0, 0.0]));
    }

    #[test]
    fn resolves_pinned_mdal_ambient_replacement_color() {
        let bytes = synth_group_with_nested(&[(b"MDAL", vec![0x56, 0x34, 0x12, 0x80])]);
        let mut cursor = Cursor::new(bytes);
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mdal_value, Some(0x8012_3456));
        assert_eq!(group.mdal_replacement_rgb(), Some([0x12, 0x34, 0x56]));
        let sentinel = synth_group_with_nested(&[(b"MDAL", vec![0xff; 4])]);
        let mut cursor = Cursor::new(sentinel);
        let crate::ParsedWmo::Group(group) = crate::parse_wmo(&mut cursor).unwrap() else {
            panic!("expected group");
        };
        assert_eq!(group.mdal_value, Some(u32::MAX));
        assert_eq!(group.mdal_replacement_rgb(), None);
    }

    #[test]
    fn test_volume_root_chunks_round_trip() {
        let write = |cursor: &mut Cursor<&mut Vec<u8>>, id: &[u8; 4], body: &[u8]| {
            let header = ChunkHeader {
                id: ChunkId::from_bytes(*id),
                size: body.len() as u32,
            };
            header.write(cursor).unwrap();
            cursor.write_all(body).unwrap();
        };
        let mut data = Vec::new();
        let mut cursor = Cursor::new(&mut data);
        write(&mut cursor, b"MVER", &17u32.to_le_bytes());
        write(&mut cursor, b"MOHD", &[0u8; 64]);
        let mut mavd = vec![0u8; 48];
        mavd[0..4].copy_from_slice(&1.5f32.to_le_bytes());
        mavd[0x0c..0x10].copy_from_slice(&2.0f32.to_le_bytes());
        mavd[0x10..0x14].copy_from_slice(&6.0f32.to_le_bytes());
        mavd[0x14..0x18].copy_from_slice(&[10, 20, 30, 255]);
        mavd[0x20..0x24].copy_from_slice(&1u32.to_le_bytes());
        mavd[0x24..0x26].copy_from_slice(&3u16.to_le_bytes());
        write(&mut cursor, b"MAVD", &mavd);
        write(&mut cursor, b"MAVG", &mavd);
        let mut mbvd = vec![0u8; 128];
        mbvd[0x60..0x64].copy_from_slice(&2.5f32.to_le_bytes());
        mbvd[0x64..0x68].copy_from_slice(&[40, 50, 60, 255]);
        mbvd[0x74..0x76].copy_from_slice(&7u16.to_le_bytes());
        write(&mut cursor, b"MBVD", &mbvd);
        let mut mpvd = vec![0u8; 0x10b0];
        mpvd[0..4].copy_from_slice(&99u32.to_le_bytes());
        write(&mut cursor, b"MPVD", &mpvd);

        let mut read_cursor = Cursor::new(data);
        let discovery = discover_chunks(&mut read_cursor).unwrap();
        read_cursor.seek(std::io::SeekFrom::Start(0)).unwrap();
        let root = parse_root_file(&mut read_cursor, discovery).unwrap();
        assert_eq!(root.ambient_volumes.len(), 1);
        assert_eq!(root.ambient_volumes[0].start, 2.0);
        assert_eq!(root.ambient_volumes[0].end, 6.0);
        assert_eq!(root.ambient_volumes[0].filter_id, 3);
        assert_eq!(root.ambient_group_volumes.len(), 1);
        assert_eq!(root.box_volumes.len(), 1);
        assert_eq!(root.box_volumes[0].end, 2.5);
        assert_eq!(root.box_volumes[0].color1, [40, 50, 60, 255]);
        assert_eq!(root.box_volumes[0].filter_id, 7);
        assert_eq!(root.particulate_volumes.len(), 1);
        assert_eq!(&root.particulate_volumes[0].raw[0..4], &99u32.to_le_bytes());

        let bytes = crate::to_bytes_parsed_root_checked(&root).expect("root roundtrip");
        let mut reparsed_cursor = Cursor::new(bytes);
        let reparsed = crate::parse_wmo(&mut reparsed_cursor).unwrap();
        let crate::ParsedWmo::Root(reparsed) = reparsed else {
            panic!("expected root");
        };
        assert_eq!(reparsed.ambient_volumes, root.ambient_volumes);
        assert_eq!(reparsed.ambient_group_volumes, root.ambient_group_volumes);
        assert_eq!(reparsed.box_volumes, root.box_volumes);
        assert_eq!(reparsed.particulate_volumes, root.particulate_volumes);
        let diff = crate::compare_wmo_roots(&root, &reparsed);
        assert!(diff.content_fields_preserved());
        assert!(diff.ambient_volumes_equal && diff.box_volumes_equal);
    }

    fn bvh_test_leaf(vertices: [[u16; 3]; 3]) -> [u8; 32] {
        let packed: Vec<u64> = vertices
            .iter()
            .map(|v| u64::from(v[0]) | (u64::from(v[1]) << 13) | (u64::from(v[2]) << 26))
            .collect();
        let [v0, v1, v2] = [packed[0], packed[1], packed[2]];
        let d0 = (0x8000u32 | u32::from(vertices[0][0])) << 16;
        let d1 = (v0 >> 13) as u32 | (((v1 & 0x3f) as u32) << 26);
        let d2 = (v1 >> 6) as u32;
        let d3 = ((v2 & 0x7fff_ffff) as u32) << 1 | ((v1 >> 38) as u32 & 1);
        let d4 = ((v2 >> 31) & 0xff) as u32;
        let mut node = [0u8; 32];
        for (index, word) in [d0, d1, d2, d3, d4].into_iter().enumerate() {
            node[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
        node
    }

    fn bvh_test_wide(
        bounds_min: [f32; 3],
        bounds_extent: [f32; 3],
        first_child: u32,
        children: [Option<([f32; 3], [f32; 3])>; 8],
        internal_mask: u8,
    ) -> ([u8; 32], [u8; 32]) {
        let quantize = |value: f32, axis: usize, ceil: bool| -> u16 {
            let normalized =
                ((value - bounds_min[axis]) / bounds_extent[axis]).clamp(0.0, 1.0) * 65535.0;
            let rounded = if ceil {
                normalized.ceil()
            } else {
                normalized.floor()
            };
            rounded as u16
        };
        let present_mask: u8 = children
            .iter()
            .enumerate()
            .fold(0u8, |mask, (index, child)| {
                if child.is_some() {
                    mask | (1 << index)
                } else {
                    mask
                }
            });
        let mut min16 = [[0u16; 8]; 3];
        let mut max16 = [[0u16; 8]; 3];
        let mut global_min = [u16::MAX; 3];
        let mut global_max = [0u16; 3];
        for (child_index, child) in children.iter().enumerate() {
            if let Some((min, max)) = child {
                for axis in 0..3 {
                    min16[axis][child_index] = quantize(min[axis], axis, false);
                    max16[axis][child_index] = quantize(max[axis], axis, true);
                    global_min[axis] = global_min[axis].min(min16[axis][child_index]);
                    global_max[axis] = global_max[axis].max(max16[axis][child_index]);
                }
            }
        }
        let mut shifts = [0u8; 3];
        for axis in 0..3 {
            let range = u32::from(global_max[axis].saturating_sub(global_min[axis]));
            loop {
                let step = 1u32 << shifts[axis];
                let max_byte = range.div_ceil(step);
                if max_byte <= 255 || shifts[axis] == 15 {
                    break;
                }
                shifts[axis] += 1;
            }
        }
        let mut min_bytes = [[0u8; 8]; 3];
        let mut max_bytes = [[0u8; 8]; 3];
        for child_index in 0..8 {
            for axis in 0..3 {
                let step = 1u32 << shifts[axis];
                let base = u32::from(global_min[axis]);
                let min_delta = u32::from(min16[axis][child_index]).saturating_sub(base);
                let max_delta = u32::from(max16[axis][child_index]).saturating_sub(base);
                min_bytes[axis][child_index] = (min_delta / step) as u8;
                max_bytes[axis][child_index] = max_delta.div_ceil(step).min(255) as u8;
            }
        }
        let h0 = first_child;
        let h1 = u32::from(global_min[0]) | (u32::from(global_min[1]) << 16);
        let h2 = u32::from(global_min[2])
            | (u32::from(shifts[0]) << 16)
            | (u32::from(shifts[1]) << 20)
            | (u32::from(shifts[2]) << 24);
        let h3 = u32::from(present_mask) | (u32::from(internal_mask & present_mask) << 8);
        let mut first = [0u8; 32];
        let mut second = [0u8; 32];
        first[0..4].copy_from_slice(&h0.to_le_bytes());
        first[4..8].copy_from_slice(&h1.to_le_bytes());
        first[8..12].copy_from_slice(&h2.to_le_bytes());
        first[12..16].copy_from_slice(&h3.to_le_bytes());
        first[16..24].copy_from_slice(&min_bytes[0]);
        first[24..32].copy_from_slice(&min_bytes[1]);
        second[0..8].copy_from_slice(&min_bytes[2]);
        second[8..16].copy_from_slice(&max_bytes[0]);
        second[16..24].copy_from_slice(&max_bytes[1]);
        second[24..32].copy_from_slice(&max_bytes[2]);
        (first, second)
    }

    fn bvh_test_group(
        bounds_min: [f32; 3],
        bounds_extent: [f32; 3],
        nodes: Vec<[u8; 32]>,
    ) -> crate::chunks::WmoGroupBvh {
        crate::chunks::WmoGroupBvh {
            magic: 0x3148_4243,
            version: 4,
            count: nodes.len() as u32,
            reserved: 0,
            bounds_min,
            bounds_extent,
            nodes,
        }
    }

    #[test]
    fn decodes_mbvh_wide_and_leaf_nodes_and_raycasts_nearest_triangle() {
        let bounds_min = [0.0, 0.0, 0.0];
        let bounds_extent = [10.0, 10.0, 10.0];
        let leaf0 = bvh_test_leaf([[2048, 2048, 2048], [2048, 4096, 2048], [2048, 2048, 4096]]);
        let leaf1 = bvh_test_leaf([[6144, 2048, 2048], [6144, 4096, 2048], [6144, 2048, 4096]]);
        let leaf0_bounds = ([2.499, 2.499, 2.499], [2.501, 5.001, 5.001]);
        let leaf1_bounds = ([7.499, 2.499, 2.499], [7.501, 5.001, 5.001]);
        let mut children = [None; 8];
        children[0] = Some(leaf0_bounds);
        children[1] = Some(leaf1_bounds);
        let (first, second) = bvh_test_wide(bounds_min, bounds_extent, 2, children, 0);
        let bvh = bvh_test_group(bounds_min, bounds_extent, vec![first, second, leaf0, leaf1]);

        let root = bvh.decode_entry(0).expect("root wide node");
        let crate::chunks::WmoBvhNodeEntry::Wide(wide) = root else {
            panic!("expected wide node");
        };
        assert_eq!(wide.first_child, 2);
        assert_eq!(wide.present_mask, 0b11);
        assert_eq!(wide.internal_mask, 0);
        assert!(wide.has_child(0));
        assert!(!wide.has_child(2));
        assert!(!wide.is_internal_child(0));

        let leaf = bvh.decode_entry(2).expect("leaf");
        let crate::chunks::WmoBvhNodeEntry::Leaf(leaf) = leaf else {
            panic!("expected leaf");
        };
        assert_eq!(leaf.entry_index, 2);
        assert_eq!(leaf.packed_vertices[0], [2048, 2048, 2048]);
        assert_eq!(
            leaf.vertex_normalized(0),
            Some([2048.0 / 8191.0, 2048.0 / 8191.0, 2048.0 / 8191.0])
        );

        assert_eq!(
            bvh.tree_stats(),
            Some(crate::chunks::WmoBvhTreeStats {
                wide_nodes: 1,
                leaf_nodes: 2,
                max_depth: 1
            })
        );
        let hit = bvh
            .raycast([-1.0, 2.6, 2.6], [1.0, 0.0, 0.0])
            .expect("nearest leaf hit");
        assert_eq!(hit.entry_index, 2);
        assert!((hit.t - 3.5).abs() < 0.01, "t={}", hit.t);
        assert!(hit.barycentric.iter().all(|value| *value >= 0.0));
        assert!(bvh.intersects_ray([-1.0, 8.0, 8.0], [1.0, 0.0, 0.0]));
        assert!(bvh.raycast([-1.0, 8.0, 8.0], [1.0, 0.0, 0.0]).is_none());
    }

    #[test]
    fn traverses_nested_mbvh_internal_wide_children() {
        let bounds_min = [0.0, 0.0, 0.0];
        let bounds_extent = [10.0, 10.0, 10.0];
        let leaf_a = bvh_test_leaf([[2048, 2048, 2048], [2048, 4096, 2048], [2048, 2048, 4096]]);
        let leaf_b = bvh_test_leaf([[6144, 2048, 2048], [6144, 4096, 2048], [6144, 2048, 4096]]);
        let bounds_a = ([2.499, 2.499, 2.499], [2.501, 5.001, 5.001]);
        let bounds_b = ([7.499, 2.499, 2.499], [7.501, 5.001, 5.001]);
        let mut inner_children = [None; 8];
        inner_children[0] = Some(bounds_a);
        let (inner_first, inner_second) =
            bvh_test_wide(bounds_min, bounds_extent, 5, inner_children, 0);
        let mut root_children = [None; 8];
        root_children[0] = Some(bounds_a);
        root_children[1] = Some(bounds_b);
        let (root_first, root_second) =
            bvh_test_wide(bounds_min, bounds_extent, 2, root_children, 0b1);
        let bvh = bvh_test_group(
            bounds_min,
            bounds_extent,
            vec![
                root_first,
                root_second,
                inner_first,
                inner_second,
                leaf_b,
                leaf_a,
            ],
        );
        assert_eq!(
            bvh.tree_stats(),
            Some(crate::chunks::WmoBvhTreeStats {
                wide_nodes: 2,
                leaf_nodes: 2,
                max_depth: 2
            })
        );
        let hit = bvh
            .raycast([-1.0, 2.6, 2.6], [1.0, 0.0, 0.0])
            .expect("nested leaf hit");
        assert_eq!(hit.entry_index, 5);
        assert!((hit.t - 3.5).abs() < 0.01, "t={}", hit.t);
        let far = bvh
            .raycast([8.5, 2.6, 2.6], [-1.0, 0.0, 0.0])
            .expect("leaf B hit");
        assert_eq!(far.entry_index, 4);
        assert!((far.t - 1.0).abs() < 0.01, "t={}", far.t);
    }
}
