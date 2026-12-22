//! Terrain height grid and collision triangle helpers.

use crate::api::RootAdt;
use crate::chunks::McnkChunk;

/// Width of one ADT tile in world units.
pub const TERRAIN_TILE_SIZE: f32 = 533.333_3;
/// Width of one MCNK terrain chunk in world units.
pub const TERRAIN_CHUNK_SIZE: f32 = TERRAIN_TILE_SIZE / 16.0;
/// Distance between neighboring MCVT height samples.
pub const TERRAIN_GRID_STEP: f32 = TERRAIN_CHUNK_SIZE / 16.0;

/// World-space bounds for an ADT tile as `[min_x, max_x, min_y, max_y]`.
#[must_use]
pub fn tile_world_bounds(tile_x: u32, tile_y: u32) -> [f32; 4] {
    let tx = tile_x as f32;
    let ty = tile_y as f32;
    [
        (31.0 - ty) * TERRAIN_TILE_SIZE,
        (32.0 - ty) * TERRAIN_TILE_SIZE,
        (31.0 - tx) * TERRAIN_TILE_SIZE,
        (32.0 - tx) * TERRAIN_TILE_SIZE,
    ]
}

impl McnkChunk {
    /// Build upward-facing terrain collision triangles for this MCNK chunk.
    ///
    /// Positions are in ADT world coordinates (x north, y west, z up). Holes
    /// are skipped; chunks without 145 MCVT heights produce no triangles.
    #[must_use]
    pub fn terrain_triangles(&self) -> Vec<[[f32; 3]; 3]> {
        let Some(heights) = &self.heights else {
            return Vec::new();
        };
        if heights.heights.len() != 145 {
            return Vec::new();
        }
        let pos = self.header.position;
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
                let x = pos[0] - ly as f32 * TERRAIN_GRID_STEP;
                let y = pos[1] - lx as f32 * TERRAIN_GRID_STEP;
                let z = pos[2] + if height.is_finite() { height } else { 0.0 };
                row[lx] = positions.len() as u16;
                positions.push([x, y, z]);
            }
        }
        let high_res_holes = self.header.flags.high_res_holes();
        let mut triangles = Vec::with_capacity(128);
        for cell_y in 0..8 {
            for cell_x in 0..8 {
                let is_hole = if high_res_holes {
                    self.header.is_hole_high_res(cell_x, cell_y)
                } else {
                    self.header.is_hole_low_res(cell_x / 2, cell_y / 2)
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
                for indices in [
                    [tl, center, tr],
                    [tr, center, br],
                    [br, center, bl],
                    [bl, center, tl],
                ] {
                    triangles.push([p(indices[0]), p(indices[1]), p(indices[2])]);
                }
            }
        }
        triangles
    }
}

impl RootAdt {
    /// Build upward-facing terrain collision triangles for every MCNK chunk.
    #[must_use]
    pub fn terrain_triangles(&self) -> Vec<[[f32; 3]; 3]> {
        self.mcnk_chunks
            .iter()
            .flat_map(McnkChunk::terrain_triangles)
            .collect()
    }
}
