//! Render M2 model geometry to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example m2_render -- [--out DIR] <model.m2>...
//!
//! External `.skin` files are resolved case-insensitively next to the model.
//! Pre-WotLK models use their embedded skin profiles.

#[path = "common/mod.rs"]
mod common;

use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use wow_m2::{M2Model, SkinFile, parse_m2};

fn find_skin(path: &Path) -> Option<PathBuf> {
    let directory = path.parent()?;
    let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let mut fallback = None;
    for entry in fs::read_dir(directory).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.starts_with(&stem) || !name.ends_with(".skin") {
            continue;
        }
        let suffix = &name[stem.len()..];
        if suffix.starts_with("00") {
            return Some(entry.path());
        }
        if fallback.is_none() {
            fallback = Some(entry.path());
        }
    }
    fallback
}

fn load_skin(path: &Path, model: &M2Model, data: &[u8]) -> Option<SkinFile> {
    if model.header.version <= 263 {
        model.parse_embedded_skin(data, 0).ok().or_else(|| {
            model
                .parse_all_embedded_skins(data)
                .ok()?
                .into_iter()
                .next()
        })
    } else {
        SkinFile::load(find_skin(path)?).ok()
    }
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
        eprintln!("Usage: m2_render [--out DIR] <model.m2>...");
        std::process::exit(2);
    }
    fs::create_dir_all(&out_dir)?;

    for path in &inputs {
        let data = fs::read(path)?;
        let format = parse_m2(&mut Cursor::new(&data))?;
        let model = format.model();
        let Some(skin) = load_skin(path, model, &data) else {
            eprintln!("skipping {}: no usable skin", path.display());
            continue;
        };
        let triangles_raw = skin.triangles();
        if triangles_raw.is_empty() || triangles_raw.len() % 3 != 0 {
            eprintln!(
                "skipping {}: empty or invalid triangle list",
                path.display()
            );
            continue;
        }
        let positions: Vec<[f32; 3]> = model
            .vertices
            .iter()
            .map(|vertex| [vertex.position.x, vertex.position.y, vertex.position.z])
            .collect();
        let triangles: Vec<[u16; 3]> = triangles_raw.as_chunks::<3>().0.to_vec();
        let image = common::render_two_views(&positions, &triangles, 384, 512, [184, 209, 255]);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "model".to_string());
        let output = out_dir.join(format!("{stem}.png"));
        image.save(&output)?;
        println!(
            "rendered {} vertices, {} triangles -> {}",
            positions.len(),
            triangles.len(),
            output.display()
        );
    }
    Ok(())
}
