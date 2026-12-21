//! Render ADT terrain with BLP textures, layer blending, shadows, and liquid
//! surfaces to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example adt_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--untextured] [--mesh-only] [--no-models] \
//!     [--top-only] [--fixed-tile] [--stats] <root.adt>...
//!
//! Each input produces an oblique view and a north-up top-down view combined
//! side by side. Split Cataclysm+ ADT companions (`_tex0`, `_obj0`, ...) are
//! loaded automatically by `AdtSet`. Textures are resolved from the supplied
//! MPQ archives, including their stored mipmaps; missing textures fall back to
//! colors derived from their names. Placed M2 doodads and WMO buildings are
//! rendered with their model textures when model archives are supplied.
//! `--mesh-only` renders only neutral shaded terrain geometry, without
//! textures, models, liquids, or per-chunk effects; `--no-models` disables
//! placed doodads and WMO objects only.
//!
//! `--top-only` writes only the north-up top-down view. `--fixed-tile` maps
//! each `<Map>_<x>_<y>.adt` tile to its fixed world-space 533x533 yard square
//! without auto-fitting, so adjacent tiles align seamlessly when stitched.
//! `--stats` prints one machine-readable timing line after the render line.

use std::collections::HashMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::time::Instant;
use wow_adt::adt_set::AdtSet;
use wow_adt::api::RootAdt;
use wow_adt::chunks::mcnk::mclq::LiquidType;
use wow_adt::chunks::mh2o::VertexDataArray;
use wow_adt::McnkChunk;
use wow_blp::convert::blp_to_image;
use wow_blp::parser::parse_blp;
use wow_m2::common::M2Array;
use wow_m2::{AnimationManager, AnimationManagerBuilder, M2Model, parse_m2, parse_skin};
use wow_mpq::Archive;
use wow_wdt::chunks::MphdFlags;
use wow_wmo::{ParsedWmo, parse_wmo};
use wow_wdt::version::WowVersion;
use wow_wdt::WdtReader;

const TERRAIN_TILE_SIZE: f32 = 533.333_3;
const CHUNK_SIZE: f32 = TERRAIN_TILE_SIZE / 16.0;
const GRID_STEP: f32 = CHUNK_SIZE / 16.0;

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    width: u32,
    height: u32,
    yaw_deg: f32,
    pitch_deg: f32,
    uv_repeat: f32,
    z_scale: f32,
    time: f32,
    untextured: bool,
    mesh_only: bool,
    no_models: bool,
    top_only: bool,
    fixed_tile: bool,
    stats: bool,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut opts = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        width: 800,
        height: 640,
        yaw_deg: -35.0,
        pitch_deg: 55.0,
        uv_repeat: 8.0,
        z_scale: 1.0,
        time: 0.0,
        untextured: false,
        mesh_only: false,
        no_models: false,
        top_only: false,
        fixed_tile: false,
        stats: false,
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
            "--no-models" => opts.no_models = true,
            "--top-only" => opts.top_only = true,
            "--fixed-tile" => opts.fixed_tile = true,
            "--stats" => opts.stats = true,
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
    if opts.fixed_tile && opts.width != opts.height {
        return Err("--fixed-tile requires square --width and --height".into());
    }
    if opts.fixed_tile && !opts.top_only {
        return Err("--fixed-tile requires --top-only".into());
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
    cache: HashMap<String, Option<usize>>,
    textures: Vec<Texture>,
}

impl TextureLoader {
    fn new(paths: &[PathBuf]) -> Result<Self, Box<dyn Error>> {
        let mut archives = Vec::with_capacity(paths.len());
        for path in paths {
            let archive =
                Archive::open(path).map_err(|err| format!("{}: {err}", path.display()))?;
            archives.push(archive);
        }
        Ok(Self {
            archives,
            cache: HashMap::new(),
            textures: Vec::new(),
        })
    }

    fn get(&mut self, name: &str) -> Option<usize> {
        let key = name.replace('/', "\\").to_ascii_lowercase();
        if let Some(&cached) = self.cache.get(&key) {
            return cached;
        }
        let mut result = None;
        for archive in &mut self.archives {
            let Ok(bytes) = archive.read_file(name) else {
                continue;
            };
            let Ok(blp) = parse_blp(&bytes) else {
                continue;
            };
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
                continue;
            }
            while let Some(last) = mips.last() {
                if last.width <= 1 && last.height <= 1 {
                    break;
                }
                let next = downsample_level(last);
                mips.push(next);
            }
            self.textures.push(Texture { mips });
            result = Some(self.textures.len() - 1);
            break;
        }
        self.cache.insert(key, result);
        result
    }
}

impl TextureLoader {
    /// Read an arbitrary file from the first archive that contains it.
    fn read_file(&mut self, name: &str) -> Option<Vec<u8>> {
        for archive in &mut self.archives {
            if let Ok(bytes) = archive.read_file(name) {
                return Some(bytes);
            }
        }
        None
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
}

struct WaterSurface {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u16; 3]>,
    color: [u8; 3],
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
) -> Option<Vec<u8>> {
    if compressed {
        let data = raw.get(offset..)?;
        let mut output = Vec::with_capacity(4096);
        let mut cursor = 0usize;
        while output.len() < 4096 && cursor < data.len() {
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
                    if output.len() >= 4096 {
                        break;
                    }
                    output.push(value);
                }
            } else {
                for _ in 0..count {
                    if output.len() >= 4096 {
                        break;
                    }
                    output.push(*data.get(cursor)?);
                    cursor += 1;
                }
            }
        }
        output.resize(4096, 0);
        return Some(output);
    }

    if big_alpha {
        return raw.get(offset..offset + 4096).map(<[u8]>::to_vec);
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

fn build_combined_alpha(chunk: &McnkChunk, big_alpha: bool) -> Vec<u8> {
    let mut combined = vec![0u8; 64 * 64 * 4];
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
        ) else {
            continue;
        };
        for (index, value) in values.into_iter().enumerate() {
            combined[index * 4 + channel] = value;
        }
    }

    // With 8-bit alpha maps and the do_not_fix_alpha_map flag set, the client
    // darkens alpha values at shadow texels (178 * alpha >> 8).
    if big_alpha
        && chunk.header.flags.do_not_fix_alpha_map()
        && let Some(shadow) = &chunk.shadow
        && shadow.shadow_map.len() >= 512
    {
        for y in 0..64 {
            for x in 0..64 {
                let byte = shadow.shadow_map[y * 8 + (x / 8)];
                if (byte >> (x % 8)) & 1 != 0 {
                    let pixel = &mut combined[(y * 64 + x) * 4..(y * 64 + x) * 4 + 3];
                    for value in pixel {
                        *value = ((u32::from(*value) * 178) >> 8) as u8;
                    }
                }
            }
        }
    }
    combined
}

fn build_alpha_mips(alpha: &[u8]) -> Vec<MipLevel> {
    let mut base_pixels = Vec::with_capacity(64 * 64);
    for pixel in alpha.as_chunks::<4>().0 {
        base_pixels.push([pixel[0], pixel[1], pixel[2], pixel[3]]);
    }
    let mut mips = vec![MipLevel {
        width: 64,
        height: 64,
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
    texture_infos: &[TextureInfo],
    options: &Options,
    skip_untextured: bool,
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
        materials.push(LayerMaterial {
            texture_id: info.and_then(|info| info.loaded_id),
            height_texture_id: info.and_then(|info| info.height_id),
            fallback: info.map_or([120.0, 120.0, 110.0], |info| info.fallback.map(f32::from)),
            uv_scale: options.uv_repeat / texture_scale.max(1e-3),
            uv_offset,
            overbright: layer.flags.overbright(),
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
            height_scale: 0.0,
            height_offset: 1.0,
        });
    }

    let alpha = build_combined_alpha(chunk, big_alpha);
    let alpha_mips = build_alpha_mips(&alpha);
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
    })
}

