//! Deterministic frame-stepped M2 particle and ribbon simulation.
//!
//! The update rules mirror the pinned 1.60.1 client routines:
//! - frame update scheduler `0x141a0e1c0` splits time at 0.1 s;
//! - spawn driver `0x141a0dac0` applies the movement fade (`bit 22` gate,
//!   `clamp(1 - (distance - 50) * 0.02, 0.25, 1)`), density gates and the
//!   continuous accumulator at emitter `+4`;
//! - motion update `0x141a0b2c0` integrates velocity/position, drag and tiny
//!   component clamps;
//! - ribbon update `0x1419732e0` ages the fixed 64-edge trail ring through
//!   `0x141a5ef30`, appends edges through `0x141a5d9c0`/`0x141a5f610`, and
//!   clamps edge lifetime to at least `0.25 s` (`0x141a5d620`).

use std::collections::VecDeque;

use crate::animation::{AnimationManager, AnimationSkinner};
use crate::chunks::material::M2BlendMode;
use crate::chunks::particle_emitter::M2ParticleEmitterType;
use crate::effects::{
    ParticleRng, ParticleSample, RibbonSample, animation_first_f32, curve3, curve_color,
    particle_track_f32, particle_uv_cell, read_u16_array, scale_particle_spawn_rate,
    transform_particle_direction, transform_particle_point,
};
use crate::model::{M2Model, ParticleTrackType};

/// Maximum sub-step length from the pinned `0x141a0e1c0` scheduler.
pub const PINNED_EFFECT_SUBSTEP_SECONDS: f32 = 0.1;
/// Ribbon trail ring capacity passed to `0x141a63200` (`edx = 0x40`).
pub const PINNED_RIBBON_EDGE_CAPACITY: usize = 64;
/// Minimum ribbon edge lifetime clamped by `maxss xmm6, 0.25`.
pub const PINNED_RIBBON_MIN_LIFETIME: f32 = 0.25;
/// Pinned continuous-spawn rate epsilon (`0x34800000` = 2^-22).
pub const PINNED_SPAWN_RATE_EPSILON: f32 = 2.384_185_8e-7;

/// Movement-distance spawn fade factor applied by `0x141a0dac0`.
///
/// Emitter flags bit 22 (`0x0040_0000`) skips the fade. Otherwise the factor
/// is `clamp(1 - (distance - 50) * 0.02, 0.25, 1.0)`.
#[must_use]
pub fn particle_spawn_fade(flags: u32, distance: f32) -> f32 {
    if flags & (1 << 22) != 0 {
        return 1.0;
    }
    (1.0 - (distance - 50.0) * 0.02).clamp(0.25, 1.0)
}

/// Pinned particle lifetime conversion from `0x141a11a50`/`0x141a11d50`.
///
/// `word` is the signed 16-bit lifetime key, scaled by `header_scale` and
/// `1/32768`, offset by `header_base`, multiplied by `owner_factor`, and
/// clamped to at least `0.001`.
#[must_use]
pub fn pinned_particle_lifetime(
    word: i16,
    header_scale: f32,
    header_base: f32,
    owner_factor: f32,
) -> f32 {
    let lifetime = (f32::from(word) * header_scale * 3.051_851e-5 + header_base) * owner_factor;
    lifetime.max(0.001)
}

/// Pinned motion kill check from `0x141a0b2c0`.
///
/// Flags bit 12 enables the check. With bit 9 set, it tests the dot product
/// of `position` and `old_velocity * dt`; with bit 9 clear, it tests
/// `position - emitter_origin` instead. A strictly positive dot removes the
/// particle (`al = 0`); zero or negative retains it.
#[must_use]
pub fn motion_kill_dot(
    flags: u64,
    position: [f32; 3],
    old_velocity: [f32; 3],
    dt: f32,
    emitter_origin: [f32; 3],
) -> bool {
    if flags & (1 << 12) == 0 {
        return false;
    }
    let dt_velocity = [
        old_velocity[0] * dt,
        old_velocity[1] * dt,
        old_velocity[2] * dt,
    ];
    let dot = if flags & (1 << 9) != 0 {
        position[0] * dt_velocity[0] + position[1] * dt_velocity[1] + position[2] * dt_velocity[2]
    } else {
        let relative = [
            position[0] - emitter_origin[0],
            position[1] - emitter_origin[1],
            position[2] - emitter_origin[2],
        ];
        relative[0] * dt_velocity[0] + relative[1] * dt_velocity[1] + relative[2] * dt_velocity[2]
    };
    dot > 0.0
}

/// Pinned high-force velocity delta from `0x141a0e3d0`/`0x141a0b2c0`.
///
/// Runtime flags bit 31 uses the emitter wind vector, scaled by
/// `dt * 0.5`. Bit 30 uses the scene global-wind callback; the standalone
/// simulator has no scene callback and returns zero for that branch. Flags
/// without either high bit skip the block entirely.
#[must_use]
pub fn high_force_velocity_delta(flags: u64, wind_vector: [f32; 3], dt: f32) -> [f32; 3] {
    if flags & 0xC000_0000 == 0 || flags & (1 << 30) != 0 {
        return [0.0; 3];
    }
    let scale = dt * 0.5;
    [
        wind_vector[0] * scale,
        wind_vector[1] * scale,
        wind_vector[2] * scale,
    ]
}

