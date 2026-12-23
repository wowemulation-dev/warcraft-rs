//! Terrain vertex color, baked lighting, and shadow map editing helpers.

use crate::api::{RootAdt, Tex0Adt};
use crate::chunks::mcnk::{MccvChunk, MclvChunk, McshChunk};
use crate::chunk_id::ChunkId;
use crate::error::{AdtError, Result};
use crate::version::AdtVersion;

const MCCV_FLAG: u32 = 0x40;
const MCSH_FLAG: u32 = 0x01;

fn validate_shadow_size(shadow: &McshChunk) -> Result<()> {
    let bytes = shadow.shadow_map.len();
    if !matches!(bytes, 512 | 128) {
        return Err(AdtError::ValidationFailed(format!(
            "MCSH shadow map must contain 512 bytes (64x64) or 128 bytes (32x32), got {bytes}"
        )));
    }
    Ok(())
}

impl RootAdt {
    fn shading_chunk_mut(&mut self, chunk_index: usize) -> Result<&mut crate::chunks::McnkChunk> {
        self.mcnk_chunks.get_mut(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("ADT chunk index {chunk_index} is out of range"))
        })
    }

    /// Replace or remove a chunk's MCCV vertex colors.
    pub fn set_chunk_vertex_colors(
        &mut self,
        chunk_index: usize,
        colors: Option<MccvChunk>,
    ) -> Result<bool> {
        if let Some(ref mccv) = colors
            && mccv.colors.len() != MccvChunk::COLOR_COUNT
        {
            return Err(AdtError::ValidationFailed(format!(
                "MCCV must contain {} vertex colors, got {}",
                MccvChunk::COLOR_COUNT,
                mccv.colors.len()
            )));
        }
        let chunk = self.shading_chunk_mut(chunk_index)?;
        let changed = match (&chunk.vertex_colors, &colors) {
            (None, None) => false,
            (Some(old), Some(new)) => old != new,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match colors {
            Some(mccv) => {
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCCV);
                chunk.header.flags.value |= MCCV_FLAG;
                chunk.vertex_colors = Some(mccv);
            }
            None => {
                chunk.vertex_colors = None;
                chunk.header.flags.value &= !MCCV_FLAG;
                chunk.header.ofs_mccv = 0;
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCCV);
            }
        }
        Ok(true)
    }

    /// Replace or remove a chunk's MCLV baked lighting values.
    ///
    /// MCLV is a Cataclysm+ chunk. Editing an existing MCLV chunk is allowed
    /// on any file; creating a new one requires Cataclysm or later.
    pub fn set_chunk_vertex_lighting(
        &mut self,
        chunk_index: usize,
        lighting: Option<MclvChunk>,
    ) -> Result<bool> {
        if let Some(ref mclv) = lighting
            && mclv.colors.len() != MclvChunk::VERTEX_COUNT
        {
            return Err(AdtError::ValidationFailed(format!(
                "MCLV must contain {} ARGB values, got {}",
                MclvChunk::VERTEX_COUNT,
                mclv.colors.len()
            )));
        }
        let has_existing = self
            .mcnk_chunks
            .get(chunk_index)
            .is_some_and(|chunk| chunk.vertex_lighting.is_some());
        if lighting.is_some() && !has_existing && self.version < AdtVersion::Cataclysm {
            return Err(AdtError::ValidationFailed(
                "MCLV baked lighting requires a Cataclysm or later ADT".to_string(),
            ));
        }
        let chunk = self.shading_chunk_mut(chunk_index)?;
        let changed = match (&chunk.vertex_lighting, &lighting) {
            (None, None) => false,
            (Some(old), Some(new)) => old != new,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match lighting {
            Some(mclv) => {
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCLV);
                chunk.vertex_lighting = Some(mclv);
            }
            None => {
                chunk.vertex_lighting = None;
                chunk.header.ofs_mclv = 0;
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCLV);
            }
        }
        Ok(true)
    }

    /// Replace or remove a monolithic/root chunk MCSH shadow map.
    pub fn set_chunk_shadow(
        &mut self,
        chunk_index: usize,
        shadow: Option<McshChunk>,
    ) -> Result<bool> {
        if let Some(ref shadow) = shadow {
            validate_shadow_size(shadow)?;
        }
        let chunk = self.shading_chunk_mut(chunk_index)?;
        let changed = match (&chunk.shadow, &shadow) {
            (None, None) => false,
            (Some(old), Some(new)) => old.shadow_map != new.shadow_map,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match shadow {
            Some(shadow) => {
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCSH);
                chunk.header.flags.value |= MCSH_FLAG;
                chunk.shadow = Some(shadow);
            }
            None => {
                chunk.shadow = None;
                chunk.header.flags.value &= !MCSH_FLAG;
                chunk.header.ofs_shadow = 0;
                chunk.header.size_shadow = 0;
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCSH);
            }
        }
        Ok(true)
    }
}

