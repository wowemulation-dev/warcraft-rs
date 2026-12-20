//! Render raw extracted M2 item models with BLP textures and catalog views.
//!
//! Usage:
//!   cargo run --release -p warcraft-rs --example m2_item_render -- \
//!     --assets-root /data/bulk/wow-items/raw/3.3.5a \
//!     --manifest /data/bulk/wow-items/work/manifest.tsv \
//!     --out /data/bulk/wow-items/renders --size 256
//!
//! The manifest is tab-separated:
//!   out_rel \t model_rel \t model_texture_0 \t model_texture_1
//! All paths are relative to `--assets-root`. Only raw extracted files are
//! read; no MPQ or CASC access is performed here.

use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use image::{Rgb, RgbImage};
use wow_blp::convert::blp_to_image;
use wow_blp::parser::parse_blp;
use wow_m2::{M2Model, SkinFile, parse_m2};

const BACKGROUND: [f32; 3] = [18.0, 18.0, 22.0];
const TEXTURE_CACHE_CAPACITY: usize = 512;

struct Options {
    assets_root: PathBuf,
    manifest: PathBuf,
    out_dir: PathBuf,
    results: Option<PathBuf>,
    size: u32,
    limit: Option<usize>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut assets_root = None;
    let mut manifest = None;
    let mut out_dir = None;
    let mut results = None;
    let mut size = 256u32;
    let mut limit = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--assets-root" => {
                assets_root = Some(PathBuf::from(
                    args.next().ok_or("--assets-root requires a path")?,
                ))
            }
            "--manifest" => {
                manifest = Some(PathBuf::from(
                    args.next().ok_or("--manifest requires a path")?,
                ))
            }
            "--out" => out_dir = Some(PathBuf::from(args.next().ok_or("--out requires a path")?)),
            "--results" => {
                results = Some(PathBuf::from(
                    args.next().ok_or("--results requires a path")?,
                ))
            }
            "--size" => size = args.next().ok_or("--size requires a value")?.parse()?,
            "--limit" => limit = Some(args.next().ok_or("--limit requires a value")?.parse()?),
            other => return Err(format!("unknown argument: {other}").into()),
        }
    }
    if size == 0 {
        return Err("--size must be nonzero".into());
    }
    Ok(Options {
        assets_root: assets_root.ok_or("--assets-root is required")?,
        manifest: manifest.ok_or("--manifest is required")?,
        out_dir: out_dir.ok_or("--out is required")?,
        results,
        size,
        limit,
    })
}

/// Case-insensitive index over the raw extracted asset tree.
struct AssetIndex {
    files: HashMap<String, PathBuf>,
    skins: HashMap<String, Vec<String>>,
}

fn normalize_rel(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

impl AssetIndex {
    fn new(root: &Path) -> Result<Self, Box<dyn Error>> {
        let mut files = HashMap::new();
        let mut skins: HashMap<String, Vec<String>> = HashMap::new();
        collect_files(root, root, &mut files, &mut skins)?;
        for list in skins.values_mut() {
            list.sort();
        }
        Ok(Self { files, skins })
    }

    fn lookup(&self, rel: &str) -> Option<&Path> {
        self.files.get(&normalize_rel(rel)).map(PathBuf::as_path)
    }

    fn lookup_path(&self, rel: &str) -> Option<PathBuf> {
        self.lookup(rel).map(Path::to_path_buf)
    }

    fn resolve_asset(&self, rel: &str) -> Option<PathBuf> {
        let normalized = normalize_rel(rel);
        if let Some(path) = self.files.get(&normalized) {
            return Some(path.clone());
        }
        // Try matching by basename when an M2 contains a path with a case
        // variant or a different root prefix.
        let basename = normalized.rsplit('/').next()?;
        let mut matches = self
            .files
            .iter()
            .filter(|(key, _)| key.rsplit('/').next() == Some(basename))
            .map(|(_, path)| path.clone());
        matches.next()
    }

    fn find_skin(&self, model_rel: &str) -> Option<PathBuf> {
        let normalized = normalize_rel(model_rel);
        let without_ext = normalized.strip_suffix(".m2")?;
        let preferred = format!("{without_ext}00.skin");
        if let Some(path) = self.files.get(&preferred) {
            return Some(path.clone());
        }
        if let Some(candidates) = self.skins.get(without_ext) {
            for candidate in candidates {
                if let Some(path) = self.files.get(candidate) {
                    return Some(path.clone());
                }
            }
        }
        None
    }
}

fn collect_files(
    root: &Path,
    dir: &Path,
    files: &mut HashMap<String, PathBuf>,
    skins: &mut HashMap<String, Vec<String>>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, files, skins)?;
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let key = normalize_rel(&relative.to_string_lossy());
        if key.ends_with(".skin") {
            let model_prefix = key.strip_suffix(".skin").unwrap_or(&key);
            // Skin filename is <modelstem><profile digits>.skin; strip the
            // trailing digits to map model stem -> skin path.
            let stem = model_prefix.trim_end_matches(|ch: char| ch.is_ascii_digit());
            skins.entry(stem.to_string()).or_default().push(key.clone());
        }
        files.insert(key, path);
    }
    Ok(())
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}

