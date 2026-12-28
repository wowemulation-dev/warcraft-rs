//! BuiltAdt structure representing validated ADT ready for serialization.

use std::fs::File;
use std::io::{BufWriter, Cursor, Write};
use std::path::Path;

use crate::api::{McnkChunkObject, McnkChunkTexture, Obj0Adt, RootAdt, Tex0Adt};
use crate::chunks::mh2o::Mh2oChunk;
use crate::chunks::mcnk::{McrdChunk, McrfChunk, McrwChunk};
use crate::chunks::{
    MhdrChunk, DoodadPlacement, MampChunk, MbbbChunk, MbmhChunk, MbmiChunk, MbnvChunk, McnkChunk,
    MfboChunk, MtxfChunk, MtxpChunk, WmoPlacement,
};
use crate::chunk_id::ChunkId;
use crate::error::Result;
use crate::version::AdtVersion;

use super::serializer;

/// Validated ADT structure ready for serialization.
///
/// This structure is returned by `AdtBuilder::build()` after all validation
/// passes. It contains all data necessary to serialize a valid ADT file.
///
/// # Guarantees
///
/// - All required chunks present (textures, MCNK)
/// - MCNK count ≤ 256
/// - All placement references valid
/// - Version-chunk compatibility verified
///
/// # Examples
///
/// ```no_run
/// use wow_adt::builder::AdtBuilder;
/// use wow_adt::AdtVersion;
///
/// # fn example() -> Result<(), Box<dyn std::error::Error>> {
/// let adt = AdtBuilder::new()
///     .with_version(AdtVersion::WotLK)
///     .add_texture("terrain/grass.blp")
///     .build()?;
///
/// // Serialize to file
/// adt.write_to_file("world/maps/custom/custom_32_32.adt")?;
///
/// // Or get bytes
/// let bytes = adt.to_bytes()?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct BuiltAdt {
    /// Detected ADT version
    version: AdtVersion,

    /// Texture filenames (MTEX chunk)
    textures: Vec<String>,

    /// Modern texture FileDataIDs (MDID chunk in `_tex0.adt`)
    texture_file_data_ids: Vec<u32>,

    /// Height-texture FileDataIDs (MHID chunk in `_tex0.adt`)
    height_file_data_ids: Vec<u32>,

    /// Emit the native 1.60.1 `_tex0.adt` layout (MAMP/MDID/MHID only,
    /// no MTEX/MTXF fallback chunks).
    native_forever_tex0: bool,

    /// M2 model filenames (MMDX chunk)
    models: Vec<String>,

    /// WMO filenames (MWMO chunk)
    wmos: Vec<String>,

    /// M2 model placements (MDDF chunk)
    doodad_placements: Vec<DoodadPlacement>,

    /// WMO placements (MODF chunk)
    wmo_placements: Vec<WmoPlacement>,

    /// Terrain chunks (MCNK chunks)
    mcnk_chunks: Vec<McnkChunk>,

    /// Flight boundaries (MFBO chunk, TBC+)
    flight_bounds: Option<MfboChunk>,

    /// Water data (MH2O chunk, WotLK+)
    water_data: Option<Mh2oChunk>,

    /// Texture flags (MTXF chunk, WotLK+)
    texture_flags: Option<MtxfChunk>,

    /// Texture amplifier (MAMP chunk, Cataclysm+)
    texture_amplifier: Option<MampChunk>,

    /// Texture parameters (MTXP chunk, MoP+)
    texture_params: Option<MtxpChunk>,

    /// Blend mesh headers (MBMH chunk, MoP+)
    blend_mesh_headers: Option<MbmhChunk>,

    /// Blend mesh bounding boxes (MBBB chunk, MoP+)
    blend_mesh_bounds: Option<MbbbChunk>,

    /// Blend mesh vertices (MBNV chunk, MoP+)
    blend_mesh_vertices: Option<MbnvChunk>,

    /// Blend mesh indices (MBMI chunk, MoP+)
    blend_mesh_indices: Option<MbmiChunk>,

    /// Serialize as a Cataclysm+ split root (no MCIN/MTEX/object chunks).
    split_root: bool,

    /// Whether an MTXF chunk should be emitted (including an empty default).
    emit_mtxf: bool,

    /// Preserve historical parsed MCNK header layout/presence fields on
    /// same-version rewrites instead of canonicalizing them.
    preserve_mcnk_layout: bool,

    /// Unknown top-level chunks preserved verbatim.
    extra_chunks: Vec<(ChunkId, Vec<u8>)>,

    /// Original top-level chunk order.
    chunk_order: Vec<ChunkId>,

    /// Original MHDR flags/reserved fields on same-version rewrites.
    original_mhdr: Option<MhdrChunk>,
}

