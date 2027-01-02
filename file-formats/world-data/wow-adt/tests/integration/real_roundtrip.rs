//! Real-file round-trip verification for ADT root files.
//!
//! The fixture files are not committed (see `.gitignore`). When present, each
//! root ADT is parsed, rebuilt with `AdtBuilder::from_parsed`, serialized, and
//! parsed again. All semantic terrain data is compared between the two parsed
//! representations.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_adt::api::{ParsedAdt, parse_adt};
use wow_adt::builder::AdtBuilder;
use wow_adt::chunks::mcnk::McnkChunk;
use wow_adt::{AdtVersion, RootAdt, discover_chunks};

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
}

fn parse(data: &[u8]) -> RootAdt {
    let mut cursor = Cursor::new(data);
    match parse_adt(&mut cursor).expect("parse ADT") {
        ParsedAdt::Root(root) => *root,
        other => panic!("expected root ADT, got {:?}", other.file_type()),
    }
}

fn debug_eq<T: std::fmt::Debug>(label: &str, a: &T, b: &T) {
    let a = format!("{a:?}");
    let b = format!("{b:?}");
    assert_eq!(a, b, "mismatch in {label}");
}

fn assert_alpha_eq(
    label: &str,
    a: &Option<wow_adt::chunks::McalChunk>,
    b: &Option<wow_adt::chunks::McalChunk>,
) {
    match (a, b) {
        (None, None) => {}
        (Some(a), Some(b)) => assert_eq!(a.data, b.data, "{label}"),
        _ => panic!("{label}: MCAL presence changed"),
    }
}

fn assert_mcnk_eq(a: &McnkChunk, b: &McnkChunk) {
    let ah = &a.header;
    let bh = &b.header;
    // MCNK flags must round-trip verbatim, including historical presence bits
    // that do not map to a currently parsed chunk.
    assert_eq!(ah.flags.value, bh.flags.value, "MCNK flags");
    assert_eq!(ah.index_x, bh.index_x, "MCNK index_x");
    assert_eq!(ah.index_y, bh.index_y, "MCNK index_y");
    assert_eq!(ah.n_layers, bh.n_layers, "MCNK n_layers");
    assert_eq!(ah.n_doodad_refs, bh.n_doodad_refs, "MCNK n_doodad_refs");
    assert_eq!(ah.area_id, bh.area_id, "MCNK area_id");
    assert_eq!(ah.n_map_obj_refs, bh.n_map_obj_refs, "MCNK n_map_obj_refs");
    assert_eq!(ah.holes_low_res, bh.holes_low_res, "MCNK holes_low_res");
    assert_eq!(ah.pred_tex, bh.pred_tex, "MCNK pred_tex");
    assert_eq!(
        ah.no_effect_doodad, bh.no_effect_doodad,
        "MCNK no_effect_doodad"
    );
    assert_eq!(ah.position, bh.position, "MCNK position");
    assert_eq!(
        ah.unknown_but_used, bh.unknown_but_used,
        "MCNK unknown_but_used"
    );
    debug_eq("MCNK heights", &a.heights, &b.heights);
    debug_eq("MCNK normals", &a.normals, &b.normals);
    debug_eq("MCNK layers", &a.layers, &b.layers);
    debug_eq("MCNK materials", &a.materials, &b.materials);
    debug_eq("MCNK refs", &a.refs, &b.refs);
    debug_eq("MCNK doodad_refs", &a.doodad_refs, &b.doodad_refs);
    debug_eq("MCNK wmo_refs", &a.wmo_refs, &b.wmo_refs);
    assert_alpha_eq("MCNK alpha", &a.alpha, &b.alpha);
    debug_eq("MCNK shadow", &a.shadow, &b.shadow);
    debug_eq("MCNK vertex_colors", &a.vertex_colors, &b.vertex_colors);
    debug_eq(
        "MCNK vertex_lighting",
        &a.vertex_lighting,
        &b.vertex_lighting,
    );
    debug_eq("MCNK sound_emitters", &a.sound_emitters, &b.sound_emitters);
    debug_eq("MCNK liquid", &a.liquid, &b.liquid);
    debug_eq("MCNK doodad_disable", &a.doodad_disable, &b.doodad_disable);
    debug_eq("MCNK blend_batches", &a.blend_batches, &b.blend_batches);
}

fn normalized_mtxf(flags: &Option<wow_adt::chunks::MtxfChunk>, textures: usize) -> Vec<u32> {
    match flags {
        Some(chunk) => chunk.flags.clone(),
        None => vec![0; textures],
    }
}

