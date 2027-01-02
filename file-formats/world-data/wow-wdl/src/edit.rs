//! Editing helpers for WDL files.

use crate::error::{Result, WdlError};
use crate::types::{
    BoundingBox, Chunk, HeightMapTile, HolesData, M2Placement, M2VisibilityInfo, M2WmoPlacement,
    MODF_MAGIC, MWID_MAGIC, MWMO_MAGIC, ModelPlacement, UnknownChunk, Vec3d, WdlFile,
    is_unknown_wdl_chunk, parse_unknown_fourcc,
};
use crate::version::WdlVersion;

const MAP_GRID_SIZE: u32 = 64;

impl WdlFile {
    /// Return preserved unrecognized top-level chunks in file order.
    #[must_use]
    pub fn unknown_chunks(&self) -> Vec<UnknownChunk> {
        self.chunks
            .iter()
            .filter(|chunk| is_unknown_wdl_chunk(chunk.magic))
            .map(|chunk| UnknownChunk {
                magic: chunk.magic,
                data: chunk.data.clone(),
            })
            .collect()
    }

    /// Add or replace an unrecognized top-level chunk by logical fourcc.
    pub fn set_unknown_chunk(&mut self, fourcc: &str, data: Vec<u8>) -> Result<()> {
        let chunk = UnknownChunk::from_fourcc(fourcc, data)?;
        let size = u32::try_from(chunk.data.len()).map_err(|_| {
            WdlError::ValidationError("unknown chunk payload exceeds u32".to_string())
        })?;
        if let Some(existing) = self
            .chunks
            .iter_mut()
            .find(|existing| existing.magic == chunk.magic)
        {
            existing.size = size;
            existing.data = chunk.data;
        } else {
            self.chunks.push(Chunk {
                magic: chunk.magic,
                size,
                data: chunk.data,
            });
        }
        Ok(())
    }

    /// Remove an unrecognized top-level chunk by logical fourcc.
    ///
    /// Returns `true` when a chunk was removed.
    pub fn remove_unknown_chunk(&mut self, fourcc: &str) -> Result<bool> {
        let magic = parse_unknown_fourcc(fourcc)?;
        let before = self.chunks.len();
        self.chunks.retain(|chunk| chunk.magic != magic);
        Ok(self.chunks.len() != before)
    }