struct TextureCache {
    index: AssetIndex,
    loaded: HashMap<String, Option<Rc<Texture>>>,
    order: VecDeque<String>,
}

impl TextureCache {
    fn new(index: AssetIndex) -> Self {
        Self {
            index,
            loaded: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get_path(&mut self, path: &Path) -> Option<Rc<Texture>> {
        let key = path.to_string_lossy().to_string();
        if let Some(existing) = self.loaded.get(&key) {
            return existing.clone();
        }
        let texture = fs::read(path).ok().and_then(|bytes| {
            let blp = parse_blp(&bytes).ok()?;
            let image = blp_to_image(&blp, 0).ok()?.to_rgba8();
            let (width, height) = (image.width() as usize, image.height() as usize);
            if width == 0 || height == 0 {
                return None;
            }
            Some(Rc::new(Texture {
                width,
                height,
                pixels: image.pixels().map(|pixel| pixel.0).collect(),
            }))
        });
        self.loaded.insert(key.clone(), texture.clone());
        self.order.push_back(key);
        while self.order.len() > TEXTURE_CACHE_CAPACITY {
            if let Some(oldest) = self.order.pop_front() {
                self.loaded.remove(&oldest);
            }
        }
        texture
    }

    fn resolve_texture_name(&self, model_rel: &str, override_name: &str) -> Option<PathBuf> {
        let override_clean = override_name.replace('\\', "/");
        if override_clean.is_empty() {
            return None;
        }
        let has_ext = override_clean.to_ascii_lowercase().ends_with(".blp");
        let file_name = if has_ext {
            override_clean.clone()
        } else {
            format!("{override_clean}.blp")
        };
        if file_name.contains('/') {
            return self.index.resolve_asset(&file_name);
        }
        let model_dir = normalize_rel(model_rel)
            .rsplit_once('/')
            .map(|(dir, _)| dir.to_string())
            .unwrap_or_default();
        if !model_dir.is_empty() {
            let sibling = format!("{model_dir}/{file_name}");
            if let Some(path) = self.index.lookup_path(&sibling) {
                return Some(path);
            }
        }
        self.index.resolve_asset(&file_name)
    }

    fn resolve_model_texture(&self, embedded_name: &str) -> Option<PathBuf> {
        let clean = embedded_name.replace('\\', "/");
        if clean.is_empty() {
            return None;
        }
        self.index.resolve_asset(&clean)
    }
}

#[derive(Clone, Copy)]
struct View {
    horizontal: (usize, f32),
    vertical: (usize, f32),
    depth: (usize, f32),
}

const FRONT_VIEW: View = View {
    horizontal: (0, 1.0),
    vertical: (2, 1.0),
    depth: (1, 1.0),
};
const SIDE_VIEW: View = View {
    horizontal: (1, 1.0),
    vertical: (2, 1.0),
    depth: (0, -1.0),
};
const TOP_VIEW: View = View {
    horizontal: (0, 1.0),
    vertical: (1, 1.0),
    depth: (2, 1.0),
};

struct PreparedBatch {
    triangles: Vec<[u32; 3]>,
    texture_slot: usize,
    blend_mode: u16,
    render_flags: u16,
}

struct PreparedModel {
    vertices: Vec<PreparedVertex>,
    batches: Vec<PreparedBatch>,
    texture_slots: Vec<TextureSlot>,
    primary_texture_slot: usize,
}

struct PreparedVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

struct TextureSlot {
    embedded_name: String,
    fallback: [u8; 3],
}

fn prepare_model(
    model_rel: &str,
    cache: &TextureCache,
) -> Result<Option<(PreparedModel, usize, usize)>, String> {
    let index = &cache.index;
    let model_path = index
        .lookup_path(model_rel)
        .ok_or_else(|| format!("model not found: {model_rel}"))?;
    let data = fs::read(&model_path).map_err(|error| format!("read {model_rel}: {error}"))?;
    let format =
        parse_m2(&mut Cursor::new(&data)).map_err(|error| format!("parse {model_rel}: {error}"))?;
    let model: &M2Model = format.model();
    let skin = if model.header.version <= 263 {
        model
            .parse_embedded_skin(&data, 0)
            .ok()
            .or_else(|| {
                model
                    .parse_all_embedded_skins(&data)
                    .ok()?
                    .into_iter()
                    .next()
            })
            .ok_or_else(|| format!("no embedded skin: {model_rel}"))?
    } else {
        let skin_path = index
            .find_skin(model_rel)
            .ok_or_else(|| format!("no external skin: {model_rel}"))?;
        let skin_data = fs::read(&skin_path).map_err(|error| format!("read skin: {error}"))?;
        SkinFile::parse(&mut Cursor::new(&skin_data))
            .map_err(|error| format!("parse skin for {model_rel}: {error}"))?
    };
    let vertices: Vec<PreparedVertex> = model
        .vertices
        .iter()
        .map(|vertex| PreparedVertex {
            position: [vertex.position.x, vertex.position.y, vertex.position.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            uv: [vertex.tex_coords.x, vertex.tex_coords.y],
        })
        .collect();
    if vertices.is_empty() {
        return Ok(None);
    }
    let texture_slots: Vec<TextureSlot> = model
        .textures
        .iter()
        .enumerate()
        .map(|(index, texture)| {
            let embedded_name = texture.filename.string.to_string_lossy().to_string();
            let fallback = fallback_color(&embedded_name, index);
            TextureSlot {
                embedded_name,
                fallback,
            }
        })
        .collect();
    let primary_texture_slot = model
        .textures
        .iter()
        .position(|texture| texture.texture_type as u32 == 2)
        .or_else(|| {
            model
                .textures
                .iter()
                .position(|texture| texture.filename.string.to_string_lossy().is_empty())
        })
        .unwrap_or(0);
    let lookup = &model.raw_data.texture_lookup_table;
    let tri_indices = skin.triangles();
    let mut batches = Vec::new();
    let mut saw_batch = false;
    for batch in skin.batches() {
        saw_batch = true;
        let Some(submesh) = skin.submeshes().get(batch.skin_section_index as usize) else {
            continue;
        };
        let start = submesh.triangle_start as usize;
        let count = submesh.triangle_count as usize;
        if start + count > tri_indices.len() {
            continue;
        }
        let texture_slot = lookup
            .get(batch.texture_combo_index as usize)
            .copied()
            .unwrap_or(batch.texture_combo_index) as usize;
        let (blend_mode, render_flags) = model
            .materials
            .get(batch.material_index as usize)
            .map_or((0, 0), |material| {
                (material.blend_mode.bits(), material.flags.bits())
            });
        let mut triangles = Vec::new();
        for chunk in tri_indices[start..start + count].as_chunks::<3>().0 {
            let a = chunk[0] as usize;
            let b = chunk[1] as usize;
            let c = chunk[2] as usize;
            if a < vertices.len() && b < vertices.len() && c < vertices.len() {
                triangles.push([a as u32, b as u32, c as u32]);
            }
        }
        if !triangles.is_empty() {
            batches.push(PreparedBatch {
                triangles,
                texture_slot,
                blend_mode,
                render_flags,
            });
        }
    }
    if batches.is_empty() && !saw_batch {
        let mut triangles = Vec::new();
        for chunk in tri_indices.as_chunks::<3>().0 {
            let a = chunk[0] as usize;
            let b = chunk[1] as usize;
            let c = chunk[2] as usize;
            if a < vertices.len() && b < vertices.len() && c < vertices.len() {
                triangles.push([a as u32, b as u32, c as u32]);
            }
        }
        if !triangles.is_empty() {
            batches.push(PreparedBatch {
                triangles,
                texture_slot: 0,
                blend_mode: 0,
                render_flags: 0,
            });
        }
    }
    if batches.is_empty() {
        return Ok(None);
    }
    Ok(Some((
        PreparedModel {
            vertices,
            batches,
            texture_slots,
            primary_texture_slot,
        },
        model.textures.len(),
        skin.batches().len(),
    )))
}

fn fallback_color(name: &str, index: usize) -> [u8; 3] {
    let lower = name.to_ascii_lowercase();
    if lower.contains("reflect") {
        [90, 105, 130]
    } else if lower.contains("gold") || lower.contains("yellow") {
        [180, 145, 70]
    } else if lower.contains("red") {
        [150, 60, 55]
    } else if lower.contains("blue") {
        [60, 95, 150]
    } else if lower.contains("green") {
        [70, 130, 70]
    } else if lower.contains("purple") {
        [105, 65, 135]
    } else {
        let seed = name.bytes().fold(index as u32 + 19, |acc, byte| {
            acc.wrapping_mul(37).wrapping_add(u32::from(byte))
        });
        [
            90 + (seed & 0x5F) as u8,
            90 + ((seed >> 8) & 0x5F) as u8,
            90 + ((seed >> 16) & 0x5F) as u8,
        ]
    }
}

fn sample_texture(texture: &Texture, u: f32, v: f32) -> [f32; 4] {
    let x = u.rem_euclid(1.0) * texture.width as f32 - 0.5;
    let y = v.rem_euclid(1.0) * texture.height as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = ix.rem_euclid(texture.width as i32) as usize;
        let wy = iy.rem_euclid(texture.height as i32) as usize;
        texture.pixels[wy * texture.width + wx]
    };
    let c00 = sample(x0, y0);
    let c10 = sample(x0 + 1, y0);
    let c01 = sample(x0, y0 + 1);
    let c11 = sample(x0 + 1, y0 + 1);
    let mut out = [0.0; 4];
    for channel in 0..4 {
        let top = f32::from(c00[channel]) * (1.0 - fx) + f32::from(c10[channel]) * fx;
        let bottom = f32::from(c01[channel]) * (1.0 - fx) + f32::from(c11[channel]) * fx;
        out[channel] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

struct RenderBatch<'a> {
    triangles: &'a [[u32; 3]],
    texture: Option<Rc<Texture>>,
    fallback: [u8; 3],
    blend_mode: u16,
    render_flags: u16,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn render_view(
    model: &PreparedModel,
    batches: &[RenderBatch<'_>],
    view: View,
    size: u32,
) -> RgbImage {
    let mut image = RgbImage::from_pixel(size, size, Rgb([18, 18, 22]));
    let project_raw = |point: [f32; 3]| -> (f32, f32, f32) {
        (
            point[view.horizontal.0] * view.horizontal.1,
            point[view.vertical.0] * view.vertical.1,
            point[view.depth.0] * view.depth.1,
        )
    };
    let mut min_h = f32::INFINITY;
    let mut max_h = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    for vertex in &model.vertices {
        let (h, v, _) = project_raw(vertex.position);
        min_h = min_h.min(h);
        max_h = max_h.max(h);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    }
    let span_h = (max_h - min_h).max(1e-4);
    let span_v = (max_v - min_v).max(1e-4);
    let margin = (size as f32 * 0.06).max(2.0);
    let scale = ((size as f32 - 2.0 * margin) / span_h).min((size as f32 - 2.0 * margin) / span_v);
    let center_h = (min_h + max_h) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let screen: Vec<(f32, f32, f32)> = model
        .vertices
        .iter()
        .map(|vertex| {
            let (h, v, d) = project_raw(vertex.position);
            (
                (h - center_h) * scale + size as f32 * 0.5,
                -(v - center_v) * scale + size as f32 * 0.5,
                d,
            )
        })
        .collect();
    let pixel_count = (size * size) as usize;
    let mut depth_buffer = vec![f32::NEG_INFINITY; pixel_count];
    let mut color_buffer = vec![BACKGROUND; pixel_count];
    let light = [0.35_f32, 0.45_f32, 0.82_f32];
    let light_len = dot(light, light).sqrt();
    let light = [
        light[0] / light_len,
        light[1] / light_len,
        light[2] / light_len,
    ];

    // Opaque and alpha-tested batches first, then blended batches.
    let mut passes: [Vec<&RenderBatch<'_>>; 2] = [Vec::new(), Vec::new()];
    for batch in batches {
        if matches!(batch.blend_mode, 0 | 1) {
            passes[0].push(batch);
        } else {
            passes[1].push(batch);
        }
    }
    for (pass_index, pass) in passes.iter().enumerate() {
        for batch in pass {
            let opaque = pass_index == 0;
            for triangle in batch.triangles {
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                if a >= screen.len() || b >= screen.len() || c >= screen.len() {
                    continue;
                }
                let sp0 = screen[a];
                let sp1 = screen[b];
                let sp2 = screen[c];
                let area = (sp1.0 - sp0.0) * (sp2.1 - sp0.1) - (sp1.1 - sp0.1) * (sp2.0 - sp0.0);
                if area.abs() < 1e-5 {
                    continue;
                }
                let min_x = sp0.0.min(sp1.0).min(sp2.0).floor().max(0.0) as i32;
                let max_x = sp0.0.max(sp1.0).max(sp2.0).ceil().min(size as f32 - 1.0) as i32;
                let min_y = sp0.1.min(sp1.1).min(sp2.1).floor().max(0.0) as i32;
                let max_y = sp0.1.max(sp1.1).max(sp2.1).ceil().min(size as f32 - 1.0) as i32;
                let vertices = [&model.vertices[a], &model.vertices[b], &model.vertices[c]];
                let face_normal = normal_of(
                    vertices[0].position,
                    vertices[1].position,
                    vertices[2].position,
                );
                for y in min_y..=max_y {
                    let py = y as f32 + 0.5;
                    for x in min_x..=max_x {
                        let px = x as f32 + 0.5;
                        let w0 = ((sp1.0 - px) * (sp2.1 - py) - (sp1.1 - py) * (sp2.0 - px)) / area;
                        let w1 = ((sp2.0 - px) * (sp0.1 - py) - (sp2.1 - py) * (sp0.0 - px)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                            continue;
                        }
                        let depth = w0 * sp0.2 + w1 * sp1.2 + w2 * sp2.2;
                        let pixel = (y as u32 * size + x as u32) as usize;
                        if depth <= depth_buffer[pixel] {
                            continue;
                        }
                        let u = w0 * vertices[0].uv[0]
                            + w1 * vertices[1].uv[0]
                            + w2 * vertices[2].uv[0];
                        let v = w0 * vertices[0].uv[1]
                            + w1 * vertices[1].uv[1]
                            + w2 * vertices[2].uv[1];
                        let mut sample = if let Some(texture) = &batch.texture {
                            sample_texture(texture, u, v)
                        } else {
                            [
                                f32::from(batch.fallback[0]),
                                f32::from(batch.fallback[1]),
                                f32::from(batch.fallback[2]),
                                255.0,
                            ]
                        };
                        if batch.blend_mode == 1 && sample[3] < 127.5 {
                            continue;
                        }
                        let normal = [
                            w0 * vertices[0].normal[0]
                                + w1 * vertices[1].normal[0]
                                + w2 * vertices[2].normal[0],
                            w0 * vertices[0].normal[1]
                                + w1 * vertices[1].normal[1]
                                + w2 * vertices[2].normal[1],
                            w0 * vertices[0].normal[2]
                                + w1 * vertices[1].normal[2]
                                + w2 * vertices[2].normal[2],
                        ];
                        let normal_len = dot(normal, normal).sqrt();
                        let normal = if normal_len > 0.01 {
                            [
                                normal[0] / normal_len,
                                normal[1] / normal_len,
                                normal[2] / normal_len,
                            ]
                        } else {
                            face_normal
                        };
                        let unlit = batch.render_flags & 0x0001 != 0;
                        let shade = if unlit {
                            1.0
                        } else {
                            0.55 + 0.45 * dot(normal, light).abs().min(1.0)
                        };
                        for value in &mut sample[..3] {
                            *value *= shade;
                        }
                        let alpha = (sample[3] / 255.0).clamp(0.0, 1.0);
                        let dst = &mut color_buffer[pixel];
                        if opaque {
                            dst[0] = sample[0].clamp(0.0, 255.0);
                            dst[1] = sample[1].clamp(0.0, 255.0);
                            dst[2] = sample[2].clamp(0.0, 255.0);
                            depth_buffer[pixel] = depth;
                        } else if batch.blend_mode == 2 || batch.blend_mode == 3 {
                            for channel in 0..3 {
                                dst[channel] =
                                    dst[channel] * (1.0 - alpha) + sample[channel] * alpha;
                            }
                        } else if batch.blend_mode == 4 || batch.blend_mode == 7 {
                            for channel in 0..3 {
                                dst[channel] = (dst[channel] + sample[channel] * alpha).min(255.0);
                            }
                        } else if batch.blend_mode == 5 {
                            for channel in 0..3 {
                                dst[channel] = dst[channel] * sample[channel] / 255.0;
                            }
                        } else if batch.blend_mode == 6 {
                            for channel in 0..3 {
                                dst[channel] =
                                    (dst[channel] * sample[channel] * 2.0 / 255.0).min(255.0);
                            }
                        } else {
                            for channel in 0..3 {
                                dst[channel] =
                                    dst[channel] * (1.0 - alpha) + sample[channel] * alpha;
                            }
                        }
                    }
                }
            }
        }
    }
    for (index, color) in color_buffer.iter().enumerate() {
        let x = (index % size as usize) as u32;
        let y = (index / size as usize) as u32;
        image.put_pixel(
            x,
            y,
            Rgb([
                color[0].clamp(0.0, 255.0) as u8,
                color[1].clamp(0.0, 255.0) as u8,
                color[2].clamp(0.0, 255.0) as u8,
            ]),
        );
    }
    image
}

fn normal_of(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let len = dot(n, n).sqrt().max(1e-6);
    [n[0] / len, n[1] / len, n[2] / len]
}

fn combine_views(front: RgbImage, side: RgbImage, top: RgbImage) -> RgbImage {
    let width = front.width() + side.width() + top.width();
    let height = front.height();
    let mut combined = RgbImage::from_pixel(width, height, Rgb([10, 10, 12]));
    image::imageops::overlay(&mut combined, &front, 0, 0);
    image::imageops::overlay(&mut combined, &side, i64::from(front.width()), 0);
    image::imageops::overlay(
        &mut combined,
        &top,
        i64::from(front.width() + side.width()),
        0,
    );
    combined
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    let index = AssetIndex::new(&options.assets_root)?;
    let mut texture_cache = TextureCache::new(index);
    let manifest = fs::read_to_string(&options.manifest)?;
    let mut results = options.results.as_ref().map(|path| {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::File::create(path).expect("create results file")
    });
    let mut last_model_rel = String::new();
    let mut last_prepared: Option<PreparedModel> = None;
    let mut rendered = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;
    let mut missing_textures = 0usize;
    use std::io::Write;
    for line in manifest.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(limit) = options.limit
            && rendered + failed >= limit
        {
            break;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 4 {
            failed += 1;
            if let Some(file) = results.as_mut() {
                writeln!(file, "ERROR\t\tinvalid manifest row")?;
            }
            continue;
        }
        let (out_rel, model_rel, override_0, override_1) =
            (fields[0], fields[1], fields[2], fields[3]);
        if model_rel != last_model_rel {
            match prepare_model(model_rel, &texture_cache) {
                Ok(Some((prepared, _textures, _batches))) => {
                    last_prepared = Some(prepared);
                    last_model_rel = model_rel.to_string();
                }
                Ok(None) => {
                    last_prepared = None;
                    last_model_rel = model_rel.to_string();
                    skipped += 1;
                    if let Some(file) = results.as_mut() {
                        writeln!(file, "SKIP\t{out_rel}\t{model_rel}\tempty model")?;
                    }
                    continue;
                }
                Err(error) => {
                    last_prepared = None;
                    last_model_rel.clear();
                    failed += 1;
                    if let Some(file) = results.as_mut() {
                        writeln!(file, "ERROR\t{out_rel}\t{error}")?;
                    }
                    continue;
                }
            }
        }
        let Some(prepared) = last_prepared.as_ref() else {
            skipped += 1;
            if let Some(file) = results.as_mut() {
                writeln!(file, "SKIP\t{out_rel}\t{model_rel}\tempty model")?;
            }
            continue;
        };
        let mut texture_paths: Vec<Option<PathBuf>> =
            Vec::with_capacity(prepared.texture_slots.len());
        for (slot_index, slot) in prepared.texture_slots.iter().enumerate() {
            let override_name = if slot_index == prepared.primary_texture_slot {
                override_0
            } else if slot_index == prepared.primary_texture_slot + 1 && !override_1.is_empty() {
                override_1
            } else {
                ""
            };
            let mut path = None;
            if !override_name.is_empty() {
                path = texture_cache.resolve_texture_name(model_rel, override_name);
            }
            if path.is_none() && !slot.embedded_name.is_empty() {
                path = texture_cache.resolve_model_texture(&slot.embedded_name);
            }
            if path.is_none() && !override_name.is_empty() {
                path = texture_cache.resolve_model_texture(override_name);
            }
            texture_paths.push(path);
        }
        let loaded: Vec<Option<Rc<Texture>>> = texture_paths
            .iter()
            .map(|path| {
                path.as_deref()
                    .and_then(|path| texture_cache.get_path(path))
            })
            .collect();
        let loaded_textures = loaded.iter().filter(|texture| texture.is_some()).count();
        let missing_for_job = prepared
            .texture_slots
            .iter()
            .enumerate()
            .filter(|(slot_index, _)| loaded.get(*slot_index).is_none_or(Option::is_none))
            .count();
        let mut render_batches = Vec::with_capacity(prepared.batches.len());
        for batch in &prepared.batches {
            let texture = loaded.get(batch.texture_slot).cloned().flatten();
            // Missing effect textures (glow/flame/particle layers) must be
            // skipped; drawing an opaque fallback plane hides the item.
            if texture.is_none() && (!matches!(batch.blend_mode, 0 | 1) || batch.texture_slot != 0)
            {
                continue;
            }
            let slot = prepared.texture_slots.get(batch.texture_slot);
            render_batches.push(RenderBatch {
                triangles: &batch.triangles,
                texture,
                fallback: slot.map_or([130, 130, 130], |slot| slot.fallback),
                blend_mode: batch.blend_mode,
                render_flags: batch.render_flags,
            });
        }
        let front = render_view(prepared, &render_batches, FRONT_VIEW, options.size);
        let side = render_view(prepared, &render_batches, SIDE_VIEW, options.size);
        let top = render_view(prepared, &render_batches, TOP_VIEW, options.size);
        let combined = combine_views(front, side, top);
        let out_path = options.out_dir.join(out_rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        combined.save(&out_path)?;
        let triangles: usize = prepared
            .batches
            .iter()
            .map(|batch| batch.triangles.len())
            .sum();
        missing_textures += missing_for_job;
        rendered += 1;
        if let Some(file) = results.as_mut() {
            let missing_names: Vec<String> = prepared
                .texture_slots
                .iter()
                .enumerate()
                .filter(|(slot_index, _)| loaded.get(*slot_index).is_none_or(Option::is_none))
                .map(|(slot_index, slot)| {
                    if slot_index == prepared.primary_texture_slot && !override_0.is_empty() {
                        override_0.to_string()
                    } else if slot_index == prepared.primary_texture_slot + 1
                        && !override_1.is_empty()
                    {
                        override_1.to_string()
                    } else {
                        slot.embedded_name.clone()
                    }
                })
                .collect();
            writeln!(
                file,
                "OK\t{out_rel}\t{model_rel}\t{triangles}\t{loaded_textures}/{}\t{missing_for_job}\t{}",
                prepared.texture_slots.len(),
                missing_names.join(",")
            )?;
        }
        if rendered.is_multiple_of(250) {
            eprintln!(
                "rendered {rendered} items (failed={failed}, missing_texture_slots={missing_textures})"
            );
        }
    }
    println!(
        "m2_item_render: rendered={rendered} skipped={skipped} failed={failed} missing_texture_slots={missing_textures}"
    );
    Ok(())
}
