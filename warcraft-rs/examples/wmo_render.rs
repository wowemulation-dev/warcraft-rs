//! Render textured WMO geometry to PNG for visual inspection.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wmo_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] [--time SECONDS] \
//!     [--size N] [--doodad-set N] [--no-doodads] [--debug-markers] \
//!     [--top-only] <root-or-group.wmo> [group.wmo...]
//!
//! When a root WMO is supplied, sibling group files named
//! `<root-stem>_NNN.wmo` in the same directory are discovered automatically.
//! Materials (all pre-6.x WMO shader combinations, blend modes, flags,
//! diffuse/emissive/SIDN colors, and clamp modes), vertex colors, MOLR lights,
//! MFOG fog, MLIQ liquids, internal MODD/MODN doodads, and portal/visible-block
//! metadata are resolved through the `wow-wmo` and `wow-m2` crates.

#[path = "common/mod.rs"]
mod common;

use std::collections::{BTreeSet, HashMap};
use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::m2_scene::{ModelTransform, append_m2_instance, load_m2_template};
use common::textured::{
    DebugMarker, DebugSegment, LiquidKind, MeshBatch, MeshLayer, MeshLiquid, MeshVertex,
    RenderMode, TexturedMesh, Texture, TextureSource, WmoFogLighting, WmoLighting, load_texture,
    render_textured_two_views, render_textured_view_with_mode, texture_source,
};
use wow_cdbc::{LiquidTypeRecord, LiquidTypeTable, MAX_LIQUID_ANIMATION_FRAMES};
use wow_m2::effects::{BlendOp, TextureMapping, UvTransform};
use wow_wmo::group_parser::WmoGroup;
use wow_wmo::{ParsedWmo, group_file_name, group_index_from_file_name, parse_wmo};

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    assets_root: Option<PathBuf>,
    texture_file_data_ids: HashMap<u32, String>,
    time: f32,
    size: u32,
    doodad_set: u16,
    no_doodads: bool,
    debug_markers: bool,
    top_only: bool,
    mesh_only: bool,
    albedo_only: bool,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        assets_root: None,
        texture_file_data_ids: HashMap::new(),
        time: 0.0,
        size: 512,
        doodad_set: 0,
        no_doodads: false,
        debug_markers: false,
        top_only: false,
        mesh_only: false,
        albedo_only: false,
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
            "--texture-fdid" => {
                let raw = args.next().ok_or("--texture-fdid requires FDID=PATH")?;
                let (fdid, path) = raw
                    .split_once('=')
                    .ok_or("--texture-fdid expects FDID=PATH")?;
                options.texture_file_data_ids.insert(
                    fdid.parse()
                        .map_err(|_| "--texture-fdid FDID must be a u32")?,
                    path.to_string(),
                );
            }
            "--time" => {
                options.time = args.next().ok_or("--time requires a value")?.parse()?;
            }
            "--size" => {
                options.size = args.next().ok_or("--size requires a value")?.parse()?;
            }
            "--doodad-set" => {
                options.doodad_set = args
                    .next()
                    .ok_or("--doodad-set requires a value")?
                    .parse()?;
            }
            "--no-doodads" => options.no_doodads = true,
            "--debug-markers" => options.debug_markers = true,
            "--top-only" => options.top_only = true,
            "--mesh-only" => options.mesh_only = true,
            "--albedo-only" => options.albedo_only = true,
            other => options.inputs.push(PathBuf::from(other)),
        }
    }
    if options.inputs.is_empty() {
        return Err(
            "usage: wmo_render [--out DIR] [--mpq ARCHIVE]... [--assets-root DIR] \
             [--time SECONDS] [--size N] [--doodad-set N] [--no-doodads] \
             [--debug-markers] [--top-only] [--mesh-only] [--albedo-only] \
             [--texture-fdid FDID=PATH]... <root-or-group.wmo> [group.wmo...]"
                .into(),
        );
    }
    if options.size == 0 {
        return Err("--size must be nonzero".into());
    }
    if options.mesh_only && options.albedo_only {
        return Err("--mesh-only cannot be combined with --albedo-only".into());
    }
    if (options.mesh_only || options.albedo_only) && !options.top_only {
        return Err("--mesh-only and --albedo-only require --top-only".into());
    }
    Ok(options)
}

