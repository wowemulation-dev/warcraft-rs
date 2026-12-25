//! Render ADT terrain with BLP textures, layer blending, shadows, and liquid
//! surfaces to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example adt_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--texture-dir DIR]... [--untextured] \
//!     [--mesh-only] [--no-models] [--top-only] [--fixed-tile] \
//!     [--focus X,Y,Z,RADIUS] [--hide-model PATTERN]... [--zone NAME] \
//!     [--tile-pixels N] [--nav-overlay] [--nav-agent PROFILE] \
//!     [--nav-cs F] [--debug-markers] [--stats] [--lod 0|1] <root.adt|map.wdt>...
//!
//! Each input produces an oblique view and a north-up top-down view combined
//! side by side. Split Cataclysm+ ADT companions (`_tex0`, `_obj0`, ...) are
//! loaded automatically by `AdtSet`. Textures are resolved from the supplied
//! MPQ archives, including their stored mipmaps; `--texture-dir` adds loose
//! texture directories for CASC-extracted fixtures and modern split-ADT
//! `MDID` FileDataIDs (`<fdid>.blp`). Missing textures fall back to
//! colors derived from their names. Liquid surfaces use `LiquidType.dbc`
//! texture frames, depth, and UV metadata when the archives provide them, with
//! fallback colors otherwise. Placed M2 doodads and WMO buildings are
//! rendered with their model textures when model archives are supplied.
//! `--mesh-only` renders only neutral shaded terrain geometry, without
//! textures, models, liquids, or per-chunk effects; `--no-models` disables
//! placed doodads and WMO objects only.
//!
//! `MCMT` terrain materials select `TerrainMaterial.dbc` shader/environment
//! maps for terrain reflection; WMO/M2 lights and WMO fog modulate model and
//! map shading. Split Cataclysm+ `_tex1`/`_obj1` LOD companions are selected
//! with `--lod 1` (MAMP controls their 32x32 alpha/shadow resolution). WMO
//! internal MODD/MODN doodads are rendered with their placement transforms.
//! `--debug-markers` overlays ADT sound emitters, flight bounds,
//! predicted-texture/no-effect cells, WMO portals/visible blocks/lights/fog,
//! and M2 attachments/cameras/events/lights.
//!
//! `--top-only` writes only the north-up top-down view. `--fixed-tile` maps
//! each `<Map>_<x>_<y>.adt` tile to its fixed world-space 533x533 yard square
//! without auto-fitting, so adjacent tiles align seamlessly when stitched.
//! `--stats` prints one machine-readable timing line after the render line.

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;

use common::m2_scene::ModelTransform;
use common::nav::{self, AgentProfile, CollisionTriangle, NavArchiveLoader};
use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::time::Instant;
use wow_adt::adt_set::AdtSet;
use wow_adt::chunks::mcnk::mclq::LiquidType;
use wow_adt::{
    BlendMeshInstance, McnkChunk, PlacementTransform, RootAdt, TERRAIN_GRID_STEP as GRID_STEP,
    TERRAIN_TILE_SIZE, adt_file_name, parse_adt_tile_name, tile_world_bounds,
};
use wow_blp::convert::blp_to_image;
use wow_blp::parser::parse_blp;
use wow_m2::effects::{
    BlendOp, TextureMapping, UvTransform, combine_samples, resolve_batch,
    sample_particles_animated, sample_ribbons, sphere_map_uv,
};
use wow_m2::{
    AnimFile, AnimationManagerBuilder, AnimationSkinner, BillboardMode, model_path_candidates,
    parse_m2, parse_skin, skin_path_for_model,
};
use wow_mpq::Archive;
use wow_cdbc::{LiquidTypeRecord, LiquidTypeTable, MAX_LIQUID_ANIMATION_FRAMES, TerrainMaterialTable};
use wow_wdt::chunks::MphdFlags;
use wow_wmo::{ParsedWmo, group_file_name, parse_wmo};
use wow_wdt::version::WowVersion;
use wow_wdt::WdtReader;

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    texture_dirs: Vec<PathBuf>,
    width: u32,
    height: u32,
    yaw_deg: f32,
    pitch_deg: f32,
    uv_repeat: f32,
    z_scale: f32,
    time: f32,
    untextured: bool,
    mesh_only: bool,
    albedo_only: bool,
    no_models: bool,
    top_only: bool,
    fixed_tile: bool,
    focus: Option<(f32, f32, f32, f32)>,
    zone_name: Option<String>,
    tile_pixels: u32,
    hide_models: Vec<String>,
    nav_overlay: bool,
    nav_agent: String,
    nav_cell_size: f32,
    debug_markers: bool,
    stats: bool,
    lod: usize,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut opts = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        texture_dirs: Vec::new(),
        width: 800,
        height: 640,
        yaw_deg: -35.0,
        pitch_deg: 55.0,
        uv_repeat: 8.0,
        z_scale: 1.0,
        time: 0.0,
        untextured: false,
        mesh_only: false,
        albedo_only: false,
        no_models: false,
        top_only: false,
        fixed_tile: false,
        focus: None,
        zone_name: None,
        tile_pixels: 768,
        hide_models: Vec::new(),
        nav_overlay: false,
        nav_agent: "human".to_string(),
        nav_cell_size: 0.266_666_6,
        debug_markers: false,
        stats: false,
        lod: 0,
        inputs: Vec::new(),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                opts.out_dir = PathBuf::from(args.next().ok_or("--out requires a directory")?);
            }
            "--mpq" => {
                opts.mpqs
                    .push(PathBuf::from(args.next().ok_or("--mpq requires a path")?));
            }
            "--texture-dir" => {
                opts.texture_dirs.push(PathBuf::from(
                    args.next().ok_or("--texture-dir requires a path")?,
                ));
            }
            "--width" => {
                opts.width = args.next().ok_or("--width requires a value")?.parse()?;
            }
            "--height" => {
                opts.height = args.next().ok_or("--height requires a value")?.parse()?;
            }
            "--yaw" => {
                opts.yaw_deg = args.next().ok_or("--yaw requires a value")?.parse()?;
            }
            "--pitch" => {
                opts.pitch_deg = args.next().ok_or("--pitch requires a value")?.parse()?;
            }
            "--uv-repeat" => {
                opts.uv_repeat = args.next().ok_or("--uv-repeat requires a value")?.parse()?;
            }
            "--z-scale" => {
                opts.z_scale = args.next().ok_or("--z-scale requires a value")?.parse()?;
            }
            "--time" => {
                opts.time = args.next().ok_or("--time requires a value")?.parse()?;
            }
            "--untextured" => opts.untextured = true,
            "--mesh-only" => opts.mesh_only = true,
            "--albedo-only" => opts.albedo_only = true,
            "--no-models" => opts.no_models = true,
            "--top-only" => opts.top_only = true,
            "--fixed-tile" => opts.fixed_tile = true,
            "--focus" => {
                let raw = args.next().ok_or("--focus requires X,Y,Z,RADIUS")?;
                let values: Vec<f32> = raw
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .map_err(|_| "--focus expects four numbers: X,Y,Z,RADIUS")?;
                let [x, y, z, radius] = values.as_slice() else {
                    return Err("--focus expects four numbers: X,Y,Z,RADIUS".into());
                };
                if *radius <= 0.0 {
                    return Err("--focus radius must be positive".into());
                }
                opts.focus = Some((*x, *y, *z, *radius));
            }
            "--hide-model" => {
                opts.hide_models.push(
                    args.next()
                        .ok_or("--hide-model requires a pattern")?
                        .to_ascii_lowercase(),
                );
            }
            "--zone" => {
                opts.zone_name = Some(args.next().ok_or("--zone requires a name")?);
            }
            "--tile-pixels" => {
                opts.tile_pixels = args
                    .next()
                    .ok_or("--tile-pixels requires a value")?
                    .parse()?;
            }
            "--nav-overlay" => opts.nav_overlay = true,
            "--nav-agent" => {
                opts.nav_agent = args.next().ok_or("--nav-agent requires a profile name")?;
            }
            "--nav-cs" => {
                opts.nav_cell_size = args.next().ok_or("--nav-cs requires a value")?.parse()?;
            }
            "--debug-markers" => opts.debug_markers = true,
            "--stats" => opts.stats = true,
            "--lod" => {
                opts.lod = args.next().ok_or("--lod requires 0 or 1")?.parse()?;
                if opts.lod > 1 {
                    return Err("--lod supports only 0 or 1 (pre-6.x split LOD files)".into());
                }
            }
            _ if arg.starts_with("--") => {
                return Err(format!("unknown option: {arg}").into());
            }
            _ => opts.inputs.push(PathBuf::from(arg)),
        }
    }
    if opts.inputs.is_empty() {
        return Err(
            "usage: adt_render [--out DIR] [--mpq ARCHIVE]... [--untextured] [--mesh-only] <root.adt>..."
                .into(),
        );
    }
    if opts.width == 0 || opts.height == 0 {
        return Err("width and height must be nonzero".into());
    }
    if opts.tile_pixels == 0 {
        return Err("tile-pixels must be nonzero".into());
    }
    if opts.fixed_tile && opts.width != opts.height {
        return Err("--fixed-tile requires square --width and --height".into());
    }
    if opts.fixed_tile && !opts.top_only {
        return Err("--fixed-tile requires --top-only".into());
    }
    if opts.albedo_only && opts.mesh_only {
        return Err("--albedo-only cannot be combined with --mesh-only".into());
    }
    if opts.albedo_only && opts.untextured {
        return Err("--albedo-only cannot be combined with --untextured".into());
    }
    Ok(opts)
}

#[derive(Clone)]
struct MipLevel {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}

#[derive(Clone)]
struct Texture {
    mips: Vec<MipLevel>,
    cube_map: bool,
}

impl Texture {
    fn base_size(&self) -> (usize, usize) {
        self.mips
            .first()
            .map_or((1, 1), |mip| (mip.width, mip.height))
    }
}

struct TextureLoader {
    archives: Vec<Archive>,
    loose_dbc_dirs: Vec<PathBuf>,
    loose_textures_by_path: HashMap<String, PathBuf>,
    loose_textures_by_name: HashMap<String, PathBuf>,
    cache: HashMap<String, Option<usize>>,
    textures: Vec<Texture>,
}

impl TextureLoader {
    fn new(paths: &[PathBuf], texture_dirs: &[PathBuf]) -> Result<Self, Box<dyn Error>> {
        let mut archives = Vec::with_capacity(paths.len());
        let mut loose_dbc_dirs = Vec::new();
        for path in paths {
            let archive =
                Archive::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
            archives.push(archive);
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
        let mut loose_textures_by_path = HashMap::new();
        let mut loose_textures_by_name = HashMap::new();
        for dir in texture_dirs {
            collect_loose_textures(
                dir,
                dir,
                &mut loose_textures_by_path,
                &mut loose_textures_by_name,
            );
        }
        Ok(Self {
            archives,
            loose_dbc_dirs,
            loose_textures_by_path,
            loose_textures_by_name,
            cache: HashMap::new(),
            textures: Vec::new(),
        })
    }

    fn decode_blp(&mut self, bytes: &[u8]) -> Option<usize> {
        let blp = parse_blp(bytes).ok()?;
        let mut mips: Vec<MipLevel> = Vec::new();
        for level in 0..blp.image_count() {
            let Ok(image) = blp_to_image(&blp, level) else {
                break;
            };
            let rgba = image.to_rgba8();
            let width = rgba.width() as usize;
            let height = rgba.height() as usize;
            if width == 0 || height == 0 {
                break;
            }
            if let Some(previous) = mips.last()
                && width >= previous.width
                && height >= previous.height
            {
                break;
            }
            mips.push(MipLevel {
                width,
                height,
                pixels: rgba.pixels().map(|pixel| pixel.0).collect(),
            });
        }
        if mips.is_empty() {
            return None;
        }
        while let Some(last) = mips.last() {
            if last.width <= 1 && last.height <= 1 {
                break;
            }
            let next = downsample_level(last);
            mips.push(next);
        }
        self.textures.push(Texture {
            mips,
            cube_map: blp.is_cube_map(),
        });
        Some(self.textures.len() - 1)
    }

    fn find_loose(&self, name: &str) -> Option<&PathBuf> {
        let normalized = name.replace('\\', "/").to_ascii_lowercase();
        let trimmed = normalized.trim_start_matches("./").trim_start_matches('/');
        self.loose_textures_by_path.get(trimmed).or_else(|| {
            trimmed
                .rsplit('/')
                .next()
                .and_then(|basename| self.loose_textures_by_name.get(basename))
        })
    }

    fn get(&mut self, name: &str) -> Option<usize> {
        let key = name.replace('/', "\\").to_ascii_lowercase();
        if let Some(&cached) = self.cache.get(&key) {
            return cached;
        }
        let mut result = None;
        for archive_index in 0..self.archives.len() {
            let Ok(bytes) = self.archives[archive_index].read_file(name) else {
                continue;
            };
            if let Some(id) = self.decode_blp(&bytes) {
                result = Some(id);
                break;
            }
        }
        if result.is_none()
            && let Some(path) = self.find_loose(name).cloned()
            && let Ok(bytes) = fs::read(path)
        {
            result = self.decode_blp(&bytes);
        }
        self.cache.insert(key, result);
        result
    }

    fn get_fdid(&mut self, fdid: u32) -> Option<usize> {
        let key = format!("fdid:{fdid}");
        if let Some(&cached) = self.cache.get(&key) {
            return cached;
        }
        let mut result = None;
        for candidate in [format!("{fdid}.blp"), fdid.to_string()] {
            let Some(path) = self.loose_textures_by_name.get(&candidate).cloned() else {
                continue;
            };
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            if let Some(id) = self.decode_blp(&bytes) {
                result = Some(id);
                break;
            }
        }
        self.cache.insert(key, result);
        result
    }
}

fn collect_loose_textures(
    root: &Path,
    current: &Path,
    by_path: &mut HashMap<String, PathBuf>,
    by_name: &mut HashMap<String, PathBuf>,
) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_loose_textures(root, &path, by_path, by_name);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let Some(relative) = path.strip_prefix(root).ok() else {
            continue;
        };
        let relative_key = relative
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        by_path.entry(relative_key).or_insert_with(|| path.clone());
        if let Some(basename) = path.file_name() {
            by_name
                .entry(basename.to_string_lossy().to_ascii_lowercase())
                .or_insert(path);
        }
    }
}

impl TextureLoader {
    /// Read an arbitrary file from the first archive that contains it, or
    /// from loose `dbc` directories next to the supplied game data archives.
    fn read_file(&mut self, name: &str) -> Option<Vec<u8>> {
        for archive in &mut self.archives {
            if let Ok(bytes) = archive.read_file(name) {
                return Some(bytes);
            }
        }
        let normalized = name.replace('/', "\\");
        let basename = normalized
            .rsplit('\\')
            .next()
            .unwrap_or(normalized.as_str());
        if basename.to_ascii_lowercase().ends_with(".dbc") {
            for dir in &self.loose_dbc_dirs {
                let candidate = dir.join(basename);
                if let Ok(bytes) = fs::read(&candidate) {
                    return Some(bytes);
                }
            }
        }
        None
    }

    /// Check whether any open archive contains the path without decoding it.
    fn has_file(&self, name: &str) -> bool {
        self.archives
            .iter()
            .any(|archive| matches!(archive.find_file(name), Ok(Some(_))))
    }
}

fn downsample_level(source: &MipLevel) -> MipLevel {
    let width = (source.width / 2).max(1);
    let height = (source.height / 2).max(1);
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(source.width - 1);
                    let sy = (y * 2 + dy).min(source.height - 1);
                    let pixel = source.pixels[sy * source.width + sx];
                    for channel in 0..4 {
                        sum[channel] += u32::from(pixel[channel]);
                    }
                    count += 1;
                }
            }
            pixels.push([
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                (sum[3] / count) as u8,
            ]);
        }
    }
    MipLevel {
        width,
        height,
        pixels,
    }
}

struct TextureInfo {
    loaded_id: Option<usize>,
    height_id: Option<usize>,
    fallback: [u8; 3],
    flags: u32,
    height_scale: f32,
    height_offset: f32,
    uses_height: bool,
}

#[derive(Clone)]
struct LayerMaterial {
    texture_id: Option<usize>,
    height_texture_id: Option<usize>,
    fallback: [f32; 3],
    uv_scale: f32,
    uv_offset: [f32; 2],
    overbright: bool,
    reflection: bool,
    height_scale: f32,
    height_offset: f32,
}

struct ChunkMesh {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 3]>,
    baked_light: Vec<[f32; 3]>,
    triangles: Vec<[u16; 3]>,
    layers: Vec<LayerMaterial>,
    /// Mip chain of the 64×64 RGBA combined alpha map; R/G/B hold layers 1/2/3.
    alpha_mips: Vec<MipLevel>,
    shadows: Option<Vec<u8>>,
    has_normals: bool,
    big_alpha: bool,
    /// `MCMT` TerrainMaterial.dbc environment map texture, if resolved.
    material_env_map: Option<usize>,
    /// `MCMT` TerrainMaterial.dbc shader selector.
    material_shader: i32,
}

#[derive(Clone, Copy)]
struct ResolvedTerrainMaterial {
    shader: i32,
    env_map: Option<usize>,
}

fn load_terrain_material_table(loader: Option<&mut TextureLoader>) -> Option<TerrainMaterialTable> {
    loader
        .and_then(|loader| loader.read_file("DBFilesClient\\TerrainMaterial.dbc"))
        .and_then(|bytes| TerrainMaterialTable::parse_bytes(&bytes).ok())
}

fn resolve_chunk_terrain_material(
    chunk: &McnkChunk,
    table: Option<&TerrainMaterialTable>,
    loader: Option<&mut TextureLoader>,
) -> Option<ResolvedTerrainMaterial> {
    let id = chunk.materials.as_ref()?.record_id();
    if id == 0 {
        return None;
    }
    let record = table?.get(id)?;
    let env_map = if record.env_map_path.is_empty() {
        None
    } else {
        loader.and_then(|loader| loader.get(&record.env_map_path))
    };
    Some(ResolvedTerrainMaterial {
        shader: record.shader,
        env_map,
    })
}

struct WaterSurface {
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    depths: Vec<f32>,
    triangles: Vec<[u16; 3]>,
    affects_bounds: bool,
    texture_id: Option<usize>,
    overlay_texture: bool,
    liquid_type: LiquidType,
    uv_scale: f32,
    uv_rotation_deg: f32,
    uv_offset: [f32; 2],
    color: [u8; 3],
    deep_color: [u8; 3],
    alpha: f32,
}

fn fallback_color(name: &str, index: usize) -> [u8; 3] {
    let lower = name.to_ascii_lowercase();
    let base = if lower.contains("snow") || lower.contains("ice") {
        [190, 200, 210]
    } else if lower.contains("sand") || lower.contains("beach") {
        [190, 170, 120]
    } else if lower.contains("dirt") || lower.contains("mud") || lower.contains("soil") {
        [128, 99, 68]
    } else if lower.contains("rock") || lower.contains("cobble") || lower.contains("cliff") {
        [120, 118, 112]
    } else if lower.contains("grass") || lower.contains("fern") || lower.contains("brush") {
        [86, 132, 62]
    } else if lower.contains("lava") || lower.contains("magma") || lower.contains("fire") {
        [180, 70, 30]
    } else if lower.contains("water") || lower.contains("lake") || lower.contains("river") {
        [55, 105, 155]
    } else {
        let seed = name.bytes().fold(index as u32 + 17, |acc, b| {
            acc.wrapping_mul(33).wrapping_add(u32::from(b))
        });
        [
            90 + (seed & 0x3F) as u8,
            100 + ((seed >> 8) & 0x3F) as u8,
            80 + ((seed >> 16) & 0x3F) as u8,
        ]
    };
    let variation = ((index as i32 * 13) % 17) - 8;
    [
        (i32::from(base[0]) + variation).clamp(30, 230) as u8,
        (i32::from(base[1]) + variation).clamp(30, 230) as u8,
        (i32::from(base[2]) + variation).clamp(30, 230) as u8,
    ]
}

fn detect_big_alpha(adt_path: &Path, root: &RootAdt) -> bool {
    if let Some(dir) = adt_path.parent() {
        let map_stem = dir
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase());
        let mut candidates: Vec<PathBuf> = fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("wdt"))
            })
            .collect();
        candidates.sort_by_key(|path| {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase());
            if stem == map_stem { 0 } else { 1 }
        });
        if let Some(wdt_path) = candidates.first()
            && let Ok(file) = File::open(wdt_path)
        {
            let mut reader = WdtReader::new(BufReader::new(file), WowVersion::MoP);
            if let Ok(wdt) = reader.read()
                && (wdt.mphd.flags.contains(MphdFlags::ADT_HAS_BIG_ALPHA)
                    || wdt.mphd.flags.contains(MphdFlags::ADT_HAS_HEIGHT_TEXTURING))
            {
                return true;
            }
        }
    }
    // Fall back to the per-layer MCAL layout: compressed alpha maps are
    // always 8-bit, and an uncompressed 8-bit layer spans 4096 bytes.
    for chunk in &root.mcnk_chunks {
        let (Some(layers), Some(mcal)) = (&chunk.layers, &chunk.alpha) else {
            continue;
        };
        for (index, layer) in layers.layers.iter().enumerate().skip(1) {
            if !layer.flags.use_alpha_map() {
                continue;
            }
            if layer.flags.alpha_map_compressed() {
                return true;
            }
            let offset = layer.offset_in_mcal as usize;
            let next = layers
                .layers
                .iter()
                .skip(index + 1)
                .map(|next| next.offset_in_mcal as usize)
                .filter(|&next| next > offset)
                .min()
                .unwrap_or(mcal.data.len());
            if next.saturating_sub(offset) >= 4096 {
                return true;
            }
        }
    }
    false
}

fn height_texture_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if let Some(position) = lower.rfind(".blp") {
        format!("{}_h.blp", &name[..position])
    } else {
        format!("{name}_h.blp")
    }
}

fn decode_alpha_layer(
    raw: &[u8],
    offset: usize,
    compressed: bool,
    big_alpha: bool,
    fix_alpha: bool,
    alpha_size: usize,
) -> Option<Vec<u8>> {
    let target = alpha_size * alpha_size;
    if compressed {
        let data = raw.get(offset..)?;
        let mut output = Vec::with_capacity(target);
        let mut cursor = 0usize;
        while output.len() < target && cursor < data.len() {
            let token = data[cursor];
            cursor += 1;
            let fill = token & 0x80 != 0;
            let count = usize::from(token & 0x7F);
            if count == 0 {
                continue;
            }
            if fill {
                let value = *data.get(cursor)?;
                cursor += 1;
                for _ in 0..count {
                    if output.len() >= target {
                        break;
                    }
                    output.push(value);
                }
            } else {
                for _ in 0..count {
                    if output.len() >= target {
                        break;
                    }
                    output.push(*data.get(cursor)?);
                    cursor += 1;
                }
            }
        }
        output.resize(target, 0);
        return Some(output);
    }

    if big_alpha {
        return raw.get(offset..offset + target).map(<[u8]>::to_vec);
    }

    let packed = raw.get(offset..offset + 2048)?;
    let mut output = Vec::with_capacity(4096);
    for byte in packed {
        let low = byte & 0x0F;
        let high = byte >> 4;
        output.push(low * 17);
        output.push(high * 17);
    }
    if fix_alpha {
        for y in 0..64 {
            let previous = output[y * 64 + 62];
            output[y * 64 + 63] = previous;
        }
        for x in 0..64 {
            let previous = output[62 * 64 + x];
            output[63 * 64 + x] = previous;
        }
    }
    Some(output)
}

