//! Semantic comparison of parsed root ADT files.
//!
//! Conversion tests compare typed fields before pixels. This module
//! reports content differences separately from version-specific fields
//! that a converter may legitimately add or remove.

use crate::api::RootAdt;
use crate::version::AdtVersion;
use crate::McnkChunk;
use std::fmt::Debug;

/// Summary of semantic differences between two root ADT files.
#[derive(Debug, Clone)]
pub struct AdtSemanticDiff {
    pub source_version: AdtVersion,
    pub target_version: AdtVersion,
    pub source_chunks: usize,
    pub target_chunks: usize,
    pub chunks_equal: bool,
    pub positions_differing: usize,
    pub header_flags_differing: usize,
    pub area_ids_differing: usize,
    pub holes_differing: usize,
    pub heights_differing: usize,
    pub normals_differing: usize,
    pub layer_counts_differing: usize,
    pub layer_texture_ids_differing: usize,
    pub layer_flags_differing: usize,
    pub layer_offsets_differing: usize,
    pub alpha_maps_differing: usize,
    pub shadows_differing: usize,
    pub vertex_colors_differing: usize,
    pub vertex_lighting_differing: usize,
    pub materials_differing: usize,
    pub liquid_differing: usize,
    pub object_refs_differing: usize,
    pub sound_emitters_differing: usize,
    pub textures_equal: bool,
    pub models_equal: bool,
    pub wmos_equal: bool,
    pub doodad_placements_equal: bool,
    pub wmo_placements_equal: bool,
    pub lost_fields: Vec<&'static str>,
    pub changed_fields: Vec<&'static str>,
    pub added_fields: Vec<&'static str>,
}

impl AdtSemanticDiff {
    /// True when all compared content fields are preserved, ignoring
    /// version-specific fields added or removed by the conversion.
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.chunks_equal
            && self.positions_differing == 0
            && self.header_flags_differing == 0
            && self.area_ids_differing == 0
            && self.holes_differing == 0
            && self.heights_differing == 0
            && self.normals_differing == 0
            && self.layer_counts_differing == 0
            && self.layer_texture_ids_differing == 0
            && self.layer_flags_differing == 0
            && self.layer_offsets_differing == 0
            && self.alpha_maps_differing == 0
            && self.shadows_differing == 0
            && self.vertex_colors_differing == 0
            && self.vertex_lighting_differing == 0
            && self.materials_differing == 0
            && self.liquid_differing == 0
            && self.object_refs_differing == 0
            && self.sound_emitters_differing == 0
            && self.textures_equal
            && self.models_equal
            && self.wmos_equal
            && self.doodad_placements_equal
            && self.wmo_placements_equal
    }

    /// True when all compared content is preserved. Added version fields
    /// are allowed; lost or changed existing fields are not.
    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
            && self.lost_fields.is_empty()
            && self.changed_fields.is_empty()
    }
}

fn same_debug<T: Debug>(left: &T, right: &T) -> bool {
    format!("{left:?}") == format!("{right:?}")
}

fn normalized_object_refs(chunk: &McnkChunk) -> (Vec<u32>, Vec<u32>) {
    let doodads = if let Some(refs) = &chunk.doodad_refs {
        refs.doodad_refs.clone()
    } else if let Some(refs) = &chunk.refs {
        refs.doodad_refs(chunk.header.n_doodad_refs as usize)
            .to_vec()
    } else {
        Vec::new()
    };
    let wmos = if let Some(refs) = &chunk.wmo_refs {
        refs.wmo_refs.clone()
    } else if let Some(refs) = &chunk.refs {
        refs.wmo_refs(chunk.header.n_doodad_refs as usize).to_vec()
    } else {
        Vec::new()
    };
    (doodads, wmos)
}

fn compare_optional<T: Debug>(
    name: &'static str,
    source: Option<&T>,
    target: Option<&T>,
    diff: &mut AdtSemanticDiff,
) {
    match (source, target) {
        (None, None) => {}
        (Some(_), None) => diff.lost_fields.push(name),
        (None, Some(_)) => diff.added_fields.push(name),
        (Some(left), Some(right)) => {
            if !same_debug(left, right) {
                diff.changed_fields.push(name);
            }
        }
    }
}

