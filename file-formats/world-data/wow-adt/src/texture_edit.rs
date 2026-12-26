//! Terrain texture layer and alpha-map editing helpers.

use crate::api::{McnkChunkTexture, RootAdt, Tex0Adt};
use crate::chunks::mcnk::{McalChunk, MclyChunk, MclyFlags, MclyLayer};
use crate::chunks::{MtxfChunk, MtxpChunk, TextureHeightParams};
use crate::error::{AdtError, Result};

/// Editable description of one terrain texture layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureLayerSpec {
    /// Archive path of the terrain texture.
    pub texture: String,
    /// Raw MCLY layer flags.
    pub flags: u32,
    /// MCLY ground-effect identifier.
    pub effect_id: u32,
}

/// Editable terrain layer referencing an existing MTEX/MDID texture ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTextureLayer {
    /// Existing texture table ID (MTEX index or MDID slot).
    pub texture_id: u32,
    /// Raw MCLY layer flags.
    pub flags: u32,
    /// MCLY ground-effect identifier.
    pub effect_id: u32,
}

const USE_ALPHA: u32 = 0x100;
const ALPHA_COMPRESSED: u32 = 0x200;

fn ensure_texture_name(
    textures: &mut Vec<String>,
    texture_flags: &mut Option<MtxfChunk>,
    texture_params: &mut Option<MtxpChunk>,
    name: &str,
) -> Result<u32> {
    if name.is_empty() {
        return Err(AdtError::ValidationFailed(
            "terrain texture path must not be empty".to_string(),
        ));
    }
    if name.contains('\0') {
        return Err(AdtError::ValidationFailed(
            "terrain texture path must not contain a null byte".to_string(),
        ));
    }
    if let Some(index) = textures.iter().position(|existing| existing == name) {
        return Ok(index as u32);
    }
    textures.push(name.to_string());
    if let Some(flags) = texture_flags {
        flags.flags.push(0);
    }
    if let Some(params) = texture_params {
        params.entries.push(TextureHeightParams {
            flags: 0,
            height_scale: 0.0,
            height_offset: 1.0,
            padding: 0,
        });
    }
    Ok((textures.len() - 1) as u32)
}

fn existing_alpha_big(layers: Option<&MclyChunk>, alpha: Option<&McalChunk>) -> bool {
    let (Some(layers), Some(alpha)) = (layers, alpha) else {
        return true;
    };
    let mut found_small = false;
    for (index, layer) in layers.layers.iter().enumerate().skip(1) {
        if !layer.flags.use_alpha_map() {
            continue;
        }
        if layer.flags.alpha_map_compressed() {
            return true;
        }
        let offset = layer.offset_in_mcal as usize;
        let next = layers
            .layers
            .iter()
            .skip(index + 1)
            .map(|next| next.offset_in_mcal as usize)
            .filter(|&next| next > offset)
            .min()
            .unwrap_or(alpha.data.len());
        let size = next.saturating_sub(offset);
        if size >= 4096 {
            return true;
        }
        if size > 0 {
            found_small = true;
        }
    }
    !found_small
}

fn build_layers(
    specs: &[TextureLayerSpec],
    combined_alpha: Option<&[u8]>,
    big_alpha: bool,
) -> Result<(Option<MclyChunk>, Option<McalChunk>)> {
    if specs.len() > 4 {
        return Err(AdtError::ValidationFailed(format!(
            "terrain chunk has {} texture layers; maximum is 4",
            specs.len()
        )));
    }
    if specs.is_empty() {
        return Ok((None, None));
    }
    if specs.len() == 1 {
        let flags = MclyFlags {
            value: specs[0].flags & !(USE_ALPHA | ALPHA_COMPRESSED),
        };
        return Ok((
            Some(MclyChunk {
                layers: vec![MclyLayer {
                    texture_id: 0,
                    flags,
                    offset_in_mcal: 0,
                    effect_id: specs[0].effect_id,
                }],
            }),
            None,
        ));
    }
    let combined = combined_alpha.ok_or_else(|| {
        AdtError::ValidationFailed(
            "combined 64x64 alpha map is required for multiple terrain layers".to_string(),
        )
    })?;
    if combined.len() != 64 * 64 * 4 {
        return Err(AdtError::ValidationFailed(format!(
            "combined alpha map must be {} bytes, found {}",
            64 * 64 * 4,
            combined.len()
        )));
    }
    let mut layers = Vec::with_capacity(specs.len());
    let mut alpha_data = Vec::new();
    for (layer_index, spec) in specs.iter().enumerate() {
        if layer_index == 0 {
            layers.push(MclyLayer {
                texture_id: 0,
                flags: MclyFlags {
                    value: spec.flags & !(USE_ALPHA | ALPHA_COMPRESSED),
                },
                offset_in_mcal: 0,
                effect_id: spec.effect_id,
            });
            continue;
        }
        let offset = alpha_data.len() as u32;
        let channel = layer_index - 1;
        let mut decoded = Vec::with_capacity(64 * 64);
        for pixel in 0..64 * 64 {
            decoded.push(combined[pixel * 4 + channel]);
        }
        if big_alpha {
            alpha_data.extend_from_slice(&decoded);
        } else {
            for pair in decoded.as_chunks::<2>().0 {
                let low = (pair[0] >> 4) & 0x0F;
                let high = (pair[1] >> 4) & 0x0F;
                alpha_data.push((high << 4) | low);
            }
        }
        layers.push(MclyLayer {
            texture_id: 0,
            flags: MclyFlags {
                value: (spec.flags | USE_ALPHA) & !ALPHA_COMPRESSED,
            },
            offset_in_mcal: offset,
            effect_id: spec.effect_id,
        });
    }
    Ok((Some(MclyChunk { layers }), Some(McalChunk::new(alpha_data))))
}

