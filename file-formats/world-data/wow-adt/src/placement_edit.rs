//! Placement table editing helpers for monolithic and split ADT files.

use crate::api::{McnkChunkObject, Obj0Adt, RootAdt, resolve_name};
use crate::chunks::mcnk::McrfChunk;
use crate::chunks::{DoodadPlacement, WmoPlacement};
use crate::error::{AdtError, Result};
use crate::terrain::TERRAIN_CHUNK_SIZE;

fn ensure_name(names: &mut Vec<String>, indices: &mut Vec<u32>, name: &str) -> Result<u32> {
    if name.is_empty() {
        return Err(AdtError::ValidationFailed(
            "placement asset name must not be empty".to_string(),
        ));
    }
    if name.contains('\0') {
        return Err(AdtError::ValidationFailed(
            "placement asset name must not contain a null byte".to_string(),
        ));
    }
    for id in 0..indices.len() as u32 {
        if resolve_name(names, indices, id) == Some(name) {
            return Ok(id);
        }
    }
    let offset: usize = names.iter().map(|value| value.len() + 1).sum();
    let offset = u32::try_from(offset).map_err(|_| {
        AdtError::ValidationFailed("model name table exceeds u32 offset range".to_string())
    })?;
    names.push(name.to_string());
    indices.push(offset);
    u32::try_from(names.len() - 1)
        .map_err(|_| AdtError::ValidationFailed("model name table exceeds u32 range".to_string()))
}

fn validate_doodad_values(placement: &DoodadPlacement) -> Result<()> {
    if !placement.position.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "doodad placement position must be finite".to_string(),
        ));
    }
    if !placement.rotation.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "doodad placement rotation must be finite".to_string(),
        ));
    }
    Ok(())
}

fn validate_wmo_values(placement: &WmoPlacement) -> Result<()> {
    if !placement.position.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "WMO placement position must be finite".to_string(),
        ));
    }
    if !placement.rotation.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "WMO placement rotation must be finite".to_string(),
        ));
    }
    if !placement.extents_min.iter().all(|value| value.is_finite())
        || !placement.extents_max.iter().all(|value| value.is_finite())
    {
        return Err(AdtError::ValidationFailed(
            "WMO placement extents must be finite".to_string(),
        ));
    }
    Ok(())
}

fn next_unique_id(doodads: &[DoodadPlacement], wmos: &[WmoPlacement]) -> Result<u32> {
    let max = doodads
        .iter()
        .map(|placement| placement.unique_id)
        .chain(wmos.iter().map(|placement| placement.unique_id))
        .filter(|&id| id != u32::MAX)
        .max()
        .unwrap_or(0);
    max.checked_add(1).ok_or_else(|| {
        AdtError::ValidationFailed("no unused placement unique ID available".to_string())
    })
}

fn validate_unique_id(
    doodads: &[DoodadPlacement],
    wmos: &[WmoPlacement],
    unique_id: u32,
    skip_doodad: Option<usize>,
    skip_wmo: Option<usize>,
) -> Result<()> {
    let duplicate =
        doodads.iter().enumerate().any(|(index, placement)| {
            Some(index) != skip_doodad && placement.unique_id == unique_id
        }) || wmos
            .iter()
            .enumerate()
            .any(|(index, placement)| Some(index) != skip_wmo && placement.unique_id == unique_id);
    if duplicate {
        return Err(AdtError::ValidationFailed(format!(
            "placement unique ID {unique_id} is already in use"
        )));
    }
    Ok(())
}

fn resolve_unique_id(
    doodads: &[DoodadPlacement],
    wmos: &[WmoPlacement],
    requested: Option<u32>,
    skip_doodad: Option<usize>,
    skip_wmo: Option<usize>,
) -> Result<u32> {
    match requested {
        Some(id) => {
            validate_unique_id(doodads, wmos, id, skip_doodad, skip_wmo)?;
            Ok(id)
        }
        None => next_unique_id(doodads, wmos),
    }
}

