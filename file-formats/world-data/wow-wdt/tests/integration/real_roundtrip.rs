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
    output
}

fn assert_roundtrip(original: &wow_wdt::WdtFile, reparsed: &wow_wdt::WdtFile) {
    assert_eq!(original.mver, reparsed.mver);
    assert_eq!(original.mphd, reparsed.mphd);
    assert_eq!(original.main, reparsed.main);
    assert_eq!(original.maid, reparsed.maid);
    assert_eq!(original.mwmo, reparsed.mwmo);
    assert_eq!(original.modf, reparsed.modf);
}

fn check_real_file(relative: &str, version: WowVersion) {
    let path = test_data_dir().join(relative);
    if !Path::new(&path).exists() {
        eprintln!("skipping missing WDT fixture: {}", path.display());
        return;
    }

    let data = fs::read(&path).expect("read WDT fixture");
    let file = parse(&data, version);
    let written = write(&file);
    let reparsed = parse(&written, version);
    assert_roundtrip(&file, &reparsed);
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
