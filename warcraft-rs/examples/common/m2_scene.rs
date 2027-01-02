//! Shared M2 scene construction for the standalone model and WMO renderers.

use std::collections::HashMap;
use std::fs;
use std::io::Cursor;

use wow_m2::effects::{BlendOp, resolve_batch, sample_particles_animated, sample_ribbons};
use wow_m2::{
    AnimationManagerBuilder, AnimationSkinner, AnimFile, M2Model, SkinFile, model_path_candidates,
    parse_m2, parse_skin, skin_path_for_model,
};

use super::textured::{
    BillboardPart, BillboardVertex, DebugMarker, DebugSegment, MeshBatch, MeshLayer, MeshParticle,
    MeshRibbon, MeshVertex, TexturedMesh, TextureSource, load_texture,
};

/// Rigid + uniform-scale placement used for WMO internal doodads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelTransform {
    pub position: [f32; 3],
    pub orientation: [f32; 4],
    pub scale: f32,
}

impl ModelTransform {
    pub const IDENTITY: Self = Self {
        position: [0.0; 3],
        orientation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
    };

    pub fn new(position: [f32; 3], orientation: [f32; 4], scale: f32) -> Self {
        Self {
            position,
            orientation,
            scale: if scale == 0.0 { 1.0 } else { scale },
        }
    }

    fn quaternion(self) -> [f32; 4] {
        let [x, y, z, w] = self.orientation;
        let length = (x * x + y * y + z * z + w * w).sqrt();
        if length < 1e-6 {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [x / length, y / length, z / length, w / length]
        }
    }

    fn rotate(self, v: [f32; 3]) -> [f32; 3] {
        let [x, y, z, w] = self.quaternion();
        let cross = |a: [f32; 3], b: [f32; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let qv = [x, y, z];
        let uv = cross(qv, v);
        let uuv = cross(qv, uv);
        [
            v[0] + 2.0 * (w * uv[0] + uuv[0]),
            v[1] + 2.0 * (w * uv[1] + uuv[1]),
            v[2] + 2.0 * (w * uv[2] + uuv[2]),
        ]
    }

    /// Transform a model-local point into placement space.
    pub fn transform_point(self, raw: [f32; 3]) -> [f32; 3] {
        let scaled = [
            raw[0] * self.scale,
            raw[1] * self.scale,
            raw[2] * self.scale,
        ];
        let rotated = self.rotate(scaled);
        [
            rotated[0] + self.position[0],
            rotated[1] + self.position[1],
            rotated[2] + self.position[2],
        ]
    }

    /// Rotate and scale a model-local vector.
    pub fn transform_vector(self, raw: [f32; 3]) -> [f32; 3] {
        self.rotate([
            raw[0] * self.scale,
            raw[1] * self.scale,
            raw[2] * self.scale,
        ])
    }

    /// Rotate a model-local normal without scaling it.
    pub fn transform_normal(self, raw: [f32; 3]) -> [f32; 3] {
        let rotated = self.rotate(raw);
        let length =
            (rotated[0] * rotated[0] + rotated[1] * rotated[1] + rotated[2] * rotated[2]).sqrt();
        if length > 1e-6 {
            [
                rotated[0] / length,
                rotated[1] / length,
                rotated[2] / length,
            ]
        } else {
            raw
        }
    }
}

/// Precomputed M2 model geometry and effects in model-local space.
pub struct M2Template {
    pub mesh: TexturedMesh,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn template_bounds(mesh: &TexturedMesh) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex.position[axis]);
            max[axis] = max[axis].max(vertex.position[axis]);
        }
    }
    for particle in &mesh.particles {
        let half = particle.size.max(particle.size_y) * 0.5;
        for axis in 0..3 {
            min[axis] = min[axis].min(particle.position[axis] - half);
            max[axis] = max[axis].max(particle.position[axis] + half);
        }
    }
    for ribbon in &mesh.ribbons {
        for point in [ribbon.start, ribbon.end] {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis] - ribbon.half_width);
                max[axis] = max[axis].max(point[axis] + ribbon.half_width);
            }
        }
    }
    if !min[0].is_finite() {
        ([0.0; 3], [0.0; 3])
    } else {
        (min, max)
    }
}