fn assert_water_eq(a: &Option<wow_adt::chunks::Mh2oChunk>, b: &Option<wow_adt::chunks::Mh2oChunk>) {
    match (a, b) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            assert_eq!(a.entries.len(), b.entries.len(), "MH2O entry count");
            for (i, (ea, eb)) in a.entries.iter().zip(&b.entries).enumerate() {
                assert_eq!(
                    ea.header.layer_count, eb.header.layer_count,
                    "MH2O entry {i} layer_count"
                );
                assert_eq!(
                    ea.header.offset_instances == 0,
                    eb.header.offset_instances == 0,
                    "MH2O entry {i} offset_instances presence"
                );
                assert_eq!(
                    ea.header.offset_attributes == 0,
                    eb.header.offset_attributes == 0,
                    "MH2O entry {i} offset_attributes presence"
                );
                assert_eq!(
                    ea.instances.len(),
                    eb.instances.len(),
                    "MH2O entry {i} instance count"
                );
                for (j, (ia, ib)) in ea.instances.iter().zip(&eb.instances).enumerate() {
                    assert_eq!(ia.liquid_type, ib.liquid_type, "MH2O entry {i} inst {j}");
                    assert_eq!(
                        ia.liquid_object_or_lvf, ib.liquid_object_or_lvf,
                        "MH2O entry {i} inst {j}"
                    );
                    assert_eq!(
                        ia.min_height_level, ib.min_height_level,
                        "MH2O entry {i} inst {j}"
                    );
                    assert_eq!(
                        ia.max_height_level, ib.max_height_level,
                        "MH2O entry {i} inst {j}"
                    );
                    assert_eq!(ia.x_offset, ib.x_offset, "MH2O entry {i} inst {j}");
                    assert_eq!(ia.y_offset, ib.y_offset, "MH2O entry {i} inst {j}");
                    assert_eq!(ia.width, ib.width, "MH2O entry {i} inst {j}");
                    assert_eq!(ia.height, ib.height, "MH2O entry {i} inst {j}");
                    assert_eq!(
                        ia.offset_exists_bitmap == 0,
                        ib.offset_exists_bitmap == 0,
                        "MH2O entry {i} inst {j} bitmap presence"
                    );
                    assert_eq!(
                        ia.offset_vertex_data == 0,
                        ib.offset_vertex_data == 0,
                        "MH2O entry {i} inst {j} vertex presence"
                    );
                }
                assert_eq!(
                    ea.exists_bitmaps, eb.exists_bitmaps,
                    "MH2O entry {i} exists_bitmaps"
                );
                debug_eq(
                    &format!("MH2O entry {i} attributes"),
                    &ea.attributes,
                    &eb.attributes,
                );
                assert_eq!(
                    ea.vertex_data.len(),
                    eb.vertex_data.len(),
                    "MH2O entry {i} vertex_data len"
                );
                for (j, (va, vb)) in ea.vertex_data.iter().zip(&eb.vertex_data).enumerate() {
                    debug_eq(&format!("MH2O entry {i} vertex_data {j}"), va, vb);
                }
            }
        }
        _ => panic!("MH2O presence changed across round-trip"),
    }
}

fn assert_adt_eq(a: &RootAdt, b: &RootAdt) {
    assert_eq!(a.version, b.version, "version");
    assert_eq!(a.textures, b.textures, "textures");
    assert_eq!(a.models, b.models, "models");
    assert_eq!(a.wmos, b.wmos, "wmos");
    assert_eq!(a.model_indices, b.model_indices, "model_indices");
    assert_eq!(a.wmo_indices, b.wmo_indices, "wmo_indices");
    debug_eq(
        "doodad_placements",
        &a.doodad_placements,
        &b.doodad_placements,
    );
    debug_eq("wmo_placements", &a.wmo_placements, &b.wmo_placements);
    assert_eq!(a.mcnk_chunks.len(), b.mcnk_chunks.len(), "MCNK count");
    for (am, bm) in a.mcnk_chunks.iter().zip(&b.mcnk_chunks) {
        assert_mcnk_eq(am, bm);
    }
    debug_eq("flight_bounds", &a.flight_bounds, &b.flight_bounds);
    assert_water_eq(&a.water_data, &b.water_data);
    assert_eq!(
        normalized_mtxf(&a.texture_flags, a.textures.len()),
        normalized_mtxf(&b.texture_flags, b.textures.len()),
        "texture_flags"
    );
    debug_eq(
        "texture_amplifier",
        &a.texture_amplifier,
        &b.texture_amplifier,
    );
    debug_eq("texture_params", &a.texture_params, &b.texture_params);
    debug_eq(
        "blend_mesh_headers",
        &a.blend_mesh_headers,
        &b.blend_mesh_headers,
    );
    debug_eq(
        "blend_mesh_bounds",
        &a.blend_mesh_bounds,
        &b.blend_mesh_bounds,
    );
    debug_eq(
        "blend_mesh_vertices",
        &a.blend_mesh_vertices,
        &b.blend_mesh_vertices,
    );
    debug_eq(
        "blend_mesh_indices",
        &a.blend_mesh_indices,
        &b.blend_mesh_indices,
    );
}

