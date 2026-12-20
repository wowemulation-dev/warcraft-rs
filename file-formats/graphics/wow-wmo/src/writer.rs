use std::collections::HashMap;
use std::io::{Seek, Write};

use crate::chunk::ChunkHeader;
use crate::error::Result;
use crate::parser::chunks;
use crate::types::{Color, Vec3};
use crate::version::WmoVersion;
use crate::wmo_group_types::{WmoBspNode, WmoGroup, WmoLiquid};
use crate::wmo_types::{
    WmoConvexVolumePlane, WmoConvexVolumePlanes, WmoDoodadSet, WmoFlags, WmoFog, WmoGroupInfo,
    WmoLight, WmoMaterial, WmoPortal, WmoPortalReference, WmoRoot,
};

fn push_u16(data: &mut Vec<u8>, value: u16) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_i16(data: &mut Vec<u8>, value: i16) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(data: &mut Vec<u8>, value: u32) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(data: &mut Vec<u8>, value: f32) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_vec3(data: &mut Vec<u8>, value: &Vec3) {
    push_f32(data, value.x);
    push_f32(data, value.y);
    push_f32(data, value.z);
}

fn push_color_argb(data: &mut Vec<u8>, color: &Color) {
    let value =
        (color.r as u32) << 16 | (color.g as u32) << 8 | (color.b as u32) | (color.a as u32) << 24;
    push_u32(data, value);
}

fn build_string_chunk(names: &[String], offsets: &[u32]) -> Vec<u8> {
    if !offsets.is_empty() && names.len() == offsets.len() {
        let mut size = 0usize;
        for (name, offset) in names.iter().zip(offsets) {
            size = size.max(*offset as usize + name.len() + 1);
        }
        let mut data = vec![0u8; size];
        for (name, offset) in names.iter().zip(offsets) {
            let start = *offset as usize;
            data[start..start + name.len()].copy_from_slice(name.as_bytes());
            if start + name.len() < data.len() {
                data[start + name.len()] = 0;
            }
        }
        data
    } else {
        let mut data = Vec::new();
        for name in names {
            data.extend_from_slice(name.as_bytes());
            data.push(0);
        }
        data
    }
}

/// Writer for WMO files
pub struct WmoWriter;

impl Default for WmoWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl WmoWriter {
    /// Create a new WMO writer
    pub fn new() -> Self {
        Self
    }

    fn write_chunk<W: Write>(
        &self,
        writer: &mut W,
        id: crate::types::ChunkId,
        data: &[u8],
    ) -> Result<()> {
        let header = ChunkHeader {
            id,
            size: data.len() as u32,
        };
        header.write(writer)?;
        writer.write_all(data)?;
        Ok(())
    }

    fn write_chunk_with_header<W: Write>(
        &self,
        writer: &mut W,
        id: crate::types::ChunkId,
        header: &[u8],
        nested: &[u8],
    ) -> Result<()> {
        let header_chunk = ChunkHeader {
            id,
            size: (header.len() + nested.len()) as u32,
        };
        header_chunk.write(writer)?;
        writer.write_all(header)?;
        writer.write_all(nested)?;
        Ok(())
    }

    /// Write a WMO root file
    pub fn write_root<W: Write + Seek>(
        &self,
        writer: &mut W,
        wmo: &WmoRoot,
        target_version: WmoVersion,
    ) -> Result<()> {
        self.write_version(writer, target_version)?;
        self.write_header(writer, wmo)?;
        self.write_textures(writer, wmo)?;
        self.write_materials(writer, &wmo.materials)?;

        let (group_name_data, group_name_offsets) = build_group_names(&wmo.groups);
        if !group_name_data.is_empty() {
            self.write_chunk(writer, chunks::MOGN, &group_name_data)?;
        }
        self.write_group_info(writer, &wmo.groups, &group_name_offsets)?;

        if let Some(skybox) = wmo.skybox.as_deref() {
            self.write_skybox(writer, skybox)?;
        }

        self.write_portals(writer, &wmo.portals)?;
        self.write_portal_references(writer, &wmo.portal_references)?;
        self.write_visible_blocks(
            writer,
            &wmo.visible_block_vertices,
            &wmo.visible_block_blocks,
        )?;
        self.write_lights(writer, &wmo.lights)?;
        self.write_doodad_definitions(writer, wmo)?;
        self.write_doodad_sets(writer, &wmo.doodad_sets)?;
        self.write_fogs(writer, &wmo.fogs)?;
        if let Some(ref convex) = wmo.convex_volume_planes {
            self.write_convex_volume_planes(writer, convex)?;
        }

        Ok(())
    }

