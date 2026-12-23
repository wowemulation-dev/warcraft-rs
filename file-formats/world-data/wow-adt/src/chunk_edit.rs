//! Chunk metadata, sound emitter, flight bounds, and blend mesh editing helpers.

use crate::api::RootAdt;
use crate::chunks::blend_mesh::{MbbbChunk, MbmhChunk, MbmiChunk, MbnvChunk};
use crate::chunks::mcnk::{CataclysmBlendChunk, McbbChunk, McseChunk};
use crate::chunks::MfboChunk;
use crate::chunk_id::ChunkId;
use crate::error::{AdtError, Result};
use crate::version::AdtVersion;

const HIGH_RES_HOLES_FLAG: u32 = 0x10000;
const MFBO_PRESENT_FLAG: u32 = 0x01;

/// Editable per-MCNK header metadata.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChunkMetadataSpec {
    /// AreaTable.dbc area id.
    pub area_id: Option<u32>,
    /// Raw MCNK flags. The high-resolution holes layout bit is managed
    /// separately and cannot be changed through this path.
    pub flags: Option<u32>,
    /// Predominant texture ids (16 packed bytes).
    pub pred_tex: Option<[u8; 16]>,
    /// No-effect doodad bitmap (8 packed bytes).
    pub no_effect_doodad: Option<[u8; 8]>,
}

