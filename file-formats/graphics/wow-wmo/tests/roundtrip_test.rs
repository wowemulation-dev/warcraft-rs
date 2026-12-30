//! Real-file round-trip verification for WMO root and group files.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_wmo::group_parser::WmoGroup as ParsedGroup;
use wow_wmo::root_parser::WmoRoot as ParsedRoot;
use wow_wmo::{
    ParsedWmo, parse_wmo, to_bytes_parsed_group_checked, to_bytes_parsed_root_checked,
    write_parsed_group, write_parsed_root,
};

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
}

fn debug_eq<T: std::fmt::Debug>(label: &str, a: &T, b: &T) {
    let a = format!("{a:?}");
    let b = format!("{b:?}");
    assert_eq!(a, b, "mismatch in {label}");
}

fn assert_root_eq(a: &ParsedRoot, b: &ParsedRoot) {
    assert_eq!(a.version, b.version, "version");
    assert_eq!(a.n_materials, b.n_materials);
    assert_eq!(a.n_groups, b.n_groups);
    assert_eq!(a.n_portals, b.n_portals);
    assert_eq!(a.n_lights, b.n_lights);
    assert_eq!(a.n_doodad_names, b.n_doodad_names);
    assert_eq!(a.n_doodad_defs, b.n_doodad_defs);
    assert_eq!(a.n_doodad_sets, b.n_doodad_sets);
    assert_eq!(a.ambient_color, b.ambient_color);
    assert_eq!(a.wmo_id, b.wmo_id);
    assert_eq!(a.bounding_box_min, b.bounding_box_min);
    assert_eq!(a.bounding_box_max, b.bounding_box_max);
    assert_eq!(a.flags, b.flags);
    assert_eq!(a.num_lod, b.num_lod);
    assert_eq!(a.textures, b.textures);
    assert_eq!(a.texture_offsets, b.texture_offsets);
    assert_eq!(a.texture_offset_index_map, b.texture_offset_index_map);
    debug_eq("materials", &a.materials, &b.materials);
    assert_eq!(a.group_names, b.group_names);
    assert_eq!(a.group_name_offsets, b.group_name_offsets);
    debug_eq("group_info", &a.group_info, &b.group_info);
    assert_eq!(a.skybox, b.skybox);
    debug_eq("portal_vertices", &a.portal_vertices, &b.portal_vertices);
    debug_eq("portals", &a.portals, &b.portals);
    debug_eq("portal_refs", &a.portal_refs, &b.portal_refs);
    debug_eq("visible_vertices", &a.visible_vertices, &b.visible_vertices);
    debug_eq("visible_blocks", &a.visible_blocks, &b.visible_blocks);
    debug_eq("lights", &a.lights, &b.lights);
    debug_eq("doodad_sets", &a.doodad_sets, &b.doodad_sets);
    assert_eq!(a.doodad_names, b.doodad_names);
    assert_eq!(a.doodad_name_offsets, b.doodad_name_offsets);
    debug_eq("doodad_defs", &a.doodad_defs, &b.doodad_defs);
    debug_eq("fogs", &a.fogs, &b.fogs);
    debug_eq(
        "convex_volume_planes",
        &a.convex_volume_planes,
        &b.convex_volume_planes,
    );
    debug_eq("uv_transforms", &a.uv_transforms, &b.uv_transforms);
    debug_eq("portal_extras", &a.portal_extras, &b.portal_extras);
    debug_eq("light_extensions", &a.light_extensions, &b.light_extensions);
    assert_eq!(a.doodad_ids, b.doodad_ids);
    debug_eq("new_materials", &a.new_materials, &b.new_materials);
    assert_eq!(a.group_file_ids, b.group_file_ids);
    assert_eq!(a.present_chunks, b.present_chunks);
    debug_eq(
        "raw_string_chunks",
        &a.raw_string_chunks,
        &b.raw_string_chunks,
    );
    assert_eq!(a.raw_extra_chunks, b.raw_extra_chunks);
}

