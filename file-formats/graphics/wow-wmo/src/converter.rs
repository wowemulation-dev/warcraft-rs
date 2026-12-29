use crate::error::{Result, WmoError};
use crate::root_parser::{WmoRoot as ParsedWmoRoot, wmo_shader_texture_count};
use crate::version::{WmoFeature, WmoVersion};
use std::collections::BTreeMap;
use crate::wmo_group_types::{WmoGroup, WmoLiquid};
use crate::wmo_types::{WmoFlags, WmoHeader, WmoMaterial, WmoMaterialFlags, WmoRoot};
use tracing::{info, warn};

// Use WmoGroupFlags from wmo_group_types since that's where WmoGroupHeader uses it
use crate::wmo_group_types::WmoGroupFlags;

/// Converter for WMO files between different versions
pub struct WmoConverter;

impl Default for WmoConverter {
    fn default() -> Self {
        Self::new()
    }
}

impl WmoConverter {
    /// Create a new WMO converter
    pub fn new() -> Self {
        Self
    }

    /// Convert a WMO root file from its current version to a target version
    pub fn convert_root(&self, wmo: &mut WmoRoot, target_version: WmoVersion) -> Result<()> {
        if wmo.version == target_version {
            info!(
                "WMO is already at target version {}",
                target_version.to_raw()
            );
            return Ok(());
        }

        // Check if conversion is supported
        if target_version < WmoVersion::min_supported()
            || target_version > WmoVersion::max_supported()
        {
            return Err(WmoError::UnsupportedConversion {
                from: wmo.version.to_raw(),
                to: target_version.to_raw(),
            });
        }

        // Are we upgrading or downgrading?
        let is_upgrading = target_version > wmo.version;

        info!(
            "{} WMO from version {} to {}",
            if is_upgrading {
                "Upgrading"
            } else {
                "Downgrading"
            },
            wmo.version.to_raw(),
            target_version.to_raw()
        );

        // Update header flags based on version
        self.convert_header_flags(&mut wmo.header, wmo.version, target_version);

        // Update materials for version changes
        self.convert_materials(&mut wmo.materials, wmo.version, target_version)?;

        // Handle skybox changes
        if !target_version.supports_feature(WmoFeature::SkyboxReferences) && wmo.skybox.is_some() {
            warn!(
                "Target version {} does not support skyboxes, removing skybox",
                target_version.to_raw()
            );
            wmo.skybox = None;
            wmo.header.flags &= !WmoFlags::HAS_SKYBOX;
        }

        // Update version number
        wmo.version = target_version;

        Ok(())
    }

    /// Convert a WMO group file from its current version to a target version
    pub fn convert_group(
        &self,
        group: &mut WmoGroup,
        target_version: WmoVersion,
        current_version: WmoVersion,
    ) -> Result<()> {
        if current_version == target_version {
            info!(
                "WMO group is already at target version {}",
                target_version.to_raw()
            );
            return Ok(());
        }

        // Check if conversion is supported
        if target_version < WmoVersion::min_supported()
            || target_version > WmoVersion::max_supported()
        {
            return Err(WmoError::UnsupportedConversion {
                from: current_version.to_raw(),
                to: target_version.to_raw(),
            });
        }

        // Are we upgrading or downgrading?
        let is_upgrading = target_version > current_version;

        info!(
            "{} WMO group from version {} to {}",
            if is_upgrading {
                "Upgrading"
            } else {
                "Downgrading"
            },
            current_version.to_raw(),
            target_version.to_raw()
        );

        // Update group flags based on version
        self.convert_group_flags(&mut group.header.flags, current_version, target_version);

        // Handle liquid data changes if needed
        if let Some(ref mut liquid) = group.liquid {
            if target_version >= WmoVersion::Wod
                && !current_version.supports_feature(WmoFeature::LiquidV2)
            {
                // Upgrade to LiquidV2 format (more complex liquid data)
                self.upgrade_liquid_to_v2(liquid)?;
            } else if target_version < WmoVersion::Wod
                && current_version.supports_feature(WmoFeature::LiquidV2)
            {
                // Downgrade from LiquidV2 format (simplify liquid data)
                self.downgrade_liquid_from_v2(liquid)?;
            }
        }

        Ok(())
    }

    /// Convert header flags based on version changes
    fn convert_header_flags(
        &self,
        header: &mut WmoHeader,
        from_version: WmoVersion,
        to_version: WmoVersion,
    ) {
        // Example flag conversion logic
        if to_version >= WmoVersion::Wotlk
            && !from_version.supports_feature(WmoFeature::SkyboxReferences)
        {
            // Clear skybox flag if downgrading below WotLK
            header.flags &= !WmoFlags::HAS_SKYBOX;
        }

        // Note: Material flag conversion is handled in convert_materials method
    }

