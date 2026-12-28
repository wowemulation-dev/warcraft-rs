//! M2 model file command implementations

use anyhow::{Context, Result};
use clap::Subcommand;
use std::io::Cursor;
use std::path::PathBuf;

use wow_blp::parser::load_blp;
use wow_m2::{
    AnimFile, M2Converter, M2Model, M2Version, SkinFile, parse_m2,
    skin::{OldSkinHeader, SkinG, SkinHeaderT},
};

use crate::utils::{NodeType, TreeNode, TreeOptions, render_tree};

#[derive(Subcommand)]
pub enum M2Commands {
    /// Display information about an M2 model file
    Info {
        /// Path to the M2 file
        file: PathBuf,

        /// Show detailed information
        #[arg(short, long)]
        detailed: bool,
    },

    /// Validate an M2 model file
    Validate {
        /// Path to the M2 file
        file: PathBuf,

        /// Show all warnings (not just errors)
        #[arg(short, long)]
        warnings: bool,
    },

    /// Convert an M2 model to a different version
    Convert {
        /// Input M2 file
        input: PathBuf,

        /// Output M2 file
        output: PathBuf,

        /// Target version (e.g., "3.3.5a", "WotLK", "MoP", "Forever")
        #[arg(long)]
        version: String,

        /// Skin FileDataIDs for the SFID chunk (repeatable or comma-separated)
        #[arg(long = "skin-fdid", value_delimiter = ',')]
        skin_fdid: Vec<u32>,

        /// Texture FileDataIDs for the TXID chunk (repeatable or comma-separated)
        #[arg(long = "texture-fdid", value_delimiter = ',')]
        texture_fdid: Vec<u32>,
    },

    /// Compare semantic content of two M2 models and their skin profiles
    Compare {
        /// Source M2 file
        source: PathBuf,

        /// Target M2 file
        target: PathBuf,
    },

    /// Display M2 file structure as a tree
    Tree {
        /// Path to the M2 file
        file: PathBuf,

        /// Maximum depth to display
        #[arg(short, long, default_value = "5")]
        depth: usize,

        /// Include size information
        #[arg(short, long)]
        size: bool,

        /// Include references
        #[arg(short, long)]
        refs: bool,
    },

    /// Display information about a Skin file
    SkinInfo {
        /// Path to the Skin file
        file: PathBuf,

        /// Show detailed information
        #[arg(short, long)]
        detailed: bool,

        /// Parse old format
        #[arg(short, long)]
        old_format: bool,
    },

    /// Convert a Skin file to a different version
    SkinConvert {
        /// Input Skin file
        input: PathBuf,

        /// Output Skin file
        output: PathBuf,

        /// Target version (e.g., "3.3.5a", "WotLK", "MoP")
        #[arg(long)]
        version: String,
    },

    /// Display information about an ANIM file
    AnimInfo {
        /// Path to the ANIM file
        file: PathBuf,

        /// Show detailed information
        #[arg(short, long)]
        detailed: bool,
    },

    /// Convert an ANIM file to a different version
    AnimConvert {
        /// Input ANIM file
        input: PathBuf,

        /// Output ANIM file
        output: PathBuf,

        /// Target version (e.g., "3.3.5a", "WotLK", "MoP")
        #[arg(long)]
        version: String,
    },

    /// Display information about a BLP texture file
    BlpInfo {
        /// Path to the BLP file
        file: PathBuf,

        /// Show detailed information
        #[arg(short, long)]
        detailed: bool,
    },
}

pub fn execute(cmd: M2Commands) -> Result<()> {
    match cmd {
        M2Commands::Info { file, detailed } => handle_info(file, detailed),
        M2Commands::Convert {
            input,
            output,
            version,
            skin_fdid,
            texture_fdid,
        } => handle_convert(input, output, version, skin_fdid, texture_fdid),
        M2Commands::Compare { source, target } => handle_compare(source, target),
        M2Commands::Validate { file, warnings } => handle_validate(file, warnings),
        M2Commands::Tree {
            file,
            depth,
            size,
            refs,
        } => handle_tree(file, depth, size, refs),
        M2Commands::SkinInfo {
            file,
            detailed,
            old_format,
        } => {
            // Use auto-detection by default, with old_format as an override
            handle_skin_info_auto(file, detailed, old_format)
        }
        M2Commands::SkinConvert {
            input,
            output,
            version,
        } => handle_skin_convert(input, output, version),
        M2Commands::AnimInfo { file, detailed } => handle_anim_info(file, detailed),
        M2Commands::AnimConvert {
            input,
            output,
            version,
        } => handle_anim_convert(input, output, version),
        M2Commands::BlpInfo { file, detailed } => handle_blp_info(file, detailed),
    }
}

