//! Render-ready blend mesh geometry for Mists of Pandaria ADT tiles.
//!
//! MoP stores terrain blend geometry in four root chunks: `MBMH` headers,
//! `MBBB` bounds, `MBNV` vertices, and `MBMI` indices. Each header links to a
//! placed WMO by `map_object_id` and selects one texture from that WMO's
//! texture list. Per-chunk `MCBB` batches subdivide the header ranges.
//!
//! Observed MoP data stores `MBNV` position and normal components in YZX order
//! relative to the linked WMO local coordinate frame. `MBMI` indices are local
//! to each header vertex range. [`RootAdt::blend_mesh_instances`] converts
//! coordinates to the WMO local XYZ frame so callers can use the same
//! [`crate::PlacementTransform`] as the linked WMO placement.

use crate::api::RootAdt;

/// One blend mesh vertex in the linked WMO local coordinate frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlendMeshVertex {
    /// Vertex position in linked WMO local coordinates (X, Y, Z).
    pub position: [f32; 3],

    /// Vertex normal in linked WMO local coordinates (X, Y, Z).
    pub normal: [f32; 3],

    /// Texture coordinates for the linked WMO texture.
    pub uv: [f32; 2],

    /// Raw `CArgb` color channels (R, G, B, A order).
    pub colors: [[u8; 4]; 3],
}

/// One `MCBB` batch reference into a blend mesh instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlendMeshBatch {
    /// Index of the `MCNK` chunk that owns this batch.
    pub chunk_index: usize,

    /// Index offset relative to the instance index list.
    pub index_start: u32,

    /// Number of indices in the batch.
    pub index_count: u32,

    /// Vertex offset relative to the instance vertex list.
    pub vertex_start: u32,

    /// Number of vertices in the batch.
    pub vertex_count: u32,
}

/// One resolved `MBMH` blend mesh instance.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendMeshInstance {
    /// Unique ID of the linked WMO placement.
    pub map_object_id: u32,

    /// Index into the linked WMO root texture list.
    pub texture_id: u32,

    /// Bounding box minimum from the matching `MBBB` entry.
    pub bounds_min: [f32; 3],

    /// Bounding box maximum from the matching `MBBB` entry.
    pub bounds_max: [f32; 3],

    /// Resolved vertices for this header range.
    pub vertices: Vec<BlendMeshVertex>,

    /// Triangle indices local to [`Self::vertices`].
    pub triangles: Vec<[u16; 3]>,

    /// `MCBB` batches that subdivide this instance.
    pub batches: Vec<BlendMeshBatch>,
}

/// One resolved Cataclysm `MCBV` vertex in the linked WMO local frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CataclysmBlendMeshVertex {
    /// Vertex position in linked WMO local coordinates (X, Y, Z).
    pub position: [f32; 3],

    /// Vertex normal in linked WMO local coordinates (X, Y, Z).
    pub normal: [f32; 3],

    /// Observed `[0.0, 1.0]` scalar; likely a blend weight.
    pub weight: f32,

    /// First raw color record (four bytes as stored on disk).
    pub color: [u8; 4],

    /// Second raw color record (four bytes as stored on disk).
    pub lighting: [u8; 4],
}

/// One resolved Cataclysm per-MCNK blend mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct CataclysmBlendMeshInstance {
    /// Index of the owning `MCNK` chunk in the root ADT.
    pub chunk_index: usize,

    /// `MODF` unique ID of the linked WMO placement.
    pub map_object_id: u32,

    /// Resolved vertices in the linked WMO local frame.
    pub vertices: Vec<CataclysmBlendMeshVertex>,

    /// Triangle indices local to [`Self::vertices`].
    pub triangles: Vec<[u16; 3]>,
}