fn chunk_combined_big(layers: Option<&MclyChunk>, alpha: Option<&McalChunk>) -> bool {
    existing_alpha_big(layers, alpha)
}

fn validate_alpha_plane(layer_index: usize, layer_count: usize, plane: &[u8]) -> Result<()> {
    if layer_index == 0 || layer_index >= layer_count {
        return Err(AdtError::ValidationFailed(format!(
            "terrain alpha plane layer index {layer_index} must reference a blend layer in 1..{layer_count}"
        )));
    }
    if plane.len() != 64 * 64 {
        return Err(AdtError::ValidationFailed(format!(
            "terrain alpha plane must be {} bytes, found {}",
            64 * 64,
            plane.len()
        )));
    }
    Ok(())
}

fn encode_alpha_planes(
    layers: &mut MclyChunk,
    planes: &[Vec<u8>],
    big_alpha: bool,
) -> Result<McalChunk> {
    if planes.len() != layers.layers.len().saturating_sub(1) {
        return Err(AdtError::ValidationFailed(format!(
            "alpha plane count {} does not match {} blend layers",
            planes.len(),
            layers.layers.len().saturating_sub(1)
        )));
    }
    let mut data = Vec::new();
    for (plane_index, plan) in planes.iter().enumerate() {
        if plan.len() != 64 * 64 {
            return Err(AdtError::ValidationFailed(format!(
                "alpha plane {plane_index} must be {} bytes, found {}",
                64 * 64,
                plan.len()
            )));
        }
        let layer = layers.layers.get_mut(plane_index + 1).ok_or_else(|| {
            AdtError::ValidationFailed(format!(
                "missing blend layer {} while encoding alpha planes",
                plane_index + 1
            ))
        })?;
        layer.offset_in_mcal = u32::try_from(data.len()).map_err(|_| {
            AdtError::ValidationFailed("terrain alpha data offset overflow".to_string())
        })?;
        layer.flags.value = (layer.flags.value | USE_ALPHA) & !ALPHA_COMPRESSED;
        if big_alpha {
            data.extend_from_slice(plan);
        } else {
            for pair in plan.as_chunks::<2>().0 {
                let low = (pair[0] >> 4) & 0x0F;
                let high = (pair[1] >> 4) & 0x0F;
                data.push((high << 4) | low);
            }
        }
    }
    Ok(McalChunk::new(data))
}

fn build_layers_by_id(
    entries: &[RawTextureLayer],
    planes: &[Vec<u8>],
    big_alpha: bool,
) -> Result<(MclyChunk, Option<McalChunk>)> {
    if entries.is_empty() || entries.len() > MclyChunk::MAX_LAYERS_MIDNIGHT {
        return Err(AdtError::ValidationFailed(format!(
            "terrain chunk has {} texture layers; expected 1..={}",
            entries.len(),
            MclyChunk::MAX_LAYERS_MIDNIGHT
        )));
    }
    if planes.len() != entries.len().saturating_sub(1) {
        return Err(AdtError::ValidationFailed(format!(
            "alpha plane count {} does not match {} blend layers",
            planes.len(),
            entries.len().saturating_sub(1)
        )));
    }
    let mut layers = MclyChunk {
        layers: entries
            .iter()
            .enumerate()
            .map(|(index, entry)| MclyLayer {
                texture_id: entry.texture_id,
                flags: MclyFlags {
                    value: if index == 0 {
                        entry.flags & !(USE_ALPHA | ALPHA_COMPRESSED)
                    } else {
                        entry.flags
                    },
                },
                offset_in_mcal: 0,
                effect_id: entry.effect_id,
            })
            .collect(),
    };
    if entries.len() == 1 {
        return Ok((layers, None));
    }
    let alpha = encode_alpha_planes(&mut layers, planes, big_alpha)?;
    Ok((layers, Some(alpha)))
}

