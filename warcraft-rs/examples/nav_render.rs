//! Render walkable collision geometry and a Recast navmesh for an ADT tile.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example nav_render -- \
//!     [--out DIR] [--mpq ARCHIVE]... [--width N] [--height N] [--cs F] \
//!     [--no-nav] <root.adt>...
//!
//! The extractor combines ADT terrain with WMO and M2 collision geometry,
//! builds a Recast navigation mesh from the merged triangle soup, and writes
//! two top-down PNGs per tile: slope-classified collision geometry and the
//! Recast polygon overlay.

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;

use std::error::Error;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use common::View;
use common::nav::{self, CollisionTriangle, NavArchiveLoader, SlopeClass};
use common::textured::{MeshBatch, MeshLayer, MeshVertex, TexturedMesh, render_textured_view};
use image::RgbImage;
use landmark::{MESH_NULL_IDX, PolyMesh};
use wow_adt::adt_set::AdtSet;
use wow_m2::effects::{BlendOp, TextureMapping, UvTransform};
use wow_wdt::WdtReader;
use wow_wdt::version::WowVersion;

struct Options {
    out_dir: PathBuf,
    mpqs: Vec<PathBuf>,
    width: u32,
    height: u32,
    cell_size: f32,
    build_navmesh: bool,
    inputs: Vec<PathBuf>,
}

fn parse_args() -> Result<Options, Box<dyn Error>> {
    let mut options = Options {
        out_dir: PathBuf::from("."),
        mpqs: Vec::new(),
        width: 1024,
        height: 1024,
        cell_size: 0.533_333_3,
        build_navmesh: true,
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
            "--width" => {
                options.width = args.next().ok_or("--width requires a value")?.parse()?;
            }
            "--height" => {
                options.height = args.next().ok_or("--height requires a value")?.parse()?;
            }
            "--cs" => {
                options.cell_size = args.next().ok_or("--cs requires a value")?.parse()?;
            }
            "--no-nav" => options.build_navmesh = false,
            other => options.inputs.push(PathBuf::from(other)),
        }
    }
    if options.inputs.is_empty() {
        return Err(
            "usage: nav_render [--out DIR] [--mpq ARCHIVE]... [--width N] [--height N] \
             [--cs F] [--no-nav] <root.adt>..."
                .into(),
        );
    }
    if options.width == 0 || options.height == 0 {
        return Err("width and height must be nonzero".into());
    }
    if options.cell_size <= 0.0 {
        return Err("cell size must be positive".into());
    }
    Ok(options)
}

fn layer(fallback: [u8; 3]) -> Vec<MeshLayer> {
    vec![MeshLayer {
        texture: None,
        fallback,
        mapping: TextureMapping::Uv0,
        uv_transform: UvTransform::identity(),
    }]
}

fn append_triangles(
    mesh: &mut TexturedMesh,
    batch_index: usize,
    triangles: impl IntoIterator<Item = [[f32; 3]; 3]>,
) {
    let batch = &mut mesh.batches[batch_index];
    for points in triangles {
        let base = mesh.vertices.len() as u32;
        for position in points {
            mesh.vertices.push(MeshVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                uv: [0.0, 0.0],
                uv2: None,
            });
        }
        batch.triangles.push([base, base + 1, base + 2]);
    }
}

fn make_batch() -> MeshBatch {
    MeshBatch {
        triangles: Vec::new(),
        layers: Vec::new(),
        blend: BlendOp::Opaque,
        unlit: true,
        two_sided: true,
        color: [1.0, 1.0, 1.0],
        alpha: 1.0,
        shader_id: 0,
    }
}

fn render_walkable_map(triangles: &[CollisionTriangle], width: u32, height: u32) -> RgbImage {
    let mut mesh = TexturedMesh {
        batches: (0..3).map(|_| make_batch()).collect(),
        ..TexturedMesh::default()
    };
    mesh.batches[0].layers = layer([58, 150, 108]);
    mesh.batches[1].layers = layer([205, 148, 60]);
    mesh.batches[2].layers = layer([62, 70, 88]);
    for triangle in triangles {
        let index = match triangle.class {
            SlopeClass::Walkable => 0,
            SlopeClass::Steep => 1,
            SlopeClass::Wall => 2,
        };
        append_triangles(&mut mesh, index, [triangle.points]);
    }
    render_textured_view(&mesh, top_view(), width, height)
}

