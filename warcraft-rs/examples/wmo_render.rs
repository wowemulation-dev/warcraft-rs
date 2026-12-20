//! Render WMO group geometry to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wmo_render -- \
//!     [--out DIR] <root-or-group.wmo> [group.wmo...]
//!
//! When a root WMO is supplied, sibling group files named
//! `<root-stem>_NNN.wmo` in the same directory are discovered automatically.
//! Additional group files may be passed explicitly.

#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use wow_wmo::{ParsedWmo, parse_wmo};

fn sibling_groups(root: &Path) -> Vec<PathBuf> {
    let Some(directory) = root.parent() else {
        return Vec::new();
    };
    let Some(stem) = root
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
    else {
        return Vec::new();
    };
    let prefix = format!("{stem}_");
    let mut groups: Vec<PathBuf> = fs::read_dir(directory)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase());
            match name {
                Some(name) => {
                    name.ends_with(".wmo")
                        && name.starts_with(&prefix)
                        && name[prefix.len()..prefix.len() + 3]
                            .chars()
                            .all(|c| c.is_ascii_digit())
                }
                None => false,
            }
        })
        .collect();
    groups.sort();
    groups
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let mut out_dir = PathBuf::from(".");
    let mut inputs = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--out" {
            out_dir = PathBuf::from(args.next().ok_or("--out requires a directory argument")?);
        } else {
            inputs.push(PathBuf::from(arg));
        }
    }
    if inputs.is_empty() {
        eprintln!("Usage: wmo_render [--out DIR] <root-or-group.wmo> [group.wmo...]");
        std::process::exit(2);
    }
    fs::create_dir_all(&out_dir)?;

    let mut queue = inputs.clone();
    let mut seen = BTreeSet::new();
    let mut positions = Vec::<[f32; 3]>::new();
    let mut triangles = Vec::<[u16; 3]>::new();
    let mut group_count = 0usize;

    while let Some(path) = queue.pop() {
        let key = path.display().to_string();
        if !seen.insert(key) {
            continue;
        }
        let data = fs::read(&path)?;
        match parse_wmo(&mut Cursor::new(&data))? {
            ParsedWmo::Root(root) => {
                for group in sibling_groups(&path) {
                    if !seen.contains(&group.display().to_string()) {
                        queue.push(group);
                    }
                }
                if root.group_info.is_empty() {
                    eprintln!("{}: root has no group info", path.display());
                }
            }
            ParsedWmo::Group(group) => {
                let base = positions.len() as u32;
                if base > u16::MAX as u32 {
                    return Err(format!(
                        "{}: combined vertices exceed u16 index range",
                        path.display()
                    )
                    .into());
                }
                let vertex_count = group.vertex_positions.len();
                for vertex in &group.vertex_positions {
                    positions.push([vertex.x, vertex.y, vertex.z]);
                }
                for chunk in group.vertex_indices.as_chunks::<3>().0 {
                    let (a, b, c) = (chunk[0] as u32, chunk[1] as u32, chunk[2] as u32);
                    if (a as usize) < vertex_count
                        && (b as usize) < vertex_count
                        && (c as usize) < vertex_count
                    {
                        triangles.push([(base + a) as u16, (base + b) as u16, (base + c) as u16]);
                    }
                }
                group_count += 1;
            }
        }
    }

    if group_count == 0 {
        return Err("no WMO group files were rendered".into());
    }
    let image = common::render_two_views(&positions, &triangles, 512, 512, [190, 210, 255]);
    let name = inputs[0]
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "wmo".to_string());
    let output = out_dir.join(format!("{name}.png"));
    image.save(&output)?;
    println!(
        "rendered {group_count} groups, {} vertices, {} triangles -> {}",
        positions.len(),
        triangles.len(),
        output.display()
    );
    Ok(())
}
