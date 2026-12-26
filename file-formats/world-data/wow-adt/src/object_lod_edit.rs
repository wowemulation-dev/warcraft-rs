//! `_obj1` object-LOD placement editing helpers.

use crate::api::LodAdt;
use crate::chunk_id::ChunkId;
use crate::chunks::{Obj1M2Placement, Obj1VisibilityInfo, Obj1WmoPlacement};
use crate::error::{AdtError, Result};
use crate::placement_transform::PlacementTransform;

fn effective_scale(scale: u16) -> f32 {
    if scale == 0 {
        1.0
    } else {
        f32::from(scale) / 1024.0
    }
}

fn validate_m2_placement(placement: &Obj1M2Placement) -> Result<()> {
    if !placement.position.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "object-LOD M2 placement position must be finite".to_string(),
        ));
    }
    if !placement.rotation.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "object-LOD M2 placement rotation must be finite".to_string(),
        ));
    }
    if placement.scale == 0 {
        return Err(AdtError::ValidationFailed(
            "object-LOD M2 placement scale must be non-zero".to_string(),
        ));
    }
    Ok(())
}

fn validate_wmo_placement(placement: &Obj1WmoPlacement) -> Result<()> {
    if !placement.position.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "object-LOD WMO placement position must be finite".to_string(),
        ));
    }
    if !placement.rotation.iter().all(|value| value.is_finite()) {
        return Err(AdtError::ValidationFailed(
            "object-LOD WMO placement rotation must be finite".to_string(),
        ));
    }
    if placement.scale == 0 {
        return Err(AdtError::ValidationFailed(
            "object-LOD WMO placement scale must be non-zero".to_string(),
        ));
    }
    Ok(())
}

fn validate_visibility(visibility: &Obj1VisibilityInfo) -> Result<()> {
    if !visibility.bounds_min.iter().all(|value| value.is_finite())
        || !visibility.bounds_max.iter().all(|value| value.is_finite())
        || !visibility.radius.is_finite()
    {
        return Err(AdtError::ValidationFailed(
            "object-LOD visibility bounds and radius must be finite".to_string(),
        ));
    }
    Ok(())
}

fn visibility_radius(bounds_min: [f32; 3], bounds_max: [f32; 3]) -> f32 {
    (0..3)
        .map(|axis| bounds_max[axis] - bounds_min[axis])
        .fold(0.0f32, f32::max)
}

fn transform_visibility(
    old_position: [f32; 3],
    old_rotation: [f32; 3],
    old_scale: u16,
    new_position: [f32; 3],
    new_rotation: [f32; 3],
    new_scale: u16,
    visibility: &Obj1VisibilityInfo,
) -> Obj1VisibilityInfo {
    let old_transform =
        PlacementTransform::new(old_position, old_rotation, effective_scale(old_scale));
    let new_transform =
        PlacementTransform::new(new_position, new_rotation, effective_scale(new_scale));
    let (bounds_min, bounds_max) = PlacementTransform::transform_world_bounds(
        &old_transform,
        &new_transform,
        visibility.bounds_min,
        visibility.bounds_max,
    );
    Obj1VisibilityInfo {
        bounds_min,
        bounds_max,
        radius: visibility_radius(bounds_min, bounds_max),
    }
}

fn extend_end_bands(offset: &mut [u32; 3], length: &mut [u32; 3], old_len: usize) {
    for band in 0..3 {
        if length[band] > 0 && offset[band] as usize + length[band] as usize == old_len {
            length[band] += 1;
        }
    }
}

fn adjust_remove_bands(offset: &mut [u32; 3], length: &mut [u32; 3], index: usize) {
    for band in 0..3 {
        let start = offset[band] as usize;
        let count = length[band] as usize;
        if start > index {
            offset[band] -= 1;
        } else if count > 0 && index >= start && index < start + count {
            length[band] -= 1;
        }
    }
}

impl LodAdt {
    /// Find the object-LOD M2 placement index with a matching unique ID.
    #[must_use]
    pub fn m2_index_for_unique_id(&self, unique_id: u32) -> Option<usize> {
        self.m2_placements
            .iter()
            .position(|placement| placement.id == unique_id)
    }

