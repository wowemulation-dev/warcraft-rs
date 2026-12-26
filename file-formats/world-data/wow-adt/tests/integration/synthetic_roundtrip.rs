//! Synthetic round-trip tests for Cataclysm+ split ADTs and chunk bounds.

use std::io::Cursor;

use wow_adt::api::{McnkChunkObject, McnkChunkTexture, Obj0Adt, ParsedAdt, Tex0Adt, parse_adt};
use wow_adt::builder::AdtBuilder;
use wow_adt::chunks::mcnk::{McmtChunk, MclyFlags, MclyLayer};
use wow_adt::chunks::{
    DoodadPlacement, MampChunk, McalChunk, McshChunk, MtxpChunk, TextureHeightParams, WmoPlacement,
};
use wow_adt::{AdtVersion, McinChunk, MfboChunk, RootAdt};

fn debug_eq<T: std::fmt::Debug>(label: &str, a: &T, b: &T) {
    assert_eq!(format!("{a:?}"), format!("{b:?}"), "mismatch in {label}");
}

#[test]
fn test_mtxf_chunk_parse_is_bounded() {
    let built = AdtBuilder::new()
        .with_version(AdtVersion::WotLK)
        .add_texture("terrain/grass.blp")
        .add_texture("terrain/dirt.blp")
        .build()
        .unwrap();
    let bytes = built.to_bytes().unwrap();
    let ParsedAdt::Root(root) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root ADT");
    };
    let flags = root.texture_flags.expect("WotLK writer emits MTXF");
    assert_eq!(
        flags.flags.len(),
        root.textures.len(),
        "MTXF parser must stop at the chunk boundary"
    );
}

#[test]
fn test_split_root_serialization_roundtrip() {
    // Use Debug comparison because MfboChunk does not implement PartialEq.
    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![],
        flight_bounds: Some(MfboChunk {
            max_plane: [10; 9],
            min_plane: [-10; 9],
        }),
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = AdtBuilder::from_parsed(root)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    let ParsedAdt::Root(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected split root");
    };
    assert!(reparsed.flight_bounds.is_some());
    debug_eq(
        "flight_bounds",
        &reparsed.flight_bounds.unwrap(),
        &MfboChunk {
            max_plane: [10; 9],
            min_plane: [-10; 9],
        },
    );
}

#[test]
fn test_tex0_serialization_roundtrip() {
    let tex = Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::MoP,
        texture_flags: None,
        textures: vec![
            "terrain/grass.blp".to_string(),
            "terrain/dirt.blp".to_string(),
        ],
        texture_amplifier: Some(MampChunk { amplifier: 4 }),
        texture_params: Some(MtxpChunk {
            entries: vec![TextureHeightParams {
                flags: 1,
                height_scale: 2.0,
                height_offset: 1.0,
                padding: 0,
            }],
        }),
        mcnk_textures: vec![
            McnkChunkTexture {
                index: 0,
                layers: Some(wow_adt::chunks::MclyChunk {
                    layers: vec![MclyLayer {
                        texture_id: 0,
                        flags: MclyFlags { value: 0x100 },
                        offset_in_mcal: 0,
                        effect_id: 3,
                    }],
                }),
                alpha_maps: Some(McalChunk::new(vec![1, 2, 3, 4])),
                materials: Some(McmtChunk {
                    material_ids: [1, 2, 3, 4],
                }),
                shadow: Some(McshChunk {
                    shadow_map: vec![0xAA; 512],
                }),
            },
            McnkChunkTexture {
                index: 1,
                layers: None,
                alpha_maps: None,
                materials: None,
                shadow: None,
            },
        ],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = tex.to_bytes().unwrap();
    let ParsedAdt::Tex0(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected tex0 ADT");
    };
    assert_eq!(tex.version, reparsed.version);
    assert_eq!(tex.textures, reparsed.textures);
    debug_eq(
        "texture_amplifier",
        &tex.texture_amplifier,
        &reparsed.texture_amplifier,
    );
    debug_eq(
        "texture_params",
        &tex.texture_params,
        &reparsed.texture_params,
    );
    assert_eq!(tex.mcnk_textures.len(), reparsed.mcnk_textures.len());
    for (a, b) in tex.mcnk_textures.iter().zip(&reparsed.mcnk_textures) {
        assert_eq!(a.index, b.index);
        debug_eq("layers", &a.layers, &b.layers);
        debug_eq("alpha_maps", &a.alpha_maps, &b.alpha_maps);
        debug_eq("materials", &a.materials, &b.materials);
        debug_eq("shadow", &a.shadow, &b.shadow);
    }
}

#[test]
fn test_obj0_serialization_roundtrip() {
    let obj = Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec!["doodad/tree.m2".to_string(), "doodad/rock.m2".to_string()],
        model_indices: vec![0, 15],
        wmos: vec!["wmo/house.wmo".to_string()],
        wmo_indices: vec![0],
        doodad_placements: vec![DoodadPlacement {
            name_id: 1,
            unique_id: 42,
            position: [1.0, 2.0, 3.0],
            rotation: [4.0, 5.0, 6.0],
            scale: 1024,
            flags: 0,
        }],
        wmo_placements: vec![WmoPlacement {
            name_id: 0,
            unique_id: 99,
            position: [7.0, 8.0, 9.0],
            rotation: [10.0, 11.0, 12.0],
            extents_min: [-1.0, -2.0, -3.0],
            extents_max: [4.0, 5.0, 6.0],
            flags: 1,
            doodad_set: 2,
            name_set: 3,
            scale: 1024,
        }],
        mcnk_objects: vec![
            McnkChunkObject {
                index: 0,
                doodad_refs: vec![0, 1],
                wmo_refs: vec![0],
            },
            McnkChunkObject {
                index: 1,
                doodad_refs: vec![],
                wmo_refs: vec![],
            },
        ],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = obj.to_bytes().unwrap();
    let ParsedAdt::Obj0(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected obj0 ADT");
    };
    assert_eq!(obj.version, reparsed.version);
    assert_eq!(obj.models, reparsed.models);
    assert_eq!(obj.model_indices, reparsed.model_indices);
    assert_eq!(obj.wmos, reparsed.wmos);
    assert_eq!(obj.wmo_indices, reparsed.wmo_indices);
    debug_eq(
        "doodad_placements",
        &obj.doodad_placements,
        &reparsed.doodad_placements,
    );
    debug_eq(
        "wmo_placements",
        &obj.wmo_placements,
        &reparsed.wmo_placements,
    );
    assert_eq!(obj.mcnk_objects.len(), reparsed.mcnk_objects.len());
    for (a, b) in obj.mcnk_objects.iter().zip(&reparsed.mcnk_objects) {
        assert_eq!(a.index, b.index);
        assert_eq!(a.doodad_refs, b.doodad_refs);
        assert_eq!(a.wmo_refs, b.wmo_refs);
    }
}