fn assert_group_eq(a: &ParsedGroup, b: &ParsedGroup) {
    assert_eq!(a.version, b.version, "version");
    assert_eq!(a.group_index, b.group_index);
    assert_eq!(a.group_name_index, b.group_name_index);
    assert_eq!(a.descriptive_name_index, b.descriptive_name_index);
    assert_eq!(a.flags, b.flags);
    assert_eq!(a.bounding_box, b.bounding_box);
    assert_eq!(a.portal_start, b.portal_start);
    assert_eq!(a.portal_count, b.portal_count);
    assert_eq!(a.trans_batch_count, b.trans_batch_count);
    assert_eq!(a.int_batch_count, b.int_batch_count);
    assert_eq!(a.ext_batch_count, b.ext_batch_count);
    assert_eq!(a.batch_type_d, b.batch_type_d);
    assert_eq!(a.fog_ids, b.fog_ids);
    assert_eq!(a.group_liquid, b.group_liquid);
    assert_eq!(a.area_table_id, b.area_table_id);
    assert_eq!(a.flags2, b.flags2);
    assert_eq!(a.parent_split_group, b.parent_split_group);
    assert_eq!(a.next_split_child, b.next_split_child);
    assert_eq!(a.n_triangles, b.n_triangles);
    assert_eq!(a.n_vertices, b.n_vertices);
    debug_eq("material_info", &a.material_info, &b.material_info);
    debug_eq(
        "pinned_triangle_materials",
        &a.pinned_triangle_materials,
        &b.pinned_triangle_materials,
    );
    assert_eq!(
        a.pinned_triangle_material_source,
        b.pinned_triangle_material_source
    );
    assert_eq!(a.mopy_expansion_marker, b.mopy_expansion_marker);
    assert_eq!(a.vertex_indices, b.vertex_indices);
    debug_eq("vertex_positions", &a.vertex_positions, &b.vertex_positions);
    debug_eq("vertex_normals", &a.vertex_normals, &b.vertex_normals);
    debug_eq("texture_coords", &a.texture_coords, &b.texture_coords);
    debug_eq("render_batches", &a.render_batches, &b.render_batches);
    debug_eq("vertex_colors", &a.vertex_colors, &b.vertex_colors);
    assert_eq!(a.light_refs, b.light_refs);
    assert_eq!(a.doodad_refs, b.doodad_refs);
    debug_eq("bsp_nodes", &a.bsp_nodes, &b.bsp_nodes);
    assert_eq!(a.bsp_face_indices, b.bsp_face_indices);
    debug_eq("liquid_header", &a.liquid_header, &b.liquid_header);
    assert_eq!(a.liquid_data, b.liquid_data);
    assert_eq!(a.query_face_start, b.query_face_start);
    debug_eq(
        "extended_materials",
        &a.extended_materials,
        &b.extended_materials,
    );
    assert_eq!(a.extended_vertex_indices, b.extended_vertex_indices);
    assert_eq!(a.query_faces, b.query_faces);
    assert_eq!(a.triangle_strip_indices, b.triangle_strip_indices);
    debug_eq(
        "additional_render_batches",
        &a.additional_render_batches,
        &b.additional_render_batches,
    );
    assert_eq!(a.mota_first_indices, b.mota_first_indices);
    debug_eq("tangent_arrays", &a.tangent_arrays, &b.tangent_arrays);
    debug_eq("shadow_batches", &a.shadow_batches, &b.shadow_batches);
    assert_eq!(a.present_chunks, b.present_chunks);
    assert_eq!(a.raw_extra_chunks, b.raw_extra_chunks);
    assert_eq!(a.mota_trailing_bytes, b.mota_trailing_bytes);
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

fn check_wmo_path(path: &Path) {
    let data = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let parsed = parse_wmo(&mut Cursor::new(&data))
        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    match parsed {
        ParsedWmo::Root(root) => {
            let mut written = Cursor::new(Vec::new());
            write_parsed_root(&mut written, &root)
                .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
            let bytes = written.into_inner();
            let reparsed = parse_wmo(&mut Cursor::new(&bytes))
                .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
            assert_eq!(
                data,
                bytes,
                "root write is not byte-identical for {}",
                path.display()
            );
            let checked = to_bytes_parsed_root_checked(&root)
                .unwrap_or_else(|e| panic!("checked write {}: {e}", path.display()));
            assert_eq!(
                checked,
                bytes,
                "checked root write changed bytes for {}",
                path.display()
            );
            match reparsed {
                ParsedWmo::Root(other) => assert_root_eq(&root, &other),
                other => panic!("{} became {:?}", path.display(), other.file_type()),
            }
        }
        ParsedWmo::Group(group) => {
            let mut written = Cursor::new(Vec::new());
            write_parsed_group(&mut written, &group)
                .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
            let bytes = written.into_inner();
            let reparsed = parse_wmo(&mut Cursor::new(&bytes))
                .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
            assert_eq!(
                data,
                bytes,
                "group write is not byte-identical for {}",
                path.display()
            );
            let checked = to_bytes_parsed_group_checked(&group)
                .unwrap_or_else(|e| panic!("checked write {}: {e}", path.display()));
            assert_eq!(
                checked,
                bytes,
                "checked group write changed bytes for {}",
                path.display()
            );
            match reparsed {
                ParsedWmo::Group(other) => assert_group_eq(&group, &other),
                other => panic!("{} became {:?}", path.display(), other.file_type()),
            }
        }
    }
}

#[test]
fn test_real_wmo_roundtrip() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing WMO fixture dir: {}", dir.display());
        return;
    }

    let mut files = Vec::new();
    collect_wmo_files(&dir, &mut files);
    files.sort();
    assert!(!files.is_empty(), "no WMO fixtures found");

    for path in files {
        check_wmo_path(&path);
    }
}

