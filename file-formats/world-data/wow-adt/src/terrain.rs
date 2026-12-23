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

/// World-space position of an MCNK chunk origin for a tile coordinate.
///
/// `index_x` and `index_y` are the chunk header grid coordinates in `[0, 16)`.
#[must_use]
pub fn tile_chunk_position(
    tile_x: u32,
    tile_y: u32,
    index_x: u32,
    index_y: u32,
    base_z: f32,
) -> [f32; 3] {
    let bounds = tile_world_bounds(tile_x, tile_y);
    [
        bounds[1] - index_y as f32 * TERRAIN_CHUNK_SIZE,
        bounds[3] - index_x as f32 * TERRAIN_CHUNK_SIZE,
        base_z,
    ]
}

/// World-space XY of a terrain sample at chunk-local grid coordinates.
///
/// `lx` and `ly` are in `[0, 16]` and follow the MCVT checkerboard layout.
#[must_use]
pub fn terrain_grid_vertex_xy(chunk_position: [f32; 3], lx: usize, ly: usize) -> [f32; 2] {
    [
        chunk_position[0] - ly as f32 * TERRAIN_GRID_STEP,
        chunk_position[1] - lx as f32 * TERRAIN_GRID_STEP,
    ]
}

/// One vertex in a terrain chunk render mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainMeshVertex {
    /// Vertex position in ADT world coordinates (x north, y west, z up).
    pub position: [f32; 3],
    /// Normalized vertex normal in ADT world coordinates.
    pub normal: [f32; 3],
    /// Vertex color multiplier from MCCV, or white when absent.
    pub color: [f32; 3],
    /// Base chunk UV in `[0, 1]` (independent of per-layer texture scale).
    pub uv: [f32; 2],
}

/// Render-ready terrain mesh for one MCNK chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainMesh {
    /// Grid vertices in row-major MCVT order.
    pub vertices: Vec<TerrainMeshVertex>,
    /// Upward-facing triangle indices into [`Self::vertices`].
    pub triangles: Vec<[u32; 3]>,
}

/// Complete 8x8 terrain cell mesh with editable hole metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainCellMesh {
    /// Terrain mesh containing all 64 cells (256 triangles), including holes.
    pub mesh: TerrainMesh,
    /// Row-major cell hole flags (`cell_y * 8 + cell_x`).
    pub holes: [bool; 64],
    /// Whether the source chunk uses the high-resolution hole bitmap.
    pub high_res_holes: bool,
}

impl TerrainCellMesh {
    /// Cell index for a grid coordinate in `[0, 8)`.
    #[must_use]
    pub const fn cell_index(x: usize, y: usize) -> usize {
        y * 8 + x
    }
}

impl McnkChunk {
    /// Build the terrain render mesh for this MCNK chunk.
    ///
    /// Positions are in ADT world coordinates (x north, y west, z up). Holes
    /// are skipped; chunks without 145 MCVT heights produce no mesh.
    #[must_use]
    pub fn terrain_mesh(&self) -> Option<TerrainMesh> {
        let heights = self.heights.as_ref()?;
        if heights.heights.len() != 145 {
            return None;
        }
        let pos = self.header.position;
        let mut grid = [[u16::MAX; 17]; 17];
        let mut vertices = Vec::with_capacity(145);
        let mut height_index = 0usize;
        for (ly, row) in grid.iter_mut().enumerate() {
            let xs: Vec<usize> = if ly % 2 == 0 {
                (0..=16).step_by(2).collect()
            } else {
                (1..=15).step_by(2).collect()
            };
            for lx in xs {
                let height = heights.heights.get(height_index).copied().unwrap_or(0.0);
                let x = pos[0] - ly as f32 * TERRAIN_GRID_STEP;
                let y = pos[1] - lx as f32 * TERRAIN_GRID_STEP;
                let z = pos[2] + if height.is_finite() { height } else { 0.0 };
                let normal = self
                    .normals
                    .as_ref()
                    .and_then(|normals| normals.normals.get(height_index))
                    .map_or([0.0, 0.0, 1.0], |normal| {
                        let n = [
                            f32::from(normal.x) / 127.0,
                            f32::from(normal.z) / 127.0,
                            f32::from(normal.y) / 127.0,
                        ];
                        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        if length > 0.01 {
                            [n[0] / length, n[1] / length, n[2] / length]
                        } else {
                            [0.0, 0.0, 1.0]
                        }
                    });
                let color = self
                    .vertex_colors
                    .as_ref()
                    .and_then(|colors| colors.colors.get(height_index))
                    .map_or([1.0, 1.0, 1.0], |color| {
                        let multiplier = color.to_multiplier();
                        [
                            multiplier[0].clamp(0.0, 2.0),
                            multiplier[1].clamp(0.0, 2.0),
                            multiplier[2].clamp(0.0, 2.0),
                        ]
                    });
                let uv = [lx as f32 / 16.0, ly as f32 / 16.0];
                row[lx] = vertices.len() as u16;
                vertices.push(TerrainMeshVertex {
                    position: [x, y, z],
                    normal,
                    color,
                    uv,
                });
                height_index += 1;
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
                for indices in [
                    [tl, center, tr],
                    [tr, center, br],
                    [br, center, bl],
                    [bl, center, tl],
                ] {
                    triangles.push([
                        u32::from(indices[0]),
                        u32::from(indices[1]),
                        u32::from(indices[2]),
                    ]);
                }
            }
        }
        Some(TerrainMesh {
            vertices,
            triangles,
        })
    }

