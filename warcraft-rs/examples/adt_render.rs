//! Render ADT terrain with BLP textures, layer blending, shadows, and liquid
//! surfaces to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example adt_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--untextured] <root.adt>...
//!
//! Each input produces an oblique view and a north-up top-down view combined
//! side by side. Split Cataclysm+ ADT companions (`_tex0`, `_obj0`, ...) are
//! loaded automatically by `AdtSet`. Textures are resolved from the supplied
//! MPQ archives, including their stored mipmaps; missing textures fall back to
//! colors derived from their names.

use std::collections::HashMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use wow_adt::adt_set::AdtSet;
use wow_adt::api::RootAdt;
use wow_adt::chunks::mcnk::mclq::LiquidType;
use wow_adt::chunks::mh2o::VertexDataArray;
use wow_adt::McnkChunk;
use wow_blp::convert::blp_to_image;
use wow_blp::parser::parse_blp;
use wow_mpq::Archive;
use wow_wdt::chunks::MphdFlags;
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
            _ if arg.starts_with("--") => {
                return Err(format!("unknown option: {arg}").into());
            }
            _ => opts.inputs.push(PathBuf::from(arg)),
        }
    }
    if opts.inputs.is_empty() {
        return Err(
            "usage: adt_render [--out DIR] [--mpq ARCHIVE]... [--untextured] <root.adt>...".into(),
        );
    }
    if opts.width == 0 || opts.height == 0 {
        return Err("width and height must be nonzero".into());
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
    triangles: Vec<[u16; 3]>,
    layers: Vec<LayerMaterial>,
    /// Mip chain of the 64×64 RGBA combined alpha map; R/G/B hold layers 1/2/3.
    alpha_mips: Vec<MipLevel>,
    shadows: Option<Vec<u8>>,
    has_normals: bool,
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

fn detect_big_alpha(adt_path: &Path) -> bool {
    let Some(dir) = adt_path.parent() else {
        return false;
    };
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
    let Some(wdt_path) = candidates.first() else {
        return false;
    };
    let Ok(file) = File::open(wdt_path) else {
        return false;
    };
    let mut reader = WdtReader::new(BufReader::new(file), WowVersion::MoP);
    reader
        .read()
        .map(|wdt| {
            wdt.mphd.flags.contains(MphdFlags::ADT_HAS_BIG_ALPHA)
                || wdt.mphd.flags.contains(MphdFlags::ADT_HAS_HEIGHT_TEXTURING)
        })
        .unwrap_or(false)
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
        triangles,
        layers: materials,
        alpha_mips,
        shadows,
        has_normals,
    })
}