fn root_doodad_refs(chunk: &crate::chunks::McnkChunk) -> Vec<u32> {
    if let Some(refs) = &chunk.refs {
        refs.doodad_refs(chunk.header.n_doodad_refs as usize)
            .to_vec()
    } else if let Some(refs) = &chunk.doodad_refs {
        refs.doodad_refs.clone()
    } else {
        Vec::new()
    }
}

fn root_wmo_refs(chunk: &crate::chunks::McnkChunk) -> Vec<u32> {
    if let Some(refs) = &chunk.refs {
        refs.wmo_refs(chunk.header.n_doodad_refs as usize).to_vec()
    } else if let Some(refs) = &chunk.wmo_refs {
        refs.wmo_refs.clone()
    } else {
        Vec::new()
    }
}

fn set_root_refs(chunk: &mut crate::chunks::McnkChunk, doodads: Vec<u32>, wmos: Vec<u32>) {
    chunk.header.n_doodad_refs = doodads.len() as u32;
    chunk.header.n_map_obj_refs = wmos.len() as u32;
    chunk.doodad_refs = None;
    chunk.wmo_refs = None;
    if doodads.is_empty() && wmos.is_empty() {
        chunk.refs = None;
    } else {
        let mut references = doodads;
        references.extend(wmos);
        chunk.refs = Some(McrfChunk { references });
    }
}

fn ensure_object_chunk(
    chunks: &mut Vec<McnkChunkObject>,
    index: usize,
) -> Result<&mut McnkChunkObject> {
    if index >= 256 {
        return Err(AdtError::ValidationFailed(format!(
            "object chunk index {index} exceeds the 16x16 grid"
        )));
    }
    while chunks.len() <= index {
        let next = chunks.len();
        chunks.push(McnkChunkObject {
            index: next,
            doodad_refs: Vec::new(),
            wmo_refs: Vec::new(),
        });
    }
    Ok(&mut chunks[index])
}

impl RootAdt {
    /// Return an existing model-name ID or append the filename to MMDX/MMID.
    pub fn ensure_model_name(&mut self, name: &str) -> Result<u32> {
        ensure_name(&mut self.models, &mut self.model_indices, name)
    }

    /// Return an existing WMO-name ID or append the filename to MWMO/MWID.
    pub fn ensure_wmo_name(&mut self, name: &str) -> Result<u32> {
        ensure_name(&mut self.wmos, &mut self.wmo_indices, name)
    }

    /// Allocate the next placement unique ID.
    pub fn next_placement_unique_id(&self) -> Result<u32> {
        next_unique_id(&self.doodad_placements, &self.wmo_placements)
    }

