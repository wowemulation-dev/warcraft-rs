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
    write_chunk(writer, ChunkId::MVER, &18u32.to_le_bytes())?;

    if let Some(mamp) = &adt.texture_amplifier {
        write_chunk(writer, ChunkId::MAMP, &mamp.amplifier.to_le_bytes())?;
    }

    let (mtex, _) = build_string_chunk(&adt.textures, None);
    write_chunk(writer, ChunkId::MTEX, &mtex)?;

    if let Some(mtxp) = &adt.texture_params {
        let mut data = Vec::with_capacity(mtxp.entries.len() * 16);
        for entry in &mtxp.entries {
            data.extend_from_slice(&entry.flags.to_le_bytes());
            data.extend_from_slice(&entry.height_scale.to_le_bytes());
            data.extend_from_slice(&entry.height_offset.to_le_bytes());
            data.extend_from_slice(&entry.padding.to_le_bytes());
        }
        write_chunk(writer, ChunkId::MTXP, &data)?;
    }

    for chunk in &adt.mcnk_textures {
        serialize_mcnk_texture(writer, chunk)?;
    }

    Ok(())
}

pub(crate) fn write_obj_adt<W: Write + Seek>(writer: &mut W, adt: &Obj0Adt) -> Result<()> {
    write_chunk(writer, ChunkId::MVER, &18u32.to_le_bytes())?;

    let (mmdx, offsets) = build_string_chunk(&adt.models, Some(&adt.model_indices));
    write_chunk(writer, ChunkId::MMDX, &mmdx)?;
    let mut data = Vec::with_capacity(offsets.len() * 4);
    for offset in offsets {
        data.extend_from_slice(&offset.to_le_bytes());
    }
    write_chunk(writer, ChunkId::MMID, &data)?;

    let (mwmo, offsets) = build_string_chunk(&adt.wmos, Some(&adt.wmo_indices));
    write_chunk(writer, ChunkId::MWMO, &mwmo)?;
    let mut data = Vec::with_capacity(offsets.len() * 4);
    for offset in offsets {
        data.extend_from_slice(&offset.to_le_bytes());
    }
    write_chunk(writer, ChunkId::MWID, &data)?;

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
    write_chunk(writer, ChunkId::MDDF, &data)?;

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
    write_chunk(writer, ChunkId::MODF, &data)?;

    for chunk in &adt.mcnk_objects {
        serialize_mcnk_object(writer, chunk)?;
    }

    Ok(())
}

pub(crate) fn write_lod_adt<W: Write + Seek>(writer: &mut W, adt: &LodAdt) -> Result<()> {
    for chunk in &adt.chunks {
        write_chunk(writer, chunk.id, &chunk.data)?;
    }
    Ok(())
}
