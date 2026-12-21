//! Shared collision extraction and Recast navmesh construction for ADT tiles.

use std::collections::HashMap;
use std::error::Error;
use std::io::Cursor;

use landmark::{PolyMesh, PolyMeshDetail, RecastBuilder, RecastConfig};
use wow_adt::api::RootAdt;
use wow_m2::{M2CollisionMesh, parse_m2};
use wow_mpq::Archive;
use wow_wmo::{ParsedWmo, WmoCollisionMesh, parse_wmo};

pub const TERRAIN_TILE_SIZE: f32 = 533.333_3;
pub const CHUNK_SIZE: f32 = TERRAIN_TILE_SIZE / 16.0;
pub const GRID_STEP: f32 = CHUNK_SIZE / 16.0;
pub const ZEROPOINT: f32 = 17066.666;

pub type CollisionMeshData = (Vec<[f32; 3]>, Vec<[u32; 3]>);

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

/// Convert a raw model vertex to ADT world coordinates (x north, y west, z up).
fn transform_point(position: [f32; 3], rotation: [f32; 3], scale: f32, raw: [f32; 3]) -> [f32; 3] {
    let v = [raw[0] * scale, raw[2] * scale, -raw[1] * scale];
    let r = rotate_euler_yzx(v, rotation);
    let file = [r[0] + position[0], r[1] + position[1], r[2] + position[2]];
    [ZEROPOINT - file[2], ZEROPOINT - file[0], file[1]]
}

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
            normalized,
        ]
    } else if lower.ends_with(".m2") {
        vec![normalized.clone(), format!("{}.mdx", &normalized)]
    } else {
        vec![normalized]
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

fn add_terrain(root: &RootAdt, out: &mut Vec<CollisionTriangle>) {
    for chunk in &root.mcnk_chunks {
        let Some(heights) = &chunk.heights else {
            continue;
        };
        if heights.heights.len() != 145 {
            continue;
        }
        let pos = chunk.header.position;
        let mut grid = [[u16::MAX; 17]; 17];
        let mut positions = Vec::with_capacity(145);
        let mut height_index = 0usize;
        for (ly, row) in grid.iter_mut().enumerate() {
            let xs: Vec<usize> = if ly % 2 == 0 {
                (0..=16).step_by(2).collect()
            } else {
                (1..=15).step_by(2).collect()
            };
            for lx in xs {
                let height = heights.heights.get(height_index).copied().unwrap_or(0.0);
                height_index += 1;
                let x = pos[0] - ly as f32 * GRID_STEP;
                let y = pos[1] - lx as f32 * GRID_STEP;
                let z = pos[2] + if height.is_finite() { height } else { 0.0 };
                row[lx] = positions.len() as u16;
                positions.push([x, y, z]);
            }
        }
        let high_res_holes = chunk.header.flags.high_res_holes();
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
                let p = |i: u16| positions[i as usize];
                // Reverse the visual renderer's winding so terrain faces +Z.
                for indices in [
                    [tl, center, tr],
                    [tr, center, br],
                    [br, center, bl],
                    [bl, center, tl],
                ] {
                    if let Some(triangle) = CollisionTriangle::from_points([
                        p(indices[0]),
                        p(indices[1]),
                        p(indices[2]),
                    ]) {
                        out.push(triangle);
                    }
                }
            }
        }
    }
}

fn load_wmo_collision(
    name: &str,
    loader: &mut NavArchiveLoader,
    cache: &mut HashMap<String, Option<CollisionMeshData>>,
) -> Option<CollisionMeshData> {
    let key = name.to_ascii_lowercase();
    if let Some(cached) = cache.get(&key) {
        return cached.clone();
    }
    let result = load_wmo_collision_uncached(name, loader);
    cache.insert(key, result.clone());
    result
}

fn load_wmo_collision_uncached(
    name: &str,
    loader: &mut NavArchiveLoader,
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
        let Some(mesh) = group.collision_mesh() else {
            continue;
        };
        let WmoCollisionMesh {
            vertices: group_vertices,
            triangles: group_triangles,
        } = mesh;
        let base = vertices.len() as u32;
        vertices.extend(group_vertices);
        triangles.extend(
            group_triangles
                .into_iter()
                .map(|[a, b, c]| [a + base, b + base, c + base]),
        );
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
        for candidate in model_file_candidates(name) {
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
    out: &mut Vec<CollisionTriangle>,
) {
    let mut cache = HashMap::new();
    for placement in &root.wmo_placements {
        let Some(name) = resolve_adt_name(&root.wmos, &root.wmo_indices, placement.name_id) else {
            continue;
        };
        let scale = if placement.scale == 0 {
            1.0
        } else {
            placement.get_scale()
        };
        let Some((vertices, triangles)) = load_wmo_collision(name, loader, &mut cache) else {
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
                transform_point(placement.position, placement.rotation, scale, va),
                transform_point(placement.position, placement.rotation, scale, vb),
                transform_point(placement.position, placement.rotation, scale, vc),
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
    out: &mut Vec<CollisionTriangle>,
) {
    let mut cache = HashMap::new();
    for placement in &root.doodad_placements {
        let Some(name) = resolve_adt_name(&root.models, &root.model_indices, placement.name_id)
        else {
            continue;
        };
        let scale = if placement.scale == 0 {
            1.0
        } else {
            placement.get_scale()
        };
        let Some(mesh) = load_m2_collision(name, loader, &mut cache) else {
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
            let p0 = transform_point(placement.position, placement.rotation, scale, va);
            let p1 = transform_point(placement.position, placement.rotation, scale, vb);
            let p2 = transform_point(placement.position, placement.rotation, scale, vc);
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
    add_terrain(root, &mut triangles);
    add_wmo_collisions(root, loader, &mut triangles);
    add_m2_collisions(root, loader, &mut triangles);
    triangles
}

/// Extract collision triangles for a single placed WMO, such as a WMO-only
/// dungeon map's global WMO.
pub fn extract_wmo_collision(
    name: &str,
    position: [f32; 3],
    rotation: [f32; 3],
    scale: f32,
    loader: &mut NavArchiveLoader,
) -> Vec<CollisionTriangle> {
    let mut cache = HashMap::new();
    let Some((vertices, triangles)) = load_wmo_collision(name, loader, &mut cache) else {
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
            transform_point(position, rotation, scale, va),
            transform_point(position, rotation, scale, vb),
            transform_point(position, rotation, scale, vc),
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
) -> Result<(PolyMesh, PolyMeshDetail), Box<dyn Error>> {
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
    let cell_height = cell_size;
    let scale = cell_size / 0.533_333_3;
    let mut config = RecastConfig::default();
    config.cs = cell_size;
    config.ch = cell_height;
    config.walkable_slope_angle = 55.0;
    config.walkable_height = (3.0 * scale).round().max(1.0) as i32;
    config.walkable_climb = (3.0 * scale).round().max(1.0) as i32;
    config.walkable_radius = scale.round().max(1.0) as i32;
    config.max_edge_len = 41;
    config.min_region_area = 3600;
    config.merge_region_area = 2500;
    config.max_simplification_error = 1.8;
    config.detail_sample_dist = 16.0;
    config.detail_sample_max_error = 1.0;
    config.max_vertices_per_polygon = 6;
    config.border_size = 0;
    config.calculate_grid_size(glam::Vec3::from_array(min), glam::Vec3::from_array(max));
    let (poly_mesh, detail_mesh) = RecastBuilder::new(config).build_mesh(&vertices, &indices)?;
    Ok((poly_mesh, detail_mesh))
}
