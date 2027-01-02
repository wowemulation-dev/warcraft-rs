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
use wow_m2::BillboardMode;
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
    loose_dbc_dirs: Vec<PathBuf>,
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
        let mut loose_dbc_dirs = Vec::new();
        for path in archives {
            opened
                .push(Archive::open(path).map_err(|error| format!("{}: {error}", path.display()))?);
            if let Some(root) = path.parent().and_then(Path::parent) {
                for candidate in [
                    root.join("dbc").join("enUS"),
                    root.join("dbc"),
                    root.join("DBFilesClient"),
                    root.join("Data").join("enUS"),
                ] {
                    if candidate.is_dir() && !loose_dbc_dirs.contains(&candidate) {
                        loose_dbc_dirs.push(candidate);
                    }
                }
            }
        }
        let mut files = HashMap::new();
        let mut basenames = HashMap::new();
        if let Some(root) = assets_root {
            collect_files(root, root, &mut files, &mut basenames)?;
        }
        Ok(Self {
            archives: opened,
            loose_dbc_dirs,
            files,
            basenames,
            cache: HashMap::new(),
        })
    }

    /// Read an arbitrary archive file or a loose DBC next to the archives.
    pub fn read_file(&mut self, name: &str) -> Option<Vec<u8>> {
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
        let basename = key.rsplit('/').next().unwrap_or(&key);
        if basename.ends_with(".dbc") {
            for dir in &self.loose_dbc_dirs {
                if let Ok(bytes) = fs::read(dir.join(basename)) {
                    return Some(bytes);
                }
            }
        }
        None
    }

    /// Whether any archive or loose file contains the requested path.
    pub fn has_file(&self, name: &str) -> bool {
        let key = name
            .replace('\\', "/")
            .trim_start_matches('/')
            .to_ascii_lowercase();
        if self.files.contains_key(&key) {
            return true;
        }
        if let Some(base) = key.rsplit('/').next()
            && self.basenames.contains_key(base)
        {
            return true;
        }
        let archive_name = name.replace('/', "\\");
        self.archives
            .iter()
            .any(|archive| matches!(archive.find_file(&archive_name), Ok(Some(_))))
    }

    /// Decode and cache a BLP texture.
    pub fn load(&mut self, name: &str) -> Option<Rc<Texture>> {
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
    /// RGB baked lighting/vertex-color additive term and alpha vertex color.
    pub color: [f32; 4],
    /// Index into [`TexturedMesh::billboards`] when this vertex follows a
    /// billboard bone.
    pub billboard: Option<u32>,
}

impl Default for MeshVertex {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            uv: [0.0; 2],
            uv2: None,
            color: [0.0, 0.0, 0.0, 1.0],
            billboard: None,
        }
    }
}

/// One billboard-bone contribution attached to a vertex.
#[derive(Clone)]
pub struct BillboardPart {
    pub mode: BillboardMode,
    pub weight: f32,
    pub anchor: [f32; 3],
    pub offset: [f32; 3],
    pub normal: [f32; 3],
}

/// Vertex geometry resolved against the active camera basis.
#[derive(Clone)]
pub struct BillboardVertex {
    pub base_position: [f32; 3],
    pub base_normal: [f32; 3],
    pub parts: Vec<BillboardPart>,
}

/// One texture layer of a batch.
#[derive(Clone)]
pub struct MeshLayer {
    pub texture: Option<Rc<Texture>>,
    pub fallback: [u8; 3],
    pub mapping: TextureMapping,
    pub uv_transform: UvTransform,
    pub clamp_s: bool,
    pub clamp_t: bool,
}

impl MeshLayer {
    pub fn new(
        texture: Option<Rc<Texture>>,
        fallback: [u8; 3],
        mapping: TextureMapping,
        uv_transform: UvTransform,
    ) -> Self {
        Self {
            texture,
            fallback,
            mapping,
            uv_transform,
            clamp_s: false,
            clamp_t: false,
        }
    }
}

/// WMO fog evaluated in world space.
#[derive(Clone, Copy)]
pub struct WmoFogLighting {
    pub position: [f32; 3],
    pub color: [f32; 3],
    pub start: f32,
    pub end: f32,
    pub density: f32,
}

