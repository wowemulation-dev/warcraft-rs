//! WMO MLIQ liquid surface parsing.

use crate::chunks::MliqHeader;
use crate::group_parser::WmoGroup;

/// Grid spacing of WMO liquid tiles in WMO-local world units.
pub const WMO_LIQUID_TILE_SIZE: f32 = 533.333_3 / 128.0;

/// One WMO MLIQ vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MliqVertex {
    /// Raw union bytes: water depth/flow or signed magma `(s, t)`.
    pub data: [u8; 4],
    /// Vertex height.
    pub height: f32,
}

impl MliqVertex {
    /// Depth/opacity byte for water/ocean vertices, normalized to `[0, 1]`.
    #[must_use]
    pub fn depth(self) -> f32 {
        f32::from(self.data[0]) / 255.0
    }

    /// Raw water/ocean flow percentage bytes `[flow0, flow1]`.
    #[must_use]
    pub fn flow(self) -> [u8; 2] {
        [self.data[1], self.data[2]]
    }

    /// Raw magma texture coordinates `(s, t)`.
    #[must_use]
    pub fn magma_uv(self) -> [i16; 2] {
        [
            i16::from_le_bytes([self.data[0], self.data[1]]),
            i16::from_le_bytes([self.data[2], self.data[3]]),
        ]
    }
}

/// Parsed WMO liquid surface from an `MLIQ` chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoLiquidSurface {
    /// MLIQ header.
    pub header: MliqHeader,
    /// Per-vertex union data and heights in row-major order
    /// (`y * x_verts + x`).
    pub vertices: Vec<MliqVertex>,
    /// Per-vertex heights in row-major order (`y * x_verts + x`).
    pub heights: Vec<f32>,
    /// Per-tile liquid flags in `x_tiles * y_tiles` order.
    pub tile_flags: Vec<u8>,
}

/// Triangulated liquid surface in WMO-local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoLiquidMesh {
    /// Surface vertices.
    pub vertices: Vec<[f32; 3]>,
    /// Surface triangles.
    pub triangles: Vec<[u32; 3]>,
}

impl WmoLiquidSurface {
    /// Build the liquid surface using a flat height at the header corner Z.
    ///
    /// This matches the common WoW/namigator behavior where WMO liquid is
    /// treated as a flat plane rather than using the per-vertex height map.
    #[must_use]
    pub fn flat_mesh(&self) -> WmoLiquidMesh {
        self.build_mesh(false)
    }

    /// Build the liquid surface using the per-vertex MLIQ height map.
    #[must_use]
    pub fn height_mesh(&self) -> WmoLiquidMesh {
        self.build_mesh(true)
    }

    /// Vertex attribute at row-major grid position, if present.
    #[must_use]
    pub fn vertex(&self, index: usize) -> Option<MliqVertex> {
        self.vertices.get(index).copied()
    }

    fn build_mesh(&self, use_heights: bool) -> WmoLiquidMesh {
        let x_verts = self.header.x_verts as usize;
        let y_verts = self.header.y_verts as usize;
        let x_tiles = self.header.x_tiles as usize;
        let y_tiles = self.header.y_tiles as usize;
        if x_verts == 0 || y_verts == 0 || x_tiles == 0 || y_tiles == 0 {
            return WmoLiquidMesh {
                vertices: Vec::new(),
                triangles: Vec::new(),
            };
        }
        let mut vertices = Vec::with_capacity(x_verts * y_verts);
        for y in 0..y_verts {
            for x in 0..x_verts {
                let index = y * x_verts + x;
                let z = if use_heights {
                    self.heights
                        .get(index)
                        .copied()
                        .unwrap_or(self.header.z_corner)
                } else {
                    self.header.z_corner
                };
                vertices.push([
                    self.header.x_corner + x as f32 * WMO_LIQUID_TILE_SIZE,
                    self.header.y_corner + y as f32 * WMO_LIQUID_TILE_SIZE,
                    z,
                ]);
            }
        }
        let mut triangles = Vec::with_capacity(x_tiles * y_tiles * 2);
        for y in 0..y_tiles {
            for x in 0..x_tiles {
                let flag_index = y * x_tiles + x;
                if self
                    .tile_flags
                    .get(flag_index)
                    .is_some_and(|flags| flags & 0x08 != 0)
                {
                    continue;
                }
                let top_left = (y * x_verts + x) as u32;
                let top_right = top_left + 1;
                let bottom_left = top_left + x_verts as u32;
                let bottom_right = bottom_left + 1;
                triangles.push([top_left, top_right, bottom_right]);
                triangles.push([bottom_right, bottom_left, top_left]);
            }
        }
        WmoLiquidMesh {
            vertices,
            triangles,
        }
    }
}