fn sibling_groups(root: &Path) -> Vec<PathBuf> {
    let Some(directory) = root.parent() else {
        return Vec::new();
    };
    let Some(root_name) = root.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    let mut groups: Vec<PathBuf> = fs::read_dir(directory)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| group_index_from_file_name(root_name, name).is_some())
        })
        .collect();
    groups.sort();
    groups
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

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn wmo_shader_textures(shader: u32) -> usize {
    match shader {
        3 | 5 | 6 | 8 | 9 | 13 | 15 | 18 | 19 | 20 => 2,
        7 | 11 | 12 | 17 => 3,
        _ => 1,
    }
}

fn specular_suffix(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if let Some(stem) = name
        .strip_suffix(".blp")
        .or_else(|| name.strip_suffix(".BLP"))
    {
        if lower.ends_with("_s.blp") {
            name.to_string()
        } else {
            format!("{stem}_s.blp")
        }
    } else {
        name.to_string()
    }
}

fn layer_for(
    source: &mut TextureSource,
    name: Option<&str>,
    index: usize,
    mapping: TextureMapping,
    uv_transform: UvTransform,
    flags: u32,
    white_fallback: bool,
) -> Option<MeshLayer> {
    let name = name?;
    let (texture, mut fallback) = load_texture(source, name, index);
    if white_fallback && texture.is_none() {
        fallback = [255, 255, 255];
    }
    let mut layer = MeshLayer::new(texture, fallback, mapping, uv_transform);
    layer.clamp_s = flags & 0x20 != 0;
    layer.clamp_t = flags & 0x40 != 0;
    Some(layer)
}

fn build_group_fog(
    root: &wow_wmo::root_parser::WmoRoot,
    group: &WmoGroup,
) -> Option<WmoFogLighting> {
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
}