    /// Build the full 8x8 terrain cell mesh and expose hole flags.
    ///
    /// Unlike [`Self::terrain_mesh`], this includes all four triangles for every
    /// cell even when the cell is a hole. The [`Self::holes`] mask records the
    /// hole state for each row-major cell. This lets tools edit holes without
    /// losing the surrounding grid geometry.
    ///
    /// Positions are in ADT world coordinates (x north, y west, z up).
    #[must_use]
    pub fn terrain_cell_mesh(&self) -> Option<TerrainCellMesh> {
        let heights = self.heights.as_ref()?;
        if heights.heights.len() != 145 {
            return None;
        }
        let pos = self.header.position;
        let mut grid = [[u16::MAX; 17]; 17];
        let mut vertices = Vec::with_capacity(145);
        let mut height_index = 0usize;
        for (ly, row) in grid.iter_mut().enumerate() {
            let xs: Vec<usize> = if ly % 2 == 0 {
                (0..=16).step_by(2).collect()
            } else {
                (1..=15).step_by(2).collect()
            };
            for lx in xs {
                let height = heights.heights.get(height_index).copied().unwrap_or(0.0);
                let x = pos[0] - ly as f32 * TERRAIN_GRID_STEP;
                let y = pos[1] - lx as f32 * TERRAIN_GRID_STEP;
                let z = pos[2] + if height.is_finite() { height } else { 0.0 };
                let normal = self
                    .normals
                    .as_ref()
                    .and_then(|normals| normals.normals.get(height_index))
                    .map_or([0.0, 0.0, 1.0], |normal| {
                        let n = [
                            f32::from(normal.x) / 127.0,
                            f32::from(normal.z) / 127.0,
                            f32::from(normal.y) / 127.0,
                        ];
                        let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                        if length > 0.01 {
                            [n[0] / length, n[1] / length, n[2] / length]
                        } else {
                            [0.0, 0.0, 1.0]
                        }
                    });
                let color = self
                    .vertex_colors
                    .as_ref()
                    .and_then(|colors| colors.colors.get(height_index))
                    .map_or([1.0, 1.0, 1.0], |color| {
                        let multiplier = color.to_multiplier();
                        [
                            multiplier[0].clamp(0.0, 2.0),
                            multiplier[1].clamp(0.0, 2.0),
                            multiplier[2].clamp(0.0, 2.0),
                        ]
                    });
                let uv = [lx as f32 / 16.0, ly as f32 / 16.0];
                row[lx] = vertices.len() as u16;
                vertices.push(TerrainMeshVertex {
                    position: [x, y, z],
                    normal,
                    color,
                    uv,
                });
                height_index += 1;
            }
        }
        let high_res_holes = self.header.flags.high_res_holes();
        let mut holes = [false; 64];
        let mut triangles = Vec::with_capacity(256);
        for cell_y in 0..8 {
            for cell_x in 0..8 {
                let is_hole = if high_res_holes {
                    self.header.is_hole_high_res(cell_x, cell_y)
                } else {
                    self.header.is_hole_low_res(cell_x / 2, cell_y / 2)
                };
                holes[cell_y * 8 + cell_x] = is_hole;
                let tl = grid[cell_y * 2][cell_x * 2];
                let tr = grid[cell_y * 2][cell_x * 2 + 2];
                let bl = grid[cell_y * 2 + 2][cell_x * 2];
                let br = grid[cell_y * 2 + 2][cell_x * 2 + 2];
                let center = grid[cell_y * 2 + 1][cell_x * 2 + 1];
                if [tl, tr, bl, br, center].contains(&u16::MAX) {
                    continue;
                }
                for indices in [
                    [tl, center, tr],
                    [tr, center, br],
                    [br, center, bl],
                    [bl, center, tl],
                ] {
                    triangles.push([
                        u32::from(indices[0]),
                        u32::from(indices[1]),
                        u32::from(indices[2]),
                    ]);
                }
            }
        }
        Some(TerrainCellMesh {
            mesh: TerrainMesh {
                vertices,
                triangles,
            },
            holes,
            high_res_holes,
        })
    }

