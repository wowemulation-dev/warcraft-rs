//! Real-file round-trip verification for WDT files.
//!
//! The fixture files are not committed (see `.gitignore`). When present, this
//! test parses each real file, writes it back, parses the output, and compares
//! all chunks.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_wdt::version::WowVersion;
use wow_wdt::{WdtReader, WdtWriter};

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
}

fn parse(data: &[u8], version: WowVersion) -> wow_wdt::WdtFile {
    let mut reader = WdtReader::new(Cursor::new(data), version);
    reader.read().expect("parse WDT")
}

fn write(file: &wow_wdt::WdtFile) -> Vec<u8> {
    let mut output = Vec::new();
    WdtWriter::new(&mut output).write(file).expect("write WDT");
    let mut checked = Vec::new();
    WdtWriter::new(&mut checked)
        .write_checked(file)
        .expect("checked write WDT");
    assert_eq!(checked, output, "checked WDT write changed bytes");
    output
}

fn assert_roundtrip(original: &wow_wdt::WdtFile, reparsed: &wow_wdt::WdtFile) {
    assert_eq!(original.mver, reparsed.mver);
    assert_eq!(original.mphd, reparsed.mphd);
    assert_eq!(original.main, reparsed.main);
    assert_eq!(original.maid, reparsed.maid);
    assert_eq!(original.mai2, reparsed.mai2);
    assert_eq!(original.mwmo, reparsed.mwmo);
    assert_eq!(original.modf, reparsed.modf);
}

fn check_path(path: &Path, version: WowVersion) {
    let data = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let file = parse(&data, version);
    let written = write(&file);
    assert_eq!(
        written,
        data,
        "WDT write not byte-identical for {}",
        path.display()
    );
    let reparsed = parse(&written, version);
    assert_roundtrip(&file, &reparsed);
}

fn check_real_file(relative: &str, version: WowVersion) {
    let path = test_data_dir().join(relative);
    if !Path::new(&path).exists() {
        eprintln!("skipping missing WDT fixture: {}", path.display());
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

fn infer_version(path: &Path) -> Option<WowVersion> {
    for component in path.components() {
        let name = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        match name.as_str() {
            "vanilla" => return Some(WowVersion::Classic),
            "tbc" => return Some(WowVersion::TBC),
            "wotlk" => return Some(WowVersion::WotLK),
            "cata" | "cataclysm" => return Some(WowVersion::Cataclysm),
            "mop" => return Some(WowVersion::MoP),
            _ => {}
        }
    }
    None
}

#[test]
fn test_real_vanilla_wdt_roundtrip() {
    check_real_file("vanilla/Azeroth.wdt", WowVersion::Classic);
}

#[test]
fn test_real_tbc_wdt_roundtrip() {
    check_real_file("tbc/Expansion01.wdt", WowVersion::TBC);
}

#[test]
fn test_real_wotlk_wdt_roundtrip() {
    check_real_file("wotlk/Northrend.wdt", WowVersion::WotLK);
}

#[test]
fn test_real_cataclysm_wdt_roundtrip() {
    check_real_file("cataclysm/Azeroth.wdt", WowVersion::Cataclysm);
}

#[test]
fn test_real_mop_wdt_roundtrip() {
    check_real_file("mop/Azeroth.wdt", WowVersion::MoP);
}

#[test]
#[ignore = "requires extracted WDT corpus (WOW_WDT_CORPUS or /tmp/opencode/mapsweep/extracted)"]
fn test_real_wdt_corpus_roundtrip() {
    let dirs = corpus_dirs("WOW_WDT_CORPUS", "/tmp/opencode/mapsweep/extracted");
    if dirs.is_empty() {
        eprintln!("skipping WDT corpus test: no corpus directories found");
        return;
    }
    let mut files = Vec::new();
    for dir in &dirs {
        collect_files(dir, "wdt", &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no WDT files found in corpus");
    for path in &files {
        let version = infer_version(path)
            .unwrap_or_else(|| panic!("cannot infer WDT version for {}", path.display()));
        check_path(path, version);
    }
    eprintln!(
        "WDT corpus round-trip: {} files across {} director{} passed",
        files.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}