fn build_combined_alpha(chunk: &McnkChunk, big_alpha: bool, alpha_size: usize) -> Vec<u8> {
    let mut combined = vec![0u8; alpha_size * alpha_size * 4];
    for pixel in combined.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let Some(layers) = &chunk.layers else {
        return combined;
    };
    let Some(mcal) = &chunk.alpha else {
        return combined;
    };
    let fix_alpha = !big_alpha && !chunk.header.flags.do_not_fix_alpha_map();
    for (channel, layer) in layers.layers.iter().skip(1).take(3).enumerate() {
        if !layer.flags.use_alpha_map() {
            continue;
        }
        let Some(values) = decode_alpha_layer(
            &mcal.data,
            layer.offset_in_mcal as usize,
            layer.flags.alpha_map_compressed(),
            big_alpha,
            fix_alpha,
            alpha_size,
        ) else {
            continue;
        };
        for (index, value) in values.into_iter().enumerate() {
            if index * 4 + channel < combined.len() {
                combined[index * 4 + channel] = value;
            }
        }
    }

    // With 8-bit alpha maps and the do_not_fix_alpha_map flag set, the client
    // darkens alpha values at shadow texels (178 * alpha >> 8).
    if big_alpha
        && chunk.header.flags.do_not_fix_alpha_map()
        && let Some(shadow) = &chunk.shadow
        && shadow.shadow_map.len() >= alpha_size * alpha_size / 8
    {
        let row_bytes = alpha_size.div_ceil(8).max(1);
        for y in 0..alpha_size {
            for x in 0..alpha_size {
                let byte = shadow.shadow_map[y * row_bytes + (x / 8)];
                if (byte >> (x % 8)) & 1 != 0 {
                    let offset = (y * alpha_size + x) * 4;
                    for value in &mut combined[offset..offset + 3] {
                        *value = ((u32::from(*value) * 178) >> 8) as u8;
                    }
                }
            }
        }
    }
    combined
}

fn build_alpha_mips(alpha: &[u8], alpha_size: usize) -> Vec<MipLevel> {
    let mut base_pixels = Vec::with_capacity(alpha_size * alpha_size);
    for pixel in alpha.as_chunks::<4>().0 {
        base_pixels.push([pixel[0], pixel[1], pixel[2], pixel[3]]);
    }
    let mut mips = vec![MipLevel {
        width: alpha_size,
        height: alpha_size,
        pixels: base_pixels,
    }];
    while let Some(last) = mips.last() {
        if last.width <= 1 && last.height <= 1 {
            break;
        }
        let next = downsample_level(last);
        mips.push(next);
    }
    mips
}

fn build_chunk_mesh(
    chunk: &McnkChunk,
    big_alpha: bool,
    alpha_size: usize,
    texture_infos: &[TextureInfo],
    options: &Options,
    skip_untextured: bool,
    terrain_material: Option<ResolvedTerrainMaterial>,
) -> Option<ChunkMesh> {
    let heights = chunk.heights.as_ref()?;
    if skip_untextured
        && chunk
            .layers
            .as_ref()
            .is_none_or(|layers| layers.layers.is_empty())
    {
        return None;
    }
    if heights.heights.len() != 145 {
        return None;
    }
    let pos = chunk.header.position;
    let mut positions = Vec::with_capacity(145);
    let mut uvs = Vec::with_capacity(145);
    let mut vertex_normals = Vec::with_capacity(145);
    let mut colors = Vec::with_capacity(145);
    let mut baked_light = Vec::with_capacity(145);
    let mut grid = [[u16::MAX; 17]; 17];
    let mut height_index = 0usize;
    let has_normals = chunk
        .normals
        .as_ref()
        .is_some_and(|normals| normals.normals.len() >= 145);
    for (ly, row) in grid.iter_mut().enumerate() {
        let xs: Vec<usize> = if ly % 2 == 0 {
            (0..=16).step_by(2).collect()
        } else {
            (1..=15).step_by(2).collect()
        };
        for lx in xs {
            let height = heights.heights.get(height_index).copied().unwrap_or(0.0);
            let height = if height.is_finite() { height } else { 0.0 };
            let x = pos[0] - ly as f32 * GRID_STEP;
            let y = pos[1] - lx as f32 * GRID_STEP;
            let z = pos[2] + height * options.z_scale;
            let index = positions.len() as u16;
            row[lx] = index;
            positions.push([x, y, z]);
            uvs.push([lx as f32 / 16.0, ly as f32 / 16.0]);

            let normal = if has_normals {
                chunk
                    .normals
                    .as_ref()
                    .and_then(|normals| normals.normals.get(height_index))
                    .map_or([0.0, 0.0, 1.0], |normal| {
                        // BinRead stores the three bytes as x, z, y, but the
                        // on-disk values are world X, Y, Z for the Z-up ADT
                        // terrain coordinate system.
                        let n = [
                            f32::from(normal.x) / 127.0,
                            f32::from(normal.z) / 127.0,
                            f32::from(normal.y) / 127.0,
                        ];
                        let length = dot(n, n).sqrt();
                        if length > 0.01 {
                            [n[0] / length, n[1] / length, n[2] / length]
                        } else {
                            [0.0, 0.0, 1.0]
                        }
                    })
            } else {
                [0.0, 0.0, 1.0]
            };
            vertex_normals.push(normal);
            let color = chunk
                .vertex_colors
                .as_ref()
                .and_then(|vertex_colors| vertex_colors.colors.get(height_index))
                .map_or([1.0, 1.0, 1.0], |color| {
                    let multiplier = color.to_multiplier();
                    [
                        multiplier[0].clamp(0.0, 2.0),
                        multiplier[1].clamp(0.0, 2.0),
                        multiplier[2].clamp(0.0, 2.0),
                    ]
                });
            colors.push(color);
            let baked = chunk
                .vertex_lighting
                .as_ref()
                .and_then(|lighting| lighting.colors.get(height_index))
                .map_or([0.0, 0.0, 0.0], |argb| {
                    [
                        ((argb >> 16) & 0xFF) as f32,
                        ((argb >> 8) & 0xFF) as f32,
                        (argb & 0xFF) as f32,
                    ]
                });
            baked_light.push(baked);
            height_index += 1;
        }
    }

    let high_res_holes = chunk.header.flags.high_res_holes();
    let mut triangles = Vec::with_capacity(256);
    for cell_y in 0..8 {
        for cell_x in 0..8 {
            let is_hole = if high_res_holes {
                chunk.header.is_hole_high_res(cell_x, cell_y)
            } else {
                chunk.header.is_hole_low_res(cell_x / 2, cell_y / 2)
            };
            if is_hole {
                continue;
            }
            let tl = grid[cell_y * 2][cell_x * 2];
            let tr = grid[cell_y * 2][cell_x * 2 + 2];
            let bl = grid[cell_y * 2 + 2][cell_x * 2];
            let br = grid[cell_y * 2 + 2][cell_x * 2 + 2];
            let center = grid[cell_y * 2 + 1][cell_x * 2 + 1];
            if [tl, tr, bl, br, center].contains(&u16::MAX) {
                continue;
            }
            triangles.push([tl, tr, center]);
            triangles.push([tr, br, center]);
            triangles.push([br, bl, center]);
            triangles.push([bl, tl, center]);
        }
    }

    let layers = chunk
        .layers
        .as_ref()
        .map(|layers| layers.layers.as_slice())
        .unwrap_or(&[]);
    let mut materials = Vec::with_capacity(layers.len().max(1));
    for layer in layers {
        let texture_id = layer.texture_id as usize;
        let info = texture_infos.get(texture_id);
        let texture_scale_exp = info.map_or(0, |info| ((info.flags >> 4) & 0xF) as i32);
        let texture_scale = 2.0_f32.powi(texture_scale_exp);
        let mut uv_offset = [0.0, 0.0];
        if layer.flags.animation_enabled() && options.time != 0.0 {
            let angle = f32::from(layer.flags.animation_rotation()) * std::f32::consts::FRAC_PI_4;
            let speed_code = f32::from(layer.flags.animation_speed());
            let speed = speed_code / 8.0;
            uv_offset = [
                angle.cos() * speed * options.time,
                angle.sin() * speed * options.time,
            ];
        }
        let reflection = layer.flags.use_cube_map_reflection();
        materials.push(LayerMaterial {
            texture_id: info.and_then(|info| info.loaded_id),
            height_texture_id: if reflection {
                None
            } else {
                info.and_then(|info| info.height_id)
            },
            fallback: info.map_or([120.0, 120.0, 110.0], |info| info.fallback.map(f32::from)),
            uv_scale: options.uv_repeat / texture_scale.max(1e-3),
            uv_offset,
            overbright: layer.flags.overbright(),
            reflection,
            height_scale: info.map_or(0.0, |info| info.height_scale),
            height_offset: info.map_or(1.0, |info| info.height_offset),
        });
    }
    if materials.is_empty() {
        let seed = chunk.header.area_id;
        materials.push(LayerMaterial {
            texture_id: None,
            height_texture_id: None,
            fallback: [
                f32::from(92 + (seed % 40) as u8),
                f32::from(112 + ((seed >> 4) % 30) as u8),
                f32::from(76 + ((seed >> 8) % 30) as u8),
            ],
            uv_scale: options.uv_repeat,
            uv_offset: [0.0, 0.0],
            overbright: false,
            reflection: false,
            height_scale: 0.0,
            height_offset: 1.0,
        });
    }

    let alpha = build_combined_alpha(chunk, big_alpha, alpha_size);
    let alpha_mips = build_alpha_mips(&alpha, alpha_size);
    let shadows = chunk
        .shadow
        .as_ref()
        .map(|shadow| shadow.shadow_map.clone());

    Some(ChunkMesh {
        positions,
        uvs,
        normals: vertex_normals,
        colors,
        baked_light,
        triangles,
        layers: materials,
        alpha_mips,
        shadows,
        has_normals,
        big_alpha,
        material_env_map: terrain_material.and_then(|material| material.env_map),
        material_shader: terrain_material.map_or(0, |material| material.shader),
    })
}

fn liquid_style(liquid_type: LiquidType) -> ([u8; 3], [u8; 3], f32) {
    match liquid_type {
        LiquidType::Ocean => ([45, 92, 150], [31, 64, 108], 0.62),
        LiquidType::Magma => ([210, 92, 32], [128, 40, 12], 0.78),
        LiquidType::Slime => ([86, 140, 54], [60, 105, 38], 0.60),
        LiquidType::Water => ([62, 122, 186], [43, 87, 137], 0.55),
    }
}

fn fallback_liquid_texture(liquid_type: LiquidType) -> &'static str {
    match liquid_type {
        LiquidType::Ocean => "Environments\\Ocean\\OceanSkin.blp",
        LiquidType::Magma => "Dungeons\\Textures\\LAVA\\MM_MOLTEN_01.blp",
        LiquidType::Slime => "Dungeons\\Textures\\LAVA\\JLO_UNDEADZIGG_SLIME.blp",
        LiquidType::Water => "Tileset\\Generic\\WaterBlue.blp",
    }
}

#[derive(Clone)]
struct LiquidMaterial {
    kind: LiquidType,
    frame_paths: Vec<String>,
    overlay_texture: bool,
    uv_scale: f32,
    uv_rotation_deg: f32,
    uv_scroll: [f32; 2],
}

struct LiquidLibrary {
    table: Option<LiquidTypeTable>,
    materials: HashMap<u32, LiquidMaterial>,
}

impl LiquidLibrary {
    fn new(loader: Option<&mut TextureLoader>) -> Self {
        let table = loader
            .and_then(|loader| loader.read_file("DBFilesClient\\LiquidType.dbc"))
            .and_then(|bytes| LiquidTypeTable::parse_bytes(&bytes).ok());
        Self {
            table,
            materials: HashMap::new(),
        }
    }

    fn material(
        &mut self,
        surface: &wow_adt::LiquidSurface,
        loader: Option<&mut TextureLoader>,
    ) -> LiquidMaterial {
        let key = surface
            .liquid_type_id
            .map(u32::from)
            .unwrap_or(0x1_0000 | surface.liquid_type as u32);
        let id = surface
            .liquid_type_id
            .map(u32::from)
            .unwrap_or(surface.liquid_type as u32 + 1);
        self.resolve_material(
            key,
            id,
            surface.liquid_type_id.is_some(),
            surface.liquid_type,
            loader,
        )
    }

    fn material_for_id(
        &mut self,
        id: u32,
        fallback_kind: LiquidType,
        loader: Option<&mut TextureLoader>,
    ) -> LiquidMaterial {
        self.resolve_material(id, id, true, fallback_kind, loader)
    }

    fn resolve_material(
        &mut self,
        key: u32,
        record_id: u32,
        prefer_record_kind: bool,
        fallback_kind: LiquidType,
        loader: Option<&mut TextureLoader>,
    ) -> LiquidMaterial {
        if let Some(material) = self.materials.get(&key) {
            return material.clone();
        }
        let record = self.table.as_ref().and_then(|table| table.get(record_id));
        let kind = if prefer_record_kind {
            record
                .map(|record| LiquidType::from_kind(record.liquid_type))
                .unwrap_or(fallback_kind)
        } else {
            fallback_kind
        };
        let (frame_paths, overlay_texture) = {
            let file_exists = |path: &str| {
                loader
                    .as_deref()
                    .is_some_and(|loader| loader.has_file(path))
            };
            if let Some(record) = record {
                let paths = record.expand_primary_frames(MAX_LIQUID_ANIMATION_FRAMES, file_exists);
                if paths.is_empty() && record.primary_texture().is_none() {
                    (fallback_liquid_frames(kind, loader.as_deref()), false)
                } else {
                    (paths, matches!(kind, LiquidType::Water | LiquidType::Ocean))
                }
            } else {
                (fallback_liquid_frames(kind, loader.as_deref()), false)
            }
        };
        let (uv_scale, uv_rotation_deg, uv_scroll) = liquid_shader_params(record, kind);
        let material = LiquidMaterial {
            kind,
            frame_paths,
            overlay_texture,
            uv_scale,
            uv_rotation_deg,
            uv_scroll,
        };
        self.materials.insert(key, material.clone());
        material
    }
}

fn fallback_liquid_frames(kind: LiquidType, loader: Option<&TextureLoader>) -> Vec<String> {
    let path = fallback_liquid_texture(kind);
    if loader.is_some_and(|loader| loader.has_file(path)) {
        vec![path.to_string()]
    } else {
        Vec::new()
    }
}

fn liquid_shader_params(
    record: Option<&LiquidTypeRecord>,
    kind: LiquidType,
) -> (f32, f32, [f32; 2]) {
    let Some(record) = record else {
        return (1.0, 0.0, [0.0, 0.0]);
    };
    let first = record.floats[0];
    let second = record.floats[1];
    match kind {
        LiquidType::Magma | LiquidType::Slime => (1.0, 0.0, [first, second]),
        LiquidType::Water | LiquidType::Ocean => {
            let scale = if first > 0.0 { first } else { 1.0 };
            (scale, second, [0.0, 0.0])
        }
    }
}

fn build_water_surfaces(
    root: &RootAdt,
    z_scale: f32,
    liquid_library: &mut LiquidLibrary,
    mut loader: Option<&mut TextureLoader>,
    time: f32,
) -> Vec<WaterSurface> {
    root.liquid_surfaces()
        .into_iter()
        .map(|surface| {
            let material = liquid_library.material(&surface, loader.as_deref_mut());
            let (color, deep_color, alpha) = liquid_style(material.kind);
            let frame_index = if material.frame_paths.is_empty() {
                0
            } else {
                ((time.max(0.0) * 16.0) as usize) % material.frame_paths.len()
            };
            let texture_id = material
                .frame_paths
                .get(frame_index)
                .and_then(|path| loader.as_deref_mut().and_then(|loader| loader.get(path)));
            let uv_offset = [-material.uv_scroll[0] * time, material.uv_scroll[1] * time];
            let uvs = surface
                .vertex_attributes
                .iter()
                .map(|info| info.uv.unwrap_or([0.0, 0.0]))
                .collect();
            let depths = surface
                .vertex_attributes
                .iter()
                .map(|info| info.depth.clamp(0.0, 1.0))
                .collect();
            WaterSurface {
                positions: surface
                    .positions
                    .into_iter()
                    .map(|[x, y, z]| [x, y, z * z_scale])
                    .collect(),
                uvs,
                depths,
                triangles: surface
                    .triangles
                    .into_iter()
                    .map(|[a, b, c]| [a as u16, b as u16, c as u16])
                    .collect(),
                affects_bounds: true,
                texture_id,
                overlay_texture: material.overlay_texture,
                liquid_type: material.kind,
                uv_scale: material.uv_scale,
                uv_rotation_deg: material.uv_rotation_deg,
                uv_offset,
                color,
                deep_color,
                alpha,
            }
        })
        .collect()
}

fn wmo_liquid_kind(id: u32) -> LiquidType {
    match id {
        14 | 6 | 10 => LiquidType::Ocean,
        15 | 19 | 7 | 11 | 3 | 121 | 141 => LiquidType::Magma,
        20 | 8 | 12 => LiquidType::Slime,
        _ => LiquidType::Water,
    }
}

fn build_wmo_water_surfaces(
    liquids: &[WmoLiquidPlacement],
    z_scale: f32,
    liquid_library: &mut LiquidLibrary,
    mut loader: Option<&mut TextureLoader>,
    time: f32,
) -> Vec<WaterSurface> {
    liquids
        .iter()
        .map(|liquid| {
            let material = liquid_library.material_for_id(
                liquid.liquid_type_id,
                wmo_liquid_kind(liquid.liquid_type_id),
                loader.as_deref_mut(),
            );
            let (color, deep_color, alpha) = liquid_style(material.kind);
            let frame_index = if material.frame_paths.is_empty() {
                0
            } else {
                ((time.max(0.0) * 16.0) as usize) % material.frame_paths.len()
            };
            let texture_id = material
                .frame_paths
                .get(frame_index)
                .and_then(|path| loader.as_deref_mut().and_then(|loader| loader.get(path)));
            let uv_offset = [-material.uv_scroll[0] * time, material.uv_scroll[1] * time];
            let magma_like = matches!(material.kind, LiquidType::Magma | LiquidType::Slime);
            let x_verts = liquid.x_verts.max(1);
            let mut uvs = Vec::with_capacity(liquid.positions.len());
            let mut depths = Vec::with_capacity(liquid.positions.len());
            for index in 0..liquid.positions.len() {
                if let Some(vertex) = liquid.vertices.get(index) {
                    if magma_like {
                        let [s, t] = vertex.magma_uv();
                        uvs.push([f32::from(s) / 255.0, f32::from(t) / 255.0]);
                        depths.push(1.0);
                    } else {
                        let x = (index % x_verts) as f32;
                        let y = (index / x_verts) as f32;
                        uvs.push([x / 4.0, y / 4.0]);
                        depths.push(vertex.depth().clamp(0.0, 1.0));
                    }
                } else {
                    uvs.push([0.0, 0.0]);
                    depths.push(1.0);
                }
            }
            WaterSurface {
                positions: liquid
                    .positions
                    .iter()
                    .map(|[x, y, z]| [*x, *y, *z * z_scale])
                    .collect(),
                uvs,
                depths,
                triangles: liquid.triangles.clone(),
                affects_bounds: false,
                texture_id,
                overlay_texture: material.overlay_texture,
                liquid_type: material.kind,
                uv_scale: material.uv_scale,
                uv_rotation_deg: material.uv_rotation_deg,
                uv_offset,
                color,
                deep_color,
                alpha,
            }
        })
        .collect()
}

