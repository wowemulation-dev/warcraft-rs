//! Triangulated liquid surfaces derived from ADT MCLQ and MH2O chunks.

use crate::api::RootAdt;
use crate::chunks::mh2o::VertexDataArray;
use crate::chunks::{LiquidType, Mh2oEntry, MclqChunk};
use crate::terrain::TERRAIN_CHUNK_SIZE;

/// Spacing between neighboring liquid grid samples in world units.
pub const LIQUID_GRID_STEP: f32 = TERRAIN_CHUNK_SIZE / 8.0;

/// A triangulated liquid surface in ADT world coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidSurface {
    /// Basic liquid kind resolved from MCLQ flags or the MH2O LiquidType id.
    pub liquid_type: LiquidType,
    /// Surface vertices in ADT world coordinates (x north, y west, z up).
    pub positions: Vec<[f32; 3]>,
    /// Triangle indices into `positions`.
    pub triangles: Vec<[u32; 3]>,
}

impl MclqChunk {
    /// Build the liquid surface mesh for this MCLQ chunk.
    ///
    /// Returns `None` when the chunk does not contain the fixed 9x9 vertex grid
    /// or has no enabled tiles.
    #[must_use]
    pub fn liquid_surface(&self, chunk_position: [f32; 3]) -> Option<LiquidSurface> {
        if self.vertices.len() != Self::VERTEX_COUNT {
            return None;
        }
        let mut positions = Vec::with_capacity(Self::VERTEX_COUNT);
        for gy in 0..Self::GRID_HEIGHT {
            for gx in 0..Self::GRID_WIDTH {
                // Unused MCLQ vertices store FLT_MAX; fall back to the base
                // height instead of polluting the mesh.
                let height = self
                    .get_vertex(gx, gy)
                    .map(|vertex| vertex.height)
                    .filter(|height| height.is_finite() && height.abs() <= 10000.0)
                    .unwrap_or_else(|| self.base_height());
                let x = chunk_position[0] - gy as f32 * LIQUID_GRID_STEP;
                let y = chunk_position[1] - gx as f32 * LIQUID_GRID_STEP;
                positions.push([x, y, height]);
            }
        }
        let mut triangles = Vec::new();
        for gy in 0..Self::GRID_HEIGHT - 1 {
            for gx in 0..Self::GRID_WIDTH - 1 {
                if self.get_tile_flag(gx, gy).unwrap_or(0) == 0 {
                    continue;
                }
                let top_left = (gy * Self::GRID_WIDTH + gx) as u32;
                let top_right = top_left + 1;
                let bottom_left = top_left + Self::GRID_WIDTH as u32;
                let bottom_right = bottom_left + 1;
                triangles.push([top_left, top_right, bottom_right]);
                triangles.push([top_left, bottom_right, bottom_left]);
            }
        }
        if triangles.is_empty() {
            None
        } else {
            Some(LiquidSurface {
                liquid_type: self.liquid_type,
                positions,
                triangles,
            })
        }
    }
}

impl Mh2oEntry {
    /// Build the liquid surface meshes for all layers of this MH2O entry.
    ///
    /// Positions use the chunk's world position and the 8x8 per-chunk liquid
    /// grid. Layers without enabled tiles produce no surface.
    #[must_use]
    pub fn liquid_surfaces(&self, chunk_position: [f32; 3]) -> Vec<LiquidSurface> {
        let mut surfaces = Vec::new();
        for (layer_index, instance) in self.instances.iter().enumerate() {
            let (x_offset, y_offset, width, height) = instance.effective_dimensions();
            if width == 0 || height == 0 {
                continue;
            }
            let vertex_data = self
                .vertex_data
                .get(layer_index)
                .and_then(|data| data.as_ref());
            let exists_bitmap = self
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
                            .and_then(|vertex| *vertex)
                            .map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
                            }),
                        Some(VertexDataArray::HeightUv(grid)) => grid
                            .get(grid_y * 9 + grid_x)
                            .and_then(|vertex| *vertex)
                            .map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
                            }),
                        Some(VertexDataArray::HeightUvDepth(grid)) => grid
                            .get(grid_y * 9 + grid_x)
                            .and_then(|vertex| *vertex)
                            .map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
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
                    let x = chunk_position[0] - grid_y as f32 * LIQUID_GRID_STEP;
                    let y = chunk_position[1] - grid_x as f32 * LIQUID_GRID_STEP;
                    positions.push([x, y, absolute_height]);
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
                    let top_left = (ty * stride + tx) as u32;
                    let top_right = top_left + 1;
                    let bottom_left = top_left + stride as u32;
                    let bottom_right = bottom_left + 1;
                    triangles.push([top_left, top_right, bottom_right]);
                    triangles.push([top_left, bottom_right, bottom_left]);
                }
            }
            if !triangles.is_empty() {
                surfaces.push(LiquidSurface {
                    liquid_type: LiquidType::from_liquid_type_id(instance.liquid_type),
                    positions,
                    triangles,
                });
            }
        }
        surfaces
    }
}