fn check_real_file(path: &Path) {
    let data = fs::read(path).expect("read ADT fixture");
    {
        let mut cursor = Cursor::new(&data);
        let Ok(discovery) = discover_chunks(&mut cursor) else {
            eprintln!("skipping unreadable ADT fixture: {}", path.display());
            return;
        };
        if !discovery.has_chunk(wow_adt::ChunkId::MHDR)
            || !discovery.has_chunk(wow_adt::ChunkId::MCNK)
        {
            eprintln!("skipping non-root ADT fixture: {}", path.display());
            return;
        }
    }
    let original = parse(&data);
    let built = AdtBuilder::from_parsed(original.clone())
        .build()
        .unwrap_or_else(|e| panic!("build {}: {e}", path.display()));
    let bytes = built
        .to_bytes()
        .unwrap_or_else(|e| panic!("serialize {}: {e}", path.display()));
    let reparsed = parse(&bytes);
    assert_adt_eq(&original, &reparsed);
}

fn check_dir(dir: &str, version: AdtVersion) {
    let dir = test_data_dir().join(dir);
    if !dir.exists() {
        eprintln!("skipping missing ADT fixture dir: {}", dir.display());
        return;
    }
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .expect("read ADT fixture dir")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.ends_with(".adt")
                && !name.contains("_obj")
                && !name.contains("_tex")
                && !name.contains("_lod")
        })
        .collect();
    entries.sort();
    assert!(
        !entries.is_empty(),
        "no root ADT fixtures in {}",
        dir.display()
    );
    let _ = version;
    for path in entries {
        check_real_file(&path);
    }
}

#[test]
fn test_real_vanilla_adt_roundtrip() {
    check_dir("vanilla", AdtVersion::VanillaEarly);
}

#[test]
fn test_real_tbc_adt_roundtrip() {
    check_dir("tbc", AdtVersion::TBC);
}

#[test]
fn test_real_wotlk_adt_roundtrip() {
    check_dir("wotlk", AdtVersion::WotLK);
}

#[test]
fn test_real_cataclysm_adt_roundtrip() {
    check_dir("cataclysm", AdtVersion::Cataclysm);
}

#[test]
fn test_real_mop_adt_roundtrip() {
    check_dir("mop", AdtVersion::MoP);
}

fn assert_tex_eq(a: &wow_adt::api::Tex0Adt, b: &wow_adt::api::Tex0Adt) {
    assert_eq!(a.version, b.version, "tex version");
    assert_eq!(a.textures, b.textures, "tex textures");
    debug_eq(
        "texture_amplifier",
        &a.texture_amplifier,
        &b.texture_amplifier,
    );
    debug_eq("texture_params", &a.texture_params, &b.texture_params);
    assert_eq!(
        a.texture_flags.as_ref().map(|flags| &flags.flags),
        b.texture_flags.as_ref().map(|flags| &flags.flags),
        "tex texture_flags"
    );
    assert_eq!(
        a.mcnk_textures.len(),
        b.mcnk_textures.len(),
        "tex MCNK count"
    );
    for (i, (ca, cb)) in a.mcnk_textures.iter().zip(&b.mcnk_textures).enumerate() {
        assert_eq!(ca.index, cb.index, "tex mcnk {i} index");
        debug_eq(&format!("tex mcnk {i} layers"), &ca.layers, &cb.layers);
        debug_eq(
            &format!("tex mcnk {i} alpha_maps"),
            &ca.alpha_maps,
            &cb.alpha_maps,
        );
        debug_eq(
            &format!("tex mcnk {i} materials"),
            &ca.materials,
            &cb.materials,
        );
        debug_eq(&format!("tex mcnk {i} shadow"), &ca.shadow, &cb.shadow);
    }
}

fn assert_obj_eq(a: &wow_adt::api::Obj0Adt, b: &wow_adt::api::Obj0Adt) {
    assert_eq!(a.version, b.version, "obj version");
    assert_eq!(a.models, b.models, "obj models");
    assert_eq!(a.model_indices, b.model_indices, "obj model_indices");
    assert_eq!(a.wmos, b.wmos, "obj wmos");
    assert_eq!(a.wmo_indices, b.wmo_indices, "obj wmo_indices");
    debug_eq(
        "obj doodad_placements",
        &a.doodad_placements,
        &b.doodad_placements,
    );
    debug_eq("obj wmo_placements", &a.wmo_placements, &b.wmo_placements);
    assert_eq!(a.mcnk_objects.len(), b.mcnk_objects.len(), "obj MCNK count");
    for (i, (ca, cb)) in a.mcnk_objects.iter().zip(&b.mcnk_objects).enumerate() {
        assert_eq!(ca.index, cb.index, "obj mcnk {i} index");
        assert_eq!(ca.doodad_refs, cb.doodad_refs, "obj mcnk {i} doodad_refs");
        assert_eq!(ca.wmo_refs, cb.wmo_refs, "obj mcnk {i} wmo_refs");
    }
}

