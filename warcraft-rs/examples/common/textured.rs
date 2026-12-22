//! Shared textured software rasterizer for standalone M2 and WMO rendering.

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use image::{Rgb, RgbImage};
use wow_blp::convert::blp_to_image;
use wow_blp::parser::parse_blp;
use wow_m2::effects::{BlendOp, TextureMapping, UvTransform, combine_samples, sphere_map_uv};
use wow_mpq::Archive;

use super::{View, combine_side_by_side};

/// Decoded BLP texture used by the standalone renderers.
#[derive(Clone)]
pub struct Texture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

/// Texture loader backed by MPQ archives and/or a raw extracted directory tree.
pub struct TextureSource {
    archives: Vec<Archive>,
    files: HashMap<String, PathBuf>,
    basenames: HashMap<String, PathBuf>,
    cache: HashMap<String, Option<Rc<Texture>>>,
}

fn collect_files(
    root: &Path,
    dir: &Path,
    files: &mut HashMap<String, PathBuf>,
    basenames: &mut HashMap<String, PathBuf>,
) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, files, basenames)?;
            continue;
        }
        let relative = path.strip_prefix(root)?;
        let key = relative
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_ascii_lowercase();
        if let Some(base) = key.rsplit('/').next() {
            basenames
                .entry(base.to_string())
                .or_insert_with(|| path.clone());
        }
        files.entry(key).or_insert(path);
    }
    Ok(())
}

impl TextureSource {
    fn new(archives: &[PathBuf], assets_root: Option<&Path>) -> Result<Self, Box<dyn Error>> {
        let mut opened = Vec::with_capacity(archives.len());
        for path in archives {
            opened
                .push(Archive::open(path).map_err(|error| format!("{}: {error}", path.display()))?);
        }
        let mut files = HashMap::new();
        let mut basenames = HashMap::new();
        if let Some(root) = assets_root {
            collect_files(root, root, &mut files, &mut basenames)?;
        }
        Ok(Self {
            archives: opened,
            files,
            basenames,
            cache: HashMap::new(),
        })
    }

    fn read_file(&mut self, name: &str) -> Option<Vec<u8>> {
        let key = name
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_ascii_lowercase();
        if let Some(path) = self.files.get(&key)
            && let Ok(bytes) = fs::read(path)
        {
            return Some(bytes);
        }
        if let Some(base) = key.rsplit('/').next()
            && let Some(path) = self.basenames.get(base)
            && let Ok(bytes) = fs::read(path)
        {
            return Some(bytes);
        }
        let archive_name = name.replace('/', "\\");
        for archive in &mut self.archives {
            if let Ok(bytes) = archive.read_file(&archive_name) {
                return Some(bytes);
            }
        }
        None
    }

    fn load(&mut self, name: &str) -> Option<Rc<Texture>> {
        let key = name
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_ascii_lowercase();
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let texture = self.read_file(name).and_then(|bytes| {
            let blp = parse_blp(&bytes).ok()?;
            let image = blp_to_image(&blp, 0).ok()?.to_rgba8();
            let width = image.width() as usize;
            let height = image.height() as usize;
            if width == 0 || height == 0 {
                return None;
            }
            Some(Rc::new(Texture {
                width,
                height,
                pixels: image.pixels().map(|pixel| pixel.0).collect(),
            }))
        });
        self.cache.insert(key, texture.clone());
        texture
    }
}

/// Initialize a texture source from MPQ archives and/or a raw directory tree.
pub fn texture_source(
    archives: &[PathBuf],
    assets_root: Option<&Path>,
) -> Result<TextureSource, Box<dyn Error>> {
    TextureSource::new(archives, assets_root)
}

/// Load a texture by embedded path; returns the texture and a fallback color.
pub fn load_texture(
    source: &mut TextureSource,
    name: &str,
    index: usize,
) -> (Option<Rc<Texture>>, [u8; 3]) {
    let texture = source.load(name);
    (texture, fallback_color(name, index))
}