impl WmoGroup {
    /// Parse the `MLIQ` liquid surface from the raw group chunk.
    #[must_use]
    pub fn liquid_surface(&self) -> Option<WmoLiquidSurface> {
        let data = self.liquid_data.as_deref()?;
        parse_liquid_surface(data)
    }

    /// Resolve the `LiquidType.dbc` record id used by this group's liquid.
    ///
    /// Follows the WotLK/WMO `group_liquid` rules for both DBC-id and legacy
    /// model paths.
    #[must_use]
    pub fn liquid_type_id(&self, root_flags: u16) -> Option<u32> {
        if !self.has_liquid() && self.liquid_data.is_none() {
            return None;
        }
        let ocean = self.flags & 0x80000 != 0;
        let legacy_tile = self.liquid_surface().and_then(|surface| {
            surface
                .tile_flags
                .into_iter()
                .rfind(|flags| flags & 0x08 == 0)
        });
        Some(resolve_liquid_type(
            self.group_liquid,
            root_flags,
            ocean,
            legacy_tile,
        ))
    }
}

fn resolve_liquid_type(
    group_liquid: u32,
    root_flags: u16,
    ocean: bool,
    legacy_tile: Option<u8>,
) -> u32 {
    let use_dbc_id = root_flags & 0x04 != 0;
    if use_dbc_id {
        if group_liquid < 21 {
            basic_liquid_type(group_liquid.saturating_sub(1), ocean)
        } else {
            group_liquid
        }
    } else if group_liquid == 15 {
        // Legacy green-lava groups carry the basic liquid type in the tile flags.
        legacy_tile.map_or(15, |flags| basic_liquid_type(u32::from(flags), ocean))
    } else if group_liquid < 20 {
        basic_liquid_type(group_liquid, ocean)
    } else {
        group_liquid + 1
    }
}

fn basic_liquid_type(value: u32, ocean: bool) -> u32 {
    match value & 3 {
        0 => {
            if ocean {
                14
            } else {
                13
            }
        }
        1 => 14,
        2 => 19,
        _ => 20,
    }
}

