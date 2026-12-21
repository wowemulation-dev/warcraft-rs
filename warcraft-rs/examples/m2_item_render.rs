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
use wow_m2::common::M2Array;
use wow_m2::{AnimationManager, AnimationManagerBuilder, M2Model, SkinFile, parse_m2};

const BACKGROUND: [f32; 3] = [18.0, 18.0, 22.0];
const TEXTURE_CACHE_CAPACITY: usize = 512;

struct Options {
    assets_root: PathBuf,
    manifest: PathBuf,
    out_dir: PathBuf,
    results: Option<PathBuf>,
    size: u32,
    limit: Option<usize>,
    time: f32,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut assets_root = None;
    let mut manifest = None;
    let mut out_dir = None;
    let mut results = None;
    let mut size = 256u32;
    let mut limit = None;
    let mut time = 0.0f32;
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
            "--time" => time = args.next().ok_or("--time requires a value")?.parse()?,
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
        time,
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

impl View {
    fn axis(self, index: usize, sign: f32) -> [f32; 3] {
        let mut axis = [0.0; 3];
        axis[index] = sign;
        axis
    }

    fn basis(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        (
            self.axis(self.horizontal.0, self.horizontal.1),
            self.axis(self.vertical.0, self.vertical.1),
            self.axis(self.depth.0, self.depth.1),
        )
    }

    fn to_camera(self) -> [f32; 3] {
        self.basis().2
    }
}

#[derive(Clone, Copy)]
struct UvTransform {
    scale: [f32; 2],
    rotation: [f32; 2],
    translation: [f32; 2],
}

impl UvTransform {
    fn identity() -> Self {
        Self {
            scale: [1.0, 1.0],
            rotation: [1.0, 0.0],
            translation: [0.0, 0.0],
        }
    }

    fn apply(&self, uv: [f32; 2]) -> [f32; 2] {
        let u = uv[0] * self.scale[0];
        let v = uv[1] * self.scale[1];
        let ru = u * self.rotation[0] - v * self.rotation[1];
        let rv = u * self.rotation[1] + v * self.rotation[0];
        [ru + self.translation[0], rv + self.translation[1]]
    }
}

#[derive(Clone, Copy)]
struct PreparedTextureLayer {
    texture_slot: usize,
    uv_transform: UvTransform,
    env_map: bool,
    uv_set: u8,
}

struct PreparedBatch {
    triangles: Vec<[u32; 3]>,
    layers: Vec<PreparedTextureLayer>,
    blend_mode: u16,
    render_flags: u16,
    color: [f32; 3],
    alpha: f32,
    shader_id: u16,
}

#[derive(Clone, Copy)]
struct PreparedParticle {
    position: [f32; 3],
    size: f32,
    color: [f32; 3],
    alpha: f32,
    texture_slot: usize,
    blend_mode: u16,
}

#[derive(Clone, Copy)]
struct PreparedRibbon {
    start: [f32; 3],
    end: [f32; 3],
    half_width: f32,
    uv_start: [f32; 2],
    uv_end: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    texture_slot: usize,
    blend_mode: u16,
}

struct PreparedModel {
    vertices: Vec<PreparedVertex>,
    batches: Vec<PreparedBatch>,
    particles: Vec<PreparedParticle>,
    ribbons: Vec<PreparedRibbon>,
    texture_slots: Vec<TextureSlot>,
    primary_texture_slot: usize,
}

struct PreparedVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    uv2: Option<[f32; 2]>,
}

struct TextureSlot {
    embedded_name: String,
    fallback: [u8; 3],
}

struct ParticleRng(u64);

impl ParticleRng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 1 } else { seed })
    }

    fn unit(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as u32) as f32 / u32::MAX as f32
    }

    fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

fn animation_first_f32(block: &wow_m2::chunks::animation::M2AnimationBlock<f32>) -> Option<f32> {
    block.track.values.data.first().copied()
}

fn curve3(values: [f32; 3], mid_point: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let mid = mid_point.clamp(0.001, 0.999);
    if t < mid {
        values[0] + (values[1] - values[0]) * (t / mid)
    } else {
        values[1] + (values[2] - values[1]) * ((t - mid) / (1.0 - mid))
    }
}

fn curve_color(values: [[u8; 4]; 3], mid_point: f32, t: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    for channel in 0..4 {
        let v = [
            f32::from(values[0][channel]),
            f32::from(values[1][channel]),
            f32::from(values[2][channel]),
        ];
        out[channel] = curve3(v, mid_point, t).clamp(0.0, 255.0) / 255.0;
    }
    out
}

