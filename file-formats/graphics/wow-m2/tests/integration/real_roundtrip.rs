//! Real-file round-trip verification for M2 models and SKIN files.
//!
//! Fixtures are not committed (see `.gitignore`). Tests skip cleanly when no
//! fixture is available; on a machine with extracted game data they parse,
//! write, and re-parse each sample and verify animation data and counts.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use wow_m2::M2Model;
use wow_m2::animation::AnimationManagerBuilder;
use wow_m2::effects::sample_ribbons;
use wow_m2::skin::SkinFile;

fn test_data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
}

fn debug_eq<T: std::fmt::Debug>(label: &str, a: &T, b: &T) {
    let a = format!("{a:?}");
    let b = format!("{b:?}");
    assert_eq!(a, b, "mismatch in {label}");
}

fn assert_vec3_close(a: wow_m2::animation::Vec3, b: wow_m2::animation::Vec3) {
    assert!((a.x - b.x).abs() < 1e-5, "x {} != {}", a.x, b.x);
    assert!((a.y - b.y).abs() < 1e-5, "y {} != {}", a.y, b.y);
    assert!((a.z - b.z).abs() < 1e-5, "z {} != {}", a.z, b.z);
}

fn assert_model_roundtrip(path: &Path) {
    let data = fs::read(path).expect("read M2 fixture");
    let model = M2Model::parse(&mut Cursor::new(&data))
        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    let bytes = model
        .to_bytes_checked()
        .unwrap_or_else(|e| panic!("checked write {}: {e}", path.display()));
    let mut output = Cursor::new(Vec::new());
    model
        .write(&mut output)
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    assert_eq!(
        bytes,
        output.into_inner(),
        "checked write changed bytes for {}",
        path.display()
    );
    let reparsed = M2Model::parse(&mut Cursor::new(&bytes))
        .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));
    let mut output2 = Cursor::new(Vec::new());
    reparsed
        .write(&mut output2)
        .unwrap_or_else(|e| panic!("rewrite {}: {e}", path.display()));
    assert_eq!(
        bytes,
        output2.into_inner(),
        "M2 write is not idempotent for {}",
        path.display()
    );

    assert_eq!(model.header.version, reparsed.header.version);
    assert_eq!(
        model.header.num_skin_profiles,
        reparsed.header.num_skin_profiles
    );
    assert_eq!(model.name, reparsed.name);
    assert_eq!(model.global_sequences, reparsed.global_sequences);
    assert_eq!(model.animations.len(), reparsed.animations.len());
    assert_eq!(model.animation_lookup, reparsed.animation_lookup);
    assert_eq!(model.key_bone_lookup, reparsed.key_bone_lookup);
    assert_eq!(model.bones.len(), reparsed.bones.len());
    assert_eq!(model.vertices.len(), reparsed.vertices.len());
    assert_eq!(model.textures.len(), reparsed.textures.len());
    debug_eq("materials", &model.materials, &reparsed.materials);
    assert_eq!(
        model.particle_emitters.len(),
        reparsed.particle_emitters.len()
    );
    assert_eq!(model.ribbon_emitters.len(), reparsed.ribbon_emitters.len());
    assert_eq!(
        model.texture_animations.len(),
        reparsed.texture_animations.len()
    );
    assert_eq!(
        model.color_animations.len(),
        reparsed.color_animations.len()
    );
    assert_eq!(
        model.transparency_animations.len(),
        reparsed.transparency_animations.len()
    );
    assert_eq!(model.events.len(), reparsed.events.len());
    assert_eq!(model.attachments.len(), reparsed.attachments.len());
    assert_eq!(model.cameras.len(), reparsed.cameras.len());
    assert_eq!(model.lights.len(), reparsed.lights.len());
    assert_eq!(
        model.raw_data.playable_animation_lookup,
        reparsed.raw_data.playable_animation_lookup
    );
    assert_eq!(
        model.raw_data.color_replacements,
        reparsed.raw_data.color_replacements
    );
    assert_eq!(
        model.raw_data.texture_flipbooks,
        reparsed.raw_data.texture_flipbooks
    );
    assert_eq!(
        model.raw_data.blend_map_overrides,
        reparsed.raw_data.blend_map_overrides
    );
    assert_eq!(
        model.raw_data.texture_combiner_combos,
        reparsed.raw_data.texture_combiner_combos
    );
    assert_eq!(
        model.raw_data.bone_animation_data.len(),
        reparsed.raw_data.bone_animation_data.len()
    );
    assert_eq!(
        model.raw_data.event_data.len(),
        reparsed.raw_data.event_data.len()
    );
    assert_eq!(
        model.raw_data.embedded_skins.len(),
        reparsed.raw_data.embedded_skins.len()
    );

    // Resolved animation values must match at several sample times.
    let mut original_manager = AnimationManagerBuilder::from_model(&model, &data)
        .expect("build original animation manager");
    let mut reparsed_manager = AnimationManagerBuilder::from_model(&reparsed, &bytes)
        .expect("build reparsed animation manager");
    assert_eq!(
        original_manager.bones().len(),
        reparsed_manager.bones().len()
    );
    assert_eq!(
        original_manager.sequences().len(),
        reparsed_manager.sequences().len()
    );
    assert_eq!(
        original_manager.texture_animation_count(),
        reparsed_manager.texture_animation_count()
    );
    assert_eq!(
        original_manager.color_animation_count(),
        reparsed_manager.color_animation_count()
    );
    assert_eq!(
        original_manager.transparency_animation_count(),
        reparsed_manager.transparency_animation_count()
    );
    assert_eq!(
        original_manager.ribbon_count(),
        reparsed_manager.ribbon_count()
    );
    assert_eq!(
        original_manager.light_count(),
        reparsed_manager.light_count()
    );

    for time in [0.0, 33.0, 250.0, 1000.0] {
        original_manager.update(time);
        reparsed_manager.update(time);
        for bone in 0..original_manager.bones().len() {
            assert_vec3_close(
                original_manager.get_bone_translation(bone),
                reparsed_manager.get_bone_translation(bone),
            );
            let a = original_manager.get_bone_rotation(bone);
            let b = reparsed_manager.get_bone_rotation(bone);
            assert!((a.x - b.x).abs() < 1e-4);
            assert!((a.y - b.y).abs() < 1e-4);
            assert!((a.z - b.z).abs() < 1e-4);
            assert!((a.w - b.w).abs() < 1e-4);
            assert_vec3_close(
                original_manager.get_bone_scale(bone),
                reparsed_manager.get_bone_scale(bone),
            );
        }
        for i in 0..original_manager.texture_animation_count() {
            assert_vec3_close(
                original_manager.get_texture_translation(i),
                reparsed_manager.get_texture_translation(i),
            );
            let a = original_manager.get_texture_rotation(i);
            let b = reparsed_manager.get_texture_rotation(i);
            assert!((a.x - b.x).abs() < 1e-4);
            assert!((a.y - b.y).abs() < 1e-4);
            assert!((a.z - b.z).abs() < 1e-4);
            assert!((a.w - b.w).abs() < 1e-4);
            assert_vec3_close(
                original_manager.get_texture_scaling(i),
                reparsed_manager.get_texture_scaling(i),
            );
        }
        for i in 0..original_manager.color_animation_count() {
            let a = original_manager.get_color(i);
            let b = reparsed_manager.get_color(i);
            assert!((a.r - b.r).abs() < 1e-4);
            assert!((a.g - b.g).abs() < 1e-4);
            assert!((a.b - b.b).abs() < 1e-4);
            assert!(
                (original_manager.get_color_alpha(i) - reparsed_manager.get_color_alpha(i)).abs()
                    < 1e-4
            );
        }
        for i in 0..original_manager.transparency_animation_count() {
            assert!(
                (original_manager.get_transparency_alpha(i)
                    - reparsed_manager.get_transparency_alpha(i))
                .abs()
                    < 1e-4
            );
        }
        for i in 0..original_manager.ribbon_count() {
            let a = original_manager.get_ribbon_color(i);
            let b = reparsed_manager.get_ribbon_color(i);
            assert!((a.r - b.r).abs() < 1e-4);
            assert!((a.g - b.g).abs() < 1e-4);
            assert!((a.b - b.b).abs() < 1e-4);
            let original_alpha = original_manager.get_ribbon_alpha(i);
            let reparsed_alpha = reparsed_manager.get_ribbon_alpha(i);
            assert!(
                (original_alpha.is_nan() && reparsed_alpha.is_nan())
                    || (original_alpha - reparsed_alpha).abs() < 1e-4,
                "{} ribbon {i} alpha mismatch: {} vs {}",
                path.display(),
                original_alpha,
                reparsed_alpha
            );
            assert!(
                (original_manager.get_ribbon_height_above(i)
                    - reparsed_manager.get_ribbon_height_above(i))
                .abs()
                    < 1e-4
            );
            assert!(
                (original_manager.get_ribbon_height_below(i)
                    - reparsed_manager.get_ribbon_height_below(i))
                .abs()
                    < 1e-4
            );
            assert_eq!(
                original_manager.get_ribbon_texture_slot(i),
                reparsed_manager.get_ribbon_texture_slot(i)
            );
            assert!(
                (original_manager.get_ribbon_visibility(i)
                    - reparsed_manager.get_ribbon_visibility(i))
                .abs()
                    < 1e-4
            );
        }
        for i in 0..original_manager.light_count() {
            for (a, b) in [
                (
                    original_manager.get_light_ambient_color(i),
                    reparsed_manager.get_light_ambient_color(i),
                ),
                (
                    original_manager.get_light_diffuse_color(i),
                    reparsed_manager.get_light_diffuse_color(i),
                ),
            ] {
                assert!((a.r - b.r).abs() < 1e-4);
                assert!((a.g - b.g).abs() < 1e-4);
                assert!((a.b - b.b).abs() < 1e-4);
            }
            assert!(
                (original_manager.get_light_ambient_intensity(i)
                    - reparsed_manager.get_light_ambient_intensity(i))
                .abs()
                    < 1e-4
            );
            assert!(
                (original_manager.get_light_diffuse_intensity(i)
                    - reparsed_manager.get_light_diffuse_intensity(i))
                .abs()
                    < 1e-4
            );
            assert!(
                (original_manager.get_light_attenuation_start(i)
                    - reparsed_manager.get_light_attenuation_start(i))
                .abs()
                    < 1e-4
            );
            assert!(
                (original_manager.get_light_attenuation_end(i)
                    - reparsed_manager.get_light_attenuation_end(i))
                .abs()
                    < 1e-4
            );
            assert!(
                (original_manager.get_light_visibility(i)
                    - reparsed_manager.get_light_visibility(i))
                .abs()
                    < 1e-4
            );
        }
    }
}