#[allow(clippy::too_many_arguments)]
fn build_material_batch(
    root: &wow_wmo::root_parser::WmoRoot,
    group: &WmoGroup,
    group_fog: Option<WmoFogLighting>,
    ambient: [f32; 3],
    source: &mut TextureSource,
    triangles: Vec<[u32; 3]>,
    material_id: usize,
    time_ms: f64,
    texture_file_data_ids: &HashMap<u32, String>,
    white_fallback: bool,
) -> Option<MeshBatch> {
    if triangles.is_empty() {
        return None;
    }
    let resolved = root.resolve_material(material_id, time_ms);
    let material = resolved.as_ref();
    let blend = material
        .and_then(|material| BlendOp::from_egx_index(material.blend_mode.egx_index()))
        .unwrap_or(BlendOp::Opaque);
    let shader = material.map_or(0, |material| material.shader);
    let texture_count = wmo_shader_textures(shader);
    let mut layers = Vec::new();
    let resolve_fdid = |id: u32| texture_file_data_ids.get(&id).cloned();
    let first_name = material.and_then(|m| {
        m.texture_name.clone().or_else(|| {
            m.layers
                .first()
                .and_then(|layer| layer.texture_file_data_id)
                .and_then(resolve_fdid)
        })
    });
    let texture_name = first_name.as_deref();
    if shader == 8 && texture_name.is_some() {
        // Shader 8's second texture is the terrain specular map.
    }
    if let Some(layer) = layer_for(
        source,
        texture_name,
        material_id,
        TextureMapping::Uv0,
        UvTransform {
            translation: material.map_or([0.0; 2], |m| m.uv_offsets[0]),
            ..UvTransform::identity()
        },
        material.map_or(0, |m| m.flags),
        white_fallback,
    ) {
        layers.push(layer);
    }
    if texture_count >= 2 {
        let second_name = material.and_then(|m| {
            m.texture2_name.clone().or_else(|| {
                m.layers
                    .get(1)
                    .and_then(|layer| layer.texture_file_data_id)
                    .and_then(resolve_fdid)
            })
        });
        let second_name = if shader == 8 {
            second_name.map(|name| {
                let specular = specular_suffix(&name);
                if source.has_file(&specular) {
                    specular
                } else {
                    name
                }
            })
        } else {
            second_name
        };
        let mapping = if matches!(shader, 3 | 5 | 11 | 12 | 17) {
            TextureMapping::EnvironmentMap
        } else {
            TextureMapping::Uv0
        };
        if let Some(layer) = layer_for(
            source,
            second_name.as_deref(),
            material_id,
            mapping,
            UvTransform {
                translation: material.map_or([0.0; 2], |m| m.uv_offsets[1]),
                ..UvTransform::identity()
            },
            material.map_or(0, |m| m.flags),
            white_fallback,
        ) {
            layers.push(layer);
        }
    }
    if texture_count >= 3 {
        let third_name = material.and_then(|m| {
            m.texture3_name.clone().or_else(|| {
                m.layers
                    .get(2)
                    .and_then(|layer| layer.texture_file_data_id)
                    .and_then(resolve_fdid)
            })
        });
        let third_name = third_name.as_deref();
        let mapping = if shader == 7 {
            TextureMapping::EnvironmentMap
        } else {
            TextureMapping::Uv0
        };
        if let Some(layer) = layer_for(
            source,
            third_name,
            material_id,
            mapping,
            UvTransform::identity(),
            material.map_or(0, |m| m.flags),
            white_fallback,
        ) {
            layers.push(layer);
        }
    }
    let diffuse = material.map_or([1.0; 4], |m| m.diffuse_color);
    let emissive = material.map_or([0.0; 4], |m| m.emissive_color);
    let sidn = material.map_or([0.0; 3], |m| {
        [
            m.sidn_color[0] * m.sidn_color[3],
            m.sidn_color[1] * m.sidn_color[3],
            m.sidn_color[2] * m.sidn_color[3],
        ]
    });
    let exterior = group.is_exterior();
    let exterior_lit = group.uses_exterior_lighting() || exterior;
    let indoor = group.is_indoor();
    let flags = material.map_or(0, |m| m.flags);
    let mut batch = MeshBatch::plain(triangles, layers, blend);
    batch.unlit = material.is_some_and(|m| m.unlit);
    batch.two_sided = material.is_some_and(|m| m.two_sided);
    batch.color = [diffuse[0], diffuse[1], diffuse[2]];
    batch.alpha = diffuse[3];
    batch.emissive = [
        emissive[0] * emissive[3],
        emissive[1] * emissive[3],
        emissive[2] * emissive[3],
    ];
    batch.shader_id = shader as u16;
    batch.wmo_shader = Some(shader as u16);
    batch.wmo_lighting = Some(WmoLighting {
        ambient,
        exterior,
        exterior_lit: exterior_lit || flags & 0x08 != 0,
        indoor,
        window_light: flags & 0x10 != 0,
        sidn,
        fog: group_fog,
        unfogged: flags & 0x02 != 0,
    });
    Some(batch)
}

struct LiquidLibrary {
    table: Option<LiquidTypeTable>,
}

impl LiquidLibrary {
    fn new(source: &mut TextureSource) -> Self {
        let table = source
            .read_file("DBFilesClient\\LiquidType.dbc")
            .and_then(|bytes| LiquidTypeTable::parse_bytes(&bytes).ok());
        Self { table }
    }

    fn material(&self, id: u32) -> (LiquidKind, Option<&LiquidTypeRecord>) {
        let record = self.table.as_ref().and_then(|table| table.get(id));
        let kind = record
            .map(|record| liquid_kind_from_dbc(record.liquid_type))
            .unwrap_or_else(|| wmo_liquid_kind(id));
        (kind, record)
    }
}

fn liquid_kind_from_dbc(kind: u8) -> LiquidKind {
    match kind {
        1 => LiquidKind::Ocean,
        2 => LiquidKind::Magma,
        3 => LiquidKind::Slime,
        _ => LiquidKind::Water,
    }
}