fn render_navmesh_map(
    triangles: &[CollisionTriangle],
    poly_mesh: &PolyMesh,
    width: u32,
    height: u32,
) -> RgbImage {
    let mut mesh = TexturedMesh {
        batches: (0..2).map(|_| make_batch()).collect(),
        ..TexturedMesh::default()
    };
    mesh.batches[0].layers = layer([48, 54, 66]);
    mesh.batches[1].layers = layer([48, 235, 175]);
    for triangle in triangles {
        append_triangles(&mut mesh, 0, [triangle.points]);
    }

    let nvp = poly_mesh.max_verts_per_poly();
    let verts = poly_mesh.verts();
    let polys = poly_mesh.polys();
    let bmin = poly_mesh.bmin();
    let cs = poly_mesh.cs();
    let ch = poly_mesh.ch();
    // Lift the top-down overlay above all collision geometry so roofs and
    // ceilings do not hide interior floors.
    let max_collision_z = triangles
        .iter()
        .flat_map(|triangle| triangle.points)
        .map(|point| point[2])
        .fold(f32::NEG_INFINITY, f32::max);
    let lift = max_collision_z + 10.0;
    let mut nav_triangles = Vec::new();
    for poly_index in 0..poly_mesh.poly_count() {
        let base = poly_index * nvp * 2;
        let mut points = Vec::with_capacity(nvp);
        for slot in 0..nvp {
            let Some(&vertex_index) = polys.get(base + slot) else {
                break;
            };
            if vertex_index == MESH_NULL_IDX {
                break;
            }
            let vertex_index = vertex_index as usize;
            let Some(x) = verts.get(vertex_index * 3).copied() else {
                continue;
            };
            let Some(y) = verts.get(vertex_index * 3 + 1).copied() else {
                continue;
            };
            let Some(z) = verts.get(vertex_index * 3 + 2).copied() else {
                continue;
            };
            let recast = [
                bmin.x + f32::from(x) * cs,
                bmin.y + (f32::from(y) + 1.0) * ch,
                bmin.z + f32::from(z) * cs,
            ];
            let mut world = nav::recast_to_world(recast);
            world[2] += lift;
            points.push(world);
        }
        for index in 1..points.len().saturating_sub(1) {
            nav_triangles.push([points[0], points[index], points[index + 1]]);
        }
    }
    append_triangles(&mut mesh, 1, nav_triangles);
    render_textured_view(&mesh, top_view(), width, height)
}

fn top_view() -> View {
    // World X points north, Y west, Z up. North up, west left.
    View {
        horizontal: (1, -1.0),
        vertical: (0, 1.0),
        depth: (2, 1.0),
    }
}

fn extract_wmo_only_map(
    path: &Path,
    loader: &mut NavArchiveLoader,
) -> Result<Vec<CollisionTriangle>, Box<dyn Error>> {
    let file = File::open(path)?;
    let mut reader = WdtReader::new(BufReader::new(file), WowVersion::MoP);
    let wdt = reader.read()?;
    if !wdt.is_wmo_only() {
        return Ok(Vec::new());
    }
    let Some(wmo_name) = wdt
        .mwmo
        .as_ref()
        .and_then(|mwmo| mwmo.filenames.first())
        .cloned()
    else {
        return Ok(Vec::new());
    };
    let placement = wdt
        .modf
        .as_ref()
        .and_then(|modf| modf.entries.first())
        .copied()
        .unwrap_or_default();
    let scale = if placement.scale == 0 {
        1.0
    } else {
        f32::from(placement.scale) / 1024.0
    };
    Ok(nav::extract_wmo_collision(
        &wmo_name,
        placement.position,
        placement.rotation,
        scale,
        loader,
    ))
}

fn main() -> Result<(), Box<dyn Error>> {
    let options = parse_args()?;
    fs::create_dir_all(&options.out_dir)?;
    let mut loader = NavArchiveLoader::new(&options.mpqs)?;
    for path in &options.inputs {
        let triangles = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wdt"))
        {
            extract_wmo_only_map(path, &mut loader)?
        } else {
            let set = AdtSet::load_from_path(path)?;
            let root = set.merge_primary()?;
            nav::extract_collision(&root, &mut loader)
        };
        if triangles.is_empty() {
            eprintln!("skipping {}: no collision geometry", path.display());
            continue;
        }
        let mut walkable = 0usize;
        let mut steep = 0usize;
        let mut wall = 0usize;
        for triangle in &triangles {
            match triangle.class {
                SlopeClass::Walkable => walkable += 1,
                SlopeClass::Steep => steep += 1,
                SlopeClass::Wall => wall += 1,
            }
        }
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("adt");
        let walkable_path = options.out_dir.join(format!("{stem}_walkable.png"));
        render_walkable_map(&triangles, options.width, options.height).save(&walkable_path)?;
        println!(
            "{stem}: collision={} walkable={walkable} steep={steep} wall={wall} -> {}",
            triangles.len(),
            walkable_path.display()
        );
        if options.build_navmesh {
            match nav::build_navmesh(&triangles, options.cell_size) {
                Ok((poly_mesh, detail_mesh)) => {
                    let nav_path = options.out_dir.join(format!("{stem}_navmesh.png"));
                    render_navmesh_map(&triangles, &poly_mesh, options.width, options.height)
                        .save(&nav_path)?;
                    println!(
                        "{stem}: recast verts={} polys={} detail_verts={} detail_tris={} -> {}",
                        poly_mesh.vert_count(),
                        poly_mesh.poly_count(),
                        detail_mesh.vert_count(),
                        detail_mesh.tri_count(),
                        nav_path.display()
                    );
                }
                Err(error) => {
                    eprintln!("{stem}: recast failed: {error}");
                }
            }
        }
    }
    Ok(())
}