    /// Find the terrain chunk whose footprint contains or is nearest to a world position.
    #[must_use]
    pub fn chunk_index_for_position(&self, position: [f32; 3]) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (index, chunk) in self.mcnk_chunks.iter().enumerate() {
            let origin = chunk.header.position;
            let min_x = origin[0] - TERRAIN_CHUNK_SIZE;
            let min_y = origin[1] - TERRAIN_CHUNK_SIZE;
            let dx = if position[0] < min_x {
                min_x - position[0]
            } else if position[0] > origin[0] {
                position[0] - origin[0]
            } else {
                0.0
            };
            let dy = if position[1] < min_y {
                min_y - position[1]
            } else if position[1] > origin[1] {
                position[1] - origin[1]
            } else {
                0.0
            };
            let distance = dx * dx + dy * dy;
            if distance == 0.0 {
                return Some(index);
            }
            if best.is_none_or(|(_, best_distance)| distance < best_distance) {
                best = Some((index, distance));
            }
        }
        best.map(|(index, _)| index)
    }

    /// Add an M2 placement, updating MMDX/MMID and the chunk reference list.
    pub fn add_doodad_placement(
        &mut self,
        name: &str,
        mut placement: DoodadPlacement,
        unique_id: Option<u32>,
    ) -> Result<usize> {
        validate_doodad_values(&placement)?;
        placement.name_id = self.ensure_model_name(name)?;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let chunk_index = self
            .chunk_index_for_position(placement.position)
            .ok_or_else(|| {
                AdtError::ValidationFailed("ADT has no terrain chunks for placement".to_string())
            })?;
        let index = self.doodad_placements.len();
        self.doodad_placements.push(placement);
        let chunk = self.mcnk_chunks.get_mut(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("ADT chunk index {chunk_index} is out of range"))
        })?;
        let mut doodads = root_doodad_refs(chunk);
        doodads.push(index as u32);
        let wmos = root_wmo_refs(chunk);
        set_root_refs(chunk, doodads, wmos);
        Ok(index)
    }

    /// Add a WMO placement, updating MWMO/MWID and the chunk reference list.
    pub fn add_wmo_placement(
        &mut self,
        name: &str,
        mut placement: WmoPlacement,
        unique_id: Option<u32>,
    ) -> Result<usize> {
        validate_wmo_values(&placement)?;
        placement.name_id = self.ensure_wmo_name(name)?;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let chunk_index = self
            .chunk_index_for_position(placement.position)
            .ok_or_else(|| {
                AdtError::ValidationFailed("ADT has no terrain chunks for placement".to_string())
            })?;
        let index = self.wmo_placements.len();
        self.wmo_placements.push(placement);
        let chunk = self.mcnk_chunks.get_mut(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("ADT chunk index {chunk_index} is out of range"))
        })?;
        let doodads = root_doodad_refs(chunk);
        let mut wmos = root_wmo_refs(chunk);
        wmos.push(index as u32);
        set_root_refs(chunk, doodads, wmos);
        Ok(index)
    }

    /// Replace an M2 placement in place and relocate its chunk reference when needed.
    pub fn replace_doodad_placement(
        &mut self,
        index: usize,
        mut placement: DoodadPlacement,
    ) -> Result<()> {
        validate_doodad_values(&placement)?;
        let old = *self.doodad_placements.get(index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("doodad placement {index} is out of range"))
        })?;
        placement.name_id = old.name_id;
        placement.flags = (placement.flags & !0x40) | (old.flags & 0x40);
        validate_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            placement.unique_id,
            Some(index),
            None,
        )?;
        let old_chunk = self.chunk_index_for_position(old.position);
        let new_chunk = self.chunk_index_for_position(placement.position);
        self.doodad_placements[index] = placement;
        if old_chunk != new_chunk {
            for (chunk_index, chunk) in self.mcnk_chunks.iter_mut().enumerate() {
                let mut doodads = root_doodad_refs(chunk);
                if !doodads.contains(&(index as u32)) && Some(chunk_index) != new_chunk {
                    continue;
                }
                doodads.retain(|&reference| reference != index as u32);
                let wmos = root_wmo_refs(chunk);
                set_root_refs(chunk, doodads, wmos);
            }
            if let Some(new_chunk) = new_chunk {
                let chunk = self.mcnk_chunks.get_mut(new_chunk).ok_or_else(|| {
                    AdtError::ValidationFailed(format!(
                        "ADT chunk index {new_chunk} is out of range"
                    ))
                })?;
                let mut doodads = root_doodad_refs(chunk);
                doodads.push(index as u32);
                let wmos = root_wmo_refs(chunk);
                set_root_refs(chunk, doodads, wmos);
            }
        }
        Ok(())
    }

    /// Replace a WMO placement in place and relocate its chunk reference when needed.
    pub fn replace_wmo_placement(
        &mut self,
        index: usize,
        mut placement: WmoPlacement,
    ) -> Result<()> {
        validate_wmo_values(&placement)?;
        let old = *self.wmo_placements.get(index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("WMO placement {index} is out of range"))
        })?;
        placement.name_id = old.name_id;
        placement.flags = (placement.flags & !0x8) | (old.flags & 0x8);
        validate_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            placement.unique_id,
            None,
            Some(index),
        )?;
        let old_chunk = self.chunk_index_for_position(old.position);
        let new_chunk = self.chunk_index_for_position(placement.position);
        self.wmo_placements[index] = placement;
        if old_chunk != new_chunk {
            for (chunk_index, chunk) in self.mcnk_chunks.iter_mut().enumerate() {
                let mut wmos = root_wmo_refs(chunk);
                let has_reference = wmos.contains(&(index as u32));
                if !has_reference && Some(chunk_index) != new_chunk {
                    continue;
                }
                wmos.retain(|&reference| reference != index as u32);
                let doodads = root_doodad_refs(chunk);
                set_root_refs(chunk, doodads, wmos);
            }
            if let Some(new_chunk) = new_chunk {
                let chunk = self.mcnk_chunks.get_mut(new_chunk).ok_or_else(|| {
                    AdtError::ValidationFailed(format!(
                        "ADT chunk index {new_chunk} is out of range"
                    ))
                })?;
                let doodads = root_doodad_refs(chunk);
                let mut wmos = root_wmo_refs(chunk);
                wmos.push(index as u32);
                set_root_refs(chunk, doodads, wmos);
            }
        }
        Ok(())
    }

    /// Remove an M2 placement and renumber surviving chunk references.
    pub fn remove_doodad_placement(&mut self, index: usize) -> Result<DoodadPlacement> {
        if index >= self.doodad_placements.len() {
            return Err(AdtError::ValidationFailed(format!(
                "doodad placement {index} is out of range"
            )));
        }
        let removed = self.doodad_placements.remove(index);
        for chunk in &mut self.mcnk_chunks {
            let mut doodads = root_doodad_refs(chunk);
            let before = doodads.clone();
            doodads.retain(|&reference| reference != index as u32);
            for reference in &mut doodads {
                if *reference > index as u32 {
                    *reference -= 1;
                }
            }
            if doodads != before {
                let wmos = root_wmo_refs(chunk);
                set_root_refs(chunk, doodads, wmos);
            }
        }
        Ok(removed)
    }

    /// Remove a WMO placement and renumber surviving chunk references.
    pub fn remove_wmo_placement(&mut self, index: usize) -> Result<WmoPlacement> {
        if index >= self.wmo_placements.len() {
            return Err(AdtError::ValidationFailed(format!(
                "WMO placement {index} is out of range"
            )));
        }
        let removed = self.wmo_placements.remove(index);
        for chunk in &mut self.mcnk_chunks {
            let mut wmos = root_wmo_refs(chunk);
            let before = wmos.clone();
            wmos.retain(|&reference| reference != index as u32);
            for reference in &mut wmos {
                if *reference > index as u32 {
                    *reference -= 1;
                }
            }
            if wmos != before {
                let doodads = root_doodad_refs(chunk);
                set_root_refs(chunk, doodads, wmos);
            }
        }
        Ok(removed)
    }
}