#[derive(Clone, Copy)]
enum LiquidKind {
    Water,
    Ocean,
    Magma,
    Slime,
}

impl LiquidKind {
    /// Map an MH2O `liquid_type` LiquidType.dbc ID to the basic liquid kind.
    /// The DBC `Type` column classifies every record as water (0), ocean (1),
    /// magma (2), or slime (3) across WotLK, Cataclysm, and MoP.
    fn from_mh2o_type(liquid_type: u16) -> Self {
        match liquid_type {
            2 | 6 | 10 | 14 | 100 | 101 | 321 | 324 | 350 | 412 => Self::Ocean,
            3 | 7 | 11 | 15 | 19 | 121 | 141 | 302 | 303 | 397 | 404 | 671 | 739 => Self::Magma,
            4 | 8 | 12 | 20 | 21 => Self::Slime,
            _ => Self::Water,
        }
    }

    fn from_mclq(liquid_type: LiquidType) -> Self {
        match liquid_type {
            LiquidType::Water => Self::Water,
            LiquidType::Ocean => Self::Ocean,
            LiquidType::Magma => Self::Magma,
            LiquidType::Slime => Self::Slime,
        }
    }

    fn color_and_alpha(self) -> ([u8; 3], f32) {
        match self {
            Self::Ocean => ([45, 92, 150], 0.62),
            Self::Magma => ([210, 92, 32], 0.78),
            Self::Slime => ([86, 140, 54], 0.60),
            Self::Water => ([62, 122, 186], 0.55),
        }
    }
}

fn build_water_surfaces(root: &RootAdt, z_scale: f32) -> Vec<WaterSurface> {
    let mut surfaces = Vec::new();
    for (chunk_index, chunk) in root.mcnk_chunks.iter().enumerate() {
        let pos = chunk.header.position;

        // Legacy MCLQ liquid (Vanilla/TBC).
        if let Some(liquid) = &chunk.liquid
            && liquid.vertices.len() == 81
        {
            let mut positions = Vec::with_capacity(81);
            for gy in 0..9 {
                for gx in 0..9 {
                    let vertex = liquid.get_vertex(gx, gy).copied();
                    // Unused MCLQ vertices store FLT_MAX; ignore implausible heights.
                    let height = vertex
                        .map(|v| v.height)
                        .filter(|h| h.is_finite() && h.abs() <= 10000.0)
                        .unwrap_or(liquid.base_height());
                    let x = pos[0] - gy as f32 * (CHUNK_SIZE / 8.0);
                    let y = pos[1] - gx as f32 * (CHUNK_SIZE / 8.0);
                    positions.push([x, y, height * z_scale]);
                }
            }
            let mut triangles = Vec::new();
            for gy in 0..8 {
                for gx in 0..8 {
                    if liquid.get_tile_flag(gx, gy).unwrap_or(0) == 0 {
                        continue;
                    }
                    let tl = (gy * 9 + gx) as u16;
                    let tr = (gy * 9 + gx + 1) as u16;
                    let bl = ((gy + 1) * 9 + gx) as u16;
                    let br = ((gy + 1) * 9 + gx + 1) as u16;
                    triangles.push([tl, tr, br]);
                    triangles.push([tl, br, bl]);
                }
            }
            if !triangles.is_empty() {
                let (color, alpha) = LiquidKind::from_mclq(liquid.liquid_type).color_and_alpha();
                surfaces.push(WaterSurface {
                    positions,
                    triangles,
                    color,
                    alpha,
                });
            }
        }

        // MH2O liquid (WotLK+).
        let Some(water) = &root.water_data else {
            continue;
        };
        let ix = chunk.header.index_x as usize;
        let iy = chunk.header.index_y as usize;
        let entry = if ix < 16 && iy < 16 {
            water.entries.get(iy * 16 + ix)
        } else {
            None
        }
        .or_else(|| water.entries.get(chunk_index));
        let Some(entry) = entry else {
            continue;
        };
        if !entry.has_liquid() {
            continue;
        }
        for (layer_index, instance) in entry.instances.iter().enumerate() {
            let (x_offset, y_offset, width, height) = instance.effective_dimensions();
            if width == 0 || height == 0 {
                continue;
            }
            let vertex_data = entry
                .vertex_data
                .get(layer_index)
                .and_then(|data| data.as_ref());
            let exists_bitmap = entry
                .exists_bitmaps
                .get(layer_index)
                .and_then(|bitmap| *bitmap);
            let mut positions = Vec::with_capacity((width as usize + 1) * (height as usize + 1));
            for gy in 0..=height as usize {
                for gx in 0..=width as usize {
                    let grid_x = x_offset as usize + gx;
                    let grid_y = y_offset as usize + gy;
                    let absolute_height = match vertex_data {
                        Some(VertexDataArray::HeightDepth(grid)) => grid
                            .get(grid_y * 9 + grid_x)
                            .and_then(|v| *v)
                            .map_or(instance.min_height_level, |v| {
                                v.absolute_height(instance.min_height_level)
                            }),
                        Some(VertexDataArray::HeightUv(grid)) => grid
                            .get(grid_y * 9 + grid_x)
                            .and_then(|v| *v)
                            .map_or(instance.min_height_level, |v| {
                                v.absolute_height(instance.min_height_level)
                            }),
                        Some(VertexDataArray::HeightUvDepth(grid)) => grid
                            .get(grid_y * 9 + grid_x)
                            .and_then(|v| *v)
                            .map_or(instance.min_height_level, |v| {
                                v.absolute_height(instance.min_height_level)
                            }),
                        // Case 2 (depth-only) is documented as always at world Z 0.0.
                        Some(VertexDataArray::DepthOnly(_)) => 0.0,
                        None => instance.min_height_level,
                    };
                    let absolute_height = if absolute_height.is_finite() {
                        absolute_height
                    } else {
                        0.0
                    };
                    let x = pos[0] - grid_y as f32 * (CHUNK_SIZE / 8.0);
                    let y = pos[1] - grid_x as f32 * (CHUNK_SIZE / 8.0);
                    positions.push([x, y, absolute_height * z_scale]);
                }
            }
            let stride = width as usize + 1;
            let mut triangles = Vec::new();
            for ty in 0..height as usize {
                for tx in 0..width as usize {
                    if let Some(bitmap) = exists_bitmap {
                        let bit = ty * width as usize + tx;
                        if (bitmap >> bit) & 1 == 0 {
                            continue;
                        }
                    }
                    let tl = (ty * stride + tx) as u16;
                    let tr = (ty * stride + tx + 1) as u16;
                    let bl = ((ty + 1) * stride + tx) as u16;
                    let br = ((ty + 1) * stride + tx + 1) as u16;
                    triangles.push([tl, tr, br]);
                    triangles.push([tl, br, bl]);
                }
            }
            if !triangles.is_empty() {
                let (color, alpha) =
                    LiquidKind::from_mh2o_type(instance.liquid_type).color_and_alpha();
                surfaces.push(WaterSurface {
                    positions,
                    triangles,
                    color,
                    alpha,
                });
            }
        }
    }
    surfaces
}

const ZEROPOINT: f32 = 17066.666;