#[test]
fn test_real_m2_models_roundtrip() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing M2 fixture dir: {}", dir.display());
        return;
    }
    let candidates = [
        "vanilla/FlyByDwarf.m2",
        "tbc/FlyByDwarf.m2",
        "wotlk/FireTotem.m2",
        "wotlk/FireElementalTotem.m2",
        "wotlk/BrokenMale.m2",
        "cata/FireTotem.m2",
        "cata/BrokenMale.m2",
        "mop/BrokenMale.m2",
    ];
    let mut tested = 0;
    for rel in candidates {
        let path = dir.join(rel);
        if path.exists() {
            assert_model_roundtrip(&path);
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real M2 fixtures present under {}", dir.display());
    }
}

fn assert_skin_roundtrip(path: &Path) {
    let data = fs::read(path).expect("read SKIN fixture");
    let skin = SkinFile::parse(&mut Cursor::new(&data))
        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    let mut output = Cursor::new(Vec::new());
    skin.write(&mut output)
        .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    let bytes = output.into_inner();
    let reparsed = SkinFile::parse(&mut Cursor::new(&bytes))
        .unwrap_or_else(|e| panic!("reparse {}: {e}", path.display()));

    assert_eq!(skin.is_new_format(), reparsed.is_new_format());
    assert_eq!(skin.indices(), reparsed.indices());
    assert_eq!(skin.triangles(), reparsed.triangles());
    assert_eq!(skin.bone_indices(), reparsed.bone_indices());
    assert_eq!(skin.submeshes().len(), reparsed.submeshes().len());
    debug_eq("submeshes", skin.submeshes(), reparsed.submeshes());
    assert_eq!(skin.batches().len(), reparsed.batches().len());
    debug_eq("batches", skin.batches(), reparsed.batches());
    assert_eq!(skin.shadow_batches().len(), reparsed.shadow_batches().len());
    debug_eq(
        "shadow_batches",
        skin.shadow_batches(),
        reparsed.shadow_batches(),
    );
}

