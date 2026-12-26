//! Serialization for Cataclysm+ split ADT files (`_tex0.adt`, `_obj0.adt`).

use std::io::{Seek, Write};

use crate::api::{LodAdt, McnkChunkObject, McnkChunkTexture, Obj0Adt, Tex0Adt};
use crate::chunk_id::ChunkId;
use crate::error::Result;

fn write_chunk<W: Write>(writer: &mut W, id: ChunkId, data: &[u8]) -> Result<()> {
    writer.write_all(&id.0)?;
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

fn is_known_tex_chunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MVER
            | ChunkId::MAMP
            | ChunkId::MDID
            | ChunkId::MHID
            | ChunkId::MTEX
            | ChunkId::MTXP
            | ChunkId::MTXF
            | ChunkId::MCNK
    )
}

fn is_known_obj_chunk(id: ChunkId) -> bool {
    matches!(
        id,
        ChunkId::MVER
            | ChunkId::MMDX
            | ChunkId::MMID
            | ChunkId::MWMO
            | ChunkId::MWID
            | ChunkId::MDDF
            | ChunkId::MODF
            | ChunkId::MCNK
    )
}

fn write_raw_chunk<W: Write>(writer: &mut W, id: ChunkId, data: &[u8]) -> Result<()> {
    writer.write_all(&id.0)?;
    writer.write_all(&(data.len() as u32).to_le_bytes())?;
    writer.write_all(data)?;
    Ok(())
}

struct ExtraChunkEmitter<'a> {
    order: &'a [ChunkId],
    extras: &'a [(ChunkId, Vec<u8>)],
    order_pos: usize,
    extra_pos: usize,
    is_known: fn(ChunkId) -> bool,
}

impl<'a> ExtraChunkEmitter<'a> {
    fn new(
        order: &'a [ChunkId],
        extras: &'a [(ChunkId, Vec<u8>)],
        is_known: fn(ChunkId) -> bool,
    ) -> Self {
        Self {
            order,
            extras,
            order_pos: 0,
            extra_pos: 0,
            is_known,
        }
    }

    fn before<W: Write>(&mut self, writer: &mut W, expected: ChunkId) -> Result<()> {
        while self.order_pos < self.order.len() {
            let id = self.order[self.order_pos];
            if id == expected {
                self.order_pos += 1;
                return Ok(());
            }
            if (self.is_known)(id) {
                return Ok(());
            }
            if let Some((extra_id, data)) = self.extras.get(self.extra_pos)
                && *extra_id == id
            {
                write_raw_chunk(writer, *extra_id, data)?;
                self.extra_pos += 1;
                self.order_pos += 1;
                continue;
            }
            self.order_pos += 1;
        }
        Ok(())
    }

    fn finish<W: Write>(&mut self, writer: &mut W) -> Result<()> {
        while let Some((id, data)) = self.extras.get(self.extra_pos) {
            write_raw_chunk(writer, *id, data)?;
            self.extra_pos += 1;
        }
        Ok(())
    }
}

fn build_string_chunk(names: &[String], offsets: Option<&[u32]>) -> (Vec<u8>, Vec<u32>) {
    if let Some(offsets) = offsets
        && offsets.len() == names.len()
    {
        let mut size = 0usize;
        for (name, offset) in names.iter().zip(offsets) {
            size = size.max(*offset as usize + name.len() + 1);
        }
        let mut data = vec![0u8; size];
        for (name, offset) in names.iter().zip(offsets) {
            let start = *offset as usize;
            data[start..start + name.len()].copy_from_slice(name.as_bytes());
        }
        return (data, offsets.to_vec());
    }

    let mut data = Vec::new();
    let mut computed = Vec::with_capacity(names.len());
    for name in names {
        computed.push(data.len() as u32);
        data.extend_from_slice(name.as_bytes());
        data.push(0);
    }
    (data, computed)
}

fn serialize_mcnk_texture<W: Write>(writer: &mut W, chunk: &McnkChunkTexture) -> Result<()> {
    let mut nested = Vec::new();

    if let Some(layers) = &chunk.layers {
        let mut data = Vec::with_capacity(layers.layers.len() * 16);
        for layer in &layers.layers {
            data.extend_from_slice(&layer.texture_id.to_le_bytes());
            data.extend_from_slice(&layer.flags.value.to_le_bytes());
            data.extend_from_slice(&layer.offset_in_mcal.to_le_bytes());
            data.extend_from_slice(&layer.effect_id.to_le_bytes());
        }
        write_chunk(&mut nested, ChunkId::MCLY, &data)?;
    }
    if let Some(shadow) = &chunk.shadow {
        write_chunk(&mut nested, ChunkId::MCSH, &shadow.shadow_map)?;
    }
    if let Some(alpha_maps) = &chunk.alpha_maps {
        write_chunk(&mut nested, ChunkId::MCAL, &alpha_maps.data)?;
    }
    if let Some(materials) = &chunk.materials {
        write_chunk(&mut nested, ChunkId::MCMT, &materials.material_ids)?;
    }

    write_chunk(writer, ChunkId::MCNK, &nested)
}