/// WMO material lighting state.
#[derive(Clone, Copy)]
pub struct WmoLighting {
    pub ambient: [f32; 3],
    pub exterior: bool,
    pub exterior_lit: bool,
    pub indoor: bool,
    pub window_light: bool,
    pub sidn: [f32; 3],
    pub fog: Option<WmoFogLighting>,
    pub unfogged: bool,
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
    pub emissive: [f32; 3],
    pub shader_id: u16,
    pub wmo_shader: Option<u16>,
    pub wmo_lighting: Option<WmoLighting>,
}

impl MeshBatch {
    pub fn plain(triangles: Vec<[u32; 3]>, layers: Vec<MeshLayer>, blend: BlendOp) -> Self {
        Self {
            triangles,
            layers,
            blend,
            unlit: false,
            two_sided: false,
            color: [1.0, 1.0, 1.0],
            alpha: 1.0,
            emissive: [0.0; 3],
            shader_id: 0,
            wmo_shader: None,
            wmo_lighting: None,
        }
    }
}

/// Basic liquid kind used by the software shader.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LiquidKind {
    Water,
    Ocean,
    Magma,
    Slime,
}

/// Render-ready liquid surface, used for WMO MLIQ geometry.
#[derive(Clone)]
pub struct MeshLiquid {
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub depths: Vec<f32>,
    pub triangles: Vec<[u32; 3]>,
    pub texture: Option<Rc<Texture>>,
    pub liquid_type: LiquidKind,
    pub overlay_texture: bool,
    pub uv_scale: f32,
    pub uv_rotation_deg: f32,
    pub uv_offset: [f32; 2],
    pub color: [u8; 3],
    pub deep_color: [u8; 3],
    pub alpha: f32,
    pub affects_bounds: bool,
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
    pub billboards: Vec<BillboardVertex>,
    pub batches: Vec<MeshBatch>,
    pub liquids: Vec<MeshLiquid>,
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

fn sample_texture_mode(
    texture: &Texture,
    u: f32,
    v: f32,
    clamp_s: bool,
    clamp_t: bool,
) -> [f32; 4] {
    if texture.width == 0 || texture.height == 0 {
        return [0.0; 4];
    }
    let u = if clamp_s {
        u.clamp(0.0, 1.0)
    } else {
        u.rem_euclid(1.0)
    };
    let v = if clamp_t {
        v.clamp(0.0, 1.0)
    } else {
        v.rem_euclid(1.0)
    };
    let x = u * texture.width as f32 - 0.5;
    let y = v * texture.height as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = if clamp_s {
            ix.clamp(0, texture.width as i32 - 1)
        } else {
            ix.rem_euclid(texture.width as i32)
        } as usize;
        let wy = if clamp_t {
            iy.clamp(0, texture.height as i32 - 1)
        } else {
            iy.rem_euclid(texture.height as i32)
        } as usize;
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

fn transform_by_basis(basis: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    [
        basis[0][0] * vector[0] + basis[1][0] * vector[1] + basis[2][0] * vector[2],
        basis[0][1] * vector[0] + basis[1][1] * vector[1] + basis[2][1] * vector[2],
        basis[0][2] * vector[0] + basis[1][2] * vector[1] + basis[2][2] * vector[2],
    ]
}

fn cylindrical_billboard_basis(
    axis_index: usize,
    axis: [f32; 3],
    right: [f32; 3],
    to_camera: [f32; 3],
) -> [[f32; 3]; 3] {
    let projection = dot(to_camera, axis);
    let mut facing = [
        to_camera[0] - axis[0] * projection,
        to_camera[1] - axis[1] * projection,
        to_camera[2] - axis[2] * projection,
    ];
    let mut length = dot(facing, facing).sqrt();
    if length < 1e-4 {
        let right_projection = dot(right, axis);
        facing = [
            right[0] - axis[0] * right_projection,
            right[1] - axis[1] * right_projection,
            right[2] - axis[2] * right_projection,
        ];
        length = dot(facing, facing).sqrt();
    }
    if length < 1e-4 {
        facing = match axis_index {
            0 => [0.0, 1.0, 0.0],
            1 => [0.0, 0.0, 1.0],
            _ => [1.0, 0.0, 0.0],
        };
        length = 1.0;
    }
    facing = [facing[0] / length, facing[1] / length, facing[2] / length];
    let remaining = [
        axis[1] * facing[2] - axis[2] * facing[1],
        axis[2] * facing[0] - axis[0] * facing[2],
        axis[0] * facing[1] - axis[1] * facing[0],
    ];
    let mut basis = [[0.0_f32; 3]; 3];
    let facing_index = (axis_index + 1) % 3;
    let remaining_index = 3 - axis_index - facing_index;
    basis[axis_index] = axis;
    basis[facing_index] = facing;
    basis[remaining_index] = remaining;
    basis
}

fn billboard_basis(
    mode: BillboardMode,
    right: [f32; 3],
    up: [f32; 3],
    to_camera: [f32; 3],
) -> [[f32; 3]; 3] {
    match mode {
        BillboardMode::Spherical => [to_camera, right, up],
        BillboardMode::CylindricalLockX => {
            cylindrical_billboard_basis(0, [1.0, 0.0, 0.0], right, to_camera)
        }
        BillboardMode::CylindricalLockY => {
            cylindrical_billboard_basis(1, [0.0, 1.0, 0.0], right, to_camera)
        }
        BillboardMode::CylindricalLockZ => {
            cylindrical_billboard_basis(2, [0.0, 0.0, 1.0], right, to_camera)
        }
    }
}

fn resolve_billboard_geometry(
    mesh: &TexturedMesh,
    triangle: &[u32; 3],
    right: [f32; 3],
    up: [f32; 3],
    to_camera: [f32; 3],
) -> ([[f32; 3]; 3], [[f32; 3]; 3]) {
    let mut positions = [[0.0_f32; 3]; 3];
    let mut normals = [[0.0_f32; 3]; 3];
    for (slot, &index) in triangle.iter().enumerate() {
        let vertex = &mesh.vertices[index as usize];
        if let Some(billboard_index) = vertex.billboard
            && let Some(billboard) = mesh.billboards.get(billboard_index as usize)
        {
            positions[slot] = billboard.base_position;
            normals[slot] = billboard.base_normal;
            for part in &billboard.parts {
                let basis = billboard_basis(part.mode, right, up, to_camera);
                let offset = transform_by_basis(basis, part.offset);
                for axis in 0..3 {
                    positions[slot][axis] += part.weight * (part.anchor[axis] + offset[axis]);
                }
                let normal = transform_by_basis(basis, part.normal);
                for axis in 0..3 {
                    normals[slot][axis] += part.weight * normal[axis];
                }
            }
        } else {
            positions[slot] = vertex.position;
            normals[slot] = vertex.normal;
        }
    }
    (positions, normals)
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] * (1.0 - t) + b[0] * t,
        a[1] * (1.0 - t) + b[1] * t,
        a[2] * (1.0 - t) + b[2] * t,
    ]
}

