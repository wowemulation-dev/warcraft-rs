//! Binary serialization for the parsed WMO root/group structs.
//!
//! The original `WmoWriter` targets the older high-level types. The active
//! parser (`parse_wmo`) produces `root_parser::WmoRoot` and
//! `group_parser::WmoGroup`; these functions serialize those structs back to
//! WMO chunks while preserving the fields the parser collects.

use std::io::{Cursor, Seek, Write};

use crate::api::{ParsedWmo, parse_wmo};
use crate::error::{Result, WmoError};
use crate::group_parser::WmoGroup;
use crate::chunks::WMO_MPVD_RECORD_SIZE;
use crate::root_parser::WmoRoot;
use crate::validator::WmoValidator;

fn write_chunk<W: Write>(writer: &mut W, id: &[u8; 4], data: &[u8]) -> Result<()> {
    let mut magic = *id;
    magic.reverse();
    writer.write_all(&magic)?;
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

fn push_u32(data: &mut Vec<u8>, value: u32) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_u16(data: &mut Vec<u8>, value: u16) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_i16(data: &mut Vec<u8>, value: i16) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(data: &mut Vec<u8>, value: f32) {
    data.extend_from_slice(&value.to_le_bytes());
}

fn push_vec3(data: &mut Vec<u8>, values: &[f32; 3]) {
    for value in values {
        push_f32(data, *value);
    }
}

fn build_string_chunk(names: &[String], offsets: &[u32]) -> Vec<u8> {
    if names.len() == offsets.len() {
        let mut size = 0usize;
        for (name, offset) in names.iter().zip(offsets) {
            size = size.max(*offset as usize + name.len() + 1);
        }
        let mut data = vec![0u8; size];
        for (name, offset) in names.iter().zip(offsets) {
            let start = *offset as usize;
            data[start..start + name.len()].copy_from_slice(name.as_bytes());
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

fn write_names_chunk<W: Write>(
    writer: &mut W,
    id: &[u8; 4],
    names: &[String],
    offsets: &[u32],
    raw: Option<&crate::root_parser::RawNamesChunk>,
) -> Result<()> {
    if let Some(raw) = raw
        && raw.names == names
        && raw.offsets == offsets
    {
        return write_chunk(writer, id, &raw.data);
    }
    let data = build_string_chunk(names, offsets);
    write_chunk(writer, id, &data)
}

fn has_present(chunks: &[String], id: &str) -> bool {
    chunks.iter().any(|chunk| chunk == id)
}

/// Serialize a parsed WMO root file while preserving original chunk order,
/// including verbatim unknown chunks.
pub fn write_root<W: Write + Seek>(writer: &mut W, root: &WmoRoot) -> Result<()> {
    let mut canonical = std::io::Cursor::new(Vec::new());
    write_root_canonical(&mut canonical, root)?;
    let bytes = order_root_chunks(&canonical.into_inner(), root)?;
    writer.write_all(&bytes)?;
    Ok(())
}

fn validation_message(report: &crate::validator::ValidationReport) -> String {
    report
        .errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// Validate, serialize, reparse, and revalidate a parsed WMO root before writing.
///
/// The writer is not modified if validation or reparsing fails.
pub fn write_root_checked<W: Write + Seek>(writer: &mut W, root: &WmoRoot) -> Result<()> {
    let validator = WmoValidator::new();
    let report = validator.validate_parsed_root(root)?;
    if report.has_errors() {
        return Err(WmoError::ValidationError(validation_message(&report)));
    }
    let mut buffer = Cursor::new(Vec::new());
    write_root(&mut buffer, root)?;
    let bytes = buffer.into_inner();
    let reparsed = parse_wmo(&mut Cursor::new(&bytes))?;
    let ParsedWmo::Root(reparsed_root) = reparsed else {
        return Err(WmoError::InvalidFormat(
            "serialized WMO root reparsed as a group".to_string(),
        ));
    };
    let report = validator.validate_parsed_root(&reparsed_root)?;
    if report.has_errors() {
        return Err(WmoError::ValidationError(format!(
            "serialized WMO root failed validation after reparse: {}",
            validation_message(&report)
        )));
    }
    writer.write_all(&bytes)?;
    Ok(())
}

/// Validated in-memory WMO root serialization.
pub fn to_bytes_root_checked(root: &WmoRoot) -> Result<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    write_root_checked(&mut buffer, root)?;
    Ok(buffer.into_inner())
}

fn order_root_chunks(data: &[u8], root: &WmoRoot) -> Result<Vec<u8>> {
    let mut known: Vec<(String, Vec<u8>)> = Vec::new();
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let id_bytes = [
            data[offset + 3],
            data[offset + 2],
            data[offset + 1],
            data[offset],
        ];
        let id = String::from_utf8_lossy(&id_bytes).into_owned();
        let size =
            u32::from_le_bytes(data[offset + 4..offset + 8].try_into().unwrap_or([0; 4])) as usize;
        let start = offset + 8;
        let Some(end) = start.checked_add(size).filter(|&end| end <= data.len()) else {
            break;
        };
        known.push((id, data[start..end].to_vec()));
        offset = end;
    }

    let mut extras = root.raw_extra_chunks.clone();
    let mut ordered_chunks: Vec<(String, Vec<u8>)> = Vec::new();
    for id in &root.present_chunks {
        if let Some(position) = known.iter().position(|(cid, _)| cid == id) {
            ordered_chunks.push(known.remove(position));
        } else if let Some(position) = extras.iter().position(|(cid, _)| cid == id) {
            ordered_chunks.push(extras.remove(position));
        }
    }
    ordered_chunks.extend(known);
    ordered_chunks.extend(extras);

    let mut out = Vec::with_capacity(data.len());
    for (id, payload) in ordered_chunks {
        let Some(id_bytes) = id.as_bytes().get(..4) else {
            continue;
        };
        let id_bytes: [u8; 4] = id_bytes.try_into().unwrap_or(*b"????");
        write_chunk(&mut out, &id_bytes, &payload)?;
    }
    Ok(out)
}

fn write_root_canonical<W: Write + Seek>(writer: &mut W, root: &WmoRoot) -> Result<()> {
    write_chunk(writer, b"MVER", &root.version.to_le_bytes())?;

    // MOHD (64 bytes)
    let mut mohd = Vec::with_capacity(64);
    push_u32(&mut mohd, root.n_materials);
    push_u32(&mut mohd, root.n_groups);
    push_u32(&mut mohd, root.n_portals);
    push_u32(&mut mohd, root.n_lights);
    push_u32(&mut mohd, root.n_doodad_names);
    push_u32(&mut mohd, root.n_doodad_defs);
    push_u32(&mut mohd, root.n_doodad_sets);
    mohd.extend_from_slice(&root.ambient_color);
    push_u32(&mut mohd, root.wmo_id);
    push_vec3(&mut mohd, &root.bounding_box_min);
    push_vec3(&mut mohd, &root.bounding_box_max);
    push_u16(&mut mohd, root.flags);
    push_u16(&mut mohd, root.num_lod);
    debug_assert_eq!(mohd.len(), 64);
    write_chunk(writer, b"MOHD", &mohd)?;

    if root.raw_string_chunks.motx.is_some()
        || !root.textures.is_empty()
        || !root.texture_offsets.is_empty()
        || has_present(&root.present_chunks, "MOTX")
    {
        write_names_chunk(
            writer,
            b"MOTX",
            &root.textures,
            &root.texture_offsets,
            root.raw_string_chunks.motx.as_ref(),
        )?;
    }

    if !root.materials.is_empty() || has_present(&root.present_chunks, "MOMT") {
        let mut data = Vec::with_capacity(root.materials.len() * 64);
        for material in &root.materials {
            push_u32(&mut data, material.flags);
            push_u32(&mut data, material.shader);
            push_u32(&mut data, material.blend_mode);
            push_u32(&mut data, material.texture_1);
            data.extend_from_slice(&material.emissive_color);
            data.extend_from_slice(&material.frame_emissive_color);
            push_u32(&mut data, material.texture_2);
            data.extend_from_slice(&material.diff_color);
            push_u32(&mut data, material.ground_type);
            push_u32(&mut data, material.texture_3);
            push_u32(&mut data, material.color_2);
            push_u32(&mut data, material.flags_2);
            let mut runtime = [0u8; 16];
            let copy_len = material.runtime_data.len().min(16);
            runtime[..copy_len].copy_from_slice(&material.runtime_data[..copy_len]);
            data.extend_from_slice(&runtime);
        }
        write_chunk(writer, b"MOMT", &data)?;
    }

    if root.raw_string_chunks.mogn.is_some()
        || !root.group_names.is_empty()
        || !root.group_name_offsets.is_empty()
        || has_present(&root.present_chunks, "MOGN")
    {
        write_names_chunk(
            writer,
            b"MOGN",
            &root.group_names,
            &root.group_name_offsets,
            root.raw_string_chunks.mogn.as_ref(),
        )?;
    }

    if !root.group_info.is_empty() || has_present(&root.present_chunks, "MOGI") {
        let mut data = Vec::with_capacity(root.group_info.len() * 32);
        for group in &root.group_info {
            push_u32(&mut data, group.flags);
            push_vec3(&mut data, &group.bounding_box_min);
            push_vec3(&mut data, &group.bounding_box_max);
            data.extend_from_slice(&group.name_offset.to_le_bytes());
        }
        write_chunk(writer, b"MOGI", &data)?;
    }

    if let Some(raw) = &root.raw_string_chunks.mosb
        && raw.value == root.skybox
    {
        write_chunk(writer, b"MOSB", &raw.data)?;
    } else if let Some(skybox) = &root.skybox {
        let mut data = skybox.as_bytes().to_vec();
        data.push(0);
        write_chunk(writer, b"MOSB", &data)?;
    } else if has_present(&root.present_chunks, "MOSB") {
        write_chunk(writer, b"MOSB", &[])?;
    }

    if !root.portal_vertices.is_empty() || has_present(&root.present_chunks, "MOPV") {
        let mut data = Vec::with_capacity(root.portal_vertices.len() * 12);
        for vertex in &root.portal_vertices {
            push_f32(&mut data, vertex.x);
            push_f32(&mut data, vertex.y);
            push_f32(&mut data, vertex.z);
        }
        write_chunk(writer, b"MOPV", &data)?;
    }

    if !root.portals.is_empty() || has_present(&root.present_chunks, "MOPT") {
        let mut data = Vec::with_capacity(root.portals.len() * 20);
        for portal in &root.portals {
            push_u16(&mut data, portal.start_vertex);
            push_u16(&mut data, portal.n_vertices);
            push_f32(&mut data, portal.normal.x);
            push_f32(&mut data, portal.normal.y);
            push_f32(&mut data, portal.normal.z);
            push_f32(&mut data, portal.distance);
        }
        write_chunk(writer, b"MOPT", &data)?;
    }

    if !root.portal_refs.is_empty() || has_present(&root.present_chunks, "MOPR") {
        let mut data = Vec::with_capacity(root.portal_refs.len() * 8);
        for reference in &root.portal_refs {
            push_u16(&mut data, reference.portal_index);
            push_u16(&mut data, reference.group_index);
            push_i16(&mut data, reference.side);
            push_u16(&mut data, reference.padding);
        }
        write_chunk(writer, b"MOPR", &data)?;
    }

    if !root.visible_vertices.is_empty() || has_present(&root.present_chunks, "MOVV") {
        let mut data = Vec::with_capacity(root.visible_vertices.len() * 12);
        for vertex in &root.visible_vertices {
            push_f32(&mut data, vertex.x);
            push_f32(&mut data, vertex.y);
            push_f32(&mut data, vertex.z);
        }
        write_chunk(writer, b"MOVV", &data)?;
    }

    if !root.visible_blocks.is_empty() || has_present(&root.present_chunks, "MOVB") {
        let mut data = Vec::with_capacity(root.visible_blocks.len() * 4);
        for block in &root.visible_blocks {
            push_u16(&mut data, block.start_vertex);
            push_u16(&mut data, block.vertex_count);
        }
        write_chunk(writer, b"MOVB", &data)?;
    }

    if !root.lights.is_empty() || has_present(&root.present_chunks, "MOLT") {
        let mut data = Vec::with_capacity(root.lights.len() * 48);
        for light in &root.lights {
            data.push(light.light_type);
            data.push(light.use_attenuation);
            data.extend_from_slice(&light.padding);
            data.extend_from_slice(&light.color);
            push_vec3(&mut data, &light.position);
            push_f32(&mut data, light.intensity);
            for value in &light.rotation {
                push_f32(&mut data, *value);
            }
            push_f32(&mut data, light.attenuation_start);
            push_f32(&mut data, light.attenuation_end);
        }
        write_chunk(writer, b"MOLT", &data)?;
    }

    if !root.doodad_sets.is_empty() || has_present(&root.present_chunks, "MODS") {
        let mut data = Vec::with_capacity(root.doodad_sets.len() * 32);
        for set in &root.doodad_sets {
            data.extend_from_slice(&set.name);
            push_u32(&mut data, set.start_index);
            push_u32(&mut data, set.count);
            push_u32(&mut data, set.padding);
        }
        write_chunk(writer, b"MODS", &data)?;
    }

    if root.raw_string_chunks.modn.is_some()
        || !root.doodad_names.is_empty()
        || !root.doodad_name_offsets.is_empty()
        || has_present(&root.present_chunks, "MODN")
    {
        write_names_chunk(
            writer,
            b"MODN",
            &root.doodad_names,
            &root.doodad_name_offsets,
            root.raw_string_chunks.modn.as_ref(),
        )?;
    }

    if !root.doodad_defs.is_empty() || has_present(&root.present_chunks, "MODD") {
        let mut data = Vec::with_capacity(root.doodad_defs.len() * 40);
        for def in &root.doodad_defs {
            push_u32(&mut data, def.name_index_and_flags);
            push_vec3(&mut data, &def.position);
            for value in &def.orientation {
                push_f32(&mut data, *value);
            }
            push_f32(&mut data, def.scale);
            data.extend_from_slice(&def.color);
        }
        write_chunk(writer, b"MODD", &data)?;
    }

    if !root.fogs.is_empty() || has_present(&root.present_chunks, "MFOG") {
        let mut data = Vec::with_capacity(root.fogs.len() * 48);
        for fog in &root.fogs {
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
        write_chunk(writer, b"MFOG", &data)?;
    }

    if !root.fog_volumes.is_empty() || has_present(&root.present_chunks, "MFOB") {
        let mut data = Vec::with_capacity(root.fog_volumes.len() * 140);
        for volume in &root.fog_volumes {
            for plane in &volume.planes {
                for value in plane {
                    push_f32(&mut data, *value);
                }
            }
            push_f32(&mut data, volume.range);
            push_f32(&mut data, volume.fog_end);
            push_f32(&mut data, volume.fog_start_scalar);
            data.extend_from_slice(&volume.fog_color);
            push_f32(&mut data, volume.uw_fog_end);
            push_f32(&mut data, volume.uw_fog_start_scalar);
            data.extend_from_slice(&volume.uw_fog_color);
            data.extend_from_slice(&volume.reserved_7c);
            push_u16(&mut data, volume.fog_filter_id);
            data.extend_from_slice(&volume.reserved_82);
            debug_assert_eq!(data.len() % 140, 0);
        }
        write_chunk(writer, b"MFOB", &data)?;
    }

    if !root.fog_filters.is_empty() || has_present(&root.present_chunks, "MFED") {
        let mut data = Vec::with_capacity(root.fog_filters.len() * 16);
        for filter in &root.fog_filters {
            push_u16(&mut data, filter.fog_filter_id);
            data.extend_from_slice(&filter.reserved);
        }
        write_chunk(writer, b"MFED", &data)?;
    }

    if !root.ambient_volumes.is_empty() || has_present(&root.present_chunks, "MAVD") {
        let mut data = Vec::with_capacity(root.ambient_volumes.len() * 48);
        for volume in &root.ambient_volumes {
            for value in volume.position {
                push_f32(&mut data, value);
            }
            push_f32(&mut data, volume.start);
            push_f32(&mut data, volume.end);
            data.extend_from_slice(&volume.color1);
            data.extend_from_slice(&volume.color2);
            data.extend_from_slice(&volume.color3);
            push_u32(&mut data, volume.flags);
            push_u16(&mut data, volume.filter_id);
            data.extend_from_slice(&volume.reserved);
            debug_assert_eq!(data.len() % 48, 0);
        }
        write_chunk(writer, b"MAVD", &data)?;
    }

    if !root.ambient_group_volumes.is_empty() || has_present(&root.present_chunks, "MAVG") {
        let mut data = Vec::with_capacity(root.ambient_group_volumes.len() * 48);
        for volume in &root.ambient_group_volumes {
            for value in volume.position {
                push_f32(&mut data, value);
            }
            push_f32(&mut data, volume.start);
            push_f32(&mut data, volume.end);
            data.extend_from_slice(&volume.color1);
            data.extend_from_slice(&volume.color2);
            data.extend_from_slice(&volume.color3);
            push_u32(&mut data, volume.flags);
            push_u16(&mut data, volume.filter_id);
            data.extend_from_slice(&volume.reserved);
            debug_assert_eq!(data.len() % 48, 0);
        }
        write_chunk(writer, b"MAVG", &data)?;
    }

    if !root.box_volumes.is_empty() || has_present(&root.present_chunks, "MBVD") {
        let mut data = Vec::with_capacity(root.box_volumes.len() * 128);
        for volume in &root.box_volumes {
            for plane in &volume.planes {
                for value in plane {
                    push_f32(&mut data, *value);
                }
            }
            push_f32(&mut data, volume.end);
            data.extend_from_slice(&volume.color1);
            data.extend_from_slice(&volume.color2);
            data.extend_from_slice(&volume.color3);
            push_u32(&mut data, volume.flags);
            push_u16(&mut data, volume.filter_id);
            data.extend_from_slice(&volume.reserved);
            debug_assert_eq!(data.len() % 128, 0);
        }
        write_chunk(writer, b"MBVD", &data)?;
    }

    if !root.particulate_volumes.is_empty() || has_present(&root.present_chunks, "MPVD") {
        let mut data = Vec::with_capacity(root.particulate_volumes.len() * WMO_MPVD_RECORD_SIZE);
        for volume in &root.particulate_volumes {
            data.extend_from_slice(&volume.raw);
        }
        write_chunk(writer, b"MPVD", &data)?;
    }

    if !root.convex_volume_planes.is_empty() || has_present(&root.present_chunks, "MCVP") {
        let mut data = Vec::with_capacity(root.convex_volume_planes.len() * 16);
        for plane in &root.convex_volume_planes {
            for value in &plane.plane {
                push_f32(&mut data, *value);
            }
        }
        write_chunk(writer, b"MCVP", &data)?;
    }

    if !root.uv_transforms.is_empty() || has_present(&root.present_chunks, "MOUV") {
        let mut data = Vec::with_capacity(root.uv_transforms.len() * 16);
        for transform in &root.uv_transforms {
            for pair in &transform.translation_speed {
                push_f32(&mut data, pair[0]);
                push_f32(&mut data, pair[1]);
            }
        }
        write_chunk(writer, b"MOUV", &data)?;
    }

    if !root.portal_extras.is_empty() || has_present(&root.present_chunks, "MOPE") {
        let mut data = Vec::with_capacity(root.portal_extras.len() * 16);
        for extra in &root.portal_extras {
            push_u32(&mut data, extra.portal_index);
            push_u32(&mut data, extra.unk1);
            push_u32(&mut data, extra.unk2);
            push_u32(&mut data, extra.unk3);
        }
        write_chunk(writer, b"MOPE", &data)?;
    }

    if !root.light_extensions.is_empty() || has_present(&root.present_chunks, "MOLV") {
        let mut data = Vec::with_capacity(root.light_extensions.len() * 100);
        for extension in &root.light_extensions {
            for direction in &extension.directions {
                for value in direction {
                    push_f32(&mut data, *value);
                }
            }
            data.extend_from_slice(&extension.unknown);
            data.push(extension.molt_index);
        }
        write_chunk(writer, b"MOLV", &data)?;
    }

    if !root.doodad_ids.is_empty() || has_present(&root.present_chunks, "MODI") {
        let mut data = Vec::with_capacity(root.doodad_ids.len() * 4);
        for id in &root.doodad_ids {
            push_u32(&mut data, *id);
        }
        write_chunk(writer, b"MODI", &data)?;
    }

    for material in &root.new_materials {
        write_chunk(writer, b"MOM3", &material.data)?;
    }
    if root.new_materials.is_empty() && has_present(&root.present_chunks, "MOM3") {
        write_chunk(writer, b"MOM3", &[])?;
    }

    if !root.node_layers.is_empty() || has_present(&root.present_chunks, "MNLD") {
        let mut data =
            Vec::with_capacity(root.node_layers.len() * crate::chunks::WMO_MNLD_RECORD_SIZE);
        for record in &root.node_layers {
            data.extend_from_slice(&record.raw);
        }
        write_chunk(writer, b"MNLD", &data)?;
    }

    if !root.group_file_ids.is_empty() || has_present(&root.present_chunks, "GFID") {
        let mut data = Vec::with_capacity(root.group_file_ids.len() * 4);
        for id in &root.group_file_ids {
            push_u32(&mut data, *id);
        }
        write_chunk(writer, b"GFID", &data)?;
    }

    Ok(())
}

fn push_mogn_name(data: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
    // Nested subchunks use the same reversed magic as top-level chunks.
    let mut magic = *id;
    magic.reverse();
    data.extend_from_slice(&magic);
    data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    data.extend_from_slice(payload);
}

/// Serialize a parsed WMO group file.
pub fn write_group<W: Write + Seek>(writer: &mut W, group: &WmoGroup) -> Result<()> {
    write_chunk(writer, b"MVER", &group.version.to_le_bytes())?;

    let mut nested_chunks: Vec<(String, Vec<u8>)> = Vec::new();

    if !group.material_info.is_empty() || has_present(&group.present_chunks, "MOPY") {
        let mut data = Vec::with_capacity(group.material_info.len() * 2);
        for entry in &group.material_info {
            data.push(entry.flags);
            data.push(entry.material_id);
        }
        nested_chunks.push(("MOPY".to_string(), data));
    }
    if !group.vertex_indices.is_empty() || has_present(&group.present_chunks, "MOVI") {
        let mut data = Vec::with_capacity(group.vertex_indices.len() * 2);
        for index in &group.vertex_indices {
            push_u16(&mut data, *index);
        }
        nested_chunks.push(("MOVI".to_string(), data));
    }
    if !group.vertex_positions.is_empty() || has_present(&group.present_chunks, "MOVT") {
        let mut data = Vec::with_capacity(group.vertex_positions.len() * 12);
        for vertex in &group.vertex_positions {
            push_f32(&mut data, vertex.x);
            push_f32(&mut data, vertex.y);
            push_f32(&mut data, vertex.z);
        }
        nested_chunks.push(("MOVT".to_string(), data));
    }
    if !group.vertex_normals.is_empty() || has_present(&group.present_chunks, "MONR") {
        let mut data = Vec::with_capacity(group.vertex_normals.len() * 12);
        for normal in &group.vertex_normals {
            push_f32(&mut data, normal.x);
            push_f32(&mut data, normal.y);
            push_f32(&mut data, normal.z);
        }
        nested_chunks.push(("MONR".to_string(), data));
    }
    let motv_present = has_present(&group.present_chunks, "MOTV");
    if !group.texture_coord_streams.is_empty() {
        for stream in &group.texture_coord_streams {
            let mut data = Vec::with_capacity(stream.len() * 8);
            for coord in stream {
                push_f32(&mut data, coord.u);
                push_f32(&mut data, coord.v);
            }
            nested_chunks.push(("MOTV".to_string(), data));
        }
    } else if !group.texture_coords.is_empty() || motv_present {
        let mut data = Vec::with_capacity(group.texture_coords.len() * 8);
        for coord in &group.texture_coords {
            push_f32(&mut data, coord.u);
            push_f32(&mut data, coord.v);
        }
        nested_chunks.push(("MOTV".to_string(), data));
    }
    if !group.render_batches.is_empty() || has_present(&group.present_chunks, "MOBA") {
        let mut data = Vec::with_capacity(group.render_batches.len() * 24);
        for batch in &group.render_batches {
            for value in batch.bounding_box_min {
                push_i16(&mut data, value);
            }
            for value in batch.bounding_box_max {
                push_i16(&mut data, value);
            }
            push_u32(&mut data, batch.start_index);
            push_u16(&mut data, batch.count);
            push_u16(&mut data, batch.min_index);
            push_u16(&mut data, batch.max_index);
            data.push(batch.flags);
            data.push(batch.material_id);
        }
        nested_chunks.push(("MOBA".to_string(), data));
    }
    let mocv_present = has_present(&group.present_chunks, "MOCV");
    if !group.mocv_streams.is_empty()
        || !group.vertex_colors.is_empty()
        || !group.secondary_vertex_colors.is_empty()
        || mocv_present
    {
        let mut streams: Vec<&[crate::chunks::MocvEntry]> = Vec::new();
        if !group.mocv_streams.is_empty() {
            for stream in &group.mocv_streams {
                streams.push(stream.as_slice());
            }
        } else {
            if !group.vertex_colors.is_empty() {
                streams.push(&group.vertex_colors);
            }
            if !group.secondary_vertex_colors.is_empty() {
                streams.push(&group.secondary_vertex_colors);
            }
            if streams.is_empty() && mocv_present {
                streams.push(&group.vertex_colors);
            }
        }
        for stream in streams {
            let mut data = Vec::with_capacity(stream.len() * 4);
            for color in stream {
                data.push(color.b);
                data.push(color.g);
                data.push(color.r);
                data.push(color.a);
            }
            nested_chunks.push(("MOCV".to_string(), data));
        }
    }
    let moc2_present = has_present(&group.present_chunks, "MOC2");
    if !group.moc2_chunks.is_empty() || !group.moc2_colors.is_empty() || moc2_present {
        let mut streams: Vec<&[crate::chunks::MocvEntry]> = Vec::new();
        if !group.moc2_chunks.is_empty() {
            for stream in &group.moc2_chunks {
                streams.push(stream.as_slice());
            }
        } else if !group.moc2_colors.is_empty() || moc2_present {
            streams.push(&group.moc2_colors);
        }
        for stream in streams {
            let mut data = Vec::with_capacity(stream.len() * 4);
            for color in stream {
                data.push(color.b);
                data.push(color.g);
                data.push(color.r);
                data.push(color.a);
            }
            nested_chunks.push(("MOC2".to_string(), data));
        }
    }
    if !group.light_refs.is_empty() || has_present(&group.present_chunks, "MOLR") {
        let mut data = Vec::with_capacity(group.light_refs.len() * 2);
        for reference in &group.light_refs {
            push_u16(&mut data, *reference);
        }
        nested_chunks.push(("MOLR".to_string(), data));
    }
    if !group.doodad_refs.is_empty() || has_present(&group.present_chunks, "MODR") {
        let mut data = Vec::with_capacity(group.doodad_refs.len() * 2);
        for reference in &group.doodad_refs {
            push_u16(&mut data, *reference);
        }
        nested_chunks.push(("MODR".to_string(), data));
    }
    if !group.bsp_nodes.is_empty() || has_present(&group.present_chunks, "MOBN") {
        let mut data = Vec::with_capacity(group.bsp_nodes.len() * 16);
        for node in &group.bsp_nodes {
            push_u16(&mut data, node.flags);
            push_i16(&mut data, node.neg_child);
            push_i16(&mut data, node.pos_child);
            push_u16(&mut data, node.n_faces);
            push_u32(&mut data, node.face_start);
            push_f32(&mut data, node.plane_distance);
        }
        nested_chunks.push(("MOBN".to_string(), data));
    }
    if !group.bsp_face_indices.is_empty() || has_present(&group.present_chunks, "MOBR") {
        let mut data = Vec::with_capacity(group.bsp_face_indices.len() * 2);
        for index in &group.bsp_face_indices {
            push_u16(&mut data, *index);
        }
        nested_chunks.push(("MOBR".to_string(), data));
    }
    if let Some(liquid) = &group.liquid_data {
        nested_chunks.push(("MLIQ".to_string(), liquid.clone()));
    } else if let Some(header) = &group.liquid_header {
        let mut data = Vec::with_capacity(30);
        push_u32(&mut data, header.x_verts);
        push_u32(&mut data, header.y_verts);
        push_u32(&mut data, header.x_tiles);
        push_u32(&mut data, header.y_tiles);
        push_f32(&mut data, header.x_corner);
        push_f32(&mut data, header.y_corner);
        push_f32(&mut data, header.z_corner);
        push_u16(&mut data, header.material_id);
        nested_chunks.push(("MLIQ".to_string(), data));
    } else if has_present(&group.present_chunks, "MLIQ") {
        nested_chunks.push(("MLIQ".to_string(), Vec::new()));
    }
    if let Some(query_face_start) = group.query_face_start {
        let mut data = query_face_start.to_le_bytes().to_vec();
        if let Some(second_word) = group.query_face_second_word {
            data.extend_from_slice(&second_word.to_le_bytes());
        }
        nested_chunks.push(("MOGX".to_string(), data));
    } else if has_present(&group.present_chunks, "MOGX") {
        nested_chunks.push(("MOGX".to_string(), Vec::new()));
    }
    if !group.extended_materials.is_empty() || has_present(&group.present_chunks, "MPY2") {
        let mut data = Vec::with_capacity(group.extended_materials.len() * 4);
        for entry in &group.extended_materials {
            push_u16(&mut data, entry.flags);
            push_u16(&mut data, entry.material_id);
        }
        nested_chunks.push(("MPY2".to_string(), data));
    }
    if !group.extended_vertex_indices.is_empty() || has_present(&group.present_chunks, "MOVX") {
        let mut data = Vec::with_capacity(group.extended_vertex_indices.len() * 4);
        for index in &group.extended_vertex_indices {
            push_u32(&mut data, *index);
        }
        nested_chunks.push(("MOVX".to_string(), data));
    }
    if !group.query_faces.is_empty() || has_present(&group.present_chunks, "MOQG") {
        let mut data = Vec::with_capacity(group.query_faces.len() * 4);
        for face in &group.query_faces {
            push_u32(&mut data, *face);
        }
        nested_chunks.push(("MOQG".to_string(), data));
    }
    if !group.triangle_strip_indices.is_empty() || has_present(&group.present_chunks, "MORI") {
        let mut data = Vec::with_capacity(group.triangle_strip_indices.len() * 2);
        for index in &group.triangle_strip_indices {
            push_u16(&mut data, *index);
        }
        nested_chunks.push(("MORI".to_string(), data));
    }
    if !group.additional_render_batches.is_empty() || has_present(&group.present_chunks, "MORB") {
        let mut data = Vec::with_capacity(group.additional_render_batches.len() * 10);
        for batch in &group.additional_render_batches {
            push_u16(&mut data, batch.start_index);
            push_u16(&mut data, batch.index_count);
            push_u16(&mut data, batch.min_index);
            push_u16(&mut data, batch.max_index);
            data.push(batch.flags);
            data.push(batch.material_id);
        }
        nested_chunks.push(("MORB".to_string(), data));
    }
    if !group.mota_first_indices.is_empty()
        || !group.tangent_arrays.is_empty()
        || !group.mota_trailing_bytes.is_empty()
        || group.mota_first_payload.is_some()
        || group.mota_chunk_count > 0
        || has_present(&group.present_chunks, "MOTA")
    {
        let data = if let Some(first_payload) = &group.mota_first_payload {
            first_payload.clone()
        } else {
            let mut data = Vec::with_capacity(
                group.mota_first_indices.len() * 2 + group.tangent_arrays.len() * 16,
            );
            for index in &group.mota_first_indices {
                push_u16(&mut data, *index);
            }
            for tangent in &group.tangent_arrays {
                for value in tangent.tangent {
                    push_f32(&mut data, value);
                }
            }
            data.extend_from_slice(&group.mota_trailing_bytes);
            data
        };
        nested_chunks.push(("MOTA".to_string(), data));
    }
    if !group.shadow_batches.is_empty() || has_present(&group.present_chunks, "MOBS") {
        let mut data = Vec::with_capacity(group.shadow_batches.len() * 24);
        for batch in &group.shadow_batches {
            for value in batch.bounding_box_min {
                push_i16(&mut data, value);
            }
            for value in batch.bounding_box_max {
                push_i16(&mut data, value);
            }
            push_u32(&mut data, batch.start_index);
            push_u16(&mut data, batch.count);
            push_u16(&mut data, batch.min_index);
            push_u16(&mut data, batch.max_index);
            data.push(batch.flags);
            data.push(batch.material_id);
        }
        nested_chunks.push(("MOBS".to_string(), data));
    }

    for (id, refs) in [
        ("MNLR", &group.mnlr_refs),
        ("MFBR", &group.mfbr_refs),
        ("MFVR", &group.mfvr_refs),
        ("MAVR", &group.mavr_refs),
        ("MBVR", &group.mbvr_refs),
        ("MPVR", &group.mpvr_refs),
    ] {
        if !refs.is_empty() || has_present(&group.present_chunks, id) {
            let mut data = Vec::with_capacity(refs.len() * 2);
            for value in refs {
                push_u16(&mut data, *value);
            }
            nested_chunks.push((id.to_string(), data));
        }
    }
    for (id, records) in [
        ("MLSP", &group.mlsp_records),
        ("MLSO", &group.mlso_records),
        ("MLSS", &group.mlss_records),
        ("MLSK", &group.mlsk_records),
    ] {
        if !records.is_empty() || has_present(&group.present_chunks, id) {
            let mut data = Vec::with_capacity(records.len() * 8);
            for record in records {
                data.extend_from_slice(record);
            }
            nested_chunks.push((id.to_string(), data));
        }
    }
    if !group.molp_records.is_empty() || has_present(&group.present_chunks, "MOLP") {
        let mut data = Vec::new();
        for record in &group.molp_records {
            data.extend_from_slice(record);
        }
        nested_chunks.push(("MOLP".to_string(), data));
    }
    if !group.mols_records.is_empty() || has_present(&group.present_chunks, "MOLS") {
        let mut data = Vec::new();
        for record in &group.mols_records {
            data.extend_from_slice(record);
        }
        nested_chunks.push(("MOLS".to_string(), data));
    }
    if !group.mop2_records.is_empty() || has_present(&group.present_chunks, "MOP2") {
        let mut data = Vec::new();
        for record in &group.mop2_records {
            data.extend_from_slice(record);
        }
        nested_chunks.push(("MOP2".to_string(), data));
    }
    if !group.mopl_records.is_empty() || has_present(&group.present_chunks, "MOPL") {
        let mut data = Vec::new();
        for record in &group.mopl_records {
            data.extend_from_slice(record);
        }
        nested_chunks.push(("MOPL".to_string(), data));
    }
    if !group.mos2_records.is_empty() || has_present(&group.present_chunks, "MOS2") {
        let mut data = Vec::new();
        for record in &group.mos2_records {
            data.extend_from_slice(record);
        }
        nested_chunks.push(("MOS2".to_string(), data));
    }
    if !group.mopb_batches.is_empty() || has_present(&group.present_chunks, "MOPB") {
        let mut data = Vec::with_capacity(group.mopb_batches.len() * 24);
        for batch in &group.mopb_batches {
            for value in batch.bounding_box_min {
                push_i16(&mut data, value);
            }
            for value in batch.bounding_box_max {
                push_i16(&mut data, value);
            }
            push_u32(&mut data, batch.start_index);
            push_u16(&mut data, batch.count);
            push_u16(&mut data, batch.min_index);
            push_u16(&mut data, batch.max_index);
            data.push(batch.flags);
            data.push(batch.material_id);
        }
        nested_chunks.push(("MOPB".to_string(), data));
    }
    if let Some(mdal) = group.mdal_value {
        nested_chunks.push(("MDAL".to_string(), mdal.to_le_bytes().to_vec()));
    } else if has_present(&group.present_chunks, "MDAL") {
        nested_chunks.push(("MDAL".to_string(), Vec::new()));
    }
    if let Some(bvh) = &group.bvh {
        let mut data = Vec::with_capacity(0x28 + bvh.nodes.len() * 32);
        push_u32(&mut data, bvh.magic);
        push_u32(&mut data, bvh.version);
        push_u32(&mut data, bvh.count);
        push_u32(&mut data, bvh.reserved);
        for value in bvh.bounds_min {
            push_f32(&mut data, value);
        }
        for value in bvh.bounds_extent {
            push_f32(&mut data, value);
        }
        for node in &bvh.nodes {
            data.extend_from_slice(node);
        }
        nested_chunks.push(("MBVH".to_string(), data));
    }

    // Preserve original nested chunk order (including duplicate chunks) when
    // known, appending new chunks in canonical order.
    let mut nested = Vec::new();
    let mut remaining = nested_chunks;
    let mut extras = group.raw_extra_chunks.clone();
    for id in &group.present_chunks {
        if let Some(pos) = remaining.iter().position(|(cid, _)| cid == id) {
            let (cid, payload) = remaining.remove(pos);
            let bytes: [u8; 4] = cid.as_bytes().try_into().unwrap();
            push_mogn_name(&mut nested, &bytes, &payload);
            continue;
        }
        if let Some(pos) = extras.iter().position(|(cid, _)| cid == id) {
            let (cid, payload) = extras.remove(pos);
            let bytes: [u8; 4] = cid.as_bytes().try_into().unwrap();
            push_mogn_name(&mut nested, &bytes, &payload);
        }
    }
    for (cid, payload) in remaining {
        let bytes: [u8; 4] = cid.as_bytes().try_into().unwrap();
        push_mogn_name(&mut nested, &bytes, &payload);
    }
    for (cid, payload) in extras {
        let bytes: [u8; 4] = cid.as_bytes().try_into().unwrap();
        push_mogn_name(&mut nested, &bytes, &payload);
    }

    // MOGP header (68 bytes) followed by nested chunks.
    let mut mogp = Vec::with_capacity(68 + nested.len());
    push_u32(&mut mogp, group.group_name_index);
    push_u32(&mut mogp, group.descriptive_name_index);
    push_u32(&mut mogp, group.flags);
    for i in 0..6 {
        push_f32(&mut mogp, *group.bounding_box.get(i).unwrap_or(&0.0));
    }
    push_u16(&mut mogp, group.portal_start);
    push_u16(&mut mogp, group.portal_count);
    push_u16(&mut mogp, group.trans_batch_count);
    push_u16(&mut mogp, group.int_batch_count);
    push_u16(&mut mogp, group.ext_batch_count);
    push_u16(&mut mogp, group.batch_type_d);
    for i in 0..4 {
        mogp.push(*group.fog_ids.get(i).unwrap_or(&0));
    }
    push_u32(&mut mogp, group.group_liquid);
    push_u32(&mut mogp, group.area_table_id);
    push_u32(&mut mogp, group.flags2);
    push_i16(&mut mogp, group.parent_split_group);
    push_i16(&mut mogp, group.next_split_child);
    mogp.extend_from_slice(&nested);
    write_chunk(writer, b"MOGP", &mogp)?;

    Ok(())
}

/// Validate, serialize, reparse, and revalidate a parsed WMO group before writing.
///
/// The writer is not modified if validation or reparsing fails.
pub fn write_group_checked<W: Write + Seek>(writer: &mut W, group: &WmoGroup) -> Result<()> {
    let validator = WmoValidator::new();
    let report = validator.validate_parsed_group(group)?;
    if report.has_errors() {
        return Err(WmoError::ValidationError(validation_message(&report)));
    }
    let mut buffer = Cursor::new(Vec::new());
    write_group(&mut buffer, group)?;
    let bytes = buffer.into_inner();
    let reparsed = parse_wmo(&mut Cursor::new(&bytes))?;
    let ParsedWmo::Group(reparsed_group) = reparsed else {
        return Err(WmoError::InvalidFormat(
            "serialized WMO group reparsed as a root".to_string(),
        ));
    };
    let report = validator.validate_parsed_group(&reparsed_group)?;
    if report.has_errors() {
        return Err(WmoError::ValidationError(format!(
            "serialized WMO group failed validation after reparse: {}",
            validation_message(&report)
        )));
    }
    writer.write_all(&bytes)?;
    Ok(())
}

/// Validated in-memory WMO group serialization.
pub fn to_bytes_group_checked(group: &WmoGroup) -> Result<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    write_group_checked(&mut buffer, group)?;
    Ok(buffer.into_inner())
}