    /// Convert material definitions based on version changes
    fn convert_materials(
        &self,
        materials: &mut Vec<WmoMaterial>,
        from_version: WmoVersion,
        to_version: WmoVersion,
    ) -> Result<()> {
        // If downgrading to before MoP, ensure materials use old format
        if to_version < WmoVersion::Mop && from_version >= WmoVersion::Mop {
            for material in materials {
                // Clear flags not supported in older versions
                material.flags &=
                    !(WmoMaterialFlags::SHADOW_BATCH_1 | WmoMaterialFlags::SHADOW_BATCH_2);

                // Reset any extended material properties (would be fields beyond the basic format)
            }
        }

        // If upgrading to or beyond MoP, ensure extended material format
        if to_version >= WmoVersion::Mop && from_version < WmoVersion::Mop {
            // No special action needed, as writing will add the extended fields
        }

        Ok(())
    }

    /// Convert group flags based on version changes
    fn convert_group_flags(
        &self,
        flags: &mut WmoGroupFlags,
        _from_version: WmoVersion,
        to_version: WmoVersion,
    ) {
        // Example flag conversion logic
        if to_version < WmoVersion::Cataclysm {
            // Clear flags not supported in older versions
            *flags &= !(WmoGroupFlags::HAS_MORE_MOTION_TYPES
                | WmoGroupFlags::USE_SCENE_GRAPH
                | WmoGroupFlags::EXTERIOR_BSP);
        }

        if to_version < WmoVersion::Legion {
            // Clear flags not supported in older versions
            *flags &= !WmoGroupFlags::MOUNT_ALLOWED;
        }
    }

    /// Upgrade liquid data from old format to new LiquidV2 format (WoD+)
    fn upgrade_liquid_to_v2(&self, liquid: &mut WmoLiquid) -> Result<()> {
        // In real implementation, this would convert old liquid data format to new one
        // For our example, we'll just update the flags
        liquid.flags |= 0x2; // Set the V2 format flag

        Ok(())
    }

    /// Downgrade liquid data from LiquidV2 format to old format (pre-WoD)
    fn downgrade_liquid_from_v2(&self, liquid: &mut WmoLiquid) -> Result<()> {
        // In real implementation, this would simplify liquid data to older format
        // For our example, we'll just update the flags
        liquid.flags &= !0x2; // Clear the V2 format flag

        Ok(())
    }
}

/// FileDataID tables required to emit the native 1.60.1 Forever WMO root
/// layout.
///
/// Legacy roots store texture and doodad references as byte offsets into
/// `MOTX`/`MODN`; native Forever roots store group FileDataIDs in `GFID`,
/// material texture FileDataIDs in `MOMT`, and doodad FileDataIDs in `MODI`
/// while omitting the legacy string chunks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WmoForeverTables {
    /// Group file FileDataIDs in group-index order (`GFID`).
    pub group_file_ids: Vec<u32>,
    /// Texture filename to FileDataID (`MOMT` texture fields / `MOTX` names).
    pub texture_file_ids: BTreeMap<String, u32>,
    /// Doodad model filename to FileDataID (`MODN` names / `MODI` slots).
    pub doodad_file_ids: BTreeMap<String, u32>,
}

impl WmoForeverTables {
    /// Normalize a WMO resource path for case/separator-insensitive lookup.
    #[must_use]
    pub fn normalize_name(name: &str) -> String {
        name.trim().replace('/', "\\").to_ascii_uppercase()
    }

    /// Insert one texture filename mapping.
    ///
    /// # Errors
    ///
    /// Returns an error when the FileDataID is zero.
    pub fn insert_texture(&mut self, name: &str, file_data_id: u32) -> Result<()> {
        if file_data_id == 0 {
            return Err(WmoError::ValidationError(
                "WMO Forever texture FileDataID must be non-zero".to_string(),
            ));
        }
        self.texture_file_ids
            .insert(Self::normalize_name(name), file_data_id);
        Ok(())
    }

    /// Insert one doodad filename mapping.
    ///
    /// # Errors
    ///
    /// Returns an error when the FileDataID is zero.
    pub fn insert_doodad(&mut self, name: &str, file_data_id: u32) -> Result<()> {
        if file_data_id == 0 {
            return Err(WmoError::ValidationError(
                "WMO Forever doodad FileDataID must be non-zero".to_string(),
            ));
        }
        self.doodad_file_ids
            .insert(Self::normalize_name(name), file_data_id);
        Ok(())
    }