    /// Write a WMO group file
    pub fn write_group<W: Write + Seek>(
        &self,
        writer: &mut W,
        group: &WmoGroup,
        target_version: WmoVersion,
    ) -> Result<()> {
        self.write_version(writer, target_version)?;

        let mut nested = Vec::new();

        let face_count = group.indices.len() / 3;
        if face_count > 0 {
            let mut mopy = Vec::with_capacity(face_count * 2);
            for face in 0..face_count {
                let index_pos = face * 3;
                let material_id = group
                    .batches
                    .iter()
                    .find(|batch| {
                        let start = batch.start_index as usize;
                        let end = start + batch.count as usize;
                        index_pos >= start && index_pos < end
                    })
                    .map(|batch| batch.material_id)
                    .or_else(|| {
                        if group.materials.len() == face_count {
                            group.materials.get(face).copied()
                        } else {
                            group.materials.first().copied()
                        }
                    })
                    .unwrap_or(0);
                mopy.push(0u8);
                mopy.push(material_id.min(u8::MAX as u16) as u8);
            }
            self.write_nested(&mut nested, chunks::MOPY, &mopy);
        }

        if !group.indices.is_empty() {
            let mut data = Vec::with_capacity(group.indices.len() * 2);
            for &index in &group.indices {
                push_u16(&mut data, index);
            }
            self.write_nested(&mut nested, chunks::MOVI, &data);
        }

        if !group.vertices.is_empty() {
            let mut data = Vec::with_capacity(group.vertices.len() * 12);
            for vertex in &group.vertices {
                push_vec3(&mut data, vertex);
            }
            self.write_nested(&mut nested, chunks::MOVT, &data);
        }

        if !group.normals.is_empty() {
            let mut data = Vec::with_capacity(group.normals.len() * 12);
            for normal in &group.normals {
                push_vec3(&mut data, normal);
            }
            self.write_nested(&mut nested, chunks::MONR, &data);
        }

        if !group.tex_coords.is_empty() {
            let mut data = Vec::with_capacity(group.tex_coords.len() * 8);
            for tex_coord in &group.tex_coords {
                push_f32(&mut data, tex_coord.u);
                push_f32(&mut data, tex_coord.v);
            }
            self.write_nested(&mut nested, chunks::MOTV, &data);
        }

        if !group.batches.is_empty() {
            let mut data = Vec::with_capacity(group.batches.len() * 24);
            for batch in &group.batches {
                data.extend_from_slice(&batch.flags);
                push_u16(&mut data, batch.material_id);
                push_u32(&mut data, batch.start_index);
                push_u16(&mut data, batch.count);
                push_u16(&mut data, batch.start_vertex);
                push_u16(&mut data, batch.end_vertex);
                data.push(if batch.use_large_material_id { 2 } else { 0 });
                data.push(batch.material_id as u8);
            }
            self.write_nested(&mut nested, chunks::MOBA, &data);
        }

        if let Some(colors) = &group.vertex_colors
            && !colors.is_empty()
        {
            let mut data = Vec::with_capacity(colors.len() * 4);
            for color in colors {
                data.extend_from_slice(&[color.b, color.g, color.r, color.a]);
            }
            self.write_nested(&mut nested, chunks::MOCV, &data);
        }

        if let Some(refs) = &group.doodad_refs
            && !refs.is_empty()
        {
            let mut data = Vec::with_capacity(refs.len() * 2);
            for &reference in refs {
                push_u16(&mut data, reference);
            }
            self.write_nested(&mut nested, chunks::MODR, &data);
        }

        if let Some(nodes) = &group.bsp_nodes
            && !nodes.is_empty()
        {
            self.write_bsp_nodes(&mut nested, nodes);
        }

        if let Some(liquid) = &group.liquid {
            self.write_liquid(&mut nested, liquid);
        }

        // MOGP header (68 bytes).
        let mut header = Vec::with_capacity(68);
        push_u32(&mut header, group.header.name_offset);
        push_u32(&mut header, group.header.name_offset);
        push_u32(&mut header, group.header.flags.bits());
        push_vec3(&mut header, &group.header.bounding_box.min);
        push_vec3(&mut header, &group.header.bounding_box.max);
        push_u16(&mut header, 0); // portal start
        push_u16(&mut header, 0); // portal count
        push_u16(
            &mut header,
            group.batches.len().min(u16::MAX as usize) as u16,
        );
        push_u16(&mut header, 0);
        push_u16(&mut header, 0);
        push_u16(&mut header, 0);
        header.extend_from_slice(&[0u8; 4]); // fog ids
        push_u32(
            &mut header,
            group.liquid.as_ref().map(|l| l.liquid_type).unwrap_or(0),
        );
        push_u32(&mut header, 0); // area table / unique id
        push_u32(&mut header, 0); // flags2
        push_i16(&mut header, 0);
        push_i16(&mut header, 0);
        debug_assert_eq!(header.len(), 68);

        self.write_chunk_with_header(writer, chunks::MOGP, &header, &nested)?;

        Ok(())
    }

