//! Triangulated liquid surfaces derived from ADT MCLQ and MH2O chunks.

use crate::api::RootAdt;
use crate::chunks::mh2o::{LiquidVertexFormat, VertexDataArray};
use crate::chunks::{LiquidType, Mh2oEntry, MclqChunk};
use crate::terrain::TERRAIN_CHUNK_SIZE;

/// Spacing between neighboring liquid grid samples in world units.
pub const LIQUID_GRID_STEP: f32 = TERRAIN_CHUNK_SIZE / 8.0;

/// Format source of a triangulated liquid surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiquidSurfaceSource {
    /// Legacy MCLQ subchunk embedded in an MCNK chunk.
    Mclq,
    /// Global MH2O chunk instance layer.
    Mh2o,
}

/// Per-vertex detail carried by a [`LiquidSurface`].
///
/// The vector of these values on a surface is aligned with its `positions`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidVertexInfo {
    /// Depth/transparency normalized to `[0.0, 1.0]`.
    ///
    /// Height-only MH2O formats and MCLQ magma/slime default to `1.0`.
    pub depth: f32,
    /// Normalized texture coordinates when the source data carries them.
    ///
    /// MH2O `uv_map_entry` values and MCLQ magma `(s, t)` values are divided
    /// by `255.0` to match the Noggit reference. Height-only and depth-only
    /// surfaces carry the chunk-grid fallback `(x / 4, y / 4)`.
    pub uv: Option<[f32; 2]>,
    /// Legacy MCLQ water/ocean flow bytes `[flow0/foam, flow1/wet]`.
    pub flow: Option<[u8; 2]>,
    /// Legacy MCLQ raw magma texture coordinates `(s, t)`.
    pub magma_uv: Option<[u16; 2]>,
}

/// A triangulated liquid surface in ADT world coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidSurface {
    /// Basic liquid kind resolved from MCLQ flags or the MH2O LiquidType id.
    pub liquid_type: LiquidType,
    /// Raw MH2O `LiquidType.dbc` record id. `None` for MCLQ surfaces.
    pub liquid_type_id: Option<u16>,
    /// Raw MH2O `liquid_object_or_lvf` field. `None` for MCLQ surfaces.
    pub liquid_object_or_lvf: Option<u16>,
    /// Parsed MH2O vertex format, when vertex data is present.
    pub vertex_format: Option<LiquidVertexFormat>,
    /// Surface vertices in ADT world coordinates (x north, y west, z up).
    pub positions: Vec<[f32; 3]>,
    /// Per-vertex depth, UV, flow, and magma detail aligned with `positions`.
    pub vertex_attributes: Vec<LiquidVertexInfo>,
    /// Triangle indices into `positions`.
    pub triangles: Vec<[u32; 3]>,
    /// Index of the owning MCNK chunk in [`RootAdt::mcnk_chunks`].
    pub chunk_index: usize,
    /// MH2O layer index within the chunk entry. `None` for MCLQ surfaces.
    pub layer_index: Option<usize>,
    /// Source format of this surface.
    pub source: LiquidSurfaceSource,
    /// Tile-grid X offset within the chunk (0 for MCLQ).
    pub x_offset: u8,
    /// Tile-grid Y offset within the chunk (0 for MCLQ).
    pub y_offset: u8,
    /// Tile-grid width in 8x8 cells (8 for MCLQ).
    pub width: u8,
    /// Tile-grid height in 8x8 cells (8 for MCLQ).
    pub height: u8,
    /// Optional MH2O exists bitmap for the instance.
    pub exists_bitmap: Option<u64>,
    /// Raw MCLQ per-tile flags (64 bytes); empty for MH2O surfaces.
    pub tile_flags: Vec<u8>,
    /// Raw minimum height metadata stored in the chunk/instance.
    pub min_height_level: Option<f32>,
    /// Raw maximum height metadata stored in the chunk/instance.
    pub max_height_level: Option<f32>,
}