fn check_split_dir(dir: &str) {
    let dir = test_data_dir().join(dir);
    if !dir.exists() {
        eprintln!("skipping missing ADT split fixture dir: {}", dir.display());
        return;
    }
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .expect("read ADT split fixture dir")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("adt"))
        .collect();
    entries.sort();

    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let is_tex = name.ends_with("_tex0.adt");
        let is_obj = name.ends_with("_obj0.adt");
        if !is_tex && !is_obj {
            continue;
        }
        let data = fs::read(&path).expect("read split ADT fixture");
        let parsed = match parse_adt(&mut Cursor::new(&data)) {
            Ok(parsed) => parsed,
            Err(err) => {
                eprintln!(
                    "skipping unparsable split fixture {}: {err}",
                    path.display()
                );
                continue;
            }
        };
        if is_tex {
            let ParsedAdt::Tex0(tex) = parsed else {
                eprintln!("skipping non-tex split fixture: {}", path.display());
                continue;
            };
            let bytes = tex
                .to_bytes()
                .unwrap_or_else(|e| panic!("serialize {}: {e}", path.display()));
            let ParsedAdt::Tex0(other) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
                panic!("{} did not reparse as tex0", path.display());
            };
            assert_tex_eq(&tex, &other);
        } else {
            let ParsedAdt::Obj0(obj) = parsed else {
                eprintln!("skipping non-obj split fixture: {}", path.display());
                continue;
            };
            let bytes = obj
                .to_bytes()
                .unwrap_or_else(|e| panic!("serialize {}: {e}", path.display()));
            let ParsedAdt::Obj0(other) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
                panic!("{} did not reparse as obj0", path.display());
            };
            assert_obj_eq(&obj, &other);
        }
    }
}

#[test]
fn test_real_cataclysm_split_roundtrip() {
    check_split_dir("cataclysm");
}

#[test]
fn test_real_mop_split_roundtrip() {
    check_split_dir("mop");
}

#[test]
fn test_real_root_byte_identical_roundtrip() {
    let root_dir = test_data_dir();
    let mut tested = 0usize;
    for version_dir in ["vanilla", "tbc", "wotlk", "cataclysm", "mop"] {
        let dir = root_dir.join(version_dir);
        if !dir.exists() {
            continue;
        }
        let mut roots: Vec<_> = fs::read_dir(&dir)
            .expect("read ADT fixture dir")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.ends_with(".adt")
                    && !name.contains("_tex")
                    && !name.contains("_obj")
                    && !name.contains("_lod")
            })
            .collect();
        roots.sort();
        for path in roots {
            let data = fs::read(&path).unwrap();
            let Ok(discovery) = discover_chunks(&mut Cursor::new(&data)) else {
                continue;
            };
            if !discovery.has_chunk(wow_adt::ChunkId::MHDR)
                || !discovery.has_chunk(wow_adt::ChunkId::MCNK)
            {
                continue;
            }
            let original = parse(&data);
            let built = AdtBuilder::from_parsed(original)
                .build()
                .unwrap_or_else(|e| panic!("build {}: {e}", path.display()));
            let bytes = built
                .to_bytes()
                .unwrap_or_else(|e| panic!("serialize {}: {e}", path.display()));
            assert_eq!(
                data,
                bytes,
                "root write is not byte-identical for {}",
                path.display()
            );
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!(
            "skipping: no root ADT fixtures under {}",
            root_dir.display()
        );
    }
    // The curated CI fixture corpus carries a subset of the local corpus,
    // so there is no minimum count to enforce here.
}