impl Obj0Adt {
    /// Return an existing model-name ID or append the filename to MMDX/MMID.
    pub fn ensure_model_name(&mut self, name: &str) -> Result<u32> {
        ensure_name(&mut self.models, &mut self.model_indices, name)
    }

    /// Return an existing WMO-name ID or append the filename to MWMO/MWID.
    pub fn ensure_wmo_name(&mut self, name: &str) -> Result<u32> {
        ensure_name(&mut self.wmos, &mut self.wmo_indices, name)
    }

    /// Allocate the next placement unique ID.
    pub fn next_placement_unique_id(&self) -> Result<u32> {
        next_unique_id(&self.doodad_placements, &self.wmo_placements)
    }

    /// Add an M2 placement and reference it from the supplied object chunk.
    pub fn add_doodad_placement(
        &mut self,
        name: &str,
        mut placement: DoodadPlacement,
        unique_id: Option<u32>,
        chunk_index: usize,
    ) -> Result<usize> {
        validate_doodad_values(&placement)?;
        placement.name_id = self.ensure_model_name(name)?;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let index = self.doodad_placements.len();
        self.doodad_placements.push(placement);
        let chunk = ensure_object_chunk(&mut self.mcnk_objects, chunk_index)?;
        if !chunk.doodad_refs.contains(&(index as u32)) {
            chunk.doodad_refs.push(index as u32);
        }
        Ok(index)
    }