fn wmo_liquid_kind(id: u32) -> LiquidKind {
    match id {
        14 | 6 | 10 => LiquidKind::Ocean,
        15 | 19 | 7 | 11 | 3 | 121 | 141 => LiquidKind::Magma,
        20 | 8 | 12 => LiquidKind::Slime,
        _ => LiquidKind::Water,
    }
}

fn liquid_style(kind: LiquidKind) -> ([u8; 3], [u8; 3], f32) {
    match kind {
        LiquidKind::Ocean => ([45, 92, 150], [31, 64, 108], 0.62),
        LiquidKind::Magma => ([210, 92, 32], [128, 40, 12], 0.78),
        LiquidKind::Slime => ([86, 140, 54], [60, 105, 38], 0.60),
        LiquidKind::Water => ([62, 122, 186], [43, 87, 137], 0.55),
    }
}

fn fallback_liquid_texture(kind: LiquidKind) -> &'static str {
    match kind {
        LiquidKind::Ocean => "Environments\\Ocean\\OceanSkin.blp",
        LiquidKind::Magma => "Dungeons\\Textures\\LAVA\\MM_MOLTEN_01.blp",
        LiquidKind::Slime => "Dungeons\\Textures\\LAVA\\JLO_UNDEADZIGG_SLIME.blp",
        LiquidKind::Water => "Tileset\\Generic\\WaterBlue.blp",
    }
}

fn liquid_shader_params(
    record: Option<&LiquidTypeRecord>,
    kind: LiquidKind,
) -> (f32, f32, [f32; 2]) {
    let Some(record) = record else {
        return (1.0, 0.0, [0.0, 0.0]);
    };
    let first = record.floats[0];
    let second = record.floats[1];
    match kind {
        LiquidKind::Magma | LiquidKind::Slime => (1.0, 0.0, [first, second]),
        LiquidKind::Water | LiquidKind::Ocean => {
            let scale = if first > 0.0 { first } else { 1.0 };
            (scale, second, [0.0, 0.0])
        }
    }
}

