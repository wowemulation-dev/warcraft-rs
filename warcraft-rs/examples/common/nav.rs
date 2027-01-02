//! Shared collision extraction and Recast navmesh construction for ADT tiles.

use std::collections::HashMap;
use std::error::Error;
use std::io::Cursor;

use landmark::{
    CompactHeightfield, PolyMesh, PolyMeshDetail, RecastBuilder, RecastConfig, erode_walkable_area,
    median_filter_walkable_area,
};
use wow_adt::{PlacementTransform, RootAdt, TERRAIN_TILE_SIZE};
use wow_m2::{M2CollisionMesh, model_path_candidates, parse_m2};
use wow_mpq::Archive;
use wow_wmo::{ParsedWmo, WmoCollisionMesh, group_file_name, parse_wmo};

pub type CollisionMeshData = (Vec<[f32; 3]>, Vec<[u32; 3]>);

/// Character collision dimensions used to bake a Recast navmesh.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentProfile {
    /// Profile name used for output directories and diagnostics.
    pub name: String,
    /// Character collision radius in world units.
    pub radius: f32,
    /// Character collision height in world units.
    pub height: f32,
    /// Maximum step/climb height in world units.
    pub climb: f32,
    /// Maximum walkable slope in degrees.
    pub slope_degrees: f32,
}

impl AgentProfile {
    /// Build a custom profile.
    pub fn new(name: impl Into<String>, radius: f32, height: f32, climb: f32) -> Self {
        Self {
            name: name.into(),
            radius,
            height,
            climb,
            slope_degrees: 55.0,
        }
    }

    /// Human male collision box (`CreatureModelData.dbc` 1.12.1: width 0.6111, height 2.031).
    pub fn human() -> Self {
        Self::new("human", 0.305_555_6, 2.031, 1.6)
    }

    /// Built-in playable race profiles from 1.12.1 `CreatureModelData.dbc`,
    /// using the larger male/female collision box per race.
    pub fn builtin(name: &str) -> Option<Self> {
        let profile = match name.to_ascii_lowercase().as_str() {
            "human" => Self::new("human", 0.305_555_6, 2.031, 1.6),
            "orc" => Self::new("orc", 0.375, 2.361, 1.6),
            "dwarf" => Self::new("dwarf", 0.347_222_2, 1.667, 1.6),
            "nightelf" | "night_elf" => Self::new("nightelf", 0.388_888_9, 2.438, 1.6),
            "undead" | "scourge" => Self::new("undead", 0.347_222_2, 1.861, 1.6),
            "tauren" => Self::new("tauren", 0.347_222_2, 2.111, 1.6),
            "gnome" => Self::new("gnome", 0.347_222_2, 1.056, 1.6),
            "troll" => Self::new("troll", 0.347_222_2, 2.083, 1.6),
            _ => return None,
        };
        Some(profile)
    }

    /// Names of all built-in profiles.
    pub fn builtin_names() -> &'static [&'static str] {
        &[
            "human", "orc", "dwarf", "nightelf", "undead", "tauren", "gnome", "troll",
        ]
    }
}

/// Recast cell counts derived from an agent profile.
pub fn profile_cells(profile: &AgentProfile, cell_size: f32) -> (i32, i32, i32) {
    let cells = |value: f32| ((value / cell_size) - 1e-4).ceil().max(1.0) as i32;
    (
        cells(profile.radius),
        cells(profile.height),
        cells(profile.climb),
    )
}

fn agent_recast_config(
    min: [f32; 3],
    max: [f32; 3],
    cell_size: f32,
    profile: &AgentProfile,
) -> RecastConfig {
    let (radius, height, climb) = profile_cells(profile, cell_size);
    let mut config = RecastConfig::default();
    config.cs = cell_size;
    config.ch = cell_size;
    config.walkable_slope_angle = profile.slope_degrees;
    config.walkable_height = height;
    config.walkable_climb = climb;
    config.walkable_radius = radius;
    config.max_edge_len = (TERRAIN_TILE_SIZE / cell_size / 25.0).round() as i32 + 1;
    config.min_region_area = 3600;
    config.merge_region_area = 2500;
    config.max_simplification_error = 1.8;
    config.detail_sample_dist = 16.0;
    config.detail_sample_max_error = 1.0;
    config.max_vertices_per_polygon = 6;
    config.border_size = 0;
    config.calculate_grid_size(glam::Vec3::from_array(min), glam::Vec3::from_array(max));
    config
}