pub fn sample_wmo_surface(
    shader: u16,
    samples: &[[f32; 4]],
    vertex_alpha: f32,
) -> ([f32; 3], f32, [f32; 3]) {
    let Some(first) = samples.first() else {
        return ([255.0, 255.0, 255.0], 1.0, [0.0; 3]);
    };
    let rgb = |sample: [f32; 4]| [sample[0], sample[1], sample[2]];
    let alpha = |sample: [f32; 4]| (sample[3] / 255.0).clamp(0.0, 1.0);
    let tex1 = rgb(*first);
    let alpha1 = alpha(*first);
    let second = samples.get(1).copied();
    let third = samples.get(2).copied();
    let tex2 = second.map(rgb);
    let alpha2 = second.map(alpha).unwrap_or(1.0);
    let tex3 = third.map(rgb);
    let alpha3 = third.map(alpha).unwrap_or(1.0);
    let mut color = tex1;
    let mut final_alpha = alpha1;
    let mut emission = [0.0; 3];
    if let Some(tex2_rgb) = tex2 {
        match shader {
            // Env / EnvMetal pre-6.x shaders: modulate diffuse by env map.
            3 => {
                emission = [
                    tex1[0] * tex2_rgb[0] / 255.0,
                    tex1[1] * tex2_rgb[1] / 255.0,
                    tex1[2] * tex2_rgb[2] / 255.0,
                ];
            }
            5 => {
                emission = [
                    tex1[0] * tex2_rgb[0] / 255.0 * alpha1,
                    tex1[1] * tex2_rgb[1] / 255.0 * alpha1,
                    tex1[2] * tex2_rgb[2] / 255.0 * alpha1,
                ];
            }
            // Two-layer diffuse shaders.
            6 => {
                let layer2 = mix3(tex1, tex2_rgb, alpha2);
                color = mix3(layer2, tex1, vertex_alpha);
            }
            7 => {
                let layer2 = mix3(tex1, tex2_rgb, alpha2);
                color = mix3(layer2, tex1, vertex_alpha);
                if let Some(tex3_rgb) = tex3 {
                    for channel in 0..3 {
                        emission[channel] = color[channel] * tex3_rgb[channel] / 255.0;
                    }
                }
            }
            8 | 13 | 18 | 19 | 20 => {
                color = mix3(tex1, tex2_rgb, alpha2);
            }
            // DiffuseEmissive: second texture is an emissive map.
            9 => {
                emission = tex2_rgb;
            }
            // MaskedEnvMetal / AdditiveMaskedEnvMetal: third texture masks env.
            11 | 17 => {
                let mask = tex3.map_or(alpha2, |_| alpha3);
                for channel in 0..3 {
                    emission[channel] = tex1[channel] * tex2_rgb[channel] / 255.0 * mask;
                }
            }
            // EnvMetalEmissive: env-metal emission plus a third emissive map.
            12 => {
                for channel in 0..3 {
                    emission[channel] = tex1[channel] * tex2_rgb[channel] / 255.0
                        + tex3.map_or(0.0, |map| map[channel]);
                }
            }
            // TwoLayerDiffuseEmissive.
            15 => {
                color = mix3(tex1, tex2_rgb, alpha2);
                emission = tex2_rgb;
            }
            _ => {}
        }
    }
    if !matches!(shader, 6 | 7) {
        final_alpha *= vertex_alpha.clamp(0.0, 1.0);
    }
    (color, final_alpha, emission)
}