fn build_group_liquids(
    root: &wow_wmo::root_parser::WmoRoot,
    group: &WmoGroup,
    library: &LiquidLibrary,
    source: &mut TextureSource,
    time: f32,
) -> Vec<MeshLiquid> {
    let Some(liquid_type_id) = group.liquid_type_id(root.flags) else {
        return Vec::new();
    };
    let (kind, record) = library.material(liquid_type_id);
    let mut frame_paths = record
        .map(|record| {
            record.expand_primary_frames(MAX_LIQUID_ANIMATION_FRAMES, |path| source.has_file(path))
        })
        .unwrap_or_default();
    let overlay_texture = matches!(kind, LiquidKind::Water | LiquidKind::Ocean);
    if frame_paths.is_empty() && record.and_then(|r| r.primary_texture()).is_none() {
        let fallback = fallback_liquid_texture(kind);
        if source.has_file(fallback) {
            frame_paths.push(fallback.to_string());
        }
    }
    let frame_index = if frame_paths.is_empty() {
        0
    } else {
        ((time.max(0.0) * 16.0) as usize) % frame_paths.len()
    };
    let texture: Option<Rc<Texture>> = frame_paths
        .get(frame_index)
        .and_then(|path| source.load(path));
    let (uv_scale, uv_rotation_deg, uv_scroll) = liquid_shader_params(record, kind);
    let (color, deep_color, alpha) = liquid_style(kind);
    let uv_offset = [-uv_scroll[0] * time, uv_scroll[1] * time];
    let magma_like = matches!(kind, LiquidKind::Magma | LiquidKind::Slime);

    if let Some(surface) = group.liquid_surface() {
        let mesh = surface.height_mesh();
        if mesh.triangles.is_empty() {
            return Vec::new();
        }
        let x_verts = surface.header.x_verts.max(1) as usize;
        let mut uvs = Vec::with_capacity(mesh.vertices.len());
        let mut depths = Vec::with_capacity(mesh.vertices.len());
        for index in 0..mesh.vertices.len() {
            if let Some(vertex) = liquid_vertex(&surface.vertices, index) {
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
        vec![MeshLiquid {
            positions: mesh.vertices,
            uvs,
            depths,
            triangles: mesh.triangles,
            texture,
            liquid_type: kind,
            overlay_texture,
            uv_scale,
            uv_rotation_deg,
            uv_offset,
            color,
            deep_color,
            alpha,
            affects_bounds: false,
        }]
    } else if group.has_liquid() && group.bounding_box.len() >= 6 {
        let b = &group.bounding_box;
        let z = b[5];
        let positions = vec![
            [b[0], b[1], z],
            [b[3], b[1], z],
            [b[3], b[4], z],
            [b[0], b[4], z],
        ];
        let uvs = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let depths = vec![0.5; 4];
        vec![MeshLiquid {
            positions,
            uvs,
            depths,
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            texture,
            liquid_type: kind,
            overlay_texture,
            uv_scale,
            uv_rotation_deg,
            uv_offset,
            color,
            deep_color,
            alpha,
            affects_bounds: false,
        }]
    } else {
        Vec::new()
    }
}

fn liquid_vertex(vertices: &[wow_wmo::MliqVertex], index: usize) -> Option<wow_wmo::MliqVertex> {
    vertices.get(index).copied()
}

fn append_group_debug(
    root: &wow_wmo::root_parser::WmoRoot,
    markers: &mut Vec<DebugMarker>,
    segments: &mut Vec<DebugSegment>,
) {
    for portal in &root.portals {
        let start = portal.start_vertex as usize;
        let count = portal.n_vertices as usize;
        let Some(portal_vertices) = root.portal_vertices.get(start..start + count) else {
            continue;
        };
        for index in 0..portal_vertices.len() {
            let a = &portal_vertices[index];
            let b = &portal_vertices[(index + 1) % portal_vertices.len()];
            segments.push(DebugSegment {
                start: [a.x, a.y, a.z],
                end: [b.x, b.y, b.z],
                color: [255, 80, 255],
            });
        }
        if let Some(first) = portal_vertices.first() {
            segments.push(DebugSegment {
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
            segments.push(DebugSegment {
                start: [a.x, a.y, a.z],
                end: [b.x, b.y, b.z],
                color: [0, 255, 255],
            });
        }
    }
    for light in &root.lights {
        markers.push(DebugMarker {
            position: light.position,
            color: [255, 230, 40],
            size: 3.0,
        });
    }
    for fog in &root.fogs {
        markers.push(DebugMarker {
            position: fog.position,
            color: [0, 220, 200],
            size: 4.0,
        });
    }
}

fn build_group_mesh(
    root: &wow_wmo::root_parser::WmoRoot,
    group: &WmoGroup,
    mesh: &mut TexturedMesh,
    source: &mut TextureSource,
    time_ms: f64,
    options: &Options,
) -> Result<usize, Box<dyn Error>> {
    let ambient = {
        let root_ambient = root.ambient_color_rgba();
        [root_ambient[0], root_ambient[1], root_ambient[2]]
    };
    let group_fog = build_group_fog(root, group);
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
        let mut color = group
            .vertex_colors
            .get(index)
            .map_or([1.0, 1.0, 1.0, 1.0], |color| {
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
        mesh.vertices.push(MeshVertex {
            position: vertex_position,
            normal,
            uv,
            uv2: None,
            color,
            billboard: None,
        });
    }

    let triangle_indices = &group.vertex_indices;
    let mut add_batch = |start: usize, count: usize, material_id: usize| -> Option<MeshBatch> {
        if start + count > triangle_indices.len() || count < 3 {
            return None;
        }
        let mut triangles = Vec::new();
        for chunk in triangle_indices[start..start + count].as_chunks::<3>().0 {
            let a = base + chunk[0] as u32;
            let b = base + chunk[1] as u32;
            let c = base + chunk[2] as u32;
            triangles.push([a, b, c]);
        }
        if triangles.is_empty() {
            return None;
        }
        build_material_batch(
            root,
            group,
            group_fog,
            ambient,
            source,
            triangles,
            material_id,
            time_ms,
            &options.texture_file_data_ids,
            options.albedo_only,
        )
    };

    if group.render_batches.is_empty() {
        if let Some(batch) = add_batch(0, group.vertex_indices.len(), 0) {
            mesh.batches.push(batch);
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
            if let Some(material_batch) = add_batch(start, count, material_id) {
                mesh.batches.push(material_batch);
            }
        }
    }

    if options.debug_markers {
        for &light_index in &group.light_refs {
            if let Some(light) = root.lights.get(light_index as usize) {
                let _ = light;
            }
        }
    }

    Ok(group.vertex_positions.len())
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
        // A root path may point into an archive-style filename whose sibling
        // group files are not on disk. Try the archive-backed loader by name.
        let root_name = options.inputs[0].to_string_lossy().to_string();
        let group_count = root.n_groups.max(root.group_info.len() as u32) as usize;
        for group_index in 0..group_count {
            let Some(group_name) = group_file_name(&root_name, group_index) else {
                break;
            };
            let Some(bytes) = textures.read_file(&group_name) else {
                continue;
            };
            if let ParsedWmo::Group(group) = parse_wmo(&mut Cursor::new(&bytes))? {
                parsed_groups.push(group);
            }
        }
    }
    if parsed_groups.is_empty() {
        return Err("no WMO group files were rendered".into());
    }

    let liquid_library = LiquidLibrary::new(&mut textures);
    let mut mesh = TexturedMesh::default();
    let mut rendered_groups = 0usize;
    for group in &parsed_groups {
        build_group_mesh(&root, group, &mut mesh, &mut textures, time_ms, &options)?;
        rendered_groups += 1;
        mesh.liquids.extend(build_group_liquids(
            &root,
            group,
            &liquid_library,
            &mut textures,
            options.time,
        ));
    }
    let mut doodad_templates: HashMap<String, Option<common::m2_scene::M2Template>> =
        HashMap::new();
    let mut doodad_instances = 0usize;
    if !options.no_doodads {
        for doodad in root.doodad_placements_for_set(options.doodad_set) {
            let key = doodad.name.to_ascii_lowercase();
            if !doodad_templates.contains_key(&key) {
                let template = load_m2_template(
                    &doodad.name,
                    &mut textures,
                    time_ms,
                    0,
                    options.debug_markers,
                    0,
                );
                doodad_templates.insert(key.clone(), template);
            }
            if let Some(Some(template)) = doodad_templates.get(&key) {
                let transform =
                    ModelTransform::new(doodad.position, doodad.orientation, doodad.scale);
                let color = [
                    f32::from(doodad.color[2]) / 255.0,
                    f32::from(doodad.color[1]) / 255.0,
                    f32::from(doodad.color[0]) / 255.0,
                    f32::from(doodad.color[3]) / 255.0,
                ];
                append_m2_instance(template, transform, color, &mut mesh);
                doodad_instances += 1;
            }
        }
    }
    if options.debug_markers {
        append_group_debug(&root, &mut mesh.debug_markers, &mut mesh.debug_segments);
    }
    if mesh.vertices.is_empty() || mesh.batches.is_empty() && mesh.liquids.is_empty() {
        return Err("WMO contains no renderable batches".into());
    }
    let image = if options.top_only {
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
                vertical: (1, 1.0),
                depth: (2, 1.0),
            },
            options.size,
            options.size,
            mode,
        )
    } else {
        render_textured_two_views(&mesh, options.size, options.size)
    };
    let name = options.inputs[0]
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "wmo".to_string());
    let output = options.out_dir.join(format!("{name}.png"));
    image.save(&output)?;
    let triangles: usize = mesh.batches.iter().map(|batch| batch.triangles.len()).sum();
    println!(
        "rendered {} groups, {} vertices, {} triangles, {} batches, {} doodads, {} liquids -> {}",
        rendered_groups,
        mesh.vertices.len(),
        triangles,
        mesh.batches.len(),
        doodad_instances,
        mesh.liquids.len(),
        output.display()
    );
    Ok(())
}