/// Pinned emitter-follow displacement from `0x141a0d3e0` and the
/// `0x141a0b2c0` bit-19 branch.
///
/// The client interpolates `follow_scale` at the emitter movement speed
/// (`|delta| / dt`) between `follow_speed1`/`follow_scale1` and
/// `follow_speed2`/`follow_scale2`, clamps the factor to `0..=1`, and scales
/// the emitter movement delta by that factor.
#[must_use]
pub fn emitter_follow_vector(
    delta: [f32; 3],
    frame_dt: f32,
    follow_speed1: f32,
    follow_scale1: f32,
    follow_speed2: f32,
    follow_scale2: f32,
) -> [f32; 3] {
    if !frame_dt.is_finite() || frame_dt <= 0.0 {
        return [0.0; 3];
    }
    let speed = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt() / frame_dt;
    let (slope, intercept) = if (follow_speed2 - follow_speed1).abs() > f32::EPSILON {
        let slope = (follow_scale2 - follow_scale1) / (follow_speed2 - follow_speed1);
        (slope, follow_scale1 - follow_speed1 * slope)
    } else {
        (0.0, follow_scale1)
    };
    let factor = (speed * slope + intercept).clamp(0.0, 1.0);
    [delta[0] * factor, delta[1] * factor, delta[2] * factor]
}

/// Pinned ribbon gravity bounds extension from `0x141a5ef30`.
///
/// The age/prune routine skips gravity below `9.536743e-7`, multiplies the
/// edge lifetime squared by `gravity * 1.5`, and extends the positive Z bound
/// only when the result is positive.
#[must_use]
pub fn ribbon_gravity_bounds_extension(edge_lifetime: f32, gravity: f32) -> f32 {
    if gravity.abs() < 9.536_743e-7 {
        return 0.0;
    }
    let extension = edge_lifetime * edge_lifetime * gravity * 1.5;
    extension.max(0.0)
}

/// Compute the pinned ribbon edge midpoint from `0x141a5d9c0`.
///
/// Top = `position + up * height_above`; bottom =
/// `position - up * height_below`; the stored centerline midpoint is
/// `position + up * (height_above - height_below) * 0.5`.
#[must_use]
pub fn ribbon_edge_center(
    position: [f32; 3],
    up: [f32; 3],
    height_above: f32,
    height_below: f32,
) -> [f32; 3] {
    let offset = (height_above - height_below) * 0.5;
    [
        position[0] + up[0] * offset,
        position[1] + up[1] * offset,
        position[2] + up[2] * offset,
    ]
}

/// Pinned ribbon edge half-width vector from `0x141a5d9c0`.
///
/// The top endpoint is `position + up * height_above` and the bottom is
/// `position - up * height_below`, so the half-vector from the edge midpoint
/// to either endpoint is `up * (height_above + height_below) * 0.5`.
#[must_use]
pub fn ribbon_edge_offset(up: [f32; 3], height_above: f32, height_below: f32) -> [f32; 3] {
    let half = (height_above + height_below) * 0.5;
    [up[0] * half, up[1] * half, up[2] * half]
}

/// Deterministic frame-stepped particle and ribbon simulation state.
#[derive(Debug, Clone)]
pub struct M2EffectSimulator {
    emitters: Vec<SimEmitter>,
    ribbons: Vec<RibbonSimState>,
    particles: Vec<SimParticle>,
    max_particles: usize,
}

#[derive(Debug, Clone)]
struct SimEmitter {
    accumulator: f32,
    flags: u64,
    rng: ParticleRng,
    previous_position: Option<[f32; 3]>,
    follow_vector: [f32; 3],
}

#[derive(Debug, Clone)]
struct SimParticle {
    emitter_index: usize,
    age: f32,
    lifetime: f32,
    position: [f32; 3],
    velocity: [f32; 3],
    drag: f32,
    gravity: f32,
    rotation0: f32,
    spin_speed: f32,
    scale_mult: [f32; 2],
    scale_keys: [f32; 3],
    color_keys: [[u8; 4]; 3],
    mid_point: f32,
    cell: u16,
    rows: u16,
    cols: u16,
    texture_slot: usize,
    blend_mode: M2BlendMode,
}

#[derive(Debug, Clone)]
struct RibbonSimState {
    edges: VecDeque<SimRibbonEdge>,
    gravity_bounds_extension: f32,
}

#[derive(Debug, Clone, Copy)]
struct SimRibbonEdge {
    center: [f32; 3],
    offset: [f32; 3],
    half_width: f32,
    remaining: f32,
}

