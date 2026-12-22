//! Render textured M2 models to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example m2_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] [--time SECONDS] \
//!     [--width N] [--height N] [--debug-markers] <model.m2>...
//!
//! External `.skin` files are resolved case-insensitively next to the model.
//! Pre-WotLK models use their embedded skin profiles. Embedded textures are
//! resolved from `--assets-root` and the supplied MPQ archives in priority
//! order. Material layers, blend modes, UV transforms, particles, and ribbons
//! are resolved through the `wow-m2` crate. `--debug-markers` overlays model
//! attachments, cameras, events, and lights.

#[path = "common/mod.rs"]
mod common;

use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use common::textured::{
    DebugMarker, DebugSegment, MeshBatch, MeshLayer, MeshParticle, MeshRibbon, MeshVertex,
    TexturedMesh, load_texture, render_textured_model_views, texture_source,
};
use wow_m2::effects::{BlendOp, resolve_batch, sample_particles_animated, sample_ribbons};
use wow_m2::{
    AnimationManagerBuilder, AnimationSkinner, M2Model, SkinFile, parse_m2, skin_path_for_model,
};

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    assets_root: Option<PathBuf>,
    time: f32,
    width: u32,
    height: u32,
    debug_markers: bool,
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
        debug_markers: false,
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
            "--debug-markers" => options.debug_markers = true,
            other => options.inputs.push(PathBuf::from(other)),
        }
    }
    if options.inputs.is_empty() {
        return Err(
            "usage: m2_render [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] \
             [--time SECONDS] [--width N] [--height N] <model.m2>..."
                .into(),
        );
    }
    if options.width == 0 || options.height == 0 {
        return Err("width and height must be nonzero".into());
    }
    Ok(options)
}