    fn write_nested(&self, nested: &mut Vec<u8>, id: crate::types::ChunkId, data: &[u8]) {
        let header = ChunkHeader {
            id,
            size: data.len() as u32,
        };
        let mut header_bytes = Vec::new();
        header
            .write(&mut header_bytes)
            .expect("write to Vec cannot fail");
        nested.extend_from_slice(&header_bytes);
        nested.extend_from_slice(data);
    }

    /// Write version chunk
    fn write_version<W: Write>(&self, writer: &mut W, version: WmoVersion) -> Result<()> {
        self.write_chunk(writer, chunks::MVER, &version.to_raw().to_le_bytes())
    }

    /// Write header chunk (64 bytes)
    fn write_header<W: Write>(&self, writer: &mut W, wmo: &WmoRoot) -> Result<()> {
        let mut data = Vec::with_capacity(64);
        push_u32(&mut data, wmo.materials.len() as u32);
        push_u32(&mut data, wmo.groups.len() as u32);
        push_u32(&mut data, wmo.portals.len() as u32);
        push_u32(&mut data, wmo.lights.len() as u32);
        push_u32(&mut data, wmo.doodad_names.len() as u32);
        push_u32(&mut data, wmo.doodad_defs.len() as u32);
        push_u32(&mut data, wmo.doodad_sets.len() as u32);
        push_color_argb(&mut data, &wmo.header.ambient_color);
        push_u32(&mut data, wmo.header.wmo_id);
        push_vec3(&mut data, &wmo.bounding_box.min);
        push_vec3(&mut data, &wmo.bounding_box.max);

        let mut flags = wmo.header.flags;
        if wmo.skybox.is_some() {
            flags |= WmoFlags::HAS_SKYBOX;
        } else {
            flags &= !WmoFlags::HAS_SKYBOX;
        }
        push_u16(&mut data, flags.bits() as u16);
        push_u16(&mut data, wmo.header.num_lod);
        debug_assert_eq!(data.len(), 64);
        self.write_chunk(writer, chunks::MOHD, &data)
    }

    /// Write textures, preserving recorded MOTX offsets when available.
    fn write_textures<W: Write>(&self, writer: &mut W, wmo: &WmoRoot) -> Result<()> {
        if wmo.textures.is_empty() && wmo.texture_offset_index_map.is_empty() {
            return Ok(());
        }
        let offsets = offsets_from_index_map(&wmo.textures, &wmo.texture_offset_index_map);
        let data = build_string_chunk(&wmo.textures, &offsets);
        self.write_chunk(writer, chunks::MOTX, &data)
    }