impl M2EffectSimulator {
    /// Create an empty simulator seeded deterministically from `seed`.
    #[must_use]
    pub fn new(model: &M2Model, seed: u64) -> Self {
        let emitters = (0..model.particle_emitters.len())
            .map(|index| {
                let emitter_seed = seed ^ ((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                SimEmitter {
                    accumulator: 0.0,
                    flags: model
                        .particle_emitters
                        .get(index)
                        .map_or(0, |emitter| runtime_particle_flags(emitter.flags.bits())),
                    rng: ParticleRng::new(emitter_seed),
                    previous_position: None,
                    follow_vector: [0.0; 3],
                }
            })
            .collect();
        let ribbons = (0..model.ribbon_emitters.len())
            .map(|_| RibbonSimState {
                edges: VecDeque::new(),
                gravity_bounds_extension: 0.0,
            })
            .collect();
        Self {
            emitters,
            ribbons,
            particles: Vec::new(),
            max_particles: 256,
        }
    }

    /// Advance particles and ribbons by one frame of `dt_seconds`.
    pub fn step(
        &mut self,
        model: &M2Model,
        animation: Option<&AnimationManager>,
        dt_seconds: f32,
        density: f32,
        mt_density: f32,
        max_particles: usize,
    ) {
        if !dt_seconds.is_finite() || dt_seconds <= 0.0 {
            return;
        }
        self.max_particles = max_particles.max(1);
        let skinner = animation.map(AnimationSkinner::from_animation);
        self.step_ribbons(model, animation, &skinner, dt_seconds);
        self.step_particles(model, &skinner, dt_seconds, density, mt_density);
    }

    /// Number of live simulated particles.
    #[must_use]
    pub fn particle_count(&self) -> usize {
        self.particles.len()
    }

    /// Number of live ribbon edges across all emitters.
    #[must_use]
    pub fn ribbon_edge_count(&self) -> usize {
        self.ribbons.iter().map(|state| state.edges.len()).sum()
    }

    /// Continuous spawn accumulators for all particle emitters.
    #[must_use]
    pub fn emitter_accumulators(&self) -> Vec<f32> {
        self.emitters
            .iter()
            .map(|emitter| emitter.accumulator)
            .collect()
    }

    /// Pinned per-ribbon gravity bounds extensions computed by the age loop.
    #[must_use]
    pub fn ribbon_gravity_bounds_extensions(&self) -> Vec<f32> {
        self.ribbons
            .iter()
            .map(|state| state.gravity_bounds_extension)
            .collect()
    }

    /// Render-ready particle samples from the current simulation state.
    #[must_use]
    pub fn particle_samples(&self) -> Vec<ParticleSample> {
        let mut out = Vec::with_capacity(self.particles.len());
        for particle in &self.particles {
            let life_t = (particle.age / particle.lifetime.max(0.001)).clamp(0.0, 1.0);
            let (mut size_x, mut size_y) = if particle.scale_keys.iter().all(|&v| v <= 0.0) {
                (1.0, 1.0)
            } else {
                let scale = curve3(particle.scale_keys, particle.mid_point, life_t);
                (scale, scale)
            };
            size_x *= particle.scale_mult[0];
            size_y *= particle.scale_mult[1];
            let colors = if particle
                .color_keys
                .iter()
                .all(|c| c.iter().all(|&v| v == 0))
            {
                [[255, 255, 255, 255]; 3]
            } else {
                particle.color_keys
            };
            let color = curve_color(colors, particle.mid_point, life_t);
            // Input legacy color keys are BGRA; expose RGB.
            let rgb = [color[2], color[1], color[0]];
            let alpha = color[3];
            if alpha <= 0.001 || size_x <= 0.001 || size_y <= 0.001 {
                continue;
            }
            let (uv_min, uv_max) = particle_uv_cell(particle.rows, particle.cols, particle.cell);
            out.push(ParticleSample {
                position: particle.position,
                size: size_x,
                size_y,
                rotation: particle.rotation0 + particle.spin_speed * particle.age,
                uv_min,
                uv_max,
                color: rgb,
                alpha,
                texture_slot: particle.texture_slot,
                blend_mode: particle.blend_mode,
            });
        }
        out
    }

    /// Render-ready ribbon samples from the current trail edges.
    #[must_use]
    pub fn ribbon_samples(
        &self,
        model: &M2Model,
        data: &[u8],
        base_animation: Option<&AnimationManager>,
        animation: Option<&AnimationManager>,
    ) -> Vec<RibbonSample> {
        let mut segments = Vec::new();
        for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
            let Some(state) = self.ribbons.get(index) else {
                continue;
            };
            if state.edges.len() < 2 {
                continue;
            }
            let Some(visual) = ribbon_visual(model, data, ribbon, index, base_animation, animation)
            else {
                continue;
            };
            if visual.alpha <= 0.001 {
                continue;
            }
            let mut edges = Vec::with_capacity(state.edges.len());
            for edge in state.edges.iter().rev() {
                edges.push((edge.center, edge.offset, edge.half_width));
            }
            for pair in edges.windows(2) {
                let (start, start_offset, start_half_width) = pair[0];
                let (end, end_offset, end_half_width) = pair[1];
                let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
                let length_squared =
                    delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2];
                if length_squared.sqrt() < 1e-4 {
                    continue;
                }
                segments.push(RibbonSample {
                    start,
                    end,
                    start_offset,
                    end_offset,
                    half_width: (start_half_width + end_half_width) * 0.5,
                    height_above: visual.height_above,
                    height_below: visual.height_below,
                    uv_start: visual.uv_start,
                    uv_end: visual.uv_end,
                    color: visual.color,
                    alpha: visual.alpha,
                    texture_slot: visual.texture_slot,
                    blend_mode: visual.blend_mode,
                });
            }
        }
        segments
    }

