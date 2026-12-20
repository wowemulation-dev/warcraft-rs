//! Real-file round-trip verification for WDL files.
//!
//! The fixture files are not committed (see `.gitignore`). When present, this
//! test parses each real file, writes it back, parses the output, and compares
//! all semantic fields.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_wdl::parser::WdlParser;
use wow_wdl::types::{HeightMapTile, HolesData, WdlFile};
use wow_wdl::version::WdlVersion;

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
}

fn parse(data: &[u8], version: WdlVersion) -> WdlFile {
    let parser = WdlParser::with_version(version);
    let mut cursor = Cursor::new(data);
    parser.parse(&mut cursor).expect("parse WDL")
}

fn write(file: &WdlFile, version: WdlVersion) -> Vec<u8> {
    let parser = WdlParser::with_version(version);
    let mut output = Vec::new();
    let mut cursor = Cursor::new(&mut output);
    parser.write(&mut cursor, file).expect("write WDL");
    let checked = parser.to_bytes_checked(file).expect("checked write WDL");
    assert_eq!(checked, output, "checked WDL write changed bytes");
    output
}

fn assert_heightmaps_eq(a: &HeightMapTile, b: &HeightMapTile) {
    assert_eq!(a.outer_values, b.outer_values);
    assert_eq!(a.inner_values, b.inner_values);
}

fn assert_holes_eq(a: &HolesData, b: &HolesData) {
    assert_eq!(a.hole_masks, b.hole_masks);
}

fn assert_roundtrip(file: &WdlFile, reparsed: &WdlFile) {
    assert_eq!(file.version, reparsed.version);
    assert_eq!(file.version_number, reparsed.version_number);
    assert_eq!(file.map_tile_offsets, reparsed.map_tile_offsets);
    assert_eq!(file.wmo_filenames, reparsed.wmo_filenames);
    assert_eq!(file.wmo_indices, reparsed.wmo_indices);
    assert_eq!(file.wmo_placements.len(), reparsed.wmo_placements.len());
    for (a, b) in file.wmo_placements.iter().zip(&reparsed.wmo_placements) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.wmo_id, b.wmo_id);
        assert_eq!(a.position, b.position);
        assert_eq!(a.rotation, b.rotation);
        assert_eq!(a.bounds, b.bounds);
        assert_eq!(a.flags, b.flags);
        assert_eq!(a.doodad_set, b.doodad_set);
        assert_eq!(a.name_set, b.name_set);
        assert_eq!(a.padding, b.padding);
    }
    assert_eq!(file.heightmap_tiles.len(), reparsed.heightmap_tiles.len());
    for (key, hm) in &file.heightmap_tiles {
        let other = reparsed
            .heightmap_tiles
            .get(key)
            .unwrap_or_else(|| panic!("missing heightmap tile {key:?}"));
        assert_heightmaps_eq(hm, other);
    }
    assert_eq!(file.holes_data.len(), reparsed.holes_data.len());
    for (key, holes) in &file.holes_data {
        let other = reparsed
            .holes_data
            .get(key)
            .unwrap_or_else(|| panic!("missing holes tile {key:?}"));
        assert_holes_eq(holes, other);
    }
}

fn check_path(path: &Path, version: WdlVersion) {
    let data = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let file = parse(&data, version);
    let written = write(&file, version);
    assert_eq!(
        written,
        data,
        "WDL write not byte-identical for {}",
        path.display()
    );
    let reparsed = parse(&written, version);
    assert_roundtrip(&file, &reparsed);
}

fn check_real_file(relative: &str, version: WdlVersion) {
    let path = test_data_dir().join(relative);
    if !Path::new(&path).exists() {
        eprintln!("skipping missing WDL fixture: {}", path.display());
        return;
    }
    check_path(&path, version);
}

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, ext, out);
        } else if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case(ext))
        {
            out.push(path);
        }
    }
}

fn corpus_dirs(env_name: &str, default: &str) -> Vec<PathBuf> {
    if let Some(value) = std::env::var_os(env_name) {
        return std::env::split_paths(&value)
            .filter(|path| path.is_dir())
            .collect();
    }
    let path = PathBuf::from(default);
    path.is_dir().then_some(path).into_iter().collect()
}

fn infer_version(path: &Path) -> Option<WdlVersion> {
    for component in path.components() {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        match name.as_str() {
            "vanilla" => return Some(WdlVersion::Vanilla),
            "tbc" => return Some(WdlVersion::Tbc),
            "wotlk" => return Some(WdlVersion::Wotlk),
            "cata" | "cataclysm" => return Some(WdlVersion::Cataclysm),
            "mop" => return Some(WdlVersion::Mop),
            _ => {}
        }
    }
    None
}

#[test]
fn test_real_vanilla_wdl_roundtrip() {
    check_real_file("vanilla/Azeroth.wdl", WdlVersion::Vanilla);
}

#[test]
fn test_real_vanilla_wdl_auto_detects_version() {
    let path = test_data_dir().join("vanilla/Azeroth.wdl");
    if !Path::new(&path).exists() {
        eprintln!("skipping missing WDL fixture: {}", path.display());
        return;
    }
    let data = fs::read(&path).expect("read WDL fixture");
    let mut cursor = Cursor::new(&data);
    let file = WdlParser::new().parse(&mut cursor).expect("parse WDL");
    assert_eq!(file.version, WdlVersion::Vanilla);
}