fn find_model_bytes(source: &mut TextureSource, name: &str) -> Option<(Vec<u8>, String)> {
    for candidate in model_path_candidates(name) {
        if let Some(bytes) = source.read_file(&candidate) {
            return Some((bytes, candidate));
        }
    }
    None
}

fn load_skin_from_source(
    used_name: &str,
    model: &M2Model,
    bytes: &[u8],
    source: &mut TextureSource,
    skin_index: usize,
) -> Option<SkinFile> {
    if model.header.version <= 263 {
        model
            .parse_embedded_skin(bytes, skin_index)
            .ok()
            .or_else(|| model.parse_embedded_skin(bytes, 0).ok())
            .or_else(|| {
                model
                    .parse_all_embedded_skins(bytes)
                    .ok()?
                    .into_iter()
                    .next()
            })
    } else {
        let skin_name = skin_path_for_model(used_name, skin_index)?;
        let skin_bytes = source.read_file(&skin_name)?;
        parse_skin(&mut Cursor::new(&skin_bytes)).ok()
    }
}

fn legacy_anim_candidates(model_name: &str, animation_id: u16, sub_id: u16) -> Vec<String> {
    let lower = model_name.to_ascii_lowercase();
    let stem = if lower.ends_with(".m2") || lower.ends_with(".mdx") {
        &model_name[..model_name.len() - 4]
    } else {
        model_name
    };
    vec![
        format!("{stem}{animation_id:04}-{sub_id:02}.anim"),
        format!("{stem}{animation_id:04}-{sub_id:02}.ANIM"),
    ]
}

fn load_external_animation_bytes(
    model_name: &str,
    animation_id: u16,
    sub_id: u16,
    source: &mut TextureSource,
) -> Option<Vec<u8>> {
    for candidate in legacy_anim_candidates(model_name, animation_id, sub_id) {
        if let Ok(bytes) = fs::read(&candidate) {
            return Some(bytes);
        }
        if let Some(bytes) = source.read_file(&candidate) {
            return Some(bytes);
        }
    }
    None
}

fn configure_animation(
    manager: &mut wow_m2::AnimationManager,
    model: &M2Model,
    model_name: &str,
    bytes: &[u8],
    source: &mut TextureSource,
    animation_id: u16,
) {
    let Some((index, sequence)) = model
        .animations
        .iter()
        .enumerate()
        .find(|(_, animation)| animation.animation_id == animation_id)
    else {
        return;
    };
    manager.set_animation_index(index);
    if let Some(anim_bytes) =
        load_external_animation_bytes(model_name, animation_id, sequence.sub_animation_id, source)
        && let Ok(anim) =
            AnimFile::parse_legacy_with_model(&mut Cursor::new(&anim_bytes), model, bytes, index)
    {
        let _ = manager.apply_external_animation(model, index, &anim);
    }
}

/// Build a render-ready M2 template by name from a [`TextureSource`].
pub fn load_m2_template(
    name: &str,
    source: &mut TextureSource,
    time_ms: f64,
    skin_index: usize,
    debug_markers: bool,
    animation_id: u16,
) -> Option<M2Template> {
    let (bytes, used_name) = find_model_bytes(source, name)?;
    let format = parse_m2(&mut Cursor::new(&bytes)).ok()?;
    let model = format.model();
    let skin = load_skin_from_source(&used_name, model, &bytes, source, skin_index)?;
    build_m2_template(
        &used_name,
        &bytes,
        model,
        &skin,
        source,
        time_ms,
        debug_markers,
        animation_id,
    )
}

/// Build a render-ready M2 template from already parsed model and skin data.
#[allow(clippy::too_many_arguments)]
pub fn build_m2_template(
    name: &str,
    bytes: &[u8],
    model: &M2Model,
    skin: &SkinFile,
    source: &mut TextureSource,
    time_ms: f64,
    debug_markers: bool,
    animation_id: u16,
) -> Option<M2Template> {
    build_m2_template_with_bind_pose(
        name,
        bytes,
        model,
        skin,
        source,
        time_ms,
        debug_markers,
        animation_id,
        false,
        None,
    )
}