#[test]
fn test_real_skin_files_roundtrip() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing SKIN fixture dir: {}", dir.display());
        return;
    }
    let candidates = [
        "cata/BrokenMale00.skin",
        "mop/BrokenMale00.skin",
        "mop/wotlk/BrokenMale00.skin",
    ];
    let mut tested = 0;
    for rel in candidates {
        let path = dir.join(rel);
        if path.exists() {
            assert_skin_roundtrip(&path);
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real SKIN fixtures present under {}", dir.display());
    }
}

fn model_texture_names(model: &M2Model) -> Vec<String> {
    model
        .textures
        .iter()
        .map(|texture| String::from_utf8_lossy(&texture.filename.string.data).to_string())
        .collect()
}

fn animation_durations(model: &M2Model) -> Vec<u32> {
    model
        .animations
        .iter()
        .map(|anim| match anim.end_timestamp {
            Some(end) => end.saturating_sub(anim.start_timestamp),
            None => anim.start_timestamp,
        })
        .collect()
}

fn assert_close(label: &str, a: f32, b: f32) {
    assert!(
        (a - b).abs() < 1e-3,
        "{label}: {a} != {b} (diff {})",
        (a - b).abs()
    );
}

fn assert_managers_close(
    label: &str,
    a: &mut wow_m2::animation::AnimationManager,
    b: &mut wow_m2::animation::AnimationManager,
) {
    assert_eq!(a.bones().len(), b.bones().len(), "{label}: bones");
    assert_eq!(
        a.sequences().len(),
        b.sequences().len(),
        "{label}: sequences"
    );
    assert_eq!(
        a.texture_animation_count(),
        b.texture_animation_count(),
        "{label}: texture animations"
    );
    assert_eq!(
        a.color_animation_count(),
        b.color_animation_count(),
        "{label}: color animations"
    );
    assert_eq!(
        a.transparency_animation_count(),
        b.transparency_animation_count(),
        "{label}: transparency animations"
    );
    assert_eq!(a.ribbon_count(), b.ribbon_count(), "{label}: ribbons");
    assert_eq!(a.light_count(), b.light_count(), "{label}: lights");

    for time in [0.0, 33.0, 250.0, 1000.0] {
        a.update(time);
        b.update(time);
        for i in 0..a.bones().len() {
            let ta = a.get_bone_translation(i);
            let tb = b.get_bone_translation(i);
            assert_close(&format!("{label} bone {i} translation x"), ta.x, tb.x);
            assert_close(&format!("{label} bone {i} translation y"), ta.y, tb.y);
            assert_close(&format!("{label} bone {i} translation z"), ta.z, tb.z);
            let ra = a.get_bone_rotation(i);
            let rb = b.get_bone_rotation(i);
            assert_close(&format!("{label} bone {i} rotation x"), ra.x, rb.x);
            assert_close(&format!("{label} bone {i} rotation y"), ra.y, rb.y);
            assert_close(&format!("{label} bone {i} rotation z"), ra.z, rb.z);
            assert_close(&format!("{label} bone {i} rotation w"), ra.w, rb.w);
            let sa = a.get_bone_scale(i);
            let sb = b.get_bone_scale(i);
            assert_close(&format!("{label} bone {i} scale x"), sa.x, sb.x);
            assert_close(&format!("{label} bone {i} scale y"), sa.y, sb.y);
            assert_close(&format!("{label} bone {i} scale z"), sa.z, sb.z);
        }
        for i in 0..a.texture_animation_count() {
            let ta = a.get_texture_translation(i);
            let tb = b.get_texture_translation(i);
            assert_close("texture translation x", ta.x, tb.x);
            assert_close("texture translation y", ta.y, tb.y);
            assert_close("texture translation z", ta.z, tb.z);
            let ra = a.get_texture_rotation(i);
            let rb = b.get_texture_rotation(i);
            assert_close("texture rotation x", ra.x, rb.x);
            assert_close("texture rotation y", ra.y, rb.y);
            assert_close("texture rotation z", ra.z, rb.z);
            assert_close("texture rotation w", ra.w, rb.w);
            let sa = a.get_texture_scaling(i);
            let sb = b.get_texture_scaling(i);
            assert_close("texture scaling x", sa.x, sb.x);
            assert_close("texture scaling y", sa.y, sb.y);
            assert_close("texture scaling z", sa.z, sb.z);
        }
        for i in 0..a.color_animation_count() {
            let ca = a.get_color(i);
            let cb = b.get_color(i);
            assert_close("color r", ca.r, cb.r);
            assert_close("color g", ca.g, cb.g);
            assert_close("color b", ca.b, cb.b);
            assert_close("color alpha", a.get_color_alpha(i), b.get_color_alpha(i));
        }
        for i in 0..a.transparency_animation_count() {
            assert_close(
                "transparency",
                a.get_transparency_alpha(i),
                b.get_transparency_alpha(i),
            );
        }
        for i in 0..a.ribbon_count() {
            let ca = a.get_ribbon_color(i);
            let cb = b.get_ribbon_color(i);
            assert_close("ribbon r", ca.r, cb.r);
            assert_close("ribbon g", ca.g, cb.g);
            assert_close("ribbon b", ca.b, cb.b);
            assert_close("ribbon alpha", a.get_ribbon_alpha(i), b.get_ribbon_alpha(i));
            assert_close(
                "ribbon height above",
                a.get_ribbon_height_above(i),
                b.get_ribbon_height_above(i),
            );
            assert_close(
                "ribbon height below",
                a.get_ribbon_height_below(i),
                b.get_ribbon_height_below(i),
            );
            assert_eq!(
                a.get_ribbon_texture_slot(i),
                b.get_ribbon_texture_slot(i),
                "ribbon texture slot"
            );
            assert_close(
                "ribbon visibility",
                a.get_ribbon_visibility(i),
                b.get_ribbon_visibility(i),
            );
        }
        for i in 0..a.light_count() {
            let aa = a.get_light_ambient_color(i);
            let ab = b.get_light_ambient_color(i);
            assert_close("light ambient r", aa.r, ab.r);
            assert_close("light ambient g", aa.g, ab.g);
            assert_close("light ambient b", aa.b, ab.b);
            let da = a.get_light_diffuse_color(i);
            let db = b.get_light_diffuse_color(i);
            assert_close("light diffuse r", da.r, db.r);
            assert_close("light diffuse g", da.g, db.g);
            assert_close("light diffuse b", da.b, db.b);
            assert_close(
                "light ambient intensity",
                a.get_light_ambient_intensity(i),
                b.get_light_ambient_intensity(i),
            );
            assert_close(
                "light diffuse intensity",
                a.get_light_diffuse_intensity(i),
                b.get_light_diffuse_intensity(i),
            );
            assert_close(
                "light attenuation start",
                a.get_light_attenuation_start(i),
                b.get_light_attenuation_start(i),
            );
            assert_close(
                "light attenuation end",
                a.get_light_attenuation_end(i),
                b.get_light_attenuation_end(i),
            );
            assert_close(
                "light visibility",
                a.get_light_visibility(i),
                b.get_light_visibility(i),
            );
        }
    }
}

