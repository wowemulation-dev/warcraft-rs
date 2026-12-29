//! Render textured M2 models to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example m2_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] [--time SECONDS] \
//!     [--width N] [--height N] [--skin N] [--animation ID] [--debug-markers] <model.m2>...
//!
//! External `.skin` files are resolved case-insensitively next to the model.
//! Pre-WotLK models use their embedded skin profiles. Embedded textures are
//! resolved from `--assets-root` and the supplied MPQ archives in priority
//! order. Skinning, billboard bones, material layers, blend modes, UV
//! transforms, particles, ribbons, M2 light shading, and pre-6.x legacy `.anim`
//! companion files are resolved through the `wow-m2` crate.
//! `--animation ID` selects a model sequence. `--debug-markers` overlays model
//! attachments, cameras, events, and lights.

#[path = "common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use common::m2_scene::{build_m2_template, build_m2_template_bind_pose};
use common::textured::{
    RenderMode, render_textured_model_views, render_textured_view_with_mode, texture_source,
};
use wow_m2::{M2Model, SkinFile, parse_m2, parse_skin, skin_path_for_model};

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    assets_root: Option<PathBuf>,
    time: f32,
    width: u32,
    height: u32,
    skin_index: usize,
    animation_id: u16,
    debug_markers: bool,
    front_only: bool,
    mesh_only: bool,
    albedo_only: bool,
    texture_overrides: HashMap<usize, String>,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        assets_root: None,
        time: 0.0,
        width: 384,
        height: 512,
        skin_index: 0,
        animation_id: 0,
        debug_markers: false,
        front_only: false,
        mesh_only: false,
        albedo_only: false,
        texture_overrides: HashMap::new(),
        inputs: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                options.out_dir = PathBuf::from(args.next().ok_or("--out requires a directory")?);
            }
            "--mpq" => {
                options
                    .mpqs
                    .push(PathBuf::from(args.next().ok_or("--mpq requires a path")?));
            }
            "--assets-root" => {
                options.assets_root = Some(PathBuf::from(
                    args.next().ok_or("--assets-root requires a path")?,
                ));
            }
            "--time" => {
                options.time = args.next().ok_or("--time requires a value")?.parse()?;
            }
            "--width" => {
                options.width = args.next().ok_or("--width requires a value")?.parse()?;
            }
            "--height" => {
                options.height = args.next().ok_or("--height requires a value")?.parse()?;
            }
            "--skin" => {
                options.skin_index = args.next().ok_or("--skin requires a value")?.parse()?;
            }
            "--animation" => {
                options.animation_id = args
                    .next()
                    .ok_or("--animation requires an animation ID")?
                    .parse()?;
            }
            "--debug-markers" => options.debug_markers = true,
            "--front-only" => options.front_only = true,
            "--mesh-only" => options.mesh_only = true,
            "--albedo-only" => options.albedo_only = true,
            "--texture-slot" => {
                let raw = args.next().ok_or("--texture-slot requires SLOT=PATH")?;
                let (slot, path) = raw
                    .split_once('=')
                    .ok_or("--texture-slot expects SLOT=PATH")?;
                options.texture_overrides.insert(
                    slot.parse()
                        .map_err(|_| "--texture-slot SLOT must be a usize")?,
                    path.to_string(),
                );
            }
            other => options.inputs.push(PathBuf::from(other)),
        }
    }
    if options.inputs.is_empty() {
        return Err(
            "usage: m2_render [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] \
             [--time SECONDS] [--width N] [--height N] [--skin N] [--animation ID] \
             [--debug-markers] [--front-only] [--mesh-only] [--albedo-only] \
             [--texture-slot SLOT=PATH]... <model.m2>..."
                .into(),
        );
    }
    if options.width == 0 || options.height == 0 {
        return Err("width and height must be nonzero".into());
    }
    if options.mesh_only && options.albedo_only {
        return Err("--mesh-only cannot be combined with --albedo-only".into());
    }
    if (options.mesh_only || options.albedo_only) && !options.front_only {
        return Err("--mesh-only and --albedo-only require --front-only".into());
    }
    Ok(options)
}

fn find_skin(path: &Path, skin_index: usize) -> Option<PathBuf> {
    let directory = path.parent()?;
    let file_name = path.file_name()?.to_string_lossy();
    let preferred = Path::new(&skin_path_for_model(&file_name, skin_index)?)
        .file_name()?
        .to_string_lossy()
        .to_ascii_lowercase();
    let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let mut fallback = None;
    for entry in fs::read_dir(directory).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == preferred {
            return Some(entry.path());
        }
        if name.starts_with(&stem) && name.ends_with(".skin") && fallback.is_none() {
            fallback = Some(entry.path());
        }
    }
    fallback
}

fn load_skin(path: &Path, model: &M2Model, data: &[u8], skin_index: usize) -> Option<SkinFile> {
    if model.header.version <= 263 {
        model
            .parse_embedded_skin(data, skin_index)
            .ok()
            .or_else(|| model.parse_embedded_skin(data, 0).ok())
            .or_else(|| {
                model
                    .parse_all_embedded_skins(data)
                    .ok()?
                    .into_iter()
                    .next()
            })
    } else {
        parse_skin(&mut Cursor::new(
            fs::read(find_skin(path, skin_index)?).ok()?,
        ))
        .ok()
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut textures = texture_source(&options.mpqs, options.assets_root.as_deref())?;
    let time_ms = f64::from(options.time) * 1000.0;

    for path in &options.inputs {
        let data = fs::read(path)?;
        let format = parse_m2(&mut Cursor::new(&data))?;
        let model = format.model();
        let Some(skin) = load_skin(path, model, &data, options.skin_index) else {
            eprintln!("skipping {}: no usable skin", path.display());
            continue;
        };
        let template = if options.mesh_only || options.albedo_only {
            build_m2_template_bind_pose(
                &path.to_string_lossy(),
                &data,
                model,
                &skin,
                &mut textures,
                time_ms,
                options.debug_markers,
                options.animation_id,
                Some(&options.texture_overrides),
            )
        } else {
            build_m2_template(
                &path.to_string_lossy(),
                &data,
                model,
                &skin,
                &mut textures,
                time_ms,
                options.debug_markers,
                options.animation_id,
            )
        };
        let Some(template) = template else {
            eprintln!(
                "skipping {}: no renderable geometry or emitters",
                path.display()
            );
            continue;
        };
        let mesh = template.mesh;
        let image = if options.front_only {
            let mode = if options.mesh_only {
                RenderMode::MeshOnly
            } else if options.albedo_only {
                RenderMode::AlbedoOnly
            } else {
                RenderMode::Textured
            };
            render_textured_view_with_mode(
                &mesh,
                common::View {
                    horizontal: (0, 1.0),
                    vertical: (2, 1.0),
                    depth: (1, 1.0),
                },
                options.width,
                options.height,
                mode,
            )
        } else {
            render_textured_model_views(&mesh, options.width, options.height)
        };
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "model".to_string());
        let output = options.out_dir.join(format!("{stem}.png"));
        image.save(&output)?;
        let triangles: usize = mesh.batches.iter().map(|batch| batch.triangles.len()).sum();
        println!(
            "rendered {} vertices, {} triangles, {} batches, {} particles, {} ribbons -> {}",
            mesh.vertices.len(),
            triangles,
            mesh.batches.len(),
            mesh.particles.len(),
            mesh.ribbons.len(),
            output.display()
        );
    }
    Ok(())
}