/// Build an M2 template in raw bind pose with neutral vertex colors for the
/// baseline geometry/albedo contract.
#[allow(clippy::too_many_arguments)]
pub fn build_m2_template_bind_pose(
    name: &str,
    bytes: &[u8],
    model: &M2Model,
    skin: &SkinFile,
    source: &mut TextureSource,
    time_ms: f64,
    debug_markers: bool,
    animation_id: u16,
    texture_overrides: Option<&HashMap<usize, String>>,
) -> Option<M2Template> {
    build_m2_template_with_bind_pose(
        name,
        bytes,
        model,
        skin,
        source,
        time_ms,
        debug_markers,
        animation_id,
        true,
        texture_overrides,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_m2_template_with_bind_pose(
    name: &str,
    bytes: &[u8],
    model: &M2Model,
    skin: &SkinFile,
    source: &mut TextureSource,
    time_ms: f64,
    debug_markers: bool,
    animation_id: u16,
    bind_pose_only: bool,
    texture_overrides: Option<&HashMap<usize, String>>,
) -> Option<M2Template> {
    let texture_names: Vec<String> = model
        .textures
        .iter()
        .enumerate()
        .map(|(index, texture)| {
            texture_overrides
                .and_then(|overrides| overrides.get(&index).cloned())
                .unwrap_or_else(|| texture.filename.string.to_string_lossy().to_string())
        })
        .collect();
    let mut animation = AnimationManagerBuilder::from_model(model, bytes).ok();
    if let Some(manager) = animation.as_mut() {
        configure_animation(manager, model, name, bytes, source, animation_id);
    }
    let base_animation = animation.clone();
    if let Some(manager) = animation.as_mut() {
        manager.update(time_ms);
    }
    let skinner = animation.as_ref().map(AnimationSkinner::from_animation);

    let mut mesh = TexturedMesh::default();
    for vertex in &model.vertices {
        let position = [vertex.position.x, vertex.position.y, vertex.position.z];
        let normal = [vertex.normal.x, vertex.normal.y, vertex.normal.z];
        mesh.vertices.push(MeshVertex {
            position,
            normal,
            uv: [vertex.tex_coords.x, vertex.tex_coords.y],
            uv2: vertex.tex_coords2.map(|uv| [uv.x, uv.y]),
            color: if bind_pose_only {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            },
            billboard: None,
        });
    }

    struct SampledLight {
        position: [f32; 3],
        color: [f32; 3],
        attenuation_start: f32,
        attenuation_end: f32,
        point: bool,
    }
    let mut sampled_lights: Vec<SampledLight> = Vec::new();
    if !bind_pose_only
        && let (Some(manager), Some(skinner)) = (animation.as_ref(), skinner.as_ref())
    {
        for (slot, source_vertex) in model.vertices.iter().enumerate() {
            let skinned = skinner.skin_vertex_detailed(source_vertex);
            let base_position = [
                skinned.base_position.x,
                skinned.base_position.y,
                skinned.base_position.z,
            ];
            let base_normal = [
                skinned.base_normal.x,
                skinned.base_normal.y,
                skinned.base_normal.z,
            ];
            let mut approximate_position = base_position;
            let mut approximate_normal = base_normal;
            let mut parts = Vec::new();
            for influence in &skinned.billboards {
                let anchor = [influence.anchor.x, influence.anchor.y, influence.anchor.z];
                let offset = [influence.offset.x, influence.offset.y, influence.offset.z];
                for axis in 0..3 {
                    approximate_position[axis] += influence.weight * (anchor[axis] + offset[axis]);
                }
                approximate_normal[0] += influence.weight * influence.normal.x;
                approximate_normal[1] += influence.weight * influence.normal.y;
                approximate_normal[2] += influence.weight * influence.normal.z;
                parts.push(BillboardPart {
                    mode: influence.mode,
                    weight: influence.weight,
                    anchor,
                    offset,
                    normal: [influence.normal.x, influence.normal.y, influence.normal.z],
                });
            }
            let normal_length = dot(approximate_normal, approximate_normal).sqrt();
            if normal_length > 1e-6 {
                for value in &mut approximate_normal {
                    *value /= normal_length;
                }
            }
            mesh.vertices[slot].position = approximate_position;
            mesh.vertices[slot].normal = approximate_normal;
            if !parts.is_empty() {
                let billboard_index = mesh.billboards.len() as u32;
                mesh.billboards.push(BillboardVertex {
                    base_position,
                    base_normal,
                    parts,
                });
                mesh.vertices[slot].billboard = Some(billboard_index);
            }
        }
        for (index, light) in model.lights.iter().enumerate() {
            let visibility = manager.get_light_visibility(index);
            if visibility <= 0.001 {
                continue;
            }
            let bone_index = light.bone_index as usize;
            let local = skinner.transform_bone_point(bone_index, light.position);
            let position = [local.x, local.y, local.z];
            let diffuse = manager.get_light_diffuse_color(index);
            let intensity = manager.get_light_diffuse_intensity(index).max(0.0) * visibility;
            let color = [
                diffuse.r * intensity,
                diffuse.g * intensity,
                diffuse.b * intensity,
            ];
            let attenuation_start = manager.get_light_attenuation_start(index);
            let attenuation_end = manager.get_light_attenuation_end(index);
            let point = !matches!(
                light.light_type,
                wow_m2::chunks::light::M2LightType::Directional
            );
            sampled_lights.push(SampledLight {
                position,
                color,
                attenuation_start,
                attenuation_end,
                point,
            });
            if debug_markers {
                mesh.debug_markers.push(DebugMarker {
                    position,
                    color: [255, 230, 40],
                    size: 3.0,
                });
            }
        }
        for vertex in &mut mesh.vertices {
            let mut lit = [0.0_f32; 3];
            for light in &sampled_lights {
                let (position, color, attenuation_start, attenuation_end, point) = (
                    light.position,
                    light.color,
                    light.attenuation_start,
                    light.attenuation_end,
                    light.point,
                );
                if point {
                    let delta = [
                        position[0] - vertex.position[0],
                        position[1] - vertex.position[1],
                        position[2] - vertex.position[2],
                    ];
                    let distance = dot(delta, delta).sqrt();
                    let attenuation =
                        if attenuation_end > attenuation_start && attenuation_start >= 0.0 {
                            (1.0 - (distance - attenuation_start)
                                / (attenuation_end - attenuation_start))
                                .clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                    if attenuation <= 0.0 || distance <= 1e-6 {
                        continue;
                    }
                    let ndotl = (dot(vertex.normal, delta) / distance).max(0.0);
                    let weight = attenuation * ndotl;
                    for (channel, value) in lit.iter_mut().enumerate() {
                        *value += color[channel] * weight;
                    }
                } else {
                    let length = dot(position, position).sqrt();
                    let direction = if length > 1e-6 {
                        [
                            position[0] / length,
                            position[1] / length,
                            position[2] / length,
                        ]
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                    let ndotl = dot(vertex.normal, direction).max(0.0);
                    for (channel, value) in lit.iter_mut().enumerate() {
                        *value += color[channel] * ndotl;
                    }
                }
            }
            vertex.color = [
                lit[0].clamp(0.0, 2.0),
                lit[1].clamp(0.0, 2.0),
                lit[2].clamp(0.0, 2.0),
                1.0,
            ];
        }
        if debug_markers {
            for attachment in &model.attachments {
                let bone_index = if attachment.bone_index < 0 {
                    0
                } else {
                    attachment.bone_index as usize
                };
                let local = skinner.transform_bone_point(bone_index, attachment.position);
                mesh.debug_markers.push(DebugMarker {
                    position: [local.x, local.y, local.z],
                    color: [255, 80, 80],
                    size: 3.0,
                });
            }
            for camera in &model.cameras {
                let position = [
                    camera.position_base.x,
                    camera.position_base.y,
                    camera.position_base.z,
                ];
                let target = [
                    camera.target_position_base.x,
                    camera.target_position_base.y,
                    camera.target_position_base.z,
                ];
                mesh.debug_markers.push(DebugMarker {
                    position,
                    color: [80, 160, 255],
                    size: 3.0,
                });
                mesh.debug_segments.push(DebugSegment {
                    start: position,
                    end: target,
                    color: [80, 160, 255],
                });
            }
            for event in &model.events {
                let position = if event.bone_index >= 0 {
                    let local = skinner.transform_bone_point(
                        event.bone_index as usize,
                        wow_m2::common::C3Vector {
                            x: event.position[0],
                            y: event.position[1],
                            z: event.position[2],
                        },
                    );
                    [local.x, local.y, local.z]
                } else {
                    event.position
                };
                mesh.debug_markers.push(DebugMarker {
                    position,
                    color: [80, 255, 120],
                    size: 2.5,
                });
            }
        }
    }

    let tri_indices = skin.get_resolved_indices();
    let mut saw_batch = false;
    for batch in skin.batches() {
        let Some(submesh) = skin.submeshes().get(batch.skin_section_index as usize) else {
            continue;
        };
        saw_batch = true;
        let start = submesh.triangle_start as usize;
        let count = submesh.triangle_count as usize;
        if start + count > tri_indices.len() {
            continue;
        }
        let resolved = resolve_batch(model, batch, animation.as_ref());
        if !resolved.is_visible() {
            continue;
        }
        let Some(blend) = BlendOp::from_m2(resolved.blend_mode) else {
            continue;
        };
        let mut layers = Vec::with_capacity(resolved.layers.len());
        for layer in resolved.layers {
            let texture_name = texture_names
                .get(layer.texture_slot)
                .map(String::as_str)
                .unwrap_or("");
            let (texture, fallback) = load_texture(source, texture_name, layer.texture_slot);
            let mut mesh_layer =
                MeshLayer::new(texture, fallback, layer.mapping, layer.uv_transform);
            mesh_layer.clamp_s = false;
            mesh_layer.clamp_t = false;
            layers.push(mesh_layer);
        }
        let mut triangles = Vec::new();
        for chunk in tri_indices[start..start + count].as_chunks::<3>().0 {
            let a = chunk[0] as usize;
            let b = chunk[1] as usize;
            let c = chunk[2] as usize;
            if a < mesh.vertices.len() && b < mesh.vertices.len() && c < mesh.vertices.len() {
                triangles.push([a as u32, b as u32, c as u32]);
            }
        }
        if triangles.is_empty() || layers.is_empty() {
            continue;
        }
        let mut batch = MeshBatch::plain(triangles, layers, blend);
        batch.unlit = resolved.unlit;
        batch.two_sided = resolved.two_sided;
        batch.color = resolved.color;
        batch.alpha = resolved.alpha;
        batch.shader_id = resolved.shader_id;
        mesh.batches.push(batch);
    }
    if mesh.batches.is_empty() && !saw_batch && !mesh.vertices.is_empty() {
        let mut triangles = Vec::new();
        for chunk in tri_indices.as_chunks::<3>().0 {
            let a = chunk[0] as usize;
            let b = chunk[1] as usize;
            let c = chunk[2] as usize;
            if a < mesh.vertices.len() && b < mesh.vertices.len() && c < mesh.vertices.len() {
                triangles.push([a as u32, b as u32, c as u32]);
            }
        }
        if !triangles.is_empty() {
            let texture_name = texture_names.first().map(String::as_str).unwrap_or("");
            let (texture, fallback) = load_texture(source, texture_name, 0);
            mesh.batches.push(MeshBatch::plain(
                triangles,
                vec![MeshLayer::new(
                    texture,
                    fallback,
                    wow_m2::effects::TextureMapping::Uv0,
                    wow_m2::effects::UvTransform::identity(),
                )],
                BlendOp::Opaque,
            ));
        }
    }

    let seed = name.bytes().fold(17u64, |acc, byte| {
        acc.wrapping_mul(33).wrapping_add(u64::from(byte))
    });
    for particle in sample_particles_animated(model, animation.as_ref(), seed, time_ms, 256) {
        let Some(blend) = BlendOp::from_m2(particle.blend_mode) else {
            continue;
        };
        let texture_name = texture_names
            .get(particle.texture_slot)
            .map(String::as_str)
            .unwrap_or("");
        let (texture, fallback) = load_texture(source, texture_name, particle.texture_slot);
        mesh.particles.push(MeshParticle {
            position: particle.position,
            size: particle.size,
            size_y: particle.size_y,
            rotation: particle.rotation,
            uv_min: particle.uv_min,
            uv_max: particle.uv_max,
            color: particle.color,
            alpha: particle.alpha,
            texture,
            fallback,
            blend,
        });
    }
    for ribbon in sample_ribbons(
        model,
        bytes,
        base_animation.as_ref(),
        animation.as_ref(),
        time_ms,
    ) {
        let Some(blend) = BlendOp::from_m2(ribbon.blend_mode) else {
            continue;
        };
        let texture_name = texture_names
            .get(ribbon.texture_slot)
            .map(String::as_str)
            .unwrap_or("");
        let (texture, fallback) = load_texture(source, texture_name, ribbon.texture_slot);
        mesh.ribbons.push(MeshRibbon {
            start: ribbon.start,
            end: ribbon.end,
            half_width: ribbon.half_width,
            height_above: ribbon.height_above,
            height_below: ribbon.height_below,
            uv_start: ribbon.uv_start,
            uv_end: ribbon.uv_end,
            color: ribbon.color,
            alpha: ribbon.alpha,
            texture,
            fallback,
            blend,
        });
    }
    if mesh.batches.is_empty() && mesh.particles.is_empty() && mesh.ribbons.is_empty() {
        return None;
    }
    let (bounds_min, bounds_max) = template_bounds(&mesh);
    Some(M2Template {
        mesh,
        bounds_min,
        bounds_max,
    })
}

/// Append a template instance into a destination scene with a placement and
/// optional RGBA tint.
pub fn append_m2_instance(
    template: &M2Template,
    transform: ModelTransform,
    tint: [f32; 4],
    destination: &mut TexturedMesh,
) {
    let vertex_base = destination.vertices.len() as u32;
    let origin = transform.transform_point([0.0, 0.0, 0.0]);
    let mut billboard_map = Vec::with_capacity(template.mesh.billboards.len());
    for billboard in &template.mesh.billboards {
        let weight: f32 = billboard.parts.iter().map(|part| part.weight).sum();
        let transformed_base = transform.transform_point(billboard.base_position);
        let base_position = [
            transformed_base[0] - origin[0] * weight,
            transformed_base[1] - origin[1] * weight,
            transformed_base[2] - origin[2] * weight,
        ];
        let base_normal = transform.transform_normal(billboard.base_normal);
        billboard_map.push(destination.billboards.len() as u32);
        destination.billboards.push(BillboardVertex {
            base_position,
            base_normal,
            parts: billboard
                .parts
                .iter()
                .map(|part| BillboardPart {
                    mode: part.mode,
                    weight: part.weight,
                    anchor: transform.transform_point(part.anchor),
                    offset: transform.transform_vector(part.offset),
                    normal: transform.transform_normal(part.normal),
                })
                .collect(),
        });
    }
    for vertex in &template.mesh.vertices {
        let mut transformed = *vertex;
        transformed.position = transform.transform_point(vertex.position);
        transformed.normal = transform.transform_normal(vertex.normal);
        transformed.color[3] *= tint[3];
        if let Some(index) = vertex.billboard {
            transformed.billboard = billboard_map.get(index as usize).copied();
        }
        destination.vertices.push(transformed);
    }
    for batch in &template.mesh.batches {
        let mut copy = batch.clone();
        for triangle in &mut copy.triangles {
            for index in triangle {
                *index += vertex_base;
            }
        }
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        for layer in &mut copy.layers {
            let _ = &layer.texture;
        }
        destination.batches.push(copy);
    }
    for liquid in &template.mesh.liquids {
        let mut copy = liquid.clone();
        for position in &mut copy.positions {
            *position = transform.transform_point(*position);
        }
        destination.liquids.push(copy);
    }
    for particle in &template.mesh.particles {
        let mut copy = particle.clone();
        copy.position = transform.transform_point(particle.position);
        copy.size *= transform.scale;
        copy.size_y *= transform.scale;
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        destination.particles.push(copy);
    }
    for ribbon in &template.mesh.ribbons {
        let mut copy = ribbon.clone();
        copy.start = transform.transform_point(ribbon.start);
        copy.end = transform.transform_point(ribbon.end);
        copy.half_width *= transform.scale;
        copy.height_above *= transform.scale;
        copy.height_below *= transform.scale;
        for channel in 0..3 {
            copy.color[channel] *= tint[channel];
        }
        copy.alpha *= tint[3];
        destination.ribbons.push(copy);
    }
    for marker in &template.mesh.debug_markers {
        destination.debug_markers.push(DebugMarker {
            position: transform.transform_point(marker.position),
            color: marker.color,
            size: marker.size,
        });
    }
    for segment in &template.mesh.debug_segments {
        destination.debug_segments.push(DebugSegment {
            start: transform.transform_point(segment.start),
            end: transform.transform_point(segment.end),
            color: segment.color,
        });
    }
}