fn load_m2_and_skins(path: &PathBuf) -> Result<(M2Model, Vec<SkinFile>)> {
    let bytes =
        std::fs::read(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let format = parse_m2(&mut Cursor::new(&bytes))
        .with_context(|| format!("Failed to parse M2 model {}", path.display()))?;
    let model = format.model().clone();
    let skins = if model.header.version <= 263 {
        model.parse_all_embedded_skins(&bytes).unwrap_or_default()
    } else {
        let count = model
            .header
            .num_skin_profiles
            .map_or(model.header.views.count as usize, |value| value as usize);
        let mut skins = Vec::with_capacity(count);
        for index in 0..count {
            let skin_path = skin_path_for(path, index);
            if let Ok(skin) = SkinFile::load(&skin_path) {
                skins.push(skin);
            }
        }
        skins
    };
    Ok((model, skins))
}

fn handle_compare(source_path: PathBuf, target_path: PathBuf) -> Result<()> {
    let (source, source_skins) = load_m2_and_skins(&source_path)?;
    let (target, target_skins) = load_m2_and_skins(&target_path)?;
    let diff = wow_m2::compare_m2(&source, &target, &source_skins, &target_skins);

    println!("M2 Semantic Diff");
    println!("=================");
    println!(
        "content_fields_preserved: {}",
        diff.content_fields_preserved()
    );
    println!("content_preserved: {}", diff.content_preserved());
    println!("source_version: {}", diff.source_version);
    println!("target_version: {}", diff.target_version);
    println!("source_vertices: {}", diff.source_vertices);
    println!("target_vertices: {}", diff.target_vertices);
    println!("source_bones: {}", diff.source_bones);
    println!("target_bones: {}", diff.target_bones);
    println!("source_animations: {}", diff.source_animations);
    println!("target_animations: {}", diff.target_animations);
    println!("source_textures: {}", diff.source_textures);
    println!("target_textures: {}", diff.target_textures);
    println!("source_materials: {}", diff.source_materials);
    println!("target_materials: {}", diff.target_materials);
    println!("vertices_equal: {}", diff.vertices_equal);
    println!("bones_equal: {}", diff.bones_equal);
    println!("animations_equal: {}", diff.animations_equal);
    println!("global_sequences_equal: {}", diff.global_sequences_equal);
    println!("animation_lookup_equal: {}", diff.animation_lookup_equal);
    println!("key_bone_lookup_equal: {}", diff.key_bone_lookup_equal);
    println!("textures_equal: {}", diff.textures_equal);
    println!("materials_equal: {}", diff.materials_equal);
    println!(
        "texture_animations_equal: {}",
        diff.texture_animations_equal
    );
    println!("color_animations_equal: {}", diff.color_animations_equal);
    println!(
        "transparency_animations_equal: {}",
        diff.transparency_animations_equal
    );
    println!("events_equal: {}", diff.events_equal);
    println!("attachments_equal: {}", diff.attachments_equal);
    println!("cameras_equal: {}", diff.cameras_equal);
    println!("lights_equal: {}", diff.lights_equal);
    println!("particles_equal: {}", diff.particles_equal);
    println!("ribbons_equal: {}", diff.ribbons_equal);
    println!("skin_source_profiles: {}", diff.skins.source_profiles);
    println!("skin_target_profiles: {}", diff.skins.target_profiles);
    println!("skin_profiles_compared: {}", diff.skins.profiles_compared);
    println!("skin_profiles_differing: {}", diff.skins.profiles_differing);
    println!("skin_indices_equal: {}", diff.skins.indices_equal);
    println!("skin_triangles_equal: {}", diff.skins.triangles_equal);
    println!("skin_submeshes_equal: {}", diff.skins.submeshes_equal);
    println!("skin_batches_equal: {}", diff.skins.batches_equal);
    Ok(())
}

fn handle_info(path: PathBuf, detailed: bool) -> Result<()> {
    println!("Loading M2 model: {}", path.display());

    let m2_format = M2Model::load(&path)
        .with_context(|| format!("Failed to load M2 model from {}", path.display()))?;

    let model = m2_format.model();
    println!("\n=== M2 Model Information ===");

    // Display version information
    println!("Version: {}", model.header.version);
    if let Some(version) = model.header.version() {
        println!("Expansion: {:?}", version);
        println!(
            "Format: {}",
            if version >= M2Version::Legion {
                "Chunked (MD21)"
            } else {
                "Legacy (MD20)"
            }
        );
    } else {
        println!("Expansion: Unknown");
        println!("Format: Unknown");
    }

    // Display model name if available
    if let Some(ref name) = model.name {
        println!("Model Name: {}", name);
    }

    // Display basic counts
    println!("Vertices: {}", model.header.vertices.count);
    println!("Bones: {}", model.header.bones.count);
    println!("Animations: {}", model.header.animations.count);
    println!("Textures: {}", model.header.textures.count);

    // Display skin information
    if let Some(version) = model.header.version() {
        if version <= M2Version::TBC {
            println!("Skin Format: Embedded (Pre-WotLK)");
            println!("Skin Profiles: {}", model.header.views.count);
        } else {
            println!("Skin Format: External (WotLK+)");
            if let Some(count) = model.header.num_skin_profiles {
                println!("Skin Profiles: {}", count);
            }
        }
    }

    if detailed {
        println!("\n=== Detailed Information ===");
        println!("Global Sequences: {}", model.header.global_sequences.count);
        println!("Color Animations: {}", model.header.color_animations.count);
        println!(
            "Texture Animations: {}",
            model.header.texture_animations.count
        );
        println!("Key Bone Lookups: {}", model.header.key_bone_lookup.count);
        println!("Texture Units: {}", model.header.texture_units.count);

        // Bounding box information
        println!("\n--- Bounding Information ---");
        let bbox_min = model.header.bounding_box_min;
        let bbox_max = model.header.bounding_box_max;
        println!(
            "Bounding Box: [{:.2}, {:.2}, {:.2}] to [{:.2}, {:.2}, {:.2}]",
            bbox_min[0], bbox_min[1], bbox_min[2], bbox_max[0], bbox_max[1], bbox_max[2]
        );
        println!(
            "Bounding Sphere Radius: {:.2}",
            model.header.bounding_sphere_radius
        );

        // Collision information
        let col_min = model.header.collision_box_min;
        let col_max = model.header.collision_box_max;
        println!(
            "Collision Box: [{:.2}, {:.2}, {:.2}] to [{:.2}, {:.2}, {:.2}]",
            col_min[0], col_min[1], col_min[2], col_max[0], col_max[1], col_max[2]
        );
        println!(
            "Collision Sphere Radius: {:.2}",
            model.header.collision_sphere_radius
        );

        // Model flags
        println!("\n--- Model Flags ---");
        println!("Flags: {:?}", model.header.flags);
    }

    Ok(())
}

fn skin_path_for(stem_path: &std::path::Path, index: usize) -> PathBuf {
    let stem = stem_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    let mut path = stem_path.to_path_buf();
    path.set_file_name(format!("{stem}{index:02}.skin"));
    path
}

/// Find an existing source skin path, matching path component casing on
/// case-sensitive filesystems when extracted archive entries differ in case.
fn resolve_existing_path(path: &std::path::Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }

    let mut candidates: Vec<PathBuf> = if path.is_absolute() {
        vec![PathBuf::from(std::path::MAIN_SEPARATOR.to_string())]
    } else {
        vec![PathBuf::new()]
    };

    for component in path.components() {
        match component {
            std::path::Component::RootDir | std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                candidates = candidates
                    .into_iter()
                    .map(|candidate| candidate.join(".."))
                    .collect();
            }
            std::path::Component::Prefix(_) => {}
            std::path::Component::Normal(name) => {
                let wanted = name.to_string_lossy();
                let mut next = Vec::new();
                for candidate in &candidates {
                    let dir = if candidate.as_os_str().is_empty() {
                        std::path::Path::new(".")
                    } else {
                        candidate.as_path()
                    };
                    let Ok(entries) = std::fs::read_dir(dir) else {
                        continue;
                    };
                    for entry in entries.flatten() {
                        if entry
                            .file_name()
                            .to_string_lossy()
                            .eq_ignore_ascii_case(&wanted)
                        {
                            next.push(entry.path());
                        }
                    }
                }
                if next.is_empty() {
                    return None;
                }
                candidates = next;
            }
        }
    }

    candidates.into_iter().find(|candidate| candidate.is_file())
}

fn source_skin_path(stem_path: &std::path::Path, index: usize) -> PathBuf {
    let expected = skin_path_for(stem_path, index);
    resolve_existing_path(&expected).unwrap_or(expected)
}