    /// Write materials, 64 bytes each.
    fn write_materials<W: Write>(&self, writer: &mut W, materials: &[WmoMaterial]) -> Result<()> {
        if materials.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(materials.len() * 64);
        for material in materials {
            push_u32(&mut data, material.flags.bits());
            push_u32(&mut data, material.shader);
            push_u32(&mut data, material.blend_mode);
            push_u32(&mut data, material.texture1);
            data.extend_from_slice(&[
                material.emissive_color.r,
                material.emissive_color.g,
                material.emissive_color.b,
                material.emissive_color.a,
            ]);
            data.extend_from_slice(&[
                material.sidn_color.r,
                material.sidn_color.g,
                material.sidn_color.b,
                material.sidn_color.a,
            ]);
            push_u32(&mut data, material.texture2);
            data.extend_from_slice(&[
                material.diffuse_color.r,
                material.diffuse_color.g,
                material.diffuse_color.b,
                material.diffuse_color.a,
            ]);
            push_u32(&mut data, material.ground_type);
            push_u32(&mut data, material.texture3);
            push_u32(&mut data, material.color2);
            push_u32(&mut data, material.flags2);
            data.extend_from_slice(&material.runtime_data);
        }
        self.write_chunk(writer, chunks::MOMT, &data)
    }

    /// Write group info (32 bytes each), using offsets into MOGN.
    fn write_group_info<W: Write>(
        &self,
        writer: &mut W,
        groups: &[WmoGroupInfo],
        name_offsets: &[u32],
    ) -> Result<()> {
        if groups.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(groups.len() * 32);
        for (i, group) in groups.iter().enumerate() {
            push_u32(&mut data, group.flags.bits());
            push_vec3(&mut data, &group.bounding_box.min);
            push_vec3(&mut data, &group.bounding_box.max);
            push_u32(&mut data, name_offsets.get(i).copied().unwrap_or(0));
        }
        self.write_chunk(writer, chunks::MOGI, &data)
    }

    /// Write skybox
    fn write_skybox<W: Write>(&self, writer: &mut W, skybox: &str) -> Result<()> {
        let mut data = skybox.as_bytes().to_vec();
        data.push(0);
        self.write_chunk(writer, chunks::MOSB, &data)
    }

    /// Write portals (MOPV + MOPT)
    fn write_portals<W: Write>(&self, writer: &mut W, portals: &[WmoPortal]) -> Result<()> {
        if portals.is_empty() {
            return Ok(());
        }
        let mut vertices_data = Vec::new();
        let mut info_data = Vec::with_capacity(portals.len() * 20);
        let mut vertex_index = 0usize;
        for portal in portals {
            for vertex in &portal.vertices {
                push_vec3(&mut vertices_data, vertex);
            }
            let distance = portal
                .vertices
                .first()
                .map(|v| portal.normal.x * v.x + portal.normal.y * v.y + portal.normal.z * v.z)
                .unwrap_or(0.0);
            push_u16(&mut info_data, vertex_index as u16);
            push_u16(&mut info_data, portal.vertices.len() as u16);
            push_vec3(&mut info_data, &portal.normal);
            push_f32(&mut info_data, distance);
            vertex_index += portal.vertices.len();
        }
        self.write_chunk(writer, chunks::MOPV, &vertices_data)?;
        self.write_chunk(writer, chunks::MOPT, &info_data)
    }

    /// Write portal references (8 bytes each)
    fn write_portal_references<W: Write>(
        &self,
        writer: &mut W,
        refs: &[WmoPortalReference],
    ) -> Result<()> {
        if refs.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(refs.len() * 8);
        for r in refs {
            push_u16(&mut data, r.portal_index);
            push_u16(&mut data, r.group_index);
            push_u16(&mut data, r.side);
            push_u16(&mut data, 0);
        }
        self.write_chunk(writer, chunks::MOPR, &data)
    }