#[test]
#[ignore = "requires extracted WMO corpus (WOW_WMO_CORPUS or /tmp/opencode/wmosweep/extracted)"]
fn test_real_wmo_corpus_roundtrip() {
    let dirs: Vec<PathBuf> = if let Some(value) = std::env::var_os("WOW_WMO_CORPUS") {
        std::env::split_paths(&value)
            .filter(|path| path.is_dir())
            .collect()
    } else {
        let path = PathBuf::from("/tmp/opencode/wmosweep/extracted");
        path.is_dir().then_some(path).into_iter().collect()
    };
    if dirs.is_empty() {
        eprintln!("skipping WMO corpus test: no corpus directories found");
        return;
    }
    let mut files = Vec::new();
    for dir in &dirs {
        collect_wmo_files(dir, &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no WMO files found in corpus");
    for path in &files {
        check_wmo_path(path);
    }
    eprintln!(
        "WMO corpus round-trip: {} files across {} director{} passed",
        files.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}

fn push_chunk(buf: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    let mut magic = *id;
    magic.reverse();
    buf.extend_from_slice(&magic);
    buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
    buf.extend_from_slice(data);
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

#[test]
fn test_synthetic_root_roundtrip() {
    let mut root = Vec::new();
    push_chunk(&mut root, b"MVER", &17u32.to_le_bytes());

    let mut mohd = Vec::new();
    for count in [1u32, 1, 1, 1, 2, 1, 1] {
        push_u32(&mut mohd, count);
    }
    mohd.extend_from_slice(&[10, 20, 30, 255]);
    push_u32(&mut mohd, 1234);
    for value in [-10.0f32, 0.0, 0.0, 10.0, 20.0, 30.0] {
        push_f32(&mut mohd, value);
    }
    push_u16(&mut mohd, 0x20);
    push_u16(&mut mohd, 1);
    assert_eq!(mohd.len(), 64);
    push_chunk(&mut root, b"MOHD", &mohd);

    let motx = b"tex1.blp\0\0\0tex2.blp\0\0".to_vec();
    push_chunk(&mut root, b"MOTX", &motx);

    let mut momt = Vec::new();
    push_u32(&mut momt, 0x21);
    push_u32(&mut momt, 0);
    push_u32(&mut momt, 0);
    push_u32(&mut momt, 0);
    momt.extend_from_slice(&[1, 2, 3, 255]);
    momt.extend_from_slice(&[4, 5, 6, 255]);
    push_u32(&mut momt, 11);
    momt.extend_from_slice(&[7, 8, 9, 255]);
    push_u32(&mut momt, 3);
    push_u32(&mut momt, 12);
    push_u32(&mut momt, 0);
    push_u32(&mut momt, 0);
    momt.extend_from_slice(&[0xAA; 16]);
    assert_eq!(momt.len(), 64);
    push_chunk(&mut root, b"MOMT", &momt);

    let mogn = b"\0\0GroupA\0\0Descriptive\0".to_vec();
    push_chunk(&mut root, b"MOGN", &mogn);
    let mut mogi = Vec::new();
    push_u32(&mut mogi, 0x40);
    for value in [-1.0f32, -2.0, -3.0, 1.0, 2.0, 3.0] {
        push_f32(&mut mogi, value);
    }
    push_u32(&mut mogi, 2);
    push_chunk(&mut root, b"MOGI", &mogi);

    push_chunk(&mut root, b"MOSB", b"sky.mdx\0");

    let mut mopv = Vec::new();
    for value in [0.0f32, 1.0, 2.0] {
        push_f32(&mut mopv, value);
    }
    push_chunk(&mut root, b"MOPV", &mopv);
    let mut mopt = Vec::new();
    push_u16(&mut mopt, 0);
    push_u16(&mut mopt, 1);
    for value in [1.0f32, 0.0, 0.0, 5.0] {
        push_f32(&mut mopt, value);
    }
    push_chunk(&mut root, b"MOPT", &mopt);
    let mut mopr = Vec::new();
    push_u16(&mut mopr, 0);
    push_u16(&mut mopr, 0);
    push_i16(&mut mopr, -1);
    push_u16(&mut mopr, 0);
    push_chunk(&mut root, b"MOPR", &mopr);

    let mut movv = Vec::new();
    for value in [0.0f32, 0.0, 0.0] {
        push_f32(&mut movv, value);
    }
    push_chunk(&mut root, b"MOVV", &movv);
    let mut movb = Vec::new();
    push_u16(&mut movb, 0);
    push_u16(&mut movb, 1);
    push_chunk(&mut root, b"MOVB", &movb);

    let mut molt = Vec::new();
    molt.push(1);
    molt.push(1);
    molt.extend_from_slice(&[0, 0]);
    molt.extend_from_slice(&[1, 2, 3, 255]);
    for value in [1.0f32, 2.0, 3.0, 1.5] {
        push_f32(&mut molt, value);
    }
    for value in [0.0f32, 0.0, 0.0, 1.0, 4.0, 8.0] {
        push_f32(&mut molt, value);
    }
    assert_eq!(molt.len(), 48);
    push_chunk(&mut root, b"MOLT", &molt);

    let mut mods = Vec::new();
    let mut name = [0u8; 20];
    name[..4].copy_from_slice(b"set0");
    mods.extend_from_slice(&name);
    push_u32(&mut mods, 0);
    push_u32(&mut mods, 1);
    push_u32(&mut mods, 0);
    push_chunk(&mut root, b"MODS", &mods);

    let modn = b"doodad0.m2\0\0\0doodad1.m2\0".to_vec();
    push_chunk(&mut root, b"MODN", &modn);
    let mut modd = Vec::new();
    push_u32(&mut modd, 11);
    for value in [1.0f32, 2.0, 3.0] {
        push_f32(&mut modd, value);
    }
    for value in [0.0f32, 0.0, 0.0, 1.0, 1.0] {
        push_f32(&mut modd, value);
    }
    modd.extend_from_slice(&[1, 2, 3, 255]);
    assert_eq!(modd.len(), 40);
    push_chunk(&mut root, b"MODD", &modd);

    // Two MFOG entries to verify the 48-byte layout and field ordering.
    let mut mfog = Vec::new();
    for i in 0..2 {
        push_u32(&mut mfog, i);
        for value in [1.0f32, 2.0, 3.0] {
            push_f32(&mut mfog, value + i as f32);
        }
        for value in [4.0f32, 5.0, 6.0, 0.25, 7.0, -0.5] {
            push_f32(&mut mfog, value + i as f32);
        }
        mfog.extend_from_slice(&[1, 2, 3, 4]);
        mfog.extend_from_slice(&[5, 6, 7, 8]);
    }
    assert_eq!(mfog.len(), 96);
    push_chunk(&mut root, b"MFOG", &mfog);

    let mut mcvp = Vec::new();
    for value in [1.0f32, 0.0, 0.0, 1.0] {
        push_f32(&mut mcvp, value);
    }
    push_chunk(&mut root, b"MCVP", &mcvp);

    let parsed = parse_wmo(&mut Cursor::new(&root)).unwrap();
    let ParsedWmo::Root(root_orig) = parsed else {
        panic!("expected root");
    };
    let mut written = Cursor::new(Vec::new());
    write_parsed_root(&mut written, &root_orig).unwrap();
    let bytes = written.into_inner();
    let ParsedWmo::Root(root_re) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected reparsed root");
    };
    assert_root_eq(&root_orig, &root_re);
}

#[test]
fn test_newer_root_chunks_are_parsed_and_roundtrip() {
    let mut bytes = Vec::new();
    push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
    push_chunk(&mut bytes, b"MOHD", &[0u8; 64]);

    let mut mouv = Vec::new();
    for value in [0.25f32, -0.5, 1.0, 0.0] {
        push_f32(&mut mouv, value);
    }
    push_chunk(&mut bytes, b"MOUV", &mouv);

    let mut mope = Vec::new();
    for value in [3u32, 4, 5, 6] {
        push_u32(&mut mope, value);
    }
    push_chunk(&mut bytes, b"MOPE", &mope);

    let mut molv = Vec::new();
    for i in 0..24 {
        push_f32(&mut molv, i as f32);
    }
    molv.extend_from_slice(&[1, 2, 3, 4]);
    push_chunk(&mut bytes, b"MOLV", &molv);

    let mut modi = Vec::new();
    for value in [100u32, 200] {
        push_u32(&mut modi, value);
    }
    push_chunk(&mut bytes, b"MODI", &modi);

    push_chunk(&mut bytes, b"MOM3", &[1, 2, 3, 4, 5, 6, 7, 8]);

    let mut gfid = Vec::new();
    for value in [11u32, 22] {
        push_u32(&mut gfid, value);
    }
    push_chunk(&mut bytes, b"GFID", &gfid);
    push_chunk(&mut bytes, b"MOMO", &[0xDE, 0xAD]);

    let ParsedWmo::Root(root) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(root.uv_transforms.len(), 1);
    assert_eq!(
        root.uv_transforms[0].translation_speed,
        [[0.25, -0.5], [1.0, 0.0]]
    );
    assert_eq!(root.portal_extras.len(), 1);
    assert_eq!(root.portal_extras[0].portal_index, 3);
    assert_eq!(root.light_extensions.len(), 1);
    assert_eq!(root.light_extensions[0].molt_index, 4);
    assert_eq!(root.doodad_ids, vec![100, 200]);
    assert_eq!(root.new_materials.len(), 1);
    assert_eq!(root.new_materials[0].data, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(root.group_file_ids, vec![11, 22]);
    assert_eq!(
        root.raw_extra_chunks,
        vec![("MOMO".to_string(), vec![0xDE, 0xAD])]
    );
    assert!(!root.present_chunks.is_empty());

    let mut written = Cursor::new(Vec::new());
    write_parsed_root(&mut written, &root).unwrap();
    let out = written.into_inner();
    assert_eq!(
        out, bytes,
        "newer root chunks must round-trip byte-identically"
    );
    let ParsedWmo::Root(re) = parse_wmo(&mut Cursor::new(&out)).unwrap() else {
        panic!("expected reparsed root");
    };
    assert_root_eq(&root, &re);
}

#[test]
fn test_synthetic_group_roundtrip() {
    let mut nested = Vec::new();

    let mut mopy = Vec::new();
    mopy.extend_from_slice(&[1, 2, 3, 4]);
    push_chunk(&mut nested, b"MOPY", &mopy);

    let mut movi = Vec::new();
    for v in [0u16, 1, 2] {
        push_u16(&mut movi, v);
    }
    push_chunk(&mut nested, b"MOVI", &movi);

    let mut movt = Vec::new();
    for v in [0.0f32, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
        push_f32(&mut movt, v);
    }
    push_chunk(&mut nested, b"MOVT", &movt);

    let mut monr = Vec::new();
    for v in [0.0f32, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0] {
        push_f32(&mut monr, v);
    }
    push_chunk(&mut nested, b"MONR", &monr);

    let mut motv = Vec::new();
    for v in [0.0f32, 0.0, 0.5, 0.5, 1.0, 1.0] {
        push_f32(&mut motv, v);
    }
    push_chunk(&mut nested, b"MOTV", &motv);

    let mut moba = Vec::new();
    for v in [0i16, 1, 2, 3, 4, 5] {
        push_i16(&mut moba, v);
    }
    push_u32(&mut moba, 0);
    push_u16(&mut moba, 3);
    push_u16(&mut moba, 0);
    push_u16(&mut moba, 2);
    moba.push(1);
    moba.push(2);
    assert_eq!(moba.len(), 24);
    push_chunk(&mut nested, b"MOBA", &moba);

    let mut mocv = Vec::new();
    for _ in 0..3 {
        mocv.extend_from_slice(&[1, 2, 3, 255]);
    }
    push_chunk(&mut nested, b"MOCV", &mocv);

    let mut molr = Vec::new();
    push_u16(&mut molr, 0);
    push_u16(&mut molr, 1);
    push_chunk(&mut nested, b"MOLR", &molr);

    let mut modr = Vec::new();
    push_u16(&mut modr, 2);
    push_u16(&mut modr, 3);
    push_chunk(&mut nested, b"MODR", &modr);

    let mut mobn = Vec::new();
    push_u16(&mut mobn, 0);
    push_i16(&mut mobn, -1);
    push_i16(&mut mobn, -1);
    push_u16(&mut mobn, 3);
    push_u32(&mut mobn, 0);
    push_f32(&mut mobn, 0.5);
    assert_eq!(mobn.len(), 16);
    push_chunk(&mut nested, b"MOBN", &mobn);

    let mut mobr = Vec::new();
    for v in [0u16, 1, 2] {
        push_u16(&mut mobr, v);
    }
    push_chunk(&mut nested, b"MOBR", &mobr);

    let mut mori = Vec::new();
    for v in [0u16, 1, 2, 3] {
        push_u16(&mut mori, v);
    }
    push_chunk(&mut nested, b"MORI", &mori);

    let mut morb = Vec::new();
    push_u16(&mut morb, 4);
    push_u16(&mut morb, 6);
    push_u16(&mut morb, 0);
    push_u16(&mut morb, 6);
    morb.push(1);
    morb.push(2);
    assert_eq!(morb.len(), 10);
    push_chunk(&mut nested, b"MORB", &morb);

    let mut mota = Vec::new();
    for v in [1i16, 2, 3, 4] {
        push_i16(&mut mota, v);
    }
    push_chunk(&mut nested, b"MOTA", &mota);

    let mut mobs = Vec::new();
    for v in [-1i16, 0, 2] {
        push_i16(&mut mobs, v);
    }
    for v in [1i16, 3, 4] {
        push_i16(&mut mobs, v);
    }
    push_u32(&mut mobs, 0);
    push_u16(&mut mobs, 3);
    push_u16(&mut mobs, 0);
    push_u16(&mut mobs, 3);
    mobs.push(0);
    mobs.push(1);
    assert_eq!(mobs.len(), 24);
    push_chunk(&mut nested, b"MOBS", &mobs);

    let mut mliq = Vec::new();
    for v in [2u32, 2, 0, 0] {
        push_u32(&mut mliq, v);
    }
    for v in [0.0f32, 0.0, 1.0, 1.0] {
        push_f32(&mut mliq, v);
    }
    mliq.extend_from_slice(&[0xAB; 12]);
    assert_eq!(mliq.len(), 44);
    push_chunk(&mut nested, b"MLIQ", &mliq);

    push_chunk(&mut nested, b"MOGX", &7u32.to_le_bytes());
    let mut mpy2 = Vec::new();
    push_u16(&mut mpy2, 0x1234);
    push_u16(&mut mpy2, 5);
    push_chunk(&mut nested, b"MPY2", &mpy2);
    push_chunk(&mut nested, b"MOVX", &1000u32.to_le_bytes());
    push_chunk(&mut nested, b"MOQG", &9u32.to_le_bytes());

    let mut mogp = Vec::new();
    push_u32(&mut mogp, 2);
    push_u32(&mut mogp, 16);
    push_u32(&mut mogp, 0x20000);
    for v in [-1.0f32, -2.0, -3.0, 1.0, 2.0, 3.0] {
        push_f32(&mut mogp, v);
    }
    for v in [0u16, 0, 1, 0, 2, 0] {
        push_u16(&mut mogp, v);
    }
    mogp.extend_from_slice(&[1, 2, 3, 4]);
    push_u32(&mut mogp, 0);
    push_u32(&mut mogp, 4321);
    push_u32(&mut mogp, 0);
    push_i16(&mut mogp, -1);
    push_i16(&mut mogp, 0);
    assert_eq!(mogp.len(), 68);
    mogp.extend_from_slice(&nested);

    let mut bytes = Vec::new();
    push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
    push_chunk(&mut bytes, b"MOGP", &mogp);

    let ParsedWmo::Group(group) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected group");
    };
    let mut written = Cursor::new(Vec::new());
    write_parsed_group(&mut written, &group).unwrap();
    let out = written.into_inner();
    let ParsedWmo::Group(re) = parse_wmo(&mut Cursor::new(&out)).unwrap() else {
        panic!("expected reparsed group");
    };
    assert_group_eq(&group, &re);
}

#[test]
fn test_real_wmo_version_conversions() {
    use wow_wmo::WmoVersion;

    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing WMO fixture dir: {}", dir.display());
        return;
    }
    let mut files = Vec::new();
    collect_wmo_files(&dir, &mut files);
    files.sort();
    assert!(!files.is_empty());

    let targets = [
        WmoVersion::Classic,
        WmoVersion::Tbc,
        WmoVersion::Wotlk,
        WmoVersion::Cataclysm,
        WmoVersion::Mop,
    ];
    let mut tested = 0usize;
    for path in files {
        let data = fs::read(&path).expect("read WMO fixture");
        let parsed = parse_wmo(&mut Cursor::new(&data))
            .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        for target in targets {
            match parsed.clone() {
                ParsedWmo::Root(mut root) => {
                    root.version = target.to_raw();
                    let mut written = Cursor::new(Vec::new());
                    write_parsed_root(&mut written, &root)
                        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
                    let bytes = written.into_inner();
                    let reparsed = parse_wmo(&mut Cursor::new(&bytes))
                        .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
                    match reparsed {
                        ParsedWmo::Root(other) => assert_root_eq(&root, &other),
                        other => panic!("{} became {:?}", path.display(), other.file_type()),
                    }
                }
                ParsedWmo::Group(mut group) => {
                    group.version = target.to_raw();
                    let mut written = Cursor::new(Vec::new());
                    write_parsed_group(&mut written, &group)
                        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
                    let bytes = written.into_inner();
                    let reparsed = parse_wmo(&mut Cursor::new(&bytes))
                        .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
                    match reparsed {
                        ParsedWmo::Group(other) => assert_group_eq(&group, &other),
                        other => panic!("{} became {:?}", path.display(), other.file_type()),
                    }
                }
            }
            tested += 1;
        }
    }
    assert!(tested > 0);
}

#[test]
fn test_real_wmo_parsed_validation() {
    use wow_wmo::WmoValidator;

    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing WMO fixture dir: {}", dir.display());
        return;
    }
    let mut files = Vec::new();
    collect_wmo_files(&dir, &mut files);
    assert!(!files.is_empty());
    let validator = WmoValidator::new();
    for path in files {
        let data = fs::read(&path).expect("read WMO fixture");
        let parsed = parse_wmo(&mut Cursor::new(&data))
            .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        let report = match parsed {
            ParsedWmo::Root(root) => validator.validate_parsed_root(&root),
            ParsedWmo::Group(group) => validator.validate_parsed_group(&group),
        }
        .unwrap_or_else(|e| panic!("validate {}: {e}", path.display()));
        assert!(
            !report.has_errors(),
            "{}: {:?}",
            path.display(),
            report
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn test_root_preserves_legacy_encoding_and_empty_chunk_markers() {
    let mut bytes = Vec::new();
    push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
    // MOHD with all-zero counts and default header fields.
    let mut mohd = vec![0u8; 64];
    mohd[28..32].copy_from_slice(&[10, 20, 30, 255]);
    push_chunk(&mut bytes, b"MOHD", &mohd);
    // Windows-1252 right single quote in a legacy group name.
    push_chunk(&mut bytes, b"MOGN", b"\0Group\x92A\0");
    push_chunk(&mut bytes, b"MOPV", &[]);
    push_chunk(&mut bytes, b"MOPT", &[]);
    push_chunk(&mut bytes, b"MOPR", &[]);
    push_chunk(&mut bytes, b"MOVV", &[]);
    push_chunk(&mut bytes, b"MOVB", &[]);
    push_chunk(&mut bytes, b"MOLT", &[]);

    let ParsedWmo::Root(root) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(root.group_names, vec!["Group\u{FFFD}A".to_string()]);
    assert!(root.present_chunks.contains(&"MOVV".to_string()));

    let mut written = Cursor::new(Vec::new());
    write_parsed_root(&mut written, &root).unwrap();
    assert_eq!(bytes, written.into_inner());
}

#[test]
fn test_root_preserves_unknown_chunks_in_order() {
    let mut bytes = Vec::new();
    push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
    let mut mohd = vec![0u8; 64];
    mohd[28..32].copy_from_slice(&[10, 20, 30, 255]);
    push_chunk(&mut bytes, b"MOHD", &mohd);
    // Unknown chunk between known chunks must survive with its exact payload
    // and position.
    push_chunk(&mut bytes, b"XYZW", &[0xDE, 0xAD, 0xBE, 0xEF, 0x01]);
    push_chunk(&mut bytes, b"MOSB", b"skybox\0");

    let ParsedWmo::Root(root) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected root");
    };
    assert_eq!(
        root.raw_extra_chunks,
        vec![("XYZW".to_string(), vec![0xDE, 0xAD, 0xBE, 0xEF, 0x01])]
    );

    let mut written = Cursor::new(Vec::new());
    write_parsed_root(&mut written, &root).unwrap();
    assert_eq!(bytes, written.into_inner());
}

#[test]
fn test_group_preserves_duplicate_chunks_and_mota_tail() {
    let mut nested = Vec::new();
    let mut mopy = Vec::new();
    mopy.extend_from_slice(&[0, 0, 0, 0]);
    push_chunk(&mut nested, b"MOPY", &mopy);
    let mut movi = Vec::new();
    for v in [0u16, 1, 2, 0, 2, 1] {
        push_u16(&mut movi, v);
    }
    push_chunk(&mut nested, b"MOVI", &movi);
    let mut movt = Vec::new();
    for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        push_f32(&mut movt, v);
    }
    push_chunk(&mut nested, b"MOVT", &movt);
    let mut motv1 = Vec::new();
    for v in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0] {
        push_f32(&mut motv1, v);
    }
    push_chunk(&mut nested, b"MOTV", &motv1);
    push_chunk(&mut nested, b"MOBA", &[]);
    push_chunk(&mut nested, b"XYZW", &[0xCA, 0xFE, 0xBA, 0xBE]);
    let mut mobs = Vec::new();
    for v in [-1i16, 0, 2] {
        push_i16(&mut mobs, v);
    }
    for v in [1i16, 3, 4] {
        push_i16(&mut mobs, v);
    }
    push_u32(&mut mobs, 0);
    push_u16(&mut mobs, 6);
    push_u16(&mut mobs, 0);
    push_u16(&mut mobs, 2);
    mobs.push(0);
    mobs.push(1);
    assert_eq!(mobs.len(), 24);
    push_chunk(&mut nested, b"MOBS", &mobs);
    let mut mota = Vec::new();
    for v in [1.0f32, 2.0, 3.0, 4.0] {
        push_f32(&mut mota, v);
    }
    mota.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
    push_chunk(&mut nested, b"MOTA", &mota);
    let mut mocv1 = Vec::new();
    for _ in 0..3 {
        mocv1.extend_from_slice(&[1, 2, 3, 255]);
    }
    push_chunk(&mut nested, b"MOCV", &mocv1);
    let mut motv2 = Vec::new();
    for _ in 0..3 {
        motv2.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    }
    push_chunk(&mut nested, b"MOTV", &motv2);
    let mut mocv2 = Vec::new();
    for _ in 0..3 {
        mocv2.extend_from_slice(&[0, 0, 0, 255]);
    }
    push_chunk(&mut nested, b"MOCV", &mocv2);

    let mut bytes = Vec::new();
    push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
    let mut mogp = vec![0u8; 68];
    mogp.extend_from_slice(&nested);
    push_chunk(&mut bytes, b"MOGP", &mogp);

    let ParsedWmo::Group(group) = parse_wmo(&mut Cursor::new(&bytes)).unwrap() else {
        panic!("expected group");
    };
    assert_eq!(group.texture_coords.len(), 3);
    assert_eq!(group.texture_coord_streams.len(), 2);
    assert_eq!(group.texture_coord_stream(1).unwrap().len(), 3);
    assert_eq!(group.vertex_colors.len(), 0);
    assert_eq!(group.secondary_vertex_colors.len(), 3);
    assert_eq!(group.mocv_streams.len(), 2);
    assert_eq!(group.secondary_vertex_colors[0].b, 0);
    assert_eq!(group.secondary_vertex_colors[0].a, 255);
    assert_eq!(group.shadow_batches.len(), 1);
    assert_eq!(group.shadow_batches[0].count, 6);
    assert_eq!(group.tangent_arrays.len(), 1);
    assert_eq!(group.tangent_arrays[0].tangent, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(group.mota_trailing_bytes, vec![0xDE, 0xAD, 0xBE, 0xEF]);
    assert_eq!(group.raw_extra_chunks.len(), 1);
    assert_eq!(
        group.raw_extra_chunks[0],
        ("XYZW".to_string(), vec![0xCA, 0xFE, 0xBA, 0xBE])
    );

    let report = wow_wmo::WmoValidator::new()
        .validate_parsed_group(&group)
        .unwrap();
    assert!(!report.has_errors(), "{:?}", report.errors);

    let mut written = Cursor::new(Vec::new());
    write_parsed_group(&mut written, &group).unwrap();
    assert_eq!(bytes, written.into_inner());
}

#[test]
fn test_wmo_checked_write_rejects_invalid_mutation() {
    let dir = test_data_dir().join("vanilla/World/wmo/Azeroth/Buildings/Stormwind/Stormwind.wmo");
    if !dir.exists() {
        eprintln!("skipping missing WMO fixture: {}", dir.display());
        return;
    }
    let data = fs::read(&dir).unwrap();
    let ParsedWmo::Root(mut root) = parse_wmo(&mut Cursor::new(&data)).unwrap() else {
        panic!("expected root");
    };
    let good = to_bytes_parsed_root_checked(&root).unwrap();
    assert_eq!(good, data);

    root.n_materials = root.n_materials.wrapping_add(1);
    let mut rejected = Cursor::new(Vec::new());
    assert!(wow_wmo::write_parsed_root_checked(&mut rejected, &root).is_err());
    assert!(
        rejected.into_inner().is_empty(),
        "failed checked write emitted bytes"
    );
}