fn fallback_color(name: &str, index: usize) -> [u8; 3] {
    let lower = name.to_ascii_lowercase();
    if lower.contains("gold") || lower.contains("yellow") {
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

/// Vertex consumed by the textured rasterizer.
#[derive(Clone, Copy)]
pub struct MeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub uv2: Option<[f32; 2]>,
}

/// One texture layer of a batch.
#[derive(Clone)]
pub struct MeshLayer {
    pub texture: Option<Rc<Texture>>,
    pub fallback: [u8; 3],
    pub mapping: TextureMapping,
    pub uv_transform: UvTransform,
}

/// Textured render batch.
#[derive(Clone)]
pub struct MeshBatch {
    pub triangles: Vec<[u32; 3]>,
    pub layers: Vec<MeshLayer>,
    pub blend: BlendOp,
    pub unlit: bool,
    pub two_sided: bool,
    pub color: [f32; 3],
    pub alpha: f32,
    pub shader_id: u16,
}

/// Billboard particle sample.
#[derive(Clone)]
pub struct MeshParticle {
    pub position: [f32; 3],
    pub size: f32,
    pub size_y: f32,
    pub rotation: f32,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
    pub color: [f32; 3],
    pub alpha: f32,
    pub texture: Option<Rc<Texture>>,
    pub fallback: [u8; 3],
    pub blend: BlendOp,
}

/// Ribbon trail segment.
#[derive(Clone)]
pub struct MeshRibbon {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub half_width: f32,
    pub height_above: f32,
    pub height_below: f32,
    pub uv_start: [f32; 2],
    pub uv_end: [f32; 2],
    pub color: [f32; 3],
    pub alpha: f32,
    pub texture: Option<Rc<Texture>>,
    pub fallback: [u8; 3],
    pub blend: BlendOp,
}

/// Debug marker displayed by the standalone textured renderers.
#[derive(Clone, Copy)]
pub struct DebugMarker {
    pub position: [f32; 3],
    pub color: [u8; 3],
    pub size: f32,
}

/// Debug line segment displayed by the standalone textured renderers.
#[derive(Clone, Copy)]
pub struct DebugSegment {
    pub start: [f32; 3],
    pub end: [f32; 3],
    pub color: [u8; 3],
}

/// Complete scene for standalone model/WMO rendering.
#[derive(Default)]
pub struct TexturedMesh {
    pub vertices: Vec<MeshVertex>,
    pub batches: Vec<MeshBatch>,
    pub particles: Vec<MeshParticle>,
    pub ribbons: Vec<MeshRibbon>,
    pub debug_markers: Vec<DebugMarker>,
    pub debug_segments: Vec<DebugSegment>,
}

fn sample_texture(texture: &Texture, u: f32, v: f32) -> [f32; 4] {
    if texture.width == 0 || texture.height == 0 {
        return [0.0; 4];
    }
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

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normal_of(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = dot(n, n).sqrt().max(1e-6);
    [n[0] / length, n[1] / length, n[2] / length]
}

fn rasterize_triangle(
    points: [(f32, f32, f32); 3],
    width: u32,
    height: u32,
    mut visit: impl FnMut(u32, u32, f32, [f32; 3]),
) {
    let [p0, p1, p2] = points;
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
    if area.abs() < 1e-5 {
        return;
    }
    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min(width as f32 - 1.0) as i32;
    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min(height as f32 - 1.0) as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = ((p1.0 - px) * (p2.1 - py) - (p1.1 - py) * (p2.0 - px)) / area;
            let w1 = ((p2.0 - px) * (p0.1 - py) - (p2.1 - py) * (p0.0 - px)) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -0.001 && w1 >= -0.001 && w2 >= -0.001 {
                let depth = w0 * p0.2 + w1 * p1.2 + w2 * p2.2;
                visit(x as u32, y as u32, depth, [w0, w1, w2]);
            }
        }
    }
}