fn shade_water_pixel(
    surface: &WaterSurface,
    textures: &[Texture],
    u: f32,
    v: f32,
    depth: f32,
) -> ([u8; 3], f32) {
    let depth = depth.clamp(0.0, 1.0);
    let mut uv = [
        u * surface.uv_scale + surface.uv_offset[0],
        v * surface.uv_scale + surface.uv_offset[1],
    ];
    if surface.uv_rotation_deg != 0.0 {
        let angle = surface.uv_rotation_deg.to_radians();
        let (sin, cos) = angle.sin_cos();
        uv = [uv[0] * cos - uv[1] * sin, uv[0] * sin + uv[1] * cos];
    }
    let mut color = [0.0_f32; 3];
    for (channel, value) in color.iter_mut().enumerate() {
        let shallow = f32::from(surface.color[channel]);
        let deep = f32::from(surface.deep_color[channel]);
        *value = shallow * (1.0 - depth) + deep * depth;
    }
    let mut alpha = surface.alpha * (0.7 + 0.3 * depth);
    if let Some(sample) = surface
        .texture_id
        .and_then(|id| textures.get(id))
        .map(|texture| sample_texture(texture, uv[0], uv[1], 0.0))
    {
        match surface.liquid_type {
            LiquidType::Magma | LiquidType::Slime => {
                color = [sample[0], sample[1], sample[2]];
                alpha = 1.0;
            }
            LiquidType::Water | LiquidType::Ocean => {
                if surface.overlay_texture {
                    // `lake_a`/`ocean_h` frames are dark ripple masks. Add
                    // their highlights over the depth-tinted base color.
                    for channel in 0..3 {
                        color[channel] += sample[channel] * 1.25;
                    }
                } else {
                    // Vanilla/TBC fallback textures are already coloured.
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
            color[0].clamp(0.0, 255.0) as u8,
            color[1].clamp(0.0, 255.0) as u8,
            color[2].clamp(0.0, 255.0) as u8,
        ],
        alpha.clamp(0.0, 1.0),
    )
}

#[derive(Clone)]
struct BillboardPartTemplate {
    mode: BillboardMode,
    weight: f32,
    anchor: [f32; 3],
    offset: [f32; 3],
    normal: [f32; 3],
}

#[derive(Clone, Copy)]
struct DebugMarker {
    position: [f32; 3],
    color: [u8; 3],
    size: f32,
}

#[derive(Clone, Copy)]
struct DebugSegment {
    start: [f32; 3],
    end: [f32; 3],
    color: [u8; 3],
}

#[derive(Clone, Copy)]
struct SampledM2Light {
    position: [f32; 3],
    color: [f32; 3],
    attenuation_start: f32,
    attenuation_end: f32,
    point: bool,
}

struct ModelVertexTemplate {
    position: [f32; 3],
    normal: [f32; 3],
    base_position: [f32; 3],
    base_normal: [f32; 3],
    billboards: Vec<BillboardPartTemplate>,
    uv: [f32; 2],
    uv2: Option<[f32; 2]>,
    color: [f32; 4],
}

#[derive(Clone)]
struct BillboardPart {
    mode: BillboardMode,
    weight: f32,
    anchor: [f32; 3],
    offset: [f32; 3],
    normal: [f32; 3],
}

#[derive(Clone)]
struct BillboardVertex {
    base_position: [f32; 3],
    base_normal: [f32; 3],
    parts: Vec<BillboardPart>,
}

#[derive(Clone, Copy)]
struct BatchTextureLayer {
    texture_id: Option<usize>,
    fallback: [u8; 3],
    mapping: TextureMapping,
    uv_transform: UvTransform,
    clamp_s: bool,
    clamp_t: bool,
}

#[derive(Clone, Copy)]
struct WmoFogLighting {
    position: [f32; 3],
    color: [f32; 3],
    start: f32,
    end: f32,
    density: f32,
}

#[derive(Clone, Copy)]
struct WmoLighting {
    ambient: [f32; 3],
    exterior: bool,
    exterior_lit: bool,
    indoor: bool,
    window_light: bool,
    sidn: [f32; 3],
    fog: Option<WmoFogLighting>,
    unfogged: bool,
}

#[derive(Clone)]
struct ModelBatchTemplate {
    triangles: Vec<[u32; 3]>,
    layers: Vec<BatchTextureLayer>,
    blend: BlendOp,
    unlit: bool,
    two_sided: bool,
    color: [f32; 3],
    alpha: f32,
    emissive: [f32; 3],
    shader_id: u16,
    wmo_shader: Option<u16>,
    wmo_lighting: Option<WmoLighting>,
}

#[derive(Clone, Copy)]
struct TriangleTextureLayer {
    texture_id: Option<usize>,
    fallback: [u8; 3],
    uvs: [[f32; 2]; 3],
    mapping: TextureMapping,
    clamp_s: bool,
    clamp_t: bool,
}

struct ModelTriangle {
    positions: [[f32; 3]; 3],
    normals: [[f32; 3]; 3],
    billboard_vertices: Option<Box<[BillboardVertex; 3]>>,
    layers: Vec<TriangleTextureLayer>,
    blend: BlendOp,
    unlit: bool,
    two_sided: bool,
    color: [f32; 3],
    alpha: f32,
    vertex_colors: [[f32; 4]; 3],
    emissive: [f32; 3],
    shader_id: u16,
    wmo_shader: Option<u16>,
    wmo_lighting: Option<WmoLighting>,
}

struct BlendMeshTriangle {
    positions: [[f32; 3]; 3],
    uvs: [[f32; 2]; 3],
    colors: [[f32; 4]; 3],
    texture_id: Option<usize>,
    fallback: [u8; 3],
}

/// Resolved Cataclysm per-MCNK blend mesh triangle.
///
/// Cataclysm `MCBV` vertices carry position, normal, a [0, 1] scalar, and two
/// color records but no explicit texture or UVs. The mesh is shaded with the
/// owning chunk's terrain layers at projected chunk UVs.
struct CataclysmBlendTriangle {
    positions: [[f32; 3]; 3],
    normals: [[f32; 3]; 3],
    uvs: [[f32; 2]; 3],
    colors: [[f32; 3]; 3],
    lighting: [[f32; 3]; 3],
    weights: [f32; 3],
    chunk_index: usize,
}

#[derive(Clone, Copy)]
struct ParticleTemplate {
    position: [f32; 3],
    size: f32,
    size_y: f32,
    rotation: f32,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendOp,
}

#[derive(Clone, Copy)]
struct ParticleSprite {
    position: [f32; 3],
    size: f32,
    size_y: f32,
    rotation: f32,
    uv_min: [f32; 2],
    uv_max: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendOp,
}

#[derive(Clone, Copy)]
struct RibbonSegment {
    start: [f32; 3],
    end: [f32; 3],
    half_width: f32,
    height_above: f32,
    height_below: f32,
    uv_start: [f32; 2],
    uv_end: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendOp,
}

struct WmoLiquidTemplate {
    mesh: wow_wmo::WmoLiquidMesh,
    vertices: Vec<wow_wmo::MliqVertex>,
    x_verts: usize,
    liquid_type_id: u32,
}

struct WmoLiquidPlacement {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u16; 3]>,
    vertices: Vec<wow_wmo::MliqVertex>,
    x_verts: usize,
    liquid_type_id: u32,
}

struct ModelTemplate {
    vertices: Vec<ModelVertexTemplate>,
    batches: Vec<ModelBatchTemplate>,
    particles: Vec<ParticleTemplate>,
    ribbons: Vec<RibbonSegment>,
    liquids: Vec<WmoLiquidTemplate>,
    debug_markers: Vec<DebugMarker>,
    debug_segments: Vec<DebugSegment>,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let length = dot(n, n).sqrt();
    if length > 1e-6 {
        [n[0] / length, n[1] / length, n[2] / length]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn texture_fallback(name: Option<&str>, index: usize) -> [u8; 3] {
    match name {
        Some(name) => fallback_color(name, index),
        None => [150, 150, 145],
    }
}

fn read_model_file(loader: &mut TextureLoader, name: &str) -> Option<(Vec<u8>, String)> {
    for candidate in model_path_candidates(name) {
        if let Some(bytes) = loader.read_file(&candidate) {
            return Some((bytes, candidate));
        }
    }
    None
}

fn template_bounds(vertices: &[ModelVertexTemplate]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex.position[axis]);
            max[axis] = max[axis].max(vertex.position[axis]);
        }
    }
    if !min[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (min, max)
    }
}

fn load_m2_template(name: &str, loader: &mut TextureLoader, time_ms: f64) -> Option<ModelTemplate> {
    let (bytes, used_name) = read_model_file(loader, name)?;
    let format = parse_m2(&mut Cursor::new(&bytes)).ok()?;
    let model = format.model();
    let mut vertices: Vec<ModelVertexTemplate> = model
        .vertices
        .iter()
        .map(|vertex| {
            let position = [vertex.position.x, vertex.position.y, vertex.position.z];
            let normal = [vertex.normal.x, vertex.normal.y, vertex.normal.z];
            ModelVertexTemplate {
                position,
                normal,
                base_position: position,
                base_normal: normal,
                billboards: Vec::new(),
                uv: [vertex.tex_coords.x, vertex.tex_coords.y],
                uv2: vertex.tex_coords2.map(|uv| [uv.x, uv.y]),
                color: [0.0, 0.0, 0.0, 1.0],
            }
        })
        .collect();
    let skin = if vertices.is_empty() {
        None
    } else if model.header.version <= 263 {
        model.parse_embedded_skin(&bytes, 0).ok().or_else(|| {
            model
                .parse_all_embedded_skins(&bytes)
                .ok()?
                .into_iter()
                .next()
        })
    } else {
        let skin_name = skin_path_for_model(&used_name, 0)?;
        let skin_bytes = loader.read_file(&skin_name)?;
        parse_skin(&mut Cursor::new(&skin_bytes)).ok()
    };

    let texture_names: Vec<String> = model
        .textures
        .iter()
        .map(|texture| texture.filename.string.to_string_lossy())
        .collect();
    let texture_ids: Vec<Option<usize>> = texture_names
        .iter()
        .map(|texture_name| {
            if texture_name.is_empty() {
                None
            } else {
                loader.get(texture_name)
            }
        })
        .collect();

    // Resolve animated UV transforms and texture weights once per model at
    // the requested render time.
    let base_animation = AnimationManagerBuilder::from_model(model, &bytes).ok();
    let mut animation = base_animation.clone();
    if let Some(manager) = animation.as_mut() {
        if let Some((index, sequence)) = model
            .animations
            .iter()
            .enumerate()
            .find(|(_, sequence)| sequence.animation_id == 0)
        {
            manager.set_animation_index(index);
            let lower = used_name.to_ascii_lowercase();
            let stem = if lower.ends_with(".m2") || lower.ends_with(".mdx") {
                &used_name[..used_name.len() - 4]
            } else {
                used_name.as_str()
            };
            let anim_name = format!(
                "{stem}{:04}-{:02}.anim",
                sequence.animation_id, sequence.sub_animation_id
            );
            if let Some(anim_bytes) = loader.read_file(&anim_name)
                && let Ok(anim) = AnimFile::parse_legacy_with_model(
                    &mut Cursor::new(&anim_bytes),
                    model,
                    &bytes,
                    index,
                )
            {
                let _ = manager.apply_external_animation(model, index, &anim);
            }
        }
        manager.update(time_ms);
    }
    let skinner = animation.as_ref().map(AnimationSkinner::from_animation);
    let mut sampled_lights: Vec<SampledM2Light> = Vec::new();
    let mut debug_markers: Vec<DebugMarker> = Vec::new();
    let mut debug_segments: Vec<DebugSegment> = Vec::new();
    if let (Some(manager), Some(skinner)) = (animation.as_ref(), skinner.as_ref()) {
        for (vertex, source) in vertices.iter_mut().zip(&model.vertices) {
            let skinned = skinner.skin_vertex_detailed(source);
            let base_position = [
                skinned.base_position.x,
                skinned.base_position.y,
                skinned.base_position.z,
            ];
            let base_normal = [
                skinned.base_normal.x,
                skinned.base_normal.y,
                skinned.base_normal.z,
            ];
            let mut approximate_position = base_position;
            let mut approximate_normal = base_normal;
            vertex.base_position = base_position;
            vertex.base_normal = base_normal;
            vertex.billboards = skinned
                .billboards
                .iter()
                .map(|influence| {
                    let anchor = [influence.anchor.x, influence.anchor.y, influence.anchor.z];
                    let offset = [influence.offset.x, influence.offset.y, influence.offset.z];
                    for axis in 0..3 {
                        approximate_position[axis] +=
                            influence.weight * (anchor[axis] + offset[axis]);
                    }
                    approximate_normal[0] += influence.weight * influence.normal.x;
                    approximate_normal[1] += influence.weight * influence.normal.y;
                    approximate_normal[2] += influence.weight * influence.normal.z;
                    BillboardPartTemplate {
                        mode: influence.mode,
                        weight: influence.weight,
                        anchor,
                        offset,
                        normal: [influence.normal.x, influence.normal.y, influence.normal.z],
                    }
                })
                .collect();
            let normal_length = dot(approximate_normal, approximate_normal).sqrt();
            if normal_length > 1e-6 {
                for value in &mut approximate_normal {
                    *value /= normal_length;
                }
            }
            vertex.position = approximate_position;
            vertex.normal = approximate_normal;
        }
        for (index, light) in model.lights.iter().enumerate() {
            let visibility = manager.get_light_visibility(index);
            if visibility <= 0.001 {
                continue;
            }
            let bone_index = light.bone_index as usize;
            let local = skinner.transform_bone_point(bone_index, light.position);
            let position = [local.x, local.y, local.z];
            let diffuse = manager.get_light_diffuse_color(index);
            let intensity = manager.get_light_diffuse_intensity(index).max(0.0) * visibility;
            let color = [
                diffuse.r * intensity,
                diffuse.g * intensity,
                diffuse.b * intensity,
            ];
            let attenuation_start = manager.get_light_attenuation_start(index);
            let attenuation_end = manager.get_light_attenuation_end(index);
            let point = !matches!(
                light.light_type,
                wow_m2::chunks::light::M2LightType::Directional
            );
            sampled_lights.push(SampledM2Light {
                position,
                color,
                attenuation_start,
                attenuation_end,
                point,
            });
            debug_markers.push(DebugMarker {
                position,
                color: [255, 230, 40],
                size: 3.0,
            });
        }
        let apply_lights = |vertex: &mut ModelVertexTemplate| {
            let mut lit = [0.0_f32; 3];
            for light in &sampled_lights {
                if light.point {
                    let delta = [
                        light.position[0] - vertex.position[0],
                        light.position[1] - vertex.position[1],
                        light.position[2] - vertex.position[2],
                    ];
                    let distance = dot(delta, delta).sqrt();
                    let attenuation = if light.attenuation_end > light.attenuation_start
                        && light.attenuation_start >= 0.0
                    {
                        (1.0 - (distance - light.attenuation_start)
                            / (light.attenuation_end - light.attenuation_start))
                            .clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    if attenuation <= 0.0 || distance <= 1e-6 {
                        continue;
                    }
                    let ndotl = (dot(vertex.normal, delta) / distance).max(0.0);
                    let weight = attenuation * ndotl;
                    for (channel, value) in lit.iter_mut().enumerate() {
                        *value += light.color[channel] * weight;
                    }
                } else {
                    let length = dot(light.position, light.position).sqrt();
                    let direction = if length > 1e-6 {
                        [
                            light.position[0] / length,
                            light.position[1] / length,
                            light.position[2] / length,
                        ]
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                    let ndotl = dot(vertex.normal, direction).max(0.0);
                    for (channel, value) in lit.iter_mut().enumerate() {
                        *value += light.color[channel] * ndotl;
                    }
                }
            }
            vertex.color = [
                lit[0].clamp(0.0, 2.0),
                lit[1].clamp(0.0, 2.0),
                lit[2].clamp(0.0, 2.0),
                1.0,
            ];
        };
        for vertex in &mut vertices {
            apply_lights(vertex);
        }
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
                size: 3.0,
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
                size: 2.5,
            });
        }
    }

    let mut batches = Vec::new();
    let mut saw_batch = false;
    if let Some(skin) = skin.as_ref() {
        let tri_indices = skin.get_resolved_indices();
        for batch in skin.batches() {
            let Some(submesh) = skin.submeshes().get(batch.skin_section_index as usize) else {
                continue;
            };
            saw_batch = true;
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
                let texture_index = layer.texture_slot;
                let texture_id = texture_ids.get(texture_index).copied().flatten();
                let fallback = texture_fallback(
                    texture_names.get(texture_index).map(String::as_str),
                    texture_index,
                );
                layers.push(BatchTextureLayer {
                    texture_id,
                    fallback,
                    mapping: layer.mapping,
                    uv_transform: layer.uv_transform,
                    clamp_s: false,
                    clamp_t: false,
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
            if !triangles.is_empty() {
                batches.push(ModelBatchTemplate {
                    triangles,
                    layers,
                    blend,
                    unlit: resolved.unlit,
                    two_sided: resolved.two_sided,
                    color: resolved.color,
                    alpha: resolved.alpha,
                    emissive: [0.0; 3],
                    shader_id: resolved.shader_id,
                    wmo_shader: None,
                    wmo_lighting: None,
                });
            }
        }
    }
    if batches.is_empty()
        && !saw_batch
        && !vertices.is_empty()
        && let Some(skin) = skin.as_ref()
    {
        let tri_indices = skin.get_resolved_indices();
        let texture_id = texture_ids.first().copied().flatten();
        let fallback = texture_fallback(texture_names.first().map(String::as_str), 0);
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
            batches.push(ModelBatchTemplate {
                triangles,
                layers: vec![BatchTextureLayer {
                    texture_id,
                    fallback,
                    mapping: TextureMapping::Uv0,
                    uv_transform: UvTransform::identity(),
                    clamp_s: false,
                    clamp_t: false,
                }],
                blend: BlendOp::Opaque,
                unlit: false,
                two_sided: false,
                color: [1.0, 1.0, 1.0],
                alpha: 1.0,
                emissive: [0.0; 3],
                shader_id: 0,
                wmo_shader: None,
                wmo_lighting: None,
            });
        }
    }
    let particle_seed = name.bytes().fold(17u64, |acc, byte| {
        acc.wrapping_mul(33).wrapping_add(u64::from(byte))
    });
    let particles: Vec<ParticleTemplate> =
        sample_particles_animated(model, animation.as_ref(), particle_seed, time_ms, 256)
            .into_iter()
            .filter_map(|particle| {
                let texture_index = particle.texture_slot;
                let texture_id = texture_ids.get(texture_index).copied().flatten();
                let fallback = texture_fallback(
                    texture_names.get(texture_index).map(String::as_str),
                    texture_index,
                );
                Some(ParticleTemplate {
                    position: particle.position,
                    size: particle.size,
                    size_y: particle.size_y,
                    rotation: particle.rotation,
                    uv_min: particle.uv_min,
                    uv_max: particle.uv_max,
                    color: particle.color,
                    alpha: particle.alpha,
                    texture_id,
                    fallback,
                    blend: BlendOp::from_m2(particle.blend_mode)?,
                })
            })
            .collect();
    let ribbons: Vec<RibbonSegment> = sample_ribbons(
        model,
        &bytes,
        base_animation.as_ref(),
        animation.as_ref(),
        time_ms,
    )
    .into_iter()
    .filter_map(|ribbon| {
        let texture_index = ribbon.texture_slot;
        let texture_id = texture_ids.get(texture_index).copied().flatten();
        let fallback = texture_fallback(
            texture_names.get(texture_index).map(String::as_str),
            texture_index,
        );
        Some(RibbonSegment {
            start: ribbon.start,
            end: ribbon.end,
            half_width: ribbon.half_width,
            height_above: ribbon.height_above,
            height_below: ribbon.height_below,
            uv_start: ribbon.uv_start,
            uv_end: ribbon.uv_end,
            color: ribbon.color,
            alpha: ribbon.alpha,
            texture_id,
            fallback,
            blend: BlendOp::from_m2(ribbon.blend_mode)?,
        })
    })
    .collect();
    if batches.is_empty() && particles.is_empty() && ribbons.is_empty() {
        return None;
    }
    let (mut bounds_min, mut bounds_max) = template_bounds(&vertices);
    if vertices.is_empty() {
        bounds_min = [f32::INFINITY; 3];
        bounds_max = [f32::NEG_INFINITY; 3];
    }
    for particle in &particles {
        let half = particle.size.max(particle.size_y) * 0.5;
        for axis in 0..3 {
            bounds_min[axis] = bounds_min[axis].min(particle.position[axis] - half);
            bounds_max[axis] = bounds_max[axis].max(particle.position[axis] + half);
        }
    }
    for ribbon in &ribbons {
        for point in [ribbon.start, ribbon.end] {
            for axis in 0..3 {
                bounds_min[axis] = bounds_min[axis].min(point[axis] - ribbon.half_width);
                bounds_max[axis] = bounds_max[axis].max(point[axis] + ribbon.half_width);
            }
        }
    }
    if !bounds_min[0].is_finite() {
        bounds_min = [0.0; 3];
        bounds_max = [0.0; 3];
    }
    Some(ModelTemplate {
        vertices,
        batches,
        particles,
        ribbons,
        liquids: Vec::new(),
        debug_markers,
        debug_segments,
        bounds_min,
        bounds_max,
    })
}

