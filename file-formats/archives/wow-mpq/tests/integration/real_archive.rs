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

fn read_rebuildable(path: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut archive = Archive::open(path).expect("open archive");
    let entries = archive.list().expect("list archive");
    let mut files = BTreeMap::new();
    for entry in entries {
        let lower = entry.name.to_ascii_lowercase();
        if entry.is_patch_file()
            || lower == "signaturefile"
            || lower == "(signature)"
            || lower == "(signaturefile)"
        {
            continue;
        }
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

#[test]
#[ignore = "requires real MPQ corpus list (WOW_MPQ_CORPUS or /tmp/opencode/mpqsweep_rebuild.txt)"]
fn test_real_mpq_corpus_rebuild() {
    let list_path = std::env::var_os("WOW_MPQ_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/opencode/mpqsweep_rebuild.txt"));
    if !list_path.exists() {
        eprintln!(
            "skipping MPQ corpus test: missing list {}",
            list_path.display()
        );
        return;
    }
    let listing = std::fs::read_to_string(&list_path).expect("read MPQ corpus list");
    let mut checked = 0usize;
    for line in listing.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, path) = line
            .split_once('|')
            .unwrap_or_else(|| panic!("invalid MPQ corpus line: {line}"));
        let source_path = PathBuf::from(path);
        if !source_path.exists() {
            eprintln!(
                "skipping missing MPQ archive {name}: {}",
                source_path.display()
            );
            continue;
        }
        let expected = read_rebuildable(&source_path);
        let temp = tempfile::tempdir().expect("tempdir");

        let rebuilt_path = temp.path().join(format!("{name}-preserve.mpq"));
        let summary = rebuild_archive(
            &source_path,
            &rebuilt_path,
            RebuildOptions {
                verify: true,
                ..Default::default()
            },
            None,
        )
        .unwrap_or_else(|e| panic!("rebuild {name} preserve: {e}"));
        assert!(summary.verified, "{name}: verify preserve");
        assert_same_contents(&expected, &read_rebuildable(&rebuilt_path));

        let upgraded_path = temp.path().join(format!("{name}-v4.mpq"));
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
        .unwrap_or_else(|e| panic!("rebuild {name} v4: {e}"));
        assert!(summary.verified, "{name}: verify v4");
        assert_same_contents(&expected, &read_rebuildable(&upgraded_path));
        checked += 1;
    }
    assert!(
        checked > 0,
        "no MPQ archives checked from {}",
        list_path.display()
    );
    eprintln!("MPQ corpus rebuild: {checked} archives passed preserve and V4 upgrades");
}