    /// Add a WMO placement and reference it from the supplied object chunk.
    pub fn add_wmo_placement(
        &mut self,
        name: &str,
        mut placement: WmoPlacement,
        unique_id: Option<u32>,
        chunk_index: usize,
    ) -> Result<usize> {
        validate_wmo_values(&placement)?;
        placement.name_id = self.ensure_wmo_name(name)?;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let index = self.wmo_placements.len();
        self.wmo_placements.push(placement);
        let chunk = ensure_object_chunk(&mut self.mcnk_objects, chunk_index)?;
        if !chunk.wmo_refs.contains(&(index as u32)) {
            chunk.wmo_refs.push(index as u32);
        }
        Ok(index)
    }

    /// Add a FileDataID-backed M2 placement and reference it from the
    /// supplied object chunk.
    pub fn add_doodad_placement_file_data_id(
        &mut self,
        file_data_id: u32,
        mut placement: DoodadPlacement,
        unique_id: Option<u32>,
        chunk_index: usize,
    ) -> Result<usize> {
        validate_doodad_values(&placement)?;
        if file_data_id == 0 {
            return Err(AdtError::ValidationFailed(
                "M2 placement FileDataID must be non-zero".to_string(),
            ));
        }
        placement.name_id = file_data_id;
        placement.flags |= 0x40;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let index = self.doodad_placements.len();
        self.doodad_placements.push(placement);
        let chunk = ensure_object_chunk(&mut self.mcnk_objects, chunk_index)?;
        if !chunk.doodad_refs.contains(&(index as u32)) {
            chunk.doodad_refs.push(index as u32);
        }
        Ok(index)
    }