    /// Find the object-LOD WMO placement index with a matching unique ID.
    #[must_use]
    pub fn wmo_index_for_unique_id(&self, unique_id: u32) -> Option<usize> {
        self.wmo_placements
            .iter()
            .position(|placement| placement.id == unique_id)
    }

    /// Replace one object-LOD M2 placement and its visibility record.
    pub fn replace_m2_placement(
        &mut self,
        index: usize,
        placement: Obj1M2Placement,
        visibility: Option<Obj1VisibilityInfo>,
    ) -> Result<bool> {
        validate_m2_placement(&placement)?;
        let previous = self
            .m2_placements
            .get(index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "M2 object-LOD placement {index} is out of range ({} placements)",
                    self.m2_placements.len()
                ))
            })?
            .clone();
        let mut changed = previous != placement;
        if let Some(visibility) = &visibility {
            validate_visibility(visibility)?;
            if let Some(slot) = self.m2_visibility.get_mut(index) {
                if *slot != *visibility {
                    *slot = visibility.clone();
                    changed = true;
                }
            } else if self.m2_placements.len() == self.m2_visibility.len() + 1
                && index == self.m2_visibility.len()
            {
                self.m2_visibility.push(visibility.clone());
                changed = true;
            } else if !self.m2_visibility.is_empty() {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD M2 visibility index {index} is out of range ({} records)",
                    self.m2_visibility.len()
                )));
            }
        }
        if !changed {
            return Ok(false);
        }
        self.m2_placements[index] = placement;
        self.rewrite_m2_chunks()?;
        Ok(true)
    }

    /// Replace one object-LOD WMO placement and its visibility record.
    pub fn replace_wmo_placement(
        &mut self,
        index: usize,
        placement: Obj1WmoPlacement,
        visibility: Option<Obj1VisibilityInfo>,
    ) -> Result<bool> {
        validate_wmo_placement(&placement)?;
        let previous = self
            .wmo_placements
            .get(index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "WMO object-LOD placement {index} is out of range ({} placements)",
                    self.wmo_placements.len()
                ))
            })?
            .clone();
        let mut changed = previous != placement;
        if let Some(visibility) = &visibility {
            validate_visibility(visibility)?;
            if let Some(slot) = self.wmo_visibility.get_mut(index) {
                if *slot != *visibility {
                    *slot = visibility.clone();
                    changed = true;
                }
            } else if self.wmo_placements.len() == self.wmo_visibility.len() + 1
                && index == self.wmo_visibility.len()
            {
                self.wmo_visibility.push(visibility.clone());
                changed = true;
            } else if !self.wmo_visibility.is_empty() {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD WMO visibility index {index} is out of range ({} records)",
                    self.wmo_visibility.len()
                )));
            }
        }
        if !changed {
            return Ok(false);
        }
        self.wmo_placements[index] = placement;
        self.rewrite_wmo_chunks()?;
        Ok(true)
    }

    /// Update an object-LOD M2 placement transform and visibility bounds.
    pub fn set_m2_placement_transform(
        &mut self,
        index: usize,
        position: [f32; 3],
        rotation: [f32; 3],
        scale: u16,
    ) -> Result<bool> {
        let previous = self
            .m2_placements
            .get(index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "M2 object-LOD placement {index} is out of range ({} placements)",
                    self.m2_placements.len()
                ))
            })?
            .clone();
        if previous.position == position && previous.rotation == rotation && previous.scale == scale
        {
            return Ok(false);
        }
        if !position.iter().all(|value| value.is_finite())
            || !rotation.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(
                "object-LOD M2 placement transform must be finite".to_string(),
            ));
        }
        if scale == 0 {
            return Err(AdtError::ValidationFailed(
                "object-LOD M2 placement scale must be non-zero".to_string(),
            ));
        }
        let visibility = self.m2_visibility.get(index).map(|visibility| {
            transform_visibility(
                previous.position,
                previous.rotation,
                previous.scale,
                position,
                rotation,
                scale,
                visibility,
            )
        });
        let mut placement = previous;
        placement.position = position;
        placement.rotation = rotation;
        placement.scale = scale;
        self.replace_m2_placement(index, placement, visibility)
    }

    /// Update an object-LOD WMO placement transform and visibility bounds.
    pub fn set_wmo_placement_transform(
        &mut self,
        index: usize,
        position: [f32; 3],
        rotation: [f32; 3],
        scale: u16,
    ) -> Result<bool> {
        let previous = self
            .wmo_placements
            .get(index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "WMO object-LOD placement {index} is out of range ({} placements)",
                    self.wmo_placements.len()
                ))
            })?
            .clone();
        if previous.position == position && previous.rotation == rotation && previous.scale == scale
        {
            return Ok(false);
        }
        if !position.iter().all(|value| value.is_finite())
            || !rotation.iter().all(|value| value.is_finite())
        {
            return Err(AdtError::ValidationFailed(
                "object-LOD WMO placement transform must be finite".to_string(),
            ));
        }
        if scale == 0 {
            return Err(AdtError::ValidationFailed(
                "object-LOD WMO placement scale must be non-zero".to_string(),
            ));
        }
        let visibility = self.wmo_visibility.get(index).map(|visibility| {
            transform_visibility(
                previous.position,
                previous.rotation,
                previous.scale,
                position,
                rotation,
                scale,
                visibility,
            )
        });
        let mut placement = previous;
        placement.position = position;
        placement.rotation = rotation;
        placement.scale = scale;
        self.replace_wmo_placement(index, placement, visibility)
    }

    /// Append one object-LOD M2 placement, visibility record, liquid height,
    /// and extend object-LOD bands ending at the previous array length.
    pub fn add_m2_placement(
        &mut self,
        placement: Obj1M2Placement,
        visibility: Option<Obj1VisibilityInfo>,
        liquid_height: f32,
    ) -> Result<usize> {
        validate_m2_placement(&placement)?;
        if !liquid_height.is_finite() {
            return Err(AdtError::ValidationFailed(
                "object-LOD M2 liquid height must be finite".to_string(),
            ));
        }
        if let Some(visibility) = &visibility {
            validate_visibility(visibility)?;
        }
        let old_len = self.m2_placements.len();
        if !self.m2_visibility.is_empty() {
            if self.m2_visibility.len() != old_len {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD MLDX has {} records for {old_len} M2 placements",
                    self.m2_visibility.len()
                )));
            }
            let visibility = visibility.ok_or_else(|| {
                AdtError::ValidationFailed(
                    "object-LOD M2 visibility is required when MLDX records exist".to_string(),
                )
            })?;
            self.m2_visibility.push(visibility);
        } else if let Some(visibility) = visibility
            && old_len == 0
        {
            self.m2_visibility.push(visibility);
        }
        if let Some(heights) = &mut self.m2_liquid_heights {
            if !heights.heights.is_empty() && heights.heights.len() != old_len {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD MLDL has {} heights for {old_len} M2 placements",
                    heights.heights.len()
                )));
            }
            heights.heights.push(liquid_height);
        }
        if let Some(levels) = &mut self.object_lod_levels {
            extend_end_bands(
                &mut levels.m2_lod_offset,
                &mut levels.m2_lod_length,
                old_len,
            );
        }
        let index = old_len;
        self.m2_placements.push(placement);
        self.rewrite_m2_chunks()?;
        Ok(index)
    }

    /// Remove one object-LOD M2 placement and keep visibility/liquid/bands in
    /// sync.
    pub fn remove_m2_placement(&mut self, index: usize) -> Result<Obj1M2Placement> {
        let old_len = self.m2_placements.len();
        if index >= old_len {
            return Err(AdtError::ValidationFailed(format!(
                "M2 object-LOD placement {index} is out of range ({old_len} placements)"
            )));
        }
        if !self.m2_visibility.is_empty() && self.m2_visibility.len() != old_len {
            return Err(AdtError::ValidationFailed(format!(
                "object-LOD MLDX has {} records for {old_len} M2 placements",
                self.m2_visibility.len()
            )));
        }
        let removed = self.m2_placements.remove(index);
        if index < self.m2_visibility.len() {
            self.m2_visibility.remove(index);
        }
        if let Some(heights) = &mut self.m2_liquid_heights
            && !heights.heights.is_empty()
        {
            if heights.heights.len() != old_len {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD MLDL has {} heights for {old_len} M2 placements",
                    heights.heights.len()
                )));
            }
            heights.heights.remove(index);
        }
        if let Some(levels) = &mut self.object_lod_levels {
            adjust_remove_bands(&mut levels.m2_lod_offset, &mut levels.m2_lod_length, index);
        }
        self.rewrite_m2_chunks()?;
        Ok(removed)
    }

    /// Append one object-LOD WMO placement, visibility record, and extend
    /// object-LOD WMO bands ending at the previous array length.
    pub fn add_wmo_placement(
        &mut self,
        placement: Obj1WmoPlacement,
        visibility: Option<Obj1VisibilityInfo>,
    ) -> Result<usize> {
        validate_wmo_placement(&placement)?;
        if let Some(visibility) = &visibility {
            validate_visibility(visibility)?;
        }
        let old_len = self.wmo_placements.len();
        if !self.wmo_visibility.is_empty() {
            if self.wmo_visibility.len() != old_len {
                return Err(AdtError::ValidationFailed(format!(
                    "object-LOD MLMX has {} records for {old_len} WMO placements",
                    self.wmo_visibility.len()
                )));
            }
            let visibility = visibility.ok_or_else(|| {
                AdtError::ValidationFailed(
                    "object-LOD WMO visibility is required when MLMX records exist".to_string(),
                )
            })?;
            self.wmo_visibility.push(visibility);
        } else if let Some(visibility) = visibility
            && old_len == 0
        {
            self.wmo_visibility.push(visibility);
        }
        if let Some(levels) = &mut self.object_lod_levels {
            extend_end_bands(
                &mut levels.wmo_lod_offset,
                &mut levels.wmo_lod_length,
                old_len,
            );
        }
        let index = old_len;
        self.wmo_placements.push(placement);
        self.rewrite_wmo_chunks()?;
        Ok(index)
    }

    /// Remove one object-LOD WMO placement and keep visibility/bands in sync.
    pub fn remove_wmo_placement(&mut self, index: usize) -> Result<Obj1WmoPlacement> {
        let old_len = self.wmo_placements.len();
        if index >= old_len {
            return Err(AdtError::ValidationFailed(format!(
                "WMO object-LOD placement {index} is out of range ({old_len} placements)"
            )));
        }
        if !self.wmo_visibility.is_empty() && self.wmo_visibility.len() != old_len {
            return Err(AdtError::ValidationFailed(format!(
                "object-LOD MLMX has {} records for {old_len} WMO placements",
                self.wmo_visibility.len()
            )));
        }
        let removed = self.wmo_placements.remove(index);
        if index < self.wmo_visibility.len() {
            self.wmo_visibility.remove(index);
        }
        if let Some(levels) = &mut self.object_lod_levels {
            adjust_remove_bands(
                &mut levels.wmo_lod_offset,
                &mut levels.wmo_lod_length,
                index,
            );
        }
        self.rewrite_wmo_chunks()?;
        Ok(removed)
    }

    fn rewrite_m2_chunks(&mut self) -> Result<()> {
        let mldd = self
            .m2_placements
            .iter()
            .flat_map(Obj1M2Placement::to_bytes)
            .collect();
        self.replace_lod_chunk_data(ChunkId::MLDD, mldd)?;
        if !self.m2_visibility.is_empty() {
            let mldx = self
                .m2_visibility
                .iter()
                .flat_map(Obj1VisibilityInfo::to_bytes)
                .collect();
            self.replace_lod_chunk_data(ChunkId::MLDX, mldx)?;
        }
        if let Some(heights) = &self.m2_liquid_heights {
            self.replace_lod_chunk_data(ChunkId::MLDL, heights.to_bytes())?;
        }
        self.rewrite_object_lod_levels_chunk()
    }

    fn rewrite_wmo_chunks(&mut self) -> Result<()> {
        let mlmd = self
            .wmo_placements
            .iter()
            .flat_map(Obj1WmoPlacement::to_bytes)
            .collect();
        self.replace_lod_chunk_data(ChunkId::MLMD, mlmd)?;
        if !self.wmo_visibility.is_empty() {
            let mlmx = self
                .wmo_visibility
                .iter()
                .flat_map(Obj1VisibilityInfo::to_bytes)
                .collect();
            self.replace_lod_chunk_data(ChunkId::MLMX, mlmx)?;
        }
        self.rewrite_object_lod_levels_chunk()
    }

    fn rewrite_object_lod_levels_chunk(&mut self) -> Result<()> {
        if let Some(levels) = &self.object_lod_levels {
            self.replace_lod_chunk_data(ChunkId::MLFD, levels.to_bytes())?;
        }
        Ok(())
    }

    /// Append a zero liquid height entry when MLDL exists and is empty, as
    /// part of ensuring new placements have aligned liquid data.
    pub fn ensure_m2_liquid_height_alignment(&mut self) -> Result<()> {
        let updated = if let Some(heights) = &mut self.m2_liquid_heights {
            let target = self.m2_placements.len();
            if heights.heights.len() < target {
                heights.heights.resize(target, 0.0);
                Some(heights.to_bytes())
            } else {
                None
            }
        } else {
            None
        };
        if let Some(bytes) = updated {
            self.replace_lod_chunk_data(ChunkId::MLDL, bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::LodChunk;
    use crate::chunks::{Obj1LiquidHeights, Obj1LodLevels};
    use crate::version::AdtVersion;

    fn lod() -> LodAdt {
        let m2 = Obj1M2Placement {
            m2_id: 100,
            id: 1,
            position: [10.0, 5.0, 20.0],
            rotation: [0.0, 90.0, 0.0],
            scale: 1024,
            flags: 96,
        };
        let origin = crate::placement_transform::placement_world_position([10.0, 5.0, 20.0]);
        let visibility = Obj1VisibilityInfo {
            bounds_min: [origin[0] - 1.0, origin[1] - 2.0, origin[2]],
            bounds_max: [origin[0] + 1.0, origin[1] + 2.0, origin[2] + 3.0],
            radius: 4.0,
        };
        let levels = Obj1LodLevels {
            m2_lod_offset: [0, 0, 0],
            m2_lod_length: [1, 0, 0],
            wmo_lod_offset: [0, 0, 0],
            wmo_lod_length: [1, 0, 0],
        };
        let wmo = Obj1WmoPlacement {
            wmo_id: 200,
            id: 2,
            position: [30.0, 10.0, 40.0],
            rotation: [0.0, 45.0, 0.0],
            flags: 12,
            doodad_set: 0,
            name_set: 0,
            scale: 1024,
        };
        let chunks = vec![
            LodChunk {
                id: ChunkId::MLFD,
                data: levels.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDD,
                data: m2.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDX,
                data: visibility.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLDL,
                data: Obj1LiquidHeights { heights: vec![0.0] }.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLMD,
                data: wmo.to_bytes(),
            },
            LodChunk {
                id: ChunkId::MLMX,
                data: visibility.to_bytes(),
            },
        ];
        LodAdt {
            version: AdtVersion::Cataclysm,
            header: None,
            heights: None,
            indices: None,
            lod_levels: None,
            quad_tree: None,
            skirt_indices: None,
            liquid_headers: Vec::new(),
            liquid_indices: Vec::new(),
            liquid_vertices: Vec::new(),
            liquid_patches: None,
            shore_distance: None,
            object_lod_levels: Some(Box::new(levels)),
            m2_liquid_heights: Some(Box::new(Obj1LiquidHeights { heights: vec![0.0] })),
            m2_placements: vec![m2],
            m2_visibility: vec![visibility.clone()],
            wmo_placements: vec![wmo],
            wmo_visibility: vec![visibility],
            chunks,
        }
    }

    #[test]
    fn add_remove_m2_placement_updates_arrays_bands_and_chunks() {
        let mut lod = lod();
        let added = Obj1M2Placement {
            m2_id: 101,
            id: 3,
            position: [50.0, 6.0, 60.0],
            rotation: [0.0, 180.0, 0.0],
            scale: 2048,
            flags: 96,
        };
        let visibility = Obj1VisibilityInfo {
            bounds_min: [48.0, 4.0, 58.0],
            bounds_max: [52.0, 8.0, 62.0],
            radius: 4.0,
        };
        assert_eq!(
            lod.add_m2_placement(added.clone(), Some(visibility.clone()), 12.5)
                .unwrap(),
            1
        );
        assert_eq!(lod.m2_placements.len(), 2);
        assert_eq!(lod.m2_visibility.len(), 2);
        assert_eq!(
            lod.m2_liquid_heights.as_ref().unwrap().heights,
            vec![0.0, 12.5]
        );
        let levels = lod.object_lod_levels.as_ref().unwrap();
        assert_eq!(levels.m2_lod_length, [2, 0, 0]);
        assert_eq!(lod.m2_index_for_unique_id(3), Some(1));
        assert_eq!(
            lod.chunk_data(ChunkId::MLDD).unwrap().len(),
            2 * Obj1M2Placement::SIZE
        );
        assert!(lod.validate().is_empty(), "{:?}", lod.validate());

        lod.remove_m2_placement(0).unwrap();
        assert_eq!(lod.m2_placements.len(), 1);
        assert_eq!(lod.m2_placements[0].id, 3);
        assert_eq!(lod.m2_visibility[0], visibility);
        assert_eq!(lod.m2_liquid_heights.as_ref().unwrap().heights, vec![12.5]);
        let levels = lod.object_lod_levels.as_ref().unwrap();
        assert_eq!(levels.m2_lod_length, [1, 0, 0]);
        lod.ensure_m2_liquid_height_alignment()
            .expect("align liquid heights");
        assert!(lod.validate().is_empty(), "{:?}", lod.validate());
    }

    #[test]
    fn add_remove_wmo_placement_updates_arrays_bands_and_chunks() {
        let mut lod = lod();
        let added = Obj1WmoPlacement {
            wmo_id: 201,
            id: 4,
            position: [70.0, 11.0, 80.0],
            rotation: [0.0, 270.0, 0.0],
            flags: 12,
            doodad_set: 1,
            name_set: 2,
            scale: 1536,
        };
        let visibility = Obj1VisibilityInfo {
            bounds_min: [68.0, 9.0, 78.0],
            bounds_max: [72.0, 13.0, 82.0],
            radius: 4.0,
        };
        assert_eq!(
            lod.add_wmo_placement(added, Some(visibility.clone()))
                .unwrap(),
            1
        );
        assert_eq!(lod.wmo_placements.len(), 2);
        assert_eq!(lod.wmo_visibility.len(), 2);
        let levels = lod.object_lod_levels.as_ref().unwrap();
        assert_eq!(levels.wmo_lod_length, [2, 0, 0]);
        assert_eq!(lod.wmo_index_for_unique_id(4), Some(1));
        assert_eq!(
            lod.chunk_data(ChunkId::MLMD).unwrap().len(),
            2 * Obj1WmoPlacement::SIZE
        );
        lod.remove_wmo_placement(1).unwrap();
        assert_eq!(lod.wmo_placements.len(), 1);
        assert_eq!(lod.wmo_placements[0].id, 2);
        assert_eq!(lod.m2_placements.len(), 1);
        assert!(lod.validate().is_empty(), "{:?}", lod.validate());
    }

    #[test]
    fn placement_transform_updates_visibility_bounds() {
        let mut lod = lod();
        let old_visibility = lod.m2_visibility[0].clone();
        assert!(
            lod.set_m2_placement_transform(0, [12.0, 5.0, 20.0], [0.0, 90.0, 0.0], 1024)
                .unwrap()
        );
        let visibility = &lod.m2_visibility[0];
        for axis in 0..3 {
            assert!(
                (visibility.bounds_max[axis]
                    - visibility.bounds_min[axis]
                    - (old_visibility.bounds_max[axis] - old_visibility.bounds_min[axis]))
                    .abs()
                    < 1e-3
            );
        }
        assert!((visibility.radius - 4.0).abs() < 1e-3);
        assert!(
            lod.set_m2_placement_transform(0, [12.0, 5.0, 20.0], [0.0, 90.0, 0.0], 2048)
                .unwrap()
        );
        let visibility = &lod.m2_visibility[0];
        assert!((visibility.radius - 8.0).abs() < 1e-3);
        assert_eq!(
            lod.chunk_data(ChunkId::MLDX).unwrap().len(),
            Obj1VisibilityInfo::SIZE
        );
    }
}