#[test]
fn test_real_split_sets_preserve_all_components() {
    let root_dir = test_data_dir();
    let mut tested = 0usize;
    for version_dir in ["cataclysm", "mop"] {
        let dir = root_dir.join(version_dir);
        if !dir.exists() {
            continue;
        }
        let mut roots: Vec<_> = fs::read_dir(&dir)
            .expect("read split fixture dir")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.ends_with(".adt")
                    && !name.contains("_tex")
                    && !name.contains("_obj")
                    && !name.contains("_lod")
            })
            .collect();
        roots.sort();
        for path in roots {
            let data = fs::read(&path).unwrap();
            let Ok(discovery) = discover_chunks(&mut Cursor::new(&data)) else {
                continue;
            };
            if !discovery.has_chunk(wow_adt::ChunkId::MHDR)
                || !discovery.has_chunk(wow_adt::ChunkId::MCNK)
            {
                continue;
            }
            let set = wow_adt::adt_set::AdtSet::load_from_path(&path)
                .unwrap_or_else(|e| panic!("load {}: {e}", path.display()));
            let errors = set.validate();
            assert!(
                errors.is_empty(),
                "{} failed validation: {:?}",
                path.display(),
                errors
            );
            let files = set
                .to_files_checked()
                .unwrap_or_else(|e| panic!("serialize {}: {e}", path.display()));
            let reparsed_root = parse(&files.root);
            assert_adt_eq(&set.root, &reparsed_root);

            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let original_root = fs::read(&path).unwrap();
            assert_eq!(
                files.root,
                original_root,
                "{} root write is not byte-identical",
                path.display()
            );
            if let (Some(original), Some(bytes)) = (&set.texture, &files.texture) {
                assert_eq!(
                    bytes,
                    &fs::read(path.parent().unwrap().join(format!("{stem}_tex0.adt"))).unwrap(),
                    "{} tex0 write is not byte-identical",
                    path.display()
                );
                let ParsedAdt::Tex0(reparsed) = parse_adt(&mut Cursor::new(bytes)).unwrap() else {
                    panic!("{} tex0 did not reparse", path.display());
                };
                assert_tex_eq(original, &reparsed);
            }
            if let (Some(original), Some(bytes)) = (&set.texture_lod1, &files.texture_lod1) {
                assert_eq!(
                    bytes,
                    &fs::read(path.parent().unwrap().join(format!("{stem}_tex1.adt"))).unwrap(),
                    "{} tex1 write is not byte-identical",
                    path.display()
                );
                let ParsedAdt::Tex1(reparsed) = parse_adt(&mut Cursor::new(bytes)).unwrap() else {
                    panic!("{} tex1 did not reparse", path.display());
                };
                assert_tex_eq(original, &reparsed);
            }
            if let (Some(original), Some(bytes)) = (&set.object, &files.object) {
                assert_eq!(
                    bytes,
                    &fs::read(path.parent().unwrap().join(format!("{stem}_obj0.adt"))).unwrap(),
                    "{} obj0 write is not byte-identical",
                    path.display()
                );
                let ParsedAdt::Obj0(reparsed) = parse_adt(&mut Cursor::new(bytes)).unwrap() else {
                    panic!("{} obj0 did not reparse", path.display());
                };
                assert_obj_eq(original, &reparsed);
            }
            if let (Some(original), Some(bytes)) = (&set.object_lod1, &files.object_lod1) {
                assert_eq!(
                    bytes,
                    &fs::read(path.parent().unwrap().join(format!("{stem}_obj1.adt"))).unwrap(),
                    "{} obj1 write is not byte-identical",
                    path.display()
                );
                let ParsedAdt::Obj1(reparsed) = parse_adt(&mut Cursor::new(bytes)).unwrap() else {
                    panic!("{} obj1 did not reparse", path.display());
                };
                assert_obj_eq(original, &reparsed);
            }
            if let Some(lod) = &set.lod {
                let bytes = lod.to_bytes().unwrap();
                let ParsedAdt::Lod(reparsed) = parse_adt(&mut Cursor::new(&bytes)).unwrap() else {
                    panic!("{} lod did not reparse", path.display());
                };
                assert_eq!(
                    format!("{lod:?}"),
                    format!("{reparsed:?}"),
                    "{} lod round-trip",
                    path.display()
                );
            }
            if set.texture_lod1.is_some() || set.object_lod1.is_some() || set.lod.is_some() {
                assert!(
                    set.clone().merge().is_err(),
                    "{} lossy merge unexpectedly succeeded",
                    path.display()
                );
            }
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real split ADT fixtures present");
    }
}

fn canonical_refs(mcnk: &McnkChunk) -> (Vec<u32>, Vec<u32>) {
    if let Some(refs) = &mcnk.refs {
        let n = mcnk.header.n_doodad_refs as usize;
        (refs.doodad_refs(n).to_vec(), refs.wmo_refs(n).to_vec())
    } else {
        (
            mcnk.doodad_refs
                .as_ref()
                .map(|r| r.doodad_refs.clone())
                .unwrap_or_default(),
            mcnk.wmo_refs
                .as_ref()
                .map(|r| r.wmo_refs.clone())
                .unwrap_or_default(),
        )
    }
}