struct ModelVertexTemplate {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    uv2: Option<[f32; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BlendMode {
    Opaque,
    AlphaKey,
    Alpha,
    Add,
    Mod,
    Mod2x,
    ModAdd,
    InvSrcAlphaAdd,
    InvSrcAlphaOpaque,
    SrcAlphaOpaque,
    NoAlphaAdd,
    ConstantAlpha,
    Screen,
    BlendAdd,
}

impl BlendMode {
    /// M2 materials store the M2BLEND index (not the direct EGxBlend index).
    fn from_m2(value: u16) -> Option<Self> {
        match value {
            0 => Some(Self::Opaque),
            1 => Some(Self::AlphaKey),
            2 => Some(Self::Alpha),
            3 => Some(Self::NoAlphaAdd),
            4 => Some(Self::Add),
            5 => Some(Self::Mod),
            6 => Some(Self::Mod2x),
            7 => Some(Self::BlendAdd),
            _ => None,
        }
    }

    /// WMO materials store the direct EGxBlend index.
    fn from_wmo(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Opaque),
            1 => Some(Self::AlphaKey),
            2 => Some(Self::Alpha),
            3 => Some(Self::Add),
            4 => Some(Self::Mod),
            5 => Some(Self::Mod2x),
            6 => Some(Self::ModAdd),
            7 => Some(Self::InvSrcAlphaAdd),
            8 => Some(Self::InvSrcAlphaOpaque),
            9 => Some(Self::SrcAlphaOpaque),
            10 => Some(Self::NoAlphaAdd),
            11 => Some(Self::ConstantAlpha),
            12 => Some(Self::Screen),
            13 => Some(Self::BlendAdd),
            _ => None,
        }
    }

    fn is_transparent(self) -> bool {
        !matches!(self, Self::Opaque | Self::AlphaKey)
    }