    /// Write visible block vertices (MOVV) and blocks (MOVB)
    fn write_visible_blocks<W: Write>(
        &self,
        writer: &mut W,
        vertices: &[Vec3],
        blocks: &[(u16, u16)],
    ) -> Result<()> {
        if !vertices.is_empty() {
            let mut data = Vec::with_capacity(vertices.len() * 12);
            for vertex in vertices {
                push_vec3(&mut data, vertex);
            }
            self.write_chunk(writer, chunks::MOVV, &data)?;
        }
        if !blocks.is_empty() {
            let mut data = Vec::with_capacity(blocks.len() * 4);
            for &(start, count) in blocks {
                push_u16(&mut data, start);
                push_u16(&mut data, count);
            }
            self.write_chunk(writer, chunks::MOVB, &data)?;
        }
        Ok(())
    }

    /// Write lights, 48 bytes each.
    fn write_lights<W: Write>(&self, writer: &mut W, lights: &[WmoLight]) -> Result<()> {
        if lights.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(lights.len() * 48);
        for light in lights {
            data.push(light.light_type as u8);
            data.push(if light.use_attenuation { 1 } else { 0 });
            data.push(0);
            data.push(0);
            let color_bytes = (light.color.b as u32)
                | (light.color.g as u32) << 8
                | (light.color.r as u32) << 16
                | (light.color.a as u32) << 24;
            push_u32(&mut data, color_bytes);
            push_vec3(&mut data, &light.position);
            push_f32(&mut data, light.intensity);
            for &rotation in &light.rotation {
                push_f32(&mut data, rotation);
            }
            push_f32(&mut data, light.attenuation_start);
            push_f32(&mut data, light.attenuation_end);
        }
        self.write_chunk(writer, chunks::MOLT, &data)
    }

    /// Write doodad names (MODN) and definitions (MODD).
    fn write_doodad_definitions<W: Write>(&self, writer: &mut W, wmo: &WmoRoot) -> Result<()> {
        if !wmo.doodad_names.is_empty() || !wmo.doodad_name_offsets.is_empty() {
            let modn = build_string_chunk(&wmo.doodad_names, &wmo.doodad_name_offsets);
            self.write_chunk(writer, chunks::MODN, &modn)?;
        }
        if wmo.doodad_defs.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(wmo.doodad_defs.len() * 40);
        for doodad in &wmo.doodad_defs {
            let name_field = (doodad.name_offset & 0x00FF_FFFF) | ((doodad.flags as u32) << 24);
            push_u32(&mut data, name_field);
            push_vec3(&mut data, &doodad.position);
            for &component in &doodad.orientation {
                push_f32(&mut data, component);
            }
            push_f32(&mut data, doodad.scale);
            push_color_argb(&mut data, &doodad.color);
        }
        self.write_chunk(writer, chunks::MODD, &data)
    }

    /// Write doodad sets (32 bytes each)
    fn write_doodad_sets<W: Write>(&self, writer: &mut W, sets: &[WmoDoodadSet]) -> Result<()> {
        if sets.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(sets.len() * 32);
        for set in sets {
            let mut name_bytes = [0u8; 20];
            for (i, &b) in set.name.as_bytes().iter().take(19).enumerate() {
                name_bytes[i] = b;
            }
            data.extend_from_slice(&name_bytes);
            push_u32(&mut data, set.start_doodad);
            push_u32(&mut data, set.n_doodads);
            push_u32(&mut data, 0);
        }
        self.write_chunk(writer, chunks::MODS, &data)
    }

    /// Write fog definitions (48 bytes each)
    fn write_fogs<W: Write>(&self, writer: &mut W, fogs: &[WmoFog]) -> Result<()> {
        if fogs.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(fogs.len() * 48);
        for fog in fogs {
            push_u32(&mut data, fog.flags);
            push_vec3(&mut data, &fog.position);
            push_f32(&mut data, fog.smaller_radius);
            push_f32(&mut data, fog.larger_radius);
            push_f32(&mut data, fog.fog_end);
            push_f32(&mut data, fog.fog_start_scalar);
            data.extend_from_slice(&fog.fog_color);
            push_f32(&mut data, fog.uw_fog_end);
            push_f32(&mut data, fog.uw_fog_start_scalar);
            data.extend_from_slice(&fog.uw_fog_color);
        }
        self.write_chunk(writer, chunks::MFOG, &data)
    }

