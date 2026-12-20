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
        version: AdtVersion::MoP,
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