impl RootAdt {
    fn chunk_mut(&mut self, chunk_index: usize) -> Result<&mut crate::chunks::McnkChunk> {
        self.mcnk_chunks.get_mut(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("ADT chunk index {chunk_index} is out of range"))
        })
    }

    /// Apply optional MCNK header metadata edits.
    pub fn set_chunk_metadata(
        &mut self,
        chunk_index: usize,
        spec: &ChunkMetadataSpec,
    ) -> Result<bool> {
        let chunk = self.chunk_mut(chunk_index)?;
        let mut changed = false;
        if let Some(area_id) = spec.area_id
            && chunk.header.area_id != area_id
        {
            chunk.header.area_id = area_id;
            changed = true;
        }
        if let Some(flags) = spec.flags {
            if (flags ^ chunk.header.flags.value) & HIGH_RES_HOLES_FLAG != 0 {
                return Err(AdtError::ValidationFailed(
                    "high_res_holes layout flag cannot be changed through chunk metadata"
                        .to_string(),
                ));
            }
            if chunk.header.flags.value != flags {
                chunk.header.flags.value = flags;
                changed = true;
            }
        }
        if let Some(pred_tex) = spec.pred_tex
            && chunk.header.pred_tex != pred_tex
        {
            chunk.header.pred_tex = pred_tex;
            changed = true;
        }
        if let Some(no_effect_doodad) = spec.no_effect_doodad
            && chunk.header.no_effect_doodad != no_effect_doodad
        {
            chunk.header.no_effect_doodad = no_effect_doodad;
            changed = true;
        }
        Ok(changed)
    }

    /// Replace or remove a chunk's MCSE sound emitters.
    ///
    /// `None` removes the subchunk and clears its header fields. Passing
    /// `Some` with no emitters writes an empty MCSE marker.
    pub fn set_chunk_sound_emitters(
        &mut self,
        chunk_index: usize,
        emitters: Option<McseChunk>,
    ) -> Result<bool> {
        if let Some(ref mcse) = emitters {
            validate_sound_emitters(self.version, mcse)?;
        }
        let chunk = self.chunk_mut(chunk_index)?;
        let changed = match &emitters {
            Some(mcse) => match &chunk.sound_emitters {
                Some(existing) => {
                    existing.emitters != mcse.emitters
                        || existing.legacy_emitters != mcse.legacy_emitters
                }
                None => true,
            },
            None => chunk.sound_emitters.is_some(),
        };
        if !changed {
            return Ok(false);
        }
        match emitters {
            Some(mcse) => {
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCSE);
                chunk.header.n_snd_emitters = mcse.count() as u32;
                chunk.sound_emitters = Some(mcse);
            }
            None => {
                chunk.sound_emitters = None;
                chunk.header.ofs_snd_emitters = 0;
                chunk.header.n_snd_emitters = 0;
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCSE);
                chunk.subchunk_order.retain(|id| *id != ChunkId::MCSE);
            }
        }
        Ok(true)
    }

    /// Replace or remove MFBO flight bounds.
    ///
    /// MFBO is available from TBC onward. The MHDR MFBO-present flag is kept
    /// in sync so split and monolithic serializers agree on the header.
    pub fn set_flight_bounds(&mut self, bounds: Option<MfboChunk>) -> Result<bool> {
        if bounds.is_some() && self.version < AdtVersion::TBC {
            return Err(AdtError::ValidationFailed(
                "MFBO flight bounds require a TBC or later ADT".to_string(),
            ));
        }
        let changed = match (&self.flight_bounds, &bounds) {
            (None, None) => false,
            (Some(old), Some(new)) => {
                old.max_plane != new.max_plane || old.min_plane != new.min_plane
            }
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match &bounds {
            Some(_) => {
                self.mhdr.flags |= MFBO_PRESENT_FLAG;
                self.extra_chunks.retain(|(id, _)| *id != ChunkId::MFBO);
            }
            None => {
                self.mhdr.flags &= !MFBO_PRESENT_FLAG;
                self.extra_chunks.retain(|(id, _)| *id != ChunkId::MFBO);
            }
        }
        self.flight_bounds = bounds;
        Ok(true)
    }

    /// Replace or remove a Cataclysm per-MCNK MCBB/MCBI/MCBV blend mesh.
    pub fn set_cataclysm_blend(
        &mut self,
        chunk_index: usize,
        blend: Option<CataclysmBlendChunk>,
    ) -> Result<bool> {
        if blend.is_some() && self.version < AdtVersion::Cataclysm {
            return Err(AdtError::ValidationFailed(
                "per-chunk MCBB/MCBI/MCBV blend meshes require a Cataclysm or later ADT"
                    .to_string(),
            ));
        }
        if let Some(ref value) = blend {
            validate_cataclysm_blend(value)?;
        }
        let chunk = self.chunk_mut(chunk_index)?;
        let changed = match (&chunk.cataclysm_blend, &blend) {
            (None, None) => false,
            (Some(old), Some(new)) => old != new,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match blend {
            Some(blend) => {
                chunk.blend_batches = None;
                chunk.cataclysm_blend = Some(blend);
            }
            None => {
                chunk.cataclysm_blend = None;
                chunk.extra_subchunks.retain(|(id, _)| {
                    !matches!(*id, ChunkId::MCBB | ChunkId::MCBI | ChunkId::MCBV)
                });
                chunk
                    .subchunk_order
                    .retain(|id| !matches!(*id, ChunkId::MCBI | ChunkId::MCBV));
            }
        }
        Ok(true)
    }

    /// Replace or remove the MoP root MBMH/MBBB/MBNV/MBMI blend mesh system.
    ///
    /// All four chunks are mandatory together. Pass `None` for `headers` to
    /// remove the complete system; other arguments must also be `None`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_blend_mesh_system(
        &mut self,
        headers: Option<MbmhChunk>,
        bounds: Option<MbbbChunk>,
        vertices: Option<MbnvChunk>,
        indices: Option<MbmiChunk>,
    ) -> Result<bool> {
        let any = headers.is_some() || bounds.is_some() || vertices.is_some() || indices.is_some();
        if !any {
            let changed = self.blend_mesh_headers.is_some()
                || self.blend_mesh_bounds.is_some()
                || self.blend_mesh_vertices.is_some()
                || self.blend_mesh_indices.is_some();
            if changed {
                self.blend_mesh_headers = None;
                self.blend_mesh_bounds = None;
                self.blend_mesh_vertices = None;
                self.blend_mesh_indices = None;
            }
            for id in [ChunkId::MBMH, ChunkId::MBBB, ChunkId::MBNV, ChunkId::MBMI] {
                self.extra_chunks.retain(|(entry, _)| *entry != id);
            }
            return Ok(changed);
        }
        if self.version < AdtVersion::MoP {
            return Err(AdtError::ValidationFailed(
                "MBMH/MBBB/MBNV/MBMI blend mesh chunks require a MoP ADT".to_string(),
            ));
        }
        let (Some(headers), Some(bounds), Some(vertices), Some(indices)) =
            (headers, bounds, vertices, indices)
        else {
            return Err(AdtError::ValidationFailed(
                "MoP blend mesh system requires MBMH, MBBB, MBNV, and MBMI together".to_string(),
            ));
        };
        validate_blend_mesh_system(&headers, &bounds, &vertices, &indices)?;
        let changed = self.blend_mesh_headers.as_ref() != Some(&headers)
            || self.blend_mesh_bounds.as_ref() != Some(&bounds)
            || self.blend_mesh_vertices.as_ref() != Some(&vertices)
            || self.blend_mesh_indices.as_ref() != Some(&indices);
        if changed {
            for id in [ChunkId::MBMH, ChunkId::MBBB, ChunkId::MBNV, ChunkId::MBMI] {
                self.extra_chunks.retain(|(entry, _)| *entry != id);
            }
            self.blend_mesh_headers = Some(headers);
            self.blend_mesh_bounds = Some(bounds);
            self.blend_mesh_vertices = Some(vertices);
            self.blend_mesh_indices = Some(indices);
        }
        Ok(changed)
    }

    /// Replace or remove one chunk's MoP MCBB blend batches.
    pub fn set_chunk_blend_batches(
        &mut self,
        chunk_index: usize,
        batches: Option<McbbChunk>,
    ) -> Result<bool> {
        if batches.is_some() && self.version < AdtVersion::MoP {
            return Err(AdtError::ValidationFailed(
                "MoP MCBB blend batches require a MoP ADT".to_string(),
            ));
        }
        if let Some(ref mcbb) = batches {
            if mcbb.batches.is_empty() {
                return Err(AdtError::ValidationFailed(
                    "MCBB batch list must not be empty; pass None to remove it".to_string(),
                ));
            }
            let Some(headers) = &self.blend_mesh_headers else {
                return Err(AdtError::ValidationFailed(
                    "MCBB batches require the root MBMH blend mesh headers".to_string(),
                ));
            };
            validate_blend_batches(mcbb, &headers.entries)?;
        }
        let chunk = self.chunk_mut(chunk_index)?;
        let changed = match (&chunk.blend_batches, &batches) {
            (None, None) => false,
            (Some(old), Some(new)) => old != new,
            _ => true,
        };
        if !changed {
            return Ok(false);
        }
        match batches {
            Some(batches) => {
                chunk.cataclysm_blend = None;
                chunk.extra_subchunks.retain(|(id, _)| *id != ChunkId::MCBB);
                chunk.blend_batches = Some(batches);
            }
            None => {
                chunk.blend_batches = None;
                chunk.extra_subchunks.retain(|(id, _)| {
                    !matches!(*id, ChunkId::MCBB | ChunkId::MCBI | ChunkId::MCBV)
                });
                chunk.subchunk_order.retain(|id| *id != ChunkId::MCBB);
            }
        }
        Ok(true)
    }
}