impl RootAdt {
    /// Build triangulated liquid surfaces for every MCNK chunk.
    ///
    /// Legacy MCLQ chunks are emitted first, followed by MH2O layers when
    /// present. Heights are raw world Z values.
    #[must_use]
    pub fn liquid_surfaces(&self) -> Vec<LiquidSurface> {
        let mut surfaces = Vec::new();
        for (chunk_index, chunk) in self.mcnk_chunks.iter().enumerate() {
            let position = chunk.header.position;

            if let Some(liquid) = &chunk.liquid
                && let Some(surface) = liquid.liquid_surface(position)
            {
                surfaces.push(surface);
            }

            let Some(water) = &self.water_data else {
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
            surfaces.extend(entry.liquid_surfaces(position));
        }
        surfaces
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::mh2o::{HeightDepthVertex, Mh2oInstance};
    use crate::chunks::mcnk::mclq::LiquidVertex;

    #[test]
    fn builds_mclq_surface() {
        let mut tile_flags = [0u8; 64];
        tile_flags[0] = 1;
        let chunk = MclqChunk {
            min_height: 1.0,
            max_height: 3.0,
            vertices: vec![
                LiquidVertex {
                    union_data: [0; 4],
                    height: 2.0,
                };
                81
            ],
            tile_flags,
            liquid_type: LiquidType::Water,
            extra: Vec::new(),
            declared_size: None,
            source_payload_len: None,
        };
        let surface = chunk.liquid_surface([10.0, 20.0, 0.0]).unwrap();
        assert_eq!(surface.positions.len(), 81);
        assert_eq!(surface.triangles.len(), 2);
        assert_eq!(surface.positions[0], [10.0, 20.0, 2.0]);
        assert_eq!(surface.positions[1][1], 20.0 - LIQUID_GRID_STEP);
    }

    #[test]
    fn builds_mh2o_surface_and_kind() {
        let mut grid: [Option<HeightDepthVertex>; 81] = [None; 81];
        for index in [0usize, 1, 9, 10] {
            grid[index] = Some(HeightDepthVertex {
                height: index as f32,
                depth: 0,
            });
        }
        let entry = Mh2oEntry {
            instances: vec![Mh2oInstance {
                liquid_type: 3,
                liquid_object_or_lvf: 0,
                min_height_level: 0.0,
                max_height_level: 0.0,
                x_offset: 0,
                y_offset: 0,
                width: 1,
                height: 1,
                offset_exists_bitmap: 0,
                offset_vertex_data: 1,
            }],
            vertex_data: vec![Some(VertexDataArray::HeightDepth(Box::new(grid)))],
            exists_bitmaps: vec![None],
            ..Mh2oEntry::default()
        };
        let surfaces = entry.liquid_surfaces([0.0, 0.0, 0.0]);
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0].liquid_type, LiquidType::Magma);
        assert_eq!(surfaces[0].positions.len(), 4);
        assert_eq!(surfaces[0].triangles.len(), 2);
        assert_eq!(surfaces[0].positions[0][2], 0.0);
    }
}