    fn step_particles(
        &mut self,
        model: &M2Model,
        skinner: &Option<AnimationSkinner>,
        dt_seconds: f32,
        density: f32,
        mt_density: f32,
    ) {
        let substeps = (dt_seconds / PINNED_EFFECT_SUBSTEP_SECONDS).floor() as usize;
        let remainder = dt_seconds - substeps as f32 * PINNED_EFFECT_SUBSTEP_SECONDS;
        // Match `0x141a0e1c0`: bulk call at 0.1 s then remainder call.
        let emitter_origins = emitter_origins(model, skinner);
        if substeps > 0 {
            for emitter_index in 0..model.particle_emitters.len() {
                self.spawn_emitter(
                    model,
                    emitter_index,
                    skinner,
                    PINNED_EFFECT_SUBSTEP_SECONDS,
                    dt_seconds,
                    density,
                    mt_density,
                );
            }
            let follow_steps: Vec<[f32; 3]> = self
                .emitters
                .iter()
                .map(|emitter| {
                    let scale = 1.0 / (substeps as f32 + 1.0);
                    [
                        emitter.follow_vector[0] * scale,
                        emitter.follow_vector[1] * scale,
                        emitter.follow_vector[2] * scale,
                    ]
                })
                .collect();
            for _ in 0..substeps {
                self.update_particles(
                    model,
                    &emitter_origins,
                    &follow_steps,
                    PINNED_EFFECT_SUBSTEP_SECONDS,
                );
            }
            if remainder > 0.0 {
                for emitter_index in 0..model.particle_emitters.len() {
                    self.spawn_emitter(
                        model,
                        emitter_index,
                        skinner,
                        remainder,
                        dt_seconds,
                        density,
                        mt_density,
                    );
                }
                self.update_particles(model, &emitter_origins, &follow_steps, remainder);
            }
        } else if remainder > 0.0 {
            for emitter_index in 0..model.particle_emitters.len() {
                self.spawn_emitter(
                    model,
                    emitter_index,
                    skinner,
                    remainder,
                    dt_seconds,
                    density,
                    mt_density,
                );
            }
            let follow_steps: Vec<[f32; 3]> = self
                .emitters
                .iter()
                .map(|emitter| emitter.follow_vector)
                .collect();
            self.update_particles(model, &emitter_origins, &follow_steps, remainder);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_emitter(
        &mut self,
        model: &M2Model,
        emitter_index: usize,
        skinner: &Option<AnimationSkinner>,
        dt: f32,
        frame_dt: f32,
        density: f32,
        mt_density: f32,
    ) {
        let Some(emitter) = model.particle_emitters.get(emitter_index) else {
            return;
        };
        let Some(state) = self.emitters.get(emitter_index) else {
            return;
        };
        let base_position = transform_particle_point(
            skinner.as_ref(),
            emitter.bone_index,
            [emitter.position.x, emitter.position.y, emitter.position.z],
        );
        let delta = state.previous_position.map_or([0.0; 3], |previous| {
            [
                base_position[0] - previous[0],
                base_position[1] - previous[1],
                base_position[2] - previous[2],
            ]
        });
        let distance = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
        let follow_vector = emitter_follow_vector(
            delta,
            frame_dt,
            emitter.follow_speed1,
            emitter.follow_scale1,
            emitter.follow_speed2,
            emitter.follow_scale2,
        );
        let flags = state.flags;
        let lifespan = particle_track_f32(model, emitter_index, ParticleTrackType::Lifespan)
            .or_else(|| animation_first_f32(&emitter.lifespan_animation))
            .unwrap_or(emitter.lifetime)
            .max(0.001);
        let rate_base = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionRate)
            .or_else(|| animation_first_f32(&emitter.emission_rate_animation))
            .unwrap_or(emitter.emission_rate)
            .max(0.0);
        let multi_texture = emitter
            .texture_file_data_ids
            .as_ref()
            .is_some_and(|ids| ids.count > 0);
        let rate_scaled = scale_particle_spawn_rate(
            emitter.emitter_type,
            multi_texture,
            flags as u32,
            rate_base,
            density,
            mt_density,
        );
        let rate = rate_scaled * particle_spawn_fade(flags as u32, distance);

        let mut burst_count = 0usize;
        let mut continuous_count = 0usize;
        let mut new_accumulator = 0.0_f32;
        let state = &mut self.emitters[emitter_index];
        state.previous_position = Some(base_position);
        state.follow_vector = follow_vector;
        // Burst path: flags bits 0x40 and 0x2, floor(rate), then clear 0x40.
        if state.flags & 0x40 != 0 && state.flags & 2 != 0 {
            burst_count = rate.floor() as usize;
            state.flags &= !0x40;
        }
        // Continuous path: mask 0x1000_0003 all set, accumulator at +4.
        if state.flags & 0x1_0000_0003 == 0x1_0000_0003 && rate.abs() >= PINNED_SPAWN_RATE_EPSILON {
            state.accumulator += rate * dt;
            new_accumulator = state.accumulator;
            if state.accumulator >= 1.0 {
                continuous_count = state.accumulator.floor() as usize;
                state.accumulator -= continuous_count as f32;
                new_accumulator = state.accumulator;
            }
        }
        let _ = new_accumulator;
        let max_particles = self.max_particles;
        for _ in 0..burst_count {
            Self::spawn_particle(
                model,
                emitter_index,
                skinner,
                base_position,
                lifespan,
                &mut self.emitters,
                &mut self.particles,
                max_particles,
            );
        }
        let mut spawned = 0usize;
        for _ in 0..continuous_count {
            if self.particles.len() >= max_particles {
                break;
            }
            Self::spawn_particle(
                model,
                emitter_index,
                skinner,
                base_position,
                lifespan,
                &mut self.emitters,
                &mut self.particles,
                max_particles,
            );
            spawned += 1;
        }
        if spawned < continuous_count {
            // Pinned loop increments only for particles actually allocated;
            // retain the fractional remainder when the cap is reached.
            self.emitters[emitter_index].accumulator += (continuous_count - spawned) as f32;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_particle(
        model: &M2Model,
        emitter_index: usize,
        skinner: &Option<AnimationSkinner>,
        base_position: [f32; 3],
        lifespan: f32,
        emitters: &mut [SimEmitter],
        particles: &mut Vec<SimParticle>,
        max_particles: usize,
    ) {
        if particles.len() >= max_particles {
            return;
        }
        let Some(emitter) = model.particle_emitters.get(emitter_index) else {
            return;
        };
        let Some(state) = emitters.get_mut(emitter_index) else {
            return;
        };
        let texture_slot = emitter.texture_index as usize;
        if texture_slot >= model.textures.len() {
            return;
        }
        let speed = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionSpeed)
            .or_else(|| animation_first_f32(&emitter.emission_speed_animation))
            .unwrap_or(emitter.emission_velocity);
        let speed_variation =
            particle_track_f32(model, emitter_index, ParticleTrackType::SpeedVariation)
                .or_else(|| animation_first_f32(&emitter.speed_variation_animation))
                .unwrap_or(emitter.speed_variation);
        let vertical_range =
            particle_track_f32(model, emitter_index, ParticleTrackType::VerticalRange)
                .or_else(|| animation_first_f32(&emitter.vertical_range_animation))
                .unwrap_or(emitter.vertical_range);
        let gravity = particle_track_f32(model, emitter_index, ParticleTrackType::Gravity)
            .or_else(|| animation_first_f32(&emitter.gravity_animation))
            .unwrap_or(emitter.gravity);
        let area_length = particle_track_f32(model, emitter_index, ParticleTrackType::EmissionArea)
            .or_else(|| animation_first_f32(&emitter.emission_area_animation))
            .unwrap_or(emitter.emission_area_length);
        let area_width = particle_track_f32(model, emitter_index, ParticleTrackType::ZScale)
            .or_else(|| animation_first_f32(&emitter.z_scale_animation))
            .unwrap_or(emitter.emission_area_width)
            .max(0.0);
        let legacy_scales = if emitter.scale_values.iter().all(|&v| v <= 0.0) {
            [1.0, 1.0, 1.0]
        } else {
            emitter.scale_values
        };
        let legacy_colors = if emitter
            .color_values
            .iter()
            .all(|c| c.iter().all(|&v| v == 0))
        {
            [[255, 255, 255, 255]; 3]
        } else {
            emitter.color_values
        };
        let r0 = state.rng.unit();
        let r1 = state.rng.unit();
        let r2 = state.rng.unit();
        let r3 = state.rng.unit();
        let (spawn_offset, direction) = match emitter.emitter_type {
            M2ParticleEmitterType::Plane => {
                let plane_width = if area_width > 0.0 {
                    area_width
                } else {
                    area_length
                };
                let azimuth = r2 * std::f32::consts::TAU;
                let elevation = r3 * vertical_range;
                (
                    [(r0 - 0.5) * area_length, (r1 - 0.5) * plane_width, 0.0],
                    [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ],
                )
            }
            M2ParticleEmitterType::Sphere => {
                let elevation = r0 * vertical_range.max(0.001);
                let azimuth = r1 * std::f32::consts::TAU;
                let dir = [
                    elevation.cos() * azimuth.cos(),
                    elevation.cos() * azimuth.sin(),
                    elevation.sin(),
                ];
                let max_radius = area_width.max(area_length);
                let radius = if max_radius > 0.0 {
                    area_length + r2 * (max_radius - area_length)
                } else {
                    0.0
                };
                ([dir[0] * radius, dir[1] * radius, dir[2] * radius], dir)
            }
            _ => {
                let azimuth = r0 * std::f32::consts::TAU;
                let elevation = r1 * vertical_range;
                (
                    [0.0, 0.0, 0.0],
                    [
                        elevation.sin() * azimuth.cos(),
                        elevation.sin() * azimuth.sin(),
                        elevation.cos().abs(),
                    ],
                )
            }
        };
        let speed_scale = 1.0 + speed_variation * state.rng.signed();
        let velocity = [
            direction[0] * speed * speed_scale,
            direction[1] * speed * speed_scale,
            direction[2] * speed * speed_scale,
        ];
        let spawn_offset =
            transform_particle_direction(skinner.as_ref(), emitter.bone_index, spawn_offset);
        let velocity = transform_particle_direction(skinner.as_ref(), emitter.bone_index, velocity);
        let position = [
            base_position[0] + spawn_offset[0],
            base_position[1] + spawn_offset[1],
            base_position[2] + spawn_offset[2],
        ];
        let independent_scale_variation = emitter.flags.bits() & 0x80000 != 0;
        let mut scale_mult = [1.0_f32, 1.0_f32];
        if emitter.scale_vary.x != 0.0 || emitter.scale_vary.y != 0.0 {
            if independent_scale_variation {
                scale_mult[0] *= 1.0 + emitter.scale_vary.x * state.rng.signed();
                scale_mult[1] *= 1.0 + emitter.scale_vary.y * state.rng.signed();
            } else {
                let scale = 1.0 + emitter.scale_vary.x * state.rng.signed();
                scale_mult = [scale, scale];
            }
        }
        let mut rotation = emitter.base_spin;
        if emitter.base_spin_variation != 0.0 {
            rotation += emitter.base_spin_variation * state.rng.signed();
        }
        let mut spin_speed = emitter.spin_speed;
        if emitter.spin_speed_variation != 0.0 {
            spin_speed += emitter.spin_speed_variation * state.rng.signed();
        }
        let rows = emitter.texture_rows.max(1);
        let cols = emitter.texture_columns.max(1);
        let cells = u32::from(rows) * u32::from(cols);
        let cell = if cells > 1 && emitter.flags.bits() & 0x10000 != 0 {
            (state.rng.unit() * cells as f32).floor() as u16
        } else {
            0
        };
        let drag = emitter.drag;
        particles.push(SimParticle {
            emitter_index,
            age: 0.0,
            lifetime: lifespan.max(0.001),
            position,
            velocity,
            drag,
            gravity,
            rotation0: rotation,
            spin_speed,
            scale_mult,
            scale_keys: legacy_scales,
            color_keys: legacy_colors,
            mid_point: emitter.mid_point,
            cell,
            rows,
            cols,
            texture_slot,
            blend_mode: M2BlendMode::from_bits_retain(u16::from(emitter.blending_type)),
        });
    }

    fn update_particles(
        &mut self,
        model: &M2Model,
        origins: &[[f32; 3]],
        follow_steps: &[[f32; 3]],
        dt: f32,
    ) {
        let mut index = 0usize;
        while index < self.particles.len() {
            let emitter_index = self.particles[index].emitter_index;
            let flags = self
                .emitters
                .get(emitter_index)
                .map_or(0, |emitter| emitter.flags);
            let origin = origins.get(emitter_index).copied().unwrap_or([0.0; 3]);
            let follow = follow_steps.get(emitter_index).copied().unwrap_or([0.0; 3]);
            let wind_vector = model
                .particle_emitters
                .get(emitter_index)
                .map_or([0.0; 3], |emitter| emitter.wind_vector);
            let particle = &mut self.particles[index];
            particle.age += dt;
            if particle.age >= particle.lifetime {
                // Pinned `0x141a11a50` remove path: swap with tail and keep
                // the same index for the replacement.
                self.particles.swap_remove(index);
                continue;
            }
            if flags & (1 << 19) != 0 && 2.0 * dt < particle.age {
                particle.position[0] += follow[0];
                particle.position[1] += follow[1];
                particle.position[2] += follow[2];
            }
            let wind_delta = high_force_velocity_delta(flags, wind_vector, dt);
            for (velocity, delta) in particle.velocity.iter_mut().zip(wind_delta) {
                *velocity += delta;
                if velocity.abs() < 1e-8 {
                    *velocity = 0.0;
                }
            }
            let old_velocity = particle.velocity;
            integrate_particle(particle, dt);
            if motion_kill_dot(flags, particle.position, old_velocity, dt, origin) {
                self.particles.swap_remove(index);
                continue;
            }
            index += 1;
        }
    }

    fn step_ribbons(
        &mut self,
        model: &M2Model,
        animation: Option<&AnimationManager>,
        skinner: &Option<AnimationSkinner>,
        dt: f32,
    ) {
        for (index, ribbon) in model.ribbon_emitters.iter().enumerate() {
            let Some(state) = self.ribbons.get_mut(index) else {
                continue;
            };
            for edge in &mut state.edges {
                edge.remaining -= dt;
            }
            state.edges.retain(|edge| edge.remaining > 0.0);
            let Some(visual) = ribbon_visual(model, &[], ribbon, index, animation, animation)
            else {
                continue;
            };
            if visual.alpha <= 0.001 {
                continue;
            }
            let base_position = match skinner {
                Some(skinner) => {
                    let transformed =
                        skinner.transform_bone_point(ribbon.bone_index as usize, ribbon.position);
                    [transformed.x, transformed.y, transformed.z]
                }
                None => [ribbon.position.x, ribbon.position.y, ribbon.position.z],
            };
            let up = match skinner {
                Some(skinner) => {
                    let transformed = skinner.transform_bone_direction(
                        ribbon.bone_index as usize,
                        crate::common::C3Vector {
                            x: 0.0,
                            y: 0.0,
                            z: 1.0,
                        },
                    );
                    let direction = [transformed.x, transformed.y, transformed.z];
                    let length = (direction[0] * direction[0]
                        + direction[1] * direction[1]
                        + direction[2] * direction[2])
                        .sqrt();
                    if length > 1e-6 {
                        [
                            direction[0] / length,
                            direction[1] / length,
                            direction[2] / length,
                        ]
                    } else {
                        [0.0, 0.0, 1.0]
                    }
                }
                None => [0.0, 0.0, 1.0],
            };
            let center =
                ribbon_edge_center(base_position, up, visual.height_above, visual.height_below);
            let offset = ribbon_edge_offset(up, visual.height_above, visual.height_below);
            let duplicate = state.edges.back().is_some_and(|last| {
                let delta = [
                    center[0] - last.center[0],
                    center[1] - last.center[1],
                    center[2] - last.center[2],
                ];
                delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2] < 1e-8
            });
            if duplicate {
                continue;
            }
            let lifetime = ribbon.edge_lifetime.max(PINNED_RIBBON_MIN_LIFETIME);
            state.gravity_bounds_extension =
                ribbon_gravity_bounds_extension(lifetime, ribbon.gravity);
            state.edges.push_back(SimRibbonEdge {
                center,
                offset,
                half_width: ((visual.height_above + visual.height_below).max(0.01)) * 0.5,
                remaining: lifetime,
            });
            while state.edges.len() > PINNED_RIBBON_EDGE_CAPACITY {
                state.edges.pop_front();
            }
        }
    }
}

#[derive(Clone, Copy)]
struct RibbonVisual {
    uv_start: [f32; 2],
    uv_end: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    height_above: f32,
    height_below: f32,
    texture_slot: usize,
    blend_mode: M2BlendMode,
}

fn ribbon_visual(
    model: &M2Model,
    data: &[u8],
    ribbon: &crate::chunks::ribbon_emitter::M2RibbonEmitter,
    index: usize,
    base_animation: Option<&AnimationManager>,
    animation: Option<&AnimationManager>,
) -> Option<RibbonVisual> {
    let texture_indices = if data.is_empty() {
        Vec::new()
    } else {
        read_u16_array(data, &ribbon.texture_indices)
    };
    let material_indices = if data.is_empty() {
        Vec::new()
    } else {
        read_u16_array(data, &ribbon.material_indices)
    };
    let texture_slot = if texture_indices.is_empty() {
        0
    } else {
        texture_indices[0] as usize
    };
    if texture_slot >= model.textures.len() {
        return None;
    }
    let material_index = material_indices.first().copied().unwrap_or(0) as usize;
    let blend_mode = M2BlendMode::from_bits_retain(
        model
            .materials
            .get(material_index)
            .map_or(4, |material| material.blend_mode.bits()),
    );
    let (color, alpha, height_above, height_below) =
        if let (Some(_base), Some(anim)) = (base_animation, animation) {
            let c = anim.get_ribbon_color(index);
            let a = anim.get_ribbon_alpha(index) * anim.get_ribbon_visibility(index);
            (
                [c.r, c.g, c.b],
                a,
                anim.get_ribbon_height_above(index),
                anim.get_ribbon_height_below(index),
            )
        } else {
            let c = ribbon
                .color_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(crate::chunks::color_animation::M2Color {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                });
            let a = ribbon
                .alpha_animation
                .track
                .values
                .data
                .first()
                .map_or(1.0, |&value| f32::from(value) / 32767.0);
            let above = ribbon
                .height_above_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(0.0);
            let below = ribbon
                .height_below_animation
                .track
                .values
                .data
                .first()
                .copied()
                .unwrap_or(0.0);
            ([c.r, c.g, c.b], a, above, below)
        };
    let alpha = alpha.clamp(0.0, 1.0);
    let height_above = height_above.abs().max(0.0);
    let height_below = height_below.abs().max(0.0);
    let slot = animation.map_or(0, |anim| anim.get_ribbon_texture_slot(index));
    let rows = ribbon.texture_rows.max(1);
    let cols = ribbon.texture_cols.max(1);
    let slot = slot % rows.saturating_mul(cols).max(1);
    let cell_col = slot % cols;
    let cell_row = slot / cols;
    let u_min = cell_col as f32 / cols as f32;
    let u_max = (cell_col + 1) as f32 / cols as f32;
    let v_min = cell_row as f32 / rows as f32;
    let v_max = (cell_row + 1) as f32 / rows as f32;
    Some(RibbonVisual {
        uv_start: [u_min, v_min],
        uv_end: [u_max, v_max],
        color,
        alpha,
        height_above,
        height_below,
        texture_slot,
        blend_mode,
    })
}

fn integrate_particle(particle: &mut SimParticle, dt: f32) {
    // Pinned `0x141a0b2c0`: integrate velocity/position, then drag and clamp
    // components below 1e-8 to zero.
    let old_velocity = particle.velocity;
    let acceleration = [0.0, 0.0, -particle.gravity];
    for ((velocity, position), (old_velocity, acceleration)) in particle
        .velocity
        .iter_mut()
        .zip(particle.position.iter_mut())
        .zip(old_velocity.into_iter().zip(acceleration))
    {
        *velocity += acceleration * dt;
        *position += old_velocity * dt + 0.5 * acceleration * dt * dt;
    }
    let drag_dt = (particle.drag * dt).clamp(0.0, 1.0);
    for velocity in &mut particle.velocity {
        *velocity -= *velocity * drag_dt;
        if velocity.abs() < 1e-8 {
            *velocity = 0.0;
        }
    }
}

/// Translate 32-bit file emitter flags into the runtime 64-bit flag word
/// built by `0x14195aa89` (shared runtime bits 1/2/32, plus record mappings).
#[must_use]
pub fn runtime_particle_flags(file_flags: u32) -> u64 {
    let mut flags = 0x1_0000_0006_u64;
    if file_flags & 0x8000 == 0 {
        flags |= 1;
    }
    let mappings = [
        (0x10, 9),
        (0x40, 11),
        (0x20, 10),
        (0x800, 13),
        (0x1000, 14),
        (0x80, 12),
        (0x200, 16),
        (0x2000, 18),
        (0x4000, 19),
        (0x80000, 23),
        (0x2000000, 28),
        (0x4000000, 22),
        (0x8000000, 29),
        (0x20000, 2),
        (0x40000, 3),
        (0x400, 17),
        (0x2, 5),
        (0x4, 21),
    ];
    for (record_bit, runtime_bit) in mappings {
        if file_flags & record_bit != 0 {
            flags |= 1_u64 << runtime_bit;
        }
    }
    if file_flags & 0x8000_0000 != 0 {
        flags |= 1_u64 << 30;
    } else {
        flags |= 1_u64 << 31;
    }
    flags
}

fn emitter_origins(model: &M2Model, skinner: &Option<AnimationSkinner>) -> Vec<[f32; 3]> {
    model
        .particle_emitters
        .iter()
        .map(|emitter| {
            transform_particle_point(
                skinner.as_ref(),
                emitter.bone_index,
                [emitter.position.x, emitter.position.y, emitter.position.z],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_fade_matches_pinned_formula_and_flag_gate() {
        assert!((particle_spawn_fade(0, 50.0) - 1.0).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 62.5) - 0.75).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 200.0) - 0.25).abs() < 1e-6);
        assert!((particle_spawn_fade(0, 0.0) - 1.0).abs() < 1e-6);
        assert!((particle_spawn_fade(1 << 22, 200.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn pinned_lifetime_and_ribbon_limits_match_re() {
        assert!((pinned_particle_lifetime(0, 1.0, 0.5, 2.0) - 1.0).abs() < 1e-6);
        assert_eq!(pinned_particle_lifetime(i16::MIN, 1.0, 0.0, 1.0), 0.001);
        assert_eq!(PINNED_EFFECT_SUBSTEP_SECONDS, 0.1);
        assert_eq!(PINNED_RIBBON_EDGE_CAPACITY, 64);
        assert_eq!(PINNED_RIBBON_MIN_LIFETIME, 0.25);
    }

    #[test]
    fn motion_kill_dot_matches_pinned_bit12_and_bit9_branch() {
        let no_flag = 1 << 9;
        assert!(!motion_kill_dot(
            no_flag,
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [0.0, 0.0, 0.0]
        ));
        let bit12_bit9 = (1 << 12) | (1 << 9);
        assert!(motion_kill_dot(
            bit12_bit9,
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_bit9,
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_bit9,
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [0.0, 0.0, 0.0]
        ));
        let bit12_only = 1 << 12;
        assert!(motion_kill_dot(
            bit12_only,
            [11.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
        assert!(!motion_kill_dot(
            bit12_only,
            [9.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            1.0,
            [10.0, 0.0, 0.0]
        ));
    }

    #[test]
    fn ribbon_gravity_bounds_and_edge_center_match_pinned_math() {
        let extension = ribbon_gravity_bounds_extension(0.5, 4.0);
        assert!((extension - 1.5).abs() < 1e-6);
        assert_eq!(ribbon_gravity_bounds_extension(0.5, -4.0), 0.0);
        assert_eq!(ribbon_gravity_bounds_extension(0.5, 1e-8), 0.0);
        let center = ribbon_edge_center([1.0, 2.0, 3.0], [0.0, 0.0, 1.0], 0.75, 0.25);
        assert_eq!(center, [1.0, 2.0, 3.25]);
        let offset = ribbon_edge_offset([0.0, 0.0, 1.0], 0.75, 0.25);
        assert_eq!(offset, [0.0, 0.0, 0.5]);
    }

    #[test]
    fn high_force_and_follow_match_pinned_branches() {
        let wind = [2.0, -4.0, 6.0];
        assert_eq!(
            high_force_velocity_delta(1 << 31, wind, 0.5),
            [0.5, -1.0, 1.5]
        );
        assert_eq!(high_force_velocity_delta(1 << 30, wind, 0.5), [0.0; 3]);
        assert_eq!(high_force_velocity_delta(0, wind, 0.5), [0.0; 3]);
        let follow = emitter_follow_vector([7.0, 0.0, 0.0], 1.0, 2.5, 0.7, 7.0, 0.9);
        assert!((follow[0] - 6.3).abs() < 1e-5);
        assert_eq!(follow[1], 0.0);
        let clamped = emitter_follow_vector([100.0, 0.0, 0.0], 1.0, 2.5, 0.7, 7.0, 0.9);
        assert_eq!(clamped[0], 100.0);
        let parallel = emitter_follow_vector([4.0, 0.0, 0.0], 1.0, 5.0, 0.5, 5.0, 0.5);
        assert!((parallel[0] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn runtime_flags_map_continuous_and_effect_bits() {
        let base = runtime_particle_flags(0);
        assert_eq!(base & 0x1_0000_0003, 0x1_0000_0003);
        assert_eq!(base & (1 << 28), 0);
        assert_eq!(runtime_particle_flags(0x200_0000) & (1 << 28), 1 << 28);
        assert_eq!(runtime_particle_flags(0x400_0000) & (1 << 22), 1 << 22);
        assert_eq!(runtime_particle_flags(0x8000) & 1, 0);
        assert_eq!(runtime_particle_flags(0x800) & (1 << 13), 1 << 13);
    }
}