fn validate_sound_emitters(version: AdtVersion, mcse: &McseChunk) -> Result<()> {
    if !mcse.emitters.is_empty() && !mcse.legacy_emitters.is_empty() {
        return Err(AdtError::ValidationFailed(
            "MCSE cannot mix modern and legacy sound emitter entries".to_string(),
        ));
    }
    if !mcse.legacy_emitters.is_empty() && version >= AdtVersion::WotLK {
        return Err(AdtError::ValidationFailed(
            "WotLK+ MCSE uses the modern 28-byte sound emitter layout".to_string(),
        ));
    }
    if !mcse.emitters.is_empty() && version <= AdtVersion::VanillaLate {
        return Err(AdtError::ValidationFailed(
            "Vanilla MCSE uses the legacy 52-byte sound emitter layout".to_string(),
        ));
    }
    for emitter in &mcse.emitters {
        if !emitter.position.iter().all(|value| value.is_finite())
            || !emitter.size_min.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(
                "MCSE sound emitter position/size must be finite".to_string(),
            ));
        }
    }
    for emitter in &mcse.legacy_emitters {
        let values = [
            emitter.min_distance,
            emitter.max_distance,
            emitter.cutoff_distance,
        ];
        if !emitter.position.iter().all(|value| value.is_finite())
            || !values.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(
                "legacy MCSE emitter position/distances must be finite".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_cataclysm_blend(blend: &CataclysmBlendChunk) -> Result<()> {
    let count = usize::try_from(blend.batch.count).map_err(|_| {
        AdtError::ValidationFailed("Cataclysm blend vertex count is out of range".to_string())
    })?;
    if count == 0 {
        return Err(AdtError::ValidationFailed(
            "Cataclysm blend mesh requires at least one vertex".to_string(),
        ));
    }
    if blend.indices.len() != count || blend.vertices.len() != count {
        return Err(AdtError::ValidationFailed(format!(
            "Cataclysm blend count {count} does not match {} indices and {} vertices",
            blend.indices.len(),
            blend.vertices.len()
        )));
    }
    for vertex in &blend.vertices {
        if !vertex.position.iter().all(|value| value.is_finite())
            || !vertex.normal.iter().all(|value| value.is_finite())
            || !vertex.weight.is_finite()
        {
            return Err(AdtError::ValidationFailed(
                "Cataclysm blend vertex position/normal/weight must be finite".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_blend_mesh_system(
    headers: &MbmhChunk,
    bounds: &MbbbChunk,
    vertices: &MbnvChunk,
    indices: &MbmiChunk,
) -> Result<()> {
    if headers.entries.is_empty() {
        return Err(AdtError::ValidationFailed(
            "MBMH blend mesh header list must not be empty".to_string(),
        ));
    }
    if headers.entries.len() != bounds.entries.len() {
        return Err(AdtError::ValidationFailed(format!(
            "MBBB has {} bounds entries for {} MBMH entries",
            bounds.entries.len(),
            headers.entries.len()
        )));
    }
    if !indices.indices.len().is_multiple_of(3) {
        return Err(AdtError::ValidationFailed(format!(
            "MBMI index count {} is not divisible by 3",
            indices.indices.len()
        )));
    }
    for (header_index, header) in headers.entries.iter().enumerate() {
        let vertex_start = header.mbnv_start as usize;
        let vertex_count = header.mbnv_count as usize;
        if vertex_start
            .checked_add(vertex_count)
            .is_none_or(|end| end > vertices.vertices.len())
        {
            return Err(AdtError::ValidationFailed(format!(
                "MBMH entry {header_index} vertex range {}..{} exceeds {} MBNV vertices",
                header.mbnv_start,
                header.mbnv_start.saturating_add(header.mbnv_count),
                vertices.vertices.len()
            )));
        }
        let index_start = header.mbmi_start as usize;
        let index_count = header.mbmi_count as usize;
        if index_start
            .checked_add(index_count)
            .is_none_or(|end| end > indices.indices.len())
        {
            return Err(AdtError::ValidationFailed(format!(
                "MBMH entry {header_index} index range {}..{} exceeds {} MBMI indices",
                header.mbmi_start,
                header.mbmi_start.saturating_add(header.mbmi_count),
                indices.indices.len()
            )));
        }
        let entry = &bounds.entries[header_index];
        if !entry.min.iter().all(|value| value.is_finite())
            || !entry.max.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(format!(
                "MBBB entry {header_index} bounds must be finite"
            )));
        }
    }
    for vertex in &vertices.vertices {
        if !vertex.position.iter().all(|value| value.is_finite())
            || !vertex.normal.iter().all(|value| value.is_finite())
            || !vertex.uv.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(
                "MBNV blend vertex position/normal/uv must be finite".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_blend_batches(
    batches: &McbbChunk,
    headers: &[crate::chunks::blend_mesh::MbmhEntry],
) -> Result<()> {
    for (batch_index, batch) in batches.batches.iter().enumerate() {
        let Some(header) = headers.get(batch.mbmh_index as usize) else {
            return Err(AdtError::ValidationFailed(format!(
                "MCBB batch {batch_index} references missing MBMH index {}",
                batch.mbmh_index
            )));
        };
        if batch
            .index_first
            .checked_add(batch.index_count)
            .is_none_or(|end| end > header.mbmi_count)
        {
            return Err(AdtError::ValidationFailed(format!(
                "MCBB batch {batch_index} index range exceeds MBMH entry {}",
                batch.mbmh_index
            )));
        }
        if batch
            .vertex_first
            .checked_add(batch.vertex_count)
            .is_none_or(|end| end > header.mbnv_count)
        {
            return Err(AdtError::ValidationFailed(format!(
                "MCBB batch {batch_index} vertex range exceeds MBMH entry {}",
                batch.mbmh_index
            )));
        }
        if !batch.index_count.is_multiple_of(3) {
            return Err(AdtError::ValidationFailed(format!(
                "MCBB batch {batch_index} index count must be divisible by 3"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::blend_mesh::{MbbbEntry, MbmhChunk, MbmhEntry, MbmiChunk, MbnvChunk, MbnvVertex};
    use crate::chunks::mcnk::{
        BlendBatch, CataclysmBlendBatch, CataclysmBlendChunk, CataclysmBlendVertex,
        LegacySoundEmitter, SoundEmitter,
    };
    use crate::chunks::{McinChunk, McnkChunk};

    fn test_root(version: AdtVersion) -> RootAdt {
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
            mcnk_chunks: vec![McnkChunk::default()],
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
    fn chunk_metadata_updates_and_protects_high_res_holes() {
        let mut root = test_root(AdtVersion::WotLK);
        let spec = ChunkMetadataSpec {
            area_id: Some(1519),
            flags: Some(0x02),
            pred_tex: Some([7; 16]),
            no_effect_doodad: Some([3; 8]),
        };
        assert!(root.set_chunk_metadata(0, &spec).unwrap());
        let header = &root.mcnk_chunks[0].header;
        assert_eq!(header.area_id, 1519);
        assert_eq!(header.flags.value, 0x02);
        assert_eq!(header.pred_tex, [7; 16]);
        assert_eq!(header.no_effect_doodad, [3; 8]);
        assert!(!root.set_chunk_metadata(0, &spec).unwrap());
        let bad = ChunkMetadataSpec {
            flags: Some(0x10002),
            ..Default::default()
        };
        assert!(root.set_chunk_metadata(0, &bad).is_err());
    }

    #[test]
    fn flight_bounds_tracks_mfbo_flag_and_version() {
        let mut root = test_root(AdtVersion::WotLK);
        let bounds = MfboChunk {
            max_plane: [10; 9],
            min_plane: [-10; 9],
        };
        assert!(root.set_flight_bounds(Some(bounds)).unwrap());
        assert!(root.mhdr.flags & 0x01 != 0);
        assert!(root.set_flight_bounds(None).unwrap());
        assert!(root.mhdr.flags & 0x01 == 0);
        let mut vanilla = test_root(AdtVersion::VanillaEarly);
        assert!(vanilla.set_flight_bounds(Some(bounds)).is_err());
    }

    #[test]
    fn sound_emitters_validate_layout_and_header_count() {
        let mut root = test_root(AdtVersion::WotLK);
        let mcse = McseChunk {
            emitters: vec![SoundEmitter {
                sound_entry_id: 42,
                position: [1.0, 2.0, 3.0],
                size_min: [4.0, 5.0, 6.0],
                _padding: [],
            }],
            legacy_emitters: Vec::new(),
        };
        assert!(root.set_chunk_sound_emitters(0, Some(mcse)).unwrap());
        assert_eq!(root.mcnk_chunks[0].header.n_snd_emitters, 1);
        assert!(root.set_chunk_sound_emitters(0, None).unwrap());
        assert_eq!(root.mcnk_chunks[0].header.n_snd_emitters, 0);
        let legacy = McseChunk {
            emitters: Vec::new(),
            legacy_emitters: vec![LegacySoundEmitter::default()],
        };
        assert!(root.set_chunk_sound_emitters(0, Some(legacy)).is_err());
        let mut vanilla = test_root(AdtVersion::VanillaEarly);
        assert!(
            vanilla
                .set_chunk_sound_emitters(
                    0,
                    Some(McseChunk {
                        emitters: Vec::new(),
                        legacy_emitters: vec![LegacySoundEmitter::default()],
                    })
                )
                .unwrap()
        );
    }

    fn blend_system() -> (MbmhChunk, MbbbChunk, MbnvChunk, MbmiChunk) {
        let headers = MbmhChunk {
            entries: vec![MbmhEntry {
                map_object_id: 7,
                texture_id: 0,
                unknown: 0,
                mbmi_count: 3,
                mbnv_count: 3,
                mbmi_start: 0,
                mbnv_start: 0,
            }],
        };
        let bounds = MbbbChunk {
            entries: vec![MbbbEntry {
                map_object_id: 7,
                min: [0.0; 3],
                max: [1.0; 3],
            }],
        };
        let vertices = MbnvChunk {
            vertices: vec![
                MbnvVertex {
                    position: [0.0; 3],
                    normal: [0.0, 1.0, 0.0],
                    uv: [0.0; 2],
                    color: [[0; 4]; 3],
                };
                3
            ],
        };
        let indices = MbmiChunk {
            indices: vec![0, 1, 2],
        };
        (headers, bounds, vertices, indices)
    }

    #[test]
    fn blend_mesh_validation_checks_ranges_and_versions() {
        let mut root = test_root(AdtVersion::MoP);
        let (headers, bounds, vertices, indices) = blend_system();
        assert!(
            root.set_blend_mesh_system(
                Some(headers.clone()),
                Some(bounds.clone()),
                Some(vertices.clone()),
                Some(indices.clone())
            )
            .unwrap()
        );
        let batches = McbbChunk {
            batches: vec![BlendBatch {
                mbmh_index: 0,
                index_count: 3,
                index_first: 0,
                vertex_count: 3,
                vertex_first: 0,
            }],
        };
        assert!(root.set_chunk_blend_batches(0, Some(batches)).unwrap());
        assert!(
            root.set_chunk_blend_batches(
                0,
                Some(McbbChunk {
                    batches: vec![BlendBatch {
                        mbmh_index: 2,
                        ..Default::default()
                    }],
                })
            )
            .is_err()
        );
        assert!(
            root.set_blend_mesh_system(
                Some(MbmhChunk {
                    entries: Vec::new()
                }),
                Some(bounds),
                Some(vertices),
                Some(indices)
            )
            .is_err()
        );
        let mut cata = test_root(AdtVersion::Cataclysm);
        let blend = CataclysmBlendChunk {
            batch: CataclysmBlendBatch {
                map_object_id: 5,
                count: 3,
            },
            indices: vec![0, 1, 2],
            vertices: vec![CataclysmBlendVertex::default(); 3],
        };
        assert!(cata.set_cataclysm_blend(0, Some(blend)).unwrap());
        let mut wotlk = test_root(AdtVersion::WotLK);
        assert!(
            wotlk
                .set_cataclysm_blend(
                    0,
                    Some(CataclysmBlendChunk {
                        batch: CataclysmBlendBatch {
                            map_object_id: 1,
                            count: 1,
                        },
                        indices: vec![0],
                        vertices: vec![CataclysmBlendVertex::default()],
                    })
                )
                .is_err()
        );
    }
}