impl RootAdt {
    /// Resolve Cataclysm per-MCNK blend meshes for rendering.
    ///
    /// Only chunks with a valid typed `MCBB`/`MCBI`/`MCBV` set are returned.
    /// Vertex positions and normals use the linked WMO local XYZ frame; use
    /// the matching `WmoPlacement` transform for world coordinates.
    #[must_use]
    pub fn cataclysm_blend_mesh_instances(&self) -> Vec<CataclysmBlendMeshInstance> {
        let mut instances = Vec::new();
        for (chunk_index, chunk) in self.mcnk_chunks.iter().enumerate() {
            let Some(blend) = &chunk.cataclysm_blend else {
                continue;
            };
            let vertices: Vec<CataclysmBlendMeshVertex> = blend
                .vertices
                .iter()
                .map(|vertex| CataclysmBlendMeshVertex {
                    position: vertex.wmo_local_position(),
                    normal: vertex.wmo_local_normal(),
                    weight: vertex.weight,
                    color: vertex.color,
                    lighting: vertex.lighting,
                })
                .collect();
            let triangles: Vec<[u16; 3]> = blend
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .copied()
                .filter(|triangle| {
                    triangle
                        .iter()
                        .all(|&index| usize::from(index) < vertices.len())
                })
                .collect();
            if vertices.is_empty() || triangles.is_empty() {
                continue;
            }
            instances.push(CataclysmBlendMeshInstance {
                chunk_index,
                map_object_id: blend.batch.map_object_id,
                vertices,
                triangles,
            });
        }
        instances
    }

    /// Resolve MoP blend mesh instances for rendering.
    ///
    /// Requires `MBMH`, `MBBB`, `MBNV`, and `MBMI`. Invalid ranges and indices
    /// are skipped. The returned vertex positions and normals use the linked
    /// WMO local XYZ frame; use the linked WMO placement transform for world
    /// coordinates.
    #[must_use]
    pub fn blend_mesh_instances(&self) -> Vec<BlendMeshInstance> {
        let (Some(headers), Some(bounds), Some(vertices), Some(indices)) = (
            self.blend_mesh_headers.as_ref(),
            self.blend_mesh_bounds.as_ref(),
            self.blend_mesh_vertices.as_ref(),
            self.blend_mesh_indices.as_ref(),
        ) else {
            return Vec::new();
        };

        let mut batches: Vec<Vec<BlendMeshBatch>> = vec![Vec::new(); headers.entries.len()];
        for (chunk_index, chunk) in self.mcnk_chunks.iter().enumerate() {
            let Some(mcbb) = &chunk.blend_batches else {
                continue;
            };
            for batch in &mcbb.batches {
                let Some(slot) = batches.get_mut(batch.mbmh_index as usize) else {
                    continue;
                };
                slot.push(BlendMeshBatch {
                    chunk_index,
                    index_start: batch.index_first,
                    index_count: batch.index_count,
                    vertex_start: batch.vertex_first,
                    vertex_count: batch.vertex_count,
                });
            }
        }

        let mut instances = Vec::with_capacity(headers.entries.len());
        for (header_index, header) in headers.entries.iter().enumerate() {
            let vertex_start = header.mbnv_start as usize;
            let vertex_count = header.mbnv_count as usize;
            let Some(raw_vertices) = vertices
                .vertices
                .get(vertex_start..vertex_start.saturating_add(vertex_count))
            else {
                continue;
            };
            let index_start = header.mbmi_start as usize;
            let index_count = header.mbmi_count as usize;
            let Some(raw_indices) = indices
                .indices
                .get(index_start..index_start.saturating_add(index_count))
            else {
                continue;
            };

            let mut mesh_vertices = Vec::with_capacity(raw_vertices.len());
            for vertex in raw_vertices {
                // MBNV stores (Y, Z, X) relative to linked WMO local (X, Y, Z).
                let position = [vertex.position[2], vertex.position[0], vertex.position[1]];
                let normal = [vertex.normal[2], vertex.normal[0], vertex.normal[1]];
                mesh_vertices.push(BlendMeshVertex {
                    position,
                    normal,
                    uv: vertex.uv,
                    colors: vertex.color,
                });
            }

            // MoP files store MBMI indices local to each header vertex range.
            let mut triangles = Vec::with_capacity(raw_indices.len() / 3);
            for triangle in raw_indices.as_chunks::<3>().0 {
                if triangle
                    .iter()
                    .all(|&index| u32::from(index) < header.mbnv_count)
                {
                    triangles.push(*triangle);
                }
            }
            if mesh_vertices.is_empty() || triangles.is_empty() {
                continue;
            }

            let (bounds_min, bounds_max) = bounds
                .entries
                .get(header_index)
                .map_or(([0.0; 3], [0.0; 3]), |entry| (entry.min, entry.max));

            instances.push(BlendMeshInstance {
                map_object_id: header.map_object_id,
                texture_id: header.texture_id,
                bounds_min,
                bounds_max,
                vertices: mesh_vertices,
                triangles,
                batches: std::mem::take(&mut batches[header_index]),
            });
        }
        instances
    }
}