/// World-space XY position for a liquid chunk grid sample.
///
/// `grid_x` and `grid_y` are chunk-local grid indices in `[0, 8]`.
#[must_use]
pub fn liquid_grid_world_xy(chunk_position: [f32; 3], grid_x: usize, grid_y: usize) -> [f32; 2] {
    [
        chunk_position[0] - grid_y as f32 * LIQUID_GRID_STEP,
        chunk_position[1] - grid_x as f32 * LIQUID_GRID_STEP,
    ]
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
        let magma_like = matches!(self.liquid_type, LiquidType::Magma | LiquidType::Slime);
        let mut positions = Vec::with_capacity(Self::VERTEX_COUNT);
        let mut vertex_attributes = Vec::with_capacity(Self::VERTEX_COUNT);
        for gy in 0..Self::GRID_HEIGHT {
            for gx in 0..Self::GRID_WIDTH {
                let vertex = self.get_vertex(gx, gy);
                // Unused MCLQ vertices store FLT_MAX; fall back to the base
                // height instead of polluting the mesh.
                let height = vertex
                    .map(|vertex| vertex.height)
                    .filter(|height| height.is_finite() && height.abs() <= 10000.0)
                    .unwrap_or_else(|| self.base_height());
                let x = chunk_position[0] - gy as f32 * LIQUID_GRID_STEP;
                let y = chunk_position[1] - gx as f32 * LIQUID_GRID_STEP;
                positions.push([x, y, height]);

                let info = if magma_like {
                    let s = vertex.map_or(0, |vertex| vertex.magma_s());
                    let t = vertex.map_or(0, |vertex| vertex.magma_t());
                    LiquidVertexInfo {
                        depth: 1.0,
                        uv: Some([f32::from(s) / 255.0, f32::from(t) / 255.0]),
                        flow: None,
                        magma_uv: Some([s, t]),
                    }
                } else {
                    let depth = vertex.map_or(0, |vertex| vertex.depth_byte());
                    let flow = vertex.map(|vertex| [vertex.flow0_or_foam(), vertex.flow1_or_wet()]);
                    LiquidVertexInfo {
                        depth: f32::from(depth) / 255.0,
                        uv: Some([gx as f32 / 4.0, gy as f32 / 4.0]),
                        flow,
                        magma_uv: None,
                    }
                };
                vertex_attributes.push(info);
            }
        }
        let mut triangles = Vec::new();
        for gy in 0..Self::GRID_HEIGHT - 1 {
            for gx in 0..Self::GRID_WIDTH - 1 {
                // 1.60.1 FUN_143a4de50 treats a tile as rendered when the
                // low nibble is not 0xf; bit 3 is part of the tile data.
                if self
                    .get_tile_flag(gx, gy)
                    .is_some_and(|flag| !MclqChunk::tile_is_rendered(flag))
                {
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
                liquid_type_id: None,
                liquid_object_or_lvf: None,
                vertex_format: None,
                positions,
                vertex_attributes,
                triangles,
                chunk_index: 0,
                layer_index: None,
                source: LiquidSurfaceSource::Mclq,
                x_offset: 0,
                y_offset: 0,
                width: 8,
                height: 8,
                exists_bitmap: None,
                tile_flags: self.tile_flags.to_vec(),
                min_height_level: Some(self.min_height),
                max_height_level: Some(self.max_height),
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
            let vertex_format = vertex_data.map(|data| data.format());
            let mut positions = Vec::with_capacity((width as usize + 1) * (height as usize + 1));
            let mut vertex_attributes =
                Vec::with_capacity((width as usize + 1) * (height as usize + 1));
            for gy in 0..=height as usize {
                for gx in 0..=width as usize {
                    let grid_x = x_offset as usize + gx;
                    let grid_y = y_offset as usize + gy;
                    let grid_index = if grid_x <= 8 && grid_y <= 8 {
                        Some(grid_y * 9 + grid_x)
                    } else {
                        None
                    };
                    let default_uv = [grid_x as f32 / 4.0, grid_y as f32 / 4.0];
                    let (absolute_height, depth, uv) = match vertex_data {
                        Some(VertexDataArray::HeightDepth(grid)) => {
                            let vertex = grid_index
                                .and_then(|index| grid.get(index))
                                .and_then(|vertex| *vertex);
                            let height = vertex.map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
                            });
                            let depth = vertex.map_or(1.0, |vertex| vertex.normalized_depth());
                            (height, depth, default_uv)
                        }
                        Some(VertexDataArray::HeightUv(grid)) => {
                            let vertex = grid_index
                                .and_then(|index| grid.get(index))
                                .and_then(|vertex| *vertex);
                            let height = vertex.map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
                            });
                            let uv = vertex.map_or(default_uv, |vertex| {
                                let (u, v) = vertex.normalized_uv();
                                [u, v]
                            });
                            (height, 1.0, uv)
                        }
                        Some(VertexDataArray::HeightUvDepth(grid)) => {
                            let vertex = grid_index
                                .and_then(|index| grid.get(index))
                                .and_then(|vertex| *vertex);
                            let height = vertex.map_or(instance.min_height_level, |vertex| {
                                vertex.absolute_height(instance.min_height_level)
                            });
                            let depth = vertex.map_or(1.0, |vertex| vertex.normalized_depth());
                            let uv = vertex.map_or(default_uv, |vertex| {
                                let (u, v) = vertex.normalized_uv();
                                [u, v]
                            });
                            (height, depth, uv)
                        }
                        Some(VertexDataArray::DepthOnly(grid)) => {
                            let vertex = grid_index
                                .and_then(|index| grid.get(index))
                                .and_then(|vertex| *vertex);
                            // Case 2 (depth-only) is documented as always at world Z 0.0.
                            let depth = vertex.map_or(1.0, |vertex| vertex.normalized_depth());
                            (0.0, depth, default_uv)
                        }
                        None => (instance.min_height_level, 1.0, default_uv),
                    };
                    let absolute_height = if absolute_height.is_finite() {
                        absolute_height
                    } else {
                        0.0
                    };
                    let x = chunk_position[0] - grid_y as f32 * LIQUID_GRID_STEP;
                    let y = chunk_position[1] - grid_x as f32 * LIQUID_GRID_STEP;
                    positions.push([x, y, absolute_height]);
                    vertex_attributes.push(LiquidVertexInfo {
                        depth,
                        uv: Some(uv),
                        flow: None,
                        magma_uv: None,
                    });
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
                    liquid_type_id: Some(instance.liquid_type),
                    liquid_object_or_lvf: Some(instance.liquid_object_or_lvf),
                    vertex_format,
                    positions,
                    vertex_attributes,
                    triangles,
                    chunk_index: 0,
                    layer_index: Some(layer_index),
                    source: LiquidSurfaceSource::Mh2o,
                    x_offset,
                    y_offset,
                    width,
                    height,
                    exists_bitmap,
                    tile_flags: Vec::new(),
                    min_height_level: Some(instance.min_height_level),
                    max_height_level: Some(instance.max_height_level),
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
                && let Some(mut surface) = liquid.liquid_surface(position)
            {
                surface.chunk_index = chunk_index;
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
            for mut surface in entry.liquid_surfaces(position) {
                surface.chunk_index = chunk_index;
                surfaces.push(surface);
            }
        }
        surfaces
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::mh2o::{HeightDepthVertex, HeightUvVertex, Mh2oInstance, UvMapEntry};
    use crate::chunks::mcnk::mclq::LiquidVertex;

    #[test]
    fn builds_mclq_surface() {
        let mut tile_flags = [0x0fu8; 64];
        tile_flags[0] = 1;
        tile_flags[1] = 0x0f; // low nibble 0xf: not rendered
        let chunk = MclqChunk {
            min_height: 1.0,
            max_height: 3.0,
            vertices: vec![
                LiquidVertex {
                    union_data: [128, 10, 20, 0],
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
        assert_eq!(surface.vertex_attributes.len(), 81);
        assert_eq!(surface.triangles.len(), 2);
        assert_eq!(surface.positions[0], [10.0, 20.0, 2.0]);
        assert_eq!(surface.positions[1][1], 20.0 - LIQUID_GRID_STEP);
        assert_eq!(surface.liquid_type_id, None);
        assert_eq!(surface.liquid_object_or_lvf, None);
        assert_eq!(surface.vertex_format, None);
        assert!((surface.vertex_attributes[0].depth - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(surface.vertex_attributes[0].uv, Some([0.0, 0.0]));
        assert_eq!(surface.vertex_attributes[0].flow, Some([10, 20]));
        assert_eq!(surface.vertex_attributes[0].magma_uv, None);
        assert_eq!(surface.vertex_attributes[1].uv, Some([1.0 / 4.0, 0.0]));
        assert_eq!(surface.tile_flags.len(), 64);
        assert_eq!(surface.tile_flags[0], 1);
        assert_eq!(surface.min_height_level, Some(1.0));
        assert_eq!(surface.max_height_level, Some(3.0));
    }

    #[test]
    fn mclq_tile_visibility_matches_1_60_1_low_nibble_rule() {
        let mut tile_flags = [0x0fu8; 64];
        tile_flags[0] = 0x08;
        tile_flags[1] = 0x0c;
        tile_flags[2] = 0x04;
        tile_flags[3] = 0x1f;
        let chunk = MclqChunk {
            min_height: 1.0,
            max_height: 1.0,
            vertices: vec![
                LiquidVertex {
                    union_data: [0, 0, 0, 0],
                    height: 1.0,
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
        assert_eq!(surface.triangles.len(), 6);
        assert_eq!(surface.positions[0], [10.0, 20.0, 1.0]);
        assert_eq!(surface.positions[1][1], 20.0 - LIQUID_GRID_STEP);
        assert_eq!(surface.positions[9][0], 10.0 - LIQUID_GRID_STEP);
    }

    #[test]
    fn mclq_magma_exposes_raw_and_normalized_uv() {
        let mut tile_flags = [0u8; 64];
        tile_flags[0] = 6;
        let mut vertices = vec![
            LiquidVertex {
                union_data: [0; 4],
                height: 200.0,
            };
            81
        ];
        vertices[0].union_data = [105, 0, 36, 0];
        let chunk = MclqChunk {
            min_height: 190.0,
            max_height: 210.0,
            vertices,
            tile_flags,
            liquid_type: LiquidType::Magma,
            extra: Vec::new(),
            declared_size: None,
            source_payload_len: None,
        };
        let surface = chunk.liquid_surface([0.0, 0.0, 0.0]).unwrap();
        let vertex = surface.vertex_attributes[0];
        assert_eq!(vertex.magma_uv, Some([105, 36]));
        assert_eq!(vertex.uv, Some([105.0 / 255.0, 36.0 / 255.0]));
        assert_eq!(vertex.depth, 1.0);
        assert_eq!(vertex.flow, None);
    }

    #[test]
    fn builds_mh2o_surface_and_kind() {
        let mut grid: [Option<HeightDepthVertex>; 81] = [None; 81];
        for index in [0usize, 1, 9, 10] {
            grid[index] = Some(HeightDepthVertex {
                height: index as f32,
                depth: 255,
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
        assert_eq!(surfaces[0].liquid_type_id, Some(3));
        assert_eq!(surfaces[0].liquid_object_or_lvf, Some(0));
        assert_eq!(
            surfaces[0].vertex_format,
            Some(LiquidVertexFormat::HeightDepth)
        );
        assert_eq!(surfaces[0].positions.len(), 4);
        assert_eq!(surfaces[0].vertex_attributes.len(), 4);
        assert_eq!(surfaces[0].triangles.len(), 2);
        assert!(surfaces[0].tile_flags.is_empty());
        assert_eq!(surfaces[0].min_height_level, Some(0.0));
        assert_eq!(surfaces[0].max_height_level, Some(0.0));
        assert_eq!(surfaces[0].positions[0][2], 0.0);
        assert_eq!(surfaces[0].vertex_attributes[0].depth, 1.0);
        assert_eq!(surfaces[0].vertex_attributes[0].uv, Some([0.0, 0.0]));
        assert_eq!(surfaces[0].vertex_attributes[3].uv, Some([0.25, 0.25]));
    }

    #[test]
    fn mh2o_height_uv_surface_preserves_uvs() {
        let mut grid: [Option<HeightUvVertex>; 81] = [None; 81];
        for index in [0usize, 1, 9, 10] {
            grid[index] = Some(HeightUvVertex {
                height: 5.0,
                uv: UvMapEntry { u: 510, v: 255 },
            });
        }
        let entry = Mh2oEntry {
            instances: vec![Mh2oInstance {
                liquid_type: 7,
                liquid_object_or_lvf: 1,
                x_offset: 0,
                y_offset: 0,
                width: 1,
                height: 1,
                offset_vertex_data: 1,
                ..Mh2oInstance::default()
            }],
            vertex_data: vec![Some(VertexDataArray::HeightUv(Box::new(grid)))],
            exists_bitmaps: vec![None],
            ..Mh2oEntry::default()
        };
        let surfaces = entry.liquid_surfaces([0.0, 0.0, 0.0]);
        let surface = &surfaces[0];
        assert_eq!(surface.liquid_type_id, Some(7));
        assert_eq!(surface.liquid_object_or_lvf, Some(1));
        assert_eq!(surface.vertex_format, Some(LiquidVertexFormat::HeightUv));
        assert_eq!(surface.vertex_attributes[0].uv, Some([2.0, 1.0]));
        assert_eq!(surface.vertex_attributes[0].depth, 1.0);
    }
}
