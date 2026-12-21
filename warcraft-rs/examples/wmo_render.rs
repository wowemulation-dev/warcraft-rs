//! Render textured WMO geometry to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wmo_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] [--time SECONDS] \
//!     [--size N] <root-or-group.wmo> [group.wmo...]
//!
//! When a root WMO is supplied, sibling group files named
//! `<root-stem>_NNN.wmo` in the same directory are discovered automatically.
//! Materials, blend modes, textures, and WMO MOUV UV offsets are resolved via
//! the `wow-wmo` crate.

#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use common::textured::{
    MeshBatch, MeshLayer, MeshVertex, TexturedMesh, load_texture, render_textured_two_views,
    texture_source,
};
use wow_m2::effects::{BlendOp, TextureMapping, UvTransform};
use wow_wmo::{ParsedWmo, parse_wmo};

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    assets_root: Option<PathBuf>,
    time: f32,
    size: u32,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        assets_root: None,
        time: 0.0,
        size: 512,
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
            "--size" => {
                options.size = args.next().ok_or("--size requires a value")?.parse()?;
            }
            other => options.inputs.push(PathBuf::from(other)),
        }
    }
    if options.inputs.is_empty() {
        return Err(
            "usage: wmo_render [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] \
             [--time SECONDS] [--size N] <root-or-group.wmo> [group.wmo...]"
                .into(),
        );
    }
    if options.size == 0 {
        return Err("--size must be nonzero".into());
    }
    Ok(options)
}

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
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut textures = texture_source(&options.mpqs, options.assets_root.as_deref())?;
    let time_ms = f64::from(options.time) * 1000.0;

    let mut root = None;
    let mut parsed_groups = Vec::new();
    let mut queue = options.inputs.clone();
    let mut seen = BTreeSet::new();
    while let Some(path) = queue.pop() {
        let key = path.display().to_string();
        if !seen.insert(key) {
            continue;
        }
        let data = fs::read(&path)?;
        match parse_wmo(&mut Cursor::new(&data))? {
            ParsedWmo::Root(parsed) => {
                if root.is_none() {
                    root = Some(parsed);
                }
                for group in sibling_groups(&path) {
                    if !seen.contains(&group.display().to_string()) {
                        queue.push(group);
                    }
                }
            }
            ParsedWmo::Group(group) => parsed_groups.push(group),
        }
    }
    let Some(root) = root else {
        return Err("no WMO root file supplied".into());
    };
    if parsed_groups.is_empty() {
        return Err("no WMO group files were rendered".into());
    }

    let mut mesh = TexturedMesh::default();
    for group in &parsed_groups {
        let base = mesh.vertices.len() as u32;
        for (index, position) in group.vertex_positions.iter().enumerate() {
            let normal = group
                .vertex_normals
                .get(index)
                .map_or([0.0, 0.0, 0.0], |n| [n.x, n.y, n.z]);
            let uv = group
                .texture_coords
                .get(index)
                .map_or([0.0, 0.0], |t| [t.u, t.v]);
            mesh.vertices.push(MeshVertex {
                position: [position.x, position.y, position.z],
                normal,
                uv,
                uv2: None,
            });
        }
        let vertex_count = group.vertex_positions.len();
        let mut add_batch = |start: usize, count: usize, material_id: usize| -> Option<MeshBatch> {
            if start + count > group.vertex_indices.len() {
                return None;
            }
            let mut triangles = Vec::new();
            for chunk in group.vertex_indices[start..start + count]
                .as_chunks::<3>()
                .0
            {
                let (a, b, c) = (
                    base + chunk[0] as u32,
                    base + chunk[1] as u32,
                    base + chunk[2] as u32,
                );
                if (a as usize) < base as usize + vertex_count
                    && (b as usize) < base as usize + vertex_count
                    && (c as usize) < base as usize + vertex_count
                {
                    triangles.push([a, b, c]);
                }
            }
            if triangles.is_empty() {
                return None;
            }
            let resolved = root.resolve_material(material_id, time_ms);
            let blend = resolved
                .as_ref()
                .and_then(|material| BlendOp::from_egx_index(material.blend_mode.egx_index()))
                .unwrap_or(BlendOp::Opaque);
            let (texture, fallback) = match resolved
                .as_ref()
                .and_then(|material| material.texture_name.as_deref())
            {
                Some(name) => load_texture(&mut textures, name, material_id),
                None => (None, [130, 130, 130]),
            };
            Some(MeshBatch {
                triangles,
                layers: vec![MeshLayer {
                    texture,
                    fallback,
                    mapping: TextureMapping::Uv0,
                    uv_transform: UvTransform {
                        translation: resolved
                            .as_ref()
                            .map_or([0.0; 2], |material| material.uv_offsets[0]),
                        ..UvTransform::identity()
                    },
                }],
                blend,
                unlit: resolved.as_ref().is_some_and(|material| material.unlit),
                two_sided: resolved.as_ref().is_some_and(|material| material.two_sided),
                color: [1.0, 1.0, 1.0],
                alpha: 1.0,
                shader_id: resolved
                    .as_ref()
                    .map_or(0, |material| material.shader as u16),
            })
        };
        if group.render_batches.is_empty() {
            if let Some(batch) = add_batch(0, group.vertex_indices.len(), 0) {
                mesh.batches.push(batch);
            }
        } else {
            for batch in &group.render_batches {
                if let Some(template) = add_batch(
                    batch.start_index as usize,
                    batch.count as usize,
                    batch.material_id as usize,
                ) {
                    mesh.batches.push(template);
                }
            }
        }
    }
    if mesh.vertices.is_empty() || mesh.batches.is_empty() {
        return Err("WMO contains no renderable batches".into());
    }
    let image = render_textured_two_views(&mesh, options.size, options.size);
    let name = options.inputs[0]
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "wmo".to_string());
    let output = options.out_dir.join(format!("{name}.png"));
    image.save(&output)?;
    let triangles: usize = mesh.batches.iter().map(|batch| batch.triangles.len()).sum();
    println!(
        "rendered {} groups, {} vertices, {} triangles, {} batches -> {}",
        parsed_groups.len(),
        mesh.vertices.len(),
        triangles,
        mesh.batches.len(),
        output.display()
    );
    Ok(())
}