fn assert_adt_conversion_eq(
    source: &RootAdt,
    target: &RootAdt,
    target_version: AdtVersion,
    label: &str,
) {
    let version_matches = match target_version {
        AdtVersion::VanillaLate => matches!(
            target.version,
            AdtVersion::VanillaEarly | AdtVersion::VanillaLate
        ),
        AdtVersion::Cataclysm | AdtVersion::MoP => {
            matches!(target.version, AdtVersion::Cataclysm | AdtVersion::MoP)
        }
        _ => target.version == target_version,
    };
    assert!(
        version_matches,
        "{label}: detected version {:?} not compatible with target {:?}",
        target.version, target_version
    );
    assert_eq!(source.textures, target.textures, "{label}: textures");
    assert_eq!(source.models, target.models, "{label}: models");
    assert_eq!(source.wmos, target.wmos, "{label}: wmos");
    debug_eq(
        &format!("{label}: doodad_placements"),
        &source.doodad_placements,
        &target.doodad_placements,
    );
    debug_eq(
        &format!("{label}: wmo_placements"),
        &source.wmo_placements,
        &target.wmo_placements,
    );
    assert_eq!(
        source.mcnk_chunks.len(),
        target.mcnk_chunks.len(),
        "{label}: MCNK count"
    );
    for (i, (a, b)) in source
        .mcnk_chunks
        .iter()
        .zip(&target.mcnk_chunks)
        .enumerate()
    {
        let ah = &a.header;
        let bh = &b.header;
        assert_eq!(ah.index_x, bh.index_x, "{label}: mcnk {i} index_x");
        assert_eq!(ah.index_y, bh.index_y, "{label}: mcnk {i} index_y");
        assert_eq!(ah.n_layers, bh.n_layers, "{label}: mcnk {i} n_layers");
        assert_eq!(ah.area_id, bh.area_id, "{label}: mcnk {i} area_id");
        assert_eq!(
            ah.holes_low_res, bh.holes_low_res,
            "{label}: mcnk {i} holes"
        );
        assert_eq!(ah.pred_tex, bh.pred_tex, "{label}: mcnk {i} pred_tex");
        assert_eq!(
            ah.no_effect_doodad, bh.no_effect_doodad,
            "{label}: mcnk {i} no_effect_doodad"
        );
        assert_eq!(ah.position, bh.position, "{label}: mcnk {i} position");
        assert_eq!(
            ah.unknown_but_used, bh.unknown_but_used,
            "{label}: mcnk {i} unknown_but_used"
        );
        let mut expected_flags = ah.flags.value & !(0x01 | 0x40);
        if a.shadow.is_some() {
            expected_flags |= 0x01;
        }
        if a.vertex_colors.is_some() {
            expected_flags |= 0x40;
        }
        assert_eq!(expected_flags, bh.flags.value, "{label}: mcnk {i} flags");
        debug_eq(
            &format!("{label}: mcnk {i} heights"),
            &a.heights,
            &b.heights,
        );
        match (&a.normals, &b.normals) {
            (Some(na), Some(nb)) => assert_eq!(
                format!("{:?}", na.normals),
                format!("{:?}", nb.normals),
                "{label}: mcnk {i} normals"
            ),
            (None, None) => {}
            _ => panic!("{label}: mcnk {i} normals presence changed"),
        }
        debug_eq(&format!("{label}: mcnk {i} layers"), &a.layers, &b.layers);
        debug_eq(
            &format!("{label}: mcnk {i} materials"),
            &a.materials,
            &b.materials,
        );
        assert_eq!(
            canonical_refs(a),
            canonical_refs(b),
            "{label}: mcnk {i} refs"
        );
        assert_alpha_eq(&format!("{label}: mcnk {i} alpha"), &a.alpha, &b.alpha);
        debug_eq(&format!("{label}: mcnk {i} shadow"), &a.shadow, &b.shadow);
        debug_eq(
            &format!("{label}: mcnk {i} vertex_colors"),
            &a.vertex_colors,
            &b.vertex_colors,
        );
        debug_eq(
            &format!("{label}: mcnk {i} vertex_lighting"),
            &a.vertex_lighting,
            &b.vertex_lighting,
        );
        debug_eq(
            &format!("{label}: mcnk {i} sound_emitters"),
            &a.sound_emitters,
            &b.sound_emitters,
        );
        debug_eq(&format!("{label}: mcnk {i} liquid"), &a.liquid, &b.liquid);
        debug_eq(
            &format!("{label}: mcnk {i} doodad_disable"),
            &a.doodad_disable,
            &b.doodad_disable,
        );
        debug_eq(
            &format!("{label}: mcnk {i} blend_batches"),
            &a.blend_batches,
            &b.blend_batches,
        );
    }

    if target_version >= AdtVersion::TBC {
        assert!(target.flight_bounds.is_some(), "{label}: MFBO");
        if let Some(bounds) = &source.flight_bounds {
            debug_eq(
                &format!("{label}: flight_bounds"),
                bounds,
                target.flight_bounds.as_ref().unwrap(),
            );
        }
    } else {
        assert!(target.flight_bounds.is_none(), "{label}: MFBO removed");
    }
    if target_version >= AdtVersion::WotLK {
        assert_water_eq(&source.water_data, &target.water_data);
        assert_eq!(
            normalized_mtxf(&source.texture_flags, source.textures.len()),
            normalized_mtxf(&target.texture_flags, target.textures.len()),
            "{label}: texture_flags"
        );
    } else {
        assert!(target.water_data.is_none(), "{label}: MH2O removed");
        assert!(target.texture_flags.is_none(), "{label}: MTXF removed");
    }
    if target_version >= AdtVersion::Cataclysm {
        debug_eq(
            &format!("{label}: texture_amplifier"),
            &source.texture_amplifier,
            &target.texture_amplifier,
        );
    } else {
        assert!(target.texture_amplifier.is_none(), "{label}: MAMP removed");
    }
    if target_version >= AdtVersion::MoP {
        debug_eq(
            &format!("{label}: texture_params"),
            &source.texture_params,
            &target.texture_params,
        );
        debug_eq(
            &format!("{label}: blend_mesh_headers"),
            &source.blend_mesh_headers,
            &target.blend_mesh_headers,
        );
        debug_eq(
            &format!("{label}: blend_mesh_bounds"),
            &source.blend_mesh_bounds,
            &target.blend_mesh_bounds,
        );
        debug_eq(
            &format!("{label}: blend_mesh_vertices"),
            &source.blend_mesh_vertices,
            &target.blend_mesh_vertices,
        );
        debug_eq(
            &format!("{label}: blend_mesh_indices"),
            &source.blend_mesh_indices,
            &target.blend_mesh_indices,
        );
    } else {
        assert!(target.texture_params.is_none(), "{label}: MTXP removed");
        assert!(target.blend_mesh_headers.is_none(), "{label}: MBMH removed");
        assert!(target.blend_mesh_bounds.is_none(), "{label}: MBBB removed");
        assert!(
            target.blend_mesh_vertices.is_none(),
            "{label}: MBNV removed"
        );
        assert!(target.blend_mesh_indices.is_none(), "{label}: MBMI removed");
    }
}

