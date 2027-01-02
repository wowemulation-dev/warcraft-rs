//! Semantic comparison of parsed WMO root and group files.

use crate::group_parser::WmoGroup;
use crate::root_parser::WmoRoot;

fn same_debug<T: std::fmt::Debug>(left: &T, right: &T) -> bool {
    format!("{left:?}") == format!("{right:?}")
}

/// Summary of semantic differences between two WMO root files.
#[derive(Debug, Clone)]
pub struct WmoRootSemanticDiff {
    pub source_materials: usize,
    pub target_materials: usize,
    pub source_groups: usize,
    pub target_groups: usize,
    pub materials_equal: bool,
    pub groups_equal: bool,
    pub portals_equal: bool,
    pub portal_references_equal: bool,
    pub visible_blocks_equal: bool,
    pub lights_equal: bool,
    pub doodad_defs_equal: bool,
    pub doodad_sets_equal: bool,
    pub doodad_names_equal: bool,
    pub textures_equal: bool,
    pub fogs_equal: bool,
    pub fog_volumes_equal: bool,
    pub fog_filters_equal: bool,
    pub ambient_volumes_equal: bool,
    pub ambient_group_volumes_equal: bool,
    pub box_volumes_equal: bool,
    pub particulate_volumes_equal: bool,
    pub uv_transforms_equal: bool,
    pub portal_extras_equal: bool,
    pub light_extensions_equal: bool,
    pub doodad_ids_equal: bool,
    pub new_materials_equal: bool,
    pub group_file_ids_equal: bool,
    pub raw_extra_chunks_equal: bool,
    pub present_chunks_equal: bool,
    pub bounding_box_equal: bool,
    pub skybox_equal: bool,
    pub convex_volume_equal: bool,
    pub header_flags_equal: bool,
}

impl WmoRootSemanticDiff {
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.materials_equal
            && self.groups_equal
            && self.portals_equal
            && self.portal_references_equal
            && self.visible_blocks_equal
            && self.lights_equal
            && self.doodad_defs_equal
            && self.doodad_sets_equal
            && self.doodad_names_equal
            && self.textures_equal
            && self.fogs_equal
            && self.fog_volumes_equal
            && self.fog_filters_equal
            && self.ambient_volumes_equal
            && self.ambient_group_volumes_equal
            && self.box_volumes_equal
            && self.particulate_volumes_equal
            && self.uv_transforms_equal
            && self.portal_extras_equal
            && self.light_extensions_equal
            && self.doodad_ids_equal
            && self.new_materials_equal
            && self.group_file_ids_equal
            && self.raw_extra_chunks_equal
            && self.present_chunks_equal
            && self.bounding_box_equal
            && self.skybox_equal
            && self.convex_volume_equal
            && self.header_flags_equal
    }

    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
    }
}

/// Summary of semantic differences between two WMO group files.
#[derive(Debug, Clone)]
pub struct WmoGroupSemanticDiff {
    pub source_vertices: usize,
    pub target_vertices: usize,
    pub source_indices: usize,
    pub target_indices: usize,
    pub source_batches: usize,
    pub target_batches: usize,
    pub header_flags_equal: bool,
    pub materials_equal: bool,
    pub vertices_equal: bool,
    pub normals_equal: bool,
    pub tex_coords_equal: bool,
    pub batches_equal: bool,
    pub indices_equal: bool,
    pub vertex_colors_equal: bool,
    pub secondary_vertex_colors_equal: bool,
    pub moc2_colors_equal: bool,
    pub bsp_nodes_equal: bool,
    pub liquid_equal: bool,
    pub doodad_refs_equal: bool,
    pub light_refs_equal: bool,
}

impl WmoGroupSemanticDiff {
    #[must_use]
    pub fn content_fields_preserved(&self) -> bool {
        self.header_flags_equal
            && self.materials_equal
            && self.vertices_equal
            && self.normals_equal
            && self.tex_coords_equal
            && self.batches_equal
            && self.indices_equal
            && self.vertex_colors_equal
            && self.secondary_vertex_colors_equal
            && self.moc2_colors_equal
            && self.bsp_nodes_equal
            && self.liquid_equal
            && self.doodad_refs_equal
            && self.light_refs_equal
    }

    #[must_use]
    pub fn content_preserved(&self) -> bool {
        self.content_fields_preserved()
    }
}