fn handle_convert(
    input: PathBuf,
    output: PathBuf,
    version_str: String,
    skin_fdid: Vec<u32>,
    texture_fdid: Vec<u32>,
) -> Result<()> {
    println!("Loading M2 model: {}", input.display());

    let m2_format = M2Model::load(&input)
        .with_context(|| format!("Failed to load M2 model from {}", input.display()))?;
    let model = m2_format.model();

    let target_version = M2Version::from_expansion_name(&version_str)
        .with_context(|| format!("Invalid target version: {version_str}"))?;
    let source_version = model
        .header
        .version()
        .with_context(|| "Unknown source M2 version")?;
    if (!skin_fdid.is_empty() || !texture_fdid.is_empty())
        && !target_version.requires_chunked_format()
    {
        anyhow::bail!(
            "--skin-fdid/--texture-fdid require a chunked target version such as Forever"
        );
    }

    println!("Converting to {target_version:?}");

    let converter = M2Converter::new();
    let mut converted = converter
        .convert(model, target_version)
        .with_context(|| "Failed to convert model")?;

    let source_embedded = source_version <= M2Version::TBC;
    let target_embedded = target_version <= M2Version::TBC;

    if source_embedded && !target_embedded {
        let input_data =
            std::fs::read(&input).with_context(|| format!("Failed to read {}", input.display()))?;
        let skins = model
            .parse_all_embedded_skins(&input_data)
            .with_context(|| "Failed to extract embedded skins from source model")?;
        for (index, skin) in skins.iter().enumerate() {
            let converted_skin = skin
                .convert(target_version)
                .with_context(|| "Failed to convert embedded skin")?;
            let skin_path = skin_path_for(&output, index);
            converted_skin
                .save(&skin_path)
                .with_context(|| format!("Failed to save skin {}", skin_path.display()))?;
        }
        if !skins.is_empty() {
            println!("Wrote {} external skin file(s)", skins.len());
        }
    } else if !source_embedded && target_embedded {
        let skin_count = model.header.num_skin_profiles.unwrap_or(0) as usize;
        if skin_count == 0 {
            anyhow::bail!(
                "Source model has no external skin profiles; cannot embed geometry into a pre-WotLK M2"
            );
        }
        let mut skins = Vec::with_capacity(skin_count);
        for index in 0..skin_count {
            let skin_path = source_skin_path(&input, index);
            let skin = SkinFile::load(&skin_path)
                .with_context(|| format!("Failed to load source skin {}", skin_path.display()))?;
            skins.push(
                skin.convert(target_version)
                    .with_context(|| format!("Failed to convert skin {}", skin_path.display()))?,
            );
        }
        converted
            .embed_skins(&skins)
            .with_context(|| "Failed to embed skins into converted model")?;
        println!("Embedded {} skin profile(s)", skins.len());
    } else if !source_embedded && !target_embedded {
        let skin_count = model.header.num_skin_profiles.unwrap_or(0) as usize;
        let mut written = 0usize;
        for index in 0..skin_count {
            let skin_path = source_skin_path(&input, index);
            if !skin_path.exists() {
                anyhow::bail!(
                    "Missing source skin profile {}: {}",
                    index,
                    skin_path.display()
                );
            }
            let skin = SkinFile::load(&skin_path)
                .with_context(|| format!("Failed to load source skin {}", skin_path.display()))?;
            let converted_skin = skin
                .convert(target_version)
                .with_context(|| format!("Failed to convert skin {}", skin_path.display()))?;
            let output_skin = skin_path_for(&output, index);
            converted_skin
                .save(&output_skin)
                .with_context(|| format!("Failed to save skin {}", output_skin.display()))?;
            written += 1;
        }
        if written > 0 {
            println!("Wrote {written} external skin file(s)");
        }
    }

    if target_version == M2Version::Forever {
        let expected_skins = converted.header.num_skin_profiles.unwrap_or(0) as usize;
        let has_existing_skins = converted
            .skin_file_ids
            .as_ref()
            .is_some_and(|ids| !ids.is_empty());
        let has_existing_textures = converted
            .texture_file_ids
            .as_ref()
            .is_some_and(|ids| !ids.is_empty());
        let skin_ids = if !skin_fdid.is_empty() {
            Some(skin_fdid.clone())
        } else if has_existing_skins || expected_skins == 0 {
            None
        } else {
            anyhow::bail!(
                "Converting to Forever requires --skin-fdid entries for {expected_skins} skin profile(s)"
            );
        };
        let texture_ids = if !texture_fdid.is_empty() {
            Some(texture_fdid.clone())
        } else if has_existing_textures || converted.textures.is_empty() {
            None
        } else {
            anyhow::bail!(
                "Converting to Forever requires --texture-fdid entries for {} texture(s)",
                converted.textures.len()
            );
        };
        if skin_ids.is_some() || texture_ids.is_some() {
            converted
                .configure_chunked_file_data_ids(skin_ids, texture_ids)
                .with_context(|| "Failed to configure Forever SFID/TXID chunks")?;
            println!(
                "Configured Forever container FileDataIDs: SFID={:?} TXID={:?}",
                converted.get_skin_file_ids().unwrap_or(&[]),
                converted.get_texture_file_ids().unwrap_or(&[])
            );
        } else if !converted.raw_data.chunked {
            converted.raw_data.chunked = true;
        }
    }

    println!("Saving converted model to: {}", output.display());
    if converted.raw_data.chunked {
        let mut output_file = std::fs::File::create(&output)
            .with_context(|| format!("Failed to create {}", output.display()))?;
        converted
            .write_checked(&mut output_file)
            .with_context(|| format!("Failed to save converted model to {}", output.display()))?;
    } else {
        converted
            .save(&output)
            .with_context(|| format!("Failed to save converted model to {}", output.display()))?;
    }

    println!("Conversion complete!");
    Ok(())
}

fn validate_skin_file(
    skin: &SkinFile,
    model: &M2Model,
    label: &str,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    let submeshes = skin.submeshes();
    let indices = skin.indices();
    let triangles = skin.triangles();
    let batches = skin.batches();
    let bone_indices = skin.bone_indices();

    let empty_model = model.vertices.is_empty();
    if submeshes.is_empty() && !empty_model {
        errors.push(format!("{label}: no submeshes"));
    }
    if indices.is_empty() && triangles.is_empty() && !empty_model {
        errors.push(format!("{label}: no indices or triangles"));
    }
    if !triangles.len().is_multiple_of(3) {
        errors.push(format!(
            "{label}: triangle index count {} is not a multiple of 3",
            triangles.len()
        ));
    }
    if let Some((i, &v)) = triangles
        .iter()
        .enumerate()
        .find(|&(_, &v)| v as usize >= model.vertices.len())
    {
        errors.push(format!(
            "{label}: triangle entry {i} references vertex {v}, model has {} vertices",
            model.vertices.len()
        ));
    }
    if let Some((i, &v)) = indices
        .iter()
        .enumerate()
        .find(|&(_, &v)| v as usize >= model.vertices.len())
    {
        errors.push(format!(
            "{label}: index entry {i} references vertex {v}, model has {} vertices",
            model.vertices.len()
        ));
    }
    if !bone_indices.is_empty() && bone_indices.len() != indices.len() * 4 {
        errors.push(format!(
            "{label}: bone index byte count {} does not match 4 * vertex index count {}",
            bone_indices.len(),
            indices.len() * 4
        ));
    }
    if !bone_indices.is_empty() {
        let bone_limit = if !model.raw_data.bone_lookup_table.is_empty() {
            model.raw_data.bone_lookup_table.len()
        } else {
            model.bones.len()
        };
        if let Some((i, &b)) = bone_indices
            .iter()
            .enumerate()
            .find(|&(_, &b)| b as usize >= bone_limit)
        {
            errors.push(format!(
                "{label}: bone index entry {i} references bone {b}, limit is {bone_limit}"
            ));
        }
    }
    for (i, submesh) in submeshes.iter().enumerate() {
        let vertex_end = submesh.vertex_start as usize + submesh.vertex_count as usize;
        if vertex_end > indices.len() {
            errors.push(format!(
                "{label}: submesh {i} vertex range {vertex_end} exceeds index count {}",
                indices.len()
            ));
        }
        let triangle_end = submesh.triangle_start as usize + submesh.triangle_count as usize;
        if triangle_end > triangles.len() {
            errors.push(format!(
                "{label}: submesh {i} triangle range {triangle_end} exceeds triangle index count {}",
                triangles.len()
            ));
        }
    }
    for (i, batch) in batches.iter().enumerate() {
        if batch.skin_section_index as usize >= submeshes.len() {
            errors.push(format!(
                "{label}: batch {i} references submesh {}, only {} submeshes",
                batch.skin_section_index,
                submeshes.len()
            ));
        }
        if !model.materials.is_empty() && batch.material_index as usize >= model.materials.len() {
            errors.push(format!(
                "{label}: batch {i} references material {}, only {} materials",
                batch.material_index,
                model.materials.len()
            ));
        }
    }
    if !skin.shadow_batches().is_empty() && skin.shadow_batches().len() > submeshes.len() * 2 {
        warnings.push(format!(
            "{label}: unusual shadow batch count {} for {} submeshes",
            skin.shadow_batches().len(),
            submeshes.len()
        ));
    }
}