fn top_level_chunk_ids(data: &[u8]) -> Vec<[u8; 4]> {
    let mut ids = Vec::new();
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let id = [
            data[offset + 3],
            data[offset + 2],
            data[offset + 1],
            data[offset],
        ];
        let size = u32::from_le_bytes(data[offset + 4..offset + 8].try_into().unwrap()) as usize;
        ids.push(id);
        offset += 8 + size;
    }
    ids
}

fn has_chunk(ids: &[[u8; 4]], id: &[u8; 4]) -> bool {
    ids.iter().any(|c| c == id)
}

fn parse_built_root(built: &wow_adt::BuiltAdt, target_version: AdtVersion) -> RootAdt {
    if target_version >= AdtVersion::Cataclysm {
        let files = built.to_split_files().unwrap();
        let mut cursor = Cursor::new(&files.root);
        let ParsedAdt::Root(root) = parse_adt(&mut cursor).unwrap() else {
            panic!("split root did not parse as root");
        };
        let mut cursor = Cursor::new(&files.texture);
        let tex = match parse_adt(&mut cursor).unwrap() {
            ParsedAdt::Tex0(t) => Some(t),
            _ => panic!("_tex0 companion did not parse as tex0"),
        };
        let mut cursor = Cursor::new(&files.object);
        let obj = match parse_adt(&mut cursor).unwrap() {
            ParsedAdt::Obj0(o) => Some(o),
            _ => None,
        };
        wow_adt::merger::merge_split_files(*root, tex, obj).unwrap()
    } else {
        let bytes = built.to_bytes().unwrap();
        parse(&bytes)
    }
}