#[test]
fn test_lod_adt_chunk_roundtrip() {
    use wow_adt::api::LodChunk;
    use wow_adt::ChunkId;

    let chunks = vec![
        LodChunk {
            id: ChunkId::MVER,
            data: 18u32.to_le_bytes().to_vec(),
        },
        LodChunk {
            id: ChunkId::from_str("MLHD").unwrap(),
            data: vec![1, 2, 3, 4],
        },
        LodChunk {
            id: ChunkId::from_str("MLLL").unwrap(),
            data: vec![5; 20],
        },
    ];
    let lod = wow_adt::LodAdt {
        version: AdtVersion::VanillaEarly,
        header: None,
        heights: None,
        indices: None,
        lod_levels: None,
        quad_tree: None,
        skirt_indices: None,
        liquid_headers: Vec::new(),
        liquid_indices: Vec::new(),
        liquid_vertices: Vec::new(),
        liquid_patches: None,
        shore_distance: None,
        object_lod_levels: None,
        m2_liquid_heights: None,
        m2_placements: Vec::new(),
        m2_visibility: Vec::new(),
        wmo_placements: Vec::new(),
        wmo_visibility: Vec::new(),
        chunks: chunks.clone(),
    };
    let bytes = lod.to_bytes().unwrap();
    let ParsedAdt::Lod(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected LOD ADT");
    };
    assert_eq!(reparsed.version, AdtVersion::VanillaEarly);
    assert_eq!(reparsed.chunks.len(), chunks.len());
    for (a, b) in reparsed.chunks.iter().zip(&chunks) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.data, b.data);
    }
    assert_eq!(reparsed.to_bytes().unwrap(), bytes);
}

#[test]
fn test_mcnk_edge_subchunks_and_unknown_preservation() {
    use wow_adt::BuiltAdt;
    use wow_adt::ChunkId;
    use wow_adt::chunks::mcnk::{
        LiquidType, LiquidVertex, MclyChunk, McnrChunk, McrfChunk, MclqChunk, McvtChunk,
        VertexNormal,
    };

    let mut empty_chunk = wow_adt::chunks::mcnk::McnkChunk::default();
    empty_chunk.header.index_x = 0;
    empty_chunk.header.index_y = 0;
    empty_chunk.header.n_layers = 0;
    empty_chunk.heights = Some(McvtChunk {
        heights: vec![1.0; 145],
    });
    empty_chunk.normals = Some(McnrChunk {
        normals: vec![VertexNormal { x: 0, y: 127, z: 0 }; 145],
        padding: vec![0xAB; 13],
    });
    empty_chunk.layers = Some(MclyChunk { layers: vec![] });
    empty_chunk.refs = Some(McrfChunk { references: vec![] });
    empty_chunk.alpha = Some(McalChunk::new(vec![]));

    let mut detailed_chunk = wow_adt::chunks::mcnk::McnkChunk::default();
    detailed_chunk.header.index_x = 1;
    detailed_chunk.header.index_y = 0;
    detailed_chunk.header.n_layers = 2;
    detailed_chunk.heights = Some(McvtChunk {
        heights: vec![2.0; 145],
    });
    detailed_chunk.normals = Some(McnrChunk {
        normals: vec![VertexNormal { x: 0, y: 127, z: 0 }; 145],
        padding: vec![0xCD; 13],
    });
    detailed_chunk.layers = Some(MclyChunk {
        layers: vec![
            MclyLayer {
                texture_id: 0,
                flags: MclyFlags { value: 0 },
                offset_in_mcal: 0,
                effect_id: 0,
            },
            MclyLayer {
                texture_id: 0,
                flags: MclyFlags { value: 0x100 },
                offset_in_mcal: 0,
                effect_id: 1,
            },
        ],
    });
    detailed_chunk.alpha = Some(McalChunk::new(vec![0x3C; 64]));
    detailed_chunk.shadow = Some(McshChunk {
        shadow_map: vec![0x5A; 512],
    });
    let mut liquid = MclqChunk {
        min_height: 0.0,
        max_height: 10.0,
        vertices: vec![
            LiquidVertex {
                union_data: [1, 2, 3, 4],
                height: 1.0,
            };
            81
        ],
        tile_flags: [1; 64],
        liquid_type: LiquidType::Water,
        extra: vec![0xEE; 84],
        declared_size: None,
        source_payload_len: None,
    };
    liquid.extra.extend_from_slice(&[0x11, 0x22]);
    detailed_chunk.liquid = Some(liquid);
    detailed_chunk.extra_subchunks = vec![
        (ChunkId::from_str("MCBI").unwrap(), vec![9, 8, 7, 6]),
        (ChunkId::from_str("MCBV").unwrap(), vec![1, 2, 3]),
    ];

    let root = RootAdt {
        version: AdtVersion::TBC,
        mhdr: Default::default(),
        mcin: McinChunk::default(),
        textures: vec!["terrain/grass.blp".to_string()],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![empty_chunk, detailed_chunk],
        flight_bounds: Some(MfboChunk {
            max_plane: [0; 9],
            min_plane: [0; 9],
        }),
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };

    let bytes = BuiltAdt::from_root_adt(root, Some(AdtVersion::TBC))
        .to_bytes()
        .unwrap();
    let ParsedAdt::Root(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root ADT");
    };
    assert_eq!(reparsed.version, AdtVersion::TBC);
    assert_eq!(reparsed.mcnk_chunks.len(), 2);

    let c0 = &reparsed.mcnk_chunks[0];
    assert_eq!(c0.layers.as_ref().unwrap().layers.len(), 0);
    assert!(c0.refs.is_some());
    assert!(c0.refs.as_ref().unwrap().references.is_empty());
    assert!(c0.alpha.is_some());
    assert!(c0.alpha.as_ref().unwrap().data.is_empty());
    assert_eq!(c0.normals.as_ref().unwrap().padding, vec![0xAB; 13]);

    let c1 = &reparsed.mcnk_chunks[1];
    assert_eq!(c1.normals.as_ref().unwrap().padding, vec![0xCD; 13]);
    assert_eq!(c1.alpha.as_ref().unwrap().data, vec![0x3C; 64]);
    assert_eq!(c1.shadow.as_ref().unwrap().shadow_map, vec![0x5A; 512]);
    let liquid = c1.liquid.as_ref().unwrap();
    assert_eq!(liquid.vertices.len(), 81);
    assert_eq!(liquid.extra[..84], [0xEE; 84]);
    assert_eq!(&liquid.extra[84..], &[0x11, 0x22]);
    assert_eq!(
        c1.extra_subchunks,
        vec![
            (ChunkId::from_str("MCBI").unwrap(), vec![9, 8, 7, 6]),
            (ChunkId::from_str("MCBV").unwrap(), vec![1, 2, 3]),
        ]
    );
}

