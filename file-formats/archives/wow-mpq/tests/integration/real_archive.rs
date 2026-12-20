//! Real-archive rebuild and format-upgrade verification.
//!
//! Uses an extracted vanilla `dbc.MPQ` fixture when present. The fixture is
//! ignored by git; the test skips cleanly when it is missing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use wow_mpq::{Archive, FormatVersion, RebuildOptions, rebuild_archive};

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join("vanilla")
        .join("dbc.MPQ")
}

fn read_all(path: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut archive = Archive::open(path).expect("open archive");
    let entries = archive.list().expect("list archive");
    let mut files = BTreeMap::new();
    for entry in entries {
        let data = archive
            .read_file(&entry.name)
            .unwrap_or_else(|e| panic!("read {}: {e}", entry.name));
        assert_eq!(data.len() as u64, entry.size, "size for {}", entry.name);
        files.insert(entry.name, data);
    }
    files
}

fn assert_same_contents(expected: &BTreeMap<String, Vec<u8>>, actual: &BTreeMap<String, Vec<u8>>) {
    assert_eq!(expected.len(), actual.len(), "file count");
    for (name, expected_data) in expected {
        let actual_data = actual
            .get(name)
            .unwrap_or_else(|| panic!("missing file in rebuilt archive: {name}"));
        assert_eq!(expected_data, actual_data, "content mismatch for {name}");
    }
}

#[test]
fn test_real_mpq_rebuild_and_v4_upgrade() {
    let source_path = fixture_path();
    if !source_path.exists() {
        eprintln!("skipping missing MPQ fixture: {}", source_path.display());
        return;
    }

    let source = read_all(&source_path);
    assert!(!source.is_empty());

    let temp = tempfile::tempdir().expect("tempdir");

    // 1:1 rebuild preserving V1 format and all file contents.
    let rebuilt_path = temp.path().join("rebuilt.mpq");
    let summary = rebuild_archive(
        &source_path,
        &rebuilt_path,
        RebuildOptions {
            verify: true,
            ..Default::default()
        },
        None,
    )
    .expect("rebuild archive");
    assert!(summary.verified);
    assert_eq!(summary.target_format, FormatVersion::V1);
    let rebuilt = read_all(&rebuilt_path);
    assert_same_contents(&source, &rebuilt);

    // Format upgrade to V4 with HET/BET tables.
    let upgraded_path = temp.path().join("upgraded.mpq");
    let summary = rebuild_archive(
        &source_path,
        &upgraded_path,
        RebuildOptions {
            target_format: Some(FormatVersion::V4),
            verify: true,
            ..Default::default()
        },
        None,
    )
    .expect("upgrade archive to V4");
    assert!(summary.verified);
    assert_eq!(summary.target_format, FormatVersion::V4);

    let upgraded = Archive::open(&upgraded_path).expect("open upgraded archive");
    assert_eq!(upgraded.header().format_version, FormatVersion::V4);
    let upgraded_files = read_all(&upgraded_path);
    assert_same_contents(&source, &upgraded_files);
}
