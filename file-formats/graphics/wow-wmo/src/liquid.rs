//! WMO MLIQ liquid surface parsing.

use crate::chunks::MliqHeader;
use crate::group_parser::WmoGroup;

/// Grid spacing of WMO liquid tiles in WMO-local world units.
pub const WMO_LIQUID_TILE_SIZE: f32 = 533.333_3 / 128.0;

/// Parsed WMO liquid surface from an `MLIQ` chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoLiquidSurface {
    /// MLIQ header.
    pub header: MliqHeader,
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
                    .is_some_and(|flags| flags & 0x0f == 0x0f)
                {
                    continue;
                }
                let top_left = (y * x_verts + x) as u32;
                let top_right = top_left + 1;
                let bottom_left = top_left + x_verts as u32;
                let bottom_right = bottom_left + 1;
                triangles.push([top_left, top_right, bottom_left]);
                triangles.push([top_right, bottom_right, bottom_left]);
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
    let mut heights = Vec::with_capacity(vertex_count);
    for index in 0..vertex_count {
        let offset = vertex_start + index * 8 + 4;
        heights.push(f32::from_le_bytes(
            data[offset..offset + 4].try_into().ok()?,
        ));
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
        let mesh = surface.flat_mesh();
        assert_eq!(mesh.vertices.len(), 6);
        assert_eq!(mesh.triangles.len(), 2);
        assert!(mesh.vertices.iter().all(|v| v[2] == 5.0));
    }
}