fn view_basis(view: View) -> ([f32; 3], [f32; 3], [f32; 3]) {
    let axis = |index: usize, sign: f32| -> [f32; 3] {
        let mut value = [0.0; 3];
        value[index] = sign;
        value
    };
    (
        axis(view.horizontal.0, view.horizontal.1),
        axis(view.vertical.0, view.vertical.1),
        axis(view.depth.0, view.depth.1),
    )
}

/// Render one orthographic view with textures, blending, lighting, particles,
/// and ribbons.
pub fn render_textured_view(mesh: &TexturedMesh, view: View, width: u32, height: u32) -> RgbImage {
    let mut image = RgbImage::from_pixel(width, height, Rgb([18, 18, 22]));
    let (right, up, to_camera) = view_basis(view);
    let project = |point: [f32; 3]| -> (f32, f32, f32) {
        (dot(point, right), dot(point, up), dot(point, to_camera))
    };
    let mut min_h = f32::INFINITY;
    let mut max_h = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut visit = |point: [f32; 3]| {
        let (h, v, _) = project(point);
        min_h = min_h.min(h);
        max_h = max_h.max(h);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    };
    for vertex in &mesh.vertices {
        visit(vertex.position);
    }
    for particle in &mesh.particles {
        let half = particle.size.max(particle.size_y) * 0.5;
        visit([
            particle.position[0] - half,
            particle.position[1] - half,
            particle.position[2] - half,
        ]);
        visit([
            particle.position[0] + half,
            particle.position[1] + half,
            particle.position[2] + half,
        ]);
    }
    for ribbon in &mesh.ribbons {
        visit(ribbon.start);
        visit(ribbon.end);
    }
    if !min_h.is_finite() {
        return image;
    }
    let span_h = (max_h - min_h).max(1e-4);
    let span_v = (max_v - min_v).max(1e-4);
    let margin = (width.min(height) as f32 * 0.06).max(2.0);
    let scale =
        ((width as f32 - 2.0 * margin) / span_h).min((height as f32 - 2.0 * margin) / span_v);
    let center_h = (min_h + max_h) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let project_screen = |point: [f32; 3]| -> (f32, f32, f32) {
        let (h, v, d) = project(point);
        (
            (h - center_h) * scale + width as f32 * 0.5,
            -(v - center_v) * scale + height as f32 * 0.5,
            d,
        )
    };
    let screen: Vec<(f32, f32, f32)> = mesh
        .vertices
        .iter()
        .map(|vertex| project_screen(vertex.position))
        .collect();
    let pixel_count = (width * height) as usize;
    let mut depth_buffer = vec![f32::NEG_INFINITY; pixel_count];
    let mut color_buffer = vec![[18.0_f32, 18.0, 22.0]; pixel_count];
    let light = [0.35_f32, 0.45_f32, 0.82_f32];
    let light_length = dot(light, light).sqrt();
    let light = [
        light[0] / light_length,
        light[1] / light_length,
        light[2] / light_length,
    ];

    let mut passes: [Vec<&MeshBatch>; 2] = [Vec::new(), Vec::new()];
    for batch in &mesh.batches {
        if batch.blend.is_transparent() {
            passes[1].push(batch);
        } else {
            passes[0].push(batch);
        }
    }
    for (pass_index, pass) in passes.iter().enumerate() {
        let opaque = pass_index == 0;
        for batch in pass {
            let two_sided = batch.two_sided || batch.blend.is_transparent();
            let unlit = batch.unlit || batch.blend.disables_lighting();
            for triangle in &batch.triangles {
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                if a >= mesh.vertices.len() || b >= mesh.vertices.len() || c >= mesh.vertices.len()
                {
                    continue;
                }
                let vertices = [&mesh.vertices[a], &mesh.vertices[b], &mesh.vertices[c]];
                let face_normal = normal_of(
                    vertices[0].position,
                    vertices[1].position,
                    vertices[2].position,
                );
                if !two_sided && dot(face_normal, to_camera) <= 0.0 {
                    continue;
                }
                let env_uvs = batch
                    .layers
                    .iter()
                    .any(|layer| layer.mapping == TextureMapping::EnvironmentMap)
                    .then(|| {
                        [
                            sphere_map_uv(vertices[0].normal, right, up, to_camera),
                            sphere_map_uv(vertices[1].normal, right, up, to_camera),
                            sphere_map_uv(vertices[2].normal, right, up, to_camera),
                        ]
                    });
                let layer_uvs: Vec<[[f32; 2]; 3]> = batch
                    .layers
                    .iter()
                    .map(|layer| {
                        if layer.mapping == TextureMapping::EnvironmentMap {
                            return env_uvs.unwrap_or([[0.0; 2]; 3]);
                        }
                        let mut uvs = [[0.0f32; 2]; 3];
                        for (index, vertex) in vertices.iter().enumerate() {
                            let base = match layer.mapping {
                                TextureMapping::Uv1 => vertex.uv2.unwrap_or(vertex.uv),
                                _ => vertex.uv,
                            };
                            uvs[index] = layer.uv_transform.apply(base);
                        }
                        uvs
                    })
                    .collect();
                let points = [screen[a], screen[b], screen[c]];
                rasterize_triangle(points, width, height, |x, y, depth, weights| {
                    let pixel = (y * width + x) as usize;
                    if if opaque {
                        depth <= depth_buffer[pixel]
                    } else {
                        depth + 1e-4 < depth_buffer[pixel]
                    } {
                        return;
                    }
                    if batch.layers.is_empty() {
                        return;
                    }
                    let samples: Vec<[f32; 4]> = batch
                        .layers
                        .iter()
                        .enumerate()
                        .map(|(layer_index, layer)| {
                            let uvs = &layer_uvs[layer_index];
                            let u = weights[0] * uvs[0][0]
                                + weights[1] * uvs[1][0]
                                + weights[2] * uvs[2][0];
                            let v = weights[0] * uvs[0][1]
                                + weights[1] * uvs[1][1]
                                + weights[2] * uvs[2][1];
                            if let Some(texture) = &layer.texture {
                                sample_texture(texture, u, v)
                            } else {
                                [
                                    f32::from(layer.fallback[0]),
                                    f32::from(layer.fallback[1]),
                                    f32::from(layer.fallback[2]),
                                    255.0,
                                ]
                            }
                        })
                        .collect();
                    let (mut color, texture_alpha) = combine_samples(&samples, batch.shader_id);
                    if batch.blend == BlendOp::AlphaKey && texture_alpha < 0.5 {
                        return;
                    }
                    let normal = [
                        weights[0] * vertices[0].normal[0]
                            + weights[1] * vertices[1].normal[0]
                            + weights[2] * vertices[2].normal[0],
                        weights[0] * vertices[0].normal[1]
                            + weights[1] * vertices[1].normal[1]
                            + weights[2] * vertices[2].normal[1],
                        weights[0] * vertices[0].normal[2]
                            + weights[1] * vertices[1].normal[2]
                            + weights[2] * vertices[2].normal[2],
                    ];
                    let normal_length = dot(normal, normal).sqrt();
                    let normal = if normal_length > 0.01 {
                        [
                            normal[0] / normal_length,
                            normal[1] / normal_length,
                            normal[2] / normal_length,
                        ]
                    } else {
                        face_normal
                    };
                    let shade = if unlit {
                        1.0
                    } else {
                        0.55 + 0.45 * dot(normal, light).abs().min(1.0)
                    };
                    for (color_channel, batch_channel) in color.iter_mut().zip(batch.color) {
                        *color_channel *= shade * batch_channel;
                    }
                    if opaque {
                        color_buffer[pixel] = color;
                        depth_buffer[pixel] = depth;
                    } else {
                        color_buffer[pixel] = batch.blend.blend_rgb(
                            color_buffer[pixel],
                            color,
                            texture_alpha,
                            batch.alpha,
                        );
                    }
                });
            }
        }
    }

    // Ribbon emitters.
    for ribbon in &mesh.ribbons {
        let start = project_screen(ribbon.start);
        let end = project_screen(ribbon.end);
        let dx = end.0 - start.0;
        let dy = end.1 - start.1;
        let length = (dx * dx + dy * dy).sqrt();
        if length < 1e-4 {
            continue;
        }
        let nx = -dy / length;
        let ny = dx / length;
        let (above, below) = if ribbon.height_above > 0.0 || ribbon.height_below > 0.0 {
            (ribbon.height_above, ribbon.height_below)
        } else {
            (ribbon.half_width, ribbon.half_width)
        };
        let hb = below * scale;
        let ha = above * scale;
        let p0 = (start.0 + nx * hb, start.1 + ny * hb, start.2);
        let p1 = (start.0 - nx * ha, start.1 - ny * ha, start.2);
        let p2 = (end.0 + nx * hb, end.1 + ny * hb, end.2);
        let p3 = (end.0 - nx * ha, end.1 - ny * ha, end.2);
        let uv0 = ribbon.uv_start;
        let uv1 = [ribbon.uv_start[0], ribbon.uv_end[1]];
        let uv2 = [ribbon.uv_end[0], ribbon.uv_start[1]];
        let uv3 = ribbon.uv_end;
        for (points, uvs) in [
            ([p0, p1, p2], [uv0, uv1, uv2]),
            ([p1, p3, p2], [uv1, uv3, uv2]),
        ] {
            rasterize_triangle(points, width, height, |x, y, depth, weights| {
                let pixel = (y * width + x) as usize;
                if depth + 1e-4 < depth_buffer[pixel] {
                    return;
                }
                let u = weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
                let v = weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
                let (sample, texture_alpha) = if let Some(texture) = &ribbon.texture {
                    let sample = sample_texture(texture, u, v);
                    ([sample[0], sample[1], sample[2]], sample[3] / 255.0)
                } else {
                    (
                        [
                            f32::from(ribbon.fallback[0]),
                            f32::from(ribbon.fallback[1]),
                            f32::from(ribbon.fallback[2]),
                        ],
                        1.0,
                    )
                };
                if ribbon.blend == BlendOp::AlphaKey && texture_alpha < 0.5 {
                    return;
                }
                let color = [
                    sample[0] * ribbon.color[0],
                    sample[1] * ribbon.color[1],
                    sample[2] * ribbon.color[2],
                ];
                color_buffer[pixel] =
                    ribbon
                        .blend
                        .blend_rgb(color_buffer[pixel], color, texture_alpha, ribbon.alpha);
            });
        }
    }

    // Particle emitters.
    let mut particles: Vec<&MeshParticle> = mesh.particles.iter().collect();
    particles.sort_by(|a, b| {
        let da = project(a.position).2;
        let db = project(b.position).2;
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    for particle in particles {
        let center = project_screen(particle.position);
        let px_w = (particle.size * scale).max(1.0);
        let px_h = (particle.size_y * scale).max(1.0);
        let (sin, cos) = particle.rotation.sin_cos();
        let extent_x = px_w * 0.5 * cos.abs() + px_h * 0.5 * sin.abs();
        let extent_y = px_w * 0.5 * sin.abs() + px_h * 0.5 * cos.abs();
        let min_x = (center.0 - extent_x).floor().max(0.0) as i32;
        let max_x =
            ((center.0 + extent_x).ceil().min(width as f32) as i32 - 1).min(width as i32 - 1);
        let min_y = (center.1 - extent_y).floor().max(0.0) as i32;
        let max_y =
            ((center.1 + extent_y).ceil().min(height as f32) as i32 - 1).min(height as i32 - 1);
        if max_x < min_x || max_y < min_y {
            continue;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - center.0;
                let dy = y as f32 + 0.5 - center.1;
                let local_x = dx * cos + dy * sin;
                let local_y = -dx * sin + dy * cos;
                let u = local_x / px_w + 0.5;
                let v = local_y / px_h + 0.5;
                if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                    continue;
                }
                let pixel = (y as u32 * width + x as u32) as usize;
                if center.2 + 1e-4 < depth_buffer[pixel] {
                    continue;
                }
                let sample_u = particle.uv_min[0] + u * (particle.uv_max[0] - particle.uv_min[0]);
                let sample_v = particle.uv_min[1] + v * (particle.uv_max[1] - particle.uv_min[1]);
                let (sample, texture_alpha) = if let Some(texture) = &particle.texture {
                    let sample = sample_texture(texture, sample_u, sample_v);
                    ([sample[0], sample[1], sample[2]], sample[3] / 255.0)
                } else {
                    (
                        [
                            f32::from(particle.fallback[0]),
                            f32::from(particle.fallback[1]),
                            f32::from(particle.fallback[2]),
                        ],
                        1.0,
                    )
                };
                if particle.blend == BlendOp::AlphaKey && texture_alpha < 0.5 {
                    continue;
                }
                let color = [
                    sample[0] * particle.color[0],
                    sample[1] * particle.color[1],
                    sample[2] * particle.color[2],
                ];
                color_buffer[pixel] = particle.blend.blend_rgb(
                    color_buffer[pixel],
                    color,
                    texture_alpha,
                    particle.alpha,
                );
            }
        }
    }

    for segment in &mesh.debug_segments {
        let a = project_screen(segment.start);
        let b = project_screen(segment.end);
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let x = (a.0 + dx * t).round() as i32;
            let y = (a.1 + dy * t).round() as i32;
            if x >= 0 && y >= 0 && x < width as i32 && y < height as i32 {
                let pixel = (y as u32 * width + x as u32) as usize;
                color_buffer[pixel] = [
                    f32::from(segment.color[0]),
                    f32::from(segment.color[1]),
                    f32::from(segment.color[2]),
                ];
            }
        }
    }
    for marker in &mesh.debug_markers {
        let point = project_screen(marker.position);
        let cx = point.0.round() as i32;
        let cy = point.1.round() as i32;
        let radius = if marker.size <= 0.5 {
            0
        } else {
            marker.size.round() as i32
        };
        let color = [
            f32::from(marker.color[0]),
            f32::from(marker.color[1]),
            f32::from(marker.color[2]),
        ];
        for offset in -radius..=radius {
            for (x, y) in [(cx + offset, cy), (cx, cy + offset)] {
                if x >= 0 && y >= 0 && x < width as i32 && y < height as i32 {
                    let pixel = (y as u32 * width + x as u32) as usize;
                    color_buffer[pixel] = color;
                }
            }
        }
    }

    for (index, color) in color_buffer.iter().enumerate() {
        let x = (index % width as usize) as u32;
        let y = (index / width as usize) as u32;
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

/// Render a model side view and a true front view, then combine them.
///
/// M2 models face +X with +Z up. The left panel is the side profile; the
/// right panel looks from +X so the creature faces the camera.
#[allow(dead_code)]
pub fn render_textured_model_views(mesh: &TexturedMesh, width: u32, height: u32) -> RgbImage {
    let side = render_textured_view(
        mesh,
        View {
            horizontal: (0, 1.0),
            vertical: (2, 1.0),
            depth: (1, 1.0),
        },
        width,
        height,
    );
    let front = render_textured_view(
        mesh,
        View {
            horizontal: (1, 1.0),
            vertical: (2, 1.0),
            depth: (0, 1.0),
        },
        width,
        height,
    );
    combine_side_by_side(&side, &front)
}

/// Render front and side views of a textured mesh and combine them.
#[allow(dead_code)]
pub fn render_textured_two_views(mesh: &TexturedMesh, width: u32, height: u32) -> RgbImage {
    let front = render_textured_view(
        mesh,
        View {
            horizontal: (0, 1.0),
            vertical: (2, 1.0),
            depth: (1, 1.0),
        },
        width,
        height,
    );
    let side = render_textured_view(
        mesh,
        View {
            horizontal: (1, 1.0),
            vertical: (2, 1.0),
            depth: (0, -1.0),
        },
        width,
        height,
    );
    combine_side_by_side(&front, &side)
}