impl Tex0Adt {
    /// Replace or remove a split texture chunk's MCSH shadow map.
    pub fn set_chunk_shadow(
        &mut self,
        chunk_index: usize,
        shadow: Option<McshChunk>,
    ) -> Result<bool> {
        if let Some(ref shadow) = shadow {
            validate_shadow_size(shadow)?;
        }
        let Some(entry) = self
            .mcnk_textures
            .iter_mut()
            .find(|chunk| chunk.index == chunk_index)
        else {
            return Err(AdtError::ValidationFailed(format!(
                "texture companion has no chunk entry for MCNK {chunk_index}"
            )));
        };
        let changed = match (&entry.shadow, &shadow) {
            (None, None) => false,
            (Some(old), Some(new)) => old.shadow_map != new.shadow_map,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        entry.shadow = shadow;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::mcnk::VertexColor;
    use crate::chunks::{McinChunk, McnkChunk, McnkHeader};

    fn root(version: AdtVersion) -> RootAdt {
        RootAdt {
            version,
            mhdr: Default::default(),
            mcin: McinChunk::default(),
            textures: Vec::new(),
            models: Vec::new(),
            model_indices: Vec::new(),
            wmos: Vec::new(),
            wmo_indices: Vec::new(),
            doodad_placements: Vec::new(),
            wmo_placements: Vec::new(),
            mcnk_chunks: vec![McnkChunk {
                header: McnkHeader::default(),
                ..Default::default()
            }],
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

    #[test]
    fn mccv_toggles_flag_and_rejects_wrong_count() {
        let mut root = root(AdtVersion::WotLK);
        let mccv = MccvChunk {
            colors: vec![VertexColor::from_rgb(200, 100, 50); 145],
        };
        assert!(root.set_chunk_vertex_colors(0, Some(mccv)).unwrap());
        assert!(root.mcnk_chunks[0].header.flags.value & MCCV_FLAG != 0);
        assert!(root.set_chunk_vertex_colors(0, None).unwrap());
        assert!(root.mcnk_chunks[0].header.flags.value & MCCV_FLAG == 0);
        let bad = MccvChunk {
            colors: vec![VertexColor::default(); 144],
        };
        assert!(root.set_chunk_vertex_colors(0, Some(bad)).is_err());
    }

    #[test]
    fn mclv_requires_cataclysm_for_creation() {
        let mut wotlk = root(AdtVersion::WotLK);
        let lighting = MclvChunk {
            colors: vec![0xFF112233; 145],
        };
        assert!(
            wotlk
                .set_chunk_vertex_lighting(0, Some(lighting.clone()))
                .is_err()
        );
        let mut cata = root(AdtVersion::Cataclysm);
        assert!(cata.set_chunk_vertex_lighting(0, Some(lighting)).unwrap());
        assert!(cata.set_chunk_vertex_lighting(0, None).unwrap());
    }

    #[test]
    fn shadow_roundtrip_and_size_validation() {
        let mut root = root(AdtVersion::WotLK);
        let mut shadow = McshChunk::default();
        shadow.set_shadow(3, 4, true);
        assert!(root.set_chunk_shadow(0, Some(shadow.clone())).unwrap());
        assert!(root.mcnk_chunks[0].header.flags.value & MCSH_FLAG != 0);
        assert!(root.mcnk_chunks[0].shadow.is_some());
        let bad = McshChunk {
            shadow_map: vec![0; 100],
        };
        assert!(root.set_chunk_shadow(0, Some(bad)).is_err());
        assert!(root.set_chunk_shadow(0, None).unwrap());
        assert!(root.mcnk_chunks[0].header.flags.value & MCSH_FLAG == 0);
    }
}