fn replace_alpha_plane(
    layers: &mut MclyChunk,
    alpha: &mut McalChunk,
    layer_index: usize,
    plane: &[u8],
) -> Result<bool> {
    let layer_count = layers.layers.len();
    validate_alpha_plane(layer_index, layer_count, plane)?;
    let big_alpha = {
        let probe = crate::chunks::mcnk::McnkChunk {
            layers: Some(layers.clone()),
            alpha: Some(alpha.clone()),
            ..Default::default()
        };
        let decoded = crate::ChunkAlphaPlanes::for_chunk(&probe);
        let mut planes = decoded.planes;
        planes[layer_index - 1] = plane.to_vec();
        let rebuilt = encode_alpha_planes(layers, &planes, decoded.has_big_alpha)?;
        alpha.data = rebuilt.data;
        alpha.declared_size = None;
        alpha.source_data_len = None;
        decoded.has_big_alpha
    };
    Ok(big_alpha)
}

impl RootAdt {
    /// Replace a monolithic terrain chunk's texture layers and MCAL alpha data.
    ///
    /// Returns `true` when the rebuilt alpha data uses the 8-bit 4096-byte
    /// layout and `false` for the legacy 4-bit 2048-byte layout.
    pub fn set_chunk_texture_layers(
        &mut self,
        chunk_index: usize,
        specs: &[TextureLayerSpec],
        combined_alpha: Option<&[u8]>,
    ) -> Result<bool> {
        if chunk_index >= self.mcnk_chunks.len() {
            return Err(AdtError::ValidationFailed(format!(
                "terrain chunk index {chunk_index} is out of range"
            )));
        }
        let existing_layers = self.mcnk_chunks[chunk_index].layers.clone();
        let existing_alpha = self.mcnk_chunks[chunk_index].alpha.clone();
        let big_alpha = chunk_combined_big(existing_layers.as_ref(), existing_alpha.as_ref());
        let (mut layers, alpha) = build_layers(specs, combined_alpha, big_alpha)?;
        if let Some(layers) = &mut layers {
            for (layer, spec) in layers.layers.iter_mut().zip(specs) {
                layer.texture_id = ensure_texture_name(
                    &mut self.textures,
                    &mut self.texture_flags,
                    &mut self.texture_params,
                    &spec.texture,
                )?;
            }
        }
        let chunk = &mut self.mcnk_chunks[chunk_index];
        chunk.header.n_layers = specs.len() as u32;
        chunk.layers = layers;
        chunk.alpha = alpha;
        if specs.len() > 1 {
            if big_alpha {
                chunk.header.flags.value &= !0x8000;
            } else {
                chunk.header.flags.value |= 0x8000;
            }
        }
        Ok(big_alpha)
    }
}

impl RootAdt {
    /// Replace one blend layer's decoded 64x64 terrain alpha plane.
    ///
    /// Preserves layer texture IDs, flags (except alpha-map/compression bits),
    /// and the existing big/small alpha layout while rebuilding MCAL data.
    pub fn set_chunk_layer_alpha_plane(
        &mut self,
        chunk_index: usize,
        layer_index: usize,
        plane: &[u8],
    ) -> Result<()> {
        let chunk = self.mcnk_chunks.get_mut(chunk_index).ok_or_else(|| {
            AdtError::ValidationFailed(format!("terrain chunk index {chunk_index} is out of range"))
        })?;
        let layers = chunk.layers.as_mut().ok_or_else(|| {
            AdtError::ValidationFailed(format!("terrain chunk {chunk_index} has no MCLY layers"))
        })?;
        let alpha = chunk.alpha.as_mut().ok_or_else(|| {
            AdtError::ValidationFailed(format!(
                "terrain chunk {chunk_index} has no MCAL alpha data"
            ))
        })?;
        let big_alpha = replace_alpha_plane(layers, alpha, layer_index, plane)?;
        if layers.layers.len() > 1 {
            if big_alpha {
                chunk.header.flags.value &= !0x8000;
            } else {
                chunk.header.flags.value |= 0x8000;
            }
        }
        Ok(())
    }
}

impl Tex0Adt {
    /// Replace one blend layer's decoded 64x64 terrain alpha plane in split texture data.
    pub fn set_chunk_layer_alpha_plane(
        &mut self,
        chunk_index: usize,
        layer_index: usize,
        plane: &[u8],
    ) -> Result<()> {
        let entry = self
            .mcnk_textures
            .iter_mut()
            .find(|entry| entry.index == chunk_index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "split texture chunk index {chunk_index} is out of range"
                ))
            })?;
        let layers = entry.layers.as_mut().ok_or_else(|| {
            AdtError::ValidationFailed(format!("split chunk {chunk_index} has no MCLY layers"))
        })?;
        let alpha = entry.alpha_maps.as_mut().ok_or_else(|| {
            AdtError::ValidationFailed(format!("split chunk {chunk_index} has no MCAL alpha data"))
        })?;
        replace_alpha_plane(layers, alpha, layer_index, plane)?;
        Ok(())
    }
}