#[derive(Debug, Clone)]
struct ParticleSample {
    colors: Vec<[f32; 4]>,
    scales: Vec<f32>,
    head_uv: Vec<u16>,
    tail_uv: Vec<u16>,
    spin: f32,
    flags: u32,
    blending_type: u8,
    emitter_type: u8,
    priority_plane: i16,
    texture_rows: u16,
    texture_columns: u16,
    tail_length: f32,
    twinkle_speed: f32,
    twinkle_percent: f32,
    twinkle_scale: [f32; 2],
    inherit_velocity_scale: f32,
    drag: f32,
    wind_time: f32,
}

fn read_u16_array(data: &[u8], offset: u32, count: u32) -> Vec<u16> {
    let start = offset as usize;
    let end = start + count as usize * 2;
    if offset == 0 || count == 0 || end > data.len() {
        return Vec::new();
    }
    let (chunks, _) = data[start..end].as_chunks::<2>();
    chunks.iter().map(|c| u16::from_le_bytes(*c)).collect()
}

fn read_f32_array(data: &[u8], offset: u32, count: u32, stride: usize) -> Vec<f32> {
    let start = offset as usize;
    let end = start + count as usize * stride * 4;
    if offset == 0 || count == 0 || end > data.len() {
        return Vec::new();
    }
    let (chunks, _) = data[start..end].as_chunks::<4>();
    chunks.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

fn sample_curve(timestamps: &[u16], values: &[f32], t: u16, default: f32) -> f32 {
    if values.is_empty() {
        return default;
    }
    if values.len() == 1 || timestamps.len() != values.len() {
        return values[0];
    }
    let last = timestamps.len() - 1;
    if t <= timestamps[0] {
        return values[0];
    }
    if t >= timestamps[last] {
        return values[last];
    }
    for i in 0..last {
        let t0 = timestamps[i] as f32;
        let t1 = timestamps[i + 1] as f32;
        if t <= timestamps[i + 1] {
            if t1 <= t0 {
                return values[i + 1];
            }
            let ratio = (t as f32 - t0) / (t1 - t0);
            return values[i] + (values[i + 1] - values[i]) * ratio;
        }
    }
    values[last]
}

fn particle_samples(model: &M2Model, data: &[u8]) -> Vec<ParticleSample> {
    let pre = model.header.version < 264;
    model
        .particle_emitters
        .iter()
        .map(|p| {
            if pre {
                let mid = (p.mid_point.clamp(0.0, 1.0) * 32767.0).round() as u16;
                let times = [0u16, mid, 32767u16];
                let colors = times
                    .iter()
                    .enumerate()
                    .map(|(i, _)| {
                        let c = p.color_values[i];
                        [c[2] as f32, c[1] as f32, c[0] as f32, c[3] as f32]
                    })
                    .collect();
                let head = [
                    p.lifespan_uv_anim[0],
                    p.lifespan_uv_anim[1],
                    p.decay_uv_anim[0],
                    p.decay_uv_anim[1],
                ];
                let head_uv = if head.iter().any(|&v| v != 0) {
                    head.to_vec()
                } else {
                    Vec::new()
                };
                let tail = [
                    p.tail_uv_anim[0] as u16,
                    p.tail_uv_anim[1] as u16,
                    p.tail_decay_uv_anim[0] as u16,
                    p.tail_decay_uv_anim[1] as u16,
                ];
                let tail_uv = if tail.iter().any(|&v| v != 0) {
                    tail.to_vec()
                } else {
                    Vec::new()
                };
                ParticleSample {
                    colors,
                    scales: p.scale_values.to_vec(),
                    head_uv,
                    tail_uv,
                    spin: p.base_spin,
                    flags: p.flags.bits(),
                    blending_type: p.blending_type,
                    emitter_type: p.emitter_type as u8,
                    priority_plane: p.priority_plane,
                    texture_rows: p.texture_rows,
                    texture_columns: p.texture_columns,
                    tail_length: p.tail_length,
                    twinkle_speed: p.twinkle_speed,
                    twinkle_percent: p.twinkle_percent,
                    twinkle_scale: p.twinkle_scale,
                    inherit_velocity_scale: p.inherit_velocity_scale,
                    drag: p.drag,
                    wind_time: p.wind_time,
                }
            } else {
                let cts = read_u16_array(
                    data,
                    p.color_ramp_timestamps.offset,
                    p.color_ramp_timestamps.count,
                );
                let color_raw =
                    read_f32_array(data, p.color_ramp_keys.offset, p.color_ramp_keys.count, 3);
                let its = read_u16_array(
                    data,
                    p.alpha_ramp_timestamps.offset,
                    p.alpha_ramp_timestamps.count,
                );
                let alpha_raw =
                    read_u16_array(data, p.alpha_ramp_keys.offset, p.alpha_ramp_keys.count);
                let sts = read_u16_array(
                    data,
                    p.scale_ramp_timestamps.offset,
                    p.scale_ramp_timestamps.count,
                );
                let scale_raw =
                    read_f32_array(data, p.scale_ramp_keys.offset, p.scale_ramp_keys.count, 2);
                let mid = cts.get(1).copied().unwrap_or(16384);
                let times = [0u16, mid, 32767u16];
                let colors = times
                    .iter()
                    .map(|&t| {
                        let r = sample_curve(
                            &cts,
                            &color_raw.iter().step_by(3).copied().collect::<Vec<_>>(),
                            t,
                            0.0,
                        );
                        let g = sample_curve(
                            &cts,
                            &color_raw
                                .iter()
                                .skip(1)
                                .step_by(3)
                                .copied()
                                .collect::<Vec<_>>(),
                            t,
                            0.0,
                        );
                        let b = sample_curve(
                            &cts,
                            &color_raw
                                .iter()
                                .skip(2)
                                .step_by(3)
                                .copied()
                                .collect::<Vec<_>>(),
                            t,
                            0.0,
                        );
                        let alpha = if alpha_raw.is_empty() {
                            255.0
                        } else {
                            let a = sample_curve(
                                &its,
                                &alpha_raw.iter().map(|&v| v as f32).collect::<Vec<_>>(),
                                t,
                                32767.0,
                            );
                            a * 255.0 / 32767.0
                        };
                        [r, g, b, alpha]
                    })
                    .collect();
                let mid_norm = mid as f32 / 32767.0;
                let scale_vals: Vec<f32> = scale_raw.iter().step_by(2).copied().collect();
                let scales = if scale_vals.is_empty() {
                    vec![1.0, 1.0, 1.0]
                } else {
                    [0.0f32, mid_norm, 1.0]
                        .iter()
                        .map(|&f| {
                            let t = (f * 32767.0).round() as u16;
                            sample_curve(&sts, &scale_vals, t, 1.0)
                        })
                        .collect()
                };
                let head_uv =
                    read_u16_array(data, p.head_uv_ramp_keys.offset, p.head_uv_ramp_keys.count);
                let tail_uv =
                    read_u16_array(data, p.tail_uv_ramp_keys.offset, p.tail_uv_ramp_keys.count);
                ParticleSample {
                    colors,
                    scales,
                    head_uv,
                    tail_uv,
                    spin: if p.spin_speed.abs() > f32::EPSILON {
                        p.spin_speed
                    } else {
                        p.base_spin
                    },
                    flags: p.flags.bits(),
                    blending_type: p.blending_type,
                    emitter_type: p.emitter_type as u8,
                    priority_plane: p.priority_plane,
                    texture_rows: p.texture_rows,
                    texture_columns: p.texture_columns,
                    tail_length: p.tail_length,
                    twinkle_speed: p.twinkle_speed,
                    twinkle_percent: p.twinkle_percent,
                    twinkle_scale: p.twinkle_scale,
                    inherit_velocity_scale: p.inherit_velocity_scale,
                    drag: p.drag,
                    wind_time: p.wind_time,
                }
            }
        })
        .collect()
}

fn assert_particle_samples_close(label: &str, a: &[ParticleSample], b: &[ParticleSample]) {
    assert_eq!(a.len(), b.len(), "{label}: particle count");
    for (i, (pa, pb)) in a.iter().zip(b).enumerate() {
        assert_eq!(pa.flags, pb.flags, "{label}: particle {i} flags");
        assert_eq!(
            pa.blending_type, pb.blending_type,
            "{label}: particle {i} blending"
        );
        assert_eq!(
            pa.emitter_type, pb.emitter_type,
            "{label}: particle {i} emitter type"
        );
        assert_eq!(
            pa.priority_plane, pb.priority_plane,
            "{label}: particle {i} priority"
        );
        assert_eq!(
            pa.texture_rows, pb.texture_rows,
            "{label}: particle {i} rows"
        );
        assert_eq!(
            pa.texture_columns, pb.texture_columns,
            "{label}: particle {i} cols"
        );
        assert_close(&format!("{label}: particle {i} spin"), pa.spin, pb.spin);
        assert_close(
            &format!("{label}: particle {i} tail_length"),
            pa.tail_length,
            pb.tail_length,
        );
        assert_close(
            &format!("{label}: particle {i} twinkle_speed"),
            pa.twinkle_speed,
            pb.twinkle_speed,
        );
        assert_close(
            &format!("{label}: particle {i} twinkle_percent"),
            pa.twinkle_percent,
            pb.twinkle_percent,
        );
        assert_close(
            &format!("{label}: particle {i} twinkle_scale0"),
            pa.twinkle_scale[0],
            pb.twinkle_scale[0],
        );
        assert_close(
            &format!("{label}: particle {i} inherit"),
            pa.inherit_velocity_scale,
            pb.inherit_velocity_scale,
        );
        assert_close(&format!("{label}: particle {i} drag"), pa.drag, pb.drag);
        assert_close(
            &format!("{label}: particle {i} wind_time"),
            pa.wind_time,
            pb.wind_time,
        );
        assert_eq!(pa.head_uv, pb.head_uv, "{label}: particle {i} head uv");
        assert_eq!(pa.tail_uv, pb.tail_uv, "{label}: particle {i} tail uv");
        assert_eq!(
            pa.colors.len(),
            pb.colors.len(),
            "{label}: particle {i} color count"
        );
        for (j, (ca, cb)) in pa.colors.iter().zip(&pb.colors).enumerate() {
            for k in 0..4 {
                assert!(
                    (ca[k] - cb[k]).abs() < 0.05,
                    "{}: particle {i} color {j}[{k}]: {} != {}",
                    label,
                    ca[k],
                    cb[k]
                );
            }
        }
        assert_eq!(
            pa.scales.len(),
            pb.scales.len(),
            "{label}: particle {i} scale count"
        );
        for (j, (sa, sb)) in pa.scales.iter().zip(&pb.scales).enumerate() {
            assert_close(&format!("{label}: particle {i} scale {j}"), *sa, *sb);
        }
    }
}

fn assert_model_conversion(path: &Path, target: wow_m2::M2Version) {
    let data = fs::read(path).expect("read M2 fixture");
    let model = M2Model::parse(&mut Cursor::new(&data))
        .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
    eprintln!("converting {} -> {target:?}", path.display());
    let converted = wow_m2::M2Converter::new()
        .convert(&model, target)
        .unwrap_or_else(|e| panic!("convert {} to {target:?}: {e}", path.display()));
    let mut output = Cursor::new(Vec::new());
    converted
        .write(&mut output)
        .unwrap_or_else(|e| panic!("write converted {}: {e}", path.display()));
    let bytes = output.into_inner();
    let reparsed = M2Model::parse(&mut Cursor::new(&bytes)).unwrap_or_else(|e| {
        panic!(
            "reparse converted {} to {target:?} ({} bytes): {e}",
            path.display(),
            bytes.len()
        )
    });
    let mut output2 = Cursor::new(Vec::new());
    reparsed
        .write(&mut output2)
        .unwrap_or_else(|e| panic!("rewrite converted {}: {e}", path.display()));
    assert_eq!(
        bytes,
        output2.into_inner(),
        "converted M2 write is not idempotent for {} -> {target:?}",
        path.display()
    );
    if target.to_header_version() >= 264 {
        assert!(
            reparsed.raw_data.embedded_skins.is_empty(),
            "WotLK+ model retains embedded skins for {} -> {target:?}",
            path.display()
        );
    }

    assert_eq!(
        reparsed.header.version,
        target.to_header_version(),
        "{} -> {target:?}",
        path.display()
    );
    assert_eq!(model.name, reparsed.name);
    assert_eq!(model.global_sequences, reparsed.global_sequences);
    assert_eq!(model.vertices.len(), reparsed.vertices.len());
    debug_eq(
        &format!("textures {} -> {target:?}", path.display()),
        &model_texture_names(&model),
        &model_texture_names(&reparsed),
    );
    assert_eq!(
        model.materials.len(),
        reparsed.materials.len(),
        "materials count {} -> {target:?}",
        path.display()
    );
    debug_eq(
        &format!("materials {} -> {target:?}", path.display()),
        &model.materials,
        &reparsed.materials,
    );
    assert_eq!(model.bones.len(), reparsed.bones.len());
    for (a, b) in model.bones.iter().zip(&reparsed.bones) {
        assert_eq!(a.bone_id, b.bone_id);
        assert_eq!(a.flags, b.flags);
        assert_eq!(a.parent_bone, b.parent_bone);
        assert_eq!(a.submesh_id, b.submesh_id);
        assert_close("pivot x", a.pivot.x, b.pivot.x);
        assert_close("pivot y", a.pivot.y, b.pivot.y);
        assert_close("pivot z", a.pivot.z, b.pivot.z);
    }
    assert_eq!(model.animations.len(), reparsed.animations.len());
    assert_eq!(
        animation_durations(&model),
        animation_durations(&reparsed),
        "animation durations {} -> {target:?}",
        path.display()
    );
    for (a, b) in model.animations.iter().zip(&reparsed.animations) {
        assert_eq!(a.animation_id, b.animation_id);
        assert_eq!(a.sub_animation_id, b.sub_animation_id);
        assert_eq!(a.movement_speed, b.movement_speed);
        assert_eq!(a.flags, b.flags);
        assert_eq!(a.frequency, b.frequency);
        assert_eq!(a.replay, b.replay);
        assert_eq!(a.blend_time, b.blend_time);
        assert_eq!(a.minimum_extent, b.minimum_extent);
        assert_eq!(a.maximum_extent, b.maximum_extent);
        assert_eq!(a.extent_radius, b.extent_radius);
        assert_eq!(a.next_animation, b.next_animation);
        assert_eq!(a.aliasing, b.aliasing);
    }
    assert_eq!(
        model.particle_emitters.len(),
        reparsed.particle_emitters.len()
    );
    assert_particle_samples_close(
        &format!("{} particles -> {target:?}", path.display()),
        &particle_samples(&model, &data),
        &particle_samples(&reparsed, &bytes),
    );
    assert_eq!(model.ribbon_emitters.len(), reparsed.ribbon_emitters.len());
    assert_eq!(
        model.texture_animations.len(),
        reparsed.texture_animations.len()
    );
    assert_eq!(
        model.color_animations.len(),
        reparsed.color_animations.len()
    );
    assert_eq!(
        model.transparency_animations.len(),
        reparsed.transparency_animations.len()
    );
    assert_eq!(model.events.len(), reparsed.events.len());
    for (a, b) in model.events.iter().zip(&reparsed.events) {
        assert_eq!(a.identifier, b.identifier);
        assert_eq!(a.data, b.data);
        assert_eq!(a.bone_index, b.bone_index);
        assert_eq!(a.position, b.position);
        assert_eq!(a.global_sequence, b.global_sequence);
    }
    assert_eq!(model.attachments.len(), reparsed.attachments.len());
    for (a, b) in model.attachments.iter().zip(&reparsed.attachments) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.bone_index, b.bone_index);
        assert_eq!(a.position, b.position);
    }
    assert_eq!(model.cameras.len(), reparsed.cameras.len());
    for (a, b) in model.cameras.iter().zip(&reparsed.cameras) {
        assert_eq!(a.camera_type, b.camera_type);
        assert_close("camera far", a.far_clip, b.far_clip);
        assert_close("camera near", a.near_clip, b.near_clip);
        if target.to_header_version() < 272 {
            assert_close("camera fov", a.fov, b.fov);
        }
    }
    assert_eq!(model.lights.len(), reparsed.lights.len());
    for (a, b) in model.lights.iter().zip(&reparsed.lights) {
        assert_eq!(a.light_type, b.light_type);
        assert_eq!(a.bone_index, b.bone_index);
        assert_eq!(a.position, b.position);
    }

    let mut src_manager = AnimationManagerBuilder::from_model(&model, &data)
        .unwrap_or_else(|e| panic!("build manager {}: {e}", path.display()));
    let mut dst_manager =
        AnimationManagerBuilder::from_model(&reparsed, &bytes).unwrap_or_else(|e| {
            panic!(
                "build converted manager {} to {target:?}: {e}",
                path.display()
            )
        });
    assert_managers_close(
        &format!("{} -> {target:?}", path.display()),
        &mut src_manager,
        &mut dst_manager,
    );
}