    /// Replace all preserved unrecognized top-level chunks while keeping known
    /// chunks intact. Used by undo/redo restoration.
    pub fn replace_unknown_chunks(&mut self, chunks: &[UnknownChunk]) -> Result<()> {
        let mut replacement = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            if !is_unknown_wdl_chunk(chunk.magic) {
                return Err(WdlError::ValidationError(
                    "replacement unknown chunk conflicts with a known WDL chunk".to_string(),
                ));
            }
            let size = u32::try_from(chunk.data.len()).map_err(|_| {
                WdlError::ValidationError("unknown chunk payload exceeds u32".to_string())
            })?;
            replacement.push(Chunk {
                magic: chunk.magic,
                size,
                data: chunk.data.clone(),
            });
        }
        self.chunks
            .retain(|chunk| !is_unknown_wdl_chunk(chunk.magic));
        self.chunks.extend(replacement);
        Ok(())
    }

    /// Build a new WDL file with zeroed heightmap and hole data for the given tiles.
    ///
    /// Empty MWMO/MWID/MODF chunks are included for versions that use WMO chunks,
    /// matching the layout produced by map creation tools.
    pub fn create_empty(version: WdlVersion, tiles: &[(u32, u32)]) -> Result<Self> {
        let mut file = Self::with_version(version);
        if version.has_wmo_chunks() {
            file.chunks.push(Chunk::new(MWMO_MAGIC, Vec::new()));
            file.chunks.push(Chunk::new(MWID_MAGIC, Vec::new()));
            file.chunks.push(Chunk::new(MODF_MAGIC, Vec::new()));
        }
        for &(x, y) in tiles {
            file.set_tile_heightmap(x, y, HeightMapTile::new())?;
            if version.has_maho_chunk() {
                file.set_tile_holes(x, y, Some(HolesData::new()))?;
            }
        }
        Ok(file)
    }

    /// Insert an empty tile (zero heights, and zero holes when MAHO is supported).
    pub fn ensure_tile(&mut self, x: u32, y: u32) -> Result<()> {
        if x >= MAP_GRID_SIZE || y >= MAP_GRID_SIZE {
            return Err(WdlError::ValidationError(format!(
                "WDL tile coordinates ({x}, {y}) are outside the 64x64 grid"
            )));
        }
        let key = (x, y);
        self.heightmap_tiles.entry(key).or_default();
        if self.version.has_maho_chunk() {
            self.holes_data.entry(key).or_default();
        }
        let index = (y * MAP_GRID_SIZE + x) as usize;
        if self.map_tile_offsets[index] == 0 {
            self.map_tile_offsets[index] = 1;
        }
        Ok(())
    }

    /// Replace a tile's low-resolution heightmap.
    pub fn set_tile_heightmap(&mut self, x: u32, y: u32, heightmap: HeightMapTile) -> Result<()> {
        if heightmap.outer_values.len() != HeightMapTile::OUTER_COUNT
            || heightmap.inner_values.len() != HeightMapTile::INNER_COUNT
        {
            return Err(WdlError::ValidationError(format!(
                "WDL tile ({x}, {y}) heightmap has invalid value counts"
            )));
        }
        self.ensure_tile(x, y)?;
        self.heightmap_tiles.insert((x, y), heightmap);
        Ok(())
    }

    /// Replace or remove a tile's MAHO hole masks.
    pub fn set_tile_holes(&mut self, x: u32, y: u32, holes: Option<HolesData>) -> Result<bool> {
        if x >= MAP_GRID_SIZE || y >= MAP_GRID_SIZE {
            return Err(WdlError::ValidationError(format!(
                "WDL tile coordinates ({x}, {y}) are outside the 64x64 grid"
            )));
        }
        if !self.version.has_maho_chunk() {
            if holes.is_some_and(|value| value.hole_masks.iter().any(|&mask| mask != 0)) {
                return Err(WdlError::ValidationError(
                    "MAHO hole masks require TBC or later WDL".to_string(),
                ));
            }
            return Ok(self.holes_data.remove(&(x, y)).is_some());
        }
        if !self.heightmap_tiles.contains_key(&(x, y)) {
            return Err(WdlError::ValidationError(format!(
                "WDL tile ({x}, {y}) has no heightmap"
            )));
        }
        let changed = match (&holes, self.holes_data.get(&(x, y))) {
            (None, None) => false,
            (Some(new), Some(old)) => new.hole_masks != old.hole_masks,
            _ => true,
        };
        match holes {
            Some(holes) => {
                self.holes_data.insert((x, y), holes);
            }
            None => {
                self.holes_data.remove(&(x, y));
            }
        }
        Ok(changed)
    }

    /// Remove a tile's heightmap, holes, and MAOF offset.
    pub fn remove_tile(&mut self, x: u32, y: u32) -> Result<bool> {
        if x >= MAP_GRID_SIZE || y >= MAP_GRID_SIZE {
            return Err(WdlError::ValidationError(format!(
                "WDL tile coordinates ({x}, {y}) are outside the 64x64 grid"
            )));
        }
        let key = (x, y);
        let existed = self.heightmap_tiles.remove(&key).is_some();
        self.holes_data.remove(&key);
        self.map_tile_offsets[(y * MAP_GRID_SIZE + x) as usize] = 0;
        Ok(existed)
    }

    /// Replace the WMO name table and placement list.
    pub fn set_wmo_data(
        &mut self,
        names: Vec<String>,
        placements: Vec<ModelPlacement>,
    ) -> Result<()> {
        if !self.version.has_wmo_chunks() {
            if !names.is_empty() || !placements.is_empty() {
                return Err(WdlError::ValidationError(
                    "MWMO/MWID/MODF require a pre-Legion WDL".to_string(),
                ));
            }
            return Ok(());
        }
        for name in &names {
            if name.is_empty() || name.contains('\0') {
                return Err(WdlError::ValidationError(
                    "WMO path must not be empty or contain a null byte".to_string(),
                ));
            }
        }
        for placement in &placements {
            if (placement.wmo_id as usize) >= names.len() {
                return Err(WdlError::ValidationError(format!(
                    "WMO placement references missing name index {}",
                    placement.wmo_id
                )));
            }
        }
        let mut indices = Vec::with_capacity(names.len());
        let mut offset = 0u32;
        for name in &names {
            indices.push(offset);
            offset = offset.checked_add(name.len() as u32 + 1).ok_or_else(|| {
                WdlError::ValidationError("WMO name table exceeds u32 offsets".to_string())
            })?;
        }
        let mut mwmo_data = Vec::new();
        for name in &names {
            mwmo_data.extend_from_slice(name.as_bytes());
            mwmo_data.push(0);
        }
        let mut mwid_data = Vec::new();
        for value in &indices {
            mwid_data.extend_from_slice(&value.to_le_bytes());
        }
        let mut modf_data = Vec::new();
        for placement in &placements {
            placement.write(&mut modf_data).map_err(WdlError::Io)?;
        }
        self.wmo_filenames = names;
        self.wmo_indices = indices;
        self.wmo_placements = placements;
        self.upsert_chunk(MWMO_MAGIC, mwmo_data);
        self.upsert_chunk(MWID_MAGIC, mwid_data);
        self.upsert_chunk(MODF_MAGIC, modf_data);
        Ok(())
    }

    fn require_ml_placements(&self, what: &str) -> Result<()> {
        if !self.version.has_ml_chunks() {
            return Err(WdlError::ValidationError(format!(
                "{what} require a Legion+ WDL"
            )));
        }
        Ok(())
    }

    fn require_matching_visibility(
        &self,
        placement_count: usize,
        visibility_count: usize,
        what: &str,
    ) -> Result<()> {
        if placement_count != visibility_count {
            return Err(WdlError::ValidationError(format!(
                "{what} visibility count ({visibility_count}) does not match placement count ({placement_count})"
            )));
        }
        Ok(())
    }

    /// Append an M2 placement and its matching MLDX visibility record.
    pub fn add_m2_placement(
        &mut self,
        placement: M2Placement,
        visibility: M2VisibilityInfo,
    ) -> Result<usize> {
        self.require_ml_placements("MLDD/MLDX M2 placements")?;
        self.require_matching_visibility(self.m2_placements.len(), self.m2_visibility.len(), "M2")?;
        validate_m2_placement(&placement)?;
        validate_m2_visibility(&visibility)?;
        self.m2_placements.push(placement);
        self.m2_visibility.push(visibility);
        Ok(self.m2_placements.len() - 1)
    }

    /// Replace an M2 placement and its visibility record, returning the old pair.
    pub fn set_m2_placement(
        &mut self,
        index: usize,
        placement: M2Placement,
        visibility: M2VisibilityInfo,
    ) -> Result<(M2Placement, M2VisibilityInfo)> {
        self.require_ml_placements("MLDD/MLDX M2 placements")?;
        self.require_matching_visibility(self.m2_placements.len(), self.m2_visibility.len(), "M2")?;
        let count = self.m2_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "M2 placement index {index} is out of bounds for {count} placements"
            )));
        }
        validate_m2_placement(&placement)?;
        validate_m2_visibility(&visibility)?;
        let old_placement = std::mem::replace(&mut self.m2_placements[index], placement);
        let old_visibility = std::mem::replace(&mut self.m2_visibility[index], visibility);
        Ok((old_placement, old_visibility))
    }

    /// Replace one M2 visibility record, returning the old visibility.
    pub fn set_m2_visibility(
        &mut self,
        index: usize,
        visibility: M2VisibilityInfo,
    ) -> Result<M2VisibilityInfo> {
        self.require_ml_placements("MLDD/MLDX M2 placements")?;
        self.require_matching_visibility(self.m2_placements.len(), self.m2_visibility.len(), "M2")?;
        let count = self.m2_visibility.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "M2 visibility index {index} is out of bounds for {count} records"
            )));
        }
        validate_m2_visibility(&visibility)?;
        Ok(std::mem::replace(
            &mut self.m2_visibility[index],
            visibility,
        ))
    }

    /// Remove an M2 placement and its visibility record, returning the removed pair.
    pub fn remove_m2_placement(&mut self, index: usize) -> Result<(M2Placement, M2VisibilityInfo)> {
        self.require_ml_placements("MLDD/MLDX M2 placements")?;
        self.require_matching_visibility(self.m2_placements.len(), self.m2_visibility.len(), "M2")?;
        let count = self.m2_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "M2 placement index {index} is out of bounds for {count} placements"
            )));
        }
        Ok((
            self.m2_placements.remove(index),
            self.m2_visibility.remove(index),
        ))
    }

    /// Append a Legion+ WMO placement and its matching MLMX visibility record.
    pub fn add_wmo_legion_placement(
        &mut self,
        placement: M2WmoPlacement,
        visibility: M2VisibilityInfo,
    ) -> Result<usize> {
        self.require_ml_placements("MLMD/MLMX WMO placements")?;
        self.require_matching_visibility(
            self.wmo_legion_placements.len(),
            self.wmo_legion_visibility.len(),
            "WMO",
        )?;
        validate_wmo_legion_placement(&placement)?;
        validate_m2_visibility(&visibility)?;
        self.wmo_legion_placements.push(placement);
        self.wmo_legion_visibility.push(visibility);
        Ok(self.wmo_legion_placements.len() - 1)
    }

    /// Replace a Legion+ WMO placement and visibility record, returning the old pair.
    pub fn set_wmo_legion_placement(
        &mut self,
        index: usize,
        placement: M2WmoPlacement,
        visibility: M2VisibilityInfo,
    ) -> Result<(M2WmoPlacement, M2VisibilityInfo)> {
        self.require_ml_placements("MLMD/MLMX WMO placements")?;
        self.require_matching_visibility(
            self.wmo_legion_placements.len(),
            self.wmo_legion_visibility.len(),
            "WMO",
        )?;
        let count = self.wmo_legion_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "WMO placement index {index} is out of bounds for {count} placements"
            )));
        }
        validate_wmo_legion_placement(&placement)?;
        validate_m2_visibility(&visibility)?;
        let old_placement = std::mem::replace(&mut self.wmo_legion_placements[index], placement);
        let old_visibility = std::mem::replace(&mut self.wmo_legion_visibility[index], visibility);
        Ok((old_placement, old_visibility))
    }

    /// Replace one Legion+ WMO visibility record, returning the old visibility.
    pub fn set_wmo_legion_visibility(
        &mut self,
        index: usize,
        visibility: M2VisibilityInfo,
    ) -> Result<M2VisibilityInfo> {
        self.require_ml_placements("MLMD/MLMX WMO placements")?;
        self.require_matching_visibility(
            self.wmo_legion_placements.len(),
            self.wmo_legion_visibility.len(),
            "WMO",
        )?;
        let count = self.wmo_legion_visibility.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "WMO visibility index {index} is out of bounds for {count} records"
            )));
        }
        validate_m2_visibility(&visibility)?;
        Ok(std::mem::replace(
            &mut self.wmo_legion_visibility[index],
            visibility,
        ))
    }

    /// Remove a Legion+ WMO placement and visibility record, returning the removed pair.
    pub fn remove_wmo_legion_placement(
        &mut self,
        index: usize,
    ) -> Result<(M2WmoPlacement, M2VisibilityInfo)> {
        self.require_ml_placements("MLMD/MLMX WMO placements")?;
        self.require_matching_visibility(
            self.wmo_legion_placements.len(),
            self.wmo_legion_visibility.len(),
            "WMO",
        )?;
        let count = self.wmo_legion_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "WMO placement index {index} is out of bounds for {count} placements"
            )));
        }
        Ok((
            self.wmo_legion_placements.remove(index),
            self.wmo_legion_visibility.remove(index),
        ))
    }

    fn require_wmo_chunks(&self, what: &str) -> Result<()> {
        if !self.version.has_wmo_chunks() {
            return Err(WdlError::ValidationError(format!(
                "{what} require a pre-Legion WDL"
            )));
        }
        Ok(())
    }

    /// Append a pre-Legion WMO filename and MODF placement.
    ///
    /// Reuses an existing `MWMO` filename when the name matches and assigns
    /// the placement's `wmo_id` to the resolved name-table index.
    pub fn add_wmo_placement(
        &mut self,
        name: String,
        mut placement: ModelPlacement,
    ) -> Result<usize> {
        self.require_wmo_chunks("MWMO/MWID/MODF WMO placements")?;
        if name.is_empty() || name.contains('\0') {
            return Err(WdlError::ValidationError(
                "WMO path must not be empty or contain a null byte".to_string(),
            ));
        }
        validate_legacy_wmo_placement(&placement)?;
        let mut names = self.wmo_filenames.clone();
        let name_index = if let Some(index) = names.iter().position(|existing| existing == &name) {
            index
        } else {
            names.push(name);
            names.len() - 1
        };
        placement.wmo_id = u32::try_from(name_index)
            .map_err(|_| WdlError::ValidationError("WMO name index exceeds u32".to_string()))?;
        let mut placements = self.wmo_placements.clone();
        placements.push(placement);
        self.set_wmo_data(names, placements)?;
        Ok(self.wmo_placements.len() - 1)
    }

    /// Replace one pre-Legion MODF placement, returning the old placement.
    pub fn set_wmo_placement(
        &mut self,
        index: usize,
        placement: ModelPlacement,
    ) -> Result<ModelPlacement> {
        self.require_wmo_chunks("MWMO/MWID/MODF WMO placements")?;
        validate_legacy_wmo_placement(&placement)?;
        let count = self.wmo_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "WMO placement index {index} is out of bounds for {count} placements"
            )));
        }
        if (placement.wmo_id as usize) >= self.wmo_filenames.len() {
            return Err(WdlError::ValidationError(format!(
                "WMO placement references missing name index {}",
                placement.wmo_id
            )));
        }
        let mut placements = self.wmo_placements.clone();
        let old = std::mem::replace(&mut placements[index], placement);
        self.set_wmo_data(self.wmo_filenames.clone(), placements)?;
        Ok(old)
    }

    /// Remove one pre-Legion MODF placement, returning the removed placement.
    pub fn remove_wmo_placement(&mut self, index: usize) -> Result<ModelPlacement> {
        self.require_wmo_chunks("MWMO/MWID/MODF WMO placements")?;
        let count = self.wmo_placements.len();
        if index >= count {
            return Err(WdlError::ValidationError(format!(
                "WMO placement index {index} is out of bounds for {count} placements"
            )));
        }
        let mut placements = self.wmo_placements.clone();
        let removed = placements.remove(index);
        self.set_wmo_data(self.wmo_filenames.clone(), placements)?;
        Ok(removed)
    }

    /// Detect whether the file represents a WMO placement transform helper input.
    #[must_use]
    pub fn placement_bounds_for_position(position: [f32; 3]) -> BoundingBox {
        BoundingBox {
            min: crate::types::Vec3d::new(position[0] - 1.0, position[1] - 1.0, position[2] - 1.0),
            max: crate::types::Vec3d::new(position[0] + 1.0, position[1] + 1.0, position[2] + 1.0),
        }
    }

    fn upsert_chunk(&mut self, magic: [u8; 4], data: Vec<u8>) {
        if let Some(chunk) = self.chunks.iter_mut().find(|chunk| chunk.magic == magic) {
            *chunk = Chunk::new(magic, data);
        } else {
            self.chunks.push(Chunk::new(magic, data));
        }
    }
}