impl Tex0Adt {
    /// Replace a split texture companion chunk's texture layers and alpha maps.
    ///
    /// Returns `true` when the rebuilt alpha data uses the 8-bit 4096-byte
    /// layout and `false` for the legacy 4-bit 2048-byte layout.
    pub fn set_chunk_texture_layers(
        &mut self,
        chunk_index: usize,
        specs: &[TextureLayerSpec],
        combined_alpha: Option<&[u8]>,
    ) -> Result<bool> {
        if chunk_index >= 256 {
            return Err(AdtError::ValidationFailed(format!(
                "texture chunk index {chunk_index} exceeds the 16x16 grid"
            )));
        }
        while self.mcnk_textures.len() <= chunk_index {
            let index = self.mcnk_textures.len();
            self.mcnk_textures.push(McnkChunkTexture {
                index,
                layers: None,
                alpha_maps: None,
                materials: None,
                shadow: None,
            });
        }
        let existing_layers = self.mcnk_textures[chunk_index].layers.clone();
        let existing_alpha = self.mcnk_textures[chunk_index].alpha_maps.clone();
        let big_alpha = chunk_combined_big(existing_layers.as_ref(), existing_alpha.as_ref());
        let (mut layers, alpha) = build_layers(specs, combined_alpha, big_alpha)?;
        if let Some(layers) = &mut layers {
            for (layer, spec) in layers.layers.iter_mut().zip(specs) {
                layer.texture_id = ensure_texture_name(
                    &mut self.textures,
                    &mut self.texture_flags,
                    &mut self.texture_params,
                    &spec.texture,
                )?;
            }
        }
        let chunk = &mut self.mcnk_textures[chunk_index];
        chunk.layers = layers;
        chunk.alpha_maps = alpha;
        Ok(big_alpha)
    }
}

impl RootAdt {
    /// Replace a monolithic chunk's texture layers using existing MTEX IDs.
    ///
    /// Supports 1..=8 layers and one 64x64 alpha plane per blend layer while
    /// preserving the chunk's existing big/small alpha layout.
    pub fn set_chunk_texture_layers_by_id(
        &mut self,
        chunk_index: usize,
        entries: &[RawTextureLayer],
        planes: &[Vec<u8>],
    ) -> Result<bool> {
        if chunk_index >= self.mcnk_chunks.len() {
            return Err(AdtError::ValidationFailed(format!(
                "terrain chunk index {chunk_index} is out of range"
            )));
        }
        if !self.textures.is_empty() {
            for entry in entries {
                if entry.texture_id as usize >= self.textures.len() {
                    return Err(AdtError::ValidationFailed(format!(
                        "texture ID {} exceeds MTEX texture count {}",
                        entry.texture_id,
                        self.textures.len()
                    )));
                }
            }
        }
        let existing_layers = self.mcnk_chunks[chunk_index].layers.clone();
        let existing_alpha = self.mcnk_chunks[chunk_index].alpha.clone();
        let big_alpha = chunk_combined_big(existing_layers.as_ref(), existing_alpha.as_ref());
        let (layers, alpha) = build_layers_by_id(entries, planes, big_alpha)?;
        let chunk = &mut self.mcnk_chunks[chunk_index];
        chunk.header.n_layers = entries.len() as u32;
        chunk.layers = Some(layers);
        chunk.alpha = alpha;
        if entries.len() > 1 {
            if big_alpha {
                chunk.header.flags.value &= !0x8000;
            } else {
                chunk.header.flags.value |= 0x8000;
            }
        }
        Ok(big_alpha)
    }
}