#[test]
fn test_real_m2_model_conversions() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing M2 fixture dir: {}", dir.display());
        return;
    }
    let candidates = [
        "vanilla/DwarfMale.m2",
        "vanilla/FlyByDwarf.m2",
        "vanilla/FireLightTotem.m2",
        "tbc/BloodElfMale.m2",
        "tbc/FlyByDwarf.m2",
        "tbc/FireLightTotem.m2",
        "wotlk/FireTotem.m2",
        "wotlk/FireLightTotem.m2",
        "wotlk/FireElementalTotem.m2",
        "wotlk/BrokenMale.m2",
        "cata/FireTotem.m2",
        "cata/FireLightTotem.m2",
        "cata/BrokenMale.m2",
        "mop/FireLightTotem.m2",
        "mop/BrokenMale.m2",
    ];
    let targets = [
        wow_m2::M2Version::Vanilla,
        wow_m2::M2Version::TBC,
        wow_m2::M2Version::WotLK,
        wow_m2::M2Version::Cataclysm,
    ];
    let mut tested = 0;
    for rel in candidates {
        let path = dir.join(rel);
        if !path.exists() {
            continue;
        }
        for target in targets {
            assert_model_conversion(&path, target);
            tested += 1;
        }
    }
    if tested == 0 {
        eprintln!("no real M2 fixtures present under {}", dir.display());
    }
}