fn validate_finite_vec3(value: &Vec3d, field: &str) -> Result<()> {
    if !value.x.is_finite() || !value.y.is_finite() || !value.z.is_finite() {
        return Err(WdlError::ValidationError(format!(
            "WDL {field} must contain finite coordinates"
        )));
    }
    Ok(())
}

fn validate_legacy_wmo_placement(placement: &ModelPlacement) -> Result<()> {
    validate_finite_vec3(&placement.position, "legacy WMO placement position")?;
    validate_finite_vec3(&placement.rotation, "legacy WMO placement rotation")?;
    validate_finite_vec3(&placement.bounds.min, "legacy WMO placement bounds min")?;
    validate_finite_vec3(&placement.bounds.max, "legacy WMO placement bounds max")?;
    for axis in 0..3 {
        let min = [
            placement.bounds.min.x,
            placement.bounds.min.y,
            placement.bounds.min.z,
        ][axis];
        let max = [
            placement.bounds.max.x,
            placement.bounds.max.y,
            placement.bounds.max.z,
        ][axis];
        if min > max {
            return Err(WdlError::ValidationError(
                "legacy WMO placement bounds min must not exceed max".to_string(),
            ));
        }
    }
    Ok(())
}

fn validate_m2_placement(placement: &M2Placement) -> Result<()> {
    validate_finite_vec3(&placement.position, "M2 placement position")?;
    validate_finite_vec3(&placement.rotation, "M2 placement rotation")
}