    /// M2 lighting is disabled for multiplicative blend modes even when the
    /// unlit material flag is not set.
    fn disables_lighting(self) -> bool {
        matches!(self, Self::Mod | Self::Mod2x | Self::ModAdd)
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
struct BatchTextureLayer {
    texture_id: Option<usize>,
    fallback: [u8; 3],
    uv_transform: UvTransform,
    env_map: bool,
    uv_set: u8,
}

struct ModelBatchTemplate {
    triangles: Vec<[u32; 3]>,
    layers: Vec<BatchTextureLayer>,
    blend: BlendMode,
    unlit: bool,
    two_sided: bool,
    color: [f32; 3],
    alpha: f32,
    shader_id: u16,
}

#[derive(Clone, Copy)]
struct TriangleTextureLayer {
    texture_id: Option<usize>,
    fallback: [u8; 3],
    uvs: [[f32; 2]; 3],
    env_map: bool,
}

struct ModelTriangle {
    positions: [[f32; 3]; 3],
    normals: [[f32; 3]; 3],
    layers: Vec<TriangleTextureLayer>,
    blend: BlendMode,
    unlit: bool,
    two_sided: bool,
    color: [f32; 3],
    alpha: f32,
    shader_id: u16,
}

#[derive(Clone, Copy)]
struct ParticleTemplate {
    position: [f32; 3],
    size: f32,
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendMode,
}

#[derive(Clone, Copy)]
struct ParticleSprite {
    position: [f32; 3],
    size: f32,
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendMode,
}

#[derive(Clone, Copy)]
struct RibbonSegment {
    start: [f32; 3],
    end: [f32; 3],
    half_width: f32,
    uv_start: [f32; 2],
    uv_end: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    texture_id: Option<usize>,
    fallback: [u8; 3],
    blend: BlendMode,
}

struct ModelTemplate {
    vertices: Vec<ModelVertexTemplate>,
    batches: Vec<ModelBatchTemplate>,
    particles: Vec<ParticleTemplate>,
    ribbons: Vec<RibbonSegment>,
    bounds_min: [f32; 3],
    bounds_max: [f32; 3],
}

#[derive(Clone, Copy)]
struct PlacementTransform {
    position: [f32; 3],
    rotation: [f32; 3],
    scale: f32,
}

impl PlacementTransform {
    fn new(position: [f32; 3], rotation: [f32; 3], scale: f32) -> Self {
        Self {
            position,
            rotation,
            scale,
        }
    }

    /// Convert a raw model vertex to ADT world coordinates (x north, y west, z up).
    ///
    /// Models are converted to the Y-up placement frame, rotated and translated
    /// there, then converted to the Z-up ADT world frame.
    fn transform_point(&self, raw: [f32; 3]) -> [f32; 3] {
        let v = [
            raw[0] * self.scale,
            raw[2] * self.scale,
            -raw[1] * self.scale,
        ];
        let r = rotate_euler_yzx(v, self.rotation);
        let file = [
            r[0] + self.position[0],
            r[1] + self.position[1],
            r[2] + self.position[2],
        ];
        [ZEROPOINT - file[2], ZEROPOINT - file[0], file[1]]
    }

    fn transform_normal(&self, raw: [f32; 3]) -> [f32; 3] {
        let v = [raw[0], raw[2], -raw[1]];
        let r = rotate_euler_yzx(v, self.rotation);
        let world = [-r[2], -r[0], r[1]];
        let length = dot(world, world).sqrt();
        if length > 1e-6 {
            [world[0] / length, world[1] / length, world[2] / length]
        } else {
            [0.0, 0.0, 0.0]
        }
    }
}

/// Rotate by `Ry(rot.y - 90°) * Rz(-rot.x) * Rx(rot.z)`.
fn rotate_euler_yzx(v: [f32; 3], rotation: [f32; 3]) -> [f32; 3] {
    let t1 = (rotation[1] - 90.0).to_radians();
    let t2 = (-rotation[0]).to_radians();
    let t3 = rotation[2].to_radians();

    let (s3, c3) = (t3.sin(), t3.cos());
    let x1 = v[0];
    let y1 = v[1] * c3 - v[2] * s3;
    let z1 = v[1] * s3 + v[2] * c3;

    let (s2, c2) = (t2.sin(), t2.cos());
    let x2 = x1 * c2 - y1 * s2;
    let y2 = x1 * s2 + y1 * c2;
    let z2 = z1;

    let (s1, c1) = (t1.sin(), t1.cos());
    [x2 * c1 + z2 * s1, y2, -x2 * s1 + z2 * c1]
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

/// Resolve a placement name id through the offset table into the filename list.
fn resolve_adt_name<'a>(names: &'a [String], indices: &[u32], name_id: u32) -> Option<&'a str> {
    if let Some(&offset) = indices.get(name_id as usize) {
        let mut cumulative = 0u32;
        for name in names {
            if cumulative == offset {
                return Some(name.as_str());
            }
            cumulative += name.len() as u32 + 1;
        }
    }
    names.get(name_id as usize).map(String::as_str)
}

fn model_file_candidates(name: &str) -> Vec<String> {
    let normalized = name.replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    if lower.ends_with(".mdx") {
        vec![
            format!("{}.m2", &normalized[..normalized.len() - 4]),
            normalized.clone(),
        ]
    } else if lower.ends_with(".m2") {
        vec![normalized.clone(), format!("{}.mdx", &normalized)]
    } else {
        vec![normalized]
    }
}

fn skin_sibling_name(model_name: &str) -> Option<String> {
    let lower = model_name.to_ascii_lowercase();
    if lower.ends_with(".m2") {
        Some(format!("{}00.skin", &model_name[..model_name.len() - 3]))
    } else if lower.ends_with(".mdx") {
        Some(format!("{}00.skin", &model_name[..model_name.len() - 4]))
    } else {
        None
    }
}

fn wmo_group_name(root_name: &str, index: usize) -> Option<String> {
    let normalized = root_name.replace('/', "\\");
    let lower = normalized.to_ascii_lowercase();
    if lower.ends_with(".wmo") {
        Some(format!(
            "{}_{index:03}.wmo",
            &normalized[..normalized.len() - 4]
        ))
    } else {
        None
    }
}

fn texture_fallback(name: Option<&str>, index: usize) -> [u8; 3] {
    match name {
        Some(name) => fallback_color(name, index),
        None => [150, 150, 145],
    }
}

fn read_model_file(loader: &mut TextureLoader, name: &str) -> Option<(Vec<u8>, String)> {
    for candidate in model_file_candidates(name) {
        if let Some(bytes) = loader.read_file(&candidate) {
            return Some((bytes, candidate));
        }
    }
    None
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

fn build_m2_particles(
    model: &M2Model,
    name: &str,
    texture_ids: &[Option<usize>],
    texture_names: &[String],
    time_ms: f64,
) -> Vec<ParticleTemplate> {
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
        let horizontal_range = animation_first_f32(&emitter.horizontal_range_animation)
            .unwrap_or(emitter.horizontal_range);
        let gravity = animation_first_f32(&emitter.gravity_animation).unwrap_or(emitter.gravity);
        let area_length = animation_first_f32(&emitter.emission_area_animation)
            .unwrap_or(emitter.emission_area_length);
        let area_width = animation_first_f32(&emitter.z_scale_animation)
            .unwrap_or(emitter.emission_area_width)
            .max(0.0);
        let z_source = animation_first_f32(&emitter.z_source_animation).unwrap_or(0.0);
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
        let texture_index = emitter.texture_index as usize;
        let texture_id = texture_ids.get(texture_index).copied().flatten();
        let fallback = texture_fallback(
            texture_names.get(texture_index).map(String::as_str),
            texture_index,
        );
        let blend = BlendMode::from_m2(emitter.blending_type as u16).unwrap_or(BlendMode::Add);
        let alive = emission_rate * lifespan;
        let count = alive.round().clamp(1.0, 256.0) as usize;
        let seed = name.bytes().fold(17u64, |acc, b| {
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
                    let _ = horizontal_range;
                    let _ = z_source;
                    ([0.0, 0.0, 0.0], dir)
                }
            };
            let speed_scale = 1.0 + speed_variation * rng.signed();
            let velocity = [
                direction[0] * speed * speed_scale,
                direction[1] * speed * speed_scale,
                direction[2] * speed * speed_scale,
            ];
            let mut position = [
                emitter.position.x + spawn_offset[0] + velocity[0] * age,
                emitter.position.y + spawn_offset[1] + velocity[1] * age,
                emitter.position.z + spawn_offset[2] + velocity[2] * age
                    - 0.5 * gravity * age * age,
            ];
            if emitter.emitter_type == wow_m2::M2ParticleEmitterType::Sphere
                && emitter
                    .flags
                    .contains(wow_m2::M2ParticleFlags::SPHERE_AS_SOURCE)
            {
                // Upward-biased source keeps ground-aligned effects above z=0.
                let _ = &mut position;
            }
            let size = curve3(scales, emitter.mid_point, life_t).max(0.0);
            let color = curve_color(colors, emitter.mid_point, life_t);
            if color[3] <= 0.001 || size <= 0.001 {
                continue;
            }
            particles.push(ParticleTemplate {
                position,
                size,
                color: [color[0], color[1], color[2]],
                alpha: color[3],
                texture_id,
                fallback,
                blend,
            });
        }
    }
    particles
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

fn build_m2_ribbons(
    model: &M2Model,
    bytes: &[u8],
    texture_ids: &[Option<usize>],
    texture_names: &[String],
    base_animation: Option<&AnimationManager>,
    animation: Option<&AnimationManager>,
    time_ms: f64,
) -> Vec<RibbonSegment> {
    let mut segments = Vec::new();
    for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
        let texture_indices = read_u16_array(bytes, &ribbon.texture_indices);
        let material_indices = read_u16_array(bytes, &ribbon.material_indices);
        let texture_index = texture_indices.first().copied().unwrap_or(0) as usize;
        let material_index = material_indices.first().copied().unwrap_or(0) as usize;
        let material = model.materials.get(material_index);
        let blend = material
            .and_then(|m| BlendMode::from_m2(m.blend_mode.bits()))
            .unwrap_or(BlendMode::Add);

        let texture_id = texture_ids.get(texture_index).copied().flatten();
        let fallback = texture_fallback(
            texture_names.get(texture_index).map(String::as_str),
            texture_index,
        );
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
            let bone = if let Some(base) = base_animation {
                let mut sample_manager = base.clone();
                sample_manager.update(sample_time_ms);
                let mut position =
                    bone_world_position(model, &sample_manager, ribbon.bone_index as usize);
                position[0] += ribbon.position.x;
                position[1] += ribbon.position.y;
                position[2] += ribbon.position.z - 0.5 * ribbon.gravity * age * age;
                position
            } else {
                // Static fallback: a short horizontal arc so static ribbons
                // with no bone animation still show their strip.
                let radius = width.max(0.5);
                let angle = fraction * std::f32::consts::PI;
                [
                    ribbon.position.x + angle.cos() * radius,
                    ribbon.position.y + angle.sin() * radius,
                    ribbon.position.z,
                ]
            };
            points.push((bone, fraction));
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
            let distance = dot(
                [end[0] - start[0], end[1] - start[1], end[2] - start[2]],
                [end[0] - start[0], end[1] - start[1], end[2] - start[2]],
            )
            .sqrt();
            if distance < 1e-4 {
                continue;
            }
            segments.push(RibbonSegment {
                start,
                end,
                half_width: width * 0.5,
                uv_start: [u_min, v_min + (v_max - v_min) * f0],
                uv_end: [u_max, v_min + (v_max - v_min) * f1],
                color,
                alpha,
                texture_id,
                fallback,
                blend,
            });
        }
    }
    segments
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