fn handle_validate(path: PathBuf, show_warnings: bool) -> Result<()> {
    println!("Validating M2 model: {}", path.display());

    let m2_format = M2Model::load(&path)
        .with_context(|| format!("Failed to load M2 model from {}", path.display()))?;
    let model = m2_format.model();
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if let Err(e) = model.validate() {
        errors.push(e.to_string());
    }

    let bbox_min = model.header.bounding_box_min;
    let bbox_max = model.header.bounding_box_max;
    if bbox_min
        .iter()
        .chain(bbox_max.iter())
        .any(|v| !v.is_finite())
        || (0..3).any(|i| bbox_min[i] > bbox_max[i])
    {
        errors.push(format!(
            "invalid bounding box: min {bbox_min:?}, max {bbox_max:?}"
        ));
    }
    if !model.header.bounding_sphere_radius.is_finite() || model.header.bounding_sphere_radius < 0.0
    {
        warnings.push(format!(
            "unusual bounding sphere radius {}",
            model.header.bounding_sphere_radius
        ));
    }

    for (i, vertex) in model.vertices.iter().enumerate() {
        let weight_sum: u16 = vertex.bone_weights.iter().map(|&w| u16::from(w)).sum();
        if weight_sum != 0 && weight_sum != 255 {
            warnings.push(format!(
                "vertex {i}: bone weights sum to {weight_sum} (expected 0 or 255)"
            ));
        }
        for (j, &bone) in vertex.bone_indices.iter().enumerate() {
            if vertex.bone_weights[j] > 0 && bone as usize >= model.bones.len() {
                errors.push(format!(
                    "vertex {i}: weight {j} references invalid bone {bone} ({} bones)",
                    model.bones.len()
                ));
                break;
            }
        }
    }

    let texture_file_ids = model.get_texture_file_ids();
    for (i, texture) in model.textures.iter().enumerate() {
        let has_file_id = texture_file_ids.is_some_and(|ids| ids.get(i).is_some_and(|&id| id != 0));
        if texture.filename.is_empty() && !has_file_id {
            warnings.push(format!("texture {i}: empty filename"));
        }
    }

    for (i, anim) in model.animations.iter().enumerate() {
        if let Some(end) = anim.end_timestamp {
            if end < anim.start_timestamp {
                errors.push(format!(
                    "animation {i}: end timestamp {end} precedes start {}",
                    anim.start_timestamp
                ));
            } else if end == anim.start_timestamp {
                warnings.push(format!("animation {i}: zero length"));
            }
        } else if anim.start_timestamp == 0 {
            warnings.push(format!("animation {i}: zero duration"));
        }
    }
    for (i, &anim) in model.animation_lookup.iter().enumerate() {
        if anim != 0xFFFF && anim as usize >= model.animations.len() {
            errors.push(format!(
                "animation lookup {i}: references animation {anim}, only {} animations",
                model.animations.len()
            ));
        }
    }
    for (i, &bone) in model.key_bone_lookup.iter().enumerate() {
        if bone != 0xFFFF && bone as usize >= model.bones.len() {
            errors.push(format!(
                "bone lookup {i}: references bone {bone}, only {} bones",
                model.bones.len()
            ));
        }
    }

    for (i, attachment) in model.attachments.iter().enumerate() {
        if attachment.bone_index >= 0 && attachment.bone_index as usize >= model.bones.len() {
            errors.push(format!(
                "attachment {i}: invalid bone index {} ({} bones)",
                attachment.bone_index,
                model.bones.len()
            ));
        }
    }
    for (i, light) in model.lights.iter().enumerate() {
        if light.bone_index != 0xFFFF && light.bone_index as usize >= model.bones.len() {
            errors.push(format!(
                "light {i}: invalid bone index {} ({} bones)",
                light.bone_index,
                model.bones.len()
            ));
        }
    }
    for (i, emitter) in model.particle_emitters.iter().enumerate() {
        if emitter.bone_index as usize >= model.bones.len() {
            errors.push(format!(
                "particle emitter {i}: invalid bone index {} ({} bones)",
                emitter.bone_index,
                model.bones.len()
            ));
        }
        if emitter.texture_index as usize >= model.textures.len() {
            errors.push(format!(
                "particle emitter {i}: invalid texture index {} ({} textures)",
                emitter.texture_index,
                model.textures.len()
            ));
        }
    }
    for (i, emitter) in model.ribbon_emitters.iter().enumerate() {
        if emitter.bone_index as usize >= model.bones.len() {
            errors.push(format!(
                "ribbon emitter {i}: invalid bone index {} ({} bones)",
                emitter.bone_index,
                model.bones.len()
            ));
        }
    }

    if let Some(version) = model.header.version() {
        let source_embedded = version <= M2Version::TBC;
        if source_embedded {
            let input_data = std::fs::read(&path)
                .with_context(|| format!("Failed to read {}", path.display()))?;
            match model.parse_all_embedded_skins(&input_data) {
                Ok(skins) => {
                    if skins.is_empty() {
                        errors.push("model has no embedded skin profiles".to_string());
                    }
                    for (index, skin) in skins.iter().enumerate() {
                        validate_skin_file(
                            skin,
                            model,
                            &format!("embedded skin {index}"),
                            &mut errors,
                            &mut warnings,
                        );
                    }
                }
                Err(e) => errors.push(format!("failed to parse embedded skins: {e}")),
            }
        } else {
            let skin_count = model.header.num_skin_profiles.unwrap_or(0) as usize;
            if skin_count == 0 {
                warnings.push("model declares no external skin profiles".to_string());
            }
            println!("External skin profiles: {skin_count}");
            for index in 0..skin_count {
                let skin_path = source_skin_path(&path, index);
                if !skin_path.exists() {
                    errors.push(format!(
                        "missing external skin profile {index}: {}",
                        skin_path.display()
                    ));
                    continue;
                }
                match SkinFile::load(&skin_path) {
                    Ok(skin) => validate_skin_file(
                        &skin,
                        model,
                        &format!("skin {}", skin_path.display()),
                        &mut errors,
                        &mut warnings,
                    ),
                    Err(e) => {
                        errors.push(format!("failed to load skin {}: {e}", skin_path.display()))
                    }
                }
            }
        }
    }

    if !errors.is_empty() {
        println!("\nErrors ({}):", errors.len());
        for error in &errors {
            println!("  ✗ {error}");
        }
    }
    if show_warnings && !warnings.is_empty() {
        println!("\nWarnings ({}):", warnings.len());
        for warning in &warnings {
            println!("  ⚠ {warning}");
        }
    } else if !warnings.is_empty() {
        println!("\n{} warning(s) (use --warnings to show)", warnings.len());
    }

    if !errors.is_empty() {
        anyhow::bail!("M2 validation failed with {} error(s)", errors.len());
    }
    if warnings.is_empty() {
        println!("✓ Model validation passed!");
    } else {
        println!("✓ Model validation passed with warnings");
    }
    Ok(())
}