    /// Write convex volume planes (16 bytes each)
    fn write_convex_volume_planes<W: Write>(
        &self,
        writer: &mut W,
        convex: &WmoConvexVolumePlanes,
    ) -> Result<()> {
        if convex.planes.is_empty() {
            return Ok(());
        }
        let mut data = Vec::with_capacity(convex.planes.len() * 16);
        for plane in &convex.planes {
            self.push_convex_plane(&mut data, plane);
        }
        self.write_chunk(writer, chunks::MCVP, &data)
    }

    fn push_convex_plane(&self, data: &mut Vec<u8>, plane: &WmoConvexVolumePlane) {
        push_vec3(data, &plane.normal);
        push_f32(data, plane.distance);
    }

    // Group file writing helpers

    fn write_bsp_nodes(&self, nested: &mut Vec<u8>, nodes: &[WmoBspNode]) {
        let mut data = Vec::with_capacity(nodes.len() * 16);
        for node in nodes {
            let flags = if node.plane.normal.x.abs() > 0.999 {
                0u16
            } else if node.plane.normal.y.abs() > 0.999 {
                1u16
            } else if node.plane.normal.z.abs() > 0.999 {
                2u16
            } else {
                3u16
            };
            push_u16(&mut data, flags);
            push_i16(&mut data, node.children[0]);
            push_i16(&mut data, node.children[1]);
            push_u16(&mut data, node.num_faces);
            push_u32(&mut data, node.first_face as u32);
            push_f32(&mut data, node.plane.distance);
        }
        self.write_nested(nested, chunks::MOBN, &data);
    }

    fn write_liquid(&self, nested: &mut Vec<u8>, liquid: &WmoLiquid) {
        let x_verts = liquid.width;
        let y_verts = liquid.height;
        let x_tiles = x_verts.saturating_sub(1);
        let y_tiles = y_verts.saturating_sub(1);
        let corner = liquid.vertices.first().map(|v| v.position).unwrap_or(Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        });

        let mut data = Vec::new();
        push_u32(&mut data, x_verts);
        push_u32(&mut data, y_verts);
        push_u32(&mut data, x_tiles);
        push_u32(&mut data, y_tiles);
        push_vec3(&mut data, &corner);
        push_u16(&mut data, 0); // material id (legacy high-level type has no field)

        let vertex_count = (x_verts as usize).saturating_mul(y_verts as usize);
        for i in 0..vertex_count {
            // Legacy MLIQ vertex: 4 bytes of attributes/coordinates + height.
            data.extend_from_slice(&[0u8; 4]);
            let height = liquid.vertices.get(i).map(|v| v.height).unwrap_or(0.0);
            push_f32(&mut data, height);
        }

        let tile_count = (x_tiles as usize).saturating_mul(y_tiles as usize);
        if let Some(flags) = &liquid.tile_flags {
            let copy_len = flags.len().min(tile_count);
            data.extend_from_slice(&flags[..copy_len]);
            if copy_len < tile_count {
                data.extend(std::iter::repeat_n(0u8, tile_count - copy_len));
            }
        } else {
            data.extend(std::iter::repeat_n(0u8, tile_count));
        }

        self.write_nested(nested, chunks::MLIQ, &data);
    }
}

fn build_group_names(groups: &[WmoGroupInfo]) -> (Vec<u8>, Vec<u32>) {
    let mut data = Vec::new();
    let mut offsets = Vec::with_capacity(groups.len());
    for group in groups {
        offsets.push(data.len() as u32);
        data.extend_from_slice(group.name.as_bytes());
        data.push(0);
    }
    (data, offsets)
}

fn offsets_from_index_map(names: &[String], map: &HashMap<u32, u32>) -> Vec<u32> {
    if names.is_empty() || map.is_empty() {
        return Vec::new();
    }
    let mut offsets = vec![u32::MAX; names.len()];
    let mut seen = 0usize;
    for (&offset, &index) in map {
        let idx = index as usize;
        if idx >= offsets.len() || offsets[idx] != u32::MAX {
            return Vec::new();
        }
        offsets[idx] = offset;
        seen += 1;
    }
    if seen == names.len() && offsets.iter().all(|&offset| offset != u32::MAX) {
        offsets
    } else {
        Vec::new()
    }
}