/// Compare two root ADT files (after split-file merge when needed).
#[must_use]
pub fn compare_root_adt(source: &RootAdt, target: &RootAdt) -> AdtSemanticDiff {
    let mut diff = AdtSemanticDiff {
        source_version: source.version,
        target_version: target.version,
        source_chunks: source.mcnk_chunks.len(),
        target_chunks: target.mcnk_chunks.len(),
        chunks_equal: source.mcnk_chunks.len() == target.mcnk_chunks.len(),
        positions_differing: 0,
        header_flags_differing: 0,
        area_ids_differing: 0,
        holes_differing: 0,
        heights_differing: 0,
        normals_differing: 0,
        layer_counts_differing: 0,
        layer_texture_ids_differing: 0,
        layer_flags_differing: 0,
        layer_offsets_differing: 0,
        alpha_maps_differing: 0,
        shadows_differing: 0,
        vertex_colors_differing: 0,
        vertex_lighting_differing: 0,
        materials_differing: 0,
        liquid_differing: 0,
        object_refs_differing: 0,
        sound_emitters_differing: 0,
        textures_equal: source.textures == target.textures,
        models_equal: source.models == target.models
            && source.model_indices == target.model_indices,
        wmos_equal: source.wmos == target.wmos && source.wmo_indices == target.wmo_indices,
        doodad_placements_equal: same_debug(&source.doodad_placements, &target.doodad_placements),
        wmo_placements_equal: same_debug(&source.wmo_placements, &target.wmo_placements),
        lost_fields: Vec::new(),
        changed_fields: Vec::new(),
        added_fields: Vec::new(),
    };

    for (source_chunk, target_chunk) in source.mcnk_chunks.iter().zip(target.mcnk_chunks.iter()) {
        if source_chunk.header.position != target_chunk.header.position {
            diff.positions_differing += 1;
        }
        if source_chunk.header.flags.value != target_chunk.header.flags.value {
            diff.header_flags_differing += 1;
        }
        if source_chunk.header.area_id != target_chunk.header.area_id {
            diff.area_ids_differing += 1;
        }
        if source_chunk.header.holes_low_res != target_chunk.header.holes_low_res
            || source_chunk.header.holes_high_res() != target_chunk.header.holes_high_res()
        {
            diff.holes_differing += 1;
        }

        let source_heights = source_chunk
            .heights
            .as_ref()
            .map(|chunk| chunk.heights.as_slice());
        let target_heights = target_chunk
            .heights
            .as_ref()
            .map(|chunk| chunk.heights.as_slice());
        if source_heights != target_heights {
            diff.heights_differing += 1;
        }

        let source_normals = source_chunk.normals.as_ref().map(|chunk| {
            chunk
                .normals
                .iter()
                .map(|normal| (normal.x, normal.y, normal.z))
                .collect::<Vec<_>>()
        });
        let target_normals = target_chunk.normals.as_ref().map(|chunk| {
            chunk
                .normals
                .iter()
                .map(|normal| (normal.x, normal.y, normal.z))
                .collect::<Vec<_>>()
        });
        if source_normals != target_normals {
            diff.normals_differing += 1;
        }

        let source_layers = source_chunk
            .layers
            .as_ref()
            .map(|chunk| chunk.layers.as_slice())
            .unwrap_or(&[]);
        let target_layers = target_chunk
            .layers
            .as_ref()
            .map(|chunk| chunk.layers.as_slice())
            .unwrap_or(&[]);
        if source_layers.len() != target_layers.len() {
            diff.layer_counts_differing += 1;
        }
        let source_ids = source_layers
            .iter()
            .map(|layer| layer.texture_id)
            .collect::<Vec<_>>();
        let target_ids = target_layers
            .iter()
            .map(|layer| layer.texture_id)
            .collect::<Vec<_>>();
        if source_ids != target_ids {
            diff.layer_texture_ids_differing += 1;
        }
        let source_flags = source_layers
            .iter()
            .map(|layer| layer.flags.value)
            .collect::<Vec<_>>();
        let target_flags = target_layers
            .iter()
            .map(|layer| layer.flags.value)
            .collect::<Vec<_>>();
        if source_flags != target_flags {
            diff.layer_flags_differing += 1;
        }
        let source_offsets = source_layers
            .iter()
            .map(|layer| layer.offset_in_mcal)
            .collect::<Vec<_>>();
        let target_offsets = target_layers
            .iter()
            .map(|layer| layer.offset_in_mcal)
            .collect::<Vec<_>>();
        if source_offsets != target_offsets {
            diff.layer_offsets_differing += 1;
        }

        let source_alpha = source_chunk
            .alpha
            .as_ref()
            .map(|chunk| chunk.data.as_slice());
        let target_alpha = target_chunk
            .alpha
            .as_ref()
            .map(|chunk| chunk.data.as_slice());
        if source_alpha != target_alpha {
            diff.alpha_maps_differing += 1;
        }

        let source_shadow = source_chunk
            .shadow
            .as_ref()
            .map(|chunk| chunk.shadow_map.as_slice());
        let target_shadow = target_chunk
            .shadow
            .as_ref()
            .map(|chunk| chunk.shadow_map.as_slice());
        if source_shadow != target_shadow {
            diff.shadows_differing += 1;
        }

        if !same_debug(&source_chunk.vertex_colors, &target_chunk.vertex_colors) {
            diff.vertex_colors_differing += 1;
        }
        if !same_debug(&source_chunk.vertex_lighting, &target_chunk.vertex_lighting) {
            diff.vertex_lighting_differing += 1;
        }
        if !same_debug(&source_chunk.materials, &target_chunk.materials) {
            diff.materials_differing += 1;
        }
        if !same_debug(&source_chunk.liquid, &target_chunk.liquid) {
            diff.liquid_differing += 1;
        }
        if normalized_object_refs(source_chunk) != normalized_object_refs(target_chunk) {
            diff.object_refs_differing += 1;
        }
        if !same_debug(&source_chunk.sound_emitters, &target_chunk.sound_emitters) {
            diff.sound_emitters_differing += 1;
        }
    }

    compare_optional(
        "flight_bounds",
        source.flight_bounds.as_ref(),
        target.flight_bounds.as_ref(),
        &mut diff,
    );
    compare_optional(
        "water_data",
        source.water_data.as_ref(),
        target.water_data.as_ref(),
        &mut diff,
    );
    compare_optional(
        "texture_flags",
        source.texture_flags.as_ref(),
        target.texture_flags.as_ref(),
        &mut diff,
    );
    compare_optional(
        "texture_amplifier",
        source.texture_amplifier.as_ref(),
        target.texture_amplifier.as_ref(),
        &mut diff,
    );
    compare_optional(
        "texture_params",
        source.texture_params.as_ref(),
        target.texture_params.as_ref(),
        &mut diff,
    );
    compare_optional(
        "blend_mesh_headers",
        source.blend_mesh_headers.as_ref(),
        target.blend_mesh_headers.as_ref(),
        &mut diff,
    );
    compare_optional(
        "blend_mesh_bounds",
        source.blend_mesh_bounds.as_ref(),
        target.blend_mesh_bounds.as_ref(),
        &mut diff,
    );
    compare_optional(
        "blend_mesh_vertices",
        source.blend_mesh_vertices.as_ref(),
        target.blend_mesh_vertices.as_ref(),
        &mut diff,
    );
    compare_optional(
        "blend_mesh_indices",
        source.blend_mesh_indices.as_ref(),
        target.blend_mesh_indices.as_ref(),
        &mut diff,
    );

    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::mcnk::{McrdChunk, McrfChunk, McrwChunk};

    #[test]
    fn normalized_object_refs_match_legacy_and_split_forms() {
        let mut legacy = McnkChunk {
            refs: Some(McrfChunk {
                references: vec![10, 20],
            }),
            ..Default::default()
        };
        legacy.header.n_doodad_refs = 1;
        let split = McnkChunk {
            doodad_refs: Some(McrdChunk {
                doodad_refs: vec![10],
            }),
            wmo_refs: Some(McrwChunk { wmo_refs: vec![20] }),
            ..Default::default()
        };
        assert_eq!(
            normalized_object_refs(&legacy),
            normalized_object_refs(&split)
        );
    }
}