/// Parse an `MLIQ` chunk payload.
#[must_use]
pub fn parse_liquid_surface(data: &[u8]) -> Option<WmoLiquidSurface> {
    if data.len() < 30 {
        return None;
    }
    let header = MliqHeader::parse_bytes(&data[..30])?;
    let vertex_count = (header.x_verts as usize).checked_mul(header.y_verts as usize)?;
    let vertex_start = 30usize;
    let vertex_bytes = vertex_count.checked_mul(8)?;
    let vertex_end = vertex_start.checked_add(vertex_bytes)?;
    if vertex_end > data.len() {
        return None;
    }
    let mut vertices = Vec::with_capacity(vertex_count);
    let mut heights = Vec::with_capacity(vertex_count);
    for index in 0..vertex_count {
        let offset = vertex_start + index * 8;
        let height_offset = offset + 4;
        let height = f32::from_le_bytes(data[height_offset..height_offset + 4].try_into().ok()?);
        heights.push(height);
        vertices.push(MliqVertex {
            data: [
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ],
            height,
        });
    }
    let tile_count = (header.x_tiles as usize).checked_mul(header.y_tiles as usize)?;
    let flags_end = vertex_end.checked_add(tile_count)?;
    let tile_flags = if flags_end <= data.len() {
        data[vertex_end..flags_end].to_vec()
    } else {
        vec![0; tile_count]
    };
    Some(WmoLiquidSurface {
        header,
        vertices,
        heights,
        tile_flags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_meshes_flat_liquid() {
        // 3x2 vertices, 2x1 tiles, one UNUSED tile flag.
        let mut data = Vec::new();
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(-8.0f32).to_le_bytes());
        data.extend_from_slice(&(-4.0f32).to_le_bytes());
        data.extend_from_slice(&5.0f32.to_le_bytes());
        data.extend_from_slice(&10u16.to_le_bytes());
        for _ in 0..6 {
            data.extend_from_slice(&[0u8; 4]);
            data.extend_from_slice(&6.0f32.to_le_bytes());
        }
        data.extend_from_slice(&[0x00, 0x0f]);
        let surface = parse_liquid_surface(&data).unwrap();
        assert_eq!(surface.header.x_tiles, 2);
        assert_eq!(surface.vertices.len(), 6);
        assert_eq!(surface.vertices[0].height, 6.0);
        let mesh = surface.flat_mesh();
        assert_eq!(mesh.vertices.len(), 6);
        assert_eq!(mesh.triangles.len(), 2);
        assert!(mesh.vertices.iter().all(|v| v[2] == 5.0));
    }

    #[test]
    fn reserves_dont_render_tile_bit() {
        let mut data = Vec::new();
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes());
        data.extend_from_slice(&0.0f32.to_le_bytes());
        data.extend_from_slice(&13u16.to_le_bytes());
        for _ in 0..4 {
            data.extend_from_slice(&[0u8; 4]);
            data.extend_from_slice(&0.0f32.to_le_bytes());
        }
        data.push(0x1f);
        let surface = parse_liquid_surface(&data).unwrap();
        assert!(surface.flat_mesh().triangles.is_empty());
    }

    #[test]
    fn exposes_water_and_magma_vertex_data() {
        let water = MliqVertex {
            data: [128, 51, 102, 0],
            height: 2.0,
        };
        assert!((water.depth() - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(water.flow(), [51, 102]);

        let magma = MliqVertex {
            data: [0xfe, 0xff, 0x00, 0x01],
            height: 3.0,
        };
        assert_eq!(magma.magma_uv(), [-2, 256]);
    }

    #[test]
    fn resolves_db_and_legacy_liquid_types() {
        // use_liquid_type_dbc_id: groupLiquid - 1 indexes the basic type.
        assert_eq!(resolve_liquid_type(1, 0x04, false, None), 13);
        assert_eq!(resolve_liquid_type(1, 0x04, true, None), 14);
        assert_eq!(resolve_liquid_type(2, 0x04, false, None), 14);
        assert_eq!(resolve_liquid_type(3, 0x04, false, None), 19);
        assert_eq!(resolve_liquid_type(4, 0x04, false, None), 20);
        assert_eq!(resolve_liquid_type(41, 0x04, false, None), 41);

        // Legacy groups use groupLiquid directly.
        assert_eq!(resolve_liquid_type(0, 0x00, false, None), 13);
        assert_eq!(resolve_liquid_type(1, 0x00, false, None), 14);
        assert_eq!(resolve_liquid_type(2, 0x00, false, None), 19);
        assert_eq!(resolve_liquid_type(3, 0x00, false, None), 20);
        assert_eq!(resolve_liquid_type(20, 0x00, false, None), 21);

        // Legacy green-lava groups read the basic liquid type from the tile
        // flags (matching Noggit's low-two-bit mapping).
        assert_eq!(resolve_liquid_type(15, 0x00, false, Some(0x44)), 13);
        assert_eq!(resolve_liquid_type(15, 0x00, false, Some(0x46)), 19);
        assert_eq!(resolve_liquid_type(15, 0x00, false, Some(0x45)), 14);
        assert_eq!(resolve_liquid_type(15, 0x00, false, Some(0x47)), 20);
        assert_eq!(resolve_liquid_type(15, 0x00, true, Some(0x40)), 14);
        assert_eq!(resolve_liquid_type(15, 0x00, false, None), 15);
    }
}