fn load_m2_template(name: &str, loader: &mut TextureLoader, time_ms: f64) -> Option<ModelTemplate> {
    let (bytes, used_name) = read_model_file(loader, name)?;
    let format = parse_m2(&mut Cursor::new(&bytes)).ok()?;
    let model = format.model();
    let vertices: Vec<ModelVertexTemplate> = model
        .vertices
        .iter()
        .map(|vertex| ModelVertexTemplate {
            position: [vertex.position.x, vertex.position.y, vertex.position.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            uv: [vertex.tex_coords.x, vertex.tex_coords.y],
            uv2: vertex.tex_coords2.map(|uv| [uv.x, uv.y]),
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
        let skin_name = skin_sibling_name(&used_name)?;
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
        manager.update(time_ms);
    }

    let mut batches = Vec::new();
    let mut saw_batch = false;
    if let Some(skin) = skin.as_ref() {
        let lookup = &model.raw_data.texture_lookup_table;
        let tri_indices = skin.triangles();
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
            let material = model.materials.get(batch.material_index as usize);
            let Some(blend) = material.map_or(Some(BlendMode::Opaque), |m| {
                BlendMode::from_m2(m.blend_mode.bits())
            }) else {
                continue;
            };
            let unlit = material.is_some_and(|material| material.flags.bits() & 0x01 != 0);
            let two_sided = material.is_some_and(|material| material.flags.bits() & 0x04 != 0);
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
                let texture_index = lookup
                    .get(combo_index)
                    .copied()
                    .unwrap_or(combo_index as u16) as usize;
                let texture_id = texture_ids.get(texture_index).copied().flatten();
                let fallback = texture_fallback(
                    texture_names.get(texture_index).map(String::as_str),
                    texture_index,
                );
                let mapping = model
                    .raw_data
                    .texture_units
                    .get(batch.texture_coord_combo_index as usize + layer_index)
                    .copied()
                    .map(|value| value as i16);
                let env_map = mapping == Some(-1);
                let uv_set = if mapping == Some(1) { 1 } else { 0 };
                let uv_transform = lookup_uv_transform(
                    model,
                    animation.as_ref(),
                    batch.texture_transform_combo_index as usize + layer_index,
                );
                layers.push(BatchTextureLayer {
                    texture_id,
                    fallback,
                    uv_transform,
                    env_map,
                    uv_set,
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
                    unlit,
                    two_sided,
                    color,
                    alpha: (texture_weight * color_alpha).clamp(0.0, 1.0),
                    shader_id: batch.shader_id,
                });
            }
        }
    }
    if batches.is_empty()
        && !saw_batch
        && !vertices.is_empty()
        && let Some(skin) = skin.as_ref()
    {
        let tri_indices = skin.triangles();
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
                    uv_transform: UvTransform::identity(),
                    env_map: false,
                    uv_set: 0,
                }],
                blend: BlendMode::Opaque,
                unlit: false,
                two_sided: false,
                color: [1.0, 1.0, 1.0],
                alpha: 1.0,
                shader_id: 0,
            });
        }
    }
    let particles = build_m2_particles(model, name, &texture_ids, &texture_names, time_ms);
    let ribbons = build_m2_ribbons(
        model,
        &bytes,
        &texture_ids,
        &texture_names,
        base_animation.as_ref(),
        animation.as_ref(),
        time_ms,
    );
    if batches.is_empty() && particles.is_empty() && ribbons.is_empty() {
        return None;
    }
    let (mut bounds_min, mut bounds_max) = template_bounds(&vertices);
    if vertices.is_empty() {
        bounds_min = [f32::INFINITY; 3];
        bounds_max = [f32::NEG_INFINITY; 3];
    }
    for particle in &particles {
        let half = particle.size * 0.5;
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
        bounds_min,
        bounds_max,
    })
}

fn load_wmo_template(name: &str, loader: &mut TextureLoader) -> Option<ModelTemplate> {
    let root_bytes = loader.read_file(name)?;
    let root = match parse_wmo(&mut Cursor::new(&root_bytes)).ok()? {
        ParsedWmo::Root(root) => root,
        ParsedWmo::Group(_) => return None,
    };
    let group_count = root.n_groups.max(root.group_info.len() as u32) as usize;
    let mut vertices = Vec::new();
    let mut batches = Vec::new();
    for group_index in 0..group_count {
        let Some(group_name) = wmo_group_name(name, group_index) else {
            break;
        };
        let Some(group_bytes) = loader.read_file(&group_name) else {
            continue;
        };
        let group = match parse_wmo(&mut Cursor::new(&group_bytes)).ok()? {
            ParsedWmo::Group(group) => group,
            ParsedWmo::Root(_) => continue,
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
            vertices.push(ModelVertexTemplate {
                position: [position.x, position.y, position.z],
                normal,
                uv,
                uv2: None,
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
                let material = root.materials.get(material_id);
                // WMO materials store direct EGxBlend indices. WMO UV
                // animation (MOUV) only exists in Legion+, outside the
                // 1.12.1-5.4.8 clients supported here.
                let blend = material
                    .and_then(|material| BlendMode::from_wmo(material.blend_mode))
                    .unwrap_or(BlendMode::Opaque);
                let unlit = material.is_some_and(|material| material.flags & 0x01 != 0);
                let two_sided = material.is_some_and(|material| material.flags & 0x04 != 0);
                let texture_name = material
                    .and_then(|material| root.texture_offset_index_map.get(&material.texture_1))
                    .and_then(|index| root.textures.get(*index as usize));
                let texture_id = texture_name.and_then(|name| loader.get(name));
                let fallback = texture_fallback(texture_name.map(String::as_str), material_id);
                Some(ModelBatchTemplate {
                    triangles,
                    layers: vec![BatchTextureLayer {
                        texture_id,
                        fallback,
                        uv_transform: UvTransform::identity(),
                        env_map: false,
                        uv_set: 0,
                    }],
                    blend,
                    unlit,
                    two_sided,
                    color: [1.0, 1.0, 1.0],
                    alpha: 1.0,
                    shader_id: material.map_or(0, |material| material.shader as u16),
                })
            };

        if group.render_batches.is_empty() {
            if let Some(batch) = material_batch(0, group.vertex_indices.len(), 0) {
                batches.push(batch);
            }
        } else {
            for batch in &group.render_batches {
                if let Some(template) = material_batch(
                    batch.start_index as usize,
                    batch.count as usize,
                    batch.material_id as usize,
                ) {
                    batches.push(template);
                }
            }
        }
    }
    if vertices.is_empty() || batches.is_empty() {
        return None;
    }
    let (bounds_min, bounds_max) = template_bounds(&vertices);
    Some(ModelTemplate {
        vertices,
        batches,
        particles: Vec::new(),
        ribbons: Vec::new(),
        bounds_min,
        bounds_max,
    })
}

fn add_template_geometry(
    template: &ModelTemplate,
    placement: PlacementTransform,
    out_triangles: &mut Vec<ModelTriangle>,
    out_particles: &mut Vec<ParticleSprite>,
    out_ribbons: &mut Vec<RibbonSegment>,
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
            let layers = batch
                .layers
                .iter()
                .map(|layer| {
                    let uv_for = |index: usize| {
                        let vertex = &template.vertices[index];
                        let uv = if layer.uv_set == 1 {
                            vertex.uv2.unwrap_or(vertex.uv)
                        } else {
                            vertex.uv
                        };
                        layer.uv_transform.apply(uv)
                    };
                    TriangleTextureLayer {
                        texture_id: layer.texture_id,
                        fallback: layer.fallback,
                        uvs: [uv_for(a as usize), uv_for(b as usize), uv_for(c as usize)],
                        env_map: layer.env_map,
                    }
                })
                .collect();
            out_triangles.push(ModelTriangle {
                positions,
                normals,
                layers,
                blend: batch.blend,
                unlit: batch.unlit,
                two_sided: batch.two_sided,
                color: batch.color,
                alpha: batch.alpha,
                shader_id: batch.shader_id,
            });
        }
    }
    for particle in &template.particles {
        out_particles.push(ParticleSprite {
            position: placement.transform_point(particle.position),
            size: particle.size * placement.scale,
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
            uv_start: ribbon.uv_start,
            uv_end: ribbon.uv_end,
            color: ribbon.color,
            alpha: ribbon.alpha,
            texture_id: ribbon.texture_id,
            fallback: ribbon.fallback,
            blend: ribbon.blend,
        });
    }
}

#[derive(Default)]
struct ModelCache {
    m2: HashMap<String, Option<ModelTemplate>>,
    wmo: HashMap<String, Option<ModelTemplate>>,
}

#[derive(Default)]
struct TileGeometry {
    triangles: Vec<ModelTriangle>,
    particles: Vec<ParticleSprite>,
    ribbons: Vec<RibbonSegment>,
}