impl BuiltAdt {
    /// Create new BuiltAdt from validated components.
    ///
    /// This is an internal constructor used by `AdtBuilder::build()`.
    /// External code should use `AdtBuilder` instead.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        version: AdtVersion,
        textures: Vec<String>,
        models: Vec<String>,
        wmos: Vec<String>,
        doodad_placements: Vec<DoodadPlacement>,
        wmo_placements: Vec<WmoPlacement>,
        mcnk_chunks: Vec<McnkChunk>,
        flight_bounds: Option<MfboChunk>,
        water_data: Option<Mh2oChunk>,
        texture_flags: Option<MtxfChunk>,
        texture_amplifier: Option<MampChunk>,
        texture_params: Option<MtxpChunk>,
        blend_mesh_headers: Option<MbmhChunk>,
        blend_mesh_bounds: Option<MbbbChunk>,
        blend_mesh_vertices: Option<MbnvChunk>,
        blend_mesh_indices: Option<MbmiChunk>,
        split_root: bool,
        emit_mtxf: bool,
        preserve_mcnk_layout: bool,
        extra_chunks: Vec<(ChunkId, Vec<u8>)>,
        chunk_order: Vec<ChunkId>,
        original_mhdr: Option<MhdrChunk>,
    ) -> Self {
        Self {
            version,
            textures,
            texture_file_data_ids: Vec::new(),
            height_file_data_ids: Vec::new(),
            native_forever_tex0: false,
            models,
            wmos,
            doodad_placements,
            wmo_placements,
            mcnk_chunks,
            flight_bounds,
            water_data,
            texture_flags,
            texture_amplifier,
            texture_params,
            blend_mesh_headers,
            blend_mesh_bounds,
            blend_mesh_vertices,
            blend_mesh_indices,
            split_root,
            emit_mtxf,
            preserve_mcnk_layout,
            extra_chunks,
            chunk_order,
            original_mhdr,
        }
    }

    /// Create a BuiltAdt from a parsed RootAdt with optional version conversion.
    ///
    /// This method allows converting an existing ADT to a different version or
    /// preparing it for re-serialization. The conversion handles version-specific
    /// chunks appropriately:
    ///
    /// - **Upgrading**: Adds empty version-specific chunks as needed
    /// - **Downgrading**: Removes chunks not supported in target version
    ///
    /// # Arguments
    ///
    /// * `root` - Parsed RootAdt to convert
    /// * `target_version` - Target ADT version (or None to keep original)
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::{parse_adt, ParsedAdt, AdtVersion};
    /// use wow_adt::builder::BuiltAdt;
    /// use std::fs::File;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let mut file = File::open("input.adt")?;
    /// let parsed = parse_adt(&mut file)?;
    ///
    /// if let ParsedAdt::Root(root) = parsed {
    ///     let converted = BuiltAdt::from_root_adt(*root, Some(AdtVersion::WotLK));
    ///     converted.write_to_file("output.adt")?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    #[must_use]
    pub fn from_root_adt(root: RootAdt, target_version: Option<AdtVersion>) -> Self {
        let source_version = root.version;
        let version = target_version.unwrap_or(root.version);
        let split_root = version >= AdtVersion::Cataclysm;

        // Convert per-chunk object references between the monolithic MCRF form
        // and the Cataclysm+ MCRD/MCRW form.
        let mcnk_chunks: Vec<McnkChunk> = root
            .mcnk_chunks
            .into_iter()
            .map(|mut mcnk| {
                if version >= AdtVersion::Cataclysm {
                    if let Some(refs) = mcnk.refs.take() {
                        let doodad_count = mcnk.header.n_doodad_refs as usize;
                        let doodads = refs.doodad_refs(doodad_count).to_vec();
                        let wmos = refs.wmo_refs(doodad_count).to_vec();
                        if !doodads.is_empty() {
                            mcnk.doodad_refs = Some(McrdChunk {
                                doodad_refs: doodads,
                            });
                        }
                        if !wmos.is_empty() {
                            mcnk.wmo_refs = Some(McrwChunk { wmo_refs: wmos });
                        }
                    }
                } else {
                    let mut references = Vec::new();
                    let mut doodad_count = mcnk.header.n_doodad_refs;
                    if let Some(mcrd) = mcnk.doodad_refs.take() {
                        doodad_count = mcrd.doodad_refs.len() as u32;
                        references.extend(mcrd.doodad_refs);
                    }
                    let mut wmo_count = mcnk.header.n_map_obj_refs;
                    if let Some(mcrw) = mcnk.wmo_refs.take() {
                        wmo_count = mcrw.wmo_refs.len() as u32;
                        references.extend(mcrw.wmo_refs);
                    }
                    if !references.is_empty() {
                        mcnk.refs = Some(McrfChunk { references });
                    }
                    mcnk.header.n_doodad_refs = doodad_count;
                    mcnk.header.n_map_obj_refs = wmo_count;
                }
                mcnk
            })
            .collect();

        // Handle version-specific chunks based on target version
        let flight_bounds = if version >= AdtVersion::TBC {
            if root.flight_bounds.is_some() {
                root.flight_bounds
            } else if source_version < AdtVersion::TBC {
                // Upgrading from pre-TBC: synthesize the required MFBO chunk.
                Some(MfboChunk {
                    max_plane: [0; 9],
                    min_plane: [0; 9],
                })
            } else {
                // Preserve absence for files that already support TBC+ and
                // legitimately omit MFBO (seen in split Cataclysm roots).
                None
            }
        } else {
            None // Remove for pre-TBC
        };

        let water_data = if version >= AdtVersion::WotLK {
            root.water_data
        } else {
            None // Remove for pre-WotLK
        };

        let texture_flags = if version >= AdtVersion::WotLK {
            root.texture_flags
        } else {
            None // Remove for pre-WotLK
        };
        // Pre-WotLK -> WotLK+ conversions need an MTXF marker for version
        // detection; same/post-WotLK rebuilds preserve absence when the source
        // had no MTXF chunk.
        let emit_mtxf = version >= AdtVersion::WotLK
            && (texture_flags.is_some() || source_version < AdtVersion::WotLK);

        let texture_amplifier = if version >= AdtVersion::Cataclysm {
            root.texture_amplifier
        } else {
            None // Remove for pre-Cataclysm
        };

        let texture_params = if version >= AdtVersion::MoP {
            root.texture_params
        } else {
            None // Remove for pre-MoP
        };

        // Blend mesh data is MoP+
        let blend_mesh_headers = if version >= AdtVersion::MoP {
            root.blend_mesh_headers
        } else {
            None
        };

        let blend_mesh_bounds = if version >= AdtVersion::MoP {
            root.blend_mesh_bounds
        } else {
            None
        };

        let blend_mesh_vertices = if version >= AdtVersion::MoP {
            root.blend_mesh_vertices
        } else {
            None
        };

        let blend_mesh_indices = if version >= AdtVersion::MoP {
            root.blend_mesh_indices
        } else {
            None
        };

        Self {
            version,
            textures: root.textures,
            texture_file_data_ids: Vec::new(),
            height_file_data_ids: Vec::new(),
            native_forever_tex0: false,
            models: root.models,
            wmos: root.wmos,
            doodad_placements: root.doodad_placements,
            wmo_placements: root.wmo_placements,
            mcnk_chunks,
            flight_bounds,
            water_data,
            texture_flags,
            texture_amplifier,
            texture_params,
            blend_mesh_headers,
            blend_mesh_bounds,
            blend_mesh_vertices,
            blend_mesh_indices,
            split_root,
            emit_mtxf,
            preserve_mcnk_layout: source_version == version,
            extra_chunks: root.extra_chunks,
            chunk_order: root.chunk_order,
            original_mhdr: (source_version == version).then_some(root.mhdr),
        }
    }

    /// Create a canonical `BuiltAdt` from a newly constructed `RootAdt`.
    ///
    /// Unlike [`Self::from_root_adt`], this clears parsed-layout preservation
    /// state so offsets and header fields are regenerated canonically by the
    /// serializer.
    #[must_use]
    pub fn from_new_root_adt(root: RootAdt, version: AdtVersion) -> Self {
        let mut built = Self::from_root_adt(root, Some(version));
        built.preserve_mcnk_layout = false;
        built.original_mhdr = None;
        built.extra_chunks.clear();
        built.chunk_order.clear();
        built
    }

    /// Whether this ADT is serialized as a Cataclysm+ split root file.
    #[must_use]
    pub fn is_split_root(&self) -> bool {
        self.split_root
    }

    /// Get ADT version.
    #[must_use]
    pub fn version(&self) -> AdtVersion {
        self.version
    }

    /// Get textures.
    #[must_use]
    pub fn textures(&self) -> &[String] {
        &self.textures
    }

    /// Configure forever texture FileDataID tables for the `_tex0.adt` output.
    ///
    /// `texture_file_data_ids` maps one non-zero FileDataID per MTEX texture
    /// slot and is serialized as the `MDID` chunk. `height_file_data_ids` maps
    /// one FileDataID per texture slot (zero means absent) and is serialized
    /// as `MHID` when non-empty.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported target versions, zero texture
    /// FileDataIDs, or table lengths that do not match the texture list.
    pub fn set_texture_file_data_ids(
        &mut self,
        texture_file_data_ids: Vec<u32>,
        height_file_data_ids: Vec<u32>,
    ) -> Result<()> {
        if self.version < AdtVersion::Cataclysm {
            return Err(crate::error::AdtError::ValidationFailed(format!(
                "texture FileDataIDs require a split target version, got {:?}",
                self.version
            )));
        }
        if texture_file_data_ids.is_empty() || texture_file_data_ids.len() != self.textures.len() {
            return Err(crate::error::AdtError::ValidationFailed(format!(
                "MDID count {} does not match texture count {}",
                texture_file_data_ids.len(),
                self.textures.len()
            )));
        }
        if texture_file_data_ids.contains(&0) {
            return Err(crate::error::AdtError::ValidationFailed(
                "MDID entries must be non-zero texture FileDataIDs".to_string(),
            ));
        }
        if !height_file_data_ids.is_empty() && height_file_data_ids.len() != self.textures.len() {
            return Err(crate::error::AdtError::ValidationFailed(format!(
                "MHID count {} does not match texture count {}",
                height_file_data_ids.len(),
                self.textures.len()
            )));
        }
        self.texture_file_data_ids = texture_file_data_ids;
        self.height_file_data_ids = height_file_data_ids;
        Ok(())
    }

    /// Get configured texture FileDataIDs (`MDID`).
    #[must_use]
    pub fn texture_file_data_ids(&self) -> &[u32] {
        &self.texture_file_data_ids
    }

    /// Get configured height-texture FileDataIDs (`MHID`).
    #[must_use]
    pub fn height_file_data_ids(&self) -> &[u32] {
        &self.height_file_data_ids
    }

    /// Emit the native 1.60.1 `_tex0.adt` chunk shape.
    ///
    /// When enabled, `_tex0.adt` carries `MAMP` (default 0), `MDID`, and
    /// `MHID` without the legacy `MTEX`/`MTXF` fallback chunks. Requires
    /// the Forever target and configured texture FileDataIDs.
    ///
    /// # Errors
    ///
    /// Returns an error when the target is not Forever or no MDID table
    /// has been configured.
    pub fn set_native_forever_texture_layout(&mut self, enabled: bool) -> Result<()> {
        if enabled {
            if self.version != AdtVersion::Forever {
                return Err(crate::error::AdtError::ValidationFailed(format!(
                    "native forever texture layout requires Forever target, got {:?}",
                    self.version
                )));
            }
            if self.texture_file_data_ids.is_empty() {
                return Err(crate::error::AdtError::ValidationFailed(
                    "native forever texture layout requires texture FileDataIDs".to_string(),
                ));
            }
            if self.texture_amplifier.is_none() {
                self.texture_amplifier = Some(crate::chunks::MampChunk { amplifier: 0 });
            }
        }
        self.native_forever_tex0 = enabled;
        Ok(())
    }

    /// Get models.
    #[must_use]
    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// Get WMOs.
    #[must_use]
    pub fn wmos(&self) -> &[String] {
        &self.wmos
    }

    /// Get doodad placements.
    #[must_use]
    pub fn doodad_placements(&self) -> &[DoodadPlacement] {
        &self.doodad_placements
    }

    /// Get WMO placements.
    #[must_use]
    pub fn wmo_placements(&self) -> &[WmoPlacement] {
        &self.wmo_placements
    }

    /// Get MCNK chunks.
    #[must_use]
    pub fn mcnk_chunks(&self) -> &[McnkChunk] {
        &self.mcnk_chunks
    }

    /// Get flight bounds (if present).
    #[must_use]
    pub fn flight_bounds(&self) -> Option<&MfboChunk> {
        self.flight_bounds.as_ref()
    }

    /// Get water data (if present).
    #[must_use]
    pub fn water_data(&self) -> Option<&Mh2oChunk> {
        self.water_data.as_ref()
    }

    /// Get texture flags (if present).
    #[must_use]
    pub fn texture_flags(&self) -> Option<&MtxfChunk> {
        self.texture_flags.as_ref()
    }

    /// Whether MTXF should be serialized for this ADT.
    #[must_use]
    pub(crate) fn emit_mtxf(&self) -> bool {
        self.emit_mtxf
    }

    pub(crate) fn preserve_mcnk_layout(&self) -> bool {
        self.preserve_mcnk_layout
    }

    pub(crate) fn extra_chunks(&self) -> &[(ChunkId, Vec<u8>)] {
        &self.extra_chunks
    }

    pub(crate) fn chunk_order(&self) -> &[ChunkId] {
        &self.chunk_order
    }

    pub(crate) fn original_mhdr(&self) -> Option<&MhdrChunk> {
        self.original_mhdr.as_ref()
    }

    /// Get texture amplifier (if present).
    #[must_use]
    pub fn texture_amplifier(&self) -> Option<&MampChunk> {
        self.texture_amplifier.as_ref()
    }

    /// Get texture parameters (if present).
    #[must_use]
    pub fn texture_params(&self) -> Option<&MtxpChunk> {
        self.texture_params.as_ref()
    }

    /// Get blend mesh headers (if present).
    #[must_use]
    pub fn blend_mesh_headers(&self) -> Option<&MbmhChunk> {
        self.blend_mesh_headers.as_ref()
    }

    /// Get blend mesh bounding boxes (if present).
    #[must_use]
    pub fn blend_mesh_bounds(&self) -> Option<&MbbbChunk> {
        self.blend_mesh_bounds.as_ref()
    }

    /// Get blend mesh vertices (if present).
    #[must_use]
    pub fn blend_mesh_vertices(&self) -> Option<&MbnvChunk> {
        self.blend_mesh_vertices.as_ref()
    }

    /// Get blend mesh indices (if present).
    #[must_use]
    pub fn blend_mesh_indices(&self) -> Option<&MbmiChunk> {
        self.blend_mesh_indices.as_ref()
    }

    /// Serialize ADT to file.
    ///
    /// This method will:
    /// 1. Write all chunks in proper order
    /// 2. Calculate MHDR and MCIN offsets
    /// 3. Update offset tables
    ///
    /// # Chunk Order
    ///
    /// ```text
    /// MVER
    /// MHDR
    /// MCIN
    /// MTEX
    /// MMDX
    /// MMID
    /// MWMO
    /// MWID
    /// MDDF
    /// MODF
    /// MFBO (if present)
    /// MH2O (if present)
    /// MAMP (if present)
    /// MTXP (if present)
    /// MCNK[0..N]
    /// ```
    ///
    /// # Errors
    ///
    /// Returns `AdtError::Io` if file I/O fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::builder::AdtBuilder;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let adt = AdtBuilder::new()
    ///     .add_texture("terrain/grass.blp")
    ///     .build()?;
    ///
    /// adt.write_to_file("world/maps/custom/custom_32_32.adt")?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn write_to_file<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);
        serializer::serialize_to_writer(self, &mut writer)?;
        writer.flush()?;
        Ok(())
    }

    /// Serialize ADT to byte vector.
    ///
    /// This method performs the same serialization as `write_to_file()` but
    /// returns the result as an in-memory byte vector.
    ///
    /// # Errors
    ///
    /// Returns `AdtError` if serialization fails.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use wow_adt::builder::AdtBuilder;
    /// use std::io::Cursor;
    ///
    /// # fn example() -> Result<(), Box<dyn std::error::Error>> {
    /// let adt = AdtBuilder::new()
    ///     .add_texture("terrain/grass.blp")
    ///     .build()?;
    ///
    /// let bytes = adt.to_bytes()?;
    ///
    /// // Parse back to verify round-trip
    /// let mut cursor = Cursor::new(bytes);
    /// let parsed = wow_adt::parse_adt(&mut cursor)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut buffer = Cursor::new(Vec::new());
        serializer::serialize_to_writer(self, &mut buffer)?;
        Ok(buffer.into_inner())
    }

    /// Build the companion `_tex0.adt` structure for a split root.
    #[must_use]
    pub fn tex0_data(&self) -> Tex0Adt {
        let total_chunks = if self.mcnk_chunks.is_empty() {
            256
        } else {
            self.mcnk_chunks.len()
        };
        let mut mcnk_textures = Vec::with_capacity(total_chunks);
        for index in 0..total_chunks {
            let mcnk = self.mcnk_chunks.get(index);
            mcnk_textures.push(McnkChunkTexture {
                index,
                layers: mcnk.and_then(|m| m.layers.clone()),
                alpha_maps: mcnk.and_then(|m| m.alpha.clone()),
                materials: mcnk.and_then(|m| m.materials),
                shadow: mcnk.and_then(|m| m.shadow.clone()),
            });
        }
        let texture_flags = if self.native_forever_tex0 {
            None
        } else if self.texture_flags.is_some() {
            self.texture_flags.clone()
        } else if self.emit_mtxf {
            Some(crate::chunks::MtxfChunk {
                flags: vec![0; self.textures.len()],
            })
        } else {
            None
        };
        Tex0Adt {
            texture_file_data_ids: self.texture_file_data_ids.clone(),
            height_file_data_ids: self.height_file_data_ids.clone(),
            version: self.version,
            textures: if self.native_forever_tex0 {
                Vec::new()
            } else {
                self.textures.clone()
            },
            texture_amplifier: self.texture_amplifier,
            texture_params: self.texture_params.clone(),
            texture_flags,
            mcnk_textures,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    /// Build the companion `_obj0.adt` structure for a split root.
    #[must_use]
    pub fn obj0_data(&self) -> Obj0Adt {
        let total_chunks = if self.mcnk_chunks.is_empty() {
            256
        } else {
            self.mcnk_chunks.len()
        };
        let mut mcnk_objects = Vec::with_capacity(total_chunks);
        for index in 0..total_chunks {
            let mut doodad_refs = Vec::new();
            let mut wmo_refs = Vec::new();
            if let Some(mcnk) = self.mcnk_chunks.get(index) {
                if let Some(refs) = &mcnk.doodad_refs {
                    doodad_refs = refs.doodad_refs.clone();
                } else if let Some(refs) = &mcnk.refs {
                    doodad_refs = refs
                        .doodad_refs(mcnk.header.n_doodad_refs as usize)
                        .to_vec();
                }
                if let Some(refs) = &mcnk.wmo_refs {
                    wmo_refs = refs.wmo_refs.clone();
                } else if let Some(refs) = &mcnk.refs {
                    wmo_refs = refs.wmo_refs(mcnk.header.n_doodad_refs as usize).to_vec();
                }
            }
            mcnk_objects.push(McnkChunkObject {
                index,
                doodad_refs,
                wmo_refs,
            });
        }
        Obj0Adt {
            version: self.version,
            models: self.models.clone(),
            model_indices: Vec::new(),
            wmos: self.wmos.clone(),
            wmo_indices: Vec::new(),
            doodad_placements: self.doodad_placements.clone(),
            wmo_placements: self.wmo_placements.clone(),
            mcnk_objects,
            extra_chunks: Vec::new(),
            chunk_order: Vec::new(),
        }
    }

    /// Serialize a split ADT root together with its `_tex0` and `_obj0`
    /// companion files.
    pub fn to_split_files(&self) -> Result<SplitAdtFiles> {
        Ok(SplitAdtFiles {
            root: self.to_bytes()?,
            texture: self.tex0_data().to_bytes()?,
            object: self.obj0_data().to_bytes()?,
        })
    }
}

/// Serialized Cataclysm+ split ADT file set.
#[derive(Debug, Clone)]
pub struct SplitAdtFiles {
    /// Root terrain file bytes.
    pub root: Vec<u8>,
    /// Companion `_tex0.adt` bytes.
    pub texture: Vec<u8>,
    /// Companion `_obj0.adt` bytes.
    pub object: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_minimal_built_adt() -> BuiltAdt {
        BuiltAdt::new(
            AdtVersion::VanillaEarly,
            vec!["terrain/grass.blp".to_string()],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
            true,
            false,
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    #[test]
    fn test_new_built_adt() {
        let adt = create_minimal_built_adt();
        assert_eq!(adt.version(), AdtVersion::VanillaEarly);
        assert_eq!(adt.textures().len(), 1);
        assert_eq!(adt.textures()[0], "terrain/grass.blp");
    }

    #[test]
    fn test_getters() {
        let adt = create_minimal_built_adt();
        assert_eq!(adt.version(), AdtVersion::VanillaEarly);
        assert_eq!(adt.textures().len(), 1);
        assert_eq!(adt.models().len(), 0);
        assert_eq!(adt.wmos().len(), 0);
        assert_eq!(adt.doodad_placements().len(), 0);
        assert_eq!(adt.wmo_placements().len(), 0);
        assert_eq!(adt.mcnk_chunks().len(), 0);
        assert!(adt.flight_bounds().is_none());
        assert!(adt.water_data().is_none());
        assert!(adt.texture_amplifier().is_none());
        assert!(adt.texture_params().is_none());
    }

    #[test]
    fn test_split_tex0_emits_default_mtxf_during_upgrade() {
        let mut adt = create_minimal_built_adt();
        adt.version = AdtVersion::Cataclysm;
        adt.emit_mtxf = true;
        adt.texture_flags = None;
        let tex0 = adt.tex0_data();
        let flags = tex0.texture_flags.expect("default MTXF emitted");
        assert_eq!(flags.flags, vec![0]);
        let files = adt.to_split_files().expect("split files");
        assert!(files.texture.windows(4).any(|window| window == b"FXTM"));
    }

    #[test]
    fn test_forever_split_texture_file_data_ids_emit_mdid_mhid() {
        let mut adt = create_minimal_built_adt();
        adt.version = AdtVersion::Forever;
        adt.split_root = true;
        adt.textures = vec!["a.blp".to_string(), "b.blp".to_string()];
        adt.set_texture_file_data_ids(vec![101, 202], vec![0, 303])
            .expect("configure FileDataIDs");
        assert_eq!(adt.texture_file_data_ids(), &[101, 202]);
        assert_eq!(adt.height_file_data_ids(), &[0, 303]);
        let tex0 = adt.tex0_data();
        assert_eq!(tex0.texture_file_data_ids, vec![101, 202]);
        assert_eq!(tex0.height_file_data_ids, vec![0, 303]);
        let files = adt.to_split_files().expect("split files");
        assert!(files.texture.windows(4).any(|window| window == b"DIDM"));
        assert!(files.texture.windows(4).any(|window| window == b"DIHM"));
        let mut bad = create_minimal_built_adt();
        bad.version = AdtVersion::Forever;
        bad.textures = vec!["a.blp".to_string()];
        assert!(
            bad.set_texture_file_data_ids(vec![101, 202], vec![])
                .is_err()
        );
        assert!(bad.set_texture_file_data_ids(vec![0], vec![]).is_err());
    }

    #[test]
    fn test_native_forever_tex0_suppresses_mtex_and_mtxf() {
        let mut adt = create_minimal_built_adt();
        adt.version = AdtVersion::Forever;
        adt.split_root = true;
        adt.emit_mtxf = true;
        adt.set_texture_file_data_ids(vec![101], vec![0])
            .expect("configure FileDataIDs");
        adt.set_native_forever_texture_layout(true)
            .expect("enable native layout");
        let tex0 = adt.tex0_data();
        assert!(tex0.textures.is_empty());
        assert!(tex0.texture_flags.is_none());
        assert_eq!(tex0.texture_amplifier.map(|mamp| mamp.amplifier), Some(0));
        assert_eq!(tex0.texture_file_data_ids, vec![101]);
        assert_eq!(tex0.height_file_data_ids, vec![0]);
        let errors = tex0.validate();
        assert!(errors.is_empty(), "{errors:?}");
        let files = adt.to_split_files().expect("split files");
        assert!(files.texture.windows(4).any(|window| window == b"PMAM"));
        assert!(files.texture.windows(4).any(|window| window == b"DIDM"));
        assert!(files.texture.windows(4).any(|window| window == b"DIHM"));
        assert!(!files.texture.windows(4).any(|window| window == b"XETM"));
        assert!(!files.texture.windows(4).any(|window| window == b"FXTM"));
    }

    #[test]
    fn test_forever_split_conversion_emits_expected_chunks() {
        let mut adt = create_minimal_built_adt();
        adt.version = AdtVersion::Forever;
        adt.split_root = true;
        adt.emit_mtxf = true;
        adt.preserve_mcnk_layout = false;
        assert!(adt.is_split_root());
        let files = adt.to_split_files().expect("forever split files");
        assert!(files.root.starts_with(b"REVM"));
        assert!(files.root.windows(4).any(|window| window == b"RDHM"));
        assert!(files.root.windows(4).any(|window| window == b"KNCM"));
        assert!(files.texture.windows(4).any(|window| window == b"XETM"));
        assert!(files.texture.windows(4).any(|window| window == b"FXTM"));
        assert!(files.object.windows(4).any(|window| window == b"XDMM"));
        assert!(files.object.windows(4).any(|window| window == b"FDDM"));
    }

    #[test]
    fn test_to_bytes_now_works() {
        let adt = create_minimal_built_adt();
        let result = adt.to_bytes();
        assert!(result.is_ok(), "Serialization should succeed");

        let bytes = result.unwrap();
        assert!(!bytes.is_empty(), "Serialized bytes should not be empty");

        // Verify MVER magic
        assert_eq!(&bytes[0..4], b"REVM");
    }

    #[test]
    fn test_write_to_file_integration() {
        let adt = create_minimal_built_adt();

        // Use temporary file
        let temp_dir = std::env::temp_dir();
        let temp_path = temp_dir.join("test_adt_write.adt");

        let result = adt.write_to_file(&temp_path);
        assert!(result.is_ok(), "Write to file should succeed");

        // Verify file exists and has content
        let metadata = std::fs::metadata(&temp_path);
        assert!(metadata.is_ok(), "File should exist");
        assert!(metadata.unwrap().len() > 0, "File should not be empty");

        // Cleanup
        let _ = std::fs::remove_file(&temp_path);
    }
}