fn liquid_color(liquid_type: u16) -> ([u8; 3], f32) {
    match liquid_type {
        2 => ([45, 92, 150], 0.62),  // ocean
        3 => ([210, 92, 32], 0.78),  // magma/lava
        4 => ([86, 140, 54], 0.60),  // slime
        _ => ([62, 122, 186], 0.55), // water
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
                    let height = vertex
                        .map(|v| v.height)
                        .filter(|h| h.is_finite())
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
                let liquid_type = match liquid.liquid_type {
                    LiquidType::Water => 1,
                    LiquidType::Ocean => 2,
                    LiquidType::Magma => 3,
                    LiquidType::Slime => 4,
                };
                let (color, alpha) = liquid_color(liquid_type);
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
                let (color, alpha) = liquid_color(instance.liquid_type);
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

    fn project_raw(self, point: [f32; 3]) -> (f32, f32, f32) {
        let cy = self.yaw.cos();
        let sy = self.yaw.sin();
        let right = [cy, sy, 0.0];
        let v = [-sy, cy, 0.0];
        let sinp = self.pitch.sin();
        let cosp = self.pitch.cos();
        let up = [v[0] * sinp, v[1] * sinp, cosp];
        let to_camera = [-v[0] * cosp, -v[1] * cosp, sinp];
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

fn sample_alpha(mips: &[MipLevel], u: f32, v: f32, lod: f32) -> [f32; 3] {
    let sample = sample_chain(mips, u, v, lod);
    [sample[0] / 255.0, sample[1] / 255.0, sample[2] / 255.0]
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
                *channel = (*channel * 1.8).min(255.0);
            }
        }
        color
    };

    if layer_count == 1 {
        return sample_layer(0);
    }

    let alphas = sample_alpha(&mesh.alpha_mips, u, v, alpha_lod);
    let mut weights = [0.0_f32; 4];
    let a1 = alphas[0];
    let a2 = alphas[1];
    let a3 = alphas[2];
    weights[0] = (1.0 - (a1 + a2 + a3).min(1.0)).max(0.0);
    weights[1] = a1;
    weights[2] = a2;
    weights[3] = a3;

    // Optional MoP+ MTXP height blending using the _h.blp alpha channel.
    for (index, weight) in weights.iter_mut().enumerate().take(layer_count) {
        let layer = &mesh.layers[index];
        if let Some(height_texture) = layer
            .height_texture_id
            .and_then(|texture_id| textures.get(texture_id))
        {
            let u = u * layer.uv_scale + layer.uv_offset[0];
            let v = v * layer.uv_scale + layer.uv_offset[1];
            let sample = sample_texture(height_texture, u, v, lods[index]);
            let height = sample[3] / 255.0;
            *weight *= (height * layer.height_scale + layer.height_offset).max(0.0);
        }
    }

    // Client shader cutoff: strongly suppress layers much weaker than the
    // dominant layer, then normalize weights.
    let max_weight = weights
        .iter()
        .take(layer_count)
        .copied()
        .fold(0.0_f32, f32::max);
    for weight in weights.iter_mut().take(layer_count) {
        *weight *= 1.0 - (max_weight - *weight).clamp(0.0, 1.0);
    }

    let total: f32 = weights.iter().take(layer_count).sum();
    if total > 0.0 {
        for weight in weights.iter_mut().take(layer_count) {
            *weight /= total;
        }
    } else {
        weights[0] = 1.0;
    }

    let mut color = [0.0_f32; 3];
    for (index, weight) in weights.iter().copied().enumerate().take(layer_count) {
        if weight <= 0.0 {
            continue;
        }
        let layer_color = sample_layer(index);
        for channel in 0..3 {
            color[channel] += layer_color[channel] * weight;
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

fn render_view(
    chunks: &[ChunkMesh],
    water: &[WaterSurface],
    textures: &[Texture],
    camera: Camera,
    width: u32,
    height: u32,
) -> image::RgbImage {
    let mut image = image::RgbImage::from_pixel(width, height, image::Rgb([16, 18, 24]));
    let Some(view) = ViewTransform::new(camera, chunks, water, width, height) else {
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
                let mut color = sample_layers(mesh, textures, u, v, lods, alpha_lod);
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
                for channel in 0..3 {
                    color[channel] *= shade * shadow * vertex_color[channel];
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
    set.merge().map_err(Into::into)
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut loader = if options.untextured {
        None
    } else {
        Some(TextureLoader::new(&options.mpqs)?)
    };

    for path in &options.inputs {
        let root = load_terrain(path)?;
        let big_alpha = detect_big_alpha(path);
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
            let loaded_id = if options.untextured {
                None
            } else {
                loader.as_mut().and_then(|loader| loader.get(name))
            };
            if loaded_id.is_some() {
                loaded += 1;
            }
            let height_id = if uses_height && !options.untextured {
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

        let skip_untextured = root.mcnk_chunks.iter().any(|chunk| {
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
        let water = build_water_surfaces(&root, options.z_scale);
        let textures = loader
            .as_ref()
            .map(|loader| loader.textures.as_slice())
            .unwrap_or(&[]);

        let oblique_camera = Camera::from_degrees(options.yaw_deg, options.pitch_deg);
        // World X points north and Y points west. A yaw of -90 degrees maps
        // north up and west left in the top-down view.
        let top_camera = Camera::from_degrees(-90.0, 90.0);
        let oblique = render_view(
            &chunks,
            &water,
            textures,
            oblique_camera,
            options.width,
            options.height,
        );
        let top = render_view(
            &chunks,
            &water,
            textures,
            top_camera,
            options.height,
            options.height,
        );
        let combined = combine_side_by_side(&oblique, &top);
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| "terrain".to_string());
        let output = options.out_dir.join(format!("{stem}.png"));
        combined.save(&output)?;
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
    }
    Ok(())
}