fn rotate_wmo_light_direction(rotation: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = rotation;
    let norm = (x * x + y * y + z * z + w * w).sqrt();
    if norm < 1e-6 {
        return [0.0, 0.0, 1.0];
    }
    let (x, y, z, w) = (x / norm, y / norm, z / norm, w / norm);
    let v = [0.0_f32, 0.0, 1.0];
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

fn wmo_shader_texture_count(shader: u32) -> usize {
    match shader {
        3 | 5 | 6 | 8 | 9 | 13 | 15 | 18 | 19 | 20 => 2,
        7 | 11 | 12 | 17 => 3,
        _ => 1,
    }
}

fn wmo_specular_suffix(name: &str) -> String {
    if let Some(stem) = name
        .strip_suffix(".blp")
        .or_else(|| name.strip_suffix(".BLP"))
    {
        if name.to_ascii_lowercase().ends_with("_s.blp") {
            name.to_string()
        } else {
            format!("{stem}_s.blp")
        }
    } else {
        name.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn append_wmo_doodad_geometry(
    template: &ModelTemplate,
    transform: ModelTransform,
    tint: [f32; 4],
    vertices: &mut Vec<ModelVertexTemplate>,
    batches: &mut Vec<ModelBatchTemplate>,
    particles: &mut Vec<ParticleTemplate>,
    ribbons: &mut Vec<RibbonSegment>,
    debug_markers: &mut Vec<DebugMarker>,
    debug_segments: &mut Vec<DebugSegment>,
) {
    let vertex_base = vertices.len() as u32;
    let origin = transform.transform_point([0.0, 0.0, 0.0]);
    for vertex in &template.vertices {
        let billboard_weight: f32 = vertex.billboards.iter().map(|part| part.weight).sum();
        let transformed_base = transform.transform_point(vertex.base_position);
        let base_position = [
            transformed_base[0] - origin[0] * billboard_weight,
            transformed_base[1] - origin[1] * billboard_weight,
            transformed_base[2] - origin[2] * billboard_weight,
        ];
        let base_normal = transform.transform_normal(vertex.base_normal);
        let billboards = vertex
            .billboards
            .iter()
            .map(|part| BillboardPartTemplate {
                mode: part.mode,
                weight: part.weight,
                anchor: transform.transform_point(part.anchor),
                offset: transform.transform_vector(part.offset),
                normal: transform.transform_normal(part.normal),
            })
            .collect();
        vertices.push(ModelVertexTemplate {
            position: transform.transform_point(vertex.position),
            normal: transform.transform_normal(vertex.normal),
            base_position,
            base_normal,
            billboards,
            uv: vertex.uv,
            uv2: vertex.uv2,
            color: vertex.color,
        });
    }
    for batch in &template.batches {
        let mut copy = batch.clone();
        for triangle in &mut copy.triangles {
            for index in triangle {
                *index += vertex_base;
            }
        }
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        batches.push(copy);
    }
    for particle in &template.particles {
        let mut copy = *particle;
        copy.position = transform.transform_point(particle.position);
        copy.size *= transform.scale;
        copy.size_y *= transform.scale;
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        particles.push(copy);
    }
    for ribbon in &template.ribbons {
        let mut copy = *ribbon;
        copy.start = transform.transform_point(ribbon.start);
        copy.end = transform.transform_point(ribbon.end);
        copy.half_width *= transform.scale;
        copy.height_above *= transform.scale;
        copy.height_below *= transform.scale;
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        ribbons.push(copy);
    }
    for marker in &template.debug_markers {
        debug_markers.push(DebugMarker {
            position: transform.transform_point(marker.position),
            color: marker.color,
            size: marker.size,
        });
    }
    for segment in &template.debug_segments {
        debug_segments.push(DebugSegment {
            start: transform.transform_point(segment.start),
            end: transform.transform_point(segment.end),
            color: segment.color,
        });
    }
}

fn load_wmo_template(
    name: &str,
    loader: &mut TextureLoader,
    time_ms: f64,
    doodad_set: u16,
) -> Option<ModelTemplate> {
    let root_bytes = loader.read_file(name)?;
    let root = match parse_wmo(&mut Cursor::new(&root_bytes)).ok()? {
        ParsedWmo::Root(root) => root,
        ParsedWmo::Group(_) => return None,
    };
    let group_count = root.n_groups.max(root.group_info.len() as u32) as usize;
    let root_ambient = root.ambient_color_rgba();
    let ambient = [root_ambient[0], root_ambient[1], root_ambient[2]];
    let mut vertices = Vec::new();
    let mut batches = Vec::new();
    let mut particles = Vec::new();
    let mut ribbons = Vec::new();
    let mut liquids = Vec::new();
    let mut debug_markers = Vec::new();
    let mut debug_segments = Vec::new();
    for portal in &root.portals {
        let start = portal.start_vertex as usize;
        let count = portal.n_vertices as usize;
        let Some(portal_vertices) = root.portal_vertices.get(start..start + count) else {
            continue;
        };
        for index in 0..portal_vertices.len() {
            let a = &portal_vertices[index];
            let b = &portal_vertices[(index + 1) % portal_vertices.len()];
            debug_segments.push(DebugSegment {
                start: [a.x, a.y, a.z],
                end: [b.x, b.y, b.z],
                color: [255, 80, 255],
            });
        }
        if let Some(first) = portal_vertices.first() {
            debug_segments.push(DebugSegment {
                start: [first.x, first.y, first.z],
                end: [
                    first.x + portal.normal.x * 8.0,
                    first.y + portal.normal.y * 8.0,
                    first.z + portal.normal.z * 8.0,
                ],
                color: [255, 80, 255],
            });
        }
    }
    for block in &root.visible_blocks {
        let start = block.start_vertex as usize;
        let count = block.vertex_count as usize;
        let Some(block_vertices) = root.visible_vertices.get(start..start + count) else {
            continue;
        };
        for index in 0..block_vertices.len() {
            let a = &block_vertices[index];
            let b = &block_vertices[(index + 1) % block_vertices.len()];
            debug_segments.push(DebugSegment {
                start: [a.x, a.y, a.z],
                end: [b.x, b.y, b.z],
                color: [0, 255, 255],
            });
        }
    }
    for light in &root.lights {
        debug_markers.push(DebugMarker {
            position: light.position,
            color: [255, 230, 40],
            size: 3.0,
        });
    }
    for fog in &root.fogs {
        debug_markers.push(DebugMarker {
            position: fog.position,
            color: [0, 220, 200],
            size: 4.0,
        });
    }
    for group_index in 0..group_count {
        let Some(group_name) = group_file_name(name, group_index) else {
            break;
        };
        let Some(group_bytes) = loader.read_file(&group_name) else {
            continue;
        };
        let group = match parse_wmo(&mut Cursor::new(&group_bytes)).ok()? {
            ParsedWmo::Group(group) => group,
            ParsedWmo::Root(_) => continue,
        };
        if let Some(surface) = group.liquid_surface()
            && let Some(liquid_type_id) = group.liquid_type_id(root.flags)
        {
            let mesh = surface.height_mesh();
            if !mesh.triangles.is_empty() {
                liquids.push(WmoLiquidTemplate {
                    x_verts: surface.header.x_verts as usize,
                    vertices: surface.vertices,
                    liquid_type_id,
                    mesh,
                });
            }
        }
        let exterior = group.is_exterior();
        let exterior_lit = group.uses_exterior_lighting() || exterior;
        let indoor = group.is_indoor();
        let group_fog = {
            let fog_id = group.fog_ids.iter().copied().find(|&id| id != 0);
            let fog = fog_id
                .and_then(|id| {
                    root.fogs
                        .get(id as usize)
                        .or_else(|| id.checked_sub(1).and_then(|i| root.fogs.get(i as usize)))
                })
                .or_else(|| (root.fogs.len() == 1).then(|| root.fogs.first()).flatten());
            fog.map(|fog| {
                let has_radius = fog.smaller_radius > 0.0 || fog.larger_radius > 0.0;
                WmoFogLighting {
                    position: fog.position,
                    color: [
                        f32::from(fog.fog_color[2]) / 255.0,
                        f32::from(fog.fog_color[1]) / 255.0,
                        f32::from(fog.fog_color[0]) / 255.0,
                    ],
                    start: if has_radius {
                        fog.smaller_radius
                    } else {
                        fog.fog_end * fog.fog_start_scalar
                    },
                    end: if has_radius {
                        fog.larger_radius
                    } else {
                        fog.fog_end
                    },
                    density: 0.30,
                }
            })
        };
        let base = vertices.len() as u32;
        for (index, position) in group.vertex_positions.iter().enumerate() {
            let normal = group
                .vertex_normals
                .get(index)
                .map_or([0.0, 0.0, 0.0], |n| [n.x, n.y, n.z]);
            let uv = group
                .texture_coords
                .get(index)
                .map_or([0.0, 0.0], |t| [t.u, t.v]);
            let mut color = group
                .vertex_colors
                .get(index)
                .map_or([0.0, 0.0, 0.0, 1.0], |color| {
                    [
                        f32::from(color.r) / 255.0,
                        f32::from(color.g) / 255.0,
                        f32::from(color.b) / 255.0,
                        f32::from(color.a) / 255.0,
                    ]
                });
            let vertex_position = [position.x, position.y, position.z];
            for &light_index in &group.light_refs {
                let Some(light) = root.lights.get(light_index as usize) else {
                    continue;
                };
                let intensity = light.intensity.max(0.0);
                let light_color = [
                    f32::from(light.color[2]) / 255.0 * intensity,
                    f32::from(light.color[1]) / 255.0 * intensity,
                    f32::from(light.color[0]) / 255.0 * intensity,
                ];
                let contribution = match light.light_type {
                    3 => [
                        light_color[0] * 0.20,
                        light_color[1] * 0.20,
                        light_color[2] * 0.20,
                    ],
                    2 => {
                        let direction = rotate_wmo_light_direction(light.rotation);
                        let ndotl = dot(normal, direction).max(0.0);
                        [
                            light_color[0] * ndotl,
                            light_color[1] * ndotl,
                            light_color[2] * ndotl,
                        ]
                    }
                    _ => {
                        let delta = [
                            light.position[0] - vertex_position[0],
                            light.position[1] - vertex_position[1],
                            light.position[2] - vertex_position[2],
                        ];
                        let distance = dot(delta, delta).sqrt();
                        if distance <= 1e-6 {
                            [0.0; 3]
                        } else {
                            let attenuation = if light.use_attenuation != 0
                                && light.attenuation_end > light.attenuation_start
                            {
                                (1.0 - (distance - light.attenuation_start)
                                    / (light.attenuation_end - light.attenuation_start))
                                    .clamp(0.0, 1.0)
                            } else {
                                1.0
                            };
                            let ndotl = (dot(normal, delta) / distance).max(0.0);
                            let weight = attenuation * ndotl * 0.5;
                            [
                                light_color[0] * weight,
                                light_color[1] * weight,
                                light_color[2] * weight,
                            ]
                        }
                    }
                };
                for channel in 0..3 {
                    color[channel] = (color[channel] + contribution[channel]).clamp(0.0, 2.0);
                }
            }
            vertices.push(ModelVertexTemplate {
                position: vertex_position,
                normal,
                base_position: vertex_position,
                base_normal: normal,
                billboards: Vec::new(),
                uv,
                uv2: None,
                color,
            });
        }

        let mut material_batch =
            |start: usize, count: usize, material_id: usize| -> Option<ModelBatchTemplate> {
                if start + count > group.vertex_indices.len() {
                    return None;
                }
                let mut triangles = Vec::new();
                for chunk in group.vertex_indices[start..start + count]
                    .as_chunks::<3>()
                    .0
                {
                    let a = base + chunk[0] as u32;
                    let b = base + chunk[1] as u32;
                    let c = base + chunk[2] as u32;
                    triangles.push([a, b, c]);
                }
                if triangles.is_empty() {
                    return None;
                }
                let resolved = root.resolve_material(material_id, time_ms);
                let material = resolved.as_ref();
                let blend = material
                    .and_then(|material| BlendOp::from_egx_index(material.blend_mode.egx_index()))
                    .unwrap_or(BlendOp::Opaque);
                let shader = material.map_or(0, |material| material.shader);
                let texture_count = wmo_shader_texture_count(shader);
                let mut layers = Vec::new();
                let texture_name = material.and_then(|material| material.texture_name.as_deref());
                let texture_id = texture_name.and_then(|name| loader.get(name));
                layers.push(BatchTextureLayer {
                    texture_id,
                    fallback: texture_fallback(texture_name, material_id),
                    mapping: TextureMapping::Uv0,
                    uv_transform: UvTransform {
                        translation: material.map_or([0.0; 2], |material| material.uv_offsets[0]),
                        ..UvTransform::identity()
                    },
                    clamp_s: material.is_some_and(|material| material.flags & 0x20 != 0),
                    clamp_t: material.is_some_and(|material| material.flags & 0x40 != 0),
                });
                if texture_count >= 2 {
                    let second_name =
                        material.and_then(|material| material.texture2_name.as_deref());
                    let second_name = if shader == 8 {
                        second_name.map(|name| {
                            let specular = wmo_specular_suffix(name);
                            if loader.has_file(&specular) {
                                specular
                            } else {
                                name.to_string()
                            }
                        })
                    } else {
                        second_name.map(str::to_string)
                    };
                    if let Some(texture2) = second_name.as_deref() {
                        let mapping = if matches!(shader, 3 | 5 | 11 | 12 | 17) {
                            TextureMapping::EnvironmentMap
                        } else {
                            TextureMapping::Uv0
                        };
                        layers.push(BatchTextureLayer {
                            texture_id: loader.get(texture2),
                            fallback: texture_fallback(Some(texture2), material_id),
                            mapping,
                            uv_transform: UvTransform {
                                translation: material
                                    .map_or([0.0; 2], |material| material.uv_offsets[1]),
                                ..UvTransform::identity()
                            },
                            clamp_s: material.is_some_and(|material| material.flags & 0x20 != 0),
                            clamp_t: material.is_some_and(|material| material.flags & 0x40 != 0),
                        });
                    }
                }
                if texture_count >= 3
                    && let Some(texture3) =
                        material.and_then(|material| material.texture3_name.as_deref())
                {
                    let mapping = if shader == 7 {
                        TextureMapping::EnvironmentMap
                    } else {
                        TextureMapping::Uv0
                    };
                    layers.push(BatchTextureLayer {
                        texture_id: loader.get(texture3),
                        fallback: texture_fallback(Some(texture3), material_id),
                        mapping,
                        uv_transform: UvTransform::identity(),
                        clamp_s: material.is_some_and(|material| material.flags & 0x20 != 0),
                        clamp_t: material.is_some_and(|material| material.flags & 0x40 != 0),
                    });
                }
                let diffuse = material.map_or([1.0; 4], |material| material.diffuse_color);
                let emissive = material.map_or([0.0; 4], |material| material.emissive_color);
                let sidn = material.map_or([0.0; 3], |material| {
                    [
                        material.sidn_color[0] * material.sidn_color[3],
                        material.sidn_color[1] * material.sidn_color[3],
                        material.sidn_color[2] * material.sidn_color[3],
                    ]
                });
                let window_light = material.is_some_and(|material| material.flags & 0x10 != 0);
                let exterior_lit =
                    exterior_lit || material.is_some_and(|material| material.flags & 0x08 != 0);
                Some(ModelBatchTemplate {
                    triangles,
                    layers,
                    blend,
                    unlit: material.is_some_and(|material| material.unlit),
                    two_sided: material.is_some_and(|material| material.two_sided),
                    color: [diffuse[0], diffuse[1], diffuse[2]],
                    alpha: diffuse[3],
                    emissive: [
                        emissive[0] * emissive[3],
                        emissive[1] * emissive[3],
                        emissive[2] * emissive[3],
                    ],
                    shader_id: shader as u16,
                    wmo_shader: Some(shader as u16),
                    wmo_lighting: Some(WmoLighting {
                        ambient,
                        exterior,
                        exterior_lit,
                        indoor,
                        window_light,
                        sidn,
                        fog: group_fog,
                        unfogged: material.is_some_and(|material| material.flags & 0x02 != 0),
                    }),
                })
            };

        if group.render_batches.is_empty() {
            if let Some(batch) = material_batch(0, group.vertex_indices.len(), 0) {
                batches.push(batch);
            }
        } else {
            for (index, batch) in group.render_batches.iter().enumerate() {
                let (start, count, material_id) =
                    if group.additional_render_batches.len() == group.render_batches.len() {
                        let override_batch = &group.additional_render_batches[index];
                        (
                            override_batch.start_index as usize,
                            override_batch.index_count as usize,
                            override_batch.material_id as usize,
                        )
                    } else {
                        (
                            batch.start_index as usize,
                            batch.count as usize,
                            batch.material_id as usize,
                        )
                    };
                if let Some(template) = material_batch(start, count, material_id) {
                    batches.push(template);
                }
            }
        }
    }
    for doodad in root.doodad_placements_for_set(doodad_set) {
        if let Some(m2) = load_m2_template(&doodad.name, loader, time_ms) {
            let transform = ModelTransform::new(doodad.position, doodad.orientation, doodad.scale);
            let color = [
                f32::from(doodad.color[2]) / 255.0,
                f32::from(doodad.color[1]) / 255.0,
                f32::from(doodad.color[0]) / 255.0,
                f32::from(doodad.color[3]) / 255.0,
            ];
            append_wmo_doodad_geometry(
                &m2,
                transform,
                color,
                &mut vertices,
                &mut batches,
                &mut particles,
                &mut ribbons,
                &mut debug_markers,
                &mut debug_segments,
            );
        }
    }
    if vertices.is_empty() || batches.is_empty() {
        return None;
    }
    let (bounds_min, bounds_max) = template_bounds(&vertices);
    Some(ModelTemplate {
        vertices,
        batches,
        particles,
        ribbons,
        liquids,
        debug_markers,
        debug_segments,
        bounds_min,
        bounds_max,
    })
}

fn load_wmo_texture_names(name: &str, loader: &mut TextureLoader) -> Option<Vec<String>> {
    let root_bytes = loader.read_file(name)?;
    let root = match parse_wmo(&mut Cursor::new(&root_bytes)).ok()? {
        ParsedWmo::Root(root) => root,
        ParsedWmo::Group(_) => return None,
    };
    Some(root.textures)
}

fn add_blend_mesh_instances(
    instances: &[BlendMeshInstance],
    wmo_name: &str,
    placement: PlacementTransform,
    loader: &mut TextureLoader,
    cache: &mut ModelCache,
    out: &mut Vec<BlendMeshTriangle>,
) {
    let key = wmo_name.to_ascii_lowercase();
    if !cache.wmo_textures.contains_key(&key) {
        let textures = load_wmo_texture_names(wmo_name, loader);
        cache.wmo_textures.insert(key.clone(), textures);
    }
    let texture_names = cache
        .wmo_textures
        .get(&key)
        .and_then(|entry| entry.as_ref());
    for instance in instances {
        let texture_name = texture_names
            .and_then(|names| names.get(instance.texture_id as usize))
            .cloned();
        let texture_id = texture_name.as_deref().and_then(|name| loader.get(name));
        let fallback = texture_fallback(texture_name.as_deref(), instance.texture_id as usize);
        let transformed: Vec<[f32; 3]> = instance
            .vertices
            .iter()
            .map(|vertex| placement.transform_point(vertex.position))
            .collect();
        for triangle in &instance.triangles {
            let [a, b, c] = triangle.map(usize::from);
            let (Some(&pa), Some(&pb), Some(&pc)) =
                (transformed.get(a), transformed.get(b), transformed.get(c))
            else {
                continue;
            };
            let vertex_color = |index: usize| -> [f32; 4] {
                let [r, g, b, a] = instance.vertices[index].colors[0];
                [
                    f32::from(r) / 255.0,
                    f32::from(g) / 255.0,
                    f32::from(b) / 255.0,
                    f32::from(a) / 255.0,
                ]
            };
            out.push(BlendMeshTriangle {
                positions: [pa, pb, pc],
                uvs: [
                    instance.vertices[a].uv,
                    instance.vertices[b].uv,
                    instance.vertices[c].uv,
                ],
                colors: [vertex_color(a), vertex_color(b), vertex_color(c)],
                texture_id,
                fallback,
            });
        }
    }
}

fn build_cataclysm_blend_triangles(
    root: &RootAdt,
    chunk_map: &[Option<usize>],
) -> Vec<CataclysmBlendTriangle> {
    let placements: HashMap<u32, PlacementTransform> = root
        .wmo_placements
        .iter()
        .map(|placement| (placement.unique_id, placement.placement_transform()))
        .collect();
    let mut out = Vec::new();
    for instance in root.cataclysm_blend_mesh_instances() {
        let Some(transform) = placements.get(&instance.map_object_id).copied() else {
            continue;
        };
        let Some(Some(chunk_index)) = chunk_map.get(instance.chunk_index).copied() else {
            continue;
        };
        let Some(owner) = root.mcnk_chunks.get(instance.chunk_index) else {
            continue;
        };
        let header = owner.header.position;
        let vertices: Vec<_> = instance
            .vertices
            .iter()
            .map(|vertex| {
                let world = transform.transform_point(vertex.position);
                let normal = transform.transform_normal(vertex.normal);
                let uv = [
                    (header[1] - world[1]) / TERRAIN_TILE_SIZE,
                    (header[0] - world[0]) / TERRAIN_TILE_SIZE,
                ];
                let color = [
                    f32::from(vertex.color[2]) / 127.0,
                    f32::from(vertex.color[1]) / 127.0,
                    f32::from(vertex.color[0]) / 127.0,
                ];
                let lighting = [
                    f32::from(vertex.lighting[2]),
                    f32::from(vertex.lighting[1]),
                    f32::from(vertex.lighting[0]),
                ];
                (
                    world,
                    normal,
                    uv,
                    color,
                    lighting,
                    vertex.weight.clamp(0.0, 1.0),
                )
            })
            .collect();
        for triangle in &instance.triangles {
            let [a, b, c] = triangle.map(usize::from);
            let Some(&(pa, na, uva, ca, la, wa)) = vertices.get(a) else {
                continue;
            };
            let Some(&(pb, nb, uvb, cb, lb, wb)) = vertices.get(b) else {
                continue;
            };
            let Some(&(pc, nc, uvc, cc, lc, wc)) = vertices.get(c) else {
                continue;
            };
            out.push(CataclysmBlendTriangle {
                positions: [pa, pb, pc],
                normals: [na, nb, nc],
                uvs: [uva, uvb, uvc],
                colors: [ca, cb, cc],
                lighting: [la, lb, lc],
                weights: [wa, wb, wc],
                chunk_index,
            });
        }
    }
    out
}

fn append_adt_debug_geometry(
    root: &RootAdt,
    markers: &mut Vec<DebugMarker>,
    segments: &mut Vec<DebugSegment>,
) {
    for chunk in &root.mcnk_chunks {
        if let Some(mcse) = &chunk.sound_emitters {
            for emitter in &mcse.emitters {
                markers.push(DebugMarker {
                    position: emitter.position,
                    color: [255, 220, 0],
                    size: 4.0,
                });
            }
            for emitter in &mcse.legacy_emitters {
                markers.push(DebugMarker {
                    position: emitter.position,
                    color: [255, 220, 0],
                    size: 4.0,
                });
            }
        }
        let pos = chunk.header.position;
        for cell_y in 0..8 {
            for cell_x in 0..8 {
                let height = chunk
                    .heights
                    .as_ref()
                    .and_then(|heights| heights.heights.get((cell_y + 1) * 9 + cell_y * 8 + cell_x))
                    .copied()
                    .unwrap_or(0.0);
                let center = [
                    pos[0] - (2 * cell_y + 1) as f32 * GRID_STEP,
                    pos[1] - (2 * cell_x + 1) as f32 * GRID_STEP,
                    pos[2] + height,
                ];
                let pred = chunk.header.get_pred_texture(cell_x, cell_y);
                let palette = [[210, 210, 210], [255, 90, 90], [90, 255, 90], [90, 90, 255]];
                markers.push(DebugMarker {
                    position: center,
                    color: palette[usize::from(pred).min(3)],
                    size: 0.0,
                });
                if chunk.header.is_no_effect_doodad(cell_x, cell_y) {
                    markers.push(DebugMarker {
                        position: center,
                        color: [255, 40, 40],
                        size: 2.0,
                    });
                }
            }
        }
    }
    if let Some(mfbo) = &root.flight_bounds {
        let max_x = root
            .mcnk_chunks
            .iter()
            .map(|chunk| chunk.header.position[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let max_y = root
            .mcnk_chunks
            .iter()
            .map(|chunk| chunk.header.position[1])
            .fold(f32::NEG_INFINITY, f32::max);
        if max_x.is_finite() && max_y.is_finite() {
            let offsets = [
                [0.0_f32, 0.0],
                [0.0, -266.666_66],
                [0.0, -533.333_3],
                [-266.666_66, 0.0],
                [-266.666_66, -266.666_66],
                [-266.666_66, -533.333_3],
                [-533.333_3, 0.0],
                [-533.333_3, -266.666_66],
                [-533.333_3, -533.333_3],
            ];
            for (plane, color) in [
                (&mfbo.max_plane, [0, 200, 255]),
                (&mfbo.min_plane, [255, 140, 0]),
            ] {
                let points: Vec<[f32; 3]> = offsets
                    .iter()
                    .enumerate()
                    .map(|(index, offset)| {
                        [
                            max_x + offset[0],
                            max_y + offset[1],
                            f32::from(plane[index]),
                        ]
                    })
                    .collect();
                for index in 0..9 {
                    if index % 3 < 2 {
                        segments.push(DebugSegment {
                            start: points[index],
                            end: points[index + 1],
                            color,
                        });
                    }
                    if index < 6 {
                        segments.push(DebugSegment {
                            start: points[index],
                            end: points[index + 3],
                            color,
                        });
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add_template_geometry(
    template: &ModelTemplate,
    placement: PlacementTransform,
    out_triangles: &mut Vec<ModelTriangle>,
    out_particles: &mut Vec<ParticleSprite>,
    out_ribbons: &mut Vec<RibbonSegment>,
    out_liquids: &mut Vec<WmoLiquidPlacement>,
    out_markers: &mut Vec<DebugMarker>,
    out_segments: &mut Vec<DebugSegment>,
) {
    let transformed: Vec<([f32; 3], [f32; 3])> = template
        .vertices
        .iter()
        .map(|vertex| {
            (
                placement.transform_point(vertex.position),
                placement.transform_normal(vertex.normal),
            )
        })
        .collect();
    let placement_origin = placement.transform_point([0.0, 0.0, 0.0]);
    let world_billboards: Vec<Option<BillboardVertex>> = template
        .vertices
        .iter()
        .map(|vertex| {
            if vertex.billboards.is_empty() {
                return None;
            }
            let billboard_weight: f32 = vertex.billboards.iter().map(|part| part.weight).sum();
            let transformed_base = placement.transform_point(vertex.base_position);
            let base_position = [
                transformed_base[0] - placement_origin[0] * billboard_weight,
                transformed_base[1] - placement_origin[1] * billboard_weight,
                transformed_base[2] - placement_origin[2] * billboard_weight,
            ];
            let base_normal_length = dot(vertex.base_normal, vertex.base_normal).sqrt();
            let transformed_normal = placement.transform_normal(vertex.base_normal);
            let base_normal = [
                transformed_normal[0] * base_normal_length,
                transformed_normal[1] * base_normal_length,
                transformed_normal[2] * base_normal_length,
            ];
            Some(BillboardVertex {
                base_position,
                base_normal,
                parts: vertex
                    .billboards
                    .iter()
                    .map(|part| BillboardPart {
                        mode: part.mode,
                        weight: part.weight,
                        anchor: placement.transform_point(part.anchor),
                        offset: [
                            part.offset[0] * placement.scale,
                            part.offset[1] * placement.scale,
                            part.offset[2] * placement.scale,
                        ],
                        normal: part.normal,
                    })
                    .collect(),
            })
        })
        .collect();
    for batch in &template.batches {
        for triangle in &batch.triangles {
            let [a, b, c] = *triangle;
            let Some(&(pa, na)) = transformed.get(a as usize) else {
                continue;
            };
            let Some(&(pb, nb)) = transformed.get(b as usize) else {
                continue;
            };
            let Some(&(pc, nc)) = transformed.get(c as usize) else {
                continue;
            };
            let positions = [pa, pb, pc];
            let mut normals = [na, nb, nc];
            let normal_valid = normals.iter().all(|normal| dot(*normal, *normal) > 1e-6);
            if !normal_valid {
                let face = face_normal(pa, pb, pc);
                normals = [face; 3];
            }
            let has_billboards = [a, b, c].iter().any(|index| {
                world_billboards
                    .get(*index as usize)
                    .is_some_and(Option::is_some)
            });
            let billboard_vertices = has_billboards.then(|| {
                Box::new([a, b, c].map(|index| {
                    world_billboards
                        .get(index as usize)
                        .and_then(Clone::clone)
                        .unwrap_or_else(|| {
                            let (position, normal) = transformed[index as usize];
                            BillboardVertex {
                                base_position: position,
                                base_normal: normal,
                                parts: Vec::new(),
                            }
                        })
                }))
            });
            let layers = batch
                .layers
                .iter()
                .map(|layer| {
                    let uv_for = |index: usize| {
                        let vertex = &template.vertices[index];
                        let uv = match layer.mapping {
                            TextureMapping::Uv1 => vertex.uv2.unwrap_or(vertex.uv),
                            _ => vertex.uv,
                        };
                        layer.uv_transform.apply(uv)
                    };
                    TriangleTextureLayer {
                        texture_id: layer.texture_id,
                        fallback: layer.fallback,
                        uvs: [uv_for(a as usize), uv_for(b as usize), uv_for(c as usize)],
                        mapping: layer.mapping,
                        clamp_s: layer.clamp_s,
                        clamp_t: layer.clamp_t,
                    }
                })
                .collect();
            out_triangles.push(ModelTriangle {
                positions,
                normals,
                billboard_vertices,
                layers,
                blend: batch.blend,
                unlit: batch.unlit,
                two_sided: batch.two_sided,
                color: batch.color,
                alpha: batch.alpha,
                vertex_colors: [
                    template.vertices[a as usize].color,
                    template.vertices[b as usize].color,
                    template.vertices[c as usize].color,
                ],
                emissive: batch.emissive,
                shader_id: batch.shader_id,
                wmo_shader: batch.wmo_shader,
                wmo_lighting: batch.wmo_lighting.map(|mut lighting| {
                    if let Some(fog) = &mut lighting.fog {
                        fog.position = placement.transform_point(fog.position);
                    }
                    lighting
                }),
            });
        }
    }
    for liquid in &template.liquids {
        out_liquids.push(WmoLiquidPlacement {
            positions: liquid
                .mesh
                .vertices
                .iter()
                .map(|&position| placement.transform_point(position))
                .collect(),
            triangles: liquid
                .mesh
                .triangles
                .iter()
                .map(|[a, b, c]| [*a as u16, *b as u16, *c as u16])
                .collect(),
            vertices: liquid.vertices.clone(),
            x_verts: liquid.x_verts,
            liquid_type_id: liquid.liquid_type_id,
        });
    }
    for particle in &template.particles {
        out_particles.push(ParticleSprite {
            position: placement.transform_point(particle.position),
            size: particle.size * placement.scale,
            size_y: particle.size_y * placement.scale,
            rotation: particle.rotation,
            uv_min: particle.uv_min,
            uv_max: particle.uv_max,
            color: particle.color,
            alpha: particle.alpha,
            texture_id: particle.texture_id,
            fallback: particle.fallback,
            blend: particle.blend,
        });
    }
    for ribbon in &template.ribbons {
        out_ribbons.push(RibbonSegment {
            start: placement.transform_point(ribbon.start),
            end: placement.transform_point(ribbon.end),
            half_width: ribbon.half_width * placement.scale,
            height_above: ribbon.height_above * placement.scale,
            height_below: ribbon.height_below * placement.scale,
            uv_start: ribbon.uv_start,
            uv_end: ribbon.uv_end,
            color: ribbon.color,
            alpha: ribbon.alpha,
            texture_id: ribbon.texture_id,
            fallback: ribbon.fallback,
            blend: ribbon.blend,
        });
    }
    for marker in &template.debug_markers {
        out_markers.push(DebugMarker {
            position: placement.transform_point(marker.position),
            color: marker.color,
            size: marker.size,
        });
    }
    for segment in &template.debug_segments {
        out_segments.push(DebugSegment {
            start: placement.transform_point(segment.start),
            end: placement.transform_point(segment.end),
            color: segment.color,
        });
    }
}

#[derive(Default)]
struct ModelCache {
    m2: HashMap<String, Option<ModelTemplate>>,
    wmo: HashMap<String, Option<ModelTemplate>>,
    wmo_textures: HashMap<String, Option<Vec<String>>>,
}

#[derive(Default)]
struct TileGeometry {
    triangles: Vec<ModelTriangle>,
    blend_meshes: Vec<BlendMeshTriangle>,
    particles: Vec<ParticleSprite>,
    ribbons: Vec<RibbonSegment>,
    wmo_liquids: Vec<WmoLiquidPlacement>,
    debug_markers: Vec<DebugMarker>,
    debug_segments: Vec<DebugSegment>,
}

fn neighbor_tile_paths(path: &Path, tile_x: u32, tile_y: u32) -> Vec<PathBuf> {
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let Some(tile) = parse_adt_tile_name(file_name) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for dy in -1..=1 {
        for dx in -1..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let nx = tile_x as i32 + dx;
            let ny = tile_y as i32 + dy;
            if nx < 0 || ny < 0 {
                continue;
            }
            let candidate = parent.join(adt_file_name(tile.map, nx as u32, ny as u32));
            if candidate.is_file() {
                paths.push(candidate);
            }
        }
    }
    paths
}

fn placement_overlaps_tile(
    template: &ModelTemplate,
    placement: PlacementTransform,
    bounds: [f32; 4],
) -> bool {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &x in &[template.bounds_min[0], template.bounds_max[0]] {
        for &y in &[template.bounds_min[1], template.bounds_max[1]] {
            for &z in &[template.bounds_min[2], template.bounds_max[2]] {
                let world = placement.transform_point([x, y, z]);
                min_x = min_x.min(world[0]);
                max_x = max_x.max(world[0]);
                min_y = min_y.min(world[1]);
                max_y = max_y.max(world[1]);
            }
        }
    }
    min_x <= bounds[1] && max_x >= bounds[0] && min_y <= bounds[3] && max_y >= bounds[2]
}

fn placement_near_tile(placement: PlacementTransform, bounds: [f32; 4], margin: f32) -> bool {
    let origin = placement.transform_point([0.0, 0.0, 0.0]);
    origin[0] >= bounds[0] - margin
        && origin[0] <= bounds[1] + margin
        && origin[1] >= bounds[2] - margin
        && origin[1] <= bounds[3] + margin
}

#[allow(clippy::too_many_arguments)]
fn load_tile_models(
    root: &RootAdt,
    loader: &mut TextureLoader,
    time_ms: f64,
    cache: &mut ModelCache,
    tile_bounds: Option<[f32; 4]>,
    hide_models: &[String],
    mut seen_placements: Option<&mut HashSet<(u8, u32)>>,
    out: &mut TileGeometry,
) {
    for placement in &root.doodad_placements {
        let Some(name) = root.model_name(placement.name_id) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        if hide_models.iter().any(|pattern| key.contains(pattern)) {
            continue;
        }
        if let Some(seen) = seen_placements.as_deref_mut()
            && !seen.insert((0, placement.unique_id))
        {
            continue;
        }
        let transform = placement.placement_transform();
        if let Some(bounds) = tile_bounds
            && !placement_near_tile(transform, bounds, TERRAIN_TILE_SIZE * 2.0)
        {
            continue;
        }
        if !cache.m2.contains_key(&key) {
            let template = load_m2_template(name, loader, time_ms);
            cache.m2.insert(key.clone(), template);
        }
        if let Some(Some(template)) = cache.m2.get(&key) {
            if let Some(bounds) = tile_bounds
                && !placement_overlaps_tile(template, transform, bounds)
            {
                continue;
            }
            add_template_geometry(
                template,
                transform,
                &mut out.triangles,
                &mut out.particles,
                &mut out.ribbons,
                &mut out.wmo_liquids,
                &mut out.debug_markers,
                &mut out.debug_segments,
            );
        }
    }

    let mut blend_by_object: HashMap<u32, Vec<BlendMeshInstance>> = HashMap::new();
    for instance in root.blend_mesh_instances() {
        blend_by_object
            .entry(instance.map_object_id)
            .or_default()
            .push(instance);
    }

    for placement in &root.wmo_placements {
        let Some(name) = root.wmo_name(placement.name_id) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        if let Some(seen) = seen_placements.as_deref_mut()
            && !seen.insert((1, placement.unique_id))
        {
            continue;
        }
        let transform = placement.placement_transform();
        if let Some(bounds) = tile_bounds
            && !placement_near_tile(transform, bounds, TERRAIN_TILE_SIZE * 2.0)
        {
            continue;
        }
        let cache_key = format!("{key}#{}", placement.doodad_set);
        if !cache.wmo.contains_key(&cache_key) {
            let template = load_wmo_template(name, loader, time_ms, placement.doodad_set);
            cache.wmo.insert(cache_key.clone(), template);
        }
        if let Some(Some(template)) = cache.wmo.get(&cache_key) {
            if let Some(bounds) = tile_bounds
                && !placement_overlaps_tile(template, transform, bounds)
            {
                continue;
            }
            add_template_geometry(
                template,
                transform,
                &mut out.triangles,
                &mut out.particles,
                &mut out.ribbons,
                &mut out.wmo_liquids,
                &mut out.debug_markers,
                &mut out.debug_segments,
            );
        }
        if let Some(instances) = blend_by_object.get(&placement.unique_id) {
            add_blend_mesh_instances(
                instances,
                name,
                transform,
                loader,
                cache,
                &mut out.blend_meshes,
            );
        }
    }
}

#[derive(Clone, Copy)]
struct Camera {
    yaw: f32,
    pitch: f32,
}

impl Camera {
    fn from_degrees(yaw_deg: f32, pitch_deg: f32) -> Self {
        Self {
            yaw: yaw_deg.to_radians(),
            pitch: pitch_deg.to_radians(),
        }
    }

    fn basis(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        let right = [cy, sy, 0.0];
        let v = [-sy, cy, 0.0];
        let sinp = self.pitch.sin();
        let cosp = self.pitch.cos();
        let up = [v[0] * sinp, v[1] * sinp, cosp];
        let to_camera = [-v[0] * cosp, -v[1] * cosp, sinp];
        (right, up, to_camera)
    }

    fn to_camera(self) -> [f32; 3] {
        self.basis().2
    }

    fn project_raw(self, point: [f32; 3]) -> (f32, f32, f32) {
        let (right, up, to_camera) = self.basis();
        (dot(point, right), dot(point, up), dot(point, to_camera))
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

struct ViewTransform {
    camera: Camera,
    scale: f32,
    center_h: f32,
    center_v: f32,
    width: u32,
    height: u32,
}

impl ViewTransform {
    fn from_points(
        camera: Camera,
        points: impl Iterator<Item = [f32; 3]>,
        width: u32,
        height: u32,
    ) -> Option<Self> {
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        for point in points {
            let (h, v, _) = camera.project_raw(point);
            min_h = min_h.min(h);
            max_h = max_h.max(h);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        if !min_h.is_finite() {
            return None;
        }
        let span_h = (max_h - min_h).max(1e-3);
        let span_v = (max_v - min_v).max(1e-3);
        let scale = ((width as f32 - 30.0) / span_h).min((height as f32 - 30.0) / span_v);
        Some(Self {
            camera,
            scale,
            center_h: (min_h + max_h) * 0.5,
            center_v: (min_v + max_v) * 0.5,
            width,
            height,
        })
    }

    fn new(
        camera: Camera,
        chunks: &[ChunkMesh],
        water: &[WaterSurface],
        width: u32,
        height: u32,
    ) -> Option<Self> {
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        let mut min_v = f32::INFINITY;
        let mut max_v = f32::NEG_INFINITY;
        let mut visit = |point: [f32; 3]| {
            let (h, v, _) = camera.project_raw(point);
            min_h = min_h.min(h);
            max_h = max_h.max(h);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        };
        for mesh in chunks {
            for &point in &mesh.positions {
                visit(point);
            }
        }
        for surface in water {
            if !surface.affects_bounds {
                continue;
            }
            for &point in &surface.positions {
                visit(point);
            }
        }
        if !min_h.is_finite() {
            return None;
        }
        let span_h = (max_h - min_h).max(1e-3);
        let span_v = (max_v - min_v).max(1e-3);
        let scale = ((width as f32 - 30.0) / span_h).min((height as f32 - 30.0) / span_v);
        Some(Self {
            camera,
            scale,
            center_h: (min_h + max_h) * 0.5,
            center_v: (min_v + max_v) * 0.5,
            width,
            height,
        })
    }

    fn from_focus(camera: Camera, center: [f32; 3], radius: f32, width: u32, height: u32) -> Self {
        let (h, v, _) = camera.project_raw(center);
        let min_dim = width.min(height) as f32;
        let scale = ((min_dim * 0.5 - 16.0).max(1.0)) / radius.max(0.1);
        Self {
            camera,
            scale,
            center_h: h,
            center_v: v,
            width,
            height,
        }
    }

    fn fixed_top(tile_x: u32, tile_y: u32, width: u32, height: u32) -> Self {
        let [min_x, max_x, min_y, max_y] = tile_world_bounds(tile_x, tile_y);
        // The top camera maps h = -world_y and v = world_x.
        let min_h = -max_y;
        let max_h = -min_y;
        let min_v = min_x;
        let max_v = max_x;
        Self {
            camera: Camera::from_degrees(-90.0, 90.0),
            scale: width as f32 / TERRAIN_TILE_SIZE,
            center_h: (min_h + max_h) * 0.5,
            center_v: (min_v + max_v) * 0.5,
            width,
            height,
        }
    }

    fn from_tile_grid(
        camera: Camera,
        min_tile_x: u32,
        max_tile_x: u32,
        min_tile_y: u32,
        max_tile_y: u32,
        tile_pixels: u32,
    ) -> Self {
        let tile_size = TERRAIN_TILE_SIZE;
        let min_x = (31.0 - max_tile_y as f32) * tile_size;
        let max_x = (32.0 - min_tile_y as f32) * tile_size;
        let min_y = (31.0 - max_tile_x as f32) * tile_size;
        let max_y = (32.0 - min_tile_x as f32) * tile_size;
        let min_h = -max_y;
        let max_h = -min_y;
        let min_v = min_x;
        let max_v = max_x;
        let tiles_x = max_tile_x - min_tile_x + 1;
        let tiles_y = max_tile_y - min_tile_y + 1;
        Self {
            camera,
            scale: tile_pixels as f32 / tile_size,
            center_h: (min_h + max_h) * 0.5,
            center_v: (min_v + max_v) * 0.5,
            width: tiles_x * tile_pixels,
            height: tiles_y * tile_pixels,
        }
    }

    fn project(&self, point: [f32; 3]) -> [f32; 3] {
        let (h, v, d) = self.camera.project_raw(point);
        [
            (h - self.center_h) * self.scale + self.width as f32 * 0.5,
            -(v - self.center_v) * self.scale + self.height as f32 * 0.5,
            d,
        ]
    }
}

fn sample_mip_mode(mip: &MipLevel, u: f32, v: f32, clamp_s: bool, clamp_t: bool) -> [f32; 4] {
    if mip.width == 0 || mip.height == 0 {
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
    let x = u * mip.width as f32 - 0.5;
    let y = v * mip.height as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = if clamp_s {
            ix.clamp(0, mip.width as i32 - 1)
        } else {
            ix.rem_euclid(mip.width as i32)
        } as usize;
        let wy = if clamp_t {
            iy.clamp(0, mip.height as i32 - 1)
        } else {
            iy.rem_euclid(mip.height as i32)
        } as usize;
        mip.pixels[wy * mip.width + wx]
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

fn sample_chain_mode(
    mips: &[MipLevel],
    u: f32,
    v: f32,
    lod: f32,
    clamp_s: bool,
    clamp_t: bool,
) -> [f32; 4] {
    if mips.is_empty() {
        return [120.0, 120.0, 110.0, 255.0];
    }
    let max_lod = (mips.len() - 1) as f32;
    let lod = lod.clamp(0.0, max_lod);
    let low = lod.floor() as usize;
    let high = (low + 1).min(mips.len() - 1);
    let fraction = lod - low as f32;
    let a = sample_mip_mode(&mips[low], u, v, clamp_s, clamp_t);
    if high == low {
        return a;
    }
    let b = sample_mip_mode(&mips[high], u, v, clamp_s, clamp_t);
    let mut out = [0.0; 4];
    for channel in 0..4 {
        out[channel] = a[channel] * (1.0 - fraction) + b[channel] * fraction;
    }
    out
}

fn sample_chain(mips: &[MipLevel], u: f32, v: f32, lod: f32) -> [f32; 4] {
    sample_chain_mode(mips, u, v, lod, false, false)
}

fn sample_texture(tex: &Texture, u: f32, v: f32, lod: f32) -> [f32; 4] {
    sample_chain(&tex.mips, u, v, lod)
}

fn sample_cube_map(tex: &Texture, reflection: [f32; 3]) -> [f32; 4] {
    let Some(mip) = tex.mips.first() else {
        return [0.0, 0.0, 0.0, 255.0];
    };
    if mip.width == 0 || mip.height == 0 || mip.width != mip.height.saturating_mul(6) {
        return [0.0, 0.0, 0.0, 255.0];
    }
    // Terrain normals and view vectors use Z-up world coordinates. Cube-map
    // faces use the API convention with +Y up, matching the stored BLP strip.
    let d = [reflection[0], reflection[2], -reflection[1]];
    let abs = [d[0].abs(), d[1].abs(), d[2].abs()];
    let (face, sc, tc, ma) = if abs[0] >= abs[1] && abs[0] >= abs[2] {
        if d[0] >= 0.0 {
            (0usize, -d[2], -d[1], abs[0])
        } else {
            (1usize, d[2], -d[1], abs[0])
        }
    } else if abs[1] >= abs[2] {
        if d[1] >= 0.0 {
            (2usize, d[0], d[2], abs[1])
        } else {
            (3usize, d[0], -d[2], abs[1])
        }
    } else if d[2] >= 0.0 {
        (4usize, d[0], -d[1], abs[2])
    } else {
        (5usize, -d[0], -d[1], abs[2])
    };
    if ma <= f32::EPSILON {
        return [0.0, 0.0, 0.0, 255.0];
    }
    let u = ((sc / ma + 1.0) * 0.5).clamp(0.0, 1.0);
    let v = ((tc / ma + 1.0) * 0.5).clamp(0.0, 1.0);
    // GPU cube faces are +X, -X, +Y, -Y, +Z, -Z. The WoW BLP strip maps
    // those faces to strips 0, 2, 4, 5, 3, 1.
    let strip = match face {
        0 => 0,
        1 => 2,
        2 => 4,
        3 => 5,
        4 => 3,
        _ => 1,
    };
    let face_size = mip.height;
    let face_start = strip * face_size;
    let x = u * face_size as f32 - 0.5;
    let y = v * face_size as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = (face_start as i32 + ix)
            .clamp(face_start as i32, (face_start + face_size - 1) as i32)
            as usize;
        let wy = iy.clamp(0, mip.height as i32 - 1) as usize;
        mip.pixels[wy * mip.width + wx]
    };
    let c00 = sample(x0, y0);
    let c10 = sample(x0 + 1, y0);
    let c01 = sample(x0, y0 + 1);
    let c11 = sample(x0 + 1, y0 + 1);
    let mut out = [0.0_f32; 4];
    for channel in 0..4 {
        let top = f32::from(c00[channel]) * (1.0 - fx) + f32::from(c10[channel]) * fx;
        let bottom = f32::from(c01[channel]) * (1.0 - fx) + f32::from(c11[channel]) * fx;
        out[channel] = top * (1.0 - fy) + bottom * fy;
    }
    out
}

fn sample_alpha(mips: &[MipLevel], u: f32, v: f32, _lod: f32) -> [f32; 3] {
    // Match the viewer: clamp-to-edge alpha sampling with the 31/32 UV inset
    // prevents bleeding the opposite edge across chunk borders.
    let Some(mip) = mips.first() else {
        return [0.0; 3];
    };
    if mip.width == 0 || mip.height == 0 {
        return [0.0; 3];
    }
    let u = (u * 0.96875).clamp(0.0, 1.0);
    let v = (v * 0.96875).clamp(0.0, 1.0);
    let x = u * mip.width as f32 - 0.5;
    let y = v * mip.height as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = ix.clamp(0, mip.width as i32 - 1) as usize;
        let wy = iy.clamp(0, mip.height as i32 - 1) as usize;
        mip.pixels[wy * mip.width + wx]
    };
    let c00 = sample(x0, y0);
    let c10 = sample(x0 + 1, y0);
    let c01 = sample(x0, y0 + 1);
    let c11 = sample(x0 + 1, y0 + 1);
    let mut out = [0.0; 3];
    for channel in 0..3 {
        let top = f32::from(c00[channel]) * (1.0 - fx) + f32::from(c10[channel]) * fx;
        let bottom = f32::from(c01[channel]) * (1.0 - fx) + f32::from(c11[channel]) * fx;
        out[channel] = (top * (1.0 - fy) + bottom * fy) / 255.0;
    }
    out
}

fn shadow_factor(shadows: &[u8], u: f32, v: f32, shadow_size: usize) -> f32 {
    if shadows.len() < shadow_size * shadow_size / 8 {
        return 1.0;
    }
    let max = shadow_size.saturating_sub(1);
    let x = ((u.clamp(0.0, 0.999_9) * shadow_size as f32) as usize).min(max);
    let y = ((v.clamp(0.0, 0.999_9) * shadow_size as f32) as usize).min(max);
    let row_bytes = shadow_size.div_ceil(8).max(1);
    let byte = shadows[y * row_bytes + (x / 8)];
    if (byte >> (x % 8)) & 1 != 0 {
        0.78
    } else {
        1.0
    }
}

fn compute_lods(
    mesh: &ChunkMesh,
    textures: &[Texture],
    uv_gradient: ([f32; 2], [f32; 2]),
) -> ([f32; 4], f32) {
    let mut lods = [0.0_f32; 4];
    for (index, layer) in mesh.layers.iter().take(4).enumerate() {
        let Some(texture_id) = layer.texture_id else {
            continue;
        };
        let Some(texture) = textures.get(texture_id) else {
            continue;
        };
        let (width, height) = texture.base_size();
        let (du_dx, du_dy) = (uv_gradient.0[0], uv_gradient.0[1]);
        let (dv_dx, dv_dy) = (uv_gradient.1[0], uv_gradient.1[1]);
        let scale = layer.uv_scale;
        let rho_x = ((du_dx * scale * width as f32).powi(2)
            + (dv_dx * scale * height as f32).powi(2))
        .sqrt();
        let rho_y = ((du_dy * scale * width as f32).powi(2)
            + (dv_dy * scale * height as f32).powi(2))
        .sqrt();
        let max_lod = (texture.mips.len().saturating_sub(1)) as f32;
        lods[index] = rho_x.max(rho_y).max(1.0).log2().clamp(0.0, max_lod);
    }
    let (du_dx, du_dy) = (uv_gradient.0[0], uv_gradient.0[1]);
    let (dv_dx, dv_dy) = (uv_gradient.1[0], uv_gradient.1[1]);
    let alpha_rho_x = ((du_dx * 64.0).powi(2) + (dv_dx * 64.0).powi(2)).sqrt();
    let alpha_rho_y = ((du_dy * 64.0).powi(2) + (dv_dy * 64.0).powi(2)).sqrt();
    let alpha_lod = alpha_rho_x
        .max(alpha_rho_y)
        .max(1.0)
        .log2()
        .min((mesh.alpha_mips.len().saturating_sub(1)) as f32);
    (lods, alpha_lod)
}

fn sample_layers(
    mesh: &ChunkMesh,
    textures: &[Texture],
    u: f32,
    v: f32,
    lods: [f32; 4],
    alpha_lod: f32,
    reflection: [f32; 3],
) -> [f32; 3] {
    let apply_material = |mut color: [f32; 3]| -> [f32; 3] {
        if let Some(env) = mesh
            .material_env_map
            .and_then(|texture_id| textures.get(texture_id))
            .filter(|texture| texture.cube_map)
        {
            let sample = sample_cube_map(env, reflection);
            let strength = match mesh.material_shader.clamp(0, 3) {
                0 => 0.12,
                1 => 0.18,
                2 => 0.24,
                _ => 0.30,
            };
            for channel in 0..3 {
                color[channel] = (color[channel] + sample[channel] * strength).clamp(0.0, 255.0);
            }
        }
        color
    };
    let layer_count = mesh.layers.len().min(4);
    if layer_count == 0 {
        return apply_material([120.0, 120.0, 110.0]);
    }
    let sample_layer = |layer_index: usize| -> [f32; 3] {
        let layer = &mesh.layers[layer_index];
        let u = u * layer.uv_scale + layer.uv_offset[0];
        let v = v * layer.uv_scale + layer.uv_offset[1];
        let mut color = match layer
            .texture_id
            .and_then(|texture_id| textures.get(texture_id))
        {
            Some(texture) if layer.reflection && texture.cube_map => {
                let sample = sample_cube_map(texture, reflection);
                [sample[0], sample[1], sample[2]]
            }
            Some(texture) => {
                let sample = sample_texture(texture, u, v, lods[layer_index]);
                [sample[0], sample[1], sample[2]]
            }
            None => layer.fallback,
        };
        if layer.overbright {
            for channel in &mut color {
                *channel = (*channel * 2.0).min(255.0);
            }
        }
        color
    };

    let mut color = sample_layer(0);
    if layer_count == 1 {
        return apply_material(color);
    }

    // 4-bit (small) alpha maps are composited sequentially, while 8-bit
    // (big) alpha maps store direct per-layer weights.
    let alphas = sample_alpha(&mesh.alpha_mips, u, v, alpha_lod);
    if mesh.big_alpha {
        // 8-bit alpha maps store each layer's share directly. Layer 0 takes
        // what the others leave; if the shares exceed one they are normalized.
        let sum = alphas[0] + alphas[1] + alphas[2];
        let base_over = sum > 1.0;
        let mut weights = [
            if base_over { 0.0 } else { 1.0 - sum },
            alphas[0],
            alphas[1],
            alphas[2],
        ];
        if base_over {
            for weight in weights.iter_mut().skip(1) {
                *weight /= sum;
            }
        }
        let mut used_height = false;
        for (index, layer) in mesh.layers.iter().enumerate().take(layer_count) {
            if let Some(height_texture) = layer
                .height_texture_id
                .and_then(|texture_id| textures.get(texture_id))
            {
                let u = u * layer.uv_scale + layer.uv_offset[0];
                let v = v * layer.uv_scale + layer.uv_offset[1];
                let sample = sample_texture(height_texture, u, v, lods[index]);
                let height = sample[3] / 255.0;
                weights[index] *= height * layer.height_scale + layer.height_offset;
                used_height = true;
            }
        }
        if used_height {
            let max_weight = weights
                .iter()
                .take(layer_count)
                .copied()
                .fold(0.0_f32, f32::max);
            for weight in weights.iter_mut().take(layer_count) {
                *weight *= 1.0 - (max_weight - *weight).clamp(0.0, 1.0);
            }
        }
        let total: f32 = weights.iter().take(layer_count).sum();
        if total > 0.0 {
            for weight in weights.iter_mut().take(layer_count) {
                *weight /= total;
            }
        } else {
            weights[0] = 1.0;
        }
        let mut out = [0.0_f32; 3];
        for (layer_index, &weight) in weights.iter().enumerate().take(layer_count) {
            if weight <= 0.0 {
                continue;
            }
            let layer_color = sample_layer(layer_index);
            for channel in 0..3 {
                out[channel] += layer_color[channel] * weight;
            }
        }
        return apply_material([
            out[0].clamp(0.0, 255.0),
            out[1].clamp(0.0, 255.0),
            out[2].clamp(0.0, 255.0),
        ]);
    }
    for layer_index in 1..layer_count {
        let mut alpha = alphas[layer_index - 1];
        let layer = &mesh.layers[layer_index];
        if let Some(height_texture) = layer
            .height_texture_id
            .and_then(|texture_id| textures.get(texture_id))
        {
            let u = u * layer.uv_scale + layer.uv_offset[0];
            let v = v * layer.uv_scale + layer.uv_offset[1];
            let sample = sample_texture(height_texture, u, v, lods[layer_index]);
            let height = sample[3] / 255.0;
            alpha = (alpha + height * layer.height_offset * layer.height_scale).clamp(0.0, 1.0);
        }
        if alpha <= 0.001 {
            continue;
        }
        let layer_color = sample_layer(layer_index);
        for channel in 0..3 {
            color[channel] = color[channel] * (1.0 - alpha) + layer_color[channel] * alpha;
        }
    }
    apply_material(color)
}

fn rasterize_triangle(
    p: [(f32, f32, f32); 3],
    width: u32,
    height: u32,
    mut visit: impl FnMut(u32, u32, f32, [f32; 3]),
) {
    let [p0, p1, p2] = p;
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

struct ResolvedLayer {
    texture_id: Option<usize>,
    fallback: [u8; 3],
    uvs: [[f32; 2]; 3],
    clamp_s: bool,
    clamp_t: bool,
}

fn env_map_uv(camera: Camera, normal: [f32; 3]) -> [f32; 2] {
    let (right, up, to_camera) = camera.basis();
    sphere_map_uv(normal, right, up, to_camera)
}

fn billboard_basis(mode: BillboardMode, camera: Camera) -> [[f32; 3]; 3] {
    let (right, up, to_camera) = camera.basis();
    match mode {
        BillboardMode::Spherical => [to_camera, right, up],
        BillboardMode::CylindricalLockX => cylindrical_billboard_basis(0, [1.0, 0.0, 0.0], camera),
        BillboardMode::CylindricalLockY => cylindrical_billboard_basis(1, [0.0, 1.0, 0.0], camera),
        BillboardMode::CylindricalLockZ => cylindrical_billboard_basis(2, [0.0, 0.0, 1.0], camera),
    }
}

fn cylindrical_billboard_basis(axis_index: usize, axis: [f32; 3], camera: Camera) -> [[f32; 3]; 3] {
    let (right, _, to_camera) = camera.basis();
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

fn transform_by_basis(basis: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    [
        basis[0][0] * vector[0] + basis[1][0] * vector[1] + basis[2][0] * vector[2],
        basis[0][1] * vector[0] + basis[1][1] * vector[1] + basis[2][1] * vector[2],
        basis[0][2] * vector[0] + basis[1][2] * vector[1] + basis[2][2] * vector[2],
    ]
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

fn resolve_model_triangle_geometry(
    triangle: &ModelTriangle,
    camera: Camera,
) -> ([[f32; 3]; 3], [[f32; 3]; 3]) {
    let Some(vertices) = triangle.billboard_vertices.as_deref() else {
        return (triangle.positions, triangle.normals);
    };
    let bases = [
        billboard_basis(BillboardMode::Spherical, camera),
        billboard_basis(BillboardMode::CylindricalLockX, camera),
        billboard_basis(BillboardMode::CylindricalLockY, camera),
        billboard_basis(BillboardMode::CylindricalLockZ, camera),
    ];
    let basis_for = |mode: BillboardMode| match mode {
        BillboardMode::Spherical => bases[0],
        BillboardMode::CylindricalLockX => bases[1],
        BillboardMode::CylindricalLockY => bases[2],
        BillboardMode::CylindricalLockZ => bases[3],
    };
    let mut positions = [[0.0_f32; 3]; 3];
    let mut normals = [[0.0_f32; 3]; 3];
    for (slot, vertex) in vertices.iter().enumerate() {
        positions[slot] = vertex.base_position;
        normals[slot] = vertex.base_normal;
        for part in &vertex.parts {
            let basis = basis_for(part.mode);
            let offset = transform_by_basis(basis, part.offset);
            for axis in 0..3 {
                positions[slot][axis] += part.weight * (part.anchor[axis] + offset[axis]);
            }
            let normal = transform_by_basis(basis, part.normal);
            for axis in 0..3 {
                normals[slot][axis] += part.weight * normal[axis];
            }
        }
    }
    (positions, normals)
}

fn resolve_layers(triangle: &ModelTriangle, camera: Camera) -> Vec<ResolvedLayer> {
    let env_uvs = triangle
        .layers
        .iter()
        .any(|layer| layer.mapping == TextureMapping::EnvironmentMap)
        .then(|| {
            [
                env_map_uv(camera, triangle.normals[0]),
                env_map_uv(camera, triangle.normals[1]),
                env_map_uv(camera, triangle.normals[2]),
            ]
        });
    triangle
        .layers
        .iter()
        .map(|layer| ResolvedLayer {
            texture_id: layer.texture_id,
            fallback: layer.fallback,
            uvs: if layer.mapping == TextureMapping::EnvironmentMap {
                env_uvs.unwrap_or(layer.uvs)
            } else {
                layer.uvs
            },
            clamp_s: layer.clamp_s,
            clamp_t: layer.clamp_t,
        })
        .collect()
}

fn sample_surface(
    layers: &[ResolvedLayer],
    textures: &[Texture],
    weights: [f32; 3],
    shader_id: u16,
    wmo_shader: Option<u16>,
    vertex_alpha: f32,
) -> ([f32; 3], f32, [f32; 3]) {
    if layers.is_empty() {
        return ([255.0, 255.0, 255.0], 1.0, [0.0; 3]);
    }
    let samples: Vec<[f32; 4]> = layers
        .iter()
        .map(|layer| {
            let u = weights[0] * layer.uvs[0][0]
                + weights[1] * layer.uvs[1][0]
                + weights[2] * layer.uvs[2][0];
            let v = weights[0] * layer.uvs[0][1]
                + weights[1] * layer.uvs[1][1]
                + weights[2] * layer.uvs[2][1];
            if let Some(texture_id) = layer.texture_id
                && let Some(texture) = textures.get(texture_id)
            {
                sample_chain_mode(&texture.mips, u, v, 0.0, layer.clamp_s, layer.clamp_t)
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
    if let Some(shader) = wmo_shader {
        common::textured::sample_wmo_surface(shader, &samples, vertex_alpha)
    } else {
        let (color, alpha) = combine_samples(&samples, shader_id);
        (color, alpha, [0.0; 3])
    }
}

fn build_nav_overlay_triangles(
    triangles: &[CollisionTriangle],
    mask: &[bool],
) -> (Vec<ModelTriangle>, usize, usize) {
    let mut output = Vec::with_capacity(triangles.len());
    let mut walkable = 0usize;
    let mut non_walkable = 0usize;
    for (index, triangle) in triangles.iter().enumerate() {
        let normal = face_normal(triangle.points[0], triangle.points[1], triangle.points[2]);
        let lift = if normal[2] > 0.2 { 0.18 } else { 0.03 };
        let mut points = triangle.points;
        for point in &mut points {
            point[2] += lift;
        }
        let is_walkable = mask.get(index).copied().unwrap_or(false);
        if is_walkable {
            walkable += 1;
        } else {
            non_walkable += 1;
        }
        let color = if is_walkable {
            [60.0, 240.0, 110.0]
        } else {
            [245.0, 55.0, 55.0]
        };
        output.push(ModelTriangle {
            positions: points,
            normals: [[0.0, 0.0, 1.0]; 3],
            billboard_vertices: None,
            layers: vec![TriangleTextureLayer {
                texture_id: None,
                fallback: [color[0] as u8, color[1] as u8, color[2] as u8],
                uvs: [[0.0, 0.0]; 3],
                mapping: TextureMapping::Uv0,
                clamp_s: false,
                clamp_t: false,
            }],
            blend: BlendOp::Alpha,
            unlit: true,
            two_sided: true,
            color: [1.0, 1.0, 1.0],
            alpha: 0.32,
            vertex_colors: [[1.0; 4]; 3],
            emissive: [0.0; 3],
            shader_id: 0,
            wmo_shader: None,
            wmo_lighting: None,
        });
    }
    (output, walkable, non_walkable)
}

struct RenderScene<'a> {
    chunks: &'a [ChunkMesh],
    models: &'a [ModelTriangle],
    blend_meshes: &'a [BlendMeshTriangle],
    cataclysm_blend_meshes: &'a [CataclysmBlendTriangle],
    particles: &'a [ParticleSprite],
    ribbons: &'a [RibbonSegment],
    water: &'a [WaterSurface],
    textures: &'a [Texture],
    mesh_only: bool,
    albedo_only: bool,
    debug_markers: &'a [DebugMarker],
    debug_segments: &'a [DebugSegment],
}

fn render_view(
    scene: &RenderScene<'_>,
    camera: Camera,
    width: u32,
    height: u32,
    fixed_view: Option<ViewTransform>,
) -> image::RgbImage {
    let RenderScene {
        chunks,
        models,
        blend_meshes,
        cataclysm_blend_meshes,
        particles,
        ribbons,
        water,
        textures,
        mesh_only,
        albedo_only,
        debug_markers,
        debug_segments,
    } = *scene;
    let mut image = image::RgbImage::from_pixel(width, height, image::Rgb([16, 18, 24]));
    let Some(view) =
        fixed_view.or_else(|| ViewTransform::new(camera, chunks, water, width, height))
    else {
        return image;
    };
    let mut z_buffer = vec![f32::NEG_INFINITY; (width * height) as usize];
    let pixel_count = (width * height) as usize;
    let mut water_z = vec![f32::NEG_INFINITY; pixel_count];
    let mut water_color = vec![[0u8; 3]; pixel_count];
    let mut water_alpha = vec![0.0_f32; pixel_count];
    let light = {
        let light = [0.35_f32, -0.45_f32, 0.82_f32];
        let length = dot(light, light).sqrt();
        [light[0] / length, light[1] / length, light[2] / length]
    };
    let camera_forward = view.camera.to_camera();

    for mesh in chunks {
        let screen: Vec<[f32; 3]> = mesh.positions.iter().map(|&p| view.project(p)).collect();
        for triangle in &mesh.triangles {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            if a >= screen.len() || b >= screen.len() || c >= screen.len() {
                continue;
            }
            let va = mesh.positions[a];
            let vb = mesh.positions[b];
            let vc = mesh.positions[c];
            let edge1 = [vb[0] - va[0], vb[1] - va[1], vb[2] - va[2]];
            let edge2 = [vc[0] - va[0], vc[1] - va[1], vc[2] - va[2]];
            let mut face_normal = [
                edge1[1] * edge2[2] - edge1[2] * edge2[1],
                edge1[2] * edge2[0] - edge1[0] * edge2[2],
                edge1[0] * edge2[1] - edge1[1] * edge2[0],
            ];
            if face_normal[2] < 0.0 {
                face_normal = [-face_normal[0], -face_normal[1], -face_normal[2]];
            }
            let face_length = dot(face_normal, face_normal).sqrt().max(1e-6);
            face_normal = [
                face_normal[0] / face_length,
                face_normal[1] / face_length,
                face_normal[2] / face_length,
            ];
            let face_shade = 0.55 + 0.45 * dot(face_normal, light).max(0.0);

            let sp0 = (screen[a][0], screen[a][1], screen[a][2]);
            let sp1 = (screen[b][0], screen[b][1], screen[b][2]);
            let sp2 = (screen[c][0], screen[c][1], screen[c][2]);
            let e1s = [sp1.0 - sp0.0, sp1.1 - sp0.1];
            let e2s = [sp2.0 - sp0.0, sp2.1 - sp0.1];
            let screen_det = e1s[0] * e2s[1] - e1s[1] * e2s[0];
            let (du_dx, du_dy, dv_dx, dv_dy) = if screen_det.abs() > 1e-6 {
                let uv0 = mesh.uvs[a];
                let uv1 = mesh.uvs[b];
                let uv2 = mesh.uvs[c];
                let du1 = uv1[0] - uv0[0];
                let du2 = uv2[0] - uv0[0];
                let dv1 = uv1[1] - uv0[1];
                let dv2 = uv2[1] - uv0[1];
                (
                    (du1 * e2s[1] - du2 * e1s[1]) / screen_det,
                    (e1s[0] * du2 - e2s[0] * du1) / screen_det,
                    (dv1 * e2s[1] - dv2 * e1s[1]) / screen_det,
                    (e1s[0] * dv2 - e2s[0] * dv1) / screen_det,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0)
            };
            let (lods, alpha_lod) = compute_lods(mesh, textures, ([du_dx, du_dy], [dv_dx, dv_dy]));
            let uv = [mesh.uvs[a], mesh.uvs[b], mesh.uvs[c]];
            let normals = [mesh.normals[a], mesh.normals[b], mesh.normals[c]];
            let colors = [mesh.colors[a], mesh.colors[b], mesh.colors[c]];
            let baked = [
                mesh.baked_light[a],
                mesh.baked_light[b],
                mesh.baked_light[c],
            ];
            rasterize_triangle([sp0, sp1, sp2], width, height, |x, y, depth, weights| {
                let index = (y * width + x) as usize;
                if depth <= z_buffer[index] {
                    return;
                }
                let u = weights[0] * uv[0][0] + weights[1] * uv[1][0] + weights[2] * uv[2][0];
                let v = weights[0] * uv[0][1] + weights[1] * uv[1][1] + weights[2] * uv[2][1];
                let normal = if mesh.has_normals {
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
                    let length = dot(normal, normal).sqrt().max(1e-6);
                    [normal[0] / length, normal[1] / length, normal[2] / length]
                } else {
                    face_normal
                };
                let shade = if mesh.has_normals {
                    0.55 + 0.45 * dot(normal, light).max(0.0)
                } else {
                    face_shade
                };
                let view_dot = dot(normal, camera_forward);
                let mut reflection = [
                    2.0 * view_dot * normal[0] - camera_forward[0],
                    2.0 * view_dot * normal[1] - camera_forward[1],
                    2.0 * view_dot * normal[2] - camera_forward[2],
                ];
                let reflection_length = dot(reflection, reflection).sqrt().max(1e-6);
                for value in &mut reflection {
                    *value /= reflection_length;
                }
                let mut color = if mesh_only {
                    [190.0, 190.0, 190.0]
                } else {
                    sample_layers(mesh, textures, u, v, lods, alpha_lod, reflection)
                };
                if !albedo_only {
                    for value in &mut color {
                        *value *= shade;
                    }
                }
                if !mesh_only && !albedo_only {
                    let shadow = mesh.shadows.as_deref().map_or(1.0, |shadows| {
                        let shadow_size = mesh.alpha_mips.first().map_or(64, |mip| mip.width);
                        shadow_factor(shadows, u, v, shadow_size)
                    });
                    let vertex_color = [
                        weights[0] * colors[0][0]
                            + weights[1] * colors[1][0]
                            + weights[2] * colors[2][0],
                        weights[0] * colors[0][1]
                            + weights[1] * colors[1][1]
                            + weights[2] * colors[2][1],
                        weights[0] * colors[0][2]
                            + weights[1] * colors[1][2]
                            + weights[2] * colors[2][2],
                    ];
                    let baked_light = [
                        weights[0] * baked[0][0]
                            + weights[1] * baked[1][0]
                            + weights[2] * baked[2][0],
                        weights[0] * baked[0][1]
                            + weights[1] * baked[1][1]
                            + weights[2] * baked[2][1],
                        weights[0] * baked[0][2]
                            + weights[1] * baked[1][2]
                            + weights[2] * baked[2][2],
                    ];
                    for channel in 0..3 {
                        color[channel] =
                            color[channel] * vertex_color[channel] + baked_light[channel];
                        color[channel] *= shadow;
                    }
                }
                image.put_pixel(
                    x,
                    y,
                    image::Rgb([
                        color[0].clamp(0.0, 255.0) as u8,
                        color[1].clamp(0.0, 255.0) as u8,
                        color[2].clamp(0.0, 255.0) as u8,
                    ]),
                );
                z_buffer[index] = depth;
            });
        }
    }

    // Cataclysm per-MCNK blend meshes: inferred terrain-shaded overlays
    // attached to WMO placements. The 4.3.4 client ignores these chunks.
    // Observed meshes sit a few yards below the terrain surface, so use a
    // small depth bias and alpha-blend by the MCBV weight.
    for triangle in cataclysm_blend_meshes {
        let Some(mesh) = chunks.get(triangle.chunk_index) else {
            continue;
        };
        let face = face_normal(
            triangle.positions[0],
            triangle.positions[1],
            triangle.positions[2],
        );
        if dot(face, camera_forward) <= 0.0 {
            continue;
        }
        let screen = [
            view.project(triangle.positions[0]),
            view.project(triangle.positions[1]),
            view.project(triangle.positions[2]),
        ];
        let min_x = screen[0][0].min(screen[1][0]).min(screen[2][0]);
        let max_x = screen[0][0].max(screen[1][0]).max(screen[2][0]);
        let min_y = screen[0][1].min(screen[1][1]).min(screen[2][1]);
        let max_y = screen[0][1].max(screen[1][1]).max(screen[2][1]);
        if max_x < 0.0 || min_x >= width as f32 || max_y < 0.0 || min_y >= height as f32 {
            continue;
        }
        let sp = [
            (screen[0][0], screen[0][1], screen[0][2]),
            (screen[1][0], screen[1][1], screen[1][2]),
            (screen[2][0], screen[2][1], screen[2][2]),
        ];
        let normals = triangle.normals;
        let uvs = triangle.uvs;
        let colors = triangle.colors;
        let lighting = triangle.lighting;
        let weights = triangle.weights;
        rasterize_triangle(sp, width, height, |x, y, depth, weights_xy| {
            let index = (y * width + x) as usize;
            if depth + 8.0 < z_buffer[index] {
                return;
            }
            let mut normal = [0.0_f32; 3];
            for channel in 0..3 {
                normal[channel] = weights_xy[0] * normals[0][channel]
                    + weights_xy[1] * normals[1][channel]
                    + weights_xy[2] * normals[2][channel];
            }
            let length = dot(normal, normal).sqrt().max(1e-6);
            for value in &mut normal {
                *value /= length;
            }
            let shade = 0.55 + 0.45 * dot(normal, light).max(0.0);
            let u =
                weights_xy[0] * uvs[0][0] + weights_xy[1] * uvs[1][0] + weights_xy[2] * uvs[2][0];
            let v =
                weights_xy[0] * uvs[0][1] + weights_xy[1] * uvs[1][1] + weights_xy[2] * uvs[2][1];
            let alpha = weights_xy[0] * weights[0]
                + weights_xy[1] * weights[1]
                + weights_xy[2] * weights[2];
            if alpha <= 0.001 {
                return;
            }
            let view_dot = dot(normal, camera_forward);
            let mut reflection = [
                2.0 * view_dot * normal[0] - camera_forward[0],
                2.0 * view_dot * normal[1] - camera_forward[1],
                2.0 * view_dot * normal[2] - camera_forward[2],
            ];
            let reflection_length = dot(reflection, reflection).sqrt().max(1e-6);
            for value in &mut reflection {
                *value /= reflection_length;
            }
            let mut color = if mesh_only {
                [190.0, 190.0, 190.0]
            } else {
                sample_layers(mesh, textures, u, v, [0.0; 4], 0.0, reflection)
            };
            for value in &mut color {
                *value *= shade;
            }
            if !mesh_only {
                let vertex_color = [
                    weights_xy[0] * colors[0][0]
                        + weights_xy[1] * colors[1][0]
                        + weights_xy[2] * colors[2][0],
                    weights_xy[0] * colors[0][1]
                        + weights_xy[1] * colors[1][1]
                        + weights_xy[2] * colors[2][1],
                    weights_xy[0] * colors[0][2]
                        + weights_xy[1] * colors[1][2]
                        + weights_xy[2] * colors[2][2],
                ];
                let baked_light = [
                    weights_xy[0] * lighting[0][0]
                        + weights_xy[1] * lighting[1][0]
                        + weights_xy[2] * lighting[2][0],
                    weights_xy[0] * lighting[0][1]
                        + weights_xy[1] * lighting[1][1]
                        + weights_xy[2] * lighting[2][1],
                    weights_xy[0] * lighting[0][2]
                        + weights_xy[1] * lighting[1][2]
                        + weights_xy[2] * lighting[2][2],
                ];
                for channel in 0..3 {
                    color[channel] = color[channel] * vertex_color[channel] + baked_light[channel];
                }
                let shadow = mesh.shadows.as_deref().map_or(1.0, |shadows| {
                    let shadow_size = mesh.alpha_mips.first().map_or(64, |mip| mip.width);
                    shadow_factor(shadows, u, v, shadow_size)
                });
                for value in &mut color {
                    *value *= shadow;
                }
            }
            let old = image.get_pixel(x, y).0;
            let blend = |old: u8, new: f32| -> u8 {
                (f32::from(old) * (1.0 - alpha) + new * alpha).clamp(0.0, 255.0) as u8
            };
            image.put_pixel(
                x,
                y,
                image::Rgb([
                    blend(old[0], color[0]),
                    blend(old[1], color[1]),
                    blend(old[2], color[2]),
                ]),
            );
        });
    }

    for triangle in models
        .iter()
        .filter(|triangle| !triangle.blend.is_transparent())
    {
        let (positions, normals) = resolve_model_triangle_geometry(triangle, view.camera);
        let face = face_normal(positions[0], positions[1], positions[2]);
        if !triangle.two_sided && dot(face, camera_forward) <= 0.0 {
            continue;
        }
        let screen = [
            view.project(positions[0]),
            view.project(positions[1]),
            view.project(positions[2]),
        ];
        let min_x = screen[0][0].min(screen[1][0]).min(screen[2][0]);
        let max_x = screen[0][0].max(screen[1][0]).max(screen[2][0]);
        let min_y = screen[0][1].min(screen[1][1]).min(screen[2][1]);
        let max_y = screen[0][1].max(screen[1][1]).max(screen[2][1]);
        if max_x < 0.0 || min_x >= width as f32 || max_y < 0.0 || min_y >= height as f32 {
            continue;
        }
        let sp = [
            (screen[0][0], screen[0][1], screen[0][2]),
            (screen[1][0], screen[1][1], screen[1][2]),
            (screen[2][0], screen[2][1], screen[2][2]),
        ];
        let layers = resolve_layers(triangle, view.camera);
        let blend = triangle.blend;
        let unlit = triangle.unlit || blend.disables_lighting();
        let tint = triangle.color;
        let vertex_colors = triangle.vertex_colors;
        let emissive = triangle.emissive;
        let shader_id = triangle.shader_id;
        let wmo_shader = triangle.wmo_shader;
        let wmo_lighting = triangle.wmo_lighting;
        let alpha_key_threshold = if wmo_shader.is_some() {
            224.0 / 255.0
        } else {
            0.5
        };
        rasterize_triangle(sp, width, height, |x, y, depth, weights| {
            let index = (y * width + x) as usize;
            if depth <= z_buffer[index] {
                return;
            }
            let mut vertex_color = [0.0_f32; 4];
            for (channel, value) in vertex_color.iter_mut().enumerate() {
                *value = weights[0] * vertex_colors[0][channel]
                    + weights[1] * vertex_colors[1][channel]
                    + weights[2] * vertex_colors[2][channel];
            }
            let (mut color, texture_alpha, texture_emission) = sample_surface(
                &layers,
                textures,
                weights,
                shader_id,
                wmo_shader,
                vertex_color[3],
            );
            if blend == BlendOp::AlphaKey && texture_alpha < alpha_key_threshold {
                return;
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
            let length = dot(normal, normal).sqrt();
            let (nx, ny, nz) = if length > 1e-4 {
                (normal[0] / length, normal[1] / length, normal[2] / length)
            } else {
                (face[0], face[1], face[2])
            };
            let shade = if unlit {
                1.0
            } else {
                0.55 + 0.45 * (nx * light[0] + ny * light[1] + nz * light[2]).abs()
            };
            let wmo_light =
                wmo_lighting.map(|lighting| wmo_light_color(lighting, [nx, ny, nz], light, unlit));
            for channel in 0..3 {
                let light = if let Some(wmo_light) = wmo_light {
                    wmo_light[channel] + vertex_color[channel]
                } else {
                    shade + vertex_color[channel]
                };
                color[channel] = (color[channel] * light + texture_emission[channel])
                    * tint[channel]
                    + emissive[channel];
            }
            if let Some(lighting) = wmo_lighting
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
            image.put_pixel(
                x,
                y,
                image::Rgb([
                    color[0].clamp(0.0, 255.0) as u8,
                    color[1].clamp(0.0, 255.0) as u8,
                    color[2].clamp(0.0, 255.0) as u8,
                ]),
            );
            z_buffer[index] = depth;
        });
    }

    // Blend meshes (MoP+): textured overlays attached to WMO placements.
    // Depth-test against opaque terrain and models without writing depth.
    let mut blend_order: Vec<&BlendMeshTriangle> = blend_meshes.iter().collect();
    blend_order.sort_by(|a, b| {
        let center = |triangle: &BlendMeshTriangle| {
            [
                (triangle.positions[0][0] + triangle.positions[1][0] + triangle.positions[2][0])
                    / 3.0,
                (triangle.positions[0][1] + triangle.positions[1][1] + triangle.positions[2][1])
                    / 3.0,
                (triangle.positions[0][2] + triangle.positions[1][2] + triangle.positions[2][2])
                    / 3.0,
            ]
        };
        let da = view.project(center(a))[2];
        let db = view.project(center(b))[2];
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    for triangle in blend_order {
        let face = face_normal(
            triangle.positions[0],
            triangle.positions[1],
            triangle.positions[2],
        );
        if dot(face, camera_forward) <= 0.0 {
            continue;
        }
        let screen = [
            view.project(triangle.positions[0]),
            view.project(triangle.positions[1]),
            view.project(triangle.positions[2]),
        ];
        let min_x = screen[0][0].min(screen[1][0]).min(screen[2][0]);
        let max_x = screen[0][0].max(screen[1][0]).max(screen[2][0]);
        let min_y = screen[0][1].min(screen[1][1]).min(screen[2][1]);
        let max_y = screen[0][1].max(screen[1][1]).max(screen[2][1]);
        if max_x < 0.0 || min_x >= width as f32 || max_y < 0.0 || min_y >= height as f32 {
            continue;
        }
        let sp = [
            (screen[0][0], screen[0][1], screen[0][2]),
            (screen[1][0], screen[1][1], screen[1][2]),
            (screen[2][0], screen[2][1], screen[2][2]),
        ];
        let uvs = triangle.uvs;
        let colors = triangle.colors;
        let texture = triangle.texture_id.and_then(|id| textures.get(id));
        let fallback = triangle.fallback;
        rasterize_triangle(sp, width, height, |x, y, depth, weights| {
            let index = (y * width + x) as usize;
            if depth + 1e-4 < z_buffer[index] {
                return;
            }
            let u = weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
            let v = weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
            let (sample, texture_alpha) = if let Some(texture) = texture {
                let sample = sample_texture(texture, u, v, 0.0);
                ([sample[0], sample[1], sample[2]], sample[3] / 255.0)
            } else {
                (
                    [
                        f32::from(fallback[0]),
                        f32::from(fallback[1]),
                        f32::from(fallback[2]),
                    ],
                    1.0,
                )
            };
            let mut rgba = [0.0_f32; 4];
            for channel in 0..4 {
                rgba[channel] = weights[0] * colors[0][channel]
                    + weights[1] * colors[1][channel]
                    + weights[2] * colors[2][channel];
            }
            let alpha = texture_alpha * rgba[3];
            if alpha <= 0.001 {
                return;
            }
            let color = [
                sample[0] * rgba[0],
                sample[1] * rgba[1],
                sample[2] * rgba[2],
            ];
            let old = image.get_pixel(x, y).0;
            let blend = |old: u8, new: f32| -> u8 {
                (f32::from(old) * (1.0 - alpha) + new * alpha).clamp(0.0, 255.0) as u8
            };
            image.put_pixel(
                x,
                y,
                image::Rgb([
                    blend(old[0], color[0]),
                    blend(old[1], color[1]),
                    blend(old[2], color[2]),
                ]),
            );
        });
    }

    for surface in water {
        let screen: Vec<[f32; 3]> = surface.positions.iter().map(|&p| view.project(p)).collect();
        if surface.uvs.len() != surface.positions.len()
            || surface.depths.len() != surface.positions.len()
        {
            continue;
        }
        for triangle in &surface.triangles {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            if a >= screen.len() || b >= screen.len() || c >= screen.len() {
                continue;
            }
            let sp0 = (screen[a][0], screen[a][1], screen[a][2]);
            let sp1 = (screen[b][0], screen[b][1], screen[b][2]);
            let sp2 = (screen[c][0], screen[c][1], screen[c][2]);
            let uv = [surface.uvs[a], surface.uvs[b], surface.uvs[c]];
            let depths = [surface.depths[a], surface.depths[b], surface.depths[c]];
            rasterize_triangle([sp0, sp1, sp2], width, height, |x, y, depth, weights| {
                let index = (y * width + x) as usize;
                if depth > water_z[index] {
                    let u = weights[0] * uv[0][0] + weights[1] * uv[1][0] + weights[2] * uv[2][0];
                    let v = weights[0] * uv[0][1] + weights[1] * uv[1][1] + weights[2] * uv[2][1];
                    let sample_depth =
                        weights[0] * depths[0] + weights[1] * depths[1] + weights[2] * depths[2];
                    let (color, alpha) = shade_water_pixel(surface, textures, u, v, sample_depth);
                    water_z[index] = depth;
                    water_color[index] = color;
                    water_alpha[index] = alpha;
                }
            });
        }
    }

    // Composite each water pixel once; blending directly per triangle would
    // double-blend shared triangle edges and draw a visible chunk grid.
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            if water_z[index] == f32::NEG_INFINITY || water_z[index] + 0.05 <= z_buffer[index] {
                continue;
            }
            let alpha = water_alpha[index];
            let color = water_color[index];
            let old = image.get_pixel(x, y).0;
            let blend = |old: u8, new: u8| -> u8 {
                (f32::from(old) * (1.0 - alpha) + f32::from(new) * alpha).clamp(0.0, 255.0) as u8
            };
            image.put_pixel(
                x,
                y,
                image::Rgb([
                    blend(old[0], color[0]),
                    blend(old[1], color[1]),
                    blend(old[2], color[2]),
                ]),
            );
        }
    }

    // Blended effect geometry: depth-test against opaque terrain, models, and
    // liquids without writing depth. Additive/mod modes are order independent;
    // alpha blended triangles are sorted back to front.
    let mut transparent: Vec<&ModelTriangle> = models
        .iter()
        .filter(|triangle| triangle.blend.is_transparent())
        .collect();
    transparent.sort_by(|a, b| {
        let center = |triangle: &ModelTriangle| {
            [
                (triangle.positions[0][0] + triangle.positions[1][0] + triangle.positions[2][0])
                    / 3.0,
                (triangle.positions[0][1] + triangle.positions[1][1] + triangle.positions[2][1])
                    / 3.0,
                (triangle.positions[0][2] + triangle.positions[1][2] + triangle.positions[2][2])
                    / 3.0,
            ]
        };
        let da = view.project(center(a))[2];
        let db = view.project(center(b))[2];
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    for triangle in transparent {
        let (positions, normals) = resolve_model_triangle_geometry(triangle, view.camera);
        let face = face_normal(positions[0], positions[1], positions[2]);
        if !triangle.two_sided && dot(face, camera_forward) <= 0.0 {
            continue;
        }
        let screen = [
            view.project(positions[0]),
            view.project(positions[1]),
            view.project(positions[2]),
        ];
        let min_x = screen[0][0].min(screen[1][0]).min(screen[2][0]);
        let max_x = screen[0][0].max(screen[1][0]).max(screen[2][0]);
        let min_y = screen[0][1].min(screen[1][1]).min(screen[2][1]);
        let max_y = screen[0][1].max(screen[1][1]).max(screen[2][1]);
        if max_x < 0.0 || min_x >= width as f32 || max_y < 0.0 || min_y >= height as f32 {
            continue;
        }
        let sp = [
            (screen[0][0], screen[0][1], screen[0][2]),
            (screen[1][0], screen[1][1], screen[1][2]),
            (screen[2][0], screen[2][1], screen[2][2]),
        ];
        let layers = resolve_layers(triangle, view.camera);
        let blend = triangle.blend;
        let unlit = triangle.unlit || blend.disables_lighting();
        let tint = triangle.color;
        let element_alpha = triangle.alpha;
        let vertex_colors = triangle.vertex_colors;
        let emissive = triangle.emissive;
        let shader_id = triangle.shader_id;
        let wmo_shader = triangle.wmo_shader;
        let wmo_lighting = triangle.wmo_lighting;
        rasterize_triangle(sp, width, height, |x, y, depth, weights| {
            let index = (y * width + x) as usize;
            // Overlay passes (e.g. env-map details on the same mesh) sit at
            // the same depth as the opaque base pass.
            if depth + 1e-4 < z_buffer[index] {
                return;
            }
            let mut vertex_color = [0.0_f32; 4];
            for (channel, value) in vertex_color.iter_mut().enumerate() {
                *value = weights[0] * vertex_colors[0][channel]
                    + weights[1] * vertex_colors[1][channel]
                    + weights[2] * vertex_colors[2][channel];
            }
            let (mut color, texture_alpha, texture_emission) = sample_surface(
                &layers,
                textures,
                weights,
                shader_id,
                wmo_shader,
                vertex_color[3],
            );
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
            let length = dot(normal, normal).sqrt();
            let (nx, ny, nz) = if length > 1e-4 {
                (normal[0] / length, normal[1] / length, normal[2] / length)
            } else {
                (face[0], face[1], face[2])
            };
            let shade = if unlit {
                1.0
            } else {
                0.55 + 0.45 * (nx * light[0] + ny * light[1] + nz * light[2]).abs()
            };
            let wmo_light =
                wmo_lighting.map(|lighting| wmo_light_color(lighting, [nx, ny, nz], light, unlit));
            for channel in 0..3 {
                let light = if let Some(wmo_light) = wmo_light {
                    wmo_light[channel] + vertex_color[channel]
                } else {
                    shade + vertex_color[channel]
                };
                color[channel] = (color[channel] * light + texture_emission[channel])
                    * tint[channel]
                    + emissive[channel];
            }
            if let Some(lighting) = wmo_lighting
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
            let old = image.get_pixel(x, y).0;
            let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
            let out = blend.blend_rgb(old, color, texture_alpha, element_alpha);
            image.put_pixel(x, y, image::Rgb([out[0] as u8, out[1] as u8, out[2] as u8]));
        });
    }

    // Ribbon emitters: camera-facing strips between sampled trail positions.
    let mut ribbon_order: Vec<&RibbonSegment> = ribbons.iter().collect();
    ribbon_order.sort_by(|a, b| {
        let center = |segment: &RibbonSegment| {
            [
                (segment.start[0] + segment.end[0]) * 0.5,
                (segment.start[1] + segment.end[1]) * 0.5,
                (segment.start[2] + segment.end[2]) * 0.5,
            ]
        };
        let da = view.project(center(a))[2];
        let db = view.project(center(b))[2];
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    for ribbon in ribbon_order {
        let s = view.project(ribbon.start);
        let e = view.project(ribbon.end);
        let dx = e[0] - s[0];
        let dy = e[1] - s[1];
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
        let hb = below * view.scale;
        let ha = above * view.scale;
        let p0 = (s[0] + nx * hb, s[1] + ny * hb, s[2]);
        let p1 = (s[0] - nx * ha, s[1] - ny * ha, s[2]);
        let p2 = (e[0] + nx * hb, e[1] + ny * hb, e[2]);
        let p3 = (e[0] - nx * ha, e[1] - ny * ha, e[2]);
        let uv0 = ribbon.uv_start;
        let uv1 = [ribbon.uv_start[0], ribbon.uv_end[1]];
        let uv2 = [ribbon.uv_end[0], ribbon.uv_start[1]];
        let uv3 = ribbon.uv_end;
        let triangles = [
            ([p0, p1, p2], [uv0, uv1, uv2]),
            ([p1, p3, p2], [uv1, uv3, uv2]),
        ];
        for (points, uvs) in triangles {
            rasterize_triangle(points, width, height, |x, y, depth, weights| {
                let index = (y * width + x) as usize;
                if depth + 1e-4 < z_buffer[index] {
                    return;
                }
                let u = weights[0] * uvs[0][0] + weights[1] * uvs[1][0] + weights[2] * uvs[2][0];
                let v = weights[0] * uvs[0][1] + weights[1] * uvs[1][1] + weights[2] * uvs[2][1];
                let (sample, texture_alpha) = if let Some(texture_id) = ribbon.texture_id
                    && let Some(texture) = textures.get(texture_id)
                {
                    let sample = sample_texture(texture, u, v, 0.0);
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
                let old = image.get_pixel(x, y).0;
                let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
                let out = ribbon
                    .blend
                    .blend_rgb(old, color, texture_alpha, ribbon.alpha);
                image.put_pixel(x, y, image::Rgb([out[0] as u8, out[1] as u8, out[2] as u8]));
            });
        }
    }

    // Particle emitters: screen-aligned billboard sprites.
    let mut particle_order: Vec<&ParticleSprite> = particles.iter().collect();
    particle_order.sort_by(|a, b| {
        let da = view.project(a.position)[2];
        let db = view.project(b.position)[2];
        da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
    });
    for sprite in particle_order {
        let center = view.project(sprite.position);
        let px_w = (sprite.size * view.scale).max(1.0);
        let px_h = (sprite.size_y * view.scale).max(1.0);
        let (sin, cos) = sprite.rotation.sin_cos();
        let extent_x = px_w * 0.5 * cos.abs() + px_h * 0.5 * sin.abs();
        let extent_y = px_w * 0.5 * sin.abs() + px_h * 0.5 * cos.abs();
        let min_x = (center[0] - extent_x).floor().max(0.0) as i32;
        let max_x =
            ((center[0] + extent_x).ceil().min(width as f32) as i32 - 1).min(width as i32 - 1);
        let min_y = (center[1] - extent_y).floor().max(0.0) as i32;
        let max_y =
            ((center[1] + extent_y).ceil().min(height as f32) as i32 - 1).min(height as i32 - 1);
        if max_x < min_x || max_y < min_y {
            continue;
        }
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let dx = x as f32 + 0.5 - center[0];
                let dy = y as f32 + 0.5 - center[1];
                let local_x = dx * cos + dy * sin;
                let local_y = -dx * sin + dy * cos;
                let u = local_x / px_w + 0.5;
                let v = local_y / px_h + 0.5;
                if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                    continue;
                }
                let index = (y as u32 * width + x as u32) as usize;
                if center[2] + 1e-4 < z_buffer[index] {
                    continue;
                }
                let sample_u = sprite.uv_min[0] + u * (sprite.uv_max[0] - sprite.uv_min[0]);
                let sample_v = sprite.uv_min[1] + v * (sprite.uv_max[1] - sprite.uv_min[1]);
                let (sample, texture_alpha) = if let Some(texture_id) = sprite.texture_id
                    && let Some(texture) = textures.get(texture_id)
                {
                    let sample = sample_texture(texture, sample_u, sample_v, 0.0);
                    ([sample[0], sample[1], sample[2]], sample[3] / 255.0)
                } else {
                    (
                        [
                            f32::from(sprite.fallback[0]),
                            f32::from(sprite.fallback[1]),
                            f32::from(sprite.fallback[2]),
                        ],
                        1.0,
                    )
                };
                if sprite.blend == BlendOp::AlphaKey && texture_alpha < 0.5 {
                    continue;
                }
                let color = [
                    sample[0] * sprite.color[0],
                    sample[1] * sprite.color[1],
                    sample[2] * sprite.color[2],
                ];
                let old = image.get_pixel(x as u32, y as u32).0;
                let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
                let out = sprite
                    .blend
                    .blend_rgb(old, color, texture_alpha, sprite.alpha);
                image.put_pixel(
                    x as u32,
                    y as u32,
                    image::Rgb([out[0] as u8, out[1] as u8, out[2] as u8]),
                );
            }
        }
    }

    if !debug_markers.is_empty() || !debug_segments.is_empty() {
        draw_debug_overlay(&mut image, &view, debug_markers, debug_segments);
    }

    image
}

fn draw_debug_overlay(
    image: &mut image::RgbImage,
    view: &ViewTransform,
    markers: &[DebugMarker],
    segments: &[DebugSegment],
) {
    let (width, height) = (image.width() as i32, image.height() as i32);
    let mut put = |x: i32, y: i32, color: [u8; 3]| {
        if x >= 0 && y >= 0 && x < width && y < height {
            image.put_pixel(x as u32, y as u32, image::Rgb(color));
        }
    };
    for segment in segments {
        let a = view.project(segment.start);
        let b = view.project(segment.end);
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            put(
                (a[0] + dx * t).round() as i32,
                (a[1] + dy * t).round() as i32,
                segment.color,
            );
        }
    }
    for marker in markers {
        let point = view.project(marker.position);
        let cx = point[0].round() as i32;
        let cy = point[1].round() as i32;
        let radius = if marker.size <= 0.5 {
            0
        } else {
            marker.size.round() as i32
        };
        for offset in -radius..=radius {
            put(cx + offset, cy, marker.color);
            put(cx, cy + offset, marker.color);
        }
    }
}

fn combine_side_by_side(left: &image::RgbImage, right: &image::RgbImage) -> image::RgbImage {
    let mut combined = image::RgbImage::from_pixel(
        left.width() + right.width(),
        left.height().max(right.height()),
        image::Rgb([10, 10, 12]),
    );
    image::imageops::overlay(&mut combined, left, 0, 0);
    image::imageops::overlay(&mut combined, right, left.width() as i64, 0);
    combined
}

struct LoadedTerrain {
    root: RootAdt,
    texture_file_data_ids: Vec<u32>,
}

fn load_terrain(path: &Path, lod: usize) -> Result<LoadedTerrain, Box<dyn Error>> {
    let set = AdtSet::load_from_path(path)?;
    let AdtSet {
        root,
        texture,
        texture_lod1,
        object,
        object_lod1,
        ..
    } = set;
    let (texture, object) = if lod == 1 {
        (texture_lod1.or(texture), object_lod1.or(object))
    } else {
        (texture, object)
    };
    let texture_file_data_ids = texture
        .as_ref()
        .map(|tex| tex.texture_file_data_ids.clone())
        .unwrap_or_default();
    let root = wow_adt::merger::merge_split_files(root, texture, object)?;
    Ok(LoadedTerrain {
        root,
        texture_file_data_ids,
    })
}

enum TerrainTextureRef {
    Name(String),
    FileDataId(u32),
}

impl TerrainTextureRef {
    fn from_terrain(root: &RootAdt, file_data_ids: &[u32]) -> Vec<Self> {
        if !root.textures.is_empty() {
            return root.textures.iter().cloned().map(Self::Name).collect();
        }
        file_data_ids
            .iter()
            .copied()
            .map(Self::FileDataId)
            .collect()
    }

    fn label(&self) -> String {
        match self {
            Self::Name(name) => name.clone(),
            Self::FileDataId(fdid) => format!("filedataid:{fdid}"),
        }
    }

    fn resolve(&self, loader: &mut TextureLoader) -> Option<usize> {
        match self {
            Self::Name(name) => loader.get(name),
            Self::FileDataId(fdid) => loader.get_fdid(*fdid),
        }
    }

    fn height_texture(&self, loader: &mut TextureLoader) -> Option<usize> {
        match self {
            Self::Name(name) => loader.get(&height_texture_name(name)),
            Self::FileDataId(_) => None,
        }
    }
}

fn alpha_resolution(root: &RootAdt) -> usize {
    root.texture_amplifier
        .map_or(64, |mamp| mamp.texture_size() as usize)
}

fn parse_tile_coords(path: &Path) -> Option<(u32, u32)> {
    let file_name = path.file_name()?.to_str()?;
    let tile = parse_adt_tile_name(file_name)?;
    Some((tile.tile_x, tile.tile_y))
}

fn render_zone(
    options: &Options,
    zone_name: &str,
    loader: &mut Option<TextureLoader>,
    liquid_library: &mut LiquidLibrary,
) -> Result<(), Box<dyn Error>> {
    if options.mesh_only || options.untextured {
        return Err("--zone requires texture/model loading (omit --mesh-only/--untextured)".into());
    }
    if options.nav_overlay {
        return Err("--zone does not support --nav-overlay".into());
    }
    let Some(loader) = loader.as_mut() else {
        return Err("--zone requires MPQ archives".into());
    };
    let terrain_materials = load_terrain_material_table(Some(&mut *loader));
    let time_ms = f64::from(options.time) * 1000.0;
    let mut chunks = Vec::new();
    let mut cataclysm_blend_meshes = Vec::new();
    let mut water = Vec::new();
    let mut model_geometry = TileGeometry::default();
    let mut cache = ModelCache::default();
    let mut seen_placements = HashSet::new();
    let mut min_tx = u32::MAX;
    let mut max_tx = 0u32;
    let mut min_ty = u32::MAX;
    let mut max_ty = 0u32;
    let mut loaded = 0usize;
    let mut total_textures = 0usize;
    let mut tile_count = 0usize;

    for path in &options.inputs {
        let loaded_terrain = load_terrain(path, options.lod)?;
        let root = loaded_terrain.root;
        let texture_refs =
            TerrainTextureRef::from_terrain(&root, &loaded_terrain.texture_file_data_ids);
        let (tx, ty) = parse_tile_coords(path).ok_or_else(|| {
            format!(
                "--zone needs <Map>_<x>_<y>.adt filenames: {}",
                path.display()
            )
        })?;
        min_tx = min_tx.min(tx);
        max_tx = max_tx.max(tx);
        min_ty = min_ty.min(ty);
        max_ty = max_ty.max(ty);
        tile_count += 1;

        let big_alpha = detect_big_alpha(path, &root);
        let alpha_size = alpha_resolution(&root);
        let mtxp = root.texture_params.as_ref().map(|p| p.entries.as_slice());
        let mtxf = root.texture_flags.as_ref().map(|f| f.flags.as_slice());
        let mut texture_infos = Vec::with_capacity(texture_refs.len());
        for (index, texture_ref) in texture_refs.iter().enumerate() {
            let params = mtxp.and_then(|e| e.get(index));
            let flags = params
                .map(|e| e.flags)
                .or_else(|| mtxf.and_then(|f| f.get(index).copied()))
                .unwrap_or(0);
            let height_scale = params.map_or(0.0, |e| e.height_scale);
            let height_offset = params.map_or(1.0, |e| e.height_offset);
            let uses_height = height_scale != 0.0 || height_offset != 1.0;
            let loaded_id = texture_ref.resolve(loader);
            if loaded_id.is_some() {
                loaded += 1;
            }
            let height_id = if uses_height {
                texture_ref.height_texture(loader)
            } else {
                None
            };
            texture_infos.push(TextureInfo {
                loaded_id,
                height_id,
                fallback: fallback_color(&texture_ref.label(), index),
                flags,
                height_scale,
                height_offset,
                uses_height,
            });
        }
        total_textures += texture_refs.len();

        load_tile_models(
            &root,
            loader,
            time_ms,
            &mut cache,
            None,
            &options.hide_models,
            Some(&mut seen_placements),
            &mut model_geometry,
        );

        if options.debug_markers {
            append_adt_debug_geometry(
                &root,
                &mut model_geometry.debug_markers,
                &mut model_geometry.debug_segments,
            );
        }
        let skip_untextured = root
            .mcnk_chunks
            .iter()
            .any(|chunk| chunk.layers.as_ref().is_some_and(|l| !l.layers.is_empty()));
        let mut chunk_map = vec![None; root.mcnk_chunks.len()];
        for (index, chunk) in root.mcnk_chunks.iter().enumerate() {
            let material = resolve_chunk_terrain_material(
                chunk,
                terrain_materials.as_ref(),
                Some(&mut *loader),
            );
            if let Some(mesh) = build_chunk_mesh(
                chunk,
                big_alpha,
                alpha_size,
                &texture_infos,
                options,
                skip_untextured,
                material,
            ) {
                chunk_map[index] = Some(chunks.len());
                chunks.push(mesh);
            }
        }
        cataclysm_blend_meshes.extend(build_cataclysm_blend_triangles(&root, &chunk_map));
        water.extend(build_water_surfaces(
            &root,
            options.z_scale,
            liquid_library,
            Some(loader),
            options.time,
        ));
        water.extend(build_wmo_water_surfaces(
            &model_geometry.wmo_liquids,
            options.z_scale,
            liquid_library,
            Some(loader),
            options.time,
        ));
    }

    if chunks.is_empty() {
        return Err("--zone inputs contain no renderable terrain heights".into());
    }

    let textures = loader.textures.as_slice();
    let scene = RenderScene {
        chunks: &chunks,
        models: &model_geometry.triangles,
        blend_meshes: &model_geometry.blend_meshes,
        cataclysm_blend_meshes: &cataclysm_blend_meshes,
        particles: &model_geometry.particles,
        ribbons: &model_geometry.ribbons,
        water: &water,
        textures,
        mesh_only: false,
        albedo_only: options.albedo_only,
        debug_markers: if options.debug_markers {
            &model_geometry.debug_markers
        } else {
            &[]
        },
        debug_segments: if options.debug_markers {
            &model_geometry.debug_segments
        } else {
            &[]
        },
    };
    let oblique_camera = Camera::from_degrees(options.yaw_deg, options.pitch_deg);
    let top_camera = Camera::from_degrees(-90.0, 90.0);
    let oblique = render_view(&scene, oblique_camera, options.width, options.height, None);
    let top_view = ViewTransform::from_tile_grid(
        top_camera,
        min_tx,
        max_tx,
        min_ty,
        max_ty,
        options.tile_pixels,
    );
    let top_width = top_view.width;
    let top_height = top_view.height;
    let top = render_view(&scene, top_camera, top_width, top_height, Some(top_view));
    let oblique_out = options.out_dir.join(format!("{zone_name}_oblique.png"));
    let top_out = options.out_dir.join(format!("{zone_name}_top.png"));
    oblique.save(&oblique_out)?;
    top.save(&top_out)?;
    println!(
        "rendered zone {zone_name}: {tile_count} tiles, {} chunks, {} triangles, {} water triangles, {}/{} textures, {} placements -> {}",
        chunks.len(),
        chunks.iter().map(|m| m.triangles.len()).sum::<usize>(),
        water.iter().map(|s| s.triangles.len()).sum::<usize>(),
        loaded,
        total_textures,
        seen_placements.len(),
        oblique_out.display()
    );
    println!(
        "zone top view: {}x{} -> {}",
        top_width,
        top_height,
        top_out.display()
    );
    Ok(())
}

fn render_wmo_only_map(
    path: &Path,
    options: &Options,
    nav_profile: Option<&AgentProfile>,
    loader: &mut Option<TextureLoader>,
    nav_loader: &mut Option<NavArchiveLoader>,
    liquid_library: &mut LiquidLibrary,
) -> Result<(), Box<dyn Error>> {
    let file = File::open(path)?;
    let mut reader = WdtReader::new(BufReader::new(file), WowVersion::MoP);
    let wdt = reader.read()?;
    if !wdt.is_wmo_only() {
        return Err("WDT is not a WMO-only map".into());
    }
    let Some(global) = wdt.global_wmo() else {
        return Err("WMO-only WDT has no global WMO placement".into());
    };
    let wmo_name = global.name.to_string();
    let placement = *global.placement;
    let transform = placement.placement_transform();
    let Some(texture_loader) = loader.as_mut() else {
        return Err(
            "WMO-only rendering needs archive loading (without --untextured/--mesh-only)".into(),
        );
    };
    let time_ms = f64::from(options.time) * 1000.0;
    let template = load_wmo_template(
        &wmo_name,
        texture_loader,
        time_ms,
        global.placement.doodad_set,
    )
    .ok_or_else(|| format!("failed to load global WMO {wmo_name}"))?;
    let mut model_geometry = TileGeometry::default();
    add_template_geometry(
        &template,
        transform,
        &mut model_geometry.triangles,
        &mut model_geometry.particles,
        &mut model_geometry.ribbons,
        &mut model_geometry.wmo_liquids,
        &mut model_geometry.debug_markers,
        &mut model_geometry.debug_segments,
    );
    let mut nav_summary = None;
    if let (Some(nav_loader), Some(profile)) = (nav_loader.as_mut(), nav_profile) {
        let collision =
            nav::extract_wmo_collision(&wmo_name, placement.doodad_set, transform, nav_loader);
        let mask = nav::classify_agent_walkable(&collision, options.nav_cell_size, profile)?;
        let (overlay, walkable, non_walkable) = build_nav_overlay_triangles(&collision, &mask);
        model_geometry.triangles.extend(overlay);
        nav_summary = Some((
            profile.name.clone(),
            collision.len(),
            walkable,
            non_walkable,
        ));
    }
    let chunks: Vec<ChunkMesh> = Vec::new();
    let water = if options.mesh_only {
        Vec::new()
    } else {
        build_wmo_water_surfaces(
            &model_geometry.wmo_liquids,
            options.z_scale,
            liquid_library,
            Some(&mut *texture_loader),
            options.time,
        )
    };
    let textures = texture_loader.textures.as_slice();
    let scene = RenderScene {
        chunks: &chunks,
        models: &model_geometry.triangles,
        blend_meshes: &model_geometry.blend_meshes,
        cataclysm_blend_meshes: &[],
        particles: &model_geometry.particles,
        ribbons: &model_geometry.ribbons,
        water: &water,
        textures,
        mesh_only: options.mesh_only,
        albedo_only: options.albedo_only,
        debug_markers: if options.debug_markers {
            &model_geometry.debug_markers
        } else {
            &[]
        },
        debug_segments: if options.debug_markers {
            &model_geometry.debug_segments
        } else {
            &[]
        },
    };
    let points = || {
        model_geometry
            .triangles
            .iter()
            .flat_map(|triangle| triangle.positions)
    };
    let oblique_camera = Camera::from_degrees(options.yaw_deg, options.pitch_deg);
    let top_camera = Camera::from_degrees(-90.0, 90.0);
    if let Some(zone_name) = options.zone_name.as_deref() {
        let oblique_view =
            ViewTransform::from_points(oblique_camera, points(), options.width, options.height);
        let oblique = render_view(
            &scene,
            oblique_camera,
            options.width,
            options.height,
            oblique_view,
        );
        let top_view =
            ViewTransform::from_points(top_camera, points(), options.width, options.height);
        let top = render_view(&scene, top_camera, options.width, options.height, top_view);
        let oblique_out = options.out_dir.join(format!("{zone_name}_oblique.png"));
        let top_out = options.out_dir.join(format!("{zone_name}_top.png"));
        oblique.save(&oblique_out)?;
        top.save(&top_out)?;
        println!(
            "rendered WMO-only map {} ({} triangles) -> {}",
            wmo_name,
            model_geometry.triangles.len(),
            oblique_out.display()
        );
        return Ok(());
    }
    let image = if options.top_only {
        let view = ViewTransform::from_points(top_camera, points(), options.width, options.height);
        render_view(&scene, top_camera, options.width, options.height, view)
    } else {
        let oblique_view =
            ViewTransform::from_points(oblique_camera, points(), options.width, options.height);
        let oblique = render_view(
            &scene,
            oblique_camera,
            options.width,
            options.height,
            oblique_view,
        );
        let top_view =
            ViewTransform::from_points(top_camera, points(), options.height, options.height);
        let top = render_view(&scene, top_camera, options.height, options.height, top_view);
        combine_side_by_side(&oblique, &top)
    };
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "map".to_string());
    let output = options.out_dir.join(format!("{stem}.png"));
    image.save(&output)?;
    println!(
        "rendered WMO-only map {} ({} triangles) -> {}",
        wmo_name,
        model_geometry.triangles.len(),
        output.display()
    );
    if let Some((profile, total, walkable, non_walkable)) = nav_summary {
        println!(
            "nav overlay [{profile}]: {total} collision triangles ({walkable} walkable, {non_walkable} non-walkable)"
        );
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut loader = if options.untextured || options.mesh_only {
        None
    } else {
        Some(TextureLoader::new(&options.mpqs, &options.texture_dirs)?)
    };
    let mut liquid_library = LiquidLibrary::new(loader.as_mut());
    let terrain_materials = load_terrain_material_table(loader.as_mut());
    let nav_profile = if options.nav_overlay {
        Some(AgentProfile::builtin(&options.nav_agent).ok_or_else(|| {
            format!(
                "unknown --nav-agent '{}' (use: {})",
                options.nav_agent,
                AgentProfile::builtin_names().join(", ")
            )
        })?)
    } else {
        None
    };
    let mut nav_loader = if options.nav_overlay {
        Some(NavArchiveLoader::new(&options.mpqs)?)
    } else {
        None
    };

    if let Some(zone_name) = options.zone_name.clone() {
        if options.inputs.iter().all(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wdt"))
        }) {
            for path in &options.inputs {
                render_wmo_only_map(
                    path,
                    &options,
                    nav_profile.as_ref(),
                    &mut loader,
                    &mut nav_loader,
                    &mut liquid_library,
                )?;
            }
        } else {
            render_zone(&options, &zone_name, &mut loader, &mut liquid_library)?;
        }
        return Ok(());
    }

    for path in &options.inputs {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wdt"))
        {
            render_wmo_only_map(
                path,
                &options,
                nav_profile.as_ref(),
                &mut loader,
                &mut nav_loader,
                &mut liquid_library,
            )?;
            continue;
        }
        let tile_start = Instant::now();
        let loaded_terrain = load_terrain(path, options.lod)?;
        let root = loaded_terrain.root;
        let texture_refs =
            TerrainTextureRef::from_terrain(&root, &loaded_terrain.texture_file_data_ids);
        let big_alpha = detect_big_alpha(path, &root);
        let alpha_size = alpha_resolution(&root);
        let mtxp = root
            .texture_params
            .as_ref()
            .map(|params| params.entries.as_slice());
        let mtxf = root
            .texture_flags
            .as_ref()
            .map(|flags| flags.flags.as_slice());
        let mut texture_infos = Vec::with_capacity(texture_refs.len());
        let mut loaded = 0usize;
        for (index, texture_ref) in texture_refs.iter().enumerate() {
            let params = mtxp.and_then(|entries| entries.get(index));
            let flags = params
                .map(|entry| entry.flags)
                .or_else(|| mtxf.and_then(|flags| flags.get(index).copied()))
                .unwrap_or(0);
            let height_scale = params.map_or(0.0, |entry| entry.height_scale);
            let height_offset = params.map_or(1.0, |entry| entry.height_offset);
            let uses_height = height_scale != 0.0 || height_offset != 1.0;
            let loaded_id = if options.untextured || options.mesh_only {
                None
            } else if let Some(loader) = loader.as_mut() {
                texture_ref.resolve(loader)
            } else {
                None
            };
            if loaded_id.is_some() {
                loaded += 1;
            }
            let height_id = if uses_height && !options.untextured && !options.mesh_only {
                loader
                    .as_mut()
                    .and_then(|loader| texture_ref.height_texture(loader))
            } else {
                None
            };
            texture_infos.push(TextureInfo {
                loaded_id,
                height_id,
                fallback: fallback_color(&texture_ref.label(), index),
                flags,
                height_scale,
                height_offset,
                uses_height,
            });
        }

        let tile_coords = parse_tile_coords(path);
        let mut model_geometry = TileGeometry::default();
        if !options.mesh_only
            && !options.albedo_only
            && !options.no_models
            && let Some(loader) = loader.as_mut()
        {
            let time_ms = f64::from(options.time) * 1000.0;
            let mut cache = ModelCache::default();
            load_tile_models(
                &root,
                loader,
                time_ms,
                &mut cache,
                None,
                &options.hide_models,
                None,
                &mut model_geometry,
            );
            // Large models placed in an adjacent tile can overlap this tile's
            // viewport. Include those placements for fixed-grid renders so
            // stitched tiles do not clip them at the boundary.
            if options.fixed_tile
                && let Some((tile_x, tile_y)) = tile_coords
            {
                let bounds = tile_world_bounds(tile_x, tile_y);
                for neighbor_path in neighbor_tile_paths(path, tile_x, tile_y) {
                    if let Ok(neighbor) = load_terrain(&neighbor_path, options.lod) {
                        load_tile_models(
                            &neighbor.root,
                            loader,
                            time_ms,
                            &mut cache,
                            Some(bounds),
                            &options.hide_models,
                            None,
                            &mut model_geometry,
                        );
                    }
                }
            }
        }

        let mut nav_summary = None;
        if let (Some(nav_loader), Some(profile)) = (nav_loader.as_mut(), nav_profile.as_ref()) {
            let collision = nav::extract_collision(&root, nav_loader);
            let mask = nav::classify_agent_walkable(&collision, options.nav_cell_size, profile)?;
            let (overlay, walkable, non_walkable) = build_nav_overlay_triangles(&collision, &mask);
            model_geometry.triangles.extend(overlay);
            nav_summary = Some((
                profile.name.clone(),
                collision.len(),
                walkable,
                non_walkable,
            ));
        }

        if options.debug_markers {
            append_adt_debug_geometry(
                &root,
                &mut model_geometry.debug_markers,
                &mut model_geometry.debug_segments,
            );
        }
        let skip_untextured = !options.mesh_only
            && root.mcnk_chunks.iter().any(|chunk| {
                chunk
                    .layers
                    .as_ref()
                    .is_some_and(|layers| !layers.layers.is_empty())
            });
        let mut chunks: Vec<ChunkMesh> = Vec::new();
        let mut chunk_map = vec![None; root.mcnk_chunks.len()];
        for (index, chunk) in root.mcnk_chunks.iter().enumerate() {
            let material =
                resolve_chunk_terrain_material(chunk, terrain_materials.as_ref(), loader.as_mut());
            if let Some(mesh) = build_chunk_mesh(
                chunk,
                big_alpha,
                alpha_size,
                &texture_infos,
                &options,
                skip_untextured,
                material,
            ) {
                chunk_map[index] = Some(chunks.len());
                chunks.push(mesh);
            }
        }
        let cataclysm_blend_meshes = if options.albedo_only {
            Vec::new()
        } else {
            build_cataclysm_blend_triangles(&root, &chunk_map)
        };
        if chunks.is_empty() {
            eprintln!("skipping {}: no renderable terrain heights", path.display());
            continue;
        }

        let mut water = if options.mesh_only || options.albedo_only {
            Vec::new()
        } else {
            build_water_surfaces(
                &root,
                options.z_scale,
                &mut liquid_library,
                loader.as_mut(),
                options.time,
            )
        };
        if !options.mesh_only && !options.albedo_only {
            water.extend(build_wmo_water_surfaces(
                &model_geometry.wmo_liquids,
                options.z_scale,
                &mut liquid_library,
                loader.as_mut(),
                options.time,
            ));
        }
        let textures = loader
            .as_ref()
            .map(|loader| loader.textures.as_slice())
            .unwrap_or(&[]);

        let oblique_camera = Camera::from_degrees(options.yaw_deg, options.pitch_deg);
        // World X points north and Y points west. A yaw of -90 degrees maps
        // north up and west left in the top-down view.
        let top_camera = Camera::from_degrees(-90.0, 90.0);
        let scene = RenderScene {
            chunks: &chunks,
            models: &model_geometry.triangles,
            blend_meshes: &model_geometry.blend_meshes,
            cataclysm_blend_meshes: &cataclysm_blend_meshes,
            particles: &model_geometry.particles,
            ribbons: &model_geometry.ribbons,
            water: &water,
            textures,
            mesh_only: options.mesh_only,
            albedo_only: options.albedo_only,
            debug_markers: if options.debug_markers {
                &model_geometry.debug_markers
            } else {
                &[]
            },
            debug_segments: if options.debug_markers {
                &model_geometry.debug_segments
            } else {
                &[]
            },
        };
        let prepare_ms = tile_start.elapsed().as_secs_f64() * 1000.0;
        let render_start = Instant::now();
        let image = if options.top_only {
            let fixed_view = if options.fixed_tile {
                let (tile_x, tile_y) = tile_coords.ok_or_else(|| {
                    format!(
                        "--fixed-tile needs a <Map>_<x>_<y>.adt filename: {}",
                        path.display()
                    )
                })?;
                Some(ViewTransform::fixed_top(
                    tile_x,
                    tile_y,
                    options.width,
                    options.height,
                ))
            } else {
                None
            };
            render_view(
                &scene,
                top_camera,
                options.width,
                options.height,
                fixed_view,
            )
        } else if let Some((x, y, z, radius)) = options.focus {
            let view = ViewTransform::from_focus(
                oblique_camera,
                [x, y, z],
                radius,
                options.width,
                options.height,
            );
            render_view(
                &scene,
                oblique_camera,
                options.width,
                options.height,
                Some(view),
            )
        } else {
            let oblique = render_view(&scene, oblique_camera, options.width, options.height, None);
            let top = render_view(&scene, top_camera, options.height, options.height, None);
            combine_side_by_side(&oblique, &top)
        };
        let render_ms = render_start.elapsed().as_secs_f64() * 1000.0;
        let save_start = Instant::now();
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "terrain".to_string());
        let output = options.out_dir.join(format!("{stem}.png"));
        image.save(&output)?;
        let save_ms = save_start.elapsed().as_secs_f64() * 1000.0;
        let total_ms = tile_start.elapsed().as_secs_f64() * 1000.0;
        let total_triangles: usize = chunks.iter().map(|mesh| mesh.triangles.len()).sum();
        let water_triangles: usize = water.iter().map(|surface| surface.triangles.len()).sum();
        let height_layers = texture_infos.iter().filter(|info| info.uses_height).count();
        println!(
            "rendered {} chunks, {} triangles, {} water triangles, {}/{} textures ({} height layers) -> {}",
            chunks.len(),
            total_triangles,
            water_triangles,
            loaded,
            texture_refs.len(),
            height_layers,
            output.display()
        );
        if let Some((profile, total, walkable, non_walkable)) = nav_summary {
            println!(
                "nav overlay [{profile}]: {total} collision triangles ({walkable} walkable, {non_walkable} non-walkable)"
            );
        }
        if options.stats {
            println!(
                "STATS {{\"prepare_ms\":{prepare_ms:.3},\"render_ms\":{render_ms:.3},\"save_ms\":{save_ms:.3},\"total_ms\":{total_ms:.3},\"width\":{},\"height\":{},\"chunks\":{},\"triangles\":{},\"water_triangles\":{},\"textures_loaded\":{},\"textures_total\":{}}}",
                image.width(),
                image.height(),
                chunks.len(),
                total_triangles,
                water_triangles,
                loaded,
                texture_refs.len()
            );
        }
    }
    Ok(())
}