    fn texture_id(&self, name: &str) -> Option<u32> {
        let normalized = Self::normalize_name(name);
        self.texture_file_ids.get(&normalized).copied().or_else(|| {
            self.texture_file_ids
                .iter()
                .find(|(key, _)| Self::normalize_name(key) == normalized)
                .map(|(_, value)| *value)
        })
    }

    fn doodad_id(&self, name: &str) -> Option<u32> {
        let normalized = Self::normalize_name(name);
        self.doodad_file_ids.get(&normalized).copied().or_else(|| {
            self.doodad_file_ids
                .iter()
                .find(|(key, _)| Self::normalize_name(key) == normalized)
                .map(|(_, value)| *value)
        })
    }
}

impl ParsedWmoRoot {
    /// Convert a legacy `MOTX`/`MODN` root into the native 1.60.1 Forever
    /// FileDataID layout using caller-supplied tables.
    ///
    /// The conversion removes `MOTX` and `MODN`, rewrites `MOMT` texture
    /// fields to FileDataIDs, rewrites `MODD` name indices to `MODI` slots,
    /// writes `GFID`/`MODI`, updates `MOHD.n_doodad_names` to the nonzero
    /// `MODI` count, and keeps non-reference chunks unchanged.
    ///
    /// # Errors
    ///
    /// Returns an error for missing/short group IDs, unmapped used textures
    /// or doodads, invalid name offsets, or non-legacy roots.
    #[allow(clippy::too_many_lines)]
    pub fn configure_forever_file_data_ids(&mut self, tables: &WmoForeverTables) -> Result<()> {
        let group_count = if self.group_info.is_empty() {
            self.n_groups as usize
        } else {
            self.group_info.len()
        };
        if tables.group_file_ids.len() != group_count {
            return Err(WmoError::ValidationError(format!(
                "WMO GFID table has {} entries but root has {group_count} groups",
                tables.group_file_ids.len()
            )));
        }
        if tables.group_file_ids.contains(&0) {
            return Err(WmoError::ValidationError(
                "WMO GFID table contains a zero FileDataID".to_string(),
            ));
        }

        let has_legacy_textures = self.raw_string_chunks.motx.is_some()
            || !self.textures.is_empty()
            || !self.texture_offset_index_map.is_empty();
        let has_legacy_doodads = self.raw_string_chunks.modn.is_some()
            || !self.doodad_names.is_empty()
            || !self.doodad_name_offsets.is_empty();
        if !has_legacy_textures && !has_legacy_doodads {
            return Err(WmoError::ValidationError(
                "WMO root is already FileDataID-backed; native conversion requires legacy MOTX/MODN chunks"
                    .to_string(),
            ));
        }

        if has_legacy_textures {
            for (material_index, material) in self.materials.iter_mut().enumerate() {
                let layer_count = wmo_shader_texture_count(material.shader);
                let resolve = |offset: u32, field: &str| -> Result<u32> {
                    if offset == 0xFFFF_FFFF
                        || (offset == 0 && !self.texture_offset_index_map.contains_key(&0))
                    {
                        return Ok(0);
                    }
                    let Some(&texture_index) = self.texture_offset_index_map.get(&offset) else {
                        return Err(WmoError::ValidationError(format!(
                            "WMO material[{material_index}].{field} offset {offset} does not point into MOTX"
                        )));
                    };
                    let Some(name) = self.textures.get(texture_index as usize) else {
                        return Err(WmoError::ValidationError(format!(
                            "WMO material[{material_index}].{field} texture index {texture_index} out of range"
                        )));
                    };
                    tables.texture_id(name).ok_or_else(|| {
                        WmoError::ValidationError(format!(
                            "missing WMO Forever texture FileDataID for '{name}' (material[{material_index}].{field})"
                        ))
                    })
                };
                let old_references = material.texture_references();
                let slot_fields = [
                    "texture_1",
                    "texture_2",
                    "texture_3",
                    "texture_4",
                    "texture_5",
                    "texture_6",
                    "texture_7",
                    "texture_8",
                    "texture_9",
                ];
                // Resolve every legacy reference before overwriting any field:
                // slots 3..9 share storage with color_2, flags_2, and runtime_data.
                let mut resolved = old_references;
                for (slot, old_reference) in old_references.iter().copied().enumerate() {
                    if slot == 0 || slot < layer_count {
                        resolved[slot] = resolve(old_reference, slot_fields[slot])?;
                    }
                }
                for (slot, value) in resolved.into_iter().enumerate() {
                    let unused_legacy =
                        (slot == 1 && layer_count < 2) || (slot == 2 && layer_count < 3);
                    if slot == 0 || slot < layer_count {
                        material.set_texture_reference(slot, value);
                    } else if unused_legacy {
                        material.set_texture_reference(slot, 0);
                    }
                }
            }
            self.textures.clear();
            self.texture_offsets.clear();
            self.texture_offset_index_map.clear();
            self.raw_string_chunks.motx = None;
            self.present_chunks.retain(|chunk| chunk != "MOTX");
        }

        if has_legacy_doodads {
            if self.doodad_names.len() != self.doodad_name_offsets.len() {
                return Err(WmoError::ValidationError(format!(
                    "WMO MODN has {} names but {} offsets",
                    self.doodad_names.len(),
                    self.doodad_name_offsets.len()
                )));
            }
            if self.doodad_names.len() > 0x00FF_FFFF {
                return Err(WmoError::ValidationError(
                    "WMO doodad name count exceeds the 24-bit MODD name index".to_string(),
                ));
            }
            let mut doodad_ids = Vec::with_capacity(self.doodad_names.len());
            for name in &self.doodad_names {
                let file_data_id = tables.doodad_id(name).ok_or_else(|| {
                    WmoError::ValidationError(format!(
                        "missing WMO Forever doodad FileDataID for '{name}'"
                    ))
                })?;
                doodad_ids.push(file_data_id);
            }
            let offsets = self.doodad_name_offsets.clone();
            for definition in &mut self.doodad_defs {
                let name_index = definition.name_index();
                if name_index == 0x00FF_FFFF {
                    continue;
                }
                let Some(slot) = offsets.iter().position(|&offset| offset == name_index) else {
                    return Err(WmoError::ValidationError(format!(
                        "WMO MODD name offset {name_index} does not point into MODN"
                    )));
                };
                let flags = definition.name_index_and_flags & 0xFF00_0000;
                definition.name_index_and_flags = flags
                    | u32::try_from(slot).map_err(|_| {
                        WmoError::ValidationError("WMO MODI slot overflow".to_string())
                    })?;
            }
            self.doodad_ids = doodad_ids;
            self.doodad_names.clear();
            self.doodad_name_offsets.clear();
            self.raw_string_chunks.modn = None;
            self.present_chunks.retain(|chunk| chunk != "MODN");
            self.n_doodad_names = u32::try_from(
                self.doodad_ids.iter().filter(|&&id| id != 0).count(),
            )
            .map_err(|_| WmoError::ValidationError("WMO doodad count overflow".to_string()))?;
        } else if self.doodad_ids.is_empty() && !self.doodad_defs.is_empty() {
            return Err(WmoError::ValidationError(
                "WMO root has MODD definitions but neither MODN nor MODI references".to_string(),
            ));
        }

        self.group_file_ids = tables.group_file_ids.clone();
        if !self.present_chunks.iter().any(|chunk| chunk == "GFID") {
            self.present_chunks.push("GFID".to_string());
        }
        if (!self.doodad_ids.is_empty() || !self.doodad_defs.is_empty())
            && !self.present_chunks.iter().any(|chunk| chunk == "MODI")
        {
            self.present_chunks.push("MODI".to_string());
        }
        self.version = WmoVersion::Forever.to_raw();
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::api::{ParsedWmo, parse_wmo};
    use crate::parsed_writer::write_root;
    use crate::validator::WmoValidator;
    use std::io::Cursor;

    fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]) {
        let mut magic = *id;
        magic.reverse();
        out.extend_from_slice(&magic);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    }

    fn legacy_root_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        push_chunk(&mut bytes, b"MVER", &17u32.to_le_bytes());
        let mut mohd = vec![0u8; 64];
        mohd[0..4].copy_from_slice(&1u32.to_le_bytes()); // materials
        mohd[4..8].copy_from_slice(&1u32.to_le_bytes()); // groups
        mohd[16..20].copy_from_slice(&1u32.to_le_bytes()); // doodad names
        mohd[20..24].copy_from_slice(&1u32.to_le_bytes()); // doodad defs
        mohd[24..28].copy_from_slice(&1u32.to_le_bytes()); // doodad sets
        push_chunk(&mut bytes, b"MOHD", &mohd);
        let mut motx = b"TEX\\A.BLP\0".to_vec();
        while motx.len() % 4 != 0 {
            motx.push(0);
        }
        push_chunk(&mut bytes, b"MOTX", &motx);
        let mut momt = vec![0u8; 64];
        momt[12..16].copy_from_slice(&0u32.to_le_bytes()); // texture_1 offset 0
        momt[24..28].copy_from_slice(&48u32.to_le_bytes()); // unused texture_2
        push_chunk(&mut bytes, b"MOMT", &momt);
        push_chunk(&mut bytes, b"MOGI", &[0u8; 32]);
        let mut modn = b"A.MDX\0".to_vec();
        while modn.len() % 4 != 0 {
            modn.push(0);
        }
        push_chunk(&mut bytes, b"MODN", &modn);
        let mut modd = vec![0u8; 40];
        modd[0..4].copy_from_slice(&0u32.to_le_bytes());
        modd[24..28].copy_from_slice(&1.0f32.to_le_bytes());
        push_chunk(&mut bytes, b"MODD", &modd);
        let mut mods = vec![0u8; 32];
        mods[20..24].copy_from_slice(&0u32.to_le_bytes());
        mods[24..28].copy_from_slice(&1u32.to_le_bytes());
        push_chunk(&mut bytes, b"MODS", &mods);
        bytes
    }

    #[test]
    fn native_forever_conversion_rewrites_texture_and_doodad_tables() {
        let bytes = legacy_root_bytes();
        let ParsedWmo::Root(mut root) = parse_wmo(&mut Cursor::new(&bytes)).expect("parse root")
        else {
            panic!("expected root");
        };
        assert_eq!(root.materials[0].texture_1, 0);
        assert_eq!(root.doodad_defs[0].name_index(), 0);
        let mut tables = WmoForeverTables {
            group_file_ids: vec![100],
            ..WmoForeverTables::default()
        };
        tables
            .insert_texture("tex/a.blp", 200)
            .expect("texture table");
        tables.insert_doodad("a.mdx", 300).expect("doodad table");
        root.configure_forever_file_data_ids(&tables)
            .expect("native conversion");
        assert_eq!(root.group_file_ids, vec![100]);
        assert_eq!(root.materials[0].texture_1, 200);
        assert_eq!(root.materials[0].texture_2, 0);
        assert_eq!(root.doodad_ids, vec![300]);
        assert_eq!(root.doodad_defs[0].name_index(), 0);
        assert_eq!(root.n_doodad_names, 1);
        assert!(root.textures.is_empty());
        assert!(root.doodad_names.is_empty());
        assert!(!root.present_chunks.iter().any(|chunk| chunk == "MOTX"));
        assert!(!root.present_chunks.iter().any(|chunk| chunk == "MODN"));
        assert!(root.present_chunks.iter().any(|chunk| chunk == "GFID"));
        assert!(root.present_chunks.iter().any(|chunk| chunk == "MODI"));

        let mut out = Cursor::new(Vec::new());
        write_root(&mut out, &root).expect("write native root");
        let written = out.into_inner();
        assert!(
            written
                .windows(4)
                .any(|window| window == b"IDOM" || window == b"MODI")
        );
        let ParsedWmo::Root(reparsed) =
            parse_wmo(&mut Cursor::new(&written)).expect("reparse native root")
        else {
            panic!("expected root");
        };
        assert_eq!(reparsed.group_file_ids, vec![100]);
        assert_eq!(reparsed.doodad_ids, vec![300]);
        assert_eq!(reparsed.materials[0].texture_1, 200);
        assert!(reparsed.uses_texture_file_data_ids());
        assert!(reparsed.uses_doodad_file_data_ids());
        assert_eq!(reparsed.resolve_doodad_file_id(0), Some(300));
        assert!(
            WmoValidator::new()
                .validate_parsed_root(&reparsed)
                .expect("validate")
                .errors
                .is_empty()
        );
        assert!(
            root.configure_forever_file_data_ids(&tables).is_err(),
            "native root must reject repeated legacy conversion"
        );
    }

    #[test]
    fn native_forever_conversion_rejects_missing_tables() {
        let bytes = legacy_root_bytes();
        let ParsedWmo::Root(mut root) = parse_wmo(&mut Cursor::new(&bytes)).expect("parse root")
        else {
            panic!("expected root");
        };
        let mut tables = WmoForeverTables {
            group_file_ids: vec![100],
            ..WmoForeverTables::default()
        };
        assert!(root.configure_forever_file_data_ids(&tables).is_err());
        tables.insert_texture("TEX\\A.BLP", 200).expect("texture");
        assert!(root.configure_forever_file_data_ids(&tables).is_err());
        tables.insert_doodad("A.MDX", 300).expect("doodad");
        tables.group_file_ids.clear();
        assert!(root.configure_forever_file_data_ids(&tables).is_err());
    }
}
