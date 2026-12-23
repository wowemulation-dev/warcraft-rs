//! Editing helpers for WDL files.

use crate::error::{Result, WdlError};
use crate::types::{
    BoundingBox, Chunk, HeightMapTile, HolesData, MODF_MAGIC, MWID_MAGIC, MWMO_MAGIC,
    ModelPlacement, WdlFile,
};
use crate::version::WdlVersion;

const MAP_GRID_SIZE: u32 = 64;

impl WdlFile {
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
}