fn handle_tree(path: PathBuf, max_depth: usize, show_size: bool, show_refs: bool) -> Result<()> {
    println!("Loading M2 model: {}", path.display());

    let m2_format = M2Model::load(&path)
        .with_context(|| format!("Failed to load M2 model from {}", path.display()))?;
    let model = m2_format.model();

    // Load the original file data for embedded skin parsing
    let original_m2_data = std::fs::read(&path).with_context(|| {
        format!(
            "Failed to read original M2 file data from {}",
            path.display()
        )
    })?;

    // Determine version and format details
    let version_info = if let Some(version) = model.header.version() {
        format!("{:?} ({})", version, model.header.version)
    } else {
        format!("Unknown ({})", model.header.version)
    };

    let format_type = match model.header.version() {
        Some(v) if v >= M2Version::Legion => "Chunked (MD21)",
        Some(_) => "Legacy (MD20)",
        None => "Unknown",
    };

    // Build the main model tree
    let mut root = TreeNode::new(
        format!(
            "M2 Model: {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ),
        NodeType::Root,
    )
    .with_metadata("version", &version_info)
    .with_metadata("format", format_type)
    .with_metadata("path", &path.to_string_lossy());

    // Add header information
    let mut header_node = TreeNode::new("Header".to_string(), NodeType::Header)
        .with_metadata("magic", &String::from_utf8_lossy(&model.header.magic))
        .with_metadata("version", &model.header.version.to_string())
        .with_metadata("flags", &format!("{:?}", model.header.flags));

    if let Some(ref name) = model.name {
        header_node = header_node.with_metadata("model_name", name);
    }

    // Add bounding information
    let bounds_node = TreeNode::new("Bounding Data".to_string(), NodeType::Data)
        .with_metadata(
            "bounding_box_min",
            &format!("{:.2?}", model.header.bounding_box_min),
        )
        .with_metadata(
            "bounding_box_max",
            &format!("{:.2?}", model.header.bounding_box_max),
        )
        .with_metadata(
            "bounding_radius",
            &format!("{:.2}", model.header.bounding_sphere_radius),
        )
        .with_metadata(
            "collision_box_min",
            &format!("{:.2?}", model.header.collision_box_min),
        )
        .with_metadata(
            "collision_box_max",
            &format!("{:.2?}", model.header.collision_box_max),
        )
        .with_metadata(
            "collision_radius",
            &format!("{:.2}", model.header.collision_sphere_radius),
        );

    header_node = header_node.add_child(bounds_node);
    root = root.add_child(header_node);

    // Add geometry information
    let mut geometry_node = TreeNode::new("Geometry".to_string(), NodeType::Data)
        .with_metadata("vertices", &model.header.vertices.count.to_string())
        .with_metadata("bones", &model.header.bones.count.to_string());

    if show_size {
        geometry_node = geometry_node
            .with_metadata(
                "vertex_data_offset",
                &format!("0x{:x}", model.header.vertices.offset),
            )
            .with_metadata(
                "bone_data_offset",
                &format!("0x{:x}", model.header.bones.offset),
            );
    }

    root = root.add_child(geometry_node);

    // Add animation information
    let mut anim_node = TreeNode::new("Animations".to_string(), NodeType::Data)
        .with_metadata("sequences", &model.header.animations.count.to_string())
        .with_metadata(
            "global_sequences",
            &model.header.global_sequences.count.to_string(),
        )
        .with_metadata(
            "key_bone_lookups",
            &model.header.key_bone_lookup.count.to_string(),
        );

    if show_size {
        anim_node = anim_node
            .with_metadata(
                "animation_offset",
                &format!("0x{:x}", model.header.animations.offset),
            )
            .with_metadata(
                "global_seq_offset",
                &format!("0x{:x}", model.header.global_sequences.offset),
            );
    }

    root = root.add_child(anim_node);

    // Add texture information
    let mut texture_node = TreeNode::new("Textures".to_string(), NodeType::Data)
        .with_metadata("textures", &model.header.textures.count.to_string())
        .with_metadata(
            "texture_units",
            &model.header.texture_units.count.to_string(),
        )
        .with_metadata(
            "texture_lookups",
            &model.header.texture_lookup_table.count.to_string(),
        )
        .with_metadata(
            "texture_animations",
            &model.header.texture_animations.count.to_string(),
        );

    if show_size {
        texture_node = texture_node
            .with_metadata(
                "texture_offset",
                &format!("0x{:x}", model.header.textures.offset),
            )
            .with_metadata(
                "texture_unit_offset",
                &format!("0x{:x}", model.header.texture_units.offset),
            );
    }

    root = root.add_child(texture_node);

    // Add version-specific skin information
    if let Some(version) = model.header.version() {
        let skin_node = if version <= M2Version::TBC {
            // Pre-WotLK: Embedded skins
            let mut node = TreeNode::new("Skin Data (Embedded)".to_string(), NodeType::Data)
                .with_metadata("format", "Embedded (Pre-WotLK)")
                .with_metadata("profiles", &model.header.views.count.to_string());

            if show_size {
                node = node.with_metadata(
                    "views_offset",
                    &format!("0x{:x}", model.header.views.offset),
                );
            }

            // Actually parse embedded skin profiles and show detailed information
            for i in 0..model.header.views.count {
                let skin_profile_name = format!("Skin Profile {}", i);
                let mut profile_node = TreeNode::new(skin_profile_name, NodeType::Data)
                    .with_metadata("index", &i.to_string());

                // Try to parse the embedded skin
                match model.parse_embedded_skin(&original_m2_data, i as usize) {
                    Ok(skin) => {
                        profile_node = profile_node
                            .with_metadata("status", "✅ Parsed successfully")
                            .with_metadata("indices_count", &skin.indices().len().to_string())
                            .with_metadata("triangles_count", &skin.triangles().len().to_string())
                            .with_metadata("submeshes_count", &skin.submeshes().len().to_string());

                        // Add submesh details
                        if !skin.submeshes().is_empty() {
                            for (submesh_idx, submesh) in skin.submeshes().iter().enumerate() {
                                let submesh_name = format!("Submesh {}", submesh_idx);
                                let submesh_node = TreeNode::new(submesh_name, NodeType::Data)
                                    .with_metadata("id", &submesh.id.to_string())
                                    .with_metadata(
                                        "vertex_start",
                                        &submesh.vertex_start.to_string(),
                                    )
                                    .with_metadata(
                                        "vertex_count",
                                        &submesh.vertex_count.to_string(),
                                    )
                                    .with_metadata(
                                        "triangle_start",
                                        &submesh.triangle_start.to_string(),
                                    )
                                    .with_metadata(
                                        "triangle_count",
                                        &submesh.triangle_count.to_string(),
                                    )
                                    .with_metadata("bone_count", &submesh.bone_count.to_string())
                                    .with_metadata("bone_start", &submesh.bone_start.to_string());

                                profile_node = profile_node.add_child(submesh_node);
                            }
                        }
                    }
                    Err(e) => {
                        profile_node = profile_node
                            .with_metadata("status", &format!("❌ Parse failed: {}", e))
                            .with_metadata(
                                "note",
                                if i == 0 {
                                    "Main skin should be valid"
                                } else {
                                    "Secondary skins often contain invalid data"
                                },
                            );
                    }
                }

                node = node.add_child(profile_node);
            }

            node
        } else {
            // WotLK+: External skins
            let mut node = TreeNode::new("Skin Data (External)".to_string(), NodeType::Data)
                .with_metadata("format", "External (.skin files)");

            if let Some(count) = model.header.num_skin_profiles {
                node = node.with_metadata("profiles", &count.to_string());
            }

            // Try to parse external skin files
            let base_name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("model");
            let skin_count = model.header.num_skin_profiles.unwrap_or(1);

            for i in 0..skin_count {
                let skin_filename = format!("{}{:02}.skin", base_name, i);
                let mut skin_path = path.clone();
                skin_path.set_file_name(&skin_filename);

                let mut skin_ref_node = TreeNode::new(skin_filename.clone(), NodeType::Reference)
                    .with_metadata("type", "External Skin File")
                    .with_metadata("index", &i.to_string());

                // Try to load and parse the external skin file
                match wow_m2::SkinFile::load(&skin_path) {
                    Ok(skin) => {
                        skin_ref_node = skin_ref_node
                            .with_metadata("status", "✅ Loaded successfully")
                            .with_metadata("indices_count", &skin.indices().len().to_string())
                            .with_metadata("triangles_count", &skin.triangles().len().to_string())
                            .with_metadata("submeshes_count", &skin.submeshes().len().to_string());

                        // Add submesh details for external skins too
                        if !skin.submeshes().is_empty() {
                            for (submesh_idx, submesh) in skin.submeshes().iter().enumerate() {
                                let submesh_name = format!("Submesh {}", submesh_idx);
                                let submesh_node = TreeNode::new(submesh_name, NodeType::Data)
                                    .with_metadata("id", &submesh.id.to_string())
                                    .with_metadata(
                                        "vertex_start",
                                        &submesh.vertex_start.to_string(),
                                    )
                                    .with_metadata(
                                        "vertex_count",
                                        &submesh.vertex_count.to_string(),
                                    )
                                    .with_metadata(
                                        "triangle_start",
                                        &submesh.triangle_start.to_string(),
                                    )
                                    .with_metadata(
                                        "triangle_count",
                                        &submesh.triangle_count.to_string(),
                                    )
                                    .with_metadata("bone_count", &submesh.bone_count.to_string())
                                    .with_metadata("bone_start", &submesh.bone_start.to_string());

                                skin_ref_node = skin_ref_node.add_child(submesh_node);
                            }
                        }
                    }
                    Err(e) => {
                        skin_ref_node = skin_ref_node
                            .with_metadata("status", &format!("❌ Not found/failed: {}", e))
                            .with_metadata("path", skin_path.to_string_lossy().as_ref());
                    }
                }

                node = node.add_child(skin_ref_node);
            }

            node
        };

        root = root.add_child(skin_node);
    }

    // Add material and rendering information
    let mut material_node = TreeNode::new("Materials & Rendering".to_string(), NodeType::Data)
        .with_metadata("render_flags", &model.header.render_flags.count.to_string())
        .with_metadata(
            "color_animations",
            &model.header.color_animations.count.to_string(),
        );

    if show_size {
        material_node = material_node
            .with_metadata(
                "render_flags_offset",
                &format!("0x{:x}", model.header.render_flags.offset),
            )
            .with_metadata(
                "color_anim_offset",
                &format!("0x{:x}", model.header.color_animations.offset),
            );
    }

    root = root.add_child(material_node);

    // Add animation data section showing preserved animation tracks
    let mut anim_data_node = TreeNode::new(
        "Animation Track Data (Preserved)".to_string(),
        NodeType::Data,
    );

    // Bone animation data summary
    let bone_anim_count = model.raw_data.bone_animation_data.len();
    if bone_anim_count > 0 {
        // Count tracks by type
        let mut translation_count = 0;
        let mut rotation_count = 0;
        let mut scale_count = 0;
        let mut total_keyframes = 0;

        for anim in &model.raw_data.bone_animation_data {
            match anim.track_type {
                wow_m2::model::TrackType::Translation => translation_count += 1,
                wow_m2::model::TrackType::Rotation => rotation_count += 1,
                wow_m2::model::TrackType::Scale => scale_count += 1,
            }
            // Each timestamp is 4 bytes
            total_keyframes += anim.timestamps.len() / 4;
        }

        let bone_node = TreeNode::new("Bone Animations".to_string(), NodeType::Data)
            .with_metadata("total_tracks", &bone_anim_count.to_string())
            .with_metadata("translation_tracks", &translation_count.to_string())
            .with_metadata("rotation_tracks", &rotation_count.to_string())
            .with_metadata("scale_tracks", &scale_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(bone_node);
    }

    // Particle emitter animation data summary
    let particle_anim_count = model.raw_data.particle_animation_data.len();
    if particle_anim_count > 0 {
        // Count tracks by type
        let mut track_counts: std::collections::HashMap<&str, usize> =
            std::collections::HashMap::new();
        let mut total_keyframes = 0;

        for anim in &model.raw_data.particle_animation_data {
            let track_name = match anim.track_type {
                wow_m2::model::ParticleTrackType::EmissionSpeed => "emission_speed",
                wow_m2::model::ParticleTrackType::SpeedVariation => "speed_variation",
                wow_m2::model::ParticleTrackType::VerticalRange => "vertical_range",
                wow_m2::model::ParticleTrackType::HorizontalRange => "horizontal_range",
                wow_m2::model::ParticleTrackType::Gravity => "gravity",
                wow_m2::model::ParticleTrackType::Lifespan => "lifespan",
                wow_m2::model::ParticleTrackType::EmissionRate => "emission_rate",
                wow_m2::model::ParticleTrackType::EmissionArea => "emission_area",
                wow_m2::model::ParticleTrackType::ZScale => "z_scale",
                wow_m2::model::ParticleTrackType::EnabledIn => "enabled_in",
                wow_m2::model::ParticleTrackType::EmissionRateLegacy => "emission_rate",
                wow_m2::model::ParticleTrackType::XYScale => "xy_scale",
                wow_m2::model::ParticleTrackType::Color => "color",
                wow_m2::model::ParticleTrackType::Transparency => "transparency",
                wow_m2::model::ParticleTrackType::Size => "size",
                wow_m2::model::ParticleTrackType::Intensity => "intensity",
                wow_m2::model::ParticleTrackType::ZSource => "z_source",
                wow_m2::model::ParticleTrackType::SplinePoints => "spline_points",
                wow_m2::model::ParticleTrackType::ColorRampTimestamps
                | wow_m2::model::ParticleTrackType::ColorRampKeys => "color_ramp",
                wow_m2::model::ParticleTrackType::AlphaRampTimestamps
                | wow_m2::model::ParticleTrackType::AlphaRampKeys => "alpha_ramp",
                wow_m2::model::ParticleTrackType::ScaleRampTimestamps
                | wow_m2::model::ParticleTrackType::ScaleRampKeys => "scale_ramp",
                wow_m2::model::ParticleTrackType::HeadUvRampTimestamps
                | wow_m2::model::ParticleTrackType::HeadUvRampKeys => "head_uv_ramp",
                wow_m2::model::ParticleTrackType::TailUvRampTimestamps
                | wow_m2::model::ParticleTrackType::TailUvRampKeys => "tail_uv_ramp",
            };
            *track_counts.entry(track_name).or_insert(0) += 1;
            total_keyframes += anim.timestamps.len() / 4;
        }

        let emitter_count = model.particle_emitters.len();
        let particle_node =
            TreeNode::new("Particle Emitter Animations".to_string(), NodeType::Data)
                .with_metadata("emitters", &emitter_count.to_string())
                .with_metadata("total_tracks", &particle_anim_count.to_string())
                .with_metadata("total_keyframes", &total_keyframes.to_string())
                .with_metadata(
                    "track_types",
                    &format!("{} unique types", track_counts.len()),
                );
        anim_data_node = anim_data_node.add_child(particle_node);
    }

    // Ribbon emitter animation data summary
    let ribbon_anim_count = model.raw_data.ribbon_animation_data.len();
    if ribbon_anim_count > 0 {
        let mut color_count = 0;
        let mut alpha_count = 0;
        let mut height_above_count = 0;
        let mut height_below_count = 0;
        let mut total_keyframes = 0;

        for anim in &model.raw_data.ribbon_animation_data {
            match anim.track_type {
                wow_m2::model::RibbonTrackType::Color => color_count += 1,
                wow_m2::model::RibbonTrackType::Alpha => alpha_count += 1,
                wow_m2::model::RibbonTrackType::HeightAbove => height_above_count += 1,
                wow_m2::model::RibbonTrackType::HeightBelow => height_below_count += 1,
                wow_m2::model::RibbonTrackType::TextureSlot
                | wow_m2::model::RibbonTrackType::Visibility => {}
            }
            total_keyframes += anim.timestamps.len() / 4;
        }

        let emitter_count = model.ribbon_emitters.len();
        let ribbon_node = TreeNode::new("Ribbon Emitter Animations".to_string(), NodeType::Data)
            .with_metadata("emitters", &emitter_count.to_string())
            .with_metadata("total_tracks", &ribbon_anim_count.to_string())
            .with_metadata("color_tracks", &color_count.to_string())
            .with_metadata("alpha_tracks", &alpha_count.to_string())
            .with_metadata("height_above_tracks", &height_above_count.to_string())
            .with_metadata("height_below_tracks", &height_below_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(ribbon_node);
    }

    // Texture animation data summary
    let texture_anim_count = model.raw_data.texture_animation_data.len();
    if texture_anim_count > 0 {
        let mut translation_u_count = 0;
        let mut translation_v_count = 0;
        let mut rotation_count = 0;
        let mut scale_u_count = 0;
        let mut scale_v_count = 0;
        let mut total_keyframes = 0;

        for anim in &model.raw_data.texture_animation_data {
            match anim.track_type {
                wow_m2::model::TextureTrackType::TranslationU => translation_u_count += 1,
                wow_m2::model::TextureTrackType::TranslationV => translation_v_count += 1,
                wow_m2::model::TextureTrackType::Rotation => rotation_count += 1,
                wow_m2::model::TextureTrackType::ScaleU => scale_u_count += 1,
                wow_m2::model::TextureTrackType::ScaleV => scale_v_count += 1,
            }
            total_keyframes += anim.timestamps.len() / 4;
        }

        let anim_count = model.texture_animations.len();
        let texture_node = TreeNode::new("Texture Animations".to_string(), NodeType::Data)
            .with_metadata("animations", &anim_count.to_string())
            .with_metadata("total_tracks", &texture_anim_count.to_string())
            .with_metadata("translation_u_tracks", &translation_u_count.to_string())
            .with_metadata("translation_v_tracks", &translation_v_count.to_string())
            .with_metadata("rotation_tracks", &rotation_count.to_string())
            .with_metadata("scale_u_tracks", &scale_u_count.to_string())
            .with_metadata("scale_v_tracks", &scale_v_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(texture_node);
    }

    // Color animation data summary
    let color_anim_count = model.raw_data.color_animation_data.len();
    if color_anim_count > 0 {
        let mut color_count = 0;
        let mut alpha_count = 0;
        let mut total_keyframes = 0;

        for anim in &model.raw_data.color_animation_data {
            match anim.track_type {
                wow_m2::model::ColorTrackType::Color => color_count += 1,
                wow_m2::model::ColorTrackType::Alpha => alpha_count += 1,
            }
            total_keyframes += anim.timestamps.len() / 4;
        }

        let anim_count = model.color_animations.len();
        let color_node = TreeNode::new("Color Animations".to_string(), NodeType::Data)
            .with_metadata("animations", &anim_count.to_string())
            .with_metadata("total_tracks", &color_anim_count.to_string())
            .with_metadata("color_tracks", &color_count.to_string())
            .with_metadata("alpha_tracks", &alpha_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(color_node);
    }

    // Transparency animation data summary
    let transparency_anim_count = model.raw_data.transparency_animation_data.len();
    if transparency_anim_count > 0 {
        let mut total_keyframes = 0;

        for anim in &model.raw_data.transparency_animation_data {
            total_keyframes += anim.timestamps.len() / 4;
        }

        let anim_count = model.transparency_animations.len();
        let transparency_node =
            TreeNode::new("Transparency Animations".to_string(), NodeType::Data)
                .with_metadata("animations", &anim_count.to_string())
                .with_metadata("total_tracks", &transparency_anim_count.to_string())
                .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(transparency_node);
    }

    // Event track data summary
    let event_data_count = model.raw_data.event_data.len();
    if event_data_count > 0 {
        let mut total_timestamps = 0;

        for event in &model.raw_data.event_data {
            total_timestamps += event.timestamps.len() / 4; // 4 bytes per u32 timestamp
        }

        let event_count = model.events.len();
        let event_node = TreeNode::new("Events".to_string(), NodeType::Data)
            .with_metadata("events", &event_count.to_string())
            .with_metadata("tracks_with_data", &event_data_count.to_string())
            .with_metadata("total_timestamps", &total_timestamps.to_string());
        anim_data_node = anim_data_node.add_child(event_node);
    }

    // Attachment animation data summary
    let attachment_anim_count = model.raw_data.attachment_animation_data.len();
    if attachment_anim_count > 0 {
        let mut total_keyframes = 0;

        for anim in &model.raw_data.attachment_animation_data {
            total_keyframes += anim.timestamps.len() / 4;
        }

        let attachment_count = model.attachments.len();
        let attachment_node = TreeNode::new("Attachments".to_string(), NodeType::Data)
            .with_metadata("attachments", &attachment_count.to_string())
            .with_metadata("total_tracks", &attachment_anim_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(attachment_node);
    }

    // Camera animation data summary
    let camera_anim_count = model.raw_data.camera_animation_data.len();
    if camera_anim_count > 0 {
        let mut total_keyframes = 0;

        for anim in &model.raw_data.camera_animation_data {
            total_keyframes += anim.timestamps.len() / 4;
        }

        let camera_count = model.cameras.len();
        let camera_node = TreeNode::new("Cameras".to_string(), NodeType::Data)
            .with_metadata("cameras", &camera_count.to_string())
            .with_metadata("total_tracks", &camera_anim_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(camera_node);
    }

    // Light animation data summary
    let light_anim_count = model.raw_data.light_animation_data.len();
    if light_anim_count > 0 {
        let mut total_keyframes = 0;

        for anim in &model.raw_data.light_animation_data {
            total_keyframes += anim.timestamps.len() / 4;
        }

        let light_count = model.lights.len();
        let light_node = TreeNode::new("Lights".to_string(), NodeType::Data)
            .with_metadata("lights", &light_count.to_string())
            .with_metadata("total_tracks", &light_anim_count.to_string())
            .with_metadata("total_keyframes", &total_keyframes.to_string());
        anim_data_node = anim_data_node.add_child(light_node);
    }

    // Only add the animation data section if we have any animation data
    let has_anim_data = bone_anim_count > 0
        || particle_anim_count > 0
        || ribbon_anim_count > 0
        || texture_anim_count > 0
        || color_anim_count > 0
        || transparency_anim_count > 0
        || event_data_count > 0
        || attachment_anim_count > 0
        || camera_anim_count > 0
        || light_anim_count > 0;

    if has_anim_data {
        anim_data_node =
            anim_data_node.with_metadata("status", "✅ Animation data preserved for roundtrip");
        root = root.add_child(anim_data_node);
    }

    // Add version-specific features
    if let Some(version) = model.header.version() {
        if version >= M2Version::Cataclysm
            && let Some(ref combos) = model.header.texture_combiner_combos
        {
            let combo_node = TreeNode::new(
                "Texture Combiner Combos (Cataclysm+)".to_string(),
                NodeType::Data,
            )
            .with_metadata("count", &combos.count.to_string())
            .with_metadata("offset", &format!("0x{:x}", combos.offset));
            root = root.add_child(combo_node);
        }

        if version >= M2Version::WotLK {
            // Add chunked format features for newer versions
            if version >= M2Version::Legion {
                let chunks_node = TreeNode::new(
                    "Chunked Format Features (Legion+)".to_string(),
                    NodeType::Data,
                )
                .with_metadata("format", "MD21 Chunked")
                .with_metadata("note", "Additional chunks may be present");
                root = root.add_child(chunks_node);
            }
        }
    }

    // Configure tree rendering options
    let options = TreeOptions {
        verbose: false,
        max_depth: Some(max_depth),
        show_external_refs: show_refs,
        no_color: false,
        show_metadata: true,
        compact: false,
    };

    let tree_output = render_tree(&root, &options);
    println!("{}", tree_output);

    Ok(())
}

fn handle_skin_info_auto(path: PathBuf, detailed: bool, force_old_format: bool) -> Result<()> {
    println!("Loading Skin file: {}", path.display());

    // Get file size for reference
    let file_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);

    // If force_old_format is specified, use the old parser directly
    if force_old_format {
        let skin = SkinG::<OldSkinHeader>::load(&path)
            .with_context(|| format!("Failed to load Skin file from {}", path.display()))?;

        println!("\n=== Skin Information ===");
        println!("Format: Old (forced via --old-format)");
        println!("File size: {} bytes", file_size);
        println!("Indices: {}", skin.indices.len());
        println!("Triangles: {}", skin.triangles.len());
        println!("Bone Indices: {}", skin.bone_indices.len());
        println!("Submeshes: {}", skin.submeshes.len());
        println!("Batches: {}", skin.batches.len());

        if detailed {
            print_skin_details(&skin.submeshes, &skin.batches);
            print_skin_samples(&skin.indices, &skin.triangles, &skin.bone_indices);
        }

        return Ok(());
    }

    // Use auto-detection
    let skin = SkinFile::load(&path)
        .with_context(|| format!("Failed to load Skin file from {}", path.display()))?;

    println!("\n=== Skin Information ===");

    let format_name = if skin.is_new_format() {
        "New (Cataclysm+)"
    } else {
        "Old (WotLK and earlier)"
    };
    println!("Format: {}", format_name);
    println!("File size: {} bytes", file_size);

    println!("Indices: {}", skin.indices().len());
    println!("Triangles: {}", skin.triangles().len());
    println!("Bone Indices: {}", skin.bone_indices().len());
    println!("Submeshes: {}", skin.submeshes().len());
    println!("Batches: {}", skin.batches().len());
    if !skin.shadow_batches().is_empty() {
        println!("Shadow Batches: {}", skin.shadow_batches().len());
    }

    if detailed {
        print_skin_details(skin.submeshes(), skin.batches());
        print_skin_samples(skin.indices(), skin.triangles(), skin.bone_indices());
    }

    Ok(())
}

fn print_skin_details(
    submeshes: &[wow_m2::skin::SkinSubmesh],
    batches: &[wow_m2::skin::SkinBatch],
) {
    if !submeshes.is_empty() {
        println!("\n=== Submeshes ===");
        for (i, submesh) in submeshes.iter().enumerate() {
            println!(
                "  [{}] ID: {}, Vertices: {} (start: {}), Triangles: {} (start: {})",
                i,
                submesh.id,
                submesh.vertex_count,
                submesh.vertex_start,
                submesh.triangle_count,
                submesh.triangle_start
            );
            println!(
                "       Bones: {} (start: {}), Center: [{:.2}, {:.2}, {:.2}]",
                submesh.bone_count,
                submesh.bone_start,
                submesh.center[0],
                submesh.center[1],
                submesh.center[2]
            );
        }
    }

    if !batches.is_empty() {
        println!("\n=== Batches ===");
        for (i, batch) in batches.iter().enumerate() {
            println!(
                "  [{}] Submesh: {}, Shader: {}, Textures: {}, Material: {}",
                i,
                batch.skin_section_index,
                batch.shader_id,
                batch.texture_count,
                batch.material_index
            );
        }
    }
}

fn print_skin_samples(indices: &[u16], triangles: &[u16], bone_indices: &[u8]) {
    println!("\n=== Data Samples ===");

    // Show first few indices
    if !indices.is_empty() {
        let sample: Vec<_> = indices.iter().take(10).collect();
        println!("Indices (first 10): {:?}", sample);
        if indices.len() > 10 {
            println!("  ... and {} more", indices.len() - 10);
        }
    }

    // Show first few triangles (as groups of 3)
    if !triangles.is_empty() {
        println!("Triangles (first 3 faces):");
        for i in 0..3.min(triangles.len() / 3) {
            let base = i * 3;
            println!(
                "  Face {}: [{}, {}, {}]",
                i,
                triangles[base],
                triangles[base + 1],
                triangles[base + 2]
            );
        }
        if triangles.len() > 9 {
            println!("  ... and {} more faces", triangles.len() / 3 - 3);
        }
    }

    // Show first few bone indices (as groups of 4 if possible)
    if !bone_indices.is_empty() {
        println!("Bone indices (first 5 vertices):");
        for i in 0..5.min(bone_indices.len() / 4) {
            let base = i * 4;
            if base + 3 < bone_indices.len() {
                println!(
                    "  Vertex {}: [{}, {}, {}, {}]",
                    i,
                    bone_indices[base],
                    bone_indices[base + 1],
                    bone_indices[base + 2],
                    bone_indices[base + 3]
                );
            }
        }
        println!(
            "  Total: {} bytes ({} if 4 bytes/vertex = {} vertices)",
            bone_indices.len(),
            bone_indices.len(),
            bone_indices.len() / 4
        );
    }
}

#[allow(dead_code)]
fn handle_skin_info<H: SkinHeaderT + Clone>(path: PathBuf, detailed: bool) -> Result<()> {
    println!("Loading Skin file: {}", path.display());

    let _skin = SkinG::<H>::load(&path)
        .with_context(|| format!("Failed to load Skin file from {}", path.display()))?;

    println!("\n=== Skin Information ===");
    println!("File loaded successfully!");

    if detailed {
        println!("\n=== Detailed Information ===");
        println!("(Detailed information requires additional public API methods)");
    }

    Ok(())
}

fn handle_skin_convert(input: PathBuf, output: PathBuf, version_str: String) -> Result<()> {
    println!("Loading Skin file: {}", input.display());

    // Use SkinFile::load() for automatic format detection
    let skin = SkinFile::load(&input)
        .with_context(|| format!("Failed to load Skin file from {}", input.display()))?;

    let source_format = if skin.is_new_format() {
        "new format"
    } else {
        "old format"
    };
    println!("Detected source format: {}", source_format);

    let target_version = M2Version::from_expansion_name(&version_str)
        .with_context(|| format!("Invalid target version: {version_str}"))?;

    let target_format = if target_version.uses_new_skin_format() {
        "new format"
    } else {
        "old format"
    };
    println!("Converting to {:?} ({})...", target_version, target_format);

    // Actually perform the conversion
    let converted = skin
        .convert(target_version)
        .with_context(|| format!("Failed to convert skin to {:?}", target_version))?;

    println!("Saving converted Skin file to: {}", output.display());
    converted
        .save(&output)
        .with_context(|| format!("Failed to save converted Skin file to {}", output.display()))?;

    println!("Conversion complete!");
    Ok(())
}

fn handle_anim_info(path: PathBuf, detailed: bool) -> Result<()> {
    println!("Loading ANIM file: {}", path.display());

    let anim = AnimFile::load(&path)
        .with_context(|| format!("Failed to load ANIM file from {}", path.display()))?;

    println!("\n=== ANIM Information ===");
    println!("Format: {:?}", anim.format);
    println!("Animation Sections: {}", anim.animation_count());

    if anim.is_legacy_format() {
        println!("Legacy Format: True");
    } else {
        println!("Modern Format: True");
    }

    // Show memory usage stats
    let usage = anim.memory_usage();
    println!("Total Keyframes: {}", usage.total_keyframes());
    println!("Memory Usage: ~{} bytes", usage.approximate_bytes);

    if detailed {
        println!("\n=== Detailed Information ===");

        // Show format-specific metadata
        match &anim.metadata {
            wow_m2::AnimMetadata::Legacy {
                file_size,
                animation_count,
                structure_hints,
                raw_data,
            } => {
                println!("File Size: {} bytes", file_size);
                println!("Raw Payload: {} bytes", raw_data.len());
                println!("Animation Count (metadata): {}", animation_count);
                println!("Structure Valid: {}", structure_hints.appears_valid);
                println!("Estimated Blocks: {}", structure_hints.estimated_blocks);
                println!("Has Timestamps: {}", structure_hints.has_timestamps);
            }
            wow_m2::AnimMetadata::Modern { header, entries } => {
                println!("ANIM Version: {}", header.version);
                println!("ID Count: {}", header.id_count);
                println!("Entry Offset: {}", header.anim_entry_offset);
                println!("Entry Count: {}", entries.len());

                if !entries.is_empty() {
                    println!("\n=== Animation Entries ===");
                    for (i, entry) in entries.iter().enumerate() {
                        println!(
                            "Entry {}: ID={}, Offset={}, Size={}",
                            i, entry.id, entry.offset, entry.size
                        );
                    }
                }
            }
        }

        // Show memory breakdown
        println!("\n=== Memory Usage Breakdown ===");
        println!("Sections: {}", usage.sections);
        println!("Bone Animations: {}", usage.bone_animations);
        println!("Translation Keyframes: {}", usage.translation_keyframes);
        println!("Rotation Keyframes: {}", usage.rotation_keyframes);
        println!("Scaling Keyframes: {}", usage.scaling_keyframes);

        // Show sections summary
        if !anim.sections.is_empty() {
            println!("\n=== Animation Sections ===");
            for (i, section) in anim.sections.iter().enumerate() {
                println!(
                    "Section {}: ID={}, Start={}, End={}, Bones={}",
                    i,
                    section.header.id,
                    section.header.start,
                    section.header.end,
                    section.bone_animations.len()
                );
            }
        }
    }

    Ok(())
}

fn handle_anim_convert(input: PathBuf, output: PathBuf, version_str: String) -> Result<()> {
    println!("Loading ANIM file: {}", input.display());

    let anim = AnimFile::load(&input)
        .with_context(|| format!("Failed to load ANIM file from {}", input.display()))?;

    let target_version = M2Version::from_expansion_name(&version_str)
        .with_context(|| format!("Invalid target version: {version_str}"))?;

    println!("Source Format: {:?}", anim.format);
    println!("Converting to {target_version:?}");

    let converted = anim.convert(target_version);
    println!("Target Format: {:?}", converted.format);

    if converted.format == anim.format {
        println!("Note: No format conversion needed - same format for target version");
    }

    println!("Saving converted ANIM file to: {}", output.display());
    converted
        .save(&output)
        .with_context(|| format!("Failed to save converted ANIM file to {}", output.display()))?;

    println!("Conversion complete!");
    Ok(())
}

fn handle_blp_info(path: PathBuf, detailed: bool) -> Result<()> {
    println!("Loading BLP texture: {}", path.display());

    let _blp = load_blp(&path)
        .with_context(|| format!("Failed to load BLP texture from {}", path.display()))?;

    println!("\n=== BLP Texture Information ===");
    println!("File loaded successfully!");

    if detailed {
        println!("\n=== Detailed Information ===");
        println!("(Detailed information requires additional public API methods)");
    }

    Ok(())
}