/// Compare two parsed WMO roots.
#[must_use]
pub fn compare_wmo_roots(source: &WmoRoot, target: &WmoRoot) -> WmoRootSemanticDiff {
    WmoRootSemanticDiff {
        source_materials: source.materials.len(),
        target_materials: target.materials.len(),
        source_groups: source.group_info.len(),
        target_groups: target.group_info.len(),
        materials_equal: same_debug(&source.materials, &target.materials),
        groups_equal: same_debug(&source.group_info, &target.group_info),
        portals_equal: same_debug(&source.portals, &target.portals),
        portal_references_equal: same_debug(&source.portal_refs, &target.portal_refs),
        visible_blocks_equal: same_debug(&source.visible_blocks, &target.visible_blocks)
            && same_debug(&source.visible_vertices, &target.visible_vertices),
        lights_equal: same_debug(&source.lights, &target.lights),
        doodad_defs_equal: same_debug(&source.doodad_defs, &target.doodad_defs),
        doodad_sets_equal: same_debug(&source.doodad_sets, &target.doodad_sets),
        doodad_names_equal: source.doodad_names == target.doodad_names,
        textures_equal: source.textures == target.textures,
        fogs_equal: same_debug(&source.fogs, &target.fogs),
        fog_volumes_equal: same_debug(&source.fog_volumes, &target.fog_volumes),
        fog_filters_equal: same_debug(&source.fog_filters, &target.fog_filters),
        ambient_volumes_equal: same_debug(&source.ambient_volumes, &target.ambient_volumes),
        ambient_group_volumes_equal: same_debug(
            &source.ambient_group_volumes,
            &target.ambient_group_volumes,
        ),
        box_volumes_equal: same_debug(&source.box_volumes, &target.box_volumes),
        particulate_volumes_equal: same_debug(
            &source.particulate_volumes,
            &target.particulate_volumes,
        ),
        uv_transforms_equal: same_debug(&source.uv_transforms, &target.uv_transforms),
        portal_extras_equal: same_debug(&source.portal_extras, &target.portal_extras),
        light_extensions_equal: same_debug(&source.light_extensions, &target.light_extensions),
        doodad_ids_equal: source.doodad_ids == target.doodad_ids,
        new_materials_equal: same_debug(&source.new_materials, &target.new_materials),
        group_file_ids_equal: source.group_file_ids == target.group_file_ids,
        raw_extra_chunks_equal: source.raw_extra_chunks == target.raw_extra_chunks,
        present_chunks_equal: source.present_chunks == target.present_chunks,
        bounding_box_equal: source.bounding_box_min == target.bounding_box_min
            && source.bounding_box_max == target.bounding_box_max,
        skybox_equal: source.skybox == target.skybox,
        convex_volume_equal: same_debug(&source.convex_volume_planes, &target.convex_volume_planes),
        header_flags_equal: source.flags == target.flags
            && source.ambient_color == target.ambient_color
            && source.wmo_id == target.wmo_id
            && source.num_lod == target.num_lod,
    }
}

/// Compare two parsed WMO groups.
#[must_use]
pub fn compare_wmo_groups(source: &WmoGroup, target: &WmoGroup) -> WmoGroupSemanticDiff {
    WmoGroupSemanticDiff {
        source_vertices: source.vertex_positions.len(),
        target_vertices: target.vertex_positions.len(),
        source_indices: source.vertex_indices.len(),
        target_indices: target.vertex_indices.len(),
        source_batches: source.render_batches.len(),
        target_batches: target.render_batches.len(),
        header_flags_equal: source.flags == target.flags
            && source.group_index == target.group_index
            && source.group_name_index == target.group_name_index
            && source.descriptive_name_index == target.descriptive_name_index
            && source.bounding_box == target.bounding_box
            && source.group_liquid == target.group_liquid
            && source.area_table_id == target.area_table_id
            && source.flags2 == target.flags2,
        materials_equal: same_debug(&source.material_info, &target.material_info),
        vertices_equal: same_debug(&source.vertex_positions, &target.vertex_positions),
        normals_equal: same_debug(&source.vertex_normals, &target.vertex_normals),
        tex_coords_equal: same_debug(&source.texture_coords, &target.texture_coords),
        batches_equal: same_debug(&source.render_batches, &target.render_batches),
        indices_equal: source.vertex_indices == target.vertex_indices,
        vertex_colors_equal: same_debug(&source.vertex_colors, &target.vertex_colors),
        secondary_vertex_colors_equal: same_debug(
            &source.secondary_vertex_colors,
            &target.secondary_vertex_colors,
        ),
        moc2_colors_equal: same_debug(&source.moc2_colors, &target.moc2_colors),
        bsp_nodes_equal: same_debug(&source.bsp_nodes, &target.bsp_nodes)
            && source.bsp_face_indices == target.bsp_face_indices,
        liquid_equal: same_debug(
            &(&source.liquid_header, &source.liquid_data),
            &(&target.liquid_header, &target.liquid_data),
        ),
        doodad_refs_equal: source.doodad_refs == target.doodad_refs,
        light_refs_equal: source.light_refs == target.light_refs,
    }
}