#[test]
fn test_real_ribbon_models_sample_visible_segments() {
    let dir = test_data_dir();
    if !dir.exists() {
        eprintln!("skipping missing M2 fixture dir: {}", dir.display());
        return;
    }
    let mut tested = 0;
    for rel in [
        "vanilla/FireLightTotem.m2",
        "tbc/FireLightTotem.m2",
        "wotlk/FireLightTotem.m2",
    ] {
        let path = dir.join(rel);
        if !path.exists() {
            continue;
        }
        let data = fs::read(&path).expect("read M2 ribbon fixture");
        let model = M2Model::parse(&mut Cursor::new(&data))
            .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        assert!(
            !model.ribbon_emitters.is_empty(),
            "{} should contain ribbon emitters",
            path.display()
        );
        let segments = sample_ribbons(&model, &data, None, None, 0.0);
        assert!(
            !segments.is_empty(),
            "{} should sample visible ribbon segments",
            path.display()
        );
        assert!(
            segments.iter().all(|segment| segment.alpha > 0.0),
            "{} sampled a zero-alpha ribbon segment",
            path.display()
        );
        tested += 1;
    }
    if tested == 0 {
        eprintln!("no ribbon M2 fixtures present under {}", dir.display());
    }
}

#[test]
fn test_empty_old_skin_file_is_parsed_as_legacy() {
    // 48-byte legacy SKIN header with all-zero array references.
    let mut data = Vec::new();
    data.extend_from_slice(b"SKIN");
    data.resize(48, 0);

    let skin = SkinFile::parse(&mut Cursor::new(&data)).expect("parse empty legacy skin");
    assert!(!skin.is_new_format());
    assert!(skin.indices().is_empty());
    assert!(skin.triangles().is_empty());

    let mut output = Cursor::new(Vec::new());
    skin.write(&mut output).expect("write empty legacy skin");
    let reparsed =
        SkinFile::parse(&mut Cursor::new(output.into_inner())).expect("reparse empty legacy skin");
    assert!(!reparsed.is_new_format());
}