    /// Build upward-facing terrain collision triangles for this MCNK chunk.
    ///
    /// Positions are in ADT world coordinates (x north, y west, z up). Holes
    /// are skipped; chunks without 145 MCVT heights produce no triangles.
    #[must_use]
    pub fn terrain_triangles(&self) -> Vec<[[f32; 3]; 3]> {
        let Some(mesh) = self.terrain_mesh() else {
            return Vec::new();
        };
        mesh.triangles
            .iter()
            .map(|triangle| triangle.map(|index| mesh.vertices[index as usize].position))
            .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::McvtChunk;

    #[test]
    fn terrain_mesh_uses_height_grid_and_holes() {
        let mut heights = vec![0.0; 145];
        heights[0] = 5.0;
        let header = crate::chunks::McnkHeader {
            position: [0.0, 0.0, 100.0],
            ..Default::default()
        };
        let chunk = McnkChunk {
            header,
            heights: Some(McvtChunk { heights }),
            ..Default::default()
        };
        let mesh = chunk.terrain_mesh().expect("mesh");
        assert_eq!(mesh.vertices.len(), 145);
        assert_eq!(mesh.triangles.len(), 256);
        assert_eq!(mesh.vertices[0].position, [0.0, 0.0, 105.0]);
        assert_eq!(mesh.vertices[0].uv, [0.0, 0.0]);
        assert_eq!(mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(mesh.vertices[0].color, [1.0, 1.0, 1.0]);
        assert!(
            mesh.triangles
                .iter()
                .flatten()
                .all(|&index| (index as usize) < mesh.vertices.len())
        );
    }

    #[test]
    fn terrain_cell_mesh_keeps_hole_faces_and_reports_mask() {
        let mut header = crate::chunks::McnkHeader {
            position: [0.0, 0.0, 0.0],
            ..Default::default()
        };
        header.set_holes_low_res(1);
        let chunk = McnkChunk {
            header,
            heights: Some(McvtChunk {
                heights: vec![0.0; 145],
            }),
            ..Default::default()
        };
        let cell_mesh = chunk.terrain_cell_mesh().expect("cell mesh");
        assert_eq!(cell_mesh.mesh.triangles.len(), 256);
        assert!(!cell_mesh.high_res_holes);
        assert!(cell_mesh.holes[0]);
        assert!(cell_mesh.holes[1]);
        assert!(cell_mesh.holes[8]);
        assert!(cell_mesh.holes[9]);
        assert!(!cell_mesh.holes[2]);
        assert!(!cell_mesh.holes[5]);
    }

    #[test]
    fn terrain_mesh_requires_145_heights() {
        let chunk = McnkChunk {
            heights: Some(McvtChunk {
                heights: vec![0.0; 10],
            }),
            ..Default::default()
        };
        assert!(chunk.terrain_mesh().is_none());
    }
}