fn find_skin(path: &Path) -> Option<PathBuf> {
    let directory = path.parent()?;
    let file_name = path.file_name()?.to_string_lossy();
    let preferred = Path::new(&skin_path_for_model(&file_name, 0)?)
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
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut textures = texture_source(&options.mpqs, options.assets_root.as_deref())?;
    let time_ms = f64::from(options.time) * 1000.0;

    for path in &options.inputs {
        let data = fs::read(path)?;
        let format = parse_m2(&mut Cursor::new(&data))?;
        let model = format.model();
        let Some(skin) = load_skin(path, model, &data) else {
            eprintln!("skipping {}: no usable skin", path.display());
            continue;
        };
        let base_animation = AnimationManagerBuilder::from_model(model, &data).ok();
        let mut animation = base_animation.clone();
        if let Some(manager) = animation.as_mut() {
            manager.update(time_ms);
        }
        let skinner = animation.as_ref().map(AnimationSkinner::from_animation);
        let mut debug_markers = Vec::new();
        let mut debug_segments = Vec::new();
        if options.debug_markers
            && let (Some(manager), Some(skinner)) = (animation.as_ref(), skinner.as_ref())
        {
            for attachment in &model.attachments {
                let bone_index = if attachment.bone_index < 0 {
                    0
                } else {
                    attachment.bone_index as usize
                };
                let local = skinner.transform_bone_point(bone_index, attachment.position);
                debug_markers.push(DebugMarker {
                    position: [local.x, local.y, local.z],
                    color: [255, 80, 80],
                    size: 4.0,
                });
            }
            for camera in &model.cameras {
                let position = [
                    camera.position_base.x,
                    camera.position_base.y,
                    camera.position_base.z,
                ];
                let target = [
                    camera.target_position_base.x,
                    camera.target_position_base.y,
                    camera.target_position_base.z,
                ];
                debug_markers.push(DebugMarker {
                    position,
                    color: [80, 160, 255],
                    size: 3.0,
                });
                debug_segments.push(DebugSegment {
                    start: position,
                    end: target,
                    color: [80, 160, 255],
                });
            }
            for event in &model.events {
                let position = if event.bone_index >= 0 {
                    let local = skinner.transform_bone_point(
                        event.bone_index as usize,
                        wow_m2::common::C3Vector {
                            x: event.position[0],
                            y: event.position[1],
                            z: event.position[2],
                        },
                    );
                    [local.x, local.y, local.z]
                } else {
                    event.position
                };
                debug_markers.push(DebugMarker {
                    position,
                    color: [80, 255, 120],
                    size: 3.0,
                });
            }
            for (index, light) in model.lights.iter().enumerate() {
                let visibility = manager.get_light_visibility(index);
                if visibility <= 0.001 {
                    continue;
                }
                let local = skinner.transform_bone_point(light.bone_index as usize, light.position);
                debug_markers.push(DebugMarker {
                    position: [local.x, local.y, local.z],
                    color: [255, 230, 40],
                    size: 3.0,
                });
            }
        }
        let mut mesh = TexturedMesh {
            debug_markers,
            debug_segments,
            vertices: model
                .vertices
                .iter()
                .map(|vertex| MeshVertex {
                    position: [vertex.position.x, vertex.position.y, vertex.position.z],
                    normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
                    uv: [vertex.tex_coords.x, vertex.tex_coords.y],
                    uv2: vertex.tex_coords2.map(|uv| [uv.x, uv.y]),
                })
                .collect(),
            ..TexturedMesh::default()
        };
        let tri_indices = skin.get_resolved_indices();
        for batch in skin.batches() {
            let Some(submesh) = skin.submeshes().get(batch.skin_section_index as usize) else {
                continue;
            };
            let start = submesh.triangle_start as usize;
            let count = submesh.triangle_count as usize;
            if start + count > tri_indices.len() {
                continue;
            }
            let resolved = resolve_batch(model, batch, animation.as_ref());
            if !resolved.is_visible() {
                continue;
            }
            let Some(blend) = BlendOp::from_m2(resolved.blend_mode) else {
                continue;
            };
            let mut layers = Vec::with_capacity(resolved.layers.len());
            for layer in resolved.layers {
                let texture_name = model
                    .textures
                    .get(layer.texture_slot)
                    .map(|texture| texture.filename.string.to_string_lossy().to_string())
                    .unwrap_or_default();
                let (texture, fallback) =
                    load_texture(&mut textures, &texture_name, layer.texture_slot);
                layers.push(MeshLayer {
                    texture,
                    fallback,
                    mapping: layer.mapping,
                    uv_transform: layer.uv_transform,
                });
            }
            let mut triangles = Vec::new();
            for chunk in tri_indices[start..start + count].as_chunks::<3>().0 {
                let a = chunk[0] as usize;
                let b = chunk[1] as usize;
                let c = chunk[2] as usize;
                if a < mesh.vertices.len() && b < mesh.vertices.len() && c < mesh.vertices.len() {
                    triangles.push([a as u32, b as u32, c as u32]);
                }
            }
            if triangles.is_empty() || layers.is_empty() {
                continue;
            }
            // Transparent effect planes commonly rely on billboard bones that
            // are not simulated in a static model view.
            let two_sided = resolved.two_sided || blend.is_transparent();
            mesh.batches.push(MeshBatch {
                triangles,
                layers,
                blend,
                unlit: resolved.unlit,
                two_sided,
                color: resolved.color,
                alpha: resolved.alpha,
                shader_id: resolved.shader_id,
            });
        }
        let seed = path.to_string_lossy().bytes().fold(17u64, |acc, byte| {
            acc.wrapping_mul(33).wrapping_add(u64::from(byte))
        });
        for particle in sample_particles_animated(model, animation.as_ref(), seed, time_ms, 128) {
            let Some(blend) = BlendOp::from_m2(particle.blend_mode) else {
                continue;
            };
            let texture_name = model
                .textures
                .get(particle.texture_slot)
                .map(|texture| texture.filename.string.to_string_lossy().to_string())
                .unwrap_or_default();
            let (texture, fallback) =
                load_texture(&mut textures, &texture_name, particle.texture_slot);
            mesh.particles.push(MeshParticle {
                position: particle.position,
                size: particle.size,
                size_y: particle.size_y,
                rotation: particle.rotation,
                uv_min: particle.uv_min,
                uv_max: particle.uv_max,
                color: particle.color,
                alpha: particle.alpha,
                texture,
                fallback,
                blend,
            });
        }
        for ribbon in sample_ribbons(
            model,
            &data,
            base_animation.as_ref(),
            animation.as_ref(),
            time_ms,
        ) {
            let Some(blend) = BlendOp::from_m2(ribbon.blend_mode) else {
                continue;
            };
            let texture_name = model
                .textures
                .get(ribbon.texture_slot)
                .map(|texture| texture.filename.string.to_string_lossy().to_string())
                .unwrap_or_default();
            let (texture, fallback) =
                load_texture(&mut textures, &texture_name, ribbon.texture_slot);
            mesh.ribbons.push(MeshRibbon {
                start: ribbon.start,
                end: ribbon.end,
                half_width: ribbon.half_width,
                height_above: ribbon.height_above,
                height_below: ribbon.height_below,
                uv_start: ribbon.uv_start,
                uv_end: ribbon.uv_end,
                color: ribbon.color,
                alpha: ribbon.alpha,
                texture,
                fallback,
                blend,
            });
        }
        if mesh.batches.is_empty() && mesh.particles.is_empty() && mesh.ribbons.is_empty() {
            eprintln!(
                "skipping {}: no renderable geometry or emitters",
                path.display()
            );
            continue;
        }
        let image = render_textured_model_views(&mesh, options.width, options.height);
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