fn lookup_uv_transform(
    model: &M2Model,
    animation: Option<&AnimationManager>,
    combo_index: usize,
) -> UvTransform {
    model
        .raw_data
        .texture_animation_lookup
        .get(combo_index)
        .copied()
        .filter(|&index| index != u16::MAX)
        .and_then(|index| {
            let manager = animation?;
            let index = index as usize;
            if index >= manager.texture_animation_count() {
                return None;
            }
            let translation = manager.get_texture_translation(index);
            let scaling = manager.get_texture_scaling(index);
            let rotation = manager.get_texture_rotation(index);
            let angle = 2.0 * rotation.z.atan2(rotation.w);
            Some(UvTransform {
                scale: [scaling.x, scaling.y],
                rotation: [angle.cos(), angle.sin()],
                translation: [translation.x, translation.y],
            })
        })
        .unwrap_or_else(UvTransform::identity)
}

fn read_u16_array(bytes: &[u8], array: &M2Array<u16>) -> Vec<u16> {
    let start = array.offset as usize;
    let length = array.count as usize * 2;
    let Some(slice) = bytes.get(start..start.saturating_add(length)) else {
        return Vec::new();
    };
    slice
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect()
}

fn build_particles(
    model: &M2Model,
    model_rel: &str,
    texture_slots: &[TextureSlot],
    time_ms: f64,
) -> Vec<PreparedParticle> {
    let mut particles = Vec::new();
    let time_sec = time_ms / 1000.0;
    for (emitter_index, emitter) in model.particle_emitters.iter().enumerate() {
        let lifespan = animation_first_f32(&emitter.lifespan_animation)
            .unwrap_or(emitter.lifetime)
            .max(0.05);
        let emission_rate = animation_first_f32(&emitter.emission_rate_animation)
            .unwrap_or(emitter.emission_rate)
            .max(0.0);
        if emission_rate <= 0.0 {
            continue;
        }
        let speed = animation_first_f32(&emitter.emission_speed_animation)
            .unwrap_or(emitter.emission_velocity);
        let speed_variation = animation_first_f32(&emitter.speed_variation_animation)
            .unwrap_or(emitter.speed_variation);
        let vertical_range = animation_first_f32(&emitter.vertical_range_animation)
            .unwrap_or(emitter.vertical_range);
        let gravity = animation_first_f32(&emitter.gravity_animation).unwrap_or(emitter.gravity);
        let area_length = animation_first_f32(&emitter.emission_area_animation)
            .unwrap_or(emitter.emission_area_length);
        let area_width = animation_first_f32(&emitter.z_scale_animation)
            .unwrap_or(emitter.emission_area_width)
            .max(0.0);
        let scales = if emitter.scale_values.iter().all(|&v| v <= 0.0) {
            [1.0, 1.0, 1.0]
        } else {
            emitter.scale_values
        };
        let colors = if emitter
            .color_values
            .iter()
            .all(|c| c.iter().all(|&v| v == 0))
        {
            [[255, 255, 255, 255]; 3]
        } else {
            emitter.color_values
        };
        let texture_slot = emitter.texture_index as usize;
        if texture_slot >= texture_slots.len() {
            continue;
        }
        let blend = u16::from(emitter.blending_type);
        let alive = emission_rate * lifespan;
        let count = alive.round().clamp(1.0, 128.0) as usize;
        let seed = model_rel.bytes().fold(17u64, |acc, b| {
            acc.wrapping_mul(33).wrapping_add(u64::from(b))
        }) ^ ((emitter_index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut rng = ParticleRng::new(seed);
        for _ in 0..count {
            let phase = rng.unit();
            let age = (time_sec + f64::from(phase) * f64::from(lifespan)) % f64::from(lifespan);
            let age = age as f32;
            let life_t = (age / lifespan).clamp(0.0, 1.0);
            let r0 = rng.unit();
            let r1 = rng.unit();
            let r2 = rng.unit();
            let r3 = rng.unit();
            let (spawn_offset, direction) = match emitter.emitter_type {
                wow_m2::M2ParticleEmitterType::Plane => {
                    let plane_width = if area_width > 0.0 {
                        area_width
                    } else {
                        area_length
                    };
                    let x = (r0 - 0.5) * area_length;
                    let y = (r1 - 0.5) * plane_width;
                    let azimuth = r2 * std::f32::consts::TAU;
                    let elevation = r3 * vertical_range;
                    let dir = [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ];
                    ([x, y, 0.0], dir)
                }
                wow_m2::M2ParticleEmitterType::Sphere => {
                    let elevation = r0 * vertical_range.max(0.001);
                    let azimuth = r1 * std::f32::consts::TAU;
                    let dir = [
                        elevation.cos() * azimuth.cos(),
                        elevation.cos() * azimuth.sin(),
                        elevation.sin(),
                    ];
                    let max_radius = area_width.max(area_length);
                    let radius = if max_radius > 0.0 {
                        area_length + r2 * (max_radius - area_length)
                    } else {
                        0.0
                    };
                    ([dir[0] * radius, dir[1] * radius, dir[2] * radius], dir)
                }
                _ => {
                    let azimuth = r0 * std::f32::consts::TAU;
                    let elevation = r1 * vertical_range;
                    let dir = [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ];
                    ([0.0, 0.0, 0.0], dir)
                }
            };
            let speed_scale = 1.0 + speed_variation * rng.signed();
            let velocity = [
                direction[0] * speed * speed_scale,
                direction[1] * speed * speed_scale,
                direction[2] * speed * speed_scale,
            ];
            let position = [
                emitter.position.x + spawn_offset[0] + velocity[0] * age,
                emitter.position.y + spawn_offset[1] + velocity[1] * age,
                emitter.position.z + spawn_offset[2] + velocity[2] * age
                    - 0.5 * gravity * age * age,
            ];
            let size = curve3(scales, emitter.mid_point, life_t).max(0.0);
            let color = curve_color(colors, emitter.mid_point, life_t);
            if color[3] <= 0.001 || size <= 0.001 {
                continue;
            }
            particles.push(PreparedParticle {
                position,
                size,
                color: [color[0], color[1], color[2]],
                alpha: color[3],
                texture_slot,
                blend_mode: blend,
            });
        }
    }
    particles
}

fn bone_world_position(model: &M2Model, manager: &AnimationManager, bone_index: usize) -> [f32; 3] {
    let mut position = [0.0, 0.0, 0.0];
    let mut index = bone_index as i32;
    let mut guard = 0;
    while index >= 0 && (index as usize) < model.bones.len() && guard < 32 {
        let bone = &model.bones[index as usize];
        let translation = manager.get_bone_translation(index as usize);
        position[0] += bone.pivot.x + translation.x;
        position[1] += bone.pivot.y + translation.y;
        position[2] += bone.pivot.z + translation.z;
        index = i32::from(bone.parent_bone);
        guard += 1;
    }
    position
}

fn build_ribbons(
    model: &M2Model,
    bytes: &[u8],
    texture_slots: &[TextureSlot],
    base_animation: Option<&AnimationManager>,
    animation: Option<&AnimationManager>,
    time_ms: f64,
) -> Vec<PreparedRibbon> {
    let mut segments = Vec::new();
    for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
        let texture_indices = read_u16_array(bytes, &ribbon.texture_indices);
        let material_indices = read_u16_array(bytes, &ribbon.material_indices);
        let texture_slot = texture_indices.first().copied().unwrap_or(0) as usize;
        if texture_slot >= texture_slots.len() {
            continue;
        }
        let material_index = material_indices.first().copied().unwrap_or(0) as usize;
        let material = model.materials.get(material_index);
        let blend = material.map_or(4, |m| m.blend_mode.bits());
        let (color, alpha, height_above, height_below) =
            if let (Some(_base), Some(anim)) = (base_animation, animation) {
                let c = anim.get_ribbon_color(index);
                let a = anim.get_ribbon_alpha(index) * anim.get_ribbon_visibility(index);
                let above = anim.get_ribbon_height_above(index);
                let below = anim.get_ribbon_height_below(index);
                ([c.r, c.g, c.b], a, above, below)
            } else {
                let c = ribbon
                    .color_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(wow_m2::chunks::color_animation::M2Color {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                    });
                let a = ribbon
                    .alpha_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(1.0);
                let above = ribbon
                    .height_above_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(0.0);
                let below = ribbon
                    .height_below_animation
                    .track
                    .values
                    .data
                    .first()
                    .copied()
                    .unwrap_or(0.0);
                ([c.r, c.g, c.b], a, above, below)
            };
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha <= 0.001 {
            continue;
        }
        let width = (height_above + height_below).max(0.01);
        let count =
            ((ribbon.edges_per_second * ribbon.edge_lifetime).round() as usize).clamp(2, 64);
        let mut points = Vec::with_capacity(count + 1);
        for sample in 0..=count {
            let fraction = sample as f32 / count as f32;
            let age = fraction * ribbon.edge_lifetime;
            let sample_time_ms = (time_ms - f64::from(age) * 1000.0).max(0.0);
            let point = if let Some(base) = base_animation {
                let mut sample_manager = base.clone();
                sample_manager.update(sample_time_ms);
                let mut position =
                    bone_world_position(model, &sample_manager, ribbon.bone_index as usize);
                position[0] += ribbon.position.x;
                position[1] += ribbon.position.y;
                position[2] += ribbon.position.z - 0.5 * ribbon.gravity * age * age;
                position
            } else {
                let radius = width.max(0.5);
                let angle = fraction * std::f32::consts::PI;
                [
                    ribbon.position.x + angle.cos() * radius,
                    ribbon.position.y + angle.sin() * radius,
                    ribbon.position.z,
                ]
            };
            points.push((point, fraction));
        }
        let slot = animation.map_or(0, |anim| anim.get_ribbon_texture_slot(index));
        let rows = ribbon.texture_rows.max(1);
        let cols = ribbon.texture_cols.max(1);
        let slot = slot % rows.saturating_mul(cols).max(1);
        let cell_col = slot % cols;
        let cell_row = slot / cols;
        let u_min = cell_col as f32 / cols as f32;
        let u_max = (cell_col + 1) as f32 / cols as f32;
        let v_min = cell_row as f32 / rows as f32;
        let v_max = (cell_row + 1) as f32 / rows as f32;
        for pair in points.windows(2) {
            let (start, f0) = pair[0];
            let (end, f1) = pair[1];
            let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
            if dot(delta, delta).sqrt() < 1e-4 {
                continue;
            }
            segments.push(PreparedRibbon {
                start,
                end,
                half_width: width * 0.5,
                uv_start: [u_min, v_min + (v_max - v_min) * f0],
                uv_end: [u_max, v_min + (v_max - v_min) * f1],
                color,
                alpha,
                texture_slot,
                blend_mode: blend,
            });
        }
    }
    segments
}

fn prepare_model(
    model_rel: &str,
    cache: &TextureCache,
    time_ms: f64,
) -> Result<Option<(PreparedModel, usize, usize)>, String> {
    let index = &cache.index;
    let model_path = index
        .lookup_path(model_rel)
        .ok_or_else(|| format!("model not found: {model_rel}"))?;
    let data = fs::read(&model_path).map_err(|error| format!("read {model_rel}: {error}"))?;
    let format =
        parse_m2(&mut Cursor::new(&data)).map_err(|error| format!("parse {model_rel}: {error}"))?;
    let model: &M2Model = format.model();
    let vertices: Vec<PreparedVertex> = model
        .vertices
        .iter()
        .map(|vertex| PreparedVertex {
            position: [vertex.position.x, vertex.position.y, vertex.position.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            uv: [vertex.tex_coords.x, vertex.tex_coords.y],
            uv2: vertex.tex_coords2.map(|uv| [uv.x, uv.y]),
        })
        .collect();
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
    let base_animation = AnimationManagerBuilder::from_model(model, &data).ok();
    let mut animation = base_animation.clone();
    if let Some(manager) = animation.as_mut() {
        manager.update(time_ms);
    }
    let cover_layer_count = model.textures.len();
    let mut batches = Vec::new();
    if !vertices.is_empty() {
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
        let lookup = &model.raw_data.texture_lookup_table;
        let tri_indices = skin.triangles();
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
            let material = model.materials.get(batch.material_index as usize);
            let (blend_mode, render_flags) = material.map_or((0, 0), |material| {
                (material.blend_mode.bits(), material.flags.bits())
            });
            let texture_weight = model
                .raw_data
                .transparency_lookup_table
                .get(batch.texture_weight_combo_index as usize)
                .copied()
                .filter(|&index| index != u16::MAX)
                .map(|index| {
                    if let Some(manager) = animation.as_ref() {
                        manager.get_transparency_alpha(index as usize)
                    } else {
                        model
                            .transparency_animations
                            .get(index as usize)
                            .and_then(|anim| anim.alpha.track.values.data.first())
                            .map_or(1.0, |&value| f32::from(value) / 32767.0)
                    }
                })
                .unwrap_or(1.0);
            let (color, color_alpha) = if batch.color_index != u16::MAX
                && let Some(manager) = animation.as_ref()
            {
                let color = manager.get_color(batch.color_index as usize);
                (
                    [color.r, color.g, color.b],
                    manager.get_color_alpha(batch.color_index as usize),
                )
            } else {
                ([1.0, 1.0, 1.0], 1.0)
            };
            let layer_count = (batch.texture_count as usize).max(1);
            let mut layers = Vec::with_capacity(layer_count);
            for layer_index in 0..layer_count {
                let combo_index = batch.texture_combo_index as usize + layer_index;
                let texture_slot = lookup
                    .get(combo_index)
                    .copied()
                    .unwrap_or(combo_index as u16) as usize;
                if texture_slot >= cover_layer_count {
                    continue;
                }
                let mapping = model
                    .raw_data
                    .texture_units
                    .get(batch.texture_coord_combo_index as usize + layer_index)
                    .copied()
                    .map(|value| value as i16);
                layers.push(PreparedTextureLayer {
                    texture_slot,
                    uv_transform: lookup_uv_transform(
                        model,
                        animation.as_ref(),
                        batch.texture_transform_combo_index as usize + layer_index,
                    ),
                    env_map: mapping == Some(-1),
                    uv_set: if mapping == Some(1) { 1 } else { 0 },
                });
            }
            let mut triangles = Vec::new();
            for chunk in tri_indices[start..start + count].as_chunks::<3>().0 {
                let a = chunk[0] as usize;
                let b = chunk[1] as usize;
                let c = chunk[2] as usize;
                if a < vertices.len() && b < vertices.len() && c < vertices.len() {
                    triangles.push([a as u32, b as u32, c as u32]);
                }
            }
            if !triangles.is_empty() && !layers.is_empty() {
                batches.push(PreparedBatch {
                    triangles,
                    layers,
                    blend_mode,
                    render_flags,
                    color,
                    alpha: (texture_weight * color_alpha).clamp(0.0, 1.0),
                    shader_id: batch.shader_id,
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
            if !triangles.is_empty() && !texture_slots.is_empty() {
                batches.push(PreparedBatch {
                    triangles,
                    layers: vec![PreparedTextureLayer {
                        texture_slot: 0,
                        uv_transform: UvTransform::identity(),
                        env_map: false,
                        uv_set: 0,
                    }],
                    blend_mode: 0,
                    render_flags: 0,
                    color: [1.0, 1.0, 1.0],
                    alpha: 1.0,
                    shader_id: 0,
                });
            }
        }
    }
    let particles = build_particles(model, model_rel, &texture_slots, time_ms);
    let ribbons = build_ribbons(
        model,
        &data,
        &texture_slots,
        base_animation.as_ref(),
        animation.as_ref(),
        time_ms,
    );
    if batches.is_empty() && particles.is_empty() && ribbons.is_empty() {
        return Ok(None);
    }
    let batch_count = batches.len();
    Ok(Some((
        PreparedModel {
            vertices,
            batches,
            particles,
            ribbons,
            texture_slots,
            primary_texture_slot,
        },
        model.textures.len(),
        batch_count,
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

struct RenderLayer {
    texture: Option<Rc<Texture>>,
    fallback: [u8; 3],
    uv_transform: UvTransform,
    env_map: bool,
    uv_set: u8,
}

struct RenderBatch<'a> {
    triangles: &'a [[u32; 3]],
    layers: Vec<RenderLayer>,
    blend_mode: u16,
    render_flags: u16,
    color: [f32; 3],
    alpha: f32,
    shader_id: u16,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn env_map_uv(view: View, normal: [f32; 3]) -> [f32; 2] {
    let (right, up, to_camera) = view.basis();
    let mut n = [dot(normal, right), dot(normal, up), dot(normal, to_camera)];
    let len = dot(n, n).sqrt().max(1e-6);
    n = [n[0] / len, n[1] / len, n[2] / len];
    let axis = -n[2];
    let r = [
        -2.0 * axis * n[0],
        -2.0 * axis * n[1],
        -1.0 - 2.0 * axis * n[2],
    ];
    let temp = [r[0], r[1], r[2] + 1.0];
    let tlen = dot(temp, temp).sqrt().max(1e-6);
    [temp[0] / tlen * 0.5 + 0.5, temp[1] / tlen * 0.5 + 0.5]
}

fn blend_color(
    old: [f32; 3],
    src: [f32; 3],
    texture_alpha: f32,
    element_alpha: f32,
    blend_mode: u16,
) -> [f32; 3] {
    let src_alpha = (texture_alpha * element_alpha).clamp(0.0, 1.0);
    let out = match blend_mode {
        2 => [
            old[0] * (1.0 - src_alpha) + src[0] * src_alpha,
            old[1] * (1.0 - src_alpha) + src[1] * src_alpha,
            old[2] * (1.0 - src_alpha) + src[2] * src_alpha,
        ],
        3 => [old[0] + src[0], old[1] + src[1], old[2] + src[2]],
        4 => [
            old[0] + src[0] * src_alpha,
            old[1] + src[1] * src_alpha,
            old[2] + src[2] * src_alpha,
        ],
        5 => [
            old[0] * src[0] / 255.0,
            old[1] * src[1] / 255.0,
            old[2] * src[2] / 255.0,
        ],
        6 => [
            old[0] * src[0] / 255.0 * 2.0,
            old[1] * src[1] / 255.0 * 2.0,
            old[2] * src[2] / 255.0 * 2.0,
        ],
        7 => [
            src[0] + old[0] * (1.0 - src_alpha),
            src[1] + old[1] * (1.0 - src_alpha),
            src[2] + old[2] * (1.0 - src_alpha),
        ],
        _ => [
            old[0] * (1.0 - src_alpha) + src[0] * src_alpha,
            old[1] * (1.0 - src_alpha) + src[1] * src_alpha,
            old[2] * (1.0 - src_alpha) + src[2] * src_alpha,
        ],
    };
    [
        out[0].clamp(0.0, 255.0),
        out[1].clamp(0.0, 255.0),
        out[2].clamp(0.0, 255.0),
    ]
}

fn rasterize_triangle(
    points: [(f32, f32, f32); 3],
    size: u32,
    mut visit: impl FnMut(u32, u32, f32, [f32; 3]),
) {
    let [p0, p1, p2] = points;
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
    if area.abs() < 1e-5 {
        return;
    }
    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as i32;
    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min(size as f32 - 1.0) as i32;
    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as i32;
    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min(size as f32 - 1.0) as i32;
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

fn render_view(
    model: &PreparedModel,
    batches: &[RenderBatch<'_>],
    loaded_textures: &[Option<Rc<Texture>>],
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
    let mut visit = |point: [f32; 3]| {
        let (h, v, _) = project_raw(point);
        min_h = min_h.min(h);
        max_h = max_h.max(h);
        min_v = min_v.min(v);
        max_v = max_v.max(v);
    };
    for vertex in &model.vertices {
        visit(vertex.position);
    }
    for particle in &model.particles {
        let half = particle.size * 0.5;
        for corner in [
            [
                particle.position[0] - half,
                particle.position[1] - half,
                particle.position[2] - half,
            ],
            [
                particle.position[0] + half,
                particle.position[1] + half,
                particle.position[2] + half,
            ],
        ] {
            visit(corner);
        }
    }
    for ribbon in &model.ribbons {
        visit(ribbon.start);
        visit(ribbon.end);
    }
    if !min_h.is_finite() {
        return image;
    }
    let span_h = (max_h - min_h).max(1e-4);
    let span_v = (max_v - min_v).max(1e-4);
    let margin = (size as f32 * 0.06).max(2.0);
    let scale = ((size as f32 - 2.0 * margin) / span_h).min((size as f32 - 2.0 * margin) / span_v);
    let center_h = (min_h + max_h) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let project_screen = |point: [f32; 3]| -> (f32, f32, f32) {
        let (h, v, d) = project_raw(point);
        (
            (h - center_h) * scale + size as f32 * 0.5,
            -(v - center_v) * scale + size as f32 * 0.5,
            d,
        )
    };
    let screen: Vec<(f32, f32, f32)> = model
        .vertices
        .iter()
        .map(|vertex| project_screen(vertex.position))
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
    let camera_forward = view.to_camera();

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
            // Effect planes often rely on bone billboards that are not
            // simulated in static item vignettes. Keep transparent batches
            // double-sided so static culling does not drop their glow layers.
            let two_sided = batch.render_flags & 0x04 != 0 || batch.blend_mode > 1;
            let unlit = batch.render_flags & 0x01 != 0 || matches!(batch.blend_mode, 5 | 6);
            for triangle in batch.triangles {
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                if a >= screen.len() || b >= screen.len() || c >= screen.len() {
                    continue;
                }
                let vertices = [&model.vertices[a], &model.vertices[b], &model.vertices[c]];
                let face_normal = normal_of(
                    vertices[0].position,
                    vertices[1].position,
                    vertices[2].position,
                );
                if !two_sided && dot(face_normal, camera_forward) <= 0.0 {
                    continue;
                }
                if !vertices
                    .iter()
                    .all(|vertex| vertex.position.iter().all(|value| value.is_finite()))
                {
                    continue;
                }
                let sp0 = screen[a];
                let sp1 = screen[b];
                let sp2 = screen[c];
                let layer_uvs: Vec<[[f32; 2]; 3]> = batch
                    .layers
                    .iter()
                    .map(|layer| {
                        let mut uvs = [[0.0f32; 2]; 3];
                        for (i, vertex) in vertices.iter().enumerate() {
                            uvs[i] = if layer.env_map {
                                env_map_uv(view, vertex.normal)
                            } else {
                                let base_uv = if layer.uv_set == 1 {
                                    vertex.uv2.unwrap_or(vertex.uv)
                                } else {
                                    vertex.uv
                                };
                                layer.uv_transform.apply(base_uv)
                            };
                        }
                        uvs
                    })
                    .collect();
                rasterize_triangle([sp0, sp1, sp2], size, |x, y, depth, weights| {
                    let pixel = (y * size + x) as usize;
                    if if opaque {
                        depth <= depth_buffer[pixel]
                    } else {
                        // Overlay/env-map passes share geometry with the
                        // opaque base pass and therefore the exact depth.
                        depth + 1e-4 < depth_buffer[pixel]
                    } {
                        return;
                    }
                    let sample_layer = |layer_index: usize| -> [f32; 4] {
                        let layer = &batch.layers[layer_index];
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
                    };
                    if batch.layers.is_empty() {
                        return;
                    }
                    let mut acc = sample_layer(0);
                    let mut texture_alpha = acc[3] / 255.0;
                    for layer_index in 1..batch.layers.len() {
                        let sample = sample_layer(layer_index);
                        let code = if batch.shader_id & 0x8000 != 0 {
                            batch.shader_id & 0x7
                        } else {
                            (batch.shader_id >> (4 * (layer_index - 1).min(3))) & 0x7
                        };
                        match code {
                            2 => {
                                let t = texture_alpha.clamp(0.0, 1.0);
                                for channel in 0..3 {
                                    acc[channel] = acc[channel] * (1.0 - t) + sample[channel] * t;
                                }
                            }
                            3 => {
                                for channel in 0..3 {
                                    acc[channel] += sample[channel];
                                }
                                texture_alpha = (texture_alpha + sample[3] / 255.0).min(1.0);
                            }
                            4 => {
                                for channel in 0..3 {
                                    acc[channel] = acc[channel] * sample[channel] / 255.0 * 2.0;
                                }
                                texture_alpha = (texture_alpha * sample[3] / 255.0 * 2.0).min(1.0);
                            }
                            5 => {
                                let t = texture_alpha.clamp(0.0, 1.0);
                                for channel in 0..3 {
                                    acc[channel] = sample[channel] * (1.0 - t) + acc[channel] * t;
                                }
                            }
                            6 => {
                                for channel in 0..3 {
                                    acc[channel] = acc[channel] * sample[channel] / 255.0 * 2.0;
                                }
                            }
                            7 => {
                                for channel in 0..3 {
                                    acc[channel] += sample[channel];
                                }
                            }
                            1 => {
                                for channel in 0..3 {
                                    acc[channel] = acc[channel] * sample[channel] / 255.0;
                                }
                                texture_alpha *= sample[3] / 255.0;
                            }
                            _ => {
                                for channel in 0..3 {
                                    acc[channel] = acc[channel] * sample[channel] / 255.0;
                                }
                            }
                        }
                    }
                    if batch.blend_mode == 1 && texture_alpha < 0.5 {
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
                    let shade = if unlit {
                        1.0
                    } else {
                        0.55 + 0.45 * dot(normal, light).abs().min(1.0)
                    };
                    let mut color = [
                        acc[0] * shade * batch.color[0],
                        acc[1] * shade * batch.color[1],
                        acc[2] * shade * batch.color[2],
                    ];
                    for value in &mut color {
                        *value = value.clamp(0.0, 255.0);
                    }
                    if opaque {
                        color_buffer[pixel] = color;
                        depth_buffer[pixel] = depth;
                    } else {
                        let old = color_buffer[pixel];
                        color_buffer[pixel] =
                            blend_color(old, color, texture_alpha, batch.alpha, batch.blend_mode);
                    }
                });
            }
        }
    }

    // Ribbon emitters.
    for ribbon in &model.ribbons {
        let Some(texture) = loaded_textures
            .get(ribbon.texture_slot)
            .and_then(|texture| texture.clone())
        else {
            continue;
        };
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
        let hw = ribbon.half_width * scale;
        let p0 = (start.0 + nx * hw, start.1 + ny * hw, start.2);
        let p1 = (start.0 - nx * hw, start.1 - ny * hw, start.2);
        let p2 = (end.0 + nx * hw, end.1 + ny * hw, end.2);
        let p3 = (end.0 - nx * hw, end.1 - ny * hw, end.2);
        let uv0 = ribbon.uv_start;
        let uv1 = [ribbon.uv_end[0], ribbon.uv_start[1]];
        let uv2 = [ribbon.uv_start[0], ribbon.uv_end[1]];
        let uv3 = ribbon.uv_end;
        for (points, uvs) in [
            ([p0, p1, p2], [uv0, uv1, uv2]),
            ([p1, p3, p2], [uv1, uv3, uv2]),
        ] {
            rasterize_triangle(points, size, |x, y, depth, weights| {
                let pixel = (y * size + x) as usize;
                if depth + 1e-4 < depth_buffer[pixel] {
                    return;
                }
                let u = weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
                let v = weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
                let sample = sample_texture(&texture, u, v);
                if ribbon.blend_mode == 1 && sample[3] < 127.5 {
                    return;
                }
                let color = [
                    sample[0] * ribbon.color[0],
                    sample[1] * ribbon.color[1],
                    sample[2] * ribbon.color[2],
                ];
                let old = color_buffer[pixel];
                color_buffer[pixel] = blend_color(
                    old,
                    color,
                    sample[3] / 255.0,
                    ribbon.alpha,
                    ribbon.blend_mode,
                );
            });
        }
    }

    // Particle emitters.
    for particle in &model.particles {
        let Some(texture) = loaded_textures
            .get(particle.texture_slot)
            .and_then(|texture| texture.clone())
        else {
            continue;
        };
        let center = project_screen(particle.position);
        let px = (particle.size * scale).max(1.0);
        let left = center.0 - px * 0.5;
        let top = center.1 - px * 0.5;
        let min_x = left.floor().max(0.0) as i32;
        let max_x = ((left + px).ceil().min(size as f32) as i32 - 1).max(min_x);
        let min_y = top.floor().max(0.0) as i32;
        let max_y = ((top + px).ceil().min(size as f32) as i32 - 1).max(min_y);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let u = (x as f32 + 0.5 - left) / px;
                let v = (y as f32 + 0.5 - top) / px;
                if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                    continue;
                }
                let pixel = (y as u32 * size + x as u32) as usize;
                if center.2 + 1e-4 < depth_buffer[pixel] {
                    continue;
                }
                let sample = sample_texture(&texture, u, v);
                if particle.blend_mode == 1 && sample[3] < 127.5 {
                    continue;
                }
                let color = [
                    sample[0] * particle.color[0],
                    sample[1] * particle.color[1],
                    sample[2] * particle.color[2],
                ];
                let old = color_buffer[pixel];
                color_buffer[pixel] = blend_color(
                    old,
                    color,
                    sample[3] / 255.0,
                    particle.alpha,
                    particle.blend_mode,
                );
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
            match prepare_model(model_rel, &texture_cache, f64::from(options.time) * 1000.0) {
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
            let mut layers = Vec::with_capacity(batch.layers.len());
            let mut skip_batch = false;
            for (layer_index, layer) in batch.layers.iter().enumerate() {
                let texture = loaded.get(layer.texture_slot).cloned().flatten();
                let fallback = prepared
                    .texture_slots
                    .get(layer.texture_slot)
                    .map_or([130, 130, 130], |slot| slot.fallback);
                if texture.is_none() {
                    // Missing auxiliary/effect textures must not hide the
                    // base item. Keep a fallback only for the base opaque
                    // layer on slot 0; drop missing effect layers.
                    if layer_index == 0 {
                        if matches!(batch.blend_mode, 0 | 1) && layer.texture_slot == 0 {
                            layers.push(RenderLayer {
                                texture: None,
                                fallback,
                                uv_transform: layer.uv_transform,
                                env_map: layer.env_map,
                                uv_set: layer.uv_set,
                            });
                        } else {
                            skip_batch = true;
                            break;
                        }
                    }
                    continue;
                }
                layers.push(RenderLayer {
                    texture,
                    fallback,
                    uv_transform: layer.uv_transform,
                    env_map: layer.env_map,
                    uv_set: layer.uv_set,
                });
            }
            if skip_batch || layers.is_empty() {
                continue;
            }
            render_batches.push(RenderBatch {
                triangles: &batch.triangles,
                layers,
                blend_mode: batch.blend_mode,
                render_flags: batch.render_flags,
                color: batch.color,
                alpha: batch.alpha,
                shader_id: batch.shader_id,
            });
        }
        let front = render_view(prepared, &render_batches, &loaded, FRONT_VIEW, options.size);
        let side = render_view(prepared, &render_batches, &loaded, SIDE_VIEW, options.size);
        let top = render_view(prepared, &render_batches, &loaded, TOP_VIEW, options.size);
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