fn serialize_mcnk_object<W: Write>(writer: &mut W, chunk: &McnkChunkObject) -> Result<()> {
    let mut nested = Vec::new();
    if !chunk.doodad_refs.is_empty() {
        let mut data = Vec::with_capacity(chunk.doodad_refs.len() * 4);
        for reference in &chunk.doodad_refs {
            data.extend_from_slice(&reference.to_le_bytes());
        }
        write_chunk(&mut nested, ChunkId::MCRD, &data)?;
    }
    if !chunk.wmo_refs.is_empty() {
        let mut data = Vec::with_capacity(chunk.wmo_refs.len() * 4);
        for reference in &chunk.wmo_refs {
            data.extend_from_slice(&reference.to_le_bytes());
        }
        write_chunk(&mut nested, ChunkId::MCRW, &data)?;
    }
    write_chunk(writer, ChunkId::MCNK, &nested)
}

pub(crate) fn write_tex_adt<W: Write + Seek>(writer: &mut W, adt: &Tex0Adt) -> Result<()> {
    let mut extras =
        ExtraChunkEmitter::new(&adt.chunk_order, &adt.extra_chunks, is_known_tex_chunk);
    extras.before(writer, ChunkId::MVER)?;
    write_chunk(writer, ChunkId::MVER, &18u32.to_le_bytes())?;

    if let Some(mamp) = &adt.texture_amplifier {
        extras.before(writer, ChunkId::MAMP)?;
        write_chunk(writer, ChunkId::MAMP, &mamp.amplifier.to_le_bytes())?;
    }

    if !adt.texture_file_data_ids.is_empty() {
        extras.before(writer, ChunkId::MDID)?;
        let mut data = Vec::with_capacity(adt.texture_file_data_ids.len() * 4);
        for id in &adt.texture_file_data_ids {
            data.extend_from_slice(&id.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MDID, &data)?;
    }

    if !adt.height_file_data_ids.is_empty() {
        extras.before(writer, ChunkId::MHID)?;
        let mut data = Vec::with_capacity(adt.height_file_data_ids.len() * 4);
        for id in &adt.height_file_data_ids {
            data.extend_from_slice(&id.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MHID, &data)?;
    }

    let has_mtex_chunk = adt.chunk_order.contains(&ChunkId::MTEX)
        || adt.extra_chunks.iter().any(|(id, _)| *id == ChunkId::MTEX);
    if !adt.textures.is_empty() || has_mtex_chunk {
        extras.before(writer, ChunkId::MTEX)?;
        let (mtex, _) = build_string_chunk(&adt.textures, None);
        write_chunk(writer, ChunkId::MTEX, &mtex)?;
    }

    for chunk in &adt.mcnk_textures {
        extras.before(writer, ChunkId::MCNK)?;
        serialize_mcnk_texture(writer, chunk)?;
    }

    if let Some(mtxf) = &adt.texture_flags {
        extras.before(writer, ChunkId::MTXF)?;
        let mut data = Vec::with_capacity(mtxf.flags.len() * 4);
        for flag in &mtxf.flags {
            data.extend_from_slice(&flag.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MTXF, &data)?;
    }

    if let Some(mtxp) = &adt.texture_params {
        extras.before(writer, ChunkId::MTXP)?;
        let mut data = Vec::with_capacity(mtxp.entries.len() * 16);
        for entry in &mtxp.entries {
            data.extend_from_slice(&entry.flags.to_le_bytes());
            data.extend_from_slice(&entry.height_scale.to_le_bytes());
            data.extend_from_slice(&entry.height_offset.to_le_bytes());
            data.extend_from_slice(&entry.padding.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MTXP, &data)?;
    }

    extras.finish(writer)?;
    Ok(())
}

pub(crate) fn write_obj_adt<W: Write + Seek>(writer: &mut W, adt: &Obj0Adt) -> Result<()> {
    let mut extras =
        ExtraChunkEmitter::new(&adt.chunk_order, &adt.extra_chunks, is_known_obj_chunk);
    let has_chunk = |id: ChunkId| {
        adt.chunk_order.is_empty()
            || adt.chunk_order.contains(&id)
            || adt.extra_chunks.iter().any(|(extra_id, _)| *extra_id == id)
    };
    extras.before(writer, ChunkId::MVER)?;
    write_chunk(writer, ChunkId::MVER, &18u32.to_le_bytes())?;

    if !adt.models.is_empty() || has_chunk(ChunkId::MMDX) {
        extras.before(writer, ChunkId::MMDX)?;
        let (mmdx, offsets) = build_string_chunk(&adt.models, Some(&adt.model_indices));
        write_chunk(writer, ChunkId::MMDX, &mmdx)?;
        if !adt.model_indices.is_empty() || has_chunk(ChunkId::MMID) {
            let mut data = Vec::with_capacity(offsets.len() * 4);
            for offset in offsets {
                data.extend_from_slice(&offset.to_le_bytes());
            }
            extras.before(writer, ChunkId::MMID)?;
            write_chunk(writer, ChunkId::MMID, &data)?;
        }
    } else if !adt.model_indices.is_empty() || has_chunk(ChunkId::MMID) {
        extras.before(writer, ChunkId::MMID)?;
        let mut data = Vec::with_capacity(adt.model_indices.len() * 4);
        for offset in &adt.model_indices {
            data.extend_from_slice(&offset.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MMID, &data)?;
    }

    if !adt.wmos.is_empty() || has_chunk(ChunkId::MWMO) {
        extras.before(writer, ChunkId::MWMO)?;
        let (mwmo, offsets) = build_string_chunk(&adt.wmos, Some(&adt.wmo_indices));
        write_chunk(writer, ChunkId::MWMO, &mwmo)?;
        if !adt.wmo_indices.is_empty() || has_chunk(ChunkId::MWID) {
            let mut data = Vec::with_capacity(offsets.len() * 4);
            for offset in offsets {
                data.extend_from_slice(&offset.to_le_bytes());
            }
            extras.before(writer, ChunkId::MWID)?;
            write_chunk(writer, ChunkId::MWID, &data)?;
        }
    } else if !adt.wmo_indices.is_empty() || has_chunk(ChunkId::MWID) {
        extras.before(writer, ChunkId::MWID)?;
        let mut data = Vec::with_capacity(adt.wmo_indices.len() * 4);
        for offset in &adt.wmo_indices {
            data.extend_from_slice(&offset.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MWID, &data)?;
    }

    if !adt.doodad_placements.is_empty() || has_chunk(ChunkId::MDDF) {
        let mut data = Vec::with_capacity(adt.doodad_placements.len() * 36);
        for placement in &adt.doodad_placements {
            data.extend_from_slice(&placement.name_id.to_le_bytes());
            data.extend_from_slice(&placement.unique_id.to_le_bytes());
            for value in placement.position {
                data.extend_from_slice(&value.to_le_bytes());
            }
            for value in placement.rotation {
                data.extend_from_slice(&value.to_le_bytes());
            }
            data.extend_from_slice(&placement.scale.to_le_bytes());
            data.extend_from_slice(&placement.flags.to_le_bytes());
        }
        extras.before(writer, ChunkId::MDDF)?;
        write_chunk(writer, ChunkId::MDDF, &data)?;
    }

    if !adt.wmo_placements.is_empty() || has_chunk(ChunkId::MODF) {
        let mut data = Vec::with_capacity(adt.wmo_placements.len() * 64);
        for placement in &adt.wmo_placements {
            data.extend_from_slice(&placement.name_id.to_le_bytes());
            data.extend_from_slice(&placement.unique_id.to_le_bytes());
            for value in placement.position {
                data.extend_from_slice(&value.to_le_bytes());
            }
            for value in placement.rotation {
                data.extend_from_slice(&value.to_le_bytes());
            }
            for value in placement.extents_min {
                data.extend_from_slice(&value.to_le_bytes());
            }
            for value in placement.extents_max {
                data.extend_from_slice(&value.to_le_bytes());
            }
            data.extend_from_slice(&placement.flags.to_le_bytes());
            data.extend_from_slice(&placement.doodad_set.to_le_bytes());
            data.extend_from_slice(&placement.name_set.to_le_bytes());
            data.extend_from_slice(&placement.scale.to_le_bytes());
        }
        extras.before(writer, ChunkId::MODF)?;
        write_chunk(writer, ChunkId::MODF, &data)?;
    }

    for chunk in &adt.mcnk_objects {
        extras.before(writer, ChunkId::MCNK)?;
        serialize_mcnk_object(writer, chunk)?;
    }

    extras.finish(writer)?;
    Ok(())
}

pub(crate) fn write_lod_adt<W: Write + Seek>(writer: &mut W, adt: &LodAdt) -> Result<()> {
    use std::collections::HashSet;

    let mut emitted = HashSet::new();
    let mut mlln_pos = 0usize;
    let mut mlli_pos = 0usize;
    let mut mllv_pos = 0usize;
    let write_bytes = |writer: &mut W, id: ChunkId, data: &[u8]| -> Result<()> {
        writer.write_all(&id.0)?;
        writer.write_all(&(data.len() as u32).to_le_bytes())?;
        writer.write_all(data)?;
        Ok(())
    };

    for chunk in &adt.chunks {
        match chunk.id {
            ChunkId::MLHD if adt.header.is_some() && emitted.insert(ChunkId::MLHD) => {
                write_bytes(
                    writer,
                    ChunkId::MLHD,
                    &adt.header.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLVH if adt.heights.is_some() && emitted.insert(ChunkId::MLVH) => {
                write_bytes(
                    writer,
                    ChunkId::MLVH,
                    &adt.heights.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLVI if adt.indices.is_some() && emitted.insert(ChunkId::MLVI) => {
                write_bytes(
                    writer,
                    ChunkId::MLVI,
                    &adt.indices.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLLL if adt.lod_levels.is_some() && emitted.insert(ChunkId::MLLL) => {
                write_bytes(
                    writer,
                    ChunkId::MLLL,
                    &adt.lod_levels.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLND if adt.quad_tree.is_some() && emitted.insert(ChunkId::MLND) => {
                write_bytes(
                    writer,
                    ChunkId::MLND,
                    &adt.quad_tree.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLSI if adt.skirt_indices.is_some() && emitted.insert(ChunkId::MLSI) => {
                write_bytes(
                    writer,
                    ChunkId::MLSI,
                    &adt.skirt_indices.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MLLN if mlln_pos < adt.liquid_headers.len() => {
                write_bytes(
                    writer,
                    ChunkId::MLLN,
                    &adt.liquid_headers[mlln_pos].to_bytes(),
                )?;
                mlln_pos += 1;
            }
            ChunkId::MLLI if mlli_pos < adt.liquid_indices.len() => {
                write_bytes(
                    writer,
                    ChunkId::MLLI,
                    &adt.liquid_indices[mlli_pos].to_bytes(),
                )?;
                mlli_pos += 1;
            }
            ChunkId::MLLV if mllv_pos < adt.liquid_vertices.len() => {
                write_bytes(
                    writer,
                    ChunkId::MLLV,
                    &adt.liquid_vertices[mllv_pos].to_bytes(),
                )?;
                mllv_pos += 1;
            }
            ChunkId::MALP if adt.liquid_patches.is_some() && emitted.insert(ChunkId::MALP) => {
                write_bytes(
                    writer,
                    ChunkId::MALP,
                    &adt.liquid_patches.as_ref().unwrap().to_bytes(),
                )?;
            }
            ChunkId::MASD if adt.shore_distance.is_some() && emitted.insert(ChunkId::MASD) => {
                write_bytes(
                    writer,
                    ChunkId::MASD,
                    &adt.shore_distance.as_ref().unwrap().to_bytes(),
                )?;
            }
            _ => write_bytes(writer, chunk.id, &chunk.data)?,
        }
    }

    if let Some(header) = &adt.header
        && emitted.insert(ChunkId::MLHD)
    {
        write_bytes(writer, ChunkId::MLHD, &header.to_bytes())?;
    }
    if let Some(heights) = &adt.heights
        && emitted.insert(ChunkId::MLVH)
    {
        write_bytes(writer, ChunkId::MLVH, &heights.to_bytes())?;
    }
    if let Some(indices) = &adt.indices
        && emitted.insert(ChunkId::MLVI)
    {
        write_bytes(writer, ChunkId::MLVI, &indices.to_bytes())?;
    }
    if let Some(lod_levels) = &adt.lod_levels
        && emitted.insert(ChunkId::MLLL)
    {
        write_bytes(writer, ChunkId::MLLL, &lod_levels.to_bytes())?;
    }
    if let Some(quad_tree) = &adt.quad_tree
        && emitted.insert(ChunkId::MLND)
    {
        write_bytes(writer, ChunkId::MLND, &quad_tree.to_bytes())?;
    }
    if let Some(skirt_indices) = &adt.skirt_indices
        && emitted.insert(ChunkId::MLSI)
    {
        write_bytes(writer, ChunkId::MLSI, &skirt_indices.to_bytes())?;
    }
    if let Some(liquid_patches) = &adt.liquid_patches
        && emitted.insert(ChunkId::MALP)
    {
        write_bytes(writer, ChunkId::MALP, &liquid_patches.to_bytes())?;
    }
    if let Some(shore_distance) = &adt.shore_distance
        && emitted.insert(ChunkId::MASD)
    {
        write_bytes(writer, ChunkId::MASD, &shore_distance.to_bytes())?;
    }
    for header in adt.liquid_headers.iter().skip(mlln_pos) {
        write_bytes(writer, ChunkId::MLLN, &header.to_bytes())?;
    }
    for indices in adt.liquid_indices.iter().skip(mlli_pos) {
        write_bytes(writer, ChunkId::MLLI, &indices.to_bytes())?;
    }
    for vertex in adt.liquid_vertices.iter().skip(mllv_pos) {
        write_bytes(writer, ChunkId::MLLV, &vertex.to_bytes())?;
    }
    Ok(())
}