#[test]
fn test_real_tbc_wdl_roundtrip() {
    check_real_file("tbc/Expansion01.wdl", WdlVersion::Tbc);
}

#[test]
fn test_real_wotlk_wdl_roundtrip() {
    check_real_file("wotlk/Northrend.wdl", WdlVersion::Wotlk);
}

#[test]
fn test_real_cataclysm_wdl_roundtrip() {
    check_real_file("cataclysm/Azeroth.wdl", WdlVersion::Cataclysm);
}

#[test]
fn test_real_mop_wdl_roundtrip() {
    check_real_file("mop/Azeroth.wdl", WdlVersion::Mop);
}

fn assert_conversion(source: &WdlFile, converted: &WdlFile, target: WdlVersion, label: &str) {
    assert_eq!(converted.version, target, "{label}: version");
    assert_eq!(
        source.heightmap_tiles.len(),
        converted.heightmap_tiles.len(),
        "{label}: heightmap tile count"
    );
    for (key, hm) in &source.heightmap_tiles {
        let other = converted
            .heightmap_tiles
            .get(key)
            .unwrap_or_else(|| panic!("{label}: missing heightmap {key:?}"));
        assert_heightmaps_eq(hm, other);
    }
    assert_eq!(
        source.wmo_filenames, converted.wmo_filenames,
        "{label}: wmo names"
    );
    assert_eq!(
        source.wmo_indices, converted.wmo_indices,
        "{label}: wmo indices"
    );
    assert_eq!(
        source.wmo_placements.len(),
        converted.wmo_placements.len(),
        "{label}: wmo placement count"
    );
    for (a, b) in source.wmo_placements.iter().zip(&converted.wmo_placements) {
        assert_eq!(a.id, b.id, "{label}: placement id");
        assert_eq!(a.wmo_id, b.wmo_id, "{label}: placement wmo_id");
        assert_eq!(a.position, b.position, "{label}: placement position");
        assert_eq!(a.rotation, b.rotation, "{label}: placement rotation");
    }
    if target.has_maho_chunk() {
        for (key, holes) in &source.holes_data {
            let other = converted
                .holes_data
                .get(key)
                .unwrap_or_else(|| panic!("{label}: missing holes {key:?}"));
            assert_holes_eq(holes, other);
        }
    } else {
        assert!(
            converted.holes_data.is_empty(),
            "{label}: holes should be dropped for target without MAHO"
        );
    }
    assert_eq!(
        source.m2_placements.len(),
        converted.m2_placements.len(),
        "{label}: m2 placements"
    );
    assert_eq!(
        source.wmo_legion_placements.len(),
        converted.wmo_legion_placements.len(),
        "{label}: legion wmo placements"
    );
}

#[test]
fn test_real_wdl_conversions() {
    use wow_wdl::conversion::convert_wdl_file;

    let dir = test_data_dir();
    let sources = [
        ("vanilla/Azeroth.wdl", WdlVersion::Vanilla),
        ("tbc/Expansion01.wdl", WdlVersion::Tbc),
        ("wotlk/Northrend.wdl", WdlVersion::Wotlk),
        ("cataclysm/Azeroth.wdl", WdlVersion::Cataclysm),
        ("mop/Azeroth.wdl", WdlVersion::Mop),
    ];
    let targets = [
        WdlVersion::Vanilla,
        WdlVersion::Tbc,
        WdlVersion::Wotlk,
        WdlVersion::Cataclysm,
        WdlVersion::Mop,
    ];
    let mut tested = 0usize;
    for (relative, source_version) in sources {
        let path = dir.join(relative);
        if !path.exists() {
            continue;
        }
        let data = fs::read(&path).expect("read WDL fixture");
        let source = parse(&data, source_version);
        for target in targets {
            let converted = convert_wdl_file(&source, target)
                .unwrap_or_else(|e| panic!("{} -> {target:?}: {e}", path.display()));
            assert_conversion(
                &source,
                &converted,
                target,
                &format!("{} -> {target:?}", path.display()),
            );
            let bytes = write(&converted, target);
            let reparsed = parse(&bytes, target);
            assert_conversion(
                &source,
                &reparsed,
                target,
                &format!("{} written -> {target:?}", path.display()),
            );
            wow_wdl::validation::validate_wdl_file(&reparsed).unwrap();
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real WDL fixtures present under {}", dir.display());
    }
}

#[test]
#[ignore = "requires extracted WDL corpus (WOW_WDL_CORPUS or /tmp/opencode/mapsweep/extracted)"]
fn test_real_wdl_corpus_roundtrip() {
    let dirs = corpus_dirs("WOW_WDL_CORPUS", "/tmp/opencode/mapsweep/extracted");
    if dirs.is_empty() {
        eprintln!("skipping WDL corpus test: no corpus directories found");
        return;
    }
    let mut files = Vec::new();
    for dir in &dirs {
        collect_files(dir, "wdl", &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no WDL files found in corpus");
    for path in &files {
        let version = infer_version(path)
            .unwrap_or_else(|| panic!("cannot infer WDL version for {}", path.display()));
        check_path(path, version);
    }
    eprintln!(
        "WDL corpus round-trip: {} files across {} director{} passed",
        files.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}