    /// Add a FileDataID-backed WMO placement and reference it from the
    /// supplied object chunk.
    pub fn add_wmo_placement_file_data_id(
        &mut self,
        file_data_id: u32,
        mut placement: WmoPlacement,
        unique_id: Option<u32>,
        chunk_index: usize,
    ) -> Result<usize> {
        validate_wmo_values(&placement)?;
        if file_data_id == 0 {
            return Err(AdtError::ValidationFailed(
                "WMO placement FileDataID must be non-zero".to_string(),
            ));
        }
        placement.name_id = file_data_id;
        placement.flags |= 0x8;
        placement.unique_id = resolve_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            unique_id,
            None,
            None,
        )?;
        let index = self.wmo_placements.len();
        self.wmo_placements.push(placement);
        let chunk = ensure_object_chunk(&mut self.mcnk_objects, chunk_index)?;
        if !chunk.wmo_refs.contains(&(index as u32)) {
            chunk.wmo_refs.push(index as u32);
        }
        Ok(index)
    }

    /// Replace an M2 placement and optionally relocate its chunk reference.
    pub fn replace_doodad_placement(
        &mut self,
        index: usize,
        mut placement: DoodadPlacement,
        chunk_index: Option<usize>,
    ) -> Result<()> {
        validate_doodad_values(&placement)?;
        let old = *self.doodad_placements.get(index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("doodad placement {index} is out of range"))
        })?;
        placement.name_id = old.name_id;
        placement.flags = (placement.flags & !0x40) | (old.flags & 0x40);
        validate_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            placement.unique_id,
            Some(index),
            None,
        )?;
        self.doodad_placements[index] = placement;
        if let Some(new_chunk) = chunk_index {
            for chunk in &mut self.mcnk_objects {
                chunk
                    .doodad_refs
                    .retain(|&reference| reference != index as u32);
            }
            let chunk = ensure_object_chunk(&mut self.mcnk_objects, new_chunk)?;
            chunk.doodad_refs.push(index as u32);
        }
        Ok(())
    }

    /// Replace a WMO placement and optionally relocate its chunk reference.
    pub fn replace_wmo_placement(
        &mut self,
        index: usize,
        mut placement: WmoPlacement,
        chunk_index: Option<usize>,
    ) -> Result<()> {
        validate_wmo_values(&placement)?;
        let old = *self.wmo_placements.get(index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("WMO placement {index} is out of range"))
        })?;
        placement.name_id = old.name_id;
        placement.flags = (placement.flags & !0x8) | (old.flags & 0x8);
        validate_unique_id(
            &self.doodad_placements,
            &self.wmo_placements,
            placement.unique_id,
            None,
            Some(index),
        )?;
        self.wmo_placements[index] = placement;
        if let Some(new_chunk) = chunk_index {
            for chunk in &mut self.mcnk_objects {
                chunk
                    .wmo_refs
                    .retain(|&reference| reference != index as u32);
            }
            let chunk = ensure_object_chunk(&mut self.mcnk_objects, new_chunk)?;
            chunk.wmo_refs.push(index as u32);
        }
        Ok(())
    }

    /// Remove an M2 placement and renumber surviving chunk references.
    pub fn remove_doodad_placement(&mut self, index: usize) -> Result<DoodadPlacement> {
        if index >= self.doodad_placements.len() {
            return Err(AdtError::ValidationFailed(format!(
                "doodad placement {index} is out of range"
            )));
        }
        let removed = self.doodad_placements.remove(index);
        for chunk in &mut self.mcnk_objects {
            chunk
                .doodad_refs
                .retain(|&reference| reference != index as u32);
            for reference in &mut chunk.doodad_refs {
                if *reference > index as u32 {
                    *reference -= 1;
                }
            }
        }
        Ok(removed)
    }

    /// Remove a WMO placement and renumber surviving chunk references.
    pub fn remove_wmo_placement(&mut self, index: usize) -> Result<WmoPlacement> {
        if index >= self.wmo_placements.len() {
            return Err(AdtError::ValidationFailed(format!(
                "WMO placement {index} is out of range"
            )));
        }
        let removed = self.wmo_placements.remove(index);
        for chunk in &mut self.mcnk_objects {
            chunk
                .wmo_refs
                .retain(|&reference| reference != index as u32);
            for reference in &mut chunk.wmo_refs {
                if *reference > index as u32 {
                    *reference -= 1;
                }
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlacementTransform;
    use crate::api::{McnkChunkObject, Obj0Adt, RootAdt};
    use crate::chunks::{McinChunk, McnkChunk, McnkHeader};
    use crate::terrain::TERRAIN_CHUNK_SIZE;
    use crate::version::AdtVersion;

    fn root_with_chunks() -> RootAdt {
        let mut chunks = Vec::new();
        for index_y in 0..2 {
            for index_x in 0..2 {
                chunks.push(McnkChunk {
                    header: McnkHeader {
                        index_x,
                        index_y,
                        position: [
                            100.0 - index_y as f32 * TERRAIN_CHUNK_SIZE,
                            100.0 - index_x as f32 * TERRAIN_CHUNK_SIZE,
                            0.0,
                        ],
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
        }
        RootAdt {
            version: AdtVersion::WotLK,
            mhdr: Default::default(),
            mcin: McinChunk::default(),
            textures: Vec::new(),
            models: Vec::new(),
            model_indices: Vec::new(),
            wmos: Vec::new(),
            wmo_indices: Vec::new(),
            doodad_placements: Vec::new(),
            wmo_placements: Vec::new(),
            mcnk_chunks: chunks,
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

    fn obj_with_chunks() -> Obj0Adt {
        Obj0Adt {
            version: AdtVersion::Cataclysm,
            models: Vec::new(),
            model_indices: Vec::new(),
            wmos: Vec::new(),
            wmo_indices: Vec::new(),
            doodad_placements: Vec::new(),
            wmo_placements: Vec::new(),
            mcnk_objects: Vec::new(),
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn doodad(_name: &str, position: [f32; 3]) -> DoodadPlacement {
        DoodadPlacement {
            name_id: 0,
            unique_id: 0,
            position,
            rotation: [0.0, 0.0, 0.0],
            scale: 1024,
            flags: 0,
        }
    }

    fn wmo(_name: &str, position: [f32; 3]) -> WmoPlacement {
        WmoPlacement {
            name_id: 0,
            unique_id: 0,
            position,
            rotation: [0.0, 0.0, 0.0],
            extents_min: [-10.0, -10.0, -10.0],
            extents_max: [10.0, 10.0, 10.0],
            flags: 0,
            doodad_set: 0,
            name_set: 0,
            scale: 0,
        }
    }

    #[test]
    fn root_placement_add_edit_remove_updates_refs() {
        let mut root = root_with_chunks();
        let first = root
            .add_doodad_placement("doodad/a.m2", doodad("", [90.0, 90.0, 0.0]), None)
            .unwrap();
        let second = root
            .add_doodad_placement("doodad/b.m2", doodad("", [0.0, 0.0, 0.0]), None)
            .unwrap();
        assert_eq!(first, 0);
        assert_eq!(second, 1);
        assert_eq!(root.doodad_placements[0].unique_id, 1);
        assert_eq!(root.doodad_placements[1].unique_id, 2);
        assert_eq!(root.models.len(), 2);
        assert_eq!(root.model_indices, vec![0, 12]);
        assert_eq!(root_doodad_refs(&root.mcnk_chunks[0]), vec![0]);
        assert_eq!(root_doodad_refs(&root.mcnk_chunks[3]), vec![1]);

        let wmo_index = root
            .add_wmo_placement("wmo/a.wmo", wmo("", [90.0, 90.0, 0.0]), None)
            .unwrap();
        assert_eq!(wmo_index, 0);
        assert_eq!(root.wmo_placements[0].unique_id, 3);
        assert_eq!(root_wmo_refs(&root.mcnk_chunks[0]), vec![0]);

        let mut moved = root.doodad_placements[0];
        moved.position = [0.0, 0.0, 0.0];
        root.replace_doodad_placement(0, moved).unwrap();
        assert_eq!(root_doodad_refs(&root.mcnk_chunks[0]), Vec::<u32>::new());
        assert_eq!(root_doodad_refs(&root.mcnk_chunks[3]), vec![1, 0]);

        root.remove_doodad_placement(0).unwrap();
        assert_eq!(root.doodad_placements.len(), 1);
        assert_eq!(root_doodad_refs(&root.mcnk_chunks[3]), vec![0]);
        root.remove_wmo_placement(0).unwrap();
        assert!(root_wmo_refs(&root.mcnk_chunks[0]).is_empty());
    }

    #[test]
    fn obj_placement_add_edit_remove_updates_refs() {
        let mut obj = obj_with_chunks();
        obj.add_doodad_placement("doodad/a.m2", doodad("", [1.0, 1.0, 0.0]), Some(10), 2)
            .unwrap();
        obj.add_doodad_placement("doodad/b.m2", doodad("", [2.0, 2.0, 0.0]), None, 2)
            .unwrap();
        assert_eq!(obj.models, vec!["doodad/a.m2", "doodad/b.m2"]);
        assert_eq!(obj.model_indices, vec![0, 12]);
        assert_eq!(obj.doodad_placements[0].unique_id, 10);
        assert_eq!(obj.doodad_placements[1].unique_id, 11);
        assert_eq!(obj.mcnk_objects[2].doodad_refs, vec![0, 1]);

        let mut moved = obj.doodad_placements[0];
        moved.position = [4.0, 4.0, 0.0];
        obj.replace_doodad_placement(0, moved, Some(3)).unwrap();
        assert_eq!(obj.mcnk_objects[2].doodad_refs, vec![1]);
        assert_eq!(obj.mcnk_objects[3].doodad_refs, vec![0]);

        obj.add_wmo_placement("wmo/a.wmo", wmo("", [1.0, 1.0, 0.0]), None, 0)
            .unwrap();
        assert_eq!(obj.mcnk_objects[0].wmo_refs, vec![0]);
        obj.remove_doodad_placement(0).unwrap();
        assert_eq!(obj.mcnk_objects[3].doodad_refs, Vec::<u32>::new());
        assert_eq!(obj.mcnk_objects[2].doodad_refs, vec![0]);
        obj.remove_wmo_placement(0).unwrap();
        assert!(obj.mcnk_objects[0].wmo_refs.is_empty());
        let _ = McnkChunkObject {
            index: 0,
            doodad_refs: Vec::new(),
            wmo_refs: Vec::new(),
        };
    }

    #[test]
    fn placement_transform_inverse_roundtrips() {
        for (position, rotation, scale) in [
            ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 1.0),
            ([100.0, -50.0, 25.0], [0.0, 90.0, 0.0], 2.0),
            ([12.5, 34.5, -67.0], [15.0, 180.0, -30.0], 0.5),
            ([-100.0, 20.0, 5.0], [45.0, -135.0, 10.0], 1.25),
        ] {
            let transform = PlacementTransform::new(position, rotation, scale);
            let (origin, x_axis, y_axis, z_axis) = transform.world_basis();
            let recovered =
                PlacementTransform::from_world_basis(origin, x_axis, y_axis, z_axis).unwrap();
            assert!((recovered.scale - scale).abs() < 1e-4);
            for axis in 0..3 {
                assert!((recovered.position[axis] - position[axis]).abs() < 1e-3);
                let mut diff = recovered.rotation[axis] - rotation[axis];
                while diff > 180.0 {
                    diff -= 360.0;
                }
                while diff < -180.0 {
                    diff += 360.0;
                }
                assert!(diff.abs() < 1e-3, "{rotation:?} -> {recovered:?}");
            }
            for raw in [
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [2.0, -3.0, 4.0],
            ] {
                let expected = transform.transform_point(raw);
                let actual = recovered.transform_point(raw);
                for axis in 0..3 {
                    assert!(
                        (expected[axis] - actual[axis]).abs() < 1e-2,
                        "{raw:?}: {expected:?} != {actual:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn placement_position_conversion_roundtrips() {
        for raw in [
            [17241.5, 78.15, 26078.1],
            [0.0, 0.0, 0.0],
            [17066.666, -12.5, 42.0],
        ] {
            let world = crate::placement_transform::placement_world_position(raw);
            let recovered = crate::placement_transform::placement_raw_position(world);
            for axis in 0..3 {
                assert!((recovered[axis] - raw[axis]).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn wmo_full_transform_scales_and_translates_extents() {
        let mut placement = wmo("", [0.0, 0.0, 0.0]);
        placement.extents_min = [-10.0, -10.0, -10.0];
        placement.extents_max = [10.0, 10.0, 10.0];
        let transform = PlacementTransform::new([5.0, 0.0, 0.0], [0.0, 90.0, 0.0], 2.0);
        placement.apply_transform_with_extents(&transform);
        assert_eq!(placement.position, [5.0, 0.0, 0.0]);
        assert_eq!(placement.scale, 2048);
        assert_eq!(placement.extents_min, [-15.0, -20.0, -20.0]);
        assert_eq!(placement.extents_max, [25.0, 20.0, 20.0]);
    }

    #[test]
    fn transform_application_preserves_matching_scale_field() {
        let mut placement = wmo("", [10.0, 20.0, 30.0]);
        let transform = PlacementTransform::new([15.0, 20.0, 30.0], [0.0, 45.0, 0.0], 1.0);
        placement.apply_transform(&transform);
        assert_eq!(placement.scale, 0);
        assert_eq!(placement.extents_min, [-5.0, -10.0, -10.0]);
        assert_eq!(placement.extents_max, [15.0, 10.0, 10.0]);

        let scaled = PlacementTransform::new([15.0, 20.0, 30.0], [0.0, 45.0, 0.0], 2.0);
        placement.apply_transform(&scaled);
        assert_eq!(placement.scale, 2048);
    }
}