#[test]
fn test_empty_old_skin_converts_to_cataclysm_shadow_header() {
    let mut data = Vec::new();
    data.extend_from_slice(b"SKIN");
    data.resize(48, 0);

    let skin = SkinFile::parse(&mut Cursor::new(&data)).expect("parse empty legacy skin");
    let converted = skin
        .convert(wow_m2::M2Version::Cataclysm)
        .expect("convert empty skin to Cataclysm");
    let mut output = Cursor::new(Vec::new());
    converted.write(&mut output).expect("write converted skin");
    let bytes = output.into_inner();
    assert_eq!(bytes.len(), 56, "Cataclysm old skin adds shadow header");

    let reparsed = SkinFile::parse(&mut Cursor::new(&bytes)).expect("parse Cataclysm skin");
    let mut output2 = Cursor::new(Vec::new());
    reparsed
        .write(&mut output2)
        .expect("rewrite Cataclysm skin");
    assert_eq!(bytes, output2.into_inner());
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            let is_m2_or_skin = path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|value| {
                    value.eq_ignore_ascii_case("m2") || value.eq_ignore_ascii_case("skin")
                });
            if is_m2_or_skin {
                out.push(path);
            }
        }
    }
}

#[test]
#[ignore = "requires extracted M2 corpus (WOW_M2_CORPUS or /tmp/opencode/m2sweep/extracted)"]
fn test_real_m2_corpus_roundtrip() {
    let dirs: Vec<PathBuf> = if let Some(value) = std::env::var_os("WOW_M2_CORPUS") {
        std::env::split_paths(&value)
            .filter(|path| path.is_dir())
            .collect()
    } else {
        let path = PathBuf::from("/tmp/opencode/m2sweep/extracted");
        path.is_dir().then_some(path).into_iter().collect()
    };
    if dirs.is_empty() {
        eprintln!("skipping M2 corpus test: no corpus directories found");
        return;
    }
    let mut files = Vec::new();
    for dir in &dirs {
        collect_files(dir, &mut files);
    }
    files.sort();
    assert!(!files.is_empty(), "no M2/SKIN files found in corpus");
    for path in &files {
        let is_skin = path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("skin"));
        if is_skin {
            assert_skin_roundtrip(path);
        } else {
            assert_model_roundtrip(path);
        }
    }
    eprintln!(
        "M2 corpus round-trip: {} files across {} director{} passed",
        files.len(),
        dirs.len(),
        if dirs.len() == 1 { "y" } else { "ies" }
    );
}