fn wmo_light_color(
    lighting: WmoLighting,
    normal: [f32; 3],
    light: [f32; 3],
    unlit: bool,
) -> [f32; 3] {
    if unlit {
        return [1.0; 3];
    }
    let zone_ambient = 0.55_f32;
    let ambient_mix = if lighting.indoor { 0.5 } else { 0.35 };
    let diffuse_strength = if lighting.indoor {
        0.0
    } else if lighting.exterior_lit || lighting.exterior {
        0.45
    } else {
        0.25
    };
    let ndotl = dot(normal, light).max(0.0);
    let mut out = [0.0_f32; 3];
    for (channel, out_value) in out.iter_mut().enumerate() {
        let ambient = lighting.ambient[channel] * ambient_mix + zone_ambient * (1.0 - ambient_mix);
        let mut value = ambient + diffuse_strength * ndotl;
        if lighting.window_light && lighting.sidn[channel] > 0.0 {
            value += lighting.sidn[channel] * 0.25;
        }
        *out_value = value;
    }
    out
}

fn shade_liquid_pixel(liquid: &MeshLiquid, u: f32, v: f32, depth: f32) -> ([f32; 3], f32) {
    let depth = depth.clamp(0.0, 1.0);
    let mut uv = [
        u * liquid.uv_scale + liquid.uv_offset[0],
        v * liquid.uv_scale + liquid.uv_offset[1],
    ];
    if liquid.uv_rotation_deg != 0.0 {
        let angle = liquid.uv_rotation_deg.to_radians();
        let (sin, cos) = angle.sin_cos();
        uv = [uv[0] * cos - uv[1] * sin, uv[0] * sin + uv[1] * cos];
    }
    let mut color = [0.0_f32; 3];
    for (channel, value) in color.iter_mut().enumerate() {
        let shallow = f32::from(liquid.color[channel]);
        let deep = f32::from(liquid.deep_color[channel]);
        *value = shallow * (1.0 - depth) + deep * depth;
    }
    let mut alpha = liquid.alpha * (0.7 + 0.3 * depth);
    if let Some(texture) = &liquid.texture {
        let sample = sample_texture_mode(texture, uv[0], uv[1], false, false);
        match liquid.liquid_type {
            LiquidKind::Magma | LiquidKind::Slime => {
                color = [sample[0], sample[1], sample[2]];
                alpha = 1.0;
            }
            LiquidKind::Water | LiquidKind::Ocean => {
                if liquid.overlay_texture {
                    for channel in 0..3 {
                        color[channel] += sample[channel] * 1.25;
                    }
                } else {
                    let shade = 1.0 - 0.25 * depth;
                    for channel in 0..3 {
                        color[channel] = sample[channel] * shade;
                    }
                }
            }
        }
    }
    (
        [
            color[0].clamp(0.0, 255.0),
            color[1].clamp(0.0, 255.0),
            color[2].clamp(0.0, 255.0),
        ],
        alpha.clamp(0.0, 1.0),
    )
}