fn recast_mesh(triangles: &[CollisionTriangle]) -> (Vec<f32>, Vec<i32>, [f32; 3], [f32; 3]) {
    let mut vertices = Vec::with_capacity(triangles.len() * 9);
    let mut indices = Vec::with_capacity(triangles.len() * 3);
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for triangle in triangles {
        for point in triangle.points {
            let p = world_to_recast(point);
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
            indices.push((vertices.len() / 3) as i32);
            vertices.extend_from_slice(&p);
        }
    }
    (vertices, indices, min, max)
}

pub struct NavArchiveLoader {
    archives: Vec<Archive>,
}

impl NavArchiveLoader {
    pub fn new(paths: &[std::path::PathBuf]) -> Result<Self, Box<dyn Error>> {
        let mut archives = Vec::with_capacity(paths.len());
        for path in paths {
            archives
                .push(Archive::open(path).map_err(|error| format!("{}: {error}", path.display()))?);
        }
        Ok(Self { archives })
    }

    fn read_file(&mut self, name: &str) -> Option<Vec<u8>> {
        for archive in &mut self.archives {
            if let Ok(bytes) = archive.read_file(name) {
                return Some(bytes);
            }
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SlopeClass {
    Walkable,
    Steep,
    Wall,
}

pub struct CollisionTriangle {
    pub points: [[f32; 3]; 3],
    pub class: SlopeClass,
}

impl CollisionTriangle {
    pub fn from_points(points: [[f32; 3]; 3]) -> Option<Self> {
        let normal = face_normal(points[0], points[1], points[2])?;
        let class = if normal[2] >= 55.0_f32.to_radians().cos() {
            SlopeClass::Walkable
        } else if normal[2] >= 70.0_f32.to_radians().cos() {
            SlopeClass::Steep
        } else {
            SlopeClass::Wall
        };
        Some(Self { points, class })
    }
}

fn face_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> Option<[f32; 3]> {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if length < 1e-6 {
        return None;
    }
    Some([n[0] / length, n[1] / length, n[2] / length])
}

fn add_terrain(root: &RootAdt, out: &mut Vec<CollisionTriangle>) {
    for points in root.terrain_triangles() {
        if let Some(triangle) = CollisionTriangle::from_points(points) {
            out.push(triangle);
        }
    }
}

fn load_wmo_collision(
    name: &str,
    doodad_set: u16,
    loader: &mut NavArchiveLoader,
    wmo_cache: &mut HashMap<String, Option<CollisionMeshData>>,
    m2_cache: &mut HashMap<String, Option<M2CollisionMesh>>,
) -> Option<CollisionMeshData> {
    let key = format!("{}#{doodad_set}", name.to_ascii_lowercase());
    if let Some(cached) = wmo_cache.get(&key) {
        return cached.clone();
    }
    let result = load_wmo_collision_uncached(name, doodad_set, loader, m2_cache);
    wmo_cache.insert(key, result.clone());
    result
}

fn load_wmo_collision_uncached(
    name: &str,
    doodad_set: u16,
    loader: &mut NavArchiveLoader,
    m2_cache: &mut HashMap<String, Option<M2CollisionMesh>>,
) -> Option<CollisionMeshData> {
    let root_bytes = loader.read_file(name)?;
    let root = match parse_wmo(&mut Cursor::new(&root_bytes)).ok()? {
        ParsedWmo::Root(root) => root,
        ParsedWmo::Group(_) => return None,
    };
    let group_count = root.n_groups.max(root.group_info.len() as u32) as usize;
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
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
        let Some(mesh) = group.collision_mesh() else {
            continue;
        };
        let WmoCollisionMesh {
            vertices: group_vertices,
            triangles: group_triangles,
            ..
        } = mesh;
        let base = vertices.len() as u32;
        vertices.extend(group_vertices);
        triangles.extend(
            group_triangles
                .into_iter()
                .map(|[a, b, c]| [a + base, b + base, c + base]),
        );
    }

    // Include M2 doodads placed inside the WMO. The selected doodad set is
    // resolved by `wow-wmo`; when absent it falls back to all definitions.
    for doodad in root.doodad_placements_for_set(doodad_set) {
        let Some(mesh) = load_m2_collision(&doodad.name, loader, m2_cache) else {
            continue;
        };
        let base = vertices.len() as u32;
        for vertex in &mesh.vertices {
            vertices.push(doodad.transform_point(*vertex));
        }
        for [a, b, c] in mesh.triangles {
            // M2 bounding meshes need reversed winding to match WMO collisions.
            triangles.push([a + base, c + base, b + base]);
        }
    }

    if triangles.is_empty() {
        None
    } else {
        Some((vertices, triangles))
    }
}

fn load_m2_collision(
    name: &str,
    loader: &mut NavArchiveLoader,
    cache: &mut HashMap<String, Option<M2CollisionMesh>>,
) -> Option<M2CollisionMesh> {
    let key = name.to_ascii_lowercase();
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    let result = (|| {
        let mut bytes = None;
        for candidate in model_path_candidates(name) {
            if let Some(found) = loader.read_file(&candidate) {
                bytes = Some(found);
                break;
            }
        }
        let bytes = bytes?;
        let format = parse_m2(&mut Cursor::new(&bytes)).ok()?;
        format.model().collision_mesh()
    })();
    cache.insert(key, result.clone());
    result
}

fn add_wmo_collisions(
    root: &RootAdt,
    loader: &mut NavArchiveLoader,
    wmo_cache: &mut HashMap<String, Option<CollisionMeshData>>,
    m2_cache: &mut HashMap<String, Option<M2CollisionMesh>>,
    out: &mut Vec<CollisionTriangle>,
) {
    for placement in &root.wmo_placements {
        let Some(name) = root.wmo_name(placement.name_id) else {
            continue;
        };
        let transform = placement.placement_transform();
        let Some((vertices, triangles)) =
            load_wmo_collision(name, placement.doodad_set, loader, wmo_cache, m2_cache)
        else {
            continue;
        };
        for [a, b, c] in triangles {
            let Some(&va) = vertices.get(a as usize) else {
                continue;
            };
            let Some(&vb) = vertices.get(b as usize) else {
                continue;
            };
            let Some(&vc) = vertices.get(c as usize) else {
                continue;
            };
            let points = [
                transform.transform_point(va),
                transform.transform_point(vb),
                transform.transform_point(vc),
            ];
            if let Some(triangle) = CollisionTriangle::from_points(points) {
                out.push(triangle);
            }
        }
    }
}

fn add_m2_collisions(
    root: &RootAdt,
    loader: &mut NavArchiveLoader,
    m2_cache: &mut HashMap<String, Option<M2CollisionMesh>>,
    out: &mut Vec<CollisionTriangle>,
) {
    for placement in &root.doodad_placements {
        let Some(name) = root.model_name(placement.name_id) else {
            continue;
        };
        let transform = placement.placement_transform();
        let Some(mesh) = load_m2_collision(name, loader, m2_cache) else {
            continue;
        };
        for [a, b, c] in mesh.triangles {
            let Some(&va) = mesh.vertices.get(a as usize) else {
                continue;
            };
            let Some(&vb) = mesh.vertices.get(b as usize) else {
                continue;
            };
            let Some(&vc) = mesh.vertices.get(c as usize) else {
                continue;
            };
            let p0 = transform.transform_point(va);
            let p1 = transform.transform_point(vb);
            let p2 = transform.transform_point(vc);
            // M2 bounding meshes need reversed winding to match WMO collisions.
            if let Some(triangle) = CollisionTriangle::from_points([p0, p2, p1]) {
                out.push(triangle);
            }
        }
    }
}

/// Extract sorted collision triangles for an ADT tile.
pub fn extract_collision(root: &RootAdt, loader: &mut NavArchiveLoader) -> Vec<CollisionTriangle> {
    let mut triangles = Vec::new();
    let mut wmo_cache = HashMap::new();
    let mut m2_cache = HashMap::new();
    add_terrain(root, &mut triangles);
    add_wmo_collisions(root, loader, &mut wmo_cache, &mut m2_cache, &mut triangles);
    add_m2_collisions(root, loader, &mut m2_cache, &mut triangles);
    triangles
}

/// Extract collision triangles for a single placed WMO, such as a WMO-only
/// dungeon map's global WMO.
pub fn extract_wmo_collision(
    name: &str,
    doodad_set: u16,
    transform: PlacementTransform,
    loader: &mut NavArchiveLoader,
) -> Vec<CollisionTriangle> {
    let mut wmo_cache = HashMap::new();
    let mut m2_cache = HashMap::new();
    let Some((vertices, triangles)) =
        load_wmo_collision(name, doodad_set, loader, &mut wmo_cache, &mut m2_cache)
    else {
        return Vec::new();
    };
    let mut output = Vec::with_capacity(triangles.len());
    for [a, b, c] in triangles {
        let Some(&va) = vertices.get(a as usize) else {
            continue;
        };
        let Some(&vb) = vertices.get(b as usize) else {
            continue;
        };
        let Some(&vc) = vertices.get(c as usize) else {
            continue;
        };
        let points = [
            transform.transform_point(va),
            transform.transform_point(vb),
            transform.transform_point(vc),
        ];
        if let Some(triangle) = CollisionTriangle::from_points(points) {
            output.push(triangle);
        }
    }
    output
}

pub fn world_to_recast(point: [f32; 3]) -> [f32; 3] {
    [point[0], point[2], -point[1]]
}

pub fn recast_to_world(point: [f32; 3]) -> [f32; 3] {
    [point[0], -point[2], point[1]]
}

pub fn build_navmesh(
    triangles: &[CollisionTriangle],
    cell_size: f32,
    profile: &AgentProfile,
) -> Result<(PolyMesh, PolyMeshDetail), Box<dyn Error>> {
    let (vertices, indices, min, max) = recast_mesh(triangles);
    let config = agent_recast_config(min, max, cell_size, profile);
    let (poly_mesh, detail_mesh) = RecastBuilder::new(config).build_mesh(&vertices, &indices)?;
    Ok((poly_mesh, detail_mesh))
}

fn agent_walkable_at(chf: &CompactHeightfield, point: [f32; 3]) -> bool {
    let bmin = chf.bmin();
    let cs = chf.cs();
    let ch = chf.ch();
    let x = ((point[0] - bmin.x) / cs).floor() as i32;
    let z = ((point[2] - bmin.z) / cs).floor() as i32;
    if x < 0 || z < 0 || x >= chf.width() || z >= chf.height() {
        return false;
    }
    let cell_index = (z * chf.width() + x) as usize;
    let Some(cell) = chf.cells().get(cell_index) else {
        return false;
    };
    let Some(first) = cell.index else {
        return false;
    };
    let tolerance = ch * 2.0 + 0.05;
    for offset in 0..cell.count {
        let index = first + offset;
        let Some(span) = chf.spans().get(index) else {
            continue;
        };
        if chf.areas().get(index).copied().unwrap_or(0) == 0 {
            continue;
        }
        let surface_y = bmin.y + (span.y as f32 + 1.0) * ch;
        if (surface_y - point[1]).abs() <= tolerance {
            return true;
        }
    }
    false
}

/// Classify collision triangles by the post-erosion Recast walkability mask
/// for the supplied agent profile.
pub fn classify_agent_walkable(
    triangles: &[CollisionTriangle],
    cell_size: f32,
    profile: &AgentProfile,
) -> Result<Vec<bool>, Box<dyn Error>> {
    let (vertices, indices, min, max) = recast_mesh(triangles);
    let config = agent_recast_config(min, max, cell_size, profile);
    let builder = RecastBuilder::new(config.clone());
    let heightfield = builder.build_heightfield(&vertices, &indices)?;
    let mut chf = CompactHeightfield::build_from_heightfield(
        &heightfield,
        config.walkable_height,
        config.walkable_climb,
    )?;
    erode_walkable_area(&mut chf, config.walkable_radius)?;
    median_filter_walkable_area(&mut chf)?;

    let mut mask = Vec::with_capacity(triangles.len());
    for triangle in triangles {
        let [a, b, c] = triangle.points;
        let centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        let samples = [
            centroid,
            [
                (centroid[0] + a[0]) * 0.5,
                (centroid[1] + a[1]) * 0.5,
                (centroid[2] + a[2]) * 0.5,
            ],
            [
                (centroid[0] + b[0]) * 0.5,
                (centroid[1] + b[1]) * 0.5,
                (centroid[2] + b[2]) * 0.5,
            ],
            [
                (centroid[0] + c[0]) * 0.5,
                (centroid[1] + c[1]) * 0.5,
                (centroid[2] + c[2]) * 0.5,
            ],
        ];
        let walkable_samples = samples
            .into_iter()
            .filter(|point| agent_walkable_at(&chf, world_to_recast(*point)))
            .count();
        mask.push(walkable_samples >= 2);
    }
    Ok(mask)
}