fn tile_world_bounds(tile_x: u32, tile_y: u32) -> [f32; 4] {
    let tx = tile_x as f32;
    let ty = tile_y as f32;
    // Matches ViewTransform::fixed_top: world_x maps from tile_y, world_y
    // maps from tile_x.
    [
        (31.0 - ty) * TERRAIN_TILE_SIZE,
        (32.0 - ty) * TERRAIN_TILE_SIZE,
        (31.0 - tx) * TERRAIN_TILE_SIZE,
        (32.0 - tx) * TERRAIN_TILE_SIZE,
    ]
}

fn neighbor_tile_paths(path: &Path, tile_x: u32, tile_y: u32) -> Vec<PathBuf> {
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let mut parts = stem.rsplitn(3, '_');
    let Some(_y) = parts.next() else {
        return Vec::new();
    };
    let Some(_x) = parts.next() else {
        return Vec::new();
    };
    let Some(prefix) = parts.next() else {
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
            let candidate = parent.join(format!("{prefix}_{nx}_{ny}.adt"));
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

fn load_tile_models(
    root: &RootAdt,
    loader: &mut TextureLoader,
    time_ms: f64,
    cache: &mut ModelCache,
    tile_bounds: Option<[f32; 4]>,
    out: &mut TileGeometry,
) {
    for placement in &root.doodad_placements {
        let Some(name) = resolve_adt_name(&root.models, &root.model_indices, placement.name_id)
        else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        let scale = if placement.scale == 0 {
            1.0
        } else {
            placement.get_scale()
        };
        let transform = PlacementTransform::new(placement.position, placement.rotation, scale);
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
            );
        }
    }

    for placement in &root.wmo_placements {
        let Some(name) = resolve_adt_name(&root.wmos, &root.wmo_indices, placement.name_id) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        let scale = if placement.scale == 0 {
            1.0
        } else {
            placement.get_scale()
        };
        let transform = PlacementTransform::new(placement.position, placement.rotation, scale);
        if let Some(bounds) = tile_bounds
            && !placement_near_tile(transform, bounds, TERRAIN_TILE_SIZE * 2.0)
        {
            continue;
        }
        if !cache.wmo.contains_key(&key) {
            let template = load_wmo_template(name, loader);
            cache.wmo.insert(key.clone(), template);
        }
        if let Some(Some(template)) = cache.wmo.get(&key) {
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

    fn fixed_top(tile_x: u32, tile_y: u32, width: u32, height: u32) -> Self {
        let tx = tile_x as f32;
        let ty = tile_y as f32;
        // MCNK positions use (x, y) = ((32 - tile_y) * T, (32 - tile_x) * T)
        // and extend one tile in the negative direction. The top camera maps
        // h = -world_y and v = world_x.
        let min_h = (tx - 32.0) * TERRAIN_TILE_SIZE;
        let max_h = (tx - 31.0) * TERRAIN_TILE_SIZE;
        let min_v = (31.0 - ty) * TERRAIN_TILE_SIZE;
        let max_v = (32.0 - ty) * TERRAIN_TILE_SIZE;
        Self {
            camera: Camera::from_degrees(-90.0, 90.0),
            scale: width as f32 / TERRAIN_TILE_SIZE,
            center_h: (min_h + max_h) * 0.5,
            center_v: (min_v + max_v) * 0.5,
            width,
            height,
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

fn sample_mip(mip: &MipLevel, u: f32, v: f32) -> [f32; 4] {
    if mip.width == 0 || mip.height == 0 {
        return [0.0; 4];
    }
    let x = u.rem_euclid(1.0) * mip.width as f32 - 0.5;
    let y = v.rem_euclid(1.0) * mip.height as f32 - 0.5;
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let sample = |ix: i32, iy: i32| -> [u8; 4] {
        let wx = ix.rem_euclid(mip.width as i32) as usize;
        let wy = iy.rem_euclid(mip.height as i32) as usize;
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

fn sample_chain(mips: &[MipLevel], u: f32, v: f32, lod: f32) -> [f32; 4] {
    if mips.is_empty() {
        return [120.0, 120.0, 110.0, 255.0];
    }
    let max_lod = (mips.len() - 1) as f32;
    let lod = lod.clamp(0.0, max_lod);
    let low = lod.floor() as usize;
    let high = (low + 1).min(mips.len() - 1);
    let fraction = lod - low as f32;
    let a = sample_mip(&mips[low], u, v);
    if high == low {
        return a;
    }
    let b = sample_mip(&mips[high], u, v);
    let mut out = [0.0; 4];
    for channel in 0..4 {
        out[channel] = a[channel] * (1.0 - fraction) + b[channel] * fraction;
    }
    out
}

fn sample_texture(tex: &Texture, u: f32, v: f32, lod: f32) -> [f32; 4] {
    sample_chain(&tex.mips, u, v, lod)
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

fn shadow_factor(shadows: &[u8], u: f32, v: f32) -> f32 {
    if shadows.len() < 512 {
        return 1.0;
    }
    let x = ((u.clamp(0.0, 0.999_9) * 64.0) as usize).min(63);
    let y = ((v.clamp(0.0, 0.999_9) * 64.0) as usize).min(63);
    let byte = shadows[y * 8 + (x / 8)];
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
) -> [f32; 3] {
    let layer_count = mesh.layers.len().min(4);
    if layer_count == 0 {
        return [120.0, 120.0, 110.0];
    }
    let sample_layer = |layer_index: usize| -> [f32; 3] {
        let layer = &mesh.layers[layer_index];
        let u = u * layer.uv_scale + layer.uv_offset[0];
        let v = v * layer.uv_scale + layer.uv_offset[1];
        let mut color = match layer
            .texture_id
            .and_then(|texture_id| textures.get(texture_id))
        {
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
        return color;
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
        return [
            out[0].clamp(0.0, 255.0),
            out[1].clamp(0.0, 255.0),
            out[2].clamp(0.0, 255.0),
        ];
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
    color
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
}

fn env_map_uv(camera: Camera, normal: [f32; 3]) -> [f32; 2] {
    let (right, up, to_camera) = camera.basis();
    let mut n = [dot(normal, right), dot(normal, up), dot(normal, to_camera)];
    let len = dot(n, n).sqrt().max(1e-6);
    n = [n[0] / len, n[1] / len, n[2] / len];
    // Reflect the view vector [0, 0, -1] around the camera-space normal,
    // then apply the spherical environment map projection.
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

fn resolve_layers(triangle: &ModelTriangle, camera: Camera) -> Vec<ResolvedLayer> {
    let env_uvs = triangle.layers.iter().any(|layer| layer.env_map).then(|| {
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
            uvs: if layer.env_map {
                env_uvs.unwrap_or(layer.uvs)
            } else {
                layer.uvs
            },
        })
        .collect()
}

fn sample_surface(
    layers: &[ResolvedLayer],
    textures: &[Texture],
    weights: [f32; 3],
    shader_id: u16,
) -> ([f32; 3], f32) {
    let Some(first_layer) = layers.first() else {
        return ([255.0, 255.0, 255.0], 1.0);
    };
    let sample_layer = |layer: &ResolvedLayer| -> [f32; 4] {
        let u = weights[0] * layer.uvs[0][0]
            + weights[1] * layer.uvs[1][0]
            + weights[2] * layer.uvs[2][0];
        let v = weights[0] * layer.uvs[0][1]
            + weights[1] * layer.uvs[1][1]
            + weights[2] * layer.uvs[2][1];
        if let Some(texture_id) = layer.texture_id
            && let Some(texture) = textures.get(texture_id)
        {
            sample_texture(texture, u, v, 0.0)
        } else {
            [
                f32::from(layer.fallback[0]),
                f32::from(layer.fallback[1]),
                f32::from(layer.fallback[2]),
                255.0,
            ]
        }
    };
    let mut acc = sample_layer(first_layer);
    let mut alpha = acc[3];
    for (index, layer) in layers.iter().enumerate().skip(1) {
        let sample = sample_layer(layer);
        let code = if shader_id & 0x8000 != 0 {
            shader_id & 0x7
        } else {
            (shader_id >> (4 * (index - 1).min(3))) & 0x7
        };
        match code {
            2 => {
                // Decal: mix previous and texture by previous alpha.
                let t = (alpha / 255.0).clamp(0.0, 1.0);
                for channel in 0..3 {
                    acc[channel] = acc[channel] * (1.0 - t) + sample[channel] * t;
                }
            }
            3 => {
                for channel in 0..3 {
                    acc[channel] += sample[channel];
                }
                alpha = (alpha + sample[3]).min(255.0);
            }
            4 => {
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0 * 2.0;
                }
                alpha = (alpha * sample[3] / 255.0 * 2.0).min(255.0);
            }
            5 => {
                // Fade: mix texture and previous by previous alpha.
                let t = (alpha / 255.0).clamp(0.0, 1.0);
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
                alpha *= sample[3] / 255.0;
            }
            _ => {
                // Opaque combiner: modulate RGB, pass alpha through.
                for channel in 0..3 {
                    acc[channel] = acc[channel] * sample[channel] / 255.0;
                }
            }
        }
    }
    (
        [
            acc[0].clamp(0.0, 255.0),
            acc[1].clamp(0.0, 255.0),
            acc[2].clamp(0.0, 255.0),
        ],
        (alpha / 255.0).clamp(0.0, 1.0),
    )
}

fn blend_colors(
    old: [f32; 3],
    src: [f32; 3],
    texture_alpha: f32,
    element_alpha: f32,
    blend: BlendMode,
) -> [f32; 3] {
    let src_alpha = (texture_alpha * element_alpha).clamp(0.0, 1.0);
    let out = match blend {
        BlendMode::Alpha => [
            old[0] * (1.0 - src_alpha) + src[0] * src_alpha,
            old[1] * (1.0 - src_alpha) + src[1] * src_alpha,
            old[2] * (1.0 - src_alpha) + src[2] * src_alpha,
        ],
        BlendMode::Add => [
            old[0] + src[0] * src_alpha,
            old[1] + src[1] * src_alpha,
            old[2] + src[2] * src_alpha,
        ],
        BlendMode::Mod => [
            old[0] * src[0] / 255.0,
            old[1] * src[1] / 255.0,
            old[2] * src[2] / 255.0,
        ],
        BlendMode::Mod2x => [
            old[0] * src[0] / 255.0 * 2.0,
            old[1] * src[1] / 255.0 * 2.0,
            old[2] * src[2] / 255.0 * 2.0,
        ],
        BlendMode::ModAdd => [
            old[0] + old[0] * src[0] / 255.0,
            old[1] + old[1] * src[1] / 255.0,
            old[2] + old[2] * src[2] / 255.0,
        ],
        BlendMode::InvSrcAlphaAdd => [
            old[0] + src[0] * (1.0 - src_alpha),
            old[1] + src[1] * (1.0 - src_alpha),
            old[2] + src[2] * (1.0 - src_alpha),
        ],
        BlendMode::InvSrcAlphaOpaque => [
            src[0] * (1.0 - src_alpha),
            src[1] * (1.0 - src_alpha),
            src[2] * (1.0 - src_alpha),
        ],
        BlendMode::SrcAlphaOpaque => [src[0] * src_alpha, src[1] * src_alpha, src[2] * src_alpha],
        BlendMode::NoAlphaAdd => [old[0] + src[0], old[1] + src[1], old[2] + src[2]],
        BlendMode::ConstantAlpha => [
            old[0] * (1.0 - element_alpha) + src[0] * element_alpha,
            old[1] * (1.0 - element_alpha) + src[1] * element_alpha,
            old[2] * (1.0 - element_alpha) + src[2] * element_alpha,
        ],
        BlendMode::Screen => [
            old[0] + src[0] * (1.0 - old[0] / 255.0),
            old[1] + src[1] * (1.0 - old[1] / 255.0),
            old[2] + src[2] * (1.0 - old[2] / 255.0),
        ],
        BlendMode::BlendAdd => [
            src[0] + old[0] * (1.0 - src_alpha),
            src[1] + old[1] * (1.0 - src_alpha),
            src[2] + old[2] * (1.0 - src_alpha),
        ],
        BlendMode::Opaque | BlendMode::AlphaKey => src,
    };
    [
        out[0].clamp(0.0, 255.0),
        out[1].clamp(0.0, 255.0),
        out[2].clamp(0.0, 255.0),
    ]
}

struct RenderScene<'a> {
    chunks: &'a [ChunkMesh],
    models: &'a [ModelTriangle],
    particles: &'a [ParticleSprite],
    ribbons: &'a [RibbonSegment],
    water: &'a [WaterSurface],
    textures: &'a [Texture],
    mesh_only: bool,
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
        particles,
        ribbons,
        water,
        textures,
        mesh_only,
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
                let shade = if mesh.has_normals {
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
                    let normal = [normal[0] / length, normal[1] / length, normal[2] / length];
                    0.55 + 0.45 * dot(normal, light).max(0.0)
                } else {
                    face_shade
                };
                let mut color = if mesh_only {
                    [190.0, 190.0, 190.0]
                } else {
                    sample_layers(mesh, textures, u, v, lods, alpha_lod)
                };
                for value in &mut color {
                    *value *= shade;
                }
                if !mesh_only {
                    let shadow = mesh
                        .shadows
                        .as_deref()
                        .map_or(1.0, |shadows| shadow_factor(shadows, u, v));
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

    for triangle in models
        .iter()
        .filter(|triangle| !triangle.blend.is_transparent())
    {
        let face = face_normal(
            triangle.positions[0],
            triangle.positions[1],
            triangle.positions[2],
        );
        if !triangle.two_sided && dot(face, camera_forward) <= 0.0 {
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
        let layers = resolve_layers(triangle, view.camera);
        let normals = triangle.normals;
        let blend = triangle.blend;
        let unlit = triangle.unlit || blend.disables_lighting();
        let tint = triangle.color;
        let shader_id = triangle.shader_id;
        rasterize_triangle(sp, width, height, |x, y, depth, weights| {
            let index = (y * width + x) as usize;
            if depth <= z_buffer[index] {
                return;
            }
            let (mut color, texture_alpha) = sample_surface(&layers, textures, weights, shader_id);
            if blend == BlendMode::AlphaKey && texture_alpha < 0.5 {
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
            for channel in 0..3 {
                color[channel] *= shade * tint[channel];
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

    for surface in water {
        let screen: Vec<[f32; 3]> = surface.positions.iter().map(|&p| view.project(p)).collect();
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
            rasterize_triangle([sp0, sp1, sp2], width, height, |x, y, depth, _| {
                let index = (y * width + x) as usize;
                if depth > water_z[index] {
                    water_z[index] = depth;
                    water_color[index] = surface.color;
                    water_alpha[index] = surface.alpha;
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
        let face = face_normal(
            triangle.positions[0],
            triangle.positions[1],
            triangle.positions[2],
        );
        if !triangle.two_sided && dot(face, camera_forward) <= 0.0 {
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
        let layers = resolve_layers(triangle, view.camera);
        let normals = triangle.normals;
        let blend = triangle.blend;
        let unlit = triangle.unlit || blend.disables_lighting();
        let tint = triangle.color;
        let element_alpha = triangle.alpha;
        let shader_id = triangle.shader_id;
        rasterize_triangle(sp, width, height, |x, y, depth, weights| {
            let index = (y * width + x) as usize;
            // Overlay passes (e.g. env-map details on the same mesh) sit at
            // the same depth as the opaque base pass.
            if depth + 1e-4 < z_buffer[index] {
                return;
            }
            let (mut color, texture_alpha) = sample_surface(&layers, textures, weights, shader_id);
            let shade = if unlit {
                1.0
            } else {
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
                0.55 + 0.45 * (nx * light[0] + ny * light[1] + nz * light[2]).abs()
            };
            for channel in 0..3 {
                color[channel] *= shade * tint[channel];
            }
            let old = image.get_pixel(x, y).0;
            let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
            let out = blend_colors(old, color, texture_alpha, element_alpha, blend);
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
        let hw = ribbon.half_width * view.scale;
        let p0 = (s[0] + nx * hw, s[1] + ny * hw, s[2]);
        let p1 = (s[0] - nx * hw, s[1] - ny * hw, s[2]);
        let p2 = (e[0] + nx * hw, e[1] + ny * hw, e[2]);
        let p3 = (e[0] - nx * hw, e[1] - ny * hw, e[2]);
        let uv0 = ribbon.uv_start;
        let uv1 = [ribbon.uv_end[0], ribbon.uv_start[1]];
        let uv2 = [ribbon.uv_start[0], ribbon.uv_end[1]];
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
                if ribbon.blend == BlendMode::AlphaKey && texture_alpha < 0.5 {
                    return;
                }
                let color = [
                    sample[0] * ribbon.color[0],
                    sample[1] * ribbon.color[1],
                    sample[2] * ribbon.color[2],
                ];
                let old = image.get_pixel(x, y).0;
                let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
                let out = blend_colors(old, color, texture_alpha, ribbon.alpha, ribbon.blend);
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
        let px = (sprite.size * view.scale).max(1.0);
        let left = center[0] - px * 0.5;
        let top = center[1] - px * 0.5;
        let min_x = left.floor().max(0.0) as i32;
        let max_x = ((left + px).ceil().min(width as f32) as i32 - 1).max(min_x);
        let min_y = top.floor().max(0.0) as i32;
        let max_y = ((top + px).ceil().min(height as f32) as i32 - 1).max(min_y);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let u = (x as f32 + 0.5 - left) / px;
                let v = (y as f32 + 0.5 - top) / px;
                if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                    continue;
                }
                let index = (y as u32 * width + x as u32) as usize;
                if center[2] + 1e-4 < z_buffer[index] {
                    continue;
                }
                let (sample, texture_alpha) = if let Some(texture_id) = sprite.texture_id
                    && let Some(texture) = textures.get(texture_id)
                {
                    let sample = sample_texture(texture, u, v, 0.0);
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
                if sprite.blend == BlendMode::AlphaKey && texture_alpha < 0.5 {
                    continue;
                }
                let color = [
                    sample[0] * sprite.color[0],
                    sample[1] * sprite.color[1],
                    sample[2] * sprite.color[2],
                ];
                let old = image.get_pixel(x as u32, y as u32).0;
                let old = [f32::from(old[0]), f32::from(old[1]), f32::from(old[2])];
                let out = blend_colors(old, color, texture_alpha, sprite.alpha, sprite.blend);
                image.put_pixel(
                    x as u32,
                    y as u32,
                    image::Rgb([out[0] as u8, out[1] as u8, out[2] as u8]),
                );
            }
        }
    }

    image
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

fn load_terrain(path: &Path) -> Result<RootAdt, Box<dyn Error>> {
    let set = AdtSet::load_from_path(path)?;
    set.merge_primary().map_err(Into::into)
}

fn parse_tile_coords(path: &Path) -> Option<(u32, u32)> {
    let stem = path.file_stem()?.to_str()?;
    let (prefix, y) = stem.rsplit_once('_')?;
    let (_, x) = prefix.rsplit_once('_')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut loader = if options.untextured || options.mesh_only {
        None
    } else {
        Some(TextureLoader::new(&options.mpqs)?)
    };

    for path in &options.inputs {
        let tile_start = Instant::now();
        let root = load_terrain(path)?;
        let big_alpha = detect_big_alpha(path, &root);
        let mtxp = root
            .texture_params
            .as_ref()
            .map(|params| params.entries.as_slice());
        let mtxf = root
            .texture_flags
            .as_ref()
            .map(|flags| flags.flags.as_slice());
        let mut texture_infos = Vec::with_capacity(root.textures.len());
        let mut loaded = 0usize;
        for (index, name) in root.textures.iter().enumerate() {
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
            } else {
                loader.as_mut().and_then(|loader| loader.get(name))
            };
            if loaded_id.is_some() {
                loaded += 1;
            }
            let height_id = if uses_height && !options.untextured && !options.mesh_only {
                loader
                    .as_mut()
                    .and_then(|loader| loader.get(&height_texture_name(name)))
            } else {
                None
            };
            texture_infos.push(TextureInfo {
                loaded_id,
                height_id,
                fallback: fallback_color(name, index),
                flags,
                height_scale,
                height_offset,
                uses_height,
            });
        }

        let tile_coords = parse_tile_coords(path);
        let mut model_geometry = TileGeometry::default();
        if !options.mesh_only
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
                    if let Ok(neighbor_root) = load_terrain(&neighbor_path) {
                        load_tile_models(
                            &neighbor_root,
                            loader,
                            time_ms,
                            &mut cache,
                            Some(bounds),
                            &mut model_geometry,
                        );
                    }
                }
            }
        }

        let skip_untextured = !options.mesh_only
            && root.mcnk_chunks.iter().any(|chunk| {
                chunk
                    .layers
                    .as_ref()
                    .is_some_and(|layers| !layers.layers.is_empty())
            });
        let chunks: Vec<ChunkMesh> = root
            .mcnk_chunks
            .iter()
            .filter_map(|chunk| {
                build_chunk_mesh(chunk, big_alpha, &texture_infos, &options, skip_untextured)
            })
            .collect();
        if chunks.is_empty() {
            eprintln!("skipping {}: no renderable terrain heights", path.display());
            continue;
        }

        let water = if options.mesh_only {
            Vec::new()
        } else {
            build_water_surfaces(&root, options.z_scale)
        };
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
            particles: &model_geometry.particles,
            ribbons: &model_geometry.ribbons,
            water: &water,
            textures,
            mesh_only: options.mesh_only,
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
            root.textures.len(),
            height_layers,
            output.display()
        );
        if options.stats {
            println!(
                "STATS {{\"prepare_ms\":{prepare_ms:.3},\"render_ms\":{render_ms:.3},\"save_ms\":{save_ms:.3},\"total_ms\":{total_ms:.3},\"width\":{},\"height\":{},\"chunks\":{},\"triangles\":{},\"water_triangles\":{},\"textures_loaded\":{},\"textures_total\":{}}}",
                image.width(),
                image.height(),
                chunks.len(),
                total_triangles,
                water_triangles,
                loaded,
                root.textures.len()
            );
        }
    }
    Ok(())
}