#[test]
fn test_tex1_short_mcsh_roundtrip() {
    let tex = Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::MoP,
        texture_flags: None,
        textures: vec!["terrain/lod.blp".to_string()],
        texture_amplifier: None,
        texture_params: Some(MtxpChunk {
            entries: vec![TextureHeightParams {
                flags: 0,
                height_scale: 1.0,
                height_offset: 0.0,
                padding: 0,
            }],
        }),
        mcnk_textures: vec![McnkChunkTexture {
            index: 0,
            layers: None,
            alpha_maps: None,
            materials: None,
            shadow: Some(McshChunk {
                shadow_map: vec![0x7F; 128],
            }),
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = tex.to_bytes().unwrap();
    let ParsedAdt::Tex0(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected texture ADT");
    };
    assert_eq!(
        reparsed.mcnk_textures[0]
            .shadow
            .as_ref()
            .unwrap()
            .shadow_map,
        vec![0x7F; 128]
    );
}

#[test]
fn test_mh2o_partial_exists_bitmap_roundtrip() {
    use wow_adt::BuiltAdt;
    use wow_adt::chunks::McnkChunk;
    use wow_adt::chunks::mh2o::{Mh2oChunk, Mh2oEntry, Mh2oInstance};

    let mut entries = vec![Mh2oEntry::default(); 256];
    entries[0].instances.push(Mh2oInstance {
        liquid_type: 2,
        liquid_object_or_lvf: 2,
        x_offset: 1,
        y_offset: 5,
        width: 7,
        height: 3,
        ..Default::default()
    });
    entries[0].exists_bitmaps.push(Some(0x15));
    entries[0].vertex_data.push(None);

    let root = RootAdt {
        version: AdtVersion::WotLK,
        mhdr: Default::default(),
        mcin: McinChunk::default(),
        textures: vec!["terrain/grass.blp".to_string()],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![McnkChunk::default()],
        flight_bounds: Some(MfboChunk {
            max_plane: [0; 9],
            min_plane: [0; 9],
        }),
        water_data: Some(Mh2oChunk { entries }),
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = BuiltAdt::from_root_adt(root, Some(AdtVersion::WotLK))
        .to_bytes()
        .unwrap();
    let ParsedAdt::Root(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root ADT");
    };
    let water = reparsed.water_data.unwrap();
    assert_eq!(water.entries.len(), 256);
    let entry = &water.entries[0];
    assert_eq!(entry.exists_bitmaps, vec![Some(0x15)]);
    assert_eq!(entry.instances[0].width, 7);
    assert_eq!(entry.instances[0].height, 3);
    assert!(entry.header.offset_instances != 0);
    assert!(entry.instances[0].offset_exists_bitmap != 0);
    assert_eq!(entry.instances[0].offset_vertex_data, 0);
}

#[test]
fn test_adt_set_to_files_preserves_secondary_split_files() {
    use std::fs;
    use wow_adt::adt_set::AdtSet;
    use wow_adt::chunks::mcnk::{MclyChunk, MclyFlags, MclyLayer};
    use wow_adt::chunks::mcnk::McshChunk;

    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let root_bytes = wow_adt::BuiltAdt::from_root_adt(root, Some(AdtVersion::Cataclysm))
        .to_bytes()
        .unwrap();

    let make_tex = |name: &str, shadow: u8, params: bool| Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::MoP,
        texture_flags: None,
        textures: vec![name.to_string()],
        texture_amplifier: None,
        texture_params: if params {
            Some(MtxpChunk {
                entries: vec![TextureHeightParams {
                    flags: 0,
                    height_scale: 1.0,
                    height_offset: 0.0,
                    padding: 0,
                }],
            })
        } else {
            None
        },
        mcnk_textures: vec![McnkChunkTexture {
            index: 0,
            layers: Some(MclyChunk {
                layers: vec![MclyLayer {
                    texture_id: 0,
                    flags: MclyFlags { value: 0 },
                    offset_in_mcal: 0,
                    effect_id: 0,
                }],
            }),
            alpha_maps: Some(McalChunk::new(vec![shadow; 16])),
            materials: None,
            shadow: Some(McshChunk {
                shadow_map: vec![shadow; 128],
            }),
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let tex0 = make_tex("primary.blp", 0x11, true);
    let tex1 = make_tex("secondary.blp", 0x22, true);

    let make_obj = |model: &str, refs: Vec<u32>| Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec![model.to_string()],
        model_indices: vec![0],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![DoodadPlacement {
            name_id: 0,
            unique_id: 1,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1024,
            flags: 0,
        }],
        wmo_placements: vec![],
        mcnk_objects: vec![McnkChunkObject {
            index: 0,
            doodad_refs: refs,
            wmo_refs: vec![],
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let obj0 = make_obj("primary.m2", vec![0]);
    let obj1 = make_obj("secondary.m2", vec![0]);

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Azeroth_30_30.adt"), &root_bytes).unwrap();
    fs::write(
        dir.path().join("Azeroth_30_30_tex0.adt"),
        tex0.to_bytes().unwrap(),
    )
    .unwrap();
    fs::write(
        dir.path().join("Azeroth_30_30_tex1.adt"),
        tex1.to_bytes().unwrap(),
    )
    .unwrap();
    fs::write(
        dir.path().join("Azeroth_30_30_obj0.adt"),
        obj0.to_bytes().unwrap(),
    )
    .unwrap();
    fs::write(
        dir.path().join("Azeroth_30_30_obj1.adt"),
        obj1.to_bytes().unwrap(),
    )
    .unwrap();

    let set = AdtSet::load_from_path(dir.path().join("Azeroth_30_30.adt")).unwrap();
    assert!(set.texture.is_some());
    assert!(set.texture_lod1.is_some());
    assert!(set.object.is_some());
    assert!(set.object_lod1.is_some());
    assert_eq!(set.version(), AdtVersion::MoP);

    let files = set.to_files().unwrap();
    assert!(files.texture.is_some());
    assert!(files.texture_lod1.is_some());
    assert!(files.object.is_some());
    assert!(files.object_lod1.is_some());

    let ParsedAdt::Tex0(parsed_tex0) = parse_adt(&mut Cursor::new(files.texture.unwrap())).unwrap()
    else {
        panic!("expected tex0");
    };
    let ParsedAdt::Tex0(parsed_tex1) =
        parse_adt(&mut Cursor::new(files.texture_lod1.unwrap())).unwrap()
    else {
        panic!("expected tex1");
    };
    assert_eq!(parsed_tex0.textures, vec!["primary.blp".to_string()]);
    assert_eq!(parsed_tex1.textures, vec!["secondary.blp".to_string()]);
    assert_eq!(
        parsed_tex1.mcnk_textures[0]
            .shadow
            .as_ref()
            .unwrap()
            .shadow_map,
        vec![0x22; 128]
    );

    let ParsedAdt::Obj0(parsed_obj0) = parse_adt(&mut Cursor::new(files.object.unwrap())).unwrap()
    else {
        panic!("expected obj0");
    };
    let ParsedAdt::Obj0(parsed_obj1) =
        parse_adt(&mut Cursor::new(files.object_lod1.unwrap())).unwrap()
    else {
        panic!("expected obj1");
    };
    assert_eq!(parsed_obj0.models, vec!["primary.m2".to_string()]);
    assert_eq!(parsed_obj1.models, vec!["secondary.m2".to_string()]);

    assert!(
        set.clone().merge().is_err(),
        "merge() must refuse to discard secondary split companions"
    );
    let merged = set.merge_primary().unwrap();
    assert_eq!(merged.version, AdtVersion::MoP);
    assert_eq!(merged.textures, vec!["primary.blp".to_string()]);
}

#[test]
fn test_adt_set_mutation_preserves_secondary_and_validates() {
    use std::fs;
    use std::io::Cursor;
    use wow_adt::adt_set::AdtSet;
    use wow_adt::api::{McnkChunkObject, McnkChunkTexture, Obj0Adt, Tex0Adt};
    use wow_adt::chunks::mcnk::{MclyChunk, MclyFlags, MclyLayer};
    use wow_adt::chunks::{DoodadPlacement, McalChunk, McshChunk, McvtChunk};

    let make_tex = |texture_name: &str| Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::MoP,
        texture_flags: None,
        textures: vec![texture_name.to_string()],
        texture_amplifier: None,
        texture_params: None,
        mcnk_textures: vec![McnkChunkTexture {
            index: 0,
            layers: Some(MclyChunk {
                layers: vec![MclyLayer {
                    texture_id: 0,
                    flags: MclyFlags { value: 0 },
                    offset_in_mcal: 0,
                    effect_id: 0,
                }],
            }),
            alpha_maps: Some(McalChunk::new(vec![0x40; 16])),
            materials: None,
            shadow: Some(McshChunk {
                shadow_map: vec![0x55; 128],
            }),
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let make_obj = |model: &str, placement_z: f32| Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec![model.to_string()],
        model_indices: vec![0],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![DoodadPlacement {
            name_id: 0,
            unique_id: 7,
            position: [1.0, 2.0, placement_z],
            rotation: [0.0, 0.0, 0.0],
            scale: 1024,
            flags: 0,
        }],
        wmo_placements: vec![],
        mcnk_objects: vec![McnkChunkObject {
            index: 0,
            doodad_refs: vec![0],
            wmo_refs: vec![],
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };

    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![wow_adt::chunks::McnkChunk {
            heights: Some(McvtChunk {
                heights: vec![100.0; 145],
            }),
            ..Default::default()
        }],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let mut set = AdtSet {
        root,
        texture: Some(make_tex("base.blp")),
        texture_lod1: Some(make_tex("secondary.blp")),
        object: Some(make_obj("tree.m2", 10.0)),
        object_lod1: Some(make_obj("rock.m2", 20.0)),
        object_lod: None,
        lod: None,
    };
    assert!(set.validate().is_empty(), "{:?}", set.validate());

    let original_secondary_tex = set.texture_lod1.as_ref().unwrap().to_bytes().unwrap();
    let original_secondary_obj = set.object_lod1.as_ref().unwrap().to_bytes().unwrap();

    // Mutate primary components only.
    set.root.mcnk_chunks[0].heights.as_mut().unwrap().heights[0] = 125.0;
    set.texture.as_mut().unwrap().textures[0] = "edited.blp".to_string();
    set.object.as_mut().unwrap().doodad_placements[0].position[2] = 99.0;

    let files = set.to_files_checked().unwrap();
    assert_eq!(
        files.texture_lod1.as_ref().unwrap(),
        &original_secondary_tex,
        "secondary _tex1 bytes changed during primary edit"
    );
    assert_eq!(
        files.object_lod1.as_ref().unwrap(),
        &original_secondary_obj,
        "secondary _obj1 bytes changed during primary edit"
    );

    let ParsedAdt::Root(reparsed_root) = parse_adt(&mut Cursor::new(&files.root)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(
        reparsed_root.mcnk_chunks[0]
            .heights
            .as_ref()
            .unwrap()
            .heights[0],
        125.0
    );
    let ParsedAdt::Tex0(reparsed_tex) =
        parse_adt(&mut Cursor::new(files.texture.as_ref().unwrap())).unwrap()
    else {
        panic!("expected tex0");
    };
    assert_eq!(reparsed_tex.textures, vec!["edited.blp".to_string()]);
    let ParsedAdt::Obj0(reparsed_obj) =
        parse_adt(&mut Cursor::new(files.object.as_ref().unwrap())).unwrap()
    else {
        panic!("expected obj0");
    };
    assert_eq!(reparsed_obj.doodad_placements[0].position[2], 99.0);

    // Invalid mutations must be refused before serialization/writing.
    set.texture.as_mut().unwrap().mcnk_textures[0]
        .layers
        .as_mut()
        .unwrap()
        .layers[0]
        .texture_id = 99;
    assert!(!set.validate().is_empty());
    assert!(set.to_files_checked().is_err());
    let dir = tempfile::tempdir().unwrap();
    let out_root = dir.path().join("Test_0_0.adt");
    assert!(set.write_to_dir(&out_root).is_err());
    assert!(!out_root.exists());
    assert!(!dir.path().join("Test_0_0_tex1.adt").exists());

    // Restore validity and verify write_to_dir writes the complete set.
    set.texture.as_mut().unwrap().mcnk_textures[0]
        .layers
        .as_mut()
        .unwrap()
        .layers[0]
        .texture_id = 0;
    set.write_to_dir(&out_root).unwrap();
    for name in [
        "Test_0_0.adt",
        "Test_0_0_tex0.adt",
        "Test_0_0_tex1.adt",
        "Test_0_0_obj0.adt",
        "Test_0_0_obj1.adt",
    ] {
        assert!(dir.path().join(name).exists(), "missing {name}");
    }
    let reloaded = AdtSet::load_from_path(&out_root).unwrap();
    assert!(reloaded.validate().is_empty(), "{:?}", reloaded.validate());
    assert_eq!(
        reloaded.texture_lod1.unwrap().to_bytes().unwrap(),
        original_secondary_tex
    );
    assert_eq!(
        reloaded.object_lod1.unwrap().to_bytes().unwrap(),
        original_secondary_obj
    );
    assert!(fs::metadata(&out_root).unwrap().len() > 0);
}

#[test]
fn test_root_preserves_unknown_top_level_chunks_in_order() {
    use std::fs;
    use std::path::PathBuf;
    use wow_adt::ChunkId;

    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/cataclysm/Azeroth_30_30.adt");
    if !fixture.exists() {
        eprintln!("skipping missing ADT fixture: {}", fixture.display());
        return;
    }
    let mut bytes = fs::read(&fixture).unwrap();

    let mid_id = ChunkId::from_str("XYZW").unwrap();
    let mid_payload = [0xDE, 0xAD, 0xBE, 0xEF, 0x01];
    let mut mid = Vec::new();
    mid.extend_from_slice(&mid_id.0);
    mid.extend_from_slice(&(mid_payload.len() as u32).to_le_bytes());
    mid.extend_from_slice(&mid_payload);
    // After MVER: MHDR-relative offsets and lack of MCIN on split roots keep
    // the rest of the file valid without patching headers.
    bytes.splice(12..12, mid);

    let end_id = ChunkId::from_str("QRST").unwrap();
    let end_payload = [0x42, 0x43];
    bytes.extend_from_slice(&end_id.0);
    bytes.extend_from_slice(&(end_payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&end_payload);

    let ParsedAdt::Root(root) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(
        root.extra_chunks,
        vec![
            (mid_id, mid_payload.to_vec()),
            (end_id, end_payload.to_vec())
        ]
    );
    assert_eq!(root.chunk_order[1], mid_id);
    assert_eq!(*root.chunk_order.last().unwrap(), end_id);

    let out = AdtBuilder::from_parsed(*root)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    assert_eq!(
        out, bytes,
        "unknown top-level chunks were not preserved byte-identically/order"
    );
}

#[test]
fn test_monolithic_root_preserves_trailing_unknown_chunk() {
    use std::fs;
    use std::path::PathBuf;
    use wow_adt::ChunkId;

    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/vanilla/Kalimdor_19_12.adt");
    if !fixture.exists() {
        eprintln!("skipping missing ADT fixture: {}", fixture.display());
        return;
    }
    let mut bytes = fs::read(&fixture).unwrap();

    let extra_id = ChunkId::from_str("ZZZZ").unwrap();
    let extra_payload = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
    bytes.extend_from_slice(&extra_id.0);
    bytes.extend_from_slice(&(extra_payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&extra_payload);

    let ParsedAdt::Root(root) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(root.extra_chunks, vec![(extra_id, extra_payload.to_vec())]);
    assert_eq!(*root.chunk_order.last().unwrap(), extra_id);

    let out = AdtBuilder::from_parsed(*root)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    assert_eq!(
        out, bytes,
        "trailing unknown chunk was not preserved byte-identically"
    );
}

#[test]
fn test_monolithic_root_preserves_interspersed_unknown_chunk() {
    use std::fs;
    use std::path::PathBuf;
    use wow_adt::{ChunkId, discover_chunks};

    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/vanilla/Kalimdor_19_12.adt");
    if !fixture.exists() {
        eprintln!("skipping missing ADT fixture: {}", fixture.display());
        return;
    }
    let original = fs::read(&fixture).unwrap();
    let mcin_pos = discover_chunks(&mut Cursor::new(&original))
        .unwrap()
        .get_chunks(ChunkId::MCIN)
        .unwrap()[0]
        .offset as usize;

    let mid_id = ChunkId::from_str("XYZW").unwrap();
    let mid_payload = [0xDE, 0xAD, 0xBE, 0xEF, 0x01];
    let mut bytes = original.clone();
    let mut mid = Vec::new();
    mid.extend_from_slice(&mid_id.0);
    mid.extend_from_slice(&(mid_payload.len() as u32).to_le_bytes());
    mid.extend_from_slice(&mid_payload);
    bytes.splice(12..12, mid.iter().copied());
    let shift = mid.len() as u32;

    // MCIN entries are absolute MCNK offsets; shift them with the inserted chunk.
    let mcin_data = mcin_pos + mid.len() + 8;
    for entry in 0..256 {
        let at = mcin_data + entry * 16;
        let value = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        if value != 0 {
            bytes[at..at + 4].copy_from_slice(&(value + shift).to_le_bytes());
        }
    }

    let ParsedAdt::Root(root) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(root.extra_chunks, vec![(mid_id, mid_payload.to_vec())]);
    assert_eq!(root.chunk_order[1], mid_id);

    let out = AdtBuilder::from_parsed(*root)
        .build()
        .unwrap()
        .to_bytes()
        .unwrap();
    assert_eq!(
        out, bytes,
        "interspersed unknown monolithic chunk was not preserved byte-identically"
    );
}

#[test]
fn test_adt_validation_rejects_invalid_references() {
    use wow_adt::chunks::mcnk::{MclyChunk, MclyFlags, MclyLayer};
    use wow_adt::chunks::{McnkChunk, MtxfChunk};

    let mut root = RootAdt {
        version: AdtVersion::WotLK,
        mhdr: Default::default(),
        mcin: McinChunk::default(),
        textures: vec!["terrain/grass.blp".to_string()],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![McnkChunk::default()],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    assert!(root.validate().is_empty(), "{:?}", root.validate());

    root.mcnk_chunks[0].header.index_x = 16;
    root.mcnk_chunks[0].header.n_layers = 1;
    root.mcnk_chunks[0].layers = Some(MclyChunk {
        layers: vec![MclyLayer {
            texture_id: 5,
            flags: MclyFlags { value: 0 },
            offset_in_mcal: 0,
            effect_id: 0,
        }],
    });
    root.doodad_placements.push(DoodadPlacement {
        name_id: 0,
        unique_id: 1,
        position: [0.0; 3],
        rotation: [0.0; 3],
        scale: 1024,
        flags: 0,
    });
    root.water_data = Some(wow_adt::chunks::Mh2oChunk { entries: vec![] });
    root.texture_flags = Some(MtxfChunk { flags: vec![0, 1] });

    let errors = root.validate();
    for needle in [
        "out-of-range indices",
        "invalid texture ID",
        "invalid model index",
        "Invalid MH2O entry count",
        "MTXF flag count",
    ] {
        assert!(
            errors.iter().any(|e| e.contains(needle)),
            "missing error containing {needle:?}: {errors:?}"
        );
    }

    let tex = Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::MoP,
        texture_flags: None,
        textures: vec!["terrain/grass.blp".to_string()],
        texture_amplifier: None,
        texture_params: None,
        mcnk_textures: vec![McnkChunkTexture {
            index: 0,
            layers: Some(wow_adt::chunks::MclyChunk {
                layers: vec![MclyLayer {
                    texture_id: 9,
                    flags: MclyFlags { value: 0 },
                    offset_in_mcal: 0,
                    effect_id: 0,
                }],
            }),
            alpha_maps: None,
            materials: None,
            shadow: None,
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    assert!(
        tex.validate()
            .iter()
            .any(|e| e.contains("invalid texture ID"))
    );

    let obj = Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![DoodadPlacement {
            name_id: 0,
            unique_id: 1,
            position: [0.0; 3],
            rotation: [0.0; 3],
            scale: 1024,
            flags: 0,
        }],
        wmo_placements: vec![],
        mcnk_objects: vec![McnkChunkObject {
            index: 0,
            doodad_refs: vec![5],
            wmo_refs: vec![],
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let errors = obj.validate();
    assert!(
        errors.iter().any(|e| e.contains("invalid model index")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("invalid MDDF index")),
        "{errors:?}"
    );
}

#[test]
fn test_adt_set_write_removes_stale_companions_and_preserves_target_on_error() {
    use std::fs;
    use std::io::Cursor;
    use wow_adt::adt_set::AdtSet;
    use wow_adt::api::{McnkChunkObject, McnkChunkTexture, Obj0Adt, Tex0Adt};
    use wow_adt::chunks::mcnk::MclyChunk;
    use wow_adt::chunks::McnkChunk;

    let make_tex = || Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::Cataclysm,
        texture_flags: None,
        textures: vec!["base.blp".to_string()],
        texture_amplifier: None,
        texture_params: None,
        mcnk_textures: vec![McnkChunkTexture {
            index: 0,
            layers: Some(MclyChunk { layers: vec![] }),
            alpha_maps: None,
            materials: None,
            shadow: None,
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let make_obj = || Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec!["tree.m2".to_string()],
        model_indices: vec![0],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_objects: vec![McnkChunkObject {
            index: 0,
            doodad_refs: vec![],
            wmo_refs: vec![],
        }],
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };

    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![McnkChunk::default()],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let mut set = AdtSet {
        root,
        texture: Some(make_tex()),
        texture_lod1: Some(make_tex()),
        object: Some(make_obj()),
        object_lod1: Some(make_obj()),
        object_lod: None,
        lod: None,
    };
    assert!(set.validate().is_empty(), "{:?}", set.validate());

    let dir = tempfile::tempdir().unwrap();
    let out_root = dir.path().join("Trial_0_0.adt");
    set.write_to_dir(&out_root).unwrap();

    // Dropping secondary companions removes their old files transactionally.
    set.texture_lod1 = None;
    set.object_lod1 = None;
    set.write_to_dir(&out_root).unwrap();
    assert!(!dir.path().join("Trial_0_0_tex1.adt").exists());
    assert!(!dir.path().join("Trial_0_0_obj1.adt").exists());
    let reloaded = AdtSet::load_from_path(&out_root).unwrap();
    assert!(reloaded.texture_lod1.is_none());
    assert!(reloaded.object_lod1.is_none());

    // A destination conflict fails before any existing set file is replaced.
    let root_before = fs::read(&out_root).unwrap();
    let obj_before = fs::read(dir.path().join("Trial_0_0_obj0.adt")).unwrap();
    fs::remove_file(dir.path().join("Trial_0_0_tex0.adt")).unwrap();
    fs::create_dir(dir.path().join("Trial_0_0_tex0.adt")).unwrap();
    set.root.mcnk_chunks[0].heights = Some(wow_adt::chunks::McvtChunk {
        heights: vec![42.0; 145],
    });
    assert!(set.write_to_dir(&out_root).is_err());
    assert_eq!(fs::read(&out_root).unwrap(), root_before);
    assert_eq!(
        fs::read(dir.path().join("Trial_0_0_obj0.adt")).unwrap(),
        obj_before
    );
    let _ = fs::remove_dir(dir.path().join("Trial_0_0_tex0.adt"));

    // The tested output also round-trips through the normal parser.
    let ParsedAdt::Root(parsed) =
        parse_adt(&mut Cursor::new(&fs::read(&out_root).unwrap())).unwrap()
    else {
        panic!("expected root");
    };
    assert_eq!(parsed.mcnk_chunks.len(), 1);
}

#[test]
fn test_adt_set_mcnk_count_mutation_requires_matching_companions() {
    use std::io::Cursor;
    use wow_adt::adt_set::AdtSet;
    use wow_adt::api::{McnkChunkObject, McnkChunkTexture, Obj0Adt, Tex0Adt};
    use wow_adt::chunks::McnkChunk;

    let make_tex = |count: usize| Tex0Adt {
        texture_file_data_ids: Vec::new(),
        height_file_data_ids: Vec::new(),
        version: AdtVersion::Cataclysm,
        texture_flags: None,
        textures: vec!["base.blp".to_string()],
        texture_amplifier: None,
        texture_params: None,
        mcnk_textures: (0..count)
            .map(|index| McnkChunkTexture {
                index,
                layers: None,
                alpha_maps: None,
                materials: None,
                shadow: None,
            })
            .collect(),
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let make_obj = |count: usize| Obj0Adt {
        version: AdtVersion::Cataclysm,
        models: vec!["tree.m2".to_string()],
        model_indices: vec![0],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_objects: (0..count)
            .map(|index| McnkChunkObject {
                index,
                doodad_refs: vec![],
                wmo_refs: vec![],
            })
            .collect(),
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let make_chunk = |x: u32| {
        let mut chunk = McnkChunk::default();
        chunk.header.index_x = x;
        chunk
    };

    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![make_chunk(0)],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let mut set = AdtSet {
        root,
        texture: Some(make_tex(1)),
        texture_lod1: None,
        object: Some(make_obj(1)),
        object_lod1: None,
        object_lod: None,
        lod: None,
    };

    // Adding a root chunk without matching companion entries must be rejected.
    set.root.mcnk_chunks.push(make_chunk(1));
    assert!(!set.validate().is_empty());
    assert!(set.to_files_checked().is_err());

    // Matching companion entries make the count-changing edit serializable.
    set.texture = Some(make_tex(2));
    set.object = Some(make_obj(2));
    assert!(set.validate().is_empty(), "{:?}", set.validate());
    let files = set.to_files_checked().unwrap();
    let ParsedAdt::Root(root) = parse_adt(&mut Cursor::new(&files.root)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(root.mcnk_chunks.len(), 2);
    let ParsedAdt::Tex0(tex) =
        parse_adt(&mut Cursor::new(files.texture.as_ref().unwrap())).unwrap()
    else {
        panic!("expected tex0");
    };
    assert_eq!(tex.mcnk_textures.len(), 2);
    let ParsedAdt::Obj0(obj) = parse_adt(&mut Cursor::new(files.object.as_ref().unwrap())).unwrap()
    else {
        panic!("expected obj0");
    };
    assert_eq!(obj.mcnk_objects.len(), 2);
}

#[test]
fn test_mcnk_mutation_updates_declared_sizes_and_duplicate_extras() {
    use std::io::Cursor;
    use wow_adt::ChunkId;
    use wow_adt::adt_set::AdtSet;
    use wow_adt::chunks::mcnk::{
        LiquidType, LiquidVertex, McalChunk, MclyChunk, MclyFlags, MclyLayer, MclqChunk, McnrChunk,
        McvtChunk, VertexNormal,
    };
    use wow_adt::chunks::McnkChunk;

    let mut chunk = McnkChunk::default();
    chunk.header.index_x = 0;
    chunk.header.index_y = 0;
    chunk.header.n_layers = 1;
    chunk.heights = Some(McvtChunk {
        heights: vec![1.0; 145],
    });
    chunk.normals = Some(McnrChunk {
        normals: vec![VertexNormal { x: 0, y: 127, z: 0 }; 145],
        padding: vec![0; 13],
    });
    chunk.layers = Some(MclyChunk {
        layers: vec![MclyLayer {
            texture_id: 0,
            flags: MclyFlags { value: 0 },
            offset_in_mcal: 0,
            effect_id: 0,
        }],
    });
    chunk.alpha = Some(McalChunk {
        data: vec![0xAA; 16],
        declared_size: Some(999),
        source_data_len: Some(16),
    });
    chunk.liquid = Some(MclqChunk {
        min_height: 0.0,
        max_height: 10.0,
        vertices: vec![
            LiquidVertex {
                union_data: [1, 2, 3, 4],
                height: 1.0,
            };
            81
        ],
        tile_flags: [1; 64],
        liquid_type: LiquidType::Water,
        extra: vec![0xEE; 84],
        declared_size: Some(804),
        source_payload_len: Some(804),
    });
    let duplicate_id = ChunkId::from_str("MCBI").unwrap();
    chunk.extra_subchunks = vec![(duplicate_id, vec![1, 2]), (duplicate_id, vec![3, 4])];
    // Simulate stale parse metadata with only one occurrence in the order.
    chunk.subchunk_order = vec![ChunkId::MCVT, ChunkId::MCNR, duplicate_id];

    let root = RootAdt {
        version: AdtVersion::TBC,
        mhdr: Default::default(),
        mcin: McinChunk::default(),
        textures: vec!["terrain/grass.blp".to_string()],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![chunk],
        flight_bounds: Some(MfboChunk {
            max_plane: [0; 9],
            min_plane: [0; 9],
        }),
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let mut set = AdtSet {
        root,
        texture: None,
        texture_lod1: None,
        object: None,
        object_lod1: None,
        object_lod: None,
        lod: None,
    };
    assert!(set.validate().is_empty(), "{:?}", set.validate());

    // No-edit serialization still preserves the historical declared sizes.
    let files = set.to_files_checked().unwrap();
    let ParsedAdt::Root(unchanged) = parse_adt(&mut Cursor::new(&files.root)).unwrap() else {
        panic!("expected root");
    };
    let unchanged_chunk = &unchanged.mcnk_chunks[0];
    assert_eq!(
        unchanged_chunk.alpha.as_ref().unwrap().declared_size,
        Some(999)
    );
    assert_eq!(
        unchanged_chunk.liquid.as_ref().unwrap().declared_size,
        Some(804)
    );
    assert_eq!(unchanged_chunk.extra_subchunks.len(), 2);

    // Payload-size edits recalculate stale declared sizes rather than reusing them.
    let mcnk = &mut set.root.mcnk_chunks[0];
    mcnk.alpha
        .as_mut()
        .unwrap()
        .data
        .extend_from_slice(&[0xBB; 16]);
    mcnk.liquid
        .as_mut()
        .unwrap()
        .extra
        .extend_from_slice(&[0x11, 0x22]);
    let files = set.to_files_checked().unwrap();
    let ParsedAdt::Root(edited) = parse_adt(&mut Cursor::new(&files.root)).unwrap() else {
        panic!("expected root");
    };
    let edited_chunk = &edited.mcnk_chunks[0];
    assert_eq!(edited_chunk.alpha.as_ref().unwrap().data.len(), 32);
    assert_eq!(edited_chunk.alpha.as_ref().unwrap().declared_size, Some(32));
    let liquid = edited_chunk.liquid.as_ref().unwrap();
    assert_eq!(liquid.extra.len(), 86);
    assert_eq!(liquid.declared_size, Some(806));
    assert_eq!(
        edited_chunk.extra_subchunks,
        vec![(duplicate_id, vec![1, 2]), (duplicate_id, vec![3, 4]),]
    );
}

#[test]
fn test_cataclysm_mcnk_blend_chunks_roundtrip() {
    use wow_adt::BuiltAdt;
    use wow_adt::chunks::mcnk::{
        CataclysmBlendBatch, CataclysmBlendChunk, CataclysmBlendVertex, McnkChunk, McvtChunk,
    };

    let blend = CataclysmBlendChunk {
        batch: CataclysmBlendBatch {
            map_object_id: 5_906_737,
            count: 3,
        },
        indices: vec![0, 1, 2],
        vertices: vec![
            CataclysmBlendVertex {
                position: [-67.5, 4.25, 4.75],
                normal: [-0.04, 0.99, -0.14],
                weight: 1.0,
                color: [124, 125, 125, 0],
                lighting: [0, 0, 0, 0],
            },
            CataclysmBlendVertex {
                position: [-67.4, 4.3, 4.8],
                normal: [-0.04, 0.99, -0.13],
                weight: 0.5,
                color: [7, 5, 12, 0],
                lighting: [148, 148, 148, 0],
            },
            CataclysmBlendVertex {
                position: [-67.3, 4.35, 4.85],
                normal: [-0.05, 0.99, -0.12],
                weight: 0.0,
                color: [36, 34, 40, 0],
                lighting: [2, 2, 2, 0],
            },
        ],
    };
    let root = RootAdt {
        version: AdtVersion::Cataclysm,
        mhdr: Default::default(),
        mcin: McinChunk { entries: vec![] },
        textures: vec![],
        models: vec![],
        model_indices: vec![],
        wmos: vec![],
        wmo_indices: vec![],
        doodad_placements: vec![],
        wmo_placements: vec![],
        mcnk_chunks: vec![McnkChunk {
            heights: Some(McvtChunk {
                heights: vec![0.0; 145],
            }),
            cataclysm_blend: Some(blend.clone()),
            ..Default::default()
        }],
        flight_bounds: None,
        water_data: None,
        texture_flags: None,
        texture_amplifier: None,
        texture_params: None,
        blend_mesh_headers: None,
        blend_mesh_bounds: None,
        blend_mesh_vertices: None,
        blend_mesh_indices: None,
        extra_chunks: Vec::new(),
        chunk_order: Vec::new(),
    };
    let bytes = BuiltAdt::from_root_adt(root, Some(AdtVersion::Cataclysm))
        .to_bytes()
        .unwrap();
    let ParsedAdt::Root(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected split root");
    };
    let parsed_blend = reparsed.mcnk_chunks[0]
        .cataclysm_blend
        .as_ref()
        .expect("typed Cataclysm blend chunks");
    assert_eq!(parsed_blend, &blend);
    assert!(reparsed.mcnk_chunks[0].extra_subchunks.is_empty());
    let instances = reparsed.cataclysm_blend_mesh_instances();
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].map_object_id, 5_906_737);
    assert_eq!(instances[0].triangles, vec![[0, 1, 2]]);
    assert_eq!(instances[0].vertices[0].position, [4.75, -67.5, 4.25]);
    let rewritten = BuiltAdt::from_root_adt(*reparsed, Some(AdtVersion::Cataclysm))
        .to_bytes()
        .unwrap();
    assert_eq!(rewritten, bytes);
}

#[test]
fn test_lod_adt_typed_chunks_roundtrip() {
    use wow_adt::ChunkId;
    use wow_adt::chunks::lod::{MLVH_BASE_HEIGHT_COUNT, MalpEntry, MlllEntry, MlndEntry};
    use wow_adt::parse_adt;

    let mut bytes = Vec::new();
    let mut push = |id: ChunkId, data: &[u8]| {
        bytes.extend_from_slice(&id.0);
        bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
        bytes.extend_from_slice(data);
    };
    push(ChunkId::MVER, &18u32.to_le_bytes());
    push(
        ChunkId::MLHD,
        &wow_adt::chunks::lod::MlhdChunk {
            unknown: 7,
            bounds: [1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
        }
        .to_bytes(),
    );
    let mut heights = vec![1.5_f32; MLVH_BASE_HEIGHT_COUNT];
    heights.push(-32.0);
    push(
        ChunkId::MLVH,
        &wow_adt::chunks::lod::MlvhChunk {
            heights: heights.clone(),
        }
        .to_bytes(),
    );
    push(
        ChunkId::MLVI,
        &wow_adt::chunks::lod::MlviChunk {
            indices: vec![0, 1, 2, 2, 1, 3],
        }
        .to_bytes(),
    );
    let mlll = wow_adt::chunks::lod::MlllChunk {
        entries: vec![
            MlllEntry {
                lod: 32.0,
                height_index: 0,
                height_length: 6,
                map_area_low_length: 0,
                map_area_low_index: 0,
                trailing: Vec::new(),
            },
            MlllEntry {
                lod: 2.0,
                height_index: 0,
                height_length: 6,
                map_area_low_length: 6,
                map_area_low_index: 0,
                trailing: Vec::new(),
            },
        ],
    };
    push(ChunkId::MLLL, &mlll.to_bytes());
    push(
        ChunkId::MLND,
        &wow_adt::chunks::lod::MlndChunk {
            entries: vec![MlndEntry {
                index: 0,
                length: 6,
                unknown_2: 0,
                unknown_3: 0,
                children: [1, 2, 3, 4],
            }],
        }
        .to_bytes(),
    );
    push(
        ChunkId::MLSI,
        &wow_adt::chunks::lod::MlsiChunk {
            indices: vec![0, 1, 2],
        }
        .to_bytes(),
    );
    let mlln = wow_adt::chunks::lod::MllnChunk {
        unknown_0: 0,
        num_indices: 3,
        unknown_2: 0,
        unknown_3a: 0,
        unknown_3b: 0,
        unknown_4: 0,
        unknown_5: 0,
    };
    push(ChunkId::MLLN, &mlln.to_bytes());
    push(
        ChunkId::MLLI,
        &wow_adt::chunks::lod::MlliChunk {
            indices: vec![[0, 1, 2]],
        }
        .to_bytes(),
    );
    push(
        ChunkId::MLLV,
        &wow_adt::chunks::lod::MllvChunk {
            vertices: vec![[1.0, 2.0, 3.0]],
        }
        .to_bytes(),
    );
    let malp = MalpEntry {
        x0: 0,
        y0: 0,
        x1: 1,
        y1: 1,
        liquid_type: 1,
        liquid_object: 4,
        lod: [1, 2, 3, 4, 5, 6, 7, 8],
        min_height: 1.0,
        max_height: 2.0,
        zero: [0; 8],
    };
    push(
        ChunkId::MALP,
        &wow_adt::chunks::lod::MalpChunk {
            entries: vec![malp],
        }
        .to_bytes(),
    );
    push(
        ChunkId::MASD,
        &wow_adt::chunks::lod::MasdChunk {
            samples: vec![wow_adt::MasdSample([1, 2, 3, 4])],
        }
        .to_bytes(),
    );
    // Unknown/newer chunk remains raw and ordered.
    push(ChunkId::MLLD, &[0xDE, 0xAD, 0xBE, 0xEF]);

    let ParsedAdt::Lod(lod) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected LOD ADT");
    };
    assert_eq!(lod.header.as_ref().unwrap().unknown, 7);
    assert_eq!(lod.heights.as_ref().unwrap().heights, heights);
    assert_eq!(
        lod.indices.as_ref().unwrap().indices,
        vec![0, 1, 2, 2, 1, 3]
    );
    assert_eq!(lod.lod_levels.as_ref().unwrap(), &mlll);
    assert_eq!(lod.quad_tree.as_ref().unwrap().entries.len(), 1);
    assert_eq!(lod.skirt_indices.as_ref().unwrap().indices, vec![0, 1, 2]);
    assert_eq!(lod.liquid_headers, vec![mlln]);
    assert_eq!(lod.liquid_indices.len(), 1);
    assert_eq!(lod.liquid_vertices.len(), 1);
    assert_eq!(lod.liquid_patches.as_ref().unwrap().entries[0], malp);
    assert_eq!(lod.shore_distance.as_ref().unwrap().samples.len(), 1);
    assert_eq!(
        lod.chunk_data(ChunkId::MLLD),
        Some(&[0xDE, 0xAD, 0xBE, 0xEF][..])
    );
    assert_eq!(lod.to_bytes().unwrap(), bytes);
}

#[test]
fn test_lod_adt_malformed_chunk_warns_and_preserves_raw() {
    use wow_adt::ChunkId;

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&ChunkId::MVER.0);
    bytes.extend_from_slice(&4u32.to_le_bytes());
    bytes.extend_from_slice(&18u32.to_le_bytes());
    bytes.extend_from_slice(&ChunkId::MLHD.0);
    bytes.extend_from_slice(&4u32.to_le_bytes());
    bytes.extend_from_slice(&[1, 2, 3, 4]);

    let (adt, metadata) = wow_adt::parse_adt_with_metadata(&mut Cursor::new(&bytes)).unwrap();
    let ParsedAdt::Lod(lod) = adt else {
        panic!("expected LOD ADT");
    };
    assert!(lod.header.is_none());
    assert!(metadata.warnings.iter().any(|w| w.contains("MLHD")));
    assert_eq!(lod.to_bytes().unwrap(), bytes);
}

#[test]
fn test_adt_set_from_split_root_creates_cataclysm_and_mop_companions() {
    use wow_adt::adt_set::AdtSet;
    use wow_adt::chunks::McnkChunk;

    for (version, expect_mop) in [(AdtVersion::Cataclysm, false), (AdtVersion::MoP, true)] {
        let root = RootAdt {
            version,
            mhdr: Default::default(),
            mcin: McinChunk { entries: vec![] },
            textures: vec!["terrain/grass.blp".to_string()],
            models: vec!["doodad/tree.m2".to_string()],
            model_indices: vec![0],
            wmos: vec![],
            wmo_indices: vec![],
            doodad_placements: vec![],
            wmo_placements: vec![],
            mcnk_chunks: vec![McnkChunk::default(); 256],
            flight_bounds: None,
            water_data: None,
            texture_flags: None,
            texture_amplifier: Some(MampChunk { amplifier: 0 }),
            texture_params: if expect_mop {
                Some(MtxpChunk { entries: vec![] })
            } else {
                None
            },
            blend_mesh_headers: None,
            blend_mesh_bounds: None,
            blend_mesh_vertices: None,
            blend_mesh_indices: None,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        };
        let mut set = AdtSet::from_split_root(root, version).unwrap();
        assert_eq!(set.version(), version);
        let tex0 = set.texture.as_ref().unwrap();
        assert_eq!(tex0.textures, vec!["terrain/grass.blp".to_string()]);
        assert_eq!(tex0.mcnk_textures.len(), 256);
        assert_eq!(tex0.texture_amplifier.unwrap().amplifier, 0);
        assert_eq!(tex0.texture_params.is_some(), expect_mop);
        let obj0 = set.object.as_ref().unwrap();
        assert_eq!(obj0.models, vec!["doodad/tree.m2".to_string()]);
        assert_eq!(obj0.mcnk_objects.len(), 256);

        let base_files = set.to_files_checked().unwrap();
        let base_root = base_files.root.clone();
        let base_obj = base_files.object.clone().unwrap();

        set.texture.as_mut().unwrap().textures[0] = "terrain/dirt.blp".to_string();
        set.texture.as_mut().unwrap().texture_amplifier = Some(MampChunk { amplifier: 1 });
        set.object.as_mut().unwrap().models[0] = "doodad/rock.m2".to_string();
        let files = set.to_files_checked().unwrap();
        assert_eq!(files.root, base_root, "root must stay byte-identical");
        assert_ne!(files.object.as_ref().unwrap(), &base_obj);
        assert_ne!(
            files.texture.as_ref().unwrap(),
            &base_files.texture.unwrap()
        );
        let ParsedAdt::Tex0(reparsed) =
            parse_adt(&mut Cursor::new(files.texture.unwrap())).unwrap()
        else {
            panic!("expected tex0 companion");
        };
        assert_eq!(reparsed.textures, vec!["terrain/dirt.blp".to_string()]);
        assert_eq!(reparsed.texture_amplifier.unwrap().amplifier, 1);
        let ParsedAdt::Obj0(reparsed_obj) =
            parse_adt(&mut Cursor::new(files.object.unwrap())).unwrap()
        else {
            panic!("expected obj0 companion");
        };
        assert_eq!(reparsed_obj.models, vec!["doodad/rock.m2".to_string()]);
    }
}