fn validate_wmo_legion_placement(placement: &M2WmoPlacement) -> Result<()> {
    validate_finite_vec3(&placement.position, "WMO placement position")?;
    validate_finite_vec3(&placement.rotation, "WMO placement rotation")
}

fn validate_m2_visibility(visibility: &M2VisibilityInfo) -> Result<()> {
    validate_finite_vec3(&visibility.bounds.min, "placement visibility bounds min")?;
    validate_finite_vec3(&visibility.bounds.max, "placement visibility bounds max")?;
    if !visibility.radius.is_finite() || visibility.radius < 0.0 {
        return Err(WdlError::ValidationError(
            "placement visibility radius must be finite and non-negative".to_string(),
        ));
    }
    for axis in 0..3 {
        let min = [
            visibility.bounds.min.x,
            visibility.bounds.min.y,
            visibility.bounds.min.z,
        ][axis];
        let max = [
            visibility.bounds.max.x,
            visibility.bounds.max.y,
            visibility.bounds.max.z,
        ][axis];
        if min > max {
            return Err(WdlError::ValidationError(
                "placement visibility bounds min must not exceed max".to_string(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::WdlParser;
    use crate::types::{Vec3d, MAHO_MAGIC};
    use std::io::Cursor;

    #[test]
    fn create_empty_tiles_roundtrip() {
        let file = WdlFile::create_empty(WdlVersion::Wotlk, &[(32, 32), (33, 32)]).unwrap();
        assert_eq!(file.heightmap_tiles.len(), 2);
        assert_eq!(file.holes_data.len(), 2);
        assert!(file.chunks.iter().any(|chunk| chunk.magic == MWMO_MAGIC));
        let bytes = WdlParser::with_version(WdlVersion::Wotlk)
            .to_bytes_checked(&file)
            .unwrap();
        let parsed = WdlParser::with_version(WdlVersion::Wotlk)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        assert_eq!(parsed.heightmap_tiles.len(), 2);
        assert!(parsed.holes_data.contains_key(&(33, 32)));
        assert!(bytes.windows(4).any(|window| window == MAHO_MAGIC));
    }

    #[test]
    fn edit_tiles_and_wmo_placements_roundtrip() {
        let mut file = WdlFile::create_empty(WdlVersion::Vanilla, &[]).unwrap();
        let mut tile = HeightMapTile::new();
        tile.outer_values[0] = 321;
        tile.inner_values[0] = -123;
        file.set_tile_heightmap(4, 5, tile).unwrap();
        assert!(
            file.set_tile_holes(4, 5, Some(HolesData::all_holes()))
                .is_err()
        );
        let placement = ModelPlacement {
            id: 7,
            wmo_id: 0,
            position: Vec3d::new(1.0, 2.0, 3.0),
            rotation: Vec3d::new(0.0, 90.0, 0.0),
            bounds: WdlFile::placement_bounds_for_position([1.0, 2.0, 3.0]),
            flags: 0,
            doodad_set: 0,
            name_set: 0,
            padding: 0,
        };
        file.set_wmo_data(vec!["World\\wmo\\test.wmo".to_string()], vec![placement])
            .unwrap();
        let bytes = WdlParser::with_version(WdlVersion::Vanilla)
            .to_bytes_checked(&file)
            .unwrap();
        let parsed = WdlParser::with_version(WdlVersion::Vanilla)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        assert_eq!(parsed.heightmap_tiles[&(4, 5)].outer_values[0], 321);
        assert_eq!(parsed.wmo_placements.len(), 1);
        assert_eq!(parsed.wmo_filenames, vec!["World\\wmo\\test.wmo"]);
        assert!(file.remove_tile(4, 5).unwrap());
        assert!(file.heightmap_tiles.is_empty());
    }

    #[test]
    fn add_remove_legion_placements_roundtrip() {
        let mut file = WdlFile::with_version(WdlVersion::Forever);
        let visibility = M2VisibilityInfo {
            bounds: BoundingBox::new(Vec3d::new(-2.0, -3.0, -4.0), Vec3d::new(5.0, 6.0, 7.0)),
            radius: 12.5,
        };
        let m2 = M2Placement {
            m2_id: 1234,
            id: 0,
            position: Vec3d::new(1.0, 2.0, 3.0),
            rotation: Vec3d::new(0.0, 45.0, 0.0),
            scale: 1024,
            flags: 2,
        };
        let wmo = M2WmoPlacement {
            wmo_id: 5678,
            id: 0,
            position: Vec3d::new(-1.0, -2.0, -3.0),
            rotation: Vec3d::new(10.0, 20.0, 30.0),
            flags: 1,
            doodad_set: 3,
            name_set: 4,
            scale: 512,
        };
        assert_eq!(
            file.add_m2_placement(m2.clone(), visibility.clone())
                .unwrap(),
            0
        );
        assert_eq!(
            file.add_wmo_legion_placement(wmo.clone(), visibility.clone())
                .unwrap(),
            0
        );
        let bytes = WdlParser::with_version(WdlVersion::Forever)
            .to_bytes_checked(&file)
            .unwrap();
        let mut parsed = WdlParser::with_version(WdlVersion::Forever)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        assert_eq!(parsed.m2_placements, vec![m2.clone()]);
        assert_eq!(parsed.m2_visibility.len(), 1);
        assert!((parsed.m2_visibility[0].radius - 12.5).abs() < 1e-6);
        assert_eq!(parsed.wmo_legion_placements, vec![wmo.clone()]);
        assert_eq!(parsed.wmo_legion_visibility.len(), 1);

        let replacement = M2Placement {
            m2_id: 9999,
            id: 7,
            position: Vec3d::new(10.0, 20.0, 30.0),
            rotation: Vec3d::new(0.0, 90.0, 0.0),
            scale: 2048,
            flags: 0,
        };
        let (old_placement, old_visibility) = parsed
            .set_m2_placement(0, replacement.clone(), visibility.clone())
            .unwrap();
        assert_eq!(old_placement, m2);
        assert!((old_visibility.radius - 12.5).abs() < 1e-6);
        assert_eq!(parsed.m2_placements[0], replacement);

        let new_visibility = M2VisibilityInfo {
            bounds: BoundingBox::new(
                Vec3d::new(-20.0, -30.0, -40.0),
                Vec3d::new(50.0, 60.0, 70.0),
            ),
            radius: 250.0,
        };
        let old_m2_vis = parsed.set_m2_visibility(0, new_visibility.clone()).unwrap();
        assert!((old_m2_vis.radius - 12.5).abs() < 1e-6);
        let old_wmo_vis = parsed
            .set_wmo_legion_visibility(0, new_visibility.clone())
            .unwrap();
        assert!((old_wmo_vis.radius - 12.5).abs() < 1e-6);
        assert_eq!(parsed.m2_placements[0], replacement);
        assert_eq!(parsed.wmo_legion_placements[0], wmo);

        let (removed_wmo, removed_vis) = parsed.remove_wmo_legion_placement(0).unwrap();
        assert_eq!(removed_wmo, wmo);
        assert!((removed_vis.radius - 250.0).abs() < 1e-6);
        let bytes = WdlParser::with_version(WdlVersion::Forever)
            .to_bytes_checked(&parsed)
            .unwrap();
        let reparsed = WdlParser::with_version(WdlVersion::Forever)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        assert_eq!(reparsed.m2_placements.len(), 1);
        assert!(reparsed.wmo_legion_placements.is_empty());
        assert!(reparsed.wmo_legion_visibility.is_empty());

        assert!(parsed.remove_m2_placement(0).is_ok());
        assert!(parsed.remove_m2_placement(0).is_err());
    }

    #[test]
    fn legion_placements_reject_pre_legion_and_invalid_values() {
        let visibility = M2VisibilityInfo {
            bounds: BoundingBox::new(Vec3d::new(0.0, 0.0, 0.0), Vec3d::new(1.0, 1.0, 1.0)),
            radius: 1.0,
        };
        let placement = M2Placement {
            m2_id: 1,
            id: 0,
            position: Vec3d::new(0.0, 0.0, 0.0),
            rotation: Vec3d::new(0.0, 0.0, 0.0),
            scale: 1024,
            flags: 0,
        };
        let mut vanilla = WdlFile::with_version(WdlVersion::Vanilla);
        assert!(
            vanilla
                .add_m2_placement(placement.clone(), visibility.clone())
                .is_err()
        );
        let mut forever = WdlFile::with_version(WdlVersion::Forever);
        let mut bad = placement.clone();
        bad.position.x = f32::NAN;
        assert!(forever.add_m2_placement(bad, visibility.clone()).is_err());
        let mut reversed = visibility.clone();
        reversed.bounds.min.x = 5.0;
        assert!(forever.add_m2_placement(placement, reversed).is_err());
    }

    #[test]
    fn legacy_wmo_placements_roundtrip_and_validate() {
        let mut file = WdlFile::with_version(WdlVersion::Vanilla);
        let placement = ModelPlacement {
            id: 0,
            wmo_id: 0,
            position: Vec3d::new(1.0, 2.0, 3.0),
            rotation: Vec3d::new(0.0, 45.0, 0.0),
            bounds: WdlFile::placement_bounds_for_position([1.0, 2.0, 3.0]),
            flags: 2,
            doodad_set: 1,
            name_set: 3,
            padding: 0,
        };
        assert_eq!(
            file.add_wmo_placement("World\\wmo\\test.wmo".to_string(), placement.clone())
                .unwrap(),
            0
        );
        let mut second = placement.clone();
        second.id = 1;
        second.position = Vec3d::new(10.0, 20.0, 30.0);
        assert_eq!(
            file.add_wmo_placement("World\\wmo\\test.wmo".to_string(), second)
                .unwrap(),
            1
        );
        let mut other = placement.clone();
        other.id = 2;
        other.bounds = WdlFile::placement_bounds_for_position([5.0, 6.0, 7.0]);
        other.position = Vec3d::new(5.0, 6.0, 7.0);
        assert_eq!(
            file.add_wmo_placement("World\\wmo\\other.wmo".to_string(), other)
                .unwrap(),
            2
        );
        assert_eq!(file.wmo_filenames.len(), 2);
        assert_eq!(file.wmo_placements[0].wmo_id, 0);
        assert_eq!(file.wmo_placements[1].wmo_id, 0);
        assert_eq!(file.wmo_placements[2].wmo_id, 1);
        let bytes = WdlParser::with_version(WdlVersion::Vanilla)
            .to_bytes_checked(&file)
            .unwrap();
        let mut parsed = WdlParser::with_version(WdlVersion::Vanilla)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        assert_eq!(parsed.wmo_placements.len(), 3);
        assert_eq!(parsed.wmo_filenames.len(), 2);
        assert_eq!(parsed.wmo_placements[2].wmo_id, 1);

        let mut replacement = parsed.wmo_placements[0].clone();
        replacement.position = Vec3d::new(11.0, 12.0, 13.0);
        replacement.rotation = Vec3d::new(0.0, 90.0, 0.0);
        replacement.bounds = WdlFile::placement_bounds_for_position([11.0, 12.0, 13.0]);
        let old = parsed.set_wmo_placement(0, replacement.clone()).unwrap();
        assert_eq!(old.id, 0);
        assert_eq!(parsed.wmo_placements[0].position, replacement.position);
        assert_eq!(parsed.remove_wmo_placement(2).unwrap().id, 2);
        assert_eq!(parsed.wmo_placements.len(), 2);
        assert!(parsed.remove_wmo_placement(9).is_err());

        let mut forever = WdlFile::with_version(WdlVersion::Forever);
        assert!(
            forever
                .add_wmo_placement("World\\wmo\\test.wmo".to_string(), placement.clone())
                .is_err()
        );
        let mut bad = placement;
        bad.bounds.min.x = 99.0;
        let mut vanilla = WdlFile::with_version(WdlVersion::Vanilla);
        assert!(
            vanilla
                .add_wmo_placement("World\\wmo\\bad.wmo".to_string(), bad)
                .is_err()
        );
    }

    #[test]
    fn unknown_chunk_authoring_roundtrips_and_rejects_known_names() {
        let mut file = WdlFile::create_empty(WdlVersion::Forever, &[]).unwrap();
        file.set_unknown_chunk("JUNK", vec![1, 2, 3]).unwrap();
        assert_eq!(file.unknown_chunks().len(), 1);
        let chunk = &file.unknown_chunks()[0];
        assert_eq!(chunk.fourcc(), "JUNK");
        assert_eq!(chunk.magic, *b"KNUJ");
        assert_eq!(chunk.data, vec![1, 2, 3]);
        file.set_unknown_chunk("JUNK", vec![4, 5]).unwrap();
        assert_eq!(file.unknown_chunks().len(), 1);
        assert_eq!(file.unknown_chunks()[0].data, vec![4, 5]);
        file.set_unknown_chunk("ABCD", vec![9]).unwrap();
        assert_eq!(file.unknown_chunks().len(), 2);
        let bytes = WdlParser::with_version(WdlVersion::Forever)
            .to_bytes_checked(&file)
            .unwrap();
        let mut parsed = WdlParser::with_version(WdlVersion::Forever)
            .parse(&mut Cursor::new(&bytes))
            .unwrap();
        let chunks = parsed.unknown_chunks();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].fourcc(), "JUNK");
        assert_eq!(chunks[0].data, vec![4, 5]);
        assert_eq!(chunks[1].fourcc(), "ABCD");
        assert_eq!(chunks[1].data, vec![9]);
        assert!(parsed.remove_unknown_chunk("JUNK").unwrap());
        assert!(!parsed.remove_unknown_chunk("JUNK").unwrap());
        assert_eq!(parsed.unknown_chunks().len(), 1);
        assert!(parsed.set_unknown_chunk("MVER", vec![]).is_err());
        assert!(parsed.set_unknown_chunk("MAHO", vec![]).is_err());
        assert!(parsed.set_unknown_chunk("ABC", vec![]).is_err());
        assert!(parsed.set_unknown_chunk("AB\nD", vec![]).is_err());
        assert!(parsed.remove_unknown_chunk("BAD").is_err());
        let snapshot = parsed.unknown_chunks();
        parsed.remove_unknown_chunk("ABCD").unwrap();
        assert_eq!(parsed.unknown_chunks().len(), 0);
        parsed.replace_unknown_chunks(&snapshot).unwrap();
        assert_eq!(parsed.unknown_chunks(), snapshot);
        let mut bad = snapshot.clone();
        bad[0].magic = *b"REVM";
        assert!(parsed.replace_unknown_chunks(&bad).is_err());
    }
}