impl Tex0Adt {
    /// Replace a split texture chunk's layers using existing MTEX/MDID IDs.
    ///
    /// Supports 1..=4 layers and one 64x64 alpha plane per blend layer while
    /// preserving the chunk's existing big/small alpha layout.
    pub fn set_chunk_texture_layers_by_id(
        &mut self,
        chunk_index: usize,
        entries: &[RawTextureLayer],
        planes: &[Vec<u8>],
    ) -> Result<bool> {
        if chunk_index >= 256 {
            return Err(AdtError::ValidationFailed(format!(
                "texture chunk index {chunk_index} exceeds the 16x16 grid"
            )));
        }
        let texture_count = if self.texture_file_data_ids.is_empty() {
            self.textures.len()
        } else {
            self.texture_file_data_ids.len()
        };
        for entry in entries {
            if entry.texture_id as usize >= texture_count {
                return Err(AdtError::ValidationFailed(format!(
                    "texture ID {} exceeds split texture count {texture_count}",
                    entry.texture_id
                )));
            }
        }
        while self.mcnk_textures.len() <= chunk_index {
            let index = self.mcnk_textures.len();
            self.mcnk_textures.push(McnkChunkTexture {
                index,
                layers: None,
                alpha_maps: None,
                materials: None,
                shadow: None,
            });
        }
        let entry = self
            .mcnk_textures
            .iter_mut()
            .find(|entry| entry.index == chunk_index)
            .ok_or_else(|| {
                AdtError::ValidationFailed(format!(
                    "split texture chunk index {chunk_index} is out of range"
                ))
            })?;
        let existing_layers = entry.layers.clone();
        let existing_alpha = entry.alpha_maps.clone();
        let big_alpha = chunk_combined_big(existing_layers.as_ref(), existing_alpha.as_ref());
        let (layers, alpha) = build_layers_by_id(entries, planes, big_alpha)?;
        entry.layers = Some(layers);
        entry.alpha_maps = alpha;
        Ok(big_alpha)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::RootAdt;
    use crate::combined_alpha_map::CombinedAlphaMap;
    use crate::chunks::McinChunk;
    use crate::chunks::mcnk::McnkChunk;
    use crate::version::AdtVersion;

    fn root() -> RootAdt {
        RootAdt {
            version: AdtVersion::WotLK,
            mhdr: Default::default(),
            mcin: McinChunk::default(),
            textures: vec!["old.blp".to_string()],
            models: Vec::new(),
            model_indices: Vec::new(),
            wmos: Vec::new(),
            wmo_indices: Vec::new(),
            doodad_placements: Vec::new(),
            wmo_placements: Vec::new(),
            mcnk_chunks: vec![McnkChunk::default(); 256],
            flight_bounds: None,
            water_data: None,
            texture_flags: Some(MtxfChunk { flags: vec![0] }),
            texture_amplifier: None,
            texture_params: None,
            blend_mesh_headers: None,
            blend_mesh_bounds: None,
            blend_mesh_vertices: None,
            blend_mesh_indices: None,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn tex() -> Tex0Adt {
        Tex0Adt {
            texture_file_data_ids: Vec::new(),
            height_file_data_ids: Vec::new(),
            version: AdtVersion::Cataclysm,
            textures: vec!["old.blp".to_string()],
            texture_amplifier: None,
            texture_params: None,
            texture_flags: Some(MtxfChunk { flags: vec![0] }),
            mcnk_textures: (0..256)
                .map(|index| McnkChunkTexture {
                    index,
                    layers: None,
                    alpha_maps: None,
                    materials: None,
                    shadow: None,
                })
                .collect(),
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    fn combined(red: u8, green: u8, blue: u8) -> Vec<u8> {
        let mut data = Vec::with_capacity(64 * 64 * 4);
        for _ in 0..64 * 64 {
            data.extend([red, green, blue, 255]);
        }
        data
    }

    #[test]
    fn monolithic_layers_and_alpha_roundtrip() {
        let mut root = root();
        let specs = vec![
            TextureLayerSpec {
                texture: "base.blp".to_string(),
                flags: 0x80,
                effect_id: 0,
            },
            TextureLayerSpec {
                texture: "second.blp".to_string(),
                flags: 0x80,
                effect_id: 5,
            },
            TextureLayerSpec {
                texture: "third.blp".to_string(),
                flags: 0,
                effect_id: 7,
            },
        ];
        let alpha = combined(128, 64, 0);
        assert!(
            root.set_chunk_texture_layers(3, &specs, Some(&alpha))
                .unwrap()
        );
        assert_eq!(
            root.textures,
            vec!["old.blp", "base.blp", "second.blp", "third.blp"]
        );
        assert_eq!(root.texture_flags.as_ref().unwrap().flags.len(), 4);
        let chunk = &root.mcnk_chunks[3];
        let layers = chunk.layers.as_ref().unwrap();
        assert_eq!(layers.layers.len(), 3);
        assert_eq!(layers.layers[0].flags.value, 0x80);
        assert_eq!(layers.layers[1].flags.value, 0x180);
        assert_eq!(layers.layers[1].offset_in_mcal, 0);
        assert_eq!(layers.layers[2].offset_in_mcal, 4096);
        assert_eq!(chunk.header.n_layers, 3);
        assert_eq!(chunk.alpha.as_ref().unwrap().data.len(), 8192);
        let decoded = CombinedAlphaMap::for_chunk(chunk);
        assert_eq!(&decoded.as_slice()[..4], &[128, 64, 0, 255]);

        let reduced = specs[..1].to_vec();
        assert!(root.set_chunk_texture_layers(3, &reduced, None).unwrap());
        assert!(root.mcnk_chunks[3].alpha.is_none());
        assert_eq!(root.mcnk_chunks[3].header.n_layers, 1);
        assert_eq!(root.mcnk_chunks[3].layers.as_ref().unwrap().layers.len(), 1);
    }

    #[test]
    fn split_tex_layers_and_alpha_roundtrip() {
        let mut tex = tex();
        let specs = vec![
            TextureLayerSpec {
                texture: "old.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
            TextureLayerSpec {
                texture: "blend.blp".to_string(),
                flags: 0x40,
                effect_id: 9,
            },
        ];
        let alpha = combined(200, 0, 0);
        assert!(
            tex.set_chunk_texture_layers(4, &specs, Some(&alpha))
                .unwrap()
        );
        assert_eq!(tex.textures, vec!["old.blp", "blend.blp"]);
        let chunk = &tex.mcnk_textures[4];
        let layer = &chunk.layers.as_ref().unwrap().layers[1];
        assert_eq!(layer.texture_id, 1);
        assert_eq!(layer.flags.value, 0x140);
        assert_eq!(layer.effect_id, 9);
        assert_eq!(chunk.alpha_maps.as_ref().unwrap().data.len(), 4096);
        let merged = McnkChunk {
            layers: chunk.layers.clone(),
            alpha: chunk.alpha_maps.clone(),
            ..Default::default()
        };
        let decoded = CombinedAlphaMap::for_chunk(&merged);
        assert_eq!(&decoded.as_slice()[..4], &[200, 0, 0, 255]);
        assert!(tex.set_chunk_texture_layers(4, &specs[..1], None).unwrap());
        assert!(tex.mcnk_textures[4].alpha_maps.is_none());
    }
    #[test]
    fn old_alpha_edits_keep_legacy_2048_layout() {
        let mut root = root();
        root.mcnk_chunks[1].layers = Some(MclyChunk {
            layers: vec![
                MclyLayer::default(),
                MclyLayer {
                    flags: MclyFlags { value: 0x100 },
                    ..MclyLayer::default()
                },
            ],
        });
        root.mcnk_chunks[1].alpha = Some(McalChunk::new(vec![0; 2048]));
        let specs = vec![
            TextureLayerSpec {
                texture: "old.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
            TextureLayerSpec {
                texture: "old.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
        ];
        let alpha = combined(255, 0, 0);
        assert!(
            !root
                .set_chunk_texture_layers(1, &specs, Some(&alpha))
                .unwrap()
        );
        assert_eq!(root.mcnk_chunks[1].alpha.as_ref().unwrap().data.len(), 2048);
        assert_eq!(root.mcnk_chunks[1].header.flags.value & 0x8000, 0x8000);
        let decoded = CombinedAlphaMap::for_chunk(&root.mcnk_chunks[1]);
        assert_eq!(&decoded.as_slice()[..4], &[240, 0, 0, 255]);
    }
    #[test]
    fn alpha_plane_replacement_preserves_layers_and_texture_ids() {
        let mut root = root();
        let specs = vec![
            TextureLayerSpec {
                texture: "base.blp".to_string(),
                flags: 0x80,
                effect_id: 1,
            },
            TextureLayerSpec {
                texture: "second.blp".to_string(),
                flags: 0x80,
                effect_id: 2,
            },
            TextureLayerSpec {
                texture: "third.blp".to_string(),
                flags: 0x80,
                effect_id: 3,
            },
            TextureLayerSpec {
                texture: "fourth.blp".to_string(),
                flags: 0x80,
                effect_id: 4,
            },
        ];
        let alpha = combined(64, 128, 192);
        root.set_chunk_texture_layers(2, &specs, Some(&alpha))
            .expect("layers");
        let before = root.mcnk_chunks[2].layers.as_ref().expect("layers").clone();
        let plane = vec![42u8; 64 * 64];
        root.set_chunk_layer_alpha_plane(2, 2, &plane)
            .expect("replace plane");
        let chunk = &root.mcnk_chunks[2];
        let layers = chunk.layers.as_ref().expect("layers");
        assert_eq!(layers.layers.len(), before.layers.len());
        for (index, (layer, old)) in layers.layers.iter().zip(&before.layers).enumerate() {
            assert_eq!(layer.texture_id, old.texture_id);
            assert_eq!(layer.effect_id, old.effect_id);
            let expected = if index == 0 {
                old.flags.value
            } else {
                (old.flags.value | 0x100) & !0x200
            };
            assert_eq!(layer.flags.value, expected);
        }
        assert_eq!(chunk.header.flags.value & 0x8000, 0);
        assert_eq!(chunk.alpha.as_ref().expect("alpha").data.len(), 3 * 4096);
        let planes = crate::ChunkAlphaPlanes::for_chunk(chunk);
        assert_eq!(planes.layer_count(), 3);
        assert!(planes.planes[0].iter().all(|&value| value == 64));
        assert!(planes.planes[1].iter().all(|&value| value == 42));
        assert!(planes.planes[2].iter().all(|&value| value == 192));
    }

    #[test]
    fn alpha_plane_replacement_keeps_small_alpha_layout() {
        let mut root = root();
        root.mcnk_chunks[1].layers = Some(MclyChunk {
            layers: vec![
                MclyLayer::default(),
                MclyLayer {
                    flags: MclyFlags { value: 0x100 },
                    ..MclyLayer::default()
                },
            ],
        });
        root.mcnk_chunks[1].alpha = Some(McalChunk::new(vec![0; 2048]));
        let plane = vec![128u8; 64 * 64];
        root.set_chunk_layer_alpha_plane(1, 1, &plane)
            .expect("replace small plane");
        let chunk = &root.mcnk_chunks[1];
        assert_eq!(chunk.alpha.as_ref().expect("alpha").data.len(), 2048);
        assert_eq!(chunk.header.flags.value & 0x8000, 0x8000);
        let planes = crate::ChunkAlphaPlanes::for_chunk(chunk);
        assert!(planes.planes[0].iter().all(|&value| value == 128));
    }

    #[test]
    fn split_alpha_plane_replacement_preserves_texture_ids() {
        let mut tex = tex();
        let specs = vec![
            TextureLayerSpec {
                texture: "old.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
            TextureLayerSpec {
                texture: "blend.blp".to_string(),
                flags: 0x40,
                effect_id: 9,
            },
        ];
        let alpha = combined(10, 0, 0);
        tex.set_chunk_texture_layers(4, &specs, Some(&alpha))
            .expect("split layers");
        let before = tex.mcnk_textures[4]
            .layers
            .as_ref()
            .expect("layers")
            .clone();
        let plane = vec![222u8; 64 * 64];
        tex.set_chunk_layer_alpha_plane(4, 1, &plane)
            .expect("split replace plane");
        let entry = &tex.mcnk_textures[4];
        let layers = entry.layers.as_ref().expect("layers");
        assert_eq!(layers.layers.len(), before.layers.len());
        for (layer, old) in layers.layers.iter().zip(&before.layers) {
            assert_eq!(layer.texture_id, old.texture_id);
            assert_eq!(layer.effect_id, old.effect_id);
        }
        assert_eq!(entry.alpha_maps.as_ref().expect("alpha").data.len(), 4096);
        let probe = McnkChunk {
            layers: entry.layers.clone(),
            alpha: entry.alpha_maps.clone(),
            ..Default::default()
        };
        let planes = crate::ChunkAlphaPlanes::for_chunk(&probe);
        assert!(planes.planes[0].iter().all(|&value| value == 222));
    }

    #[test]
    fn alpha_plane_replacement_rejects_invalid_layer_or_size() {
        let mut root = root();
        let specs = vec![
            TextureLayerSpec {
                texture: "base.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
            TextureLayerSpec {
                texture: "second.blp".to_string(),
                flags: 0,
                effect_id: 0,
            },
        ];
        let alpha = combined(0, 0, 0);
        root.set_chunk_texture_layers(3, &specs, Some(&alpha))
            .expect("layers");
        let plane = vec![0u8; 64 * 64];
        assert!(root.set_chunk_layer_alpha_plane(3, 0, &plane).is_err());
        assert!(root.set_chunk_layer_alpha_plane(3, 2, &plane).is_err());
        assert!(root.set_chunk_layer_alpha_plane(3, 1, &[0u8; 16]).is_err());
    }
    #[test]
    fn raw_layer_add_remove_roundtrip_root_and_split() {
        let mut root = root();
        root.textures = vec![
            "base.blp".to_string(),
            "second.blp".to_string(),
            "third.blp".to_string(),
        ];
        root.texture_flags = Some(MtxfChunk { flags: vec![0; 3] });
        let entries = vec![
            RawTextureLayer {
                texture_id: 0,
                flags: 0x80,
                effect_id: 1,
            },
            RawTextureLayer {
                texture_id: 1,
                flags: 0x40,
                effect_id: 2,
            },
            RawTextureLayer {
                texture_id: 2,
                flags: 0x20,
                effect_id: 3,
            },
        ];
        let planes = vec![vec![100u8; 4096], vec![200u8; 4096]];
        assert!(
            root.set_chunk_texture_layers_by_id(4, &entries, &planes)
                .expect("set root layers")
        );
        let chunk = &root.mcnk_chunks[4];
        let layers = chunk.layers.as_ref().expect("root layers");
        assert_eq!(layers.layers.len(), 3);
        assert_eq!(
            layers
                .layers
                .iter()
                .map(|layer| layer.texture_id)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(layers.layers[0].flags.value, 0x80);
        assert_eq!(layers.layers[1].flags.value, 0x140);
        assert_eq!(layers.layers[2].flags.value, 0x120);
        assert_eq!(layers.layers[1].offset_in_mcal, 0);
        assert_eq!(layers.layers[2].offset_in_mcal, 4096);
        assert_eq!(chunk.header.n_layers, 3);
        let decoded = crate::ChunkAlphaPlanes::for_chunk(chunk);
        assert!(decoded.planes[0].iter().all(|&value| value == 100));
        assert!(decoded.planes[1].iter().all(|&value| value == 200));

        let removed = vec![entries[0].clone(), entries[2].clone()];
        let removed_planes = std::slice::from_ref(&planes[1]);
        assert!(
            root.set_chunk_texture_layers_by_id(4, &removed, removed_planes)
                .expect("remove root blend layer")
        );
        let chunk = &root.mcnk_chunks[4];
        let layers = chunk.layers.as_ref().expect("root layers");
        assert_eq!(layers.layers.len(), 2);
        assert_eq!(layers.layers[1].texture_id, 2);
        assert_eq!(layers.layers[1].offset_in_mcal, 0);
        assert_eq!(chunk.header.n_layers, 2);
        let decoded = crate::ChunkAlphaPlanes::for_chunk(chunk);
        assert_eq!(decoded.planes.len(), 1);
        assert!(decoded.planes[0].iter().all(|&value| value == 200));

        assert!(
            root.set_chunk_texture_layers_by_id(4, &entries[..1], &[])
                .expect("collapse to base layer")
        );
        let chunk = &root.mcnk_chunks[4];
        assert_eq!(chunk.header.n_layers, 1);
        assert!(chunk.alpha.is_none());
        assert_eq!(chunk.layers.as_ref().expect("layers").layers.len(), 1);

        let mut tex = tex();
        tex.texture_file_data_ids = vec![10, 20, 30];
        tex.textures.clear();
        assert!(
            tex.set_chunk_texture_layers_by_id(6, &entries, &planes)
                .expect("set split layers")
        );
        let entry = &tex.mcnk_textures[6];
        let layers = entry.layers.as_ref().expect("split layers");
        assert_eq!(layers.layers.len(), 3);
        assert_eq!(
            layers
                .layers
                .iter()
                .map(|layer| layer.texture_id)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(entry.alpha_maps.as_ref().expect("alpha").data.len(), 8192);
        assert!(
            tex.set_chunk_texture_layers_by_id(6, &removed, removed_planes)
                .expect("remove split layer")
        );
        let entry = &tex.mcnk_textures[6];
        assert_eq!(entry.layers.as_ref().expect("layers").layers.len(), 2);
        assert_eq!(entry.alpha_maps.as_ref().expect("alpha").data.len(), 4096);
    }

    #[test]
    fn raw_layer_methods_reject_invalid_counts_ids_and_planes() {
        let mut root = root();
        root.textures = vec!["base.blp".to_string(), "second.blp".to_string()];
        let one = RawTextureLayer {
            texture_id: 0,
            flags: 0,
            effect_id: 0,
        };
        let too_many: Vec<RawTextureLayer> = (0..9).map(|_| one.clone()).collect();
        let empty_planes: Vec<Vec<u8>> = vec![Vec::new(); 8];
        assert!(
            root.set_chunk_texture_layers_by_id(2, &too_many, &empty_planes)
                .is_err()
        );
        assert!(root.set_chunk_texture_layers_by_id(2, &[], &[]).is_err());
        let two = vec![one.clone(), one.clone()];
        assert!(root.set_chunk_texture_layers_by_id(2, &two, &[]).is_err());
        assert!(
            root.set_chunk_texture_layers_by_id(2, &two, &[vec![0u8; 16]])
                .is_err()
        );
        let bad_id = vec![
            one.clone(),
            RawTextureLayer {
                texture_id: 9,
                flags: 0,
                effect_id: 0,
            },
        ];
        let plane = vec![0u8; 4096];
        assert!(
            root.set_chunk_texture_layers_by_id(2, &bad_id, std::slice::from_ref(&plane))
                .is_err()
        );
        let mut tex = tex();
        tex.texture_file_data_ids = vec![10];
        assert!(
            tex.set_chunk_texture_layers_by_id(7, &bad_id, std::slice::from_ref(&plane))
                .is_err()
        );
    }
    #[test]
    fn test_set_layers_by_id_supports_eight_layers() {
        let mut root = root();
        root.textures = (0..10).map(|i| format!("texture{i}.blp")).collect();
        let entries: Vec<RawTextureLayer> = (0..8)
            .map(|texture_id| RawTextureLayer {
                texture_id,
                flags: 0x100,
                effect_id: 0,
            })
            .collect();
        let planes: Vec<Vec<u8>> = (0..7)
            .map(|i| vec![u8::try_from(32 + i * 20).unwrap_or(255); 64 * 64])
            .collect();
        let big_alpha = root
            .set_chunk_texture_layers_by_id(4, &entries, &planes)
            .expect("8-layer edit succeeds");
        assert!(big_alpha);
        let layers = root.mcnk_chunks[4].layers.as_ref().expect("layers");
        assert_eq!(layers.layers.len(), 8);
        assert_eq!(root.mcnk_chunks[4].header.n_layers, 8);
        for index in 1..8 {
            assert_eq!(
                layers.layers[index].offset_in_mcal as usize,
                (index - 1) * 4096
            );
        }
        let too_many: Vec<RawTextureLayer> = (0..9)
            .map(|texture_id| RawTextureLayer {
                texture_id,
                flags: 0x100,
                effect_id: 0,
            })
            .collect();
        let too_many_planes = vec![vec![0u8; 64 * 64]; 8];
        assert!(
            root.set_chunk_texture_layers_by_id(4, &too_many, &too_many_planes)
                .is_err()
        );
    }
}
