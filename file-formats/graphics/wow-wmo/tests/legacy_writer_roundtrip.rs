//! Round-trip tests for the legacy high-level WmoWriter/WmoParser API.

use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_wmo::types::{BoundingBox, Color, Vec3};
use wow_wmo::wmo_group_types::{
    TexCoord, WmoBatch, WmoBspNode, WmoGroup, WmoGroupFlags, WmoGroupHeader, WmoLiquid,
    WmoLiquidVertex, WmoPlane,
};
use wow_wmo::wmo_types::{
    WmoConvexVolumePlane, WmoConvexVolumePlanes, WmoDoodadDef, WmoDoodadSet, WmoFlags, WmoFog,
    WmoGroupInfo, WmoHeader, WmoLight, WmoLightProperties, WmoLightType, WmoMaterial,
    WmoMaterialFlags, WmoPortal, WmoPortalReference, WmoRoot,
};
use wow_wmo::{ParsedWmo, WmoParser, WmoVersion, WmoWriter, parse_wmo};

fn assert_vec3(label: &str, a: &Vec3, b: &Vec3) {
    assert!((a.x - b.x).abs() < 1e-4, "{label}.x: {} != {}", a.x, b.x);
    assert!((a.y - b.y).abs() < 1e-4, "{label}.y: {} != {}", a.y, b.y);
    assert!((a.z - b.z).abs() < 1e-4, "{label}.z: {} != {}", a.z, b.z);
}

fn assert_roots_semantically_equal(a: &WmoRoot, b: &WmoRoot) {
    assert_eq!(a.header.ambient_color, b.header.ambient_color);
    assert_eq!(a.header.wmo_id, b.header.wmo_id);
    assert_eq!(a.header.flags, b.header.flags);
    assert_eq!(a.header.num_lod, b.header.num_lod);
    assert_eq!(a.textures, b.textures);
    assert_eq!(a.texture_offset_index_map, b.texture_offset_index_map);
    assert_eq!(
        format!("{:?}", a.materials),
        format!("{:?}", b.materials),
        "materials"
    );
    assert_eq!(a.groups.len(), b.groups.len());
    for (ga, gb) in a.groups.iter().zip(&b.groups) {
        assert_eq!(ga.flags, gb.flags);
        assert_eq!(ga.name, gb.name);
        assert_vec3("group min", &ga.bounding_box.min, &gb.bounding_box.min);
        assert_vec3("group max", &ga.bounding_box.max, &gb.bounding_box.max);
    }
    assert_eq!(a.portals.len(), b.portals.len());
    for (pa, pb) in a.portals.iter().zip(&b.portals) {
        assert_eq!(pa.vertices.len(), pb.vertices.len());
        for (va, vb) in pa.vertices.iter().zip(&pb.vertices) {
            assert_vec3("portal vertex", va, vb);
        }
        assert_vec3("portal normal", &pa.normal, &pb.normal);
    }
    assert_eq!(
        format!("{:?}", a.portal_references),
        format!("{:?}", b.portal_references)
    );
    assert_eq!(
        a.visible_block_vertices.len(),
        b.visible_block_vertices.len()
    );
    for (va, vb) in a
        .visible_block_vertices
        .iter()
        .zip(&b.visible_block_vertices)
    {
        assert_vec3("visible vertex", va, vb);
    }
    assert_eq!(a.visible_block_blocks, b.visible_block_blocks);
    assert_eq!(format!("{:?}", a.lights), format!("{:?}", b.lights));
    assert_eq!(a.doodad_names, b.doodad_names);
    assert_eq!(a.doodad_name_offsets, b.doodad_name_offsets);
    assert_eq!(
        format!("{:?}", a.doodad_defs),
        format!("{:?}", b.doodad_defs)
    );
    assert_eq!(
        format!("{:?}", a.doodad_sets),
        format!("{:?}", b.doodad_sets)
    );
    assert_eq!(a.skybox, b.skybox);
    assert_eq!(format!("{:?}", a.fogs), format!("{:?}", b.fogs));
    assert_eq!(
        format!("{:?}", a.convex_volume_planes),
        format!("{:?}", b.convex_volume_planes)
    );
}

fn collect_wmo_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_wmo_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("wmo") {
            out.push(path);
        }
    }
}

