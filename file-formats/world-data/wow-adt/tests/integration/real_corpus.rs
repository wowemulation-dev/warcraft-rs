//! Real-corpus ADT round-trip verification.
//!
//! Scans every ADT root in the configured corpus directories, loads the full
//! split set (root plus `_tex0`/`_tex1`/`_obj0`/`_obj1`/`_lod` companions),
//! validates it, and verifies that no-edit serialization is byte-identical for
//! every component.
//!
//! Set `WOW_ADT_CORPUS` to one or more directories (separated by the platform
//! path separator) to choose the corpus. When unset, the standard sweep output
//! directories under `/tmp/opencode` are used if they exist.

use std::fs;
use std::path::{Path, PathBuf};

use wow_adt::AdtSet;
use wow_adt::split_set::SplitFileSet;

fn corpus_dirs() -> Vec<PathBuf> {
    if let Some(value) = std::env::var_os("WOW_ADT_CORPUS") {
        return std::env::split_paths(&value)
            .filter(|path| path.is_dir())
            .collect();
    }
    [
        "/tmp/opencode/cata_sweep/adt",
        "/tmp/opencode/mop_sweep/adt",
        "/tmp/opencode/mapsweep/extracted",
    ]
    .into_iter()
    .map(PathBuf::from)
    .filter(|path| path.is_dir())
    .collect()
}

fn is_companion_stem(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    for prefix in ["_tex", "_obj"] {
        if let Some(rest) = lower.rsplit_once(prefix).map(|(_, rest)| rest)
            && rest.len() == 1
            && rest.as_bytes()[0].is_ascii_digit()
        {
            return true;
        }
    }
    lower.ends_with("_lod")
}

fn collect_roots(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_roots(&path, out);
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("adt"))
            && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
            && !is_companion_stem(stem)
        {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "requires extracted ADT corpus (WOW_ADT_CORPUS or /tmp/opencode/*_sweep/adt)"]
fn test_real_adt_corpus_roundtrip() {
    let dirs = corpus_dirs();
    if dirs.is_empty() {
        eprintln!("skipping ADT corpus test: no corpus directories found");
        return;
    }

    let mut roots = Vec::new();
    for dir in &dirs {
        collect_roots(dir, &mut roots);
    }
    roots.sort();
    assert!(!roots.is_empty(), "no ADT root files found in corpus");

    let mut failures = Vec::new();
    for root_path in &roots {
        let root_bytes = match fs::read(root_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                failures.push(format!("{}: read root: {error}", root_path.display()));
                continue;
            }
        };
        let set = match AdtSet::load_from_path(root_path) {
            Ok(set) => set,
            Err(error) => {
                failures.push(format!("{}: parse set: {error}", root_path.display()));
                continue;
            }
        };
        let errors = set.validate();
        if !errors.is_empty() {
            failures.push(format!(
                "{}: validation: {}",
                root_path.display(),
                errors.join("; ")
            ));
            continue;
        }
        let files = match set.to_files_checked() {
            Ok(files) => files,
            Err(error) => {
                failures.push(format!("{}: serialize set: {error}", root_path.display()));
                continue;
            }
        };
        if files.root != root_bytes {
            let diff = files.root.iter().zip(&root_bytes).position(|(a, b)| a != b);
            failures.push(format!(
                "{}: root bytes differ (len {} vs {}, first diff {:?})",
                root_path.display(),
                files.root.len(),
                root_bytes.len(),
                diff
            ));
        }

        let discovered = SplitFileSet::discover(root_path);
        let mut check = |label: &str, path: Option<&PathBuf>, bytes: Option<&Vec<u8>>| match (
            path.filter(|path| path.exists()),
            bytes,
        ) {
            (Some(path), Some(bytes)) => match fs::read(path) {
                Ok(original) if original == *bytes => {}
                Ok(original) => {
                    let diff = original.iter().zip(bytes).position(|(a, b)| a != b);
                    failures.push(format!(
                        "{}: {label} bytes differ (len {} vs {}, first diff {:?})",
                        root_path.display(),
                        original.len(),
                        bytes.len(),
                        diff
                    ));
                }
                Err(error) => {
                    failures.push(format!("{}: {label} read: {error}", root_path.display()))
                }
            },
            (None, None) => {}
            (Some(path), None) => failures.push(format!(
                "{}: {label} present at {} but not serialized",
                root_path.display(),
                path.display()
            )),
            (None, Some(_)) => failures.push(format!(
                "{}: {label} serialized but no source file found",
                root_path.display()
            )),
        };
        check("_tex0", discovered.tex0.as_ref(), files.texture.as_ref());
        check(
            "_tex1",
            discovered.tex1.as_ref(),
            files.texture_lod1.as_ref(),
        );
        check("_obj0", discovered.obj0.as_ref(), files.object.as_ref());
        check(
            "_obj1",
            discovered.obj1.as_ref(),
            files.object_lod1.as_ref(),
        );
        check("_lod", discovered.lod.as_ref(), files.lod.as_ref());
    }

    assert!(
        failures.is_empty(),
        "ADT corpus round-trip failures ({} of {}):\n{}",
        failures.len(),
        roots.len(),
        failures
            .iter()
            .take(50)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!(
        "ADT corpus round-trip: {} root sets across {} director{} passed",
        roots.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}