#[test]
fn test_m2_checked_write_rejects_invalid_mutation() {
    let path = test_data_dir().join("wotlk/FireTotem.m2");
    if !path.exists() {
        eprintln!("skipping missing M2 fixture: {}", path.display());
        return;
    }
    let data = fs::read(&path).unwrap();
    let model = M2Model::parse(&mut Cursor::new(&data)).unwrap();
    let checked = model.to_bytes_checked().unwrap();
    let mut plain = Cursor::new(Vec::new());
    model.write(&mut plain).unwrap();
    assert_eq!(checked, plain.into_inner());

    let mut invalid = model.clone();
    invalid.header.version = 1;
    assert!(invalid.to_bytes_checked().is_err());

    let mut invalid_parent = model.clone();
    if let Some(bone) = invalid_parent.bones.first_mut() {
        bone.parent_bone = i16::MAX;
    } else {
        panic!("fixture has no bones");
    }
    assert!(invalid_parent.to_bytes_checked().is_err());
}

#[test]
fn test_external_anim_descriptors_preserved_on_roundtrip() {
    let path = test_data_dir().join("cata/BrokenMale.m2");
    if !path.exists() {
        eprintln!("skipping missing M2 fixture: {}", path.display());
        return;
    }
    let data = fs::read(&path).unwrap();
    let model = M2Model::parse(&mut Cursor::new(&data)).unwrap();
    let raw = model
        .raw_data
        .bone_animation_data
        .iter()
        .find(|entry| {
            entry.bone_index == 1 && entry.track_type == wow_m2::model::TrackType::Translation
        })
        .expect("bone 1 translation raw track");
    let external_index = 49;
    let inline_index = 0;
    assert!(
        raw.external_sequences[external_index],
        "sequence {external_index} should keep external .anim descriptors"
    );
    assert!(
        !raw.external_sequences[inline_index],
        "inline sequence {inline_index} must relocate nested offsets"
    );
    let outer_offset = raw.original_timestamps_offset as usize;
    let outer_count = raw.nested_timestamps_outer_count as usize;
    let external_pos = outer_offset + external_index * 8;
    let source_count = u32::from_le_bytes(data[external_pos..external_pos + 4].try_into().unwrap());
    let source_offset =
        u32::from_le_bytes(data[external_pos + 4..external_pos + 8].try_into().unwrap());
    let blob_pos = external_index * 8;
    let blob_count = u32::from_le_bytes(raw.timestamps[blob_pos..blob_pos + 4].try_into().unwrap());
    let blob_offset = u32::from_le_bytes(
        raw.timestamps[blob_pos + 4..blob_pos + 8]
            .try_into()
            .unwrap(),
    );
    assert_eq!(source_count, 19);
    assert_eq!(source_offset, 0);
    assert_eq!((blob_count, blob_offset), (source_count, source_offset));

    let inline_blob_offset = u32::from_le_bytes(
        raw.timestamps[inline_index * 8 + 4..inline_index * 8 + 8]
            .try_into()
            .unwrap(),
    );
    assert!(
        inline_blob_offset as usize >= outer_count * 8,
        "inline nested data must follow its outer descriptor array"
    );

    let written = model.to_bytes_checked().unwrap();
    let reparsed = M2Model::parse(&mut Cursor::new(&written)).unwrap();
    let reparsed_raw = reparsed
        .raw_data
        .bone_animation_data
        .iter()
        .find(|entry| {
            entry.bone_index == 1 && entry.track_type == wow_m2::model::TrackType::Translation
        })
        .expect("reparsed bone 1 translation raw track");
    assert_eq!(reparsed_raw.external_sequences, raw.external_sequences);
    let rewritten_outer = reparsed_raw.original_timestamps_offset as usize;
    let rewritten_pos = rewritten_outer + external_index * 8;
    assert_eq!(
        (
            u32::from_le_bytes(
                written[rewritten_pos..rewritten_pos + 4]
                    .try_into()
                    .unwrap()
            ),
            u32::from_le_bytes(
                written[rewritten_pos + 4..rewritten_pos + 8]
                    .try_into()
                    .unwrap()
            ),
        ),
        (source_count, source_offset),
        "external descriptor bytes must survive M2 rewrite verbatim"
    );
    assert_eq!(
        model.animations.len(),
        reparsed.animations.len(),
        "animation table must survive external descriptor rewrite"
    );
}
