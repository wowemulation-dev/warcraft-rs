//! CLI validation tests covering the extended validator commands.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_warcraft-rs"))
}

fn fixture(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(relative)
}

fn run(args: &[&str]) -> Output {
    bin().args(args).output().expect("run warcraft-rs")
}

fn run_owned(args: &[String]) -> Output {
    bin().args(args).output().expect("run warcraft-rs")
}

#[test]
fn test_validate_wmo_reports_chunks() {
    let path = fixture(
        "file-formats/graphics/wow-wmo/tests/data/wotlk/World/wmo/Northrend/Battleground/ND_BG_Wall01D.wmo",
    );
    if !path.exists() {
        eprintln!("skipping missing WMO fixture: {}", path.display());
        return;
    }
    let out = run(&["wmo", "validate", path.to_str().unwrap(), "--detailed"]);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Chunk Layout:"), "{stdout}");
    assert!(stdout.contains("MOHD"), "{stdout}");
}

#[test]
fn test_validate_adt_strict_split_companions() {
    let source_dir = fixture("file-formats/world-data/wow-adt/tests/data/cataclysm");
    let root_src = source_dir.join("Azeroth_30_30.adt");
    let tex_src = source_dir.join("Azeroth_30_30_tex0.adt");
    let obj_src = source_dir.join("Azeroth_30_30_obj0.adt");
    if !root_src.exists() || !tex_src.exists() || !obj_src.exists() {
        eprintln!(
            "skipping missing split ADT fixtures in {}",
            source_dir.display()
        );
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Azeroth_30_30.adt");
    fs::copy(&root_src, &root).unwrap();

    // A split root without its companions must fail strict validation.
    let out = run(&[
        "adt",
        "validate",
        root.to_str().unwrap(),
        "--level",
        "strict",
    ]);
    assert!(
        !out.status.success(),
        "expected missing split companions to fail: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    fs::copy(&tex_src, temp.path().join("Azeroth_30_30_tex0.adt")).unwrap();
    fs::copy(&obj_src, temp.path().join("Azeroth_30_30_obj0.adt")).unwrap();
    let out = run(&[
        "adt",
        "validate",
        root.to_str().unwrap(),
        "--level",
        "strict",
    ]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Split set: root + 2 companion(s)"));
}

#[test]
fn test_validate_m2_loads_external_skins() {
    let source_dir = fixture("file-formats/graphics/wow-m2/tests/data/wotlk");
    let m2_src = source_dir.join("BrokenMale.m2");
    let skin0 = source_dir.join("BrokenMale00.skin");
    let skin1 = source_dir.join("BrokenMale01.skin");
    if !m2_src.exists() || !skin0.exists() || !skin1.exists() {
        eprintln!(
            "skipping missing M2 skin fixtures in {}",
            source_dir.display()
        );
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let m2 = temp.path().join("BrokenMale.m2");
    fs::copy(&m2_src, &m2).unwrap();

    let out = run(&["m2", "validate", m2.to_str().unwrap()]);
    assert!(
        !out.status.success(),
        "expected missing external skin to fail: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("missing external skin profile 0"),
        "{stdout}"
    );

    fs::copy(&skin0, temp.path().join("BrokenMale00.skin")).unwrap();
    fs::copy(&skin1, temp.path().join("BrokenMale01.skin")).unwrap();
    let out = run(&["m2", "validate", m2.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn test_validate_mpq_checksums() {
    let path = fixture("file-formats/archives/wow-mpq/tests/data/vanilla/dbc.MPQ");
    if !path.exists() {
        eprintln!("skipping missing MPQ fixture: {}", path.display());
        return;
    }
    let out = run(&[
        "mpq",
        "validate",
        path.to_str().unwrap(),
        "--check-checksums",
    ]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Checksums verified:"), "{stdout}");
    assert!(stdout.contains("CRC32"), "{stdout}");
    assert!(stdout.contains("MD5"), "{stdout}");
}

#[test]
fn test_validate_blp_and_fail_on_truncated_file() {
    let path =
        fixture("file-formats/graphics/wow-blp/tests/data/wotlk/ForestTrollMaleFaceLower00_00.blp");
    if !path.exists() {
        eprintln!("skipping missing BLP fixture: {}", path.display());
        return;
    }
    let out = run(&["blp", "validate", path.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let data = fs::read(&path).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let truncated = temp.path().join("truncated.blp");
    fs::write(&truncated, &data[..data.len() / 3]).unwrap();
    let out = run(&["blp", "validate", truncated.to_str().unwrap()]);
    assert!(!out.status.success());
}

#[test]
fn test_validate_wdt_unknown_chunk_warning() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("unknown.wdt");
    let mut data = Vec::new();
    data.extend(b"REVM");
    data.extend(&4u32.to_le_bytes());
    data.extend(&18u32.to_le_bytes());
    data.extend(b"DHPM");
    data.extend(&32u32.to_le_bytes());
    data.extend(&0u32.to_le_bytes());
    data.extend(&[0u8; 28]);
    data.extend(b"NIAM");
    data.extend(&((64 * 64 * 8) as u32).to_le_bytes());
    data.extend(&vec![0u8; 64 * 64 * 8]);
    data.extend(b"TSET");
    data.extend(&4u32.to_le_bytes());
    data.extend(b"test");
    fs::write(&path, &data).unwrap();

    let args = vec![
        "wdt".to_string(),
        "validate".to_string(),
        path.to_string_lossy().to_string(),
        "--version".to_string(),
        "1.12.1".to_string(),
        "--warnings".to_string(),
    ];
    let out = run_owned(&args);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Unknown chunk 'TEST'"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn test_dbc_info_handles_mixed_width_wdb2_records() {
    // KeyChain.db2-style WDB2: 3 fields packed into 4 bytes (not uniform u32).
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mixed.db2");
    let mut data = Vec::new();
    data.extend(b"WDB2");
    data.extend(&1u32.to_le_bytes()); // record_count
    data.extend(&3u32.to_le_bytes()); // field_count
    data.extend(&4u32.to_le_bytes()); // record_size
    data.extend(&1u32.to_le_bytes()); // string_block_size
    data.extend(&0u32.to_le_bytes()); // table_hash
    data.extend(&15050u32.to_le_bytes()); // build (extended header)
    data.extend(&0u32.to_le_bytes()); // timestamp
    data.extend(&0i32.to_le_bytes()); // min_index
    data.extend(&0i32.to_le_bytes()); // max_index
    data.extend(&(-1i32).to_le_bytes()); // locale
    data.extend(&0u32.to_le_bytes()); // copy_table_size
    data.extend(&[1u8, 2, 3, 4]); // one 4-byte record
    data.push(0); // string block
    fs::write(&path, &data).unwrap();

    let out = run(&["dbc", "info", path.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("typed parsing requires a schema"),
        "{stdout}"
    );
}

#[test]
fn test_validate_m2_finds_case_mismatched_skins() {
    let source_dir = fixture("file-formats/graphics/wow-m2/tests/data/wotlk");
    let m2_src = source_dir.join("BrokenMale.m2");
    let skin0 = source_dir.join("BrokenMale00.skin");
    let skin1 = source_dir.join("BrokenMale01.skin");
    if !m2_src.exists() || !skin0.exists() || !skin1.exists() {
        eprintln!(
            "skipping missing M2 skin fixtures in {}",
            source_dir.display()
        );
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let lower = temp.path().join("world");
    let upper = temp.path().join("World");
    fs::create_dir_all(&lower).unwrap();
    fs::create_dir_all(&upper).unwrap();
    let m2 = lower.join("BrokenMale.m2");
    fs::copy(&m2_src, &m2).unwrap();
    fs::copy(&skin0, upper.join("BrokenMale00.skin")).unwrap();
    fs::copy(&skin1, upper.join("BrokenMale01.skin")).unwrap();

    let out = run(&["m2", "validate", m2.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