/// Software baseline shading mode for the shared textured rasterizer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    /// Full material, lighting, liquid, particle, and ribbon output.
    Textured,
    /// Geometry-only contract matching the engine geometry pass defaults.
    MeshOnly,
    /// Unlit first-layer albedo contract matching the engine albedo pass.
    AlbedoOnly,
}

/// Render one orthographic view with textures, blending, lighting, liquids,
/// particles, and ribbons.
pub fn render_textured_view(mesh: &TexturedMesh, view: View, width: u32, height: u32) -> RgbImage {
    render_textured_view_with_mode(mesh, view, width, height, RenderMode::Textured)
}

/// Render one orthographic view in an explicit baseline shading mode.
pub fn render_textured_view_with_mode(
    mesh: &TexturedMesh,
    view: View,
    width: u32,
    height: u32,
    mode: RenderMode,
) -> RgbImage {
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
    if mode == RenderMode::Textured {
        for liquid in &mesh.liquids {
            if liquid.affects_bounds {
                for &position in &liquid.positions {
                    visit(position);
                }
            }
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
    let geometry_light = [0.3_f32, 0.4, 0.866_025_4];
    let batch_transparent = |batch: &MeshBatch| -> bool {
        match mode {
            RenderMode::MeshOnly => false,
            RenderMode::AlbedoOnly if batch.wmo_shader.is_some() => false,
            _ => batch.blend.is_transparent(),
        }
    };

    let draw_triangle = |batch: &MeshBatch,
                         triangle: &[u32; 3],
                         color_buffer: &mut [[f32; 3]],
                         depth_buffer: &mut [f32]| {
        let (a, b, c) = (
            triangle[0] as usize,
            triangle[1] as usize,
            triangle[2] as usize,
        );
        if a >= mesh.vertices.len() || b >= mesh.vertices.len() || c >= mesh.vertices.len() {
            return;
        }
        let has_billboard = mode == RenderMode::Textured
            && triangle.iter().any(|&index| {
                mesh.vertices
                    .get(index as usize)
                    .is_some_and(|vertex| vertex.billboard.is_some())
            });
        let (positions, normals) = if has_billboard {
            resolve_billboard_geometry(mesh, triangle, right, up, to_camera)
        } else {
            (
                [
                    mesh.vertices[a].position,
                    mesh.vertices[b].position,
                    mesh.vertices[c].position,
                ],
                [
                    mesh.vertices[a].normal,
                    mesh.vertices[b].normal,
                    mesh.vertices[c].normal,
                ],
            )
        };
        let face_normal = normal_of(positions[0], positions[1], positions[2]);
        let transparent = batch_transparent(batch);
        let two_sided = batch.two_sided || transparent || mode != RenderMode::Textured;
        let opaque = !transparent;
        if !two_sided && dot(face_normal, to_camera) <= 0.0 {
            return;
        }
        let env_uvs = batch
            .layers
            .iter()
            .any(|layer| layer.mapping == TextureMapping::EnvironmentMap)
            .then(|| {
                [
                    sphere_map_uv(normals[0], right, up, to_camera),
                    sphere_map_uv(normals[1], right, up, to_camera),
                    sphere_map_uv(normals[2], right, up, to_camera),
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
                for (slot, &index) in triangle.iter().enumerate() {
                    let vertex = &mesh.vertices[index as usize];
                    let base = match layer.mapping {
                        TextureMapping::Uv1 => vertex.uv2.unwrap_or(vertex.uv),
                        _ => vertex.uv,
                    };
                    uvs[slot] = layer.uv_transform.apply(base);
                }
                uvs
            })
            .collect();
        let screen = if has_billboard {
            [
                project_screen(positions[0]),
                project_screen(positions[1]),
                project_screen(positions[2]),
            ]
        } else {
            [screen[a], screen[b], screen[c]]
        };
        let points = [
            (screen[0].0, screen[0].1, screen[0].2),
            (screen[1].0, screen[1].1, screen[1].2),
            (screen[2].0, screen[2].1, screen[2].2),
        ];
        let alpha_key_threshold = if batch.wmo_shader.is_some() {
            224.0 / 255.0
        } else {
            0.5
        };
        rasterize_triangle(points, width, height, |x, y, depth, weights| {
            let pixel = (y * width + x) as usize;
            if if opaque {
                depth <= depth_buffer[pixel]
            } else {
                depth + 1e-4 < depth_buffer[pixel]
            } {
                return;
            }
            let samples: Vec<[f32; 4]> = batch
                .layers
                .iter()
                .enumerate()
                .map(|(layer_index, layer)| {
                    let uvs = &layer_uvs[layer_index];
                    let u =
                        weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
                    let v =
                        weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
                    if let Some(texture) = &layer.texture {
                        sample_texture_mode(texture, u, v, layer.clamp_s, layer.clamp_t)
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
            let mut vertex_color = [0.0_f32; 4];
            for (slot, &index) in triangle.iter().enumerate() {
                let color = mesh.vertices[index as usize].color;
                for channel in 0..4 {
                    vertex_color[channel] += weights[slot] * color[channel];
                }
            }
            let normal = [
                weights[0] * normals[0][0]
                    + weights[1] * normals[1][0]
                    + weights[2] * normals[2][0],
                weights[0] * normals[0][1]
                    + weights[1] * normals[1][1]
                    + weights[2] * normals[2][1],
                weights[0] * normals[0][2]
                    + weights[1] * normals[1][2]
                    + weights[2] * normals[2][2],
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
            let (mut color, mut texture_alpha, texture_emission) = if mode == RenderMode::MeshOnly {
                ([0.0_f32; 3], 1.0_f32, [0.0_f32; 3])
            } else if mode == RenderMode::AlbedoOnly {
                let first = samples.first().copied().unwrap_or([255.0; 4]);
                ([first[0], first[1], first[2]], first[3] / 255.0, [0.0; 3])
            } else if batch.layers.is_empty() {
                return;
            } else if let Some(shader) = batch.wmo_shader {
                sample_wmo_surface(shader, &samples, vertex_color[3])
            } else {
                let (color, alpha) = combine_samples(&samples, batch.shader_id);
                (color, alpha, [0.0; 3])
            };
            if mode == RenderMode::MeshOnly {
                let ndotl = (normal[0] * geometry_light[0]
                    + normal[1] * geometry_light[1]
                    + normal[2] * geometry_light[2])
                    .max(0.0);
                let shade = 0.25 + 0.75 * ndotl;
                for channel in 0..3 {
                    color[channel] = vertex_color[channel] * shade * 255.0;
                }
            } else if mode == RenderMode::AlbedoOnly {
                let element_alpha = if batch.wmo_shader.is_some() {
                    1.0
                } else {
                    batch.alpha
                };
                let sample_alpha = (texture_alpha * element_alpha).clamp(0.0, 1.0);
                if opaque {
                    if sample_alpha < 0.5 {
                        return;
                    }
                    texture_alpha = 1.0;
                } else {
                    texture_alpha = sample_alpha;
                }
                for channel in 0..3 {
                    color[channel] *= vertex_color[channel] * batch.color[channel];
                }
            } else {
                if batch.blend == BlendOp::AlphaKey && texture_alpha < alpha_key_threshold {
                    return;
                }
                let unlit = batch.unlit || batch.blend.disables_lighting();
                let shade = if unlit {
                    1.0
                } else {
                    0.55 + 0.45 * dot(normal, light).abs().min(1.0)
                };
                let wmo_light = batch
                    .wmo_lighting
                    .map(|lighting| wmo_light_color(lighting, normal, light, unlit));
                for channel in 0..3 {
                    let light = if let Some(wmo_light) = wmo_light {
                        wmo_light[channel] + vertex_color[channel]
                    } else {
                        shade + vertex_color[channel]
                    };
                    color[channel] = (color[channel] * light + texture_emission[channel])
                        * batch.color[channel]
                        + batch.emissive[channel];
                }
                if let Some(lighting) = batch.wmo_lighting
                    && !lighting.unfogged
                    && let Some(fog) = lighting.fog
                {
                    let world = [
                        weights[0] * positions[0][0]
                            + weights[1] * positions[1][0]
                            + weights[2] * positions[2][0],
                        weights[0] * positions[0][1]
                            + weights[1] * positions[1][1]
                            + weights[2] * positions[2][1],
                        weights[0] * positions[0][2]
                            + weights[1] * positions[1][2]
                            + weights[2] * positions[2][2],
                    ];
                    let delta = [
                        world[0] - fog.position[0],
                        world[1] - fog.position[1],
                        world[2] - fog.position[2],
                    ];
                    let distance = dot(delta, delta).sqrt();
                    let factor = if fog.end > fog.start {
                        (1.0 - (distance - fog.start) / (fog.end - fog.start)).clamp(0.0, 1.0)
                            * fog.density
                    } else {
                        0.0
                    };
                    for (channel, value) in color.iter_mut().enumerate() {
                        *value = *value * (1.0 - factor) + fog.color[channel] * 255.0 * factor;
                    }
                }
            }
            if opaque {
                color_buffer[pixel] = color;
                depth_buffer[pixel] = depth;
            } else {
                color_buffer[pixel] =
                    batch
                        .blend
                        .blend_rgb(color_buffer[pixel], color, texture_alpha, batch.alpha);
            }
        });
    };

    // Opaque geometry first, writing depth.
    for batch in &mesh.batches {
        if batch_transparent(batch) {
            continue;
        }
        for triangle in &batch.triangles {
            draw_triangle(batch, triangle, &mut color_buffer, &mut depth_buffer);
        }
    }

    // Liquids: collect the nearest surface per pixel and composite once.
    if mode == RenderMode::Textured {
        let mut liquid_z = vec![f32::NEG_INFINITY; pixel_count];
        let mut liquid_color = vec![[0.0_f32; 3]; pixel_count];
        let mut liquid_alpha = vec![0.0_f32; pixel_count];
        for liquid in &mesh.liquids {
            if liquid.uvs.len() != liquid.positions.len()
                || liquid.depths.len() != liquid.positions.len()
            {
                continue;
            }
            let screen: Vec<(f32, f32, f32)> = liquid
                .positions
                .iter()
                .map(|&point| project_screen(point))
                .collect();
            for triangle in &liquid.triangles {
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                if a >= screen.len() || b >= screen.len() || c >= screen.len() {
                    continue;
                }
                let points = [
                    (screen[a].0, screen[a].1, screen[a].2),
                    (screen[b].0, screen[b].1, screen[b].2),
                    (screen[c].0, screen[c].1, screen[c].2),
                ];
                let uv = [liquid.uvs[a], liquid.uvs[b], liquid.uvs[c]];
                let depths = [liquid.depths[a], liquid.depths[b], liquid.depths[c]];
                rasterize_triangle(points, width, height, |x, y, depth, weights| {
                    let index = (y * width + x) as usize;
                    if depth > liquid_z[index] {
                        let u =
                            weights[0] * uv[0][0] + weights[1] * uv[1][0] + weights[2] * uv[2][0];
                        let v =
                            weights[0] * uv[0][1] + weights[1] * uv[1][1] + weights[2] * uv[2][1];
                        let sample_depth = weights[0] * depths[0]
                            + weights[1] * depths[1]
                            + weights[2] * depths[2];
                        let (color, alpha) = shade_liquid_pixel(liquid, u, v, sample_depth);
                        liquid_z[index] = depth;
                        liquid_color[index] = color;
                        liquid_alpha[index] = alpha;
                    }
                });
            }
        }
        for y in 0..height {
            for x in 0..width {
                let index = (y * width + x) as usize;
                if liquid_z[index] == f32::NEG_INFINITY
                    || liquid_z[index] + 0.05 <= depth_buffer[index]
                {
                    continue;
                }
                let alpha = liquid_alpha[index];
                for channel in 0..3 {
                    color_buffer[index][channel] = color_buffer[index][channel] * (1.0 - alpha)
                        + liquid_color[index][channel] * alpha;
                }
            }
        }
    }

    // Transparent geometry sorted far to near so alpha blending composites in
    // painter's order while still depth-testing against opaque geometry.
    let mut transparent: Vec<(&MeshBatch, [u32; 3], f32)> = Vec::new();
    for batch in &mesh.batches {
        if !batch_transparent(batch) {
            continue;
        }
        for triangle in &batch.triangles {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            if a >= mesh.vertices.len() || b >= mesh.vertices.len() || c >= mesh.vertices.len() {
                continue;
            }
            let center = [
                (mesh.vertices[a].position[0]
                    + mesh.vertices[b].position[0]
                    + mesh.vertices[c].position[0])
                    / 3.0,
                (mesh.vertices[a].position[1]
                    + mesh.vertices[b].position[1]
                    + mesh.vertices[c].position[1])
                    / 3.0,
                (mesh.vertices[a].position[2]
                    + mesh.vertices[b].position[2]
                    + mesh.vertices[c].position[2])
                    / 3.0,
            ];
            transparent.push((batch, *triangle, project(center).2));
        }
    }
    transparent.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
    for (batch, triangle, _) in transparent {
        draw_triangle(batch, &triangle, &mut color_buffer, &mut depth_buffer);
    }

    if mode == RenderMode::Textured {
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
                    let u =
                        weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
                    let v =
                        weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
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
                    color_buffer[pixel] = ribbon.blend.blend_rgb(
                        color_buffer[pixel],
                        color,
                        texture_alpha,
                        ribbon.alpha,
                    );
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
                    let sample_u =
                        particle.uv_min[0] + u * (particle.uv_max[0] - particle.uv_min[0]);
                    let sample_v =
                        particle.uv_min[1] + v * (particle.uv_max[1] - particle.uv_min[1]);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_texture(pixels: Vec<[u8; 4]>, width: usize, height: usize) -> Texture {
        Texture {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn clamp_mode_uses_edge_texel_instead_of_wrapping() {
        let texture = solid_texture(vec![[0, 0, 0, 255], [200, 0, 0, 255]], 2, 1);
        let wrapped = sample_texture_mode(&texture, 1.25, 0.5, false, false);
        let clamped = sample_texture_mode(&texture, 1.25, 0.5, true, false);
        assert!(wrapped[0] < 10.0);
        assert!(clamped[0] > 190.0);
    }

    #[test]
    fn wmo_shader_combines_two_layer_emissive_and_vertex_alpha() {
        let first = [100.0, 0.0, 0.0, 255.0];
        let second = [0.0, 50.0, 0.0, 255.0];
        let (color, alpha, emission) = sample_wmo_surface(9, &[first, second], 0.5);
        assert_eq!(color, [100.0, 0.0, 0.0]);
        assert!((alpha - 0.5).abs() < 0.001);
        assert_eq!(emission, [0.0, 50.0, 0.0]);

        let second_alpha = [50.0, 0.0, 0.0, 128.0];
        let (color, alpha, _) = sample_wmo_surface(6, &[first, second_alpha], 0.0);
        assert!((color[0] - 75.0).abs() < 1.0);
        assert!((alpha - 1.0).abs() < 0.001);
    }

    #[test]
    fn billboard_resolution_uses_camera_facing_basis() {
        let mut mesh = TexturedMesh::default();
        for position in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
            mesh.vertices.push(MeshVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                billboard: Some(0),
                ..MeshVertex::default()
            });
        }
        mesh.billboards.push(BillboardVertex {
            base_position: [0.0, 0.0, 0.0],
            base_normal: [0.0, 0.0, 1.0],
            parts: vec![BillboardPart {
                mode: BillboardMode::Spherical,
                weight: 1.0,
                anchor: [1.0, 2.0, 3.0],
                offset: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            }],
        });
        let (positions, _) = resolve_billboard_geometry(
            &mesh,
            &[0, 1, 2],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        );
        for position in positions {
            assert_eq!(position, [1.0, 2.0, 3.0]);
        }
    }

    #[test]
    fn liquid_surface_composites_alpha_blended_color() {
        let mut mesh = TexturedMesh::default();
        mesh.liquids.push(MeshLiquid {
            positions: vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depths: vec![0.5; 4],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            texture: None,
            liquid_type: LiquidKind::Water,
            overlay_texture: false,
            uv_scale: 1.0,
            uv_rotation_deg: 0.0,
            uv_offset: [0.0, 0.0],
            color: [0, 0, 255],
            deep_color: [0, 0, 255],
            alpha: 0.5,
            affects_bounds: true,
        });
        let image = render_textured_view(
            &mesh,
            View {
                horizontal: (0, 1.0),
                vertical: (1, 1.0),
                depth: (2, 1.0),
            },
            8,
            8,
        );
        let center = image.get_pixel(4, 4).0;
        assert!(center[2] > center[0]);
    }
}
