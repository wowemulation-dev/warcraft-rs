//! WMO internal doodad resolution and placement transforms.

use crate::chunks::ModdEntry;
use crate::root_parser::WmoRoot;

/// A resolved WMO internal doodad placement in WMO-local space.
#[derive(Debug, Clone, PartialEq)]
pub struct WmoDoodadPlacement {
    /// Model path from `MODN`.
    pub name: String,
    /// Placement position in WMO local coordinates.
    pub position: [f32; 3],
    /// Placement quaternion `[x, y, z, w]`.
    pub orientation: [f32; 4],
    /// Uniform scale.
    pub scale: f32,
    /// Vertex color from `MODD`.
    pub color: [u8; 4],
}

impl WmoDoodadPlacement {
    /// Transform a raw M2 model-space vertex into WMO-local space.
    pub fn transform_point(&self, raw: [f32; 3]) -> [f32; 3] {
        let scaled = [
            raw[0] * self.scale,
            raw[1] * self.scale,
            raw[2] * self.scale,
        ];
        let rotated = rotate_quaternion(scaled, self.orientation);
        [
            rotated[0] + self.position[0],
            rotated[1] + self.position[1],
            rotated[2] + self.position[2],
        ]
    }
}

fn rotate_quaternion(v: [f32; 3], q: [f32; 4]) -> [f32; 3] {
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if length < 1e-6 {
        return v;
    }
    let q = [q[0] / length, q[1] / length, q[2] / length, q[3] / length];
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let qv = [q[0], q[1], q[2]];
    let uv = cross(qv, v);
    let uuv = cross(qv, uv);
    [
        v[0] + 2.0 * (q[3] * uv[0] + uuv[0]),
        v[1] + 2.0 * (q[3] * uv[1] + uuv[1]),
        v[2] + 2.0 * (q[3] * uv[2] + uuv[2]),
    ]
}

impl WmoRoot {
    /// Resolve a `MODD` name byte offset against `MODN`.
    #[must_use]
    pub fn resolve_doodad_name(&self, name_offset: u32) -> Option<&str> {
        if let Some(index) = self
            .doodad_name_offsets
            .iter()
            .position(|&offset| offset == name_offset)
            && let Some(name) = self.doodad_names.get(index)
        {
            return Some(name.as_str());
        }
        self.doodad_names
            .get(name_offset as usize)
            .map(String::as_str)
    }

    /// Resolve the doodads for a `MODS` set index.
    ///
    /// When the set exists, its `start_index`/`count` range is used. If no
    /// matching set exists (or the WMO has no sets), all `MODD` definitions
    /// are returned.
    #[must_use]
    pub fn doodad_placements_for_set(&self, set_index: u16) -> Vec<WmoDoodadPlacement> {
        let indices: Vec<usize> = if let Some(set) = self.doodad_sets.get(set_index as usize) {
            let start = set.start_index as usize;
            let end = start.saturating_add(set.count as usize);
            (start..end.min(self.doodad_defs.len())).collect()
        } else {
            (0..self.doodad_defs.len()).collect()
        };
        indices
            .into_iter()
            .filter_map(|index| self.resolve_doodad_placement(index))
            .collect()
    }

    fn resolve_doodad_placement(&self, index: usize) -> Option<WmoDoodadPlacement> {
        let definition = self.doodad_defs.get(index)?;
        let name = self
            .resolve_doodad_name(definition.name_index())?
            .to_string();
        Some(WmoDoodadPlacement {
            name,
            position: definition.position,
            orientation: definition.orientation,
            scale: definition.scale,
            color: definition.color,
        })
    }
}

/// Resolve a single `MODD` definition.
#[must_use]
pub fn resolve_doodad_placement(
    root: &WmoRoot,
    definition: &ModdEntry,
) -> Option<WmoDoodadPlacement> {
    let name = root
        .resolve_doodad_name(definition.name_index())?
        .to_string();
    Some(WmoDoodadPlacement {
        name,
        position: definition.position,
        orientation: definition.orientation,
        scale: definition.scale,
        color: definition.color,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_with_scale_translation_and_quaternion() {
        let placement = WmoDoodadPlacement {
            name: "doodad.m2".to_string(),
            position: [1.0, 2.0, 3.0],
            orientation: [0.0, 0.0, 0.0, 1.0],
            scale: 2.0,
            color: [0, 0, 0, 255],
        };
        assert_eq!(placement.transform_point([1.0, -1.0, 0.5]), [3.0, 0.0, 4.0]);
    }
}