#[cfg(test)]
mod tests {
    use crate::api::RootAdt;
    use crate::chunks::blend_mesh::{
        MbbbChunk, MbbbEntry, MbmhChunk, MbmhEntry, MbmiChunk, MbnvChunk, MbnvVertex,
    };
    use crate::chunks::mcnk::{BlendBatch, McbbChunk};
    use crate::chunks::McnkChunk;
    use crate::version::AdtVersion;

    fn minimal_root() -> RootAdt {
        RootAdt {
            version: AdtVersion::MoP,
            mhdr: Default::default(),
            mcin: Default::default(),
            textures: Vec::new(),
            models: Vec::new(),
            model_indices: Vec::new(),
            wmos: Vec::new(),
            wmo_indices: Vec::new(),
            doodad_placements: Vec::new(),
            wmo_placements: Vec::new(),
            mcnk_chunks: Vec::new(),
            flight_bounds: None,
            water_data: None,
            texture_flags: None,
            texture_amplifier: None,
            texture_params: None,
            blend_mesh_headers: None,
            blend_mesh_bounds: None,
            blend_mesh_vertices: None,
            blend_mesh_indices: None,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn raw_vertex(
        position: [f32; 3],
        normal: [f32; 3],
        uv: [f32; 2],
        color: [u8; 4],
    ) -> MbnvVertex {
        MbnvVertex {
            position,
            normal,
            uv,
            color: [color, [0; 4], [0; 4]],
        }
    }

    #[test]
    fn resolves_headers_and_converts_wmo_local_coordinates() {
        let mut root = minimal_root();
        root.blend_mesh_headers = Some(MbmhChunk {
            entries: vec![MbmhEntry {
                map_object_id: 42,
                texture_id: 3,
                unknown: 0,
                mbmi_count: 3,
                mbnv_count: 3,
                mbmi_start: 0,
                mbnv_start: 0,
            }],
        });
        root.blend_mesh_bounds = Some(MbbbChunk {
            entries: vec![MbbbEntry {
                map_object_id: 42,
                min: [1.0, 2.0, 3.0],
                max: [4.0, 5.0, 6.0],
            }],
        });
        root.blend_mesh_vertices = Some(MbnvChunk {
            vertices: vec![
                raw_vertex(
                    [1.0, 2.0, 3.0],
                    [0.1, 0.2, 0.3],
                    [0.5, 0.25],
                    [10, 20, 30, 255],
                ),
                raw_vertex(
                    [4.0, 5.0, 6.0],
                    [0.4, 0.5, 0.6],
                    [0.75, 0.5],
                    [40, 50, 60, 128],
                ),
                raw_vertex(
                    [7.0, 8.0, 9.0],
                    [0.7, 0.8, 0.9],
                    [1.0, 0.75],
                    [70, 80, 90, 0],
                ),
            ],
        });
        root.blend_mesh_indices = Some(MbmiChunk {
            indices: vec![0, 1, 2],
        });
        let chunk = McnkChunk {
            blend_batches: Some(McbbChunk {
                batches: vec![BlendBatch {
                    mbmh_index: 0,
                    index_count: 3,
                    index_first: 0,
                    vertex_count: 3,
                    vertex_first: 0,
                }],
            }),
            ..Default::default()
        };
        root.mcnk_chunks.push(chunk);

        let instances = root.blend_mesh_instances();
        assert_eq!(instances.len(), 1);
        let instance = &instances[0];
        assert_eq!(instance.map_object_id, 42);
        assert_eq!(instance.texture_id, 3);
        assert_eq!(instance.bounds_min, [1.0, 2.0, 3.0]);
        assert_eq!(instance.bounds_max, [4.0, 5.0, 6.0]);
        assert_eq!(instance.vertices[0].position, [3.0, 1.0, 2.0]);
        assert_eq!(instance.vertices[0].normal, [0.3, 0.1, 0.2]);
        assert_eq!(instance.vertices[0].uv, [0.5, 0.25]);
        assert_eq!(instance.vertices[0].colors[0], [10, 20, 30, 255]);
        assert_eq!(instance.triangles, vec![[0, 1, 2]]);
        assert_eq!(instance.batches.len(), 1);
        assert_eq!(instance.batches[0].chunk_index, 0);
        assert_eq!(instance.batches[0].index_count, 3);
    }

    #[test]
    fn reads_header_local_indices_for_each_header_range() {
        let mut root = minimal_root();
        root.blend_mesh_headers = Some(MbmhChunk {
            entries: vec![
                MbmhEntry {
                    map_object_id: 1,
                    texture_id: 0,
                    unknown: 0,
                    mbmi_count: 3,
                    mbnv_count: 3,
                    mbmi_start: 0,
                    mbnv_start: 0,
                },
                MbmhEntry {
                    map_object_id: 2,
                    texture_id: 1,
                    unknown: 0,
                    mbmi_count: 3,
                    mbnv_count: 3,
                    mbmi_start: 3,
                    mbnv_start: 3,
                },
            ],
        });
        root.blend_mesh_bounds = Some(MbbbChunk {
            entries: vec![MbbbEntry::default(), MbbbEntry::default()],
        });
        root.blend_mesh_vertices = Some(MbnvChunk {
            vertices: vec![
                MbnvVertex::default(),
                MbnvVertex::default(),
                MbnvVertex::default(),
                raw_vertex([1.0, 2.0, 3.0], [0.0, 0.0, 1.0], [0.0, 0.0], [1; 4]),
                raw_vertex([4.0, 5.0, 6.0], [0.0, 0.0, 1.0], [1.0, 0.0], [2; 4]),
                raw_vertex([7.0, 8.0, 9.0], [0.0, 0.0, 1.0], [0.0, 1.0], [3; 4]),
            ],
        });
        root.blend_mesh_indices = Some(MbmiChunk {
            indices: vec![0, 1, 2, 0, 1, 2],
        });

        let instances = root.blend_mesh_instances();
        assert_eq!(instances.len(), 2);
        assert_eq!(instances[0].triangles, vec![[0, 1, 2]]);
        assert_eq!(instances[1].triangles, vec![[0, 1, 2]]);
        assert_eq!(instances[1].vertices[0].position, [3.0, 1.0, 2.0]);
    }

    #[test]
    fn skips_out_of_range_indices() {
        let mut root = minimal_root();
        root.blend_mesh_headers = Some(MbmhChunk {
            entries: vec![MbmhEntry {
                map_object_id: 1,
                texture_id: 0,
                unknown: 0,
                mbmi_count: 6,
                mbnv_count: 3,
                mbmi_start: 0,
                mbnv_start: 0,
            }],
        });
        root.blend_mesh_bounds = Some(MbbbChunk {
            entries: vec![MbbbEntry::default()],
        });
        root.blend_mesh_vertices = Some(MbnvChunk {
            vertices: vec![
                MbnvVertex::default(),
                MbnvVertex::default(),
                MbnvVertex::default(),
            ],
        });
        root.blend_mesh_indices = Some(MbmiChunk {
            indices: vec![0, 1, 2, 0, 1, 9],
        });

        let instances = root.blend_mesh_instances();
        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].triangles, vec![[0, 1, 2]]);
        assert_eq!(instances[0].vertices.len(), 3);
    }
}