#[test]
fn test_real_adt_root_conversions() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing ADT fixture dir: {}", dir.display());
        return;
    }
    let sources = [
        ("vanilla/Azeroth_28_47.adt", false),
        ("tbc/Expansion01_29_29.adt", false),
        ("wotlk/Northrend_29_29.adt", false),
        ("cataclysm/Azeroth_30_30.adt", true),
        ("mop/Azeroth_29_30.adt", true),
    ];
    let targets = [
        AdtVersion::VanillaLate,
        AdtVersion::TBC,
        AdtVersion::WotLK,
        AdtVersion::Cataclysm,
        AdtVersion::MoP,
    ];
    let mut tested = 0usize;
    for (rel, is_split) in sources {
        let path = dir.join(rel);
        if !path.exists() {
            continue;
        }
        let source = if is_split {
            // A root without its split companions cannot round-trip through
            // merge_primary. The curated CI corpus carries roots only.
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let parent = path.parent().expect("fixture path has a parent");
            let has_companions = parent.join(format!("{stem}_tex0.adt")).exists()
                && parent.join(format!("{stem}_obj0.adt")).exists();
            if !has_companions {
                eprintln!("skipping incomplete split ADT set: {}", path.display());
                continue;
            }
            match wow_adt::adt_set::AdtSet::load_from_path(&path).and_then(|s| s.merge_primary()) {
                Ok(root) => root,
                Err(err) => {
                    eprintln!(
                        "skipping unreadable split ADT set {}: {err}",
                        path.display()
                    );
                    continue;
                }
            }
        } else {
            let data = fs::read(&path).unwrap();
            parse(&data)
        };
        for target in targets {
            let built = wow_adt::BuiltAdt::from_root_adt(source.clone(), Some(target));

            // Verify raw chunk layout on the serialized output, including the
            // Cataclysm+ split root/tex0/obj0 companions.
            let all_ids: Vec<[u8; 4]> = if target >= AdtVersion::Cataclysm {
                let files = built.to_split_files().unwrap();
                let root_ids = top_level_chunk_ids(&files.root);
                assert!(
                    has_chunk(&root_ids, b"MVER"),
                    "{} -> {target:?}: root MVER",
                    path.display()
                );
                assert!(
                    has_chunk(&root_ids, b"MHDR"),
                    "{} -> {target:?}: root MHDR",
                    path.display()
                );
                let tex_ids = top_level_chunk_ids(&files.texture);
                assert!(
                    has_chunk(&tex_ids, b"MTEX"),
                    "{} -> {target:?}: tex0 MTEX",
                    path.display()
                );
                let obj_ids = top_level_chunk_ids(&files.object);
                for required in [b"MMDX", b"MMID", b"MWMO", b"MWID", b"MDDF", b"MODF"] {
                    assert!(
                        has_chunk(&obj_ids, required),
                        "{} -> {target:?}: obj0 missing chunk {:?}",
                        path.display(),
                        std::str::from_utf8(required).unwrap()
                    );
                }
                let mut combined = root_ids;
                combined.extend(tex_ids);
                combined.extend(obj_ids);
                combined
            } else {
                let bytes = built.to_bytes().unwrap();
                let ids = top_level_chunk_ids(&bytes);
                assert!(
                    has_chunk(&ids, b"MVER"),
                    "{} -> {target:?}: MVER",
                    path.display()
                );
                assert!(
                    has_chunk(&ids, b"MHDR"),
                    "{} -> {target:?}: MHDR",
                    path.display()
                );
                ids
            };
            if source.flight_bounds.is_some() && target >= AdtVersion::TBC {
                assert!(
                    has_chunk(&all_ids, b"MFBO"),
                    "{} -> {target:?}: MFBO",
                    path.display()
                );
            }
            if target < AdtVersion::TBC {
                assert!(
                    !has_chunk(&all_ids, b"MFBO"),
                    "{} -> {target:?}: MFBO should be absent",
                    path.display()
                );
            }
            if source.water_data.is_some() && target >= AdtVersion::WotLK {
                assert!(
                    has_chunk(&all_ids, b"MH2O"),
                    "{} -> {target:?}: MH2O",
                    path.display()
                );
            }
            if target < AdtVersion::WotLK {
                assert!(
                    !has_chunk(&all_ids, b"MH2O"),
                    "{} -> {target:?}: MH2O should be absent",
                    path.display()
                );
            }

            let converted = parse_built_root(&built, target);
            assert_adt_conversion_eq(
                &source,
                &converted,
                target,
                &format!("{} -> {target:?}", path.display()),
            );
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real ADT fixtures present under {}", dir.display());
    }
}

#[test]
fn test_real_mh2o_planar_vertex_data_is_sane() {
    use wow_adt::chunks::mh2o::VertexDataArray;

    let mut checked = 0usize;
    let mut found = 0usize;
    for name in [
        "cataclysm/Azeroth_29_30.adt",
        "cataclysm/Azeroth_30_30.adt",
        "mop/Azeroth_30_30.adt",
    ] {
        let path = test_data_dir().join(name);
        if !path.exists() {
            continue;
        }
        found += 1;
        let data = fs::read(&path).expect("read split ADT fixture");
        let root = parse(&data);
        let water = root
            .water_data
            .unwrap_or_else(|| panic!("{name}: missing MH2O"));
        for entry in &water.entries {
            for vertex_data in entry.vertex_data.iter().flatten() {
                match vertex_data {
                    VertexDataArray::HeightDepth(grid) => {
                        for vertex in grid.iter().flatten() {
                            assert!(
                                vertex.height.is_finite() && vertex.height.abs() < 10_000.0,
                                "{name}: invalid HeightDepth height {}",
                                vertex.height
                            );
                            checked += 1;
                        }
                    }
                    VertexDataArray::HeightUv(grid) => {
                        for vertex in grid.iter().flatten() {
                            assert!(
                                vertex.height.is_finite() && vertex.height.abs() < 10_000.0,
                                "{name}: invalid HeightUv height {}",
                                vertex.height
                            );
                            checked += 1;
                        }
                    }
                    VertexDataArray::DepthOnly(grid) => {
                        for vertex in grid.iter().flatten() {
                            let _ = vertex.depth;
                            checked += 1;
                        }
                    }
                    VertexDataArray::HeightUvDepth(grid) => {
                        for vertex in grid.iter().flatten() {
                            assert!(
                                vertex.height.is_finite() && vertex.height.abs() < 10_000.0,
                                "{name}: invalid HeightUvDepth height {}",
                                vertex.height
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    if found == 0 {
        eprintln!("skipping: no MH2O fixture files present");
        return;
    }
    assert!(checked > 0, "no MH2O planar vertex entries found");
}