#[test]
fn test_legacy_writer_real_root_roundtrip() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    if !dir.exists() {
        eprintln!("skipping missing WMO fixture dir: {}", dir.display());
        return;
    }
    let mut files = Vec::new();
    collect_wmo_files(&dir, &mut files);
    files.sort();
    assert!(!files.is_empty());

    let parser = WmoParser::new();
    let writer = WmoWriter::new();
    let mut checked = 0usize;
    for path in files {
        let data = fs::read(&path).unwrap();
        let Ok(root) = parser.parse_root(&mut Cursor::new(&data)) else {
            continue;
        };
        let mut output = Cursor::new(Vec::new());
        writer.write_root(&mut output, &root, root.version).unwrap();
        let bytes = output.into_inner();
        let reparsed = parser
            .parse_root(&mut Cursor::new(&bytes))
            .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
        assert_roots_semantically_equal(&root, &reparsed);
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn test_legacy_writer_synthetic_root_roundtrip() {
    let mut texture_offsets = HashMap::new();
    texture_offsets.insert(0, 0);
    texture_offsets.insert(10, 1);
    let root = WmoRoot {
        version: WmoVersion::Classic,
        materials: vec![WmoMaterial {
            flags: WmoMaterialFlags::UNLIT | WmoMaterialFlags::TWO_SIDED,
            shader: 4,
            blend_mode: 0,
            texture1: 0,
            emissive_color: Color {
                r: 1,
                g: 2,
                b: 3,
                a: 255,
            },
            sidn_color: Color {
                r: 4,
                g: 5,
                b: 6,
                a: 128,
            },
            framebuffer_blend: Color::default(),
            texture2: 10,
            diffuse_color: Color {
                r: 7,
                g: 8,
                b: 9,
                a: 255,
            },
            ground_type: 3,
            texture3: 0,
            color2: 11,
            flags2: 12,
            runtime_data: [0xAA; 16],
        }],
        groups: vec![WmoGroupInfo {
            flags: WmoGroupFlags::INDOOR | WmoGroupFlags::HAS_WATER,
            bounding_box: BoundingBox {
                min: Vec3 {
                    x: -1.0,
                    y: -2.0,
                    z: -3.0,
                },
                max: Vec3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
            },
            name: "GroupA".to_string(),
        }],
        portals: vec![WmoPortal {
            vertices: vec![
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
            ],
            normal: Vec3 {
                x: 0.0,
                y: 0.0,
                z: 1.0,
            },
        }],
        portal_references: vec![WmoPortalReference {
            portal_index: 0,
            group_index: 0,
            side: 1,
        }],
        visible_block_lists: Vec::new(),
        lights: vec![WmoLight {
            light_type: WmoLightType::Spot,
            position: Vec3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            color: Color {
                r: 10,
                g: 20,
                b: 30,
                a: 255,
            },
            intensity: 1.5,
            rotation: [0.0, 0.0, 0.0, 1.0],
            attenuation_start: 4.0,
            attenuation_end: 8.0,
            use_attenuation: true,
            properties: WmoLightProperties::Spot {
                direction: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: -1.0,
                },
                hotspot: 0.0,
                falloff: 0.0,
            },
        }],
        doodad_defs: vec![WmoDoodadDef {
            name_offset: 11,
            position: Vec3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            orientation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            color: Color {
                r: 1,
                g: 2,
                b: 3,
                a: 255,
            },
            set_index: 0,
            flags: 0x5A,
        }],
        doodad_sets: vec![WmoDoodadSet {
            name: "set0".to_string(),
            start_doodad: 0,
            n_doodads: 1,
        }],
        bounding_box: BoundingBox {
            min: Vec3 {
                x: -1.0,
                y: -2.0,
                z: -3.0,
            },
            max: Vec3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
        },
        textures: vec!["tex1.blp".to_string(), "tex2.blp".to_string()],
        texture_offset_index_map: texture_offsets,
        doodad_names: vec!["doodad0.m2".to_string()],
        doodad_name_offsets: vec![11],
        visible_block_vertices: vec![Vec3 {
            x: 4.0,
            y: 5.0,
            z: 6.0,
        }],
        visible_block_blocks: vec![(0, 1)],
        fogs: vec![WmoFog {
            flags: 0,
            position: Vec3 {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            smaller_radius: 4.0,
            larger_radius: 5.0,
            fog_end: 6.0,
            fog_start_scalar: 0.25,
            fog_color: [1, 2, 3, 4],
            uw_fog_end: 7.0,
            uw_fog_start_scalar: -0.5,
            uw_fog_color: [5, 6, 7, 8],
        }],
        header: WmoHeader {
            n_materials: 1,
            n_groups: 1,
            n_portals: 1,
            n_lights: 1,
            n_doodad_names: 1,
            n_doodad_defs: 1,
            n_doodad_sets: 1,
            flags: WmoFlags::HAS_SKYBOX,
            ambient_color: Color {
                r: 10,
                g: 20,
                b: 30,
                a: 255,
            },
            wmo_id: 1234,
            num_lod: 1,
        },
        skybox: Some("sky.mdx".to_string()),
        convex_volume_planes: Some(WmoConvexVolumePlanes {
            planes: vec![WmoConvexVolumePlane {
                normal: Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                distance: 5.0,
                flags: 0,
            }],
        }),
    };

    let mut output = Cursor::new(Vec::new());
    WmoWriter::new()
        .write_root(&mut output, &root, WmoVersion::Classic)
        .unwrap();
    let bytes = output.into_inner();
    assert_eq!(&bytes[0..4], b"REVM");
    let reparsed = WmoParser::new()
        .parse_root(&mut Cursor::new(&bytes))
        .unwrap();
    assert_eq!(reparsed.header.wmo_id, 1234);
    assert_eq!(reparsed.header.num_lod, 1);
    assert_eq!(reparsed.header.flags, root.header.flags);
    assert_roots_semantically_equal(&root, &reparsed);
}

#[test]
fn test_legacy_writer_group_roundtrip() {
    let group = WmoGroup {
        header: WmoGroupHeader {
            flags: WmoGroupFlags::INDOOR
                | WmoGroupFlags::HAS_WATER
                | WmoGroupFlags::HAS_VERTEX_COLORS
                // Pinned group dispatcher routes MOCV to the primary stream
                // when group flag bit 0x04 is set.
                | WmoGroupFlags::HAS_NORMALS,
            bounding_box: BoundingBox {
                min: Vec3 {
                    x: -1.0,
                    y: -2.0,
                    z: -3.0,
                },
                max: Vec3 {
                    x: 1.0,
                    y: 2.0,
                    z: 3.0,
                },
            },
            name_offset: 4,
            group_index: 2,
        },
        materials: vec![3],
        vertices: vec![
            Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            Vec3 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
        ],
        normals: vec![Vec3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        }],
        tex_coords: vec![TexCoord { u: 0.5, v: 0.25 }],
        batches: vec![WmoBatch {
            flags: [0u8; 10],
            material_id: 3,
            start_index: 0,
            count: 3,
            start_vertex: 0,
            end_vertex: 2,
            use_large_material_id: false,
        }],
        indices: vec![0, 1, 2],
        vertex_colors: Some(vec![Color {
            r: 1,
            g: 2,
            b: 3,
            a: 255,
        }]),
        bsp_nodes: Some(vec![WmoBspNode {
            plane: WmoPlane {
                normal: Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                },
                distance: 0.5,
            },
            children: [-1, -1],
            first_face: 0,
            num_faces: 1,
        }]),
        liquid: Some(WmoLiquid {
            liquid_type: 15,
            flags: 0,
            width: 2,
            height: 2,
            vertices: vec![
                WmoLiquidVertex {
                    position: Vec3 {
                        x: 0.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    height: 1.0,
                },
                WmoLiquidVertex {
                    position: Vec3 {
                        x: 1.0,
                        y: 0.0,
                        z: 0.0,
                    },
                    height: 1.5,
                },
                WmoLiquidVertex {
                    position: Vec3 {
                        x: 0.0,
                        y: 1.0,
                        z: 0.0,
                    },
                    height: 2.0,
                },
                WmoLiquidVertex {
                    position: Vec3 {
                        x: 1.0,
                        y: 1.0,
                        z: 0.0,
                    },
                    height: 2.5,
                },
            ],
            tile_flags: Some(vec![1]),
        }),
        doodad_refs: Some(vec![2, 3]),
    };

    let mut output = Cursor::new(Vec::new());
    WmoWriter::new()
        .write_group(&mut output, &group, WmoVersion::Classic)
        .unwrap();
    let bytes = output.into_inner();

    let ParsedWmo::Group(parsed) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected group");
    };
    assert_eq!(parsed.version, 17);
    assert_eq!(parsed.group_name_index, 4);
    assert_eq!(parsed.descriptive_name_index, 4);
    assert_eq!(parsed.flags, group.header.flags.bits());
    assert_eq!(parsed.bounding_box.len(), 6);
    assert_eq!(parsed.material_info.len(), 1);
    assert_eq!(parsed.material_info[0].material_id, 3);
    assert_eq!(parsed.vertex_indices, vec![0, 1, 2]);
    assert_eq!(parsed.vertex_positions.len(), 3);
    assert_eq!(parsed.vertex_normals.len(), 1);
    assert_eq!(parsed.texture_coords.len(), 1);
    assert_eq!(parsed.render_batches.len(), 1);
    assert_eq!(parsed.render_batches[0].start_index, 0);
    assert_eq!(parsed.render_batches[0].count, 3);
    assert_eq!(parsed.render_batches[0].material_id, 3);
    assert_eq!(parsed.vertex_colors.len(), 1);
    assert_eq!(parsed.doodad_refs, vec![2, 3]);
    assert_eq!(parsed.bsp_nodes.len(), 1);
    assert_eq!(parsed.bsp_nodes[0].n_faces, 1);
    assert_eq!(parsed.bsp_nodes[0].plane_distance, 0.5);
    let liquid_data = parsed.liquid_data.as_ref().unwrap();
    assert_eq!(liquid_data.len(), 30 + 4 * 8 + 1);
    assert_eq!(parsed.group_liquid, 15);
    assert_eq!(&liquid_data[0..4], &2u32.to_le_bytes());
    assert_eq!(&liquid_data[4..8], &2u32.to_le_bytes());
    assert_eq!(&liquid_data[8..12], &1u32.to_le_bytes());
    assert_eq!(&liquid_data[12..16], &1u32.to_le_bytes());
    assert_eq!(
        f32::from_le_bytes(liquid_data[30 + 4..30 + 8].try_into().unwrap()),
        1.0
    );
    assert_eq!(*liquid_data.last().unwrap(), 1);
}
