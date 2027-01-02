//! MH2O liquid layer editing helpers.

use crate::chunks::mh2o::{Mh2oChunk, Mh2oEntry, VertexDataArray};
use crate::error::{AdtError, Result};

fn layer_bounds(chunk: &Mh2oChunk, chunk_index: usize, layer_index: usize) -> Result<()> {
    let entry = chunk.entries.get(chunk_index).ok_or_else(|| {
        AdtError::ValidationFailed(format!(
            "MH2O chunk entry {chunk_index} is out of range ({} entries)",
            chunk.entries.len()
        ))
    })?;
    if layer_index >= entry.instances.len() {
        return Err(AdtError::ValidationFailed(format!(
            "MH2O layer {layer_index} is out of range for chunk {chunk_index} ({} layers)",
            entry.instances.len()
        )));
    }
    Ok(())
}

impl Mh2oChunk {
    /// Replace one parsed MH2O chunk entry.
    ///
    /// Used by editor undo/redo to restore a previously captured entry.
    ///
    /// # Errors
    ///
    /// Returns [`AdtError::ValidationFailed`] when the chunk index is out of
    /// range or the entry's per-layer arrays are inconsistent.
    pub fn replace_entry(&mut self, chunk_index: usize, entry: Mh2oEntry) -> Result<()> {
        if chunk_index >= self.entries.len() {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O chunk entry {chunk_index} is out of range ({} entries)",
                self.entries.len()
            )));
        }
        if entry.vertex_data.len() != entry.instances.len()
            || entry.exists_bitmaps.len() != entry.instances.len()
        {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O entry {chunk_index} has {} layers, {} vertex arrays, and {} exists bitmaps",
                entry.instances.len(),
                entry.vertex_data.len(),
                entry.exists_bitmaps.len()
            )));
        }
        self.entries[chunk_index] = entry;
        Ok(())
    }

    /// Set every vertex and metadata height of one MH2O liquid layer.
    ///
    /// Returns `Ok(false)` when the layer already uses `height` everywhere.
    ///
    /// # Errors
    ///
    /// Returns [`AdtError::ValidationFailed`] for out-of-range indices,
    /// non-finite heights, or depth-only layers that have no height channel.
    pub fn set_layer_height(
        &mut self,
        chunk_index: usize,
        layer_index: usize,
        height: f32,
    ) -> Result<bool> {
        if !height.is_finite() {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O liquid height {height} is not finite"
            )));
        }
        layer_bounds(self, chunk_index, layer_index)?;
        let entry = &mut self.entries[chunk_index];
        let instance = &mut entry.instances[layer_index];
        let vertex_data = entry
            .vertex_data
            .get_mut(layer_index)
            .and_then(Option::as_mut);
        let mut changed = (instance.min_height_level - height).abs() > f32::EPSILON
            || (instance.max_height_level - height).abs() > f32::EPSILON;
        if let Some(data) = vertex_data {
            match data {
                VertexDataArray::HeightDepth(grid) => {
                    for vertex in grid.iter_mut().flatten() {
                        if (vertex.height - height).abs() > f32::EPSILON {
                            vertex.height = height;
                            changed = true;
                        }
                    }
                }
                VertexDataArray::HeightUv(grid) => {
                    for vertex in grid.iter_mut().flatten() {
                        if (vertex.height - height).abs() > f32::EPSILON {
                            vertex.height = height;
                            changed = true;
                        }
                    }
                }
                VertexDataArray::HeightUvDepth(grid) => {
                    for vertex in grid.iter_mut().flatten() {
                        if (vertex.height - height).abs() > f32::EPSILON {
                            vertex.height = height;
                            changed = true;
                        }
                    }
                }
                VertexDataArray::DepthOnly(_) => {
                    return Err(AdtError::ValidationFailed(format!(
                        "MH2O layer {layer_index} in chunk {chunk_index} is depth-only and has no height channel"
                    )));
                }
            }
        }
        instance.min_height_level = height;
        instance.max_height_level = height;
        Ok(changed)
    }

    /// Set every vertex depth/transparency value of one MH2O liquid layer.
    ///
    /// `depth` is normalized to `[0.0, 1.0]` and stored as a `u8` byte.
    /// Returns `Ok(false)` when every vertex already stores that byte.
    ///
    /// # Errors
    ///
    /// Returns [`AdtError::ValidationFailed`] for out-of-range indices,
    /// out-of-range depths, layers without vertex data, or height-UV layers
    /// that have no depth channel.
    pub fn set_layer_depth(
        &mut self,
        chunk_index: usize,
        layer_index: usize,
        depth: f32,
    ) -> Result<bool> {
        if !depth.is_finite() || !(0.0..=1.0).contains(&depth) {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O liquid depth {depth} must be normalized to [0.0, 1.0]"
            )));
        }
        layer_bounds(self, chunk_index, layer_index)?;
        let depth_byte = (depth * 255.0).round() as u8;
        let entry = &mut self.entries[chunk_index];
        let data = entry
            .vertex_data
            .get_mut(layer_index)
            .and_then(Option::as_mut)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "MH2O layer {layer_index} in chunk {chunk_index} has no vertex data"
                ))
            })?;
        let mut changed = false;
        match data {
            VertexDataArray::HeightDepth(grid) => {
                for vertex in grid.iter_mut().flatten() {
                    if vertex.depth != depth_byte {
                        vertex.depth = depth_byte;
                        changed = true;
                    }
                }
            }
            VertexDataArray::DepthOnly(grid) => {
                for vertex in grid.iter_mut().flatten() {
                    if vertex.depth != depth_byte {
                        vertex.depth = depth_byte;
                        changed = true;
                    }
                }
            }
            VertexDataArray::HeightUvDepth(grid) => {
                for vertex in grid.iter_mut().flatten() {
                    if vertex.depth != depth_byte {
                        vertex.depth = depth_byte;
                        changed = true;
                    }
                }
            }
            VertexDataArray::HeightUv(_) => {
                return Err(AdtError::ValidationFailed(format!(
                    "MH2O layer {layer_index} in chunk {chunk_index} is height-UV and has no depth channel"
                )));
            }
        }
        Ok(changed)
    }

    /// Enable or disable one tile in an MH2O layer's exists bitmap.
    ///
    /// The tile grid uses the instance's effective dimensions. An all-enabled
    /// mask is stored as `None` so no redundant exists bitmap is written.
    ///
    /// # Errors
    ///
    /// Returns [`AdtError::ValidationFailed`] for out-of-range chunk, layer,
    /// or tile coordinates.
    pub fn set_layer_tile_enabled(
        &mut self,
        chunk_index: usize,
        layer_index: usize,
        tile_x: usize,
        tile_y: usize,
        enabled: bool,
    ) -> Result<bool> {
        layer_bounds(self, chunk_index, layer_index)?;
        let entry = &mut self.entries[chunk_index];
        let (_, _, width, height) = entry.instances[layer_index].effective_dimensions();
        let width = usize::from(width);
        let height = usize::from(height);
        if tile_x >= width || tile_y >= height {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O tile ({tile_x},{tile_y}) is out of range for {width}x{height} layer {layer_index} in chunk {chunk_index}"
            )));
        }
        let tile_count = width * height;
        if tile_count == 0 || tile_count > 64 {
            return Err(AdtError::ValidationFailed(format!(
                "MH2O layer {layer_index} in chunk {chunk_index} has unsupported tile count {tile_count}"
            )));
        }
        let mask = if tile_count == 64 {
            u64::MAX
        } else {
            (1u64 << tile_count) - 1
        };
        let bit = 1u64 << (tile_y * width + tile_x);
        if entry.exists_bitmaps.len() <= layer_index {
            entry.exists_bitmaps.resize(layer_index + 1, None);
        }
        let current = entry
            .exists_bitmaps
            .get(layer_index)
            .copied()
            .flatten()
            .unwrap_or(mask)
            & mask;
        let updated = if enabled {
            current | bit
        } else {
            current & !bit
        } & mask;
        if updated == current {
            return Ok(false);
        }
        entry.exists_bitmaps[layer_index] = if updated == mask { None } else { Some(updated) };
        Ok(true)
    }

    /// Read a parsed MH2O entry by chunk index.
    ///
    /// # Errors
    ///
    /// Returns [`AdtError::ValidationFailed`] when the chunk index is out of
    /// range.
    pub fn entry(&self, chunk_index: usize) -> Result<&Mh2oEntry> {
        self.entries.get(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!(
                "MH2O chunk entry {chunk_index} is out of range ({} entries)",
                self.entries.len()
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::mh2o::{
        DepthOnlyVertex, HeightDepthVertex, HeightUvVertex, Mh2oInstance, UvMapEntry,
    };

    fn height_depth_entry() -> Mh2oEntry {
        let mut grid = Box::new([None; 81]);
        for y in 0..=2 {
            for x in 0..=2 {
                grid[y * 9 + x] = Some(HeightDepthVertex {
                    height: 100.0,
                    depth: 255,
                });
            }
        }
        Mh2oEntry {
            header: Default::default(),
            instances: vec![Mh2oInstance {
                liquid_type: 13,
                liquid_object_or_lvf: 0,
                min_height_level: 100.0,
                max_height_level: 100.0,
                x_offset: 0,
                y_offset: 0,
                width: 2,
                height: 2,
                offset_exists_bitmap: 0,
                offset_vertex_data: 1,
            }],
            vertex_data: vec![Some(VertexDataArray::HeightDepth(grid))],
            exists_bitmaps: vec![None],
            attributes: None,
        }
    }

    #[test]
    fn set_layer_height_updates_vertices_and_metadata() {
        let mut chunk = Mh2oChunk::new();
        chunk.entries[5] = height_depth_entry();
        assert!(chunk.set_layer_height(5, 0, 125.5).expect("set height"));
        let entry = chunk.entry(5).expect("entry");
        assert_eq!(entry.instances[0].min_height_level, 125.5);
        assert_eq!(entry.instances[0].max_height_level, 125.5);
        let Some(VertexDataArray::HeightDepth(grid)) = &entry.vertex_data[0] else {
            panic!("expected height-depth vertex data");
        };
        for y in 0..=2 {
            for x in 0..=2 {
                let vertex = grid[y * 9 + x].expect("vertex");
                assert_eq!(vertex.height, 125.5);
                assert_eq!(vertex.depth, 255);
            }
        }
        assert!(!chunk.set_layer_height(5, 0, 125.5).expect("no-op height"));
        assert!(chunk.set_layer_height(5, 0, f32::NAN).is_err());
        assert!(chunk.set_layer_height(5, 1, 10.0).is_err());
        assert!(chunk.set_layer_height(256, 0, 10.0).is_err());
    }

    #[test]
    fn set_layer_depth_quantizes_and_rejects_missing_channels() {
        let mut chunk = Mh2oChunk::new();
        chunk.entries[5] = height_depth_entry();
        assert!(chunk.set_layer_depth(5, 0, 0.5).expect("set depth"));
        let entry = chunk.entry(5).expect("entry");
        let Some(VertexDataArray::HeightDepth(grid)) = &entry.vertex_data[0] else {
            panic!("expected height-depth vertex data");
        };
        assert_eq!(grid[0].expect("vertex").depth, 128);
        assert!(!chunk.set_layer_depth(5, 0, 0.5).expect("no-op depth"));
        assert!(chunk.set_layer_depth(5, 0, 1.5).is_err());
        assert!(chunk.set_layer_depth(5, 0, f32::NAN).is_err());

        let mut uv_grid = Box::new([None; 81]);
        uv_grid[0] = Some(HeightUvVertex {
            height: 10.0,
            uv: UvMapEntry::default(),
        });
        chunk.entries[6].instances.push(Mh2oInstance::default());
        chunk.entries[6]
            .vertex_data
            .push(Some(VertexDataArray::HeightUv(uv_grid)));
        chunk.entries[6].exists_bitmaps.push(None);
        assert!(chunk.set_layer_depth(6, 0, 0.5).is_err());

        let mut depth_grid = Box::new([None; 81]);
        depth_grid[0] = Some(DepthOnlyVertex { depth: 10 });
        chunk.entries[7].instances.push(Mh2oInstance::default());
        chunk.entries[7]
            .vertex_data
            .push(Some(VertexDataArray::DepthOnly(depth_grid)));
        chunk.entries[7].exists_bitmaps.push(None);
        assert!(chunk.set_layer_height(7, 0, 20.0).is_err());
    }

    #[test]
    fn set_layer_tile_enabled_toggles_exists_bitmap() {
        let mut chunk = Mh2oChunk::new();
        chunk.entries[5] = height_depth_entry();
        assert!(
            chunk
                .set_layer_tile_enabled(5, 0, 1, 0, false)
                .expect("disable")
        );
        let entry = chunk.entry(5).expect("entry");
        assert_eq!(entry.exists_bitmaps[0], Some(0b1101));
        assert!(
            !chunk
                .set_layer_tile_enabled(5, 0, 1, 0, false)
                .expect("no-op disable")
        );
        assert!(
            chunk
                .set_layer_tile_enabled(5, 0, 1, 0, true)
                .expect("enable")
        );
        assert_eq!(chunk.entry(5).expect("entry").exists_bitmaps[0], None);
        assert!(
            !chunk
                .set_layer_tile_enabled(5, 0, 1, 0, true)
                .expect("no-op enable")
        );
        assert!(chunk.set_layer_tile_enabled(5, 0, 2, 0, false).is_err());
        assert!(chunk.set_layer_tile_enabled(5, 1, 0, 0, false).is_err());
    }

    #[test]
    fn replace_entry_restores_snapshot() {
        let mut chunk = Mh2oChunk::new();
        let original = height_depth_entry();
        chunk.entries[5] = original.clone();
        let mut changed = original.clone();
        changed.instances[0].min_height_level = 999.0;
        chunk.replace_entry(5, changed).expect("replace entry");
        assert_eq!(
            chunk.entry(5).expect("entry").instances[0].min_height_level,
            999.0
        );
        chunk.replace_entry(5, original).expect("restore entry");
        assert_eq!(
            chunk.entry(5).expect("entry").instances[0].min_height_level,
            100.0
        );
        let mut inconsistent = Mh2oEntry::default();
        inconsistent.instances.push(Mh2oInstance::default());
        assert!(chunk.replace_entry(5, inconsistent).is_err());
        assert!(chunk.replace_entry(256, Mh2oEntry::default()).is_err());
    }
}
