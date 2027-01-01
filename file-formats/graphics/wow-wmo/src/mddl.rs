//! Pinned 1.60.1/71619 `MDDL` parser and MOGX callback evaluation
//! pipeline (`0x143a4ca50`, `0x143a4c2d0`, `0x143a4aed0`,
//! `0x143a4c800`, `0x141bd6820`, `0x141b34860`).
//!
//! The client parses a root `MDDL` payload into tagged element tables and
//! per-group node records, builds per-triangle sample slots from the MOGX
//! area vectors, evaluates each group's node/child stream into 12-byte
//! sample entries, sorts those entries, and optionally scales the vector
//! length by a DB2 field ratio. This module models that algebra with
//! explicit DB2 field input because the shipped table row is loaded from
//! runtime DB2 storage outside the WMO file.

use crate::chunks::MobaEntry;

/// `MDDL` container magic (`0xffdd` little-endian word at +0).
pub const MDDL_MAGIC: u16 = 0xffdd;
/// Highest `MDDL` magic version accepted by `0x143a4ca50`.
pub const MDDL_MAX_VERSION: u16 = 1;
/// Parser fallback density when the stored float is NaN.
pub const MDDL_DEFAULT_DENSITY: f32 = 1.0;
/// Area-to-sample multiplier at `0x143c0aaa4` (`0x40b0f27c`).
pub const MDDL_AREA_SAMPLE_SCALE: f32 = 5.529_6;
/// Stochastic-rounding maximum (`0x1443e2f58` = `4294967295.0`).
pub const MDDL_SAMPLE_FRACTION_MAX: f64 = 4_294_967_295.0;
/// Modulus for the element-tag acceptance roll (`(value >> 20) % 24`).
pub const MDDL_TAG_ROLL_MODULUS: u32 = 24;
/// Pinned 256-byte permutation table at `0x143c0a3d0`.
///
/// The client reads unaligned 32-bit little-endian windows at computed
/// byte indices `0..=251`; every window stays inside this 256-byte table.
pub const MDDL_MIX_TABLE: [u8; 256] = [
    0x8e, 0x14, 0x27, 0x99, 0xfd, 0xaa, 0xc7, 0x08, 0xd5, 0xe6, 0x3e, 0x1f, 0xf6, 0xbb, 0x55, 0xda,
    0x75, 0xa0, 0x4a, 0x6a, 0xe8, 0xbd, 0x97, 0xff, 0xde, 0x9b, 0xbc, 0x9f, 0x81, 0x8a, 0xa1, 0x46,
    0x6e, 0x0b, 0xe3, 0x63, 0x76, 0x7a, 0x6c, 0x5d, 0x88, 0xd3, 0x69, 0xca, 0xc3, 0x47, 0xb9, 0x25,
    0x83, 0xab, 0xa2, 0x3f, 0xa6, 0x41, 0x7c, 0xba, 0xe5, 0xac, 0x95, 0x01, 0x7e, 0xcf, 0x09, 0xc1,
    0xd9, 0x62, 0x70, 0x71, 0x8d, 0xdb, 0x05, 0x02, 0x24, 0x87, 0xef, 0x54, 0xc6, 0xd4, 0x37, 0x30,
    0xd0, 0x1b, 0xcb, 0x7b, 0xb8, 0xe4, 0xd8, 0xec, 0x49, 0xce, 0xad, 0xdc, 0x13, 0xa9, 0x94, 0xc4,
    0x8f, 0x39, 0xae, 0x0d, 0x18, 0x52, 0xdd, 0x0e, 0x78, 0xfa, 0xf5, 0x85, 0x58, 0xd2, 0xaf, 0x6d,
    0xa4, 0xb2, 0x53, 0x3b, 0x51, 0xa5, 0x50, 0xbe, 0xfc, 0x2d, 0xf4, 0x11, 0x48, 0x98, 0x16, 0xf1,
    0x86, 0xdf, 0x3d, 0x66, 0x5e, 0x44, 0x2e, 0x2f, 0x36, 0x07, 0x6b, 0x17, 0x8b, 0x29, 0x4c, 0xb6,
    0xe2, 0x89, 0x5f, 0xe7, 0xcd, 0xa7, 0x21, 0xe1, 0x4d, 0xc9, 0x65, 0xed, 0xfe, 0xee, 0x9c, 0x23,
    0x33, 0x7d, 0xb7, 0x04, 0x9e, 0x9a, 0x2a, 0x40, 0xb3, 0x10, 0x5b, 0xf3, 0x82, 0x77, 0x1c, 0x92,
    0x20, 0x4e, 0x1e, 0x57, 0x22, 0x72, 0x06, 0x8c, 0x67, 0x2c, 0x73, 0xfb, 0x59, 0xc2, 0x0a, 0xbf,
    0x79, 0x5c, 0xf9, 0x0c, 0x28, 0x1a, 0x12, 0x68, 0x74, 0x34, 0x19, 0x42, 0xb1, 0xc0, 0x84, 0xf8,
    0x38, 0xf0, 0x15, 0x9d, 0x60, 0xf2, 0x3a, 0x6f, 0xb4, 0x90, 0xeb, 0x91, 0x1d, 0x7f, 0x35, 0x61,
    0x5a, 0x32, 0x03, 0x56, 0xa3, 0xc5, 0x2b, 0x93, 0x80, 0x0f, 0x4b, 0x43, 0xf7, 0xa8, 0xe0, 0x3c,
    0x96, 0xd1, 0x64, 0x26, 0xd7, 0x45, 0xcc, 0x4f, 0xc8, 0xb0, 0xe9, 0xb5, 0x00, 0xd6, 0x31, 0xea,
];

/// Errors surfaced by the pinned `MDDL` parser and evaluator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MddlError {
    InvalidVersion(u16),
    NonFiniteDensity,
    Truncated,
    GroupIndexOutOfRange,
    InvalidNodeIndex(u16),
    InvalidBatchIndex(u16),
    InvalidTriangleIndex(u32),
    InvalidSampleIndex(u32),
    ZeroTotalWeight,
    AreaBatchCountMismatch,
}

/// One `(value, weight)` pair inside an `MDDL` element.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MddlPair {
    pub value: u32,
    pub weight: u8,
}

/// Parsed `MDDL` element record (client element size `0x28` bytes).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MddlElement {
    pub tag: u8,
    pub pairs: Vec<MddlPair>,
    pub total_weight: u32,
}

/// Parsed `MDDL` state (`root+0x3a8` payload fields).
#[derive(Debug, Clone, PartialEq)]
pub struct MddlState {
    pub data: Vec<u8>,
    pub size: u32,
    pub density: f32,
    pub flag: u8,
    pub version: u16,
    pub has_magic: bool,
    pub group_offsets: Vec<Option<u32>>,
    pub elements: Vec<MddlElement>,
}

fn read_u8(data: &[u8], pos: &mut usize) -> Result<u8, MddlError> {
    let value = *data.get(*pos).ok_or(MddlError::Truncated)?;
    *pos += 1;
    Ok(value)
}

fn read_u16(data: &[u8], pos: &mut usize) -> Result<u16, MddlError> {
    let end = pos.checked_add(2).ok_or(MddlError::Truncated)?;
    let bytes = data.get(*pos..end).ok_or(MddlError::Truncated)?;
    *pos = end;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], pos: &mut usize) -> Result<u32, MddlError> {
    let end = pos.checked_add(4).ok_or(MddlError::Truncated)?;
    let bytes = data.get(*pos..end).ok_or(MddlError::Truncated)?;
    *pos = end;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_f32(data: &[u8], pos: usize) -> Result<f32, MddlError> {
    let end = pos.checked_add(4).ok_or(MddlError::Truncated)?;
    let bytes = data.get(pos..end).ok_or(MddlError::Truncated)?;
    Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

impl MddlState {
    /// Parse an `MDDL` chunk as `0x143a4ca50` does.
    ///
    /// `group_count` is the root group count (`root+0x3d8`), used to
    /// allocate and validate the trailing per-group offset table.
    pub fn parse(data: &[u8], group_count: usize) -> Result<Self, MddlError> {
        let mut pos = 0usize;
        let first = read_u16(data, &mut pos)?;
        let (has_magic, version, density_pos, mut cursor) = if first == MDDL_MAGIC {
            let version = read_u16(data, &mut pos)?;
            if version > MDDL_MAX_VERSION {
                return Err(MddlError::InvalidVersion(version));
            }
            (true, version, 4usize, 8usize)
        } else {
            (false, 0u16, 0usize, 4usize)
        };
        let density = read_f32(data, density_pos)?;
        if density.is_nan() {
            return Err(MddlError::NonFiniteDensity);
        }
        let mut flag = 0u8;
        if has_magic && version >= 1 {
            flag = *data.get(cursor).ok_or(MddlError::Truncated)?;
            cursor += 1;
        }
        pos = cursor;
        let element_count = read_u16(data, &mut pos)? as usize;
        let mut elements = Vec::with_capacity(element_count);
        for _ in 0..element_count {
            let tag = read_u8(data, &mut pos)?;
            let pair_count = read_u8(data, &mut pos)? as usize;
            let mut pairs = Vec::with_capacity(pair_count);
            let mut total_weight = 0u32;
            for _ in 0..pair_count {
                let value = read_u32(data, &mut pos)?;
                let weight = read_u8(data, &mut pos)?;
                total_weight = total_weight.wrapping_add(u32::from(weight));
                pairs.push(MddlPair { value, weight });
            }
            elements.push(MddlElement {
                tag,
                pairs,
                total_weight,
            });
        }
        let mut group_offsets = vec![None; group_count];
        let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
        while pos < data.len() {
            let group = usize::from(read_u16(data, &mut pos)?);
            if group >= group_count {
                return Err(MddlError::GroupIndexOutOfRange);
            }
            let record_size = read_u32(data, &mut pos)? as usize;
            let payload_offset = pos;
            group_offsets[group] =
                Some(u32::try_from(payload_offset).map_err(|_| MddlError::Truncated)?);
            pos = payload_offset
                .checked_add(record_size)
                .ok_or(MddlError::Truncated)?;
            if pos > data.len() {
                return Err(MddlError::Truncated);
            }
        }
        Ok(Self {
            data: data.to_vec(),
            size,
            density,
            flag,
            version,
            has_magic,
            group_offsets,
            elements,
        })
    }
}

fn mix_index_b3(byte: u32) -> usize {
    if byte >= 4 {
        (byte - 4) as usize
    } else {
        (byte + 0xb8) as usize
    }
}

fn mix_index_b2(byte: u32) -> usize {
    if byte >= 12 {
        (byte - 12) as usize
    } else {
        (byte + 0xc8) as usize
    }
}

fn mix_index_b1(byte: u32) -> usize {
    if byte >= 24 {
        (byte - 24) as usize
    } else {
        (byte + 0xd4) as usize
    }
}

fn mix_index_b0(byte: u32) -> usize {
    if byte >= 28 {
        (byte - 28) as usize
    } else {
        (byte + 0xd8) as usize
    }
}

fn mix_word(index: usize) -> u32 {
    let bytes = &MDDL_MIX_TABLE[index..index + 4];
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// Seed the pinned 32-bit state (`0x143a38530`): returns `(value, rng)`.
#[must_use]
pub fn pinned_mddl_seed(key: u32) -> (u32, u32) {
    let high = ((u64::from(0x22b6_3cbfu32) * u64::from(key)) >> 32) as u32;
    let quotient = high >> 3;
    let r59 = key.wrapping_sub(quotient.wrapping_mul(0x3b));
    let high = ((u64::from(0x4325_c53fu32) * u64::from(key)) >> 32) as u32;
    let quotient = high >> 4;
    let r61 = key.wrapping_sub(quotient.wrapping_mul(0x3d));
    let mut packed = (r59 << 10) | (r61 << 2);
    let high = ((u64::from(0x3521_cfb3u32) * u64::from(key)) >> 32) as u32;
    let mut temp = key.wrapping_sub(high);
    temp >>= 1;
    temp = temp.wrapping_add(high);
    temp >>= 5;
    let r53 = key.wrapping_sub(temp.wrapping_mul(0x35));
    packed |= r53 << 18;
    let high = ((u64::from(0xae4c_415du32) * u64::from(key)) >> 32) as u32;
    let scale = high >> 5;
    let last = scale.wrapping_mul(0x11).wrapping_add(key);
    packed |= last << 26;
    (key, packed)
}

/// One pinned table mix (`0x1402e9ca0` / inner steps of `0x143a4c5e0`).
///
/// Returns `(new_rng_state, derived)`.
#[must_use]
pub fn pinned_mddl_mix_step(rng_state: u32) -> (u32, u32) {
    let b0 = rng_state & 0xff;
    let b1 = (rng_state >> 8) & 0xff;
    let b2 = (rng_state >> 16) & 0xff;
    let b3 = rng_state >> 24;
    let i3 = mix_index_b3(b3);
    let i2 = mix_index_b2(b2);
    let i1 = mix_index_b1(b1);
    let i0 = mix_index_b0(b0);
    let new_rng = ((i3 as u32) << 24) | ((i2 as u32) << 16) | ((i1 as u32) << 8) | (i0 as u32);
    let derived = mix_word(i3).rotate_right(31)
        ^ mix_word(i2).rotate_right(30)
        ^ mix_word(i1).rotate_right(29)
        ^ mix_word(i0);
    (new_rng, derived)
}

/// One pinned accumulator step: returns `(new_acc, new_rng_state)`.
#[must_use]
pub fn pinned_mddl_step_pair(acc: u32, rng_state: u32) -> (u32, u32) {
    let (new_rng, derived) = pinned_mddl_mix_step(rng_state);
    (acc.wrapping_add(derived), new_rng)
}

/// Per-triangle sample slot built by `0x143a4c2d0`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MddlTriangleSamples {
    pub base: u32,
    pub count: u32,
    pub hits: u32,
}

/// Per-batch sample slots from `0x143a4c2d0`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MddlBatchData {
    pub triangle_start: u32,
    pub triangles: Vec<MddlTriangleSamples>,
}

/// Output of `0x143a4c2d0`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MddlBuild {
    pub batches: Vec<MddlBatchData>,
    pub total_samples: u32,
}

/// Build per-triangle sample slots from MOGX triangle areas.
pub fn pinned_mddl_build(
    state: &MddlState,
    attribute: u16,
    batches: &[MobaEntry],
    areas: &[Vec<f32>],
) -> Result<MddlBuild, MddlError> {
    if areas.len() < batches.len() {
        return Err(MddlError::AreaBatchCountMismatch);
    }
    let density_sq = state.density * state.density;
    let mut running_total = 0u32;
    let mut batch_data = Vec::with_capacity(batches.len());
    for (batch_index, batch) in batches.iter().enumerate() {
        let triangle_start = batch.start_index / 3;
        let batch_areas = &areas[batch_index];
        let mut triangles = Vec::with_capacity(batch_areas.len());
        let key = ((u32::from(attribute)) << 16) | (batch_index as u32);
        let (mut acc, mut rng) = pinned_mddl_seed(key);
        for area in batch_areas {
            let (new_acc, new_rng) = pinned_mddl_step_pair(acc, rng);
            acc = new_acc;
            rng = new_rng;
            let scaled = (*area * MDDL_AREA_SAMPLE_SCALE) * density_sq;
            let fit = f64::from(scaled);
            let trunc = fit.trunc();
            let frac = fit - trunc;
            let threshold = frac * MDDL_SAMPLE_FRACTION_MAX;
            let q = trunc as i64;
            let count = if (acc as f64) < threshold { q + 1 } else { q };
            let count = count as u32;
            triangles.push(MddlTriangleSamples {
                base: running_total,
                count,
                hits: 0,
            });
            running_total = running_total.wrapping_add(count);
        }
        batch_data.push(MddlBatchData {
            triangle_start,
            triangles,
        });
    }
    Ok(MddlBuild {
        batches: batch_data,
        total_samples: running_total,
    })
}

/// Sorted 12-byte callback output entry (`0x141b34860` local vector).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MddlEntry {
    pub out0: u32,
    pub a: u16,
    pub b: u16,
    pub value: u32,
}

/// Tie-break hash from `0x143a4ca20` over the two `u16` fields.
#[must_use]
pub fn pinned_mddl_entry_hash(a: u16, b: u16) -> u32 {
    let mut value = u32::from(a) | (u32::from(b) << 16);
    value ^= value << 13;
    value ^= value >> 17;
    value ^= value << 5;
    value
}

impl MddlEntry {
    #[must_use]
    pub fn sort_hash(&self) -> u32 {
        pinned_mddl_entry_hash(self.a, self.b)
    }

    /// Low 24-bit detail-doodad ID consumed by `0x141b70ae0` and
    /// `0x141b6f78c`.
    #[must_use]
    pub fn doodad_id(&self) -> u32 {
        self.value & 0x00ff_ffff
    }

    #[must_use]
    pub fn to_bytes(&self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[0..4].copy_from_slice(&self.out0.to_le_bytes());
        out[4..6].copy_from_slice(&self.a.to_le_bytes());
        out[6..8].copy_from_slice(&self.b.to_le_bytes());
        out[8..12].copy_from_slice(&self.value.to_le_bytes());
        out
    }
}

/// FNV-1a 64 digest over sorted 12-byte entries in callback byte order.
#[must_use]
pub fn pinned_mddl_entry_digest(entries: &[MddlEntry]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for entry in entries {
        for byte in entry.to_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

/// FNV-1a 64 digest over per-triangle hit counters in batch order.
#[must_use]
pub fn pinned_mddl_hits_digest(hits: &[Vec<u32>]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for row in hits {
        for hit in row {
            for byte in hit.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }
    hash
}

/// Evaluation result of `0x143a4aed0` plus the sorted entry vector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MddlEvaluation {
    pub entries: Vec<MddlEntry>,
    pub emitted_total: u32,
    pub triangle_hits: Vec<Vec<u32>>,
}

struct EvalRng {
    value: u32,
    acc: u32,
    rng: u32,
    index: u32,
}

impl EvalRng {
    fn new(value: u32, key: u32, index: u32) -> Self {
        let (acc, rng) = pinned_mddl_seed(key);
        Self {
            value,
            acc,
            rng,
            index,
        }
    }

    fn advance(&mut self, target: u32) -> (u32, u16, u16) {
        let next = self.index.wrapping_add(1);
        if next < target {
            let mut remaining = target - next;
            while remaining != 0 {
                let (acc, rng) = pinned_mddl_step_pair(self.acc, self.rng);
                self.acc = acc;
                self.rng = rng;
                let (acc, rng) = pinned_mddl_step_pair(self.acc, self.rng);
                self.acc = acc;
                self.rng = rng;
                remaining -= 1;
            }
        }
        let (acc, rng) = pinned_mddl_step_pair(self.acc, self.rng);
        self.acc = acc;
        self.rng = rng;
        let first = self.acc as u16;
        let (acc, rng) = pinned_mddl_step_pair(self.acc, self.rng);
        self.acc = acc;
        self.rng = rng;
        let second = self.acc as u16;
        self.index = target;
        let sum = u32::from(first) + u32::from(second);
        let (a, b) = if sum <= 0xffff {
            (first, second)
        } else {
            (!first, !second)
        };
        (self.value, a, b)
    }
}

fn seed_key(area_bits_low16: u32, attribute: u16, count_low_byte: u32) -> u32 {
    let key = ((area_bits_low16.wrapping_add(u32::from(attribute) << 16)) << 8)
        .wrapping_add(count_low_byte);
    if key == 0 { 1 } else { key }
}

#[allow(clippy::too_many_arguments)]
fn sample_append(
    element: &MddlElement,
    attribute: u16,
    rng: &mut EvalRng,
    target: u32,
    entries: &mut Vec<MddlEntry>,
    emitted_total: &mut u32,
    hit: &mut u32,
) -> Result<(), MddlError> {
    let (out0, a, b) = rng.advance(target);
    let key = (u32::from(attribute) << 24)
        | (u32::from(b & 0xff) << 16)
        | (u32::from(a & 0xff) << 8)
        | (out0 & 0xff);
    let (acc, rng_state) = pinned_mddl_seed(key);
    let (value, _) = pinned_mddl_step_pair(acc, rng_state);
    let roll = (value >> 20) % MDDL_TAG_ROLL_MODULUS;
    if u32::from(element.tag) < roll {
        return Ok(());
    }
    if element.total_weight == 0 {
        return Err(MddlError::ZeroTotalWeight);
    }
    let remainder = value % element.total_weight;
    let mut cumulative = 0u32;
    let mut selected = None;
    for pair in &element.pairs {
        let next = cumulative.wrapping_add(u32::from(pair.weight));
        if remainder >= cumulative && remainder < next {
            selected = Some(pair.value);
            break;
        }
        cumulative = next;
    }
    let Some(pair_value) = selected else {
        return Ok(());
    };
    if pair_value == 0 {
        return Ok(());
    }
    entries.push(MddlEntry {
        out0,
        a,
        b,
        value: pair_value,
    });
    *hit = hit.wrapping_add(1);
    *emitted_total = emitted_total.wrapping_add(1);
    Ok(())
}

/// Evaluate one group's `MDDL` node/child stream (`0x143a4aed0`).
pub fn pinned_mddl_evaluate(
    state: &MddlState,
    group_index: u16,
    attribute: u16,
    build: &MddlBuild,
    areas: &[Vec<f32>],
) -> Result<MddlEvaluation, MddlError> {
    if areas.len() < build.batches.len() {
        return Err(MddlError::AreaBatchCountMismatch);
    }
    let offset = state
        .group_offsets
        .get(usize::from(group_index))
        .copied()
        .ok_or(MddlError::GroupIndexOutOfRange)?;
    let Some(offset) = offset else {
        return Ok(MddlEvaluation {
            triangle_hits: build
                .batches
                .iter()
                .map(|batch| vec![0u32; batch.triangles.len()])
                .collect(),
            ..MddlEvaluation::default()
        });
    };
    let data = &state.data;
    let mut pos = offset as usize;
    let mut entries = Vec::new();
    let mut emitted_total = 0u32;
    let mut hits: Vec<Vec<u32>> = build
        .batches
        .iter()
        .map(|batch| vec![0u32; batch.triangles.len()])
        .collect();
    let mut node_id = read_u16(data, &mut pos)?;
    if node_id == 0xffff {
        return Ok(MddlEvaluation {
            entries,
            emitted_total,
            triangle_hits: hits,
        });
    }
    loop {
        let element = state
            .elements
            .get(usize::from(node_id))
            .ok_or(MddlError::InvalidNodeIndex(node_id))?
            .clone();
        let mut child_word = read_u16(data, &mut pos)?;
        while child_word != 0xffff {
            let batch_index = child_word & 0x7fff;
            let mode1 = child_word & 0x8000 != 0;
            let batch = build
                .batches
                .get(usize::from(batch_index))
                .ok_or(MddlError::InvalidBatchIndex(batch_index))?;
            let batch_areas = &areas[usize::from(batch_index)];
            if batch_areas.len() < batch.triangles.len() {
                return Err(MddlError::AreaBatchCountMismatch);
            }
            if mode1 {
                for (tri_idx, triangle) in batch.triangles.iter().enumerate() {
                    let area_bits = batch_areas[tri_idx].to_bits() & 0xffff;
                    let key = seed_key(area_bits, attribute, triangle.count & 0xff);
                    let mut rng = EvalRng::new(
                        batch.triangle_start.wrapping_add(tri_idx as u32),
                        key,
                        triangle.base.wrapping_sub(1),
                    );
                    let hits_row = &mut hits[usize::from(batch_index)];
                    for sample_index in 0..triangle.count {
                        let target = triangle.base.wrapping_add(sample_index);
                        sample_append(
                            &element,
                            attribute,
                            &mut rng,
                            target,
                            &mut entries,
                            &mut emitted_total,
                            &mut hits_row[tri_idx],
                        )?;
                    }
                }
            } else {
                let mut block_base = 0u32;
                loop {
                    let outer = read_u8(data, &mut pos)?;
                    if outer == 0xff {
                        break;
                    }
                    if outer == 0x7f {
                        block_base = block_base.wrapping_add(127);
                        continue;
                    }
                    let tri_idx = u32::from(outer & 0x7f).wrapping_add(block_base);
                    let triangle = batch
                        .triangles
                        .get(tri_idx as usize)
                        .ok_or(MddlError::InvalidTriangleIndex(tri_idx))?;
                    let include = outer & 0x80 != 0;
                    let area_bits = batch_areas[tri_idx as usize].to_bits() & 0xffff;
                    let key = seed_key(area_bits, attribute, triangle.count & 0xff);
                    let mut rng = EvalRng::new(
                        batch.triangle_start.wrapping_add(tri_idx),
                        key,
                        triangle.base.wrapping_sub(1),
                    );
                    let mut sample_base = 0u32;
                    let mut previous = u32::MAX;
                    let hits_row = &mut hits[usize::from(batch_index)];
                    loop {
                        let code = read_u8(data, &mut pos)?;
                        if code == 0xff {
                            if !include {
                                let mut sample = previous.wrapping_add(1);
                                while sample < triangle.count {
                                    let target = triangle.base.wrapping_add(sample);
                                    sample_append(
                                        &element,
                                        attribute,
                                        &mut rng,
                                        target,
                                        &mut entries,
                                        &mut emitted_total,
                                        &mut hits_row[tri_idx as usize],
                                    )?;
                                    sample += 1;
                                }
                            }
                            break;
                        } else if code == 0xfe {
                            sample_base = sample_base.wrapping_add(254);
                        } else {
                            let sample_index = sample_base.wrapping_add(u32::from(code));
                            if sample_index >= triangle.count {
                                return Err(MddlError::InvalidSampleIndex(sample_index));
                            }
                            if include {
                                let target = triangle.base.wrapping_add(sample_index);
                                sample_append(
                                    &element,
                                    attribute,
                                    &mut rng,
                                    target,
                                    &mut entries,
                                    &mut emitted_total,
                                    &mut hits_row[tri_idx as usize],
                                )?;
                            } else {
                                let mut sample = previous.wrapping_add(1);
                                while sample < sample_index {
                                    let target = triangle.base.wrapping_add(sample);
                                    sample_append(
                                        &element,
                                        attribute,
                                        &mut rng,
                                        target,
                                        &mut entries,
                                        &mut emitted_total,
                                        &mut hits_row[tri_idx as usize],
                                    )?;
                                    sample += 1;
                                }
                                previous = sample_index;
                            }
                        }
                    }
                }
            }
            child_word = read_u16(data, &mut pos)?;
        }
        node_id = read_u16(data, &mut pos)?;
        if node_id == 0xffff {
            break;
        }
    }
    Ok(MddlEvaluation {
        entries,
        emitted_total,
        triangle_hits: hits,
    })
}

/// Sort callback entries as `0x141bd6820` does: value then entry hash.
pub fn pinned_mddl_sort_entries(entries: &mut [MddlEntry]) {
    entries.sort_by_key(|entry| (entry.value, entry.sort_hash()));
}

/// Result of the pinned DB2-field length scaling (`0x141b34860`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MddlDb2Scale {
    pub applied: bool,
    pub group_scale: Option<f32>,
    pub output_len: usize,
}

/// Apply the pinned DB2 field scaling with an explicit field-0 value.
#[must_use]
pub fn pinned_mddl_db2_scale(entry_count: usize, density: f32, field0: f32) -> MddlDb2Scale {
    if field0 >= density {
        return MddlDb2Scale {
            applied: false,
            group_scale: None,
            output_len: entry_count,
        };
    }
    let ratio = field0 / density;
    let ratio64 = f64::from(ratio);
    let scaled = (entry_count as f64 * ratio64) * ratio64;
    let output_len = if scaled.is_finite() && scaled >= 0.0 {
        scaled.trunc() as u64 as usize
    } else {
        0
    };
    MddlDb2Scale {
        applied: true,
        group_scale: Some(field0),
        output_len,
    }
}

/// Full callback pipeline output for one group.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MddlRun {
    pub group_present: bool,
    pub build: MddlBuild,
    pub evaluation: MddlEvaluation,
    pub sorted_entries: Vec<MddlEntry>,
    pub scale: MddlDb2Scale,
}

impl MddlRun {
    /// Entries left in `group+0x460` after the optional DB2 resize.
    #[must_use]
    pub fn final_entries(&self) -> &[MddlEntry] {
        if self.scale.applied && self.scale.output_len < self.sorted_entries.len() {
            &self.sorted_entries[..self.scale.output_len]
        } else {
            &self.sorted_entries
        }
    }
}

/// Run manager `0x143a4c800` plus the callback sort and optional DB2 scale.
pub fn pinned_mddl_run(
    state: &MddlState,
    group_index: u16,
    attribute: u16,
    batches: &[MobaEntry],
    areas: &[Vec<f32>],
    db2_field0: Option<f32>,
) -> Result<MddlRun, MddlError> {
    let group_offset = state
        .group_offsets
        .get(usize::from(group_index))
        .copied()
        .ok_or(MddlError::GroupIndexOutOfRange)?;
    if group_offset.is_none() {
        return Ok(MddlRun::default());
    }
    let build = pinned_mddl_build(state, attribute, batches, areas)?;
    let evaluation = pinned_mddl_evaluate(state, group_index, attribute, &build, areas)?;
    let mut sorted_entries = evaluation.entries.clone();
    pinned_mddl_sort_entries(&mut sorted_entries);
    let scale = if sorted_entries.is_empty() {
        MddlDb2Scale {
            applied: false,
            group_scale: None,
            output_len: 0,
        }
    } else if let Some(field0) = db2_field0 {
        pinned_mddl_db2_scale(sorted_entries.len(), state.density, field0)
    } else {
        MddlDb2Scale {
            applied: false,
            group_scale: None,
            output_len: sorted_entries.len(),
        }
    };
    Ok(MddlRun {
        group_present: true,
        build,
        evaluation,
        sorted_entries,
        scale,
    })
}

/// Decode one MDDL entry into the pinned barycentric surface placement
/// (`0x141b6f78c`).
///
/// `out0` indexes the group triangle stream, and the two `u16` fields
/// are barycentric weights for vertices 0 and 1 divided by `65535`;
/// vertex 2 receives `(65535 - a - b) / 65535`.
#[must_use]
pub fn pinned_mddl_detail_placement(
    indices: &[u16],
    positions: &[crate::chunks::MovtEntry],
    entry: &MddlEntry,
) -> Option<([f32; 3], [f32; 3])> {
    const SCALE: f32 = 1.0 / 65535.0;
    let triangle = entry.out0 as usize;
    let base = triangle.checked_mul(3)?;
    let i0 = usize::from(*indices.get(base)?);
    let i1 = usize::from(*indices.get(base + 1)?);
    let i2 = usize::from(*indices.get(base + 2)?);
    let p0 = positions.get(i0)?;
    let p1 = positions.get(i1)?;
    let p2 = positions.get(i2)?;
    let a = f32::from(entry.a) * SCALE;
    let b = f32::from(entry.b) * SCALE;
    let w_sum = 65535u32.saturating_sub(u32::from(entry.a) + u32::from(entry.b));
    let w = w_sum as f32 * SCALE;
    let position = [
        p0.x * a + p1.x * b + p2.x * w,
        p0.y * a + p1.y * b + p2.y * w,
        p0.z * a + p1.z * b + p2.z * w,
    ];
    let e1 = [p1.x - p0.x, p1.y - p0.y, p1.z - p0.z];
    let e2 = [p2.x - p0.x, p2.y - p0.y, p2.z - p0.z];
    let normal = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let len_sq = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
    let normal = if len_sq > 1.0e-12 {
        let inv = 1.0 / len_sq.sqrt();
        [normal[0] * inv, normal[1] * inv, normal[2] * inv]
    } else {
        [0.0, 0.0, 1.0]
    };
    Some((position, normal))
}

/// Per-entry detail-doodad variation recovered from the pinned render
/// consumer (`0x141b6f5c0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MddlDetailVariation {
    /// Interpolated `Size_variation_min..Size_variation_max` scale.
    pub size_scale: f32,
    /// Interpolated rotation angle in radians.
    pub rotation_radians: f32,
    /// Second RNG draw mapped to `[-1, 1)`; the client stores it in the
    /// 32-byte detail record at byte `+29`.
    pub signed_random: f32,
    /// `Pushscale` clamped to `[0, 1]`, matching the client's `+3` byte.
    pub push_scale: f32,
    /// Quantized `Pushscale` byte (`trunc(push_scale * 255)`).
    pub push_byte: u8,
    /// `Flags & 0x1` align-to-surface-normal bit.
    pub align_to_normal: bool,
    /// Quantized size byte (`trunc(size * 127.5)`).
    pub size_byte: u8,
    /// Quantized raw rotation byte (`trunc(angle * 255 / 2pi)`).
    pub rotation_byte: u8,
    /// Quantized signed random / wind-phase byte (`trunc(signed * 255.000015)`).
    pub random_byte: u8,
}

impl MddlDetailVariation {
    /// Persistent wind-phase angle recovered from record byte `+29`.
    #[must_use]
    pub fn wind_phase_radians(&self) -> f32 {
        f32::from(self.random_byte) * (std::f32::consts::TAU / 255.0)
    }
}

/// Detail instance orientation built from the pinned placement normal and
/// variation (`0x141b6f5c0`/`0x141b6f78c`).
///
/// `quaternion` is `[x, y, z, w]`, the product of the normal-align
/// quaternion and the Z rotation quaternion. For `Flags & 1` rows the
/// record stores the axis-angle representation of that product at bytes
/// `+24..+27`; for unflagged rows it stores the default +Z axis bytes
/// `127/127/255` and the raw rotation angle byte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MddlDetailOrientation {
    pub quaternion: [f32; 4],
    pub axis: [f32; 3],
    pub angle_radians: f32,
    pub axis_bytes: [u8; 3],
    pub angle_byte: u8,
    pub align_to_normal: bool,
}

fn mddl_quaternion_from_axis_angle(axis: [f32; 3], angle_radians: f32) -> [f32; 4] {
    let half = angle_radians * 0.5;
    let sin = half.sin();
    [axis[0] * sin, axis[1] * sin, axis[2] * sin, half.cos()]
}

fn mddl_quaternion_multiply(left: [f32; 4], right: [f32; 4]) -> [f32; 4] {
    [
        left[3] * right[0] + left[0] * right[3] + left[1] * right[2] - left[2] * right[1],
        left[3] * right[1] - left[0] * right[2] + left[1] * right[3] + left[2] * right[0],
        left[3] * right[2] + left[0] * right[1] - left[1] * right[0] + left[2] * right[3],
        left[3] * right[3] - left[0] * right[0] - left[1] * right[1] - left[2] * right[2],
    ]
}

fn mddl_encode_unit_vector(vector: [f32; 3]) -> [u8; 3] {
    [
        ((vector[0] + 1.0) * 127.5) as i32 as u8,
        ((vector[1] + 1.0) * 127.5) as i32 as u8,
        ((vector[2] + 1.0) * 127.5) as i32 as u8,
    ]
}

/// Replay the pinned detail orientation/axis-angle encoding from the
/// 0x20-byte record (`+24..+27`).
#[must_use]
pub fn pinned_mddl_detail_orientation(
    normal: [f32; 3],
    variation: &MddlDetailVariation,
) -> MddlDetailOrientation {
    const ROTATION_QUANT: f32 = 40.584_51;
    if variation.align_to_normal {
        let horizontal_sq = normal[0] * normal[0] + normal[1] * normal[1];
        let q_align = if horizontal_sq < 2.384_186e-7 {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            let inv = 1.0 / horizontal_sq.sqrt();
            let axis = [-normal[1] * inv, normal[0] * inv, 0.0];
            let angle = normal[2].clamp(-1.0, 1.0).acos();
            mddl_quaternion_from_axis_angle(axis, angle)
        };
        let half = variation.rotation_radians * 0.5;
        let q_rotation = [0.0, 0.0, half.sin(), half.cos()];
        let quaternion = mddl_quaternion_multiply(q_align, q_rotation);
        let xyz_sq = quaternion[0] * quaternion[0]
            + quaternion[1] * quaternion[1]
            + quaternion[2] * quaternion[2];
        let (axis, angle_radians) = if xyz_sq <= 0.0 {
            ([1.0, 0.0, 0.0], 0.0)
        } else {
            let inv = 1.0 / xyz_sq.sqrt();
            (
                [
                    quaternion[0] * inv,
                    quaternion[1] * inv,
                    quaternion[2] * inv,
                ],
                2.0 * quaternion[3].clamp(-1.0, 1.0).acos(),
            )
        };
        MddlDetailOrientation {
            quaternion,
            axis,
            angle_radians,
            axis_bytes: mddl_encode_unit_vector(axis),
            angle_byte: (angle_radians * ROTATION_QUANT) as i32 as u8,
            align_to_normal: true,
        }
    } else {
        let half = variation.rotation_radians * 0.5;
        let quaternion = [0.0, 0.0, half.sin(), half.cos()];
        MddlDetailOrientation {
            quaternion,
            axis: [0.0, 0.0, 1.0],
            angle_radians: variation.rotation_radians,
            axis_bytes: [127, 127, 255],
            angle_byte: (variation.rotation_radians * ROTATION_QUANT) as i32 as u8,
            align_to_normal: false,
        }
    }
}

/// Pinned detail vertex wind weight (`0x141b6f130`): `Animscale *
/// clamp(local_z * 2/3, 0, 1)`.
#[must_use]
pub fn pinned_mddl_detail_wind_weight(anim_scale: f32, local_z: f32) -> f32 {
    let wind = local_z * 0.666_666_7;
    let clamped = if wind >= 0.0 {
        if wind > 1.0 { 1.0 } else { wind }
    } else {
        0.0
    };
    anim_scale * clamped
}

/// Pinned detail vertex wind parameters (`0x141b6f130`) written to the
/// expanded detail stream `TEXCOORD1.xy` (VS `v2.xy`):
/// `x = if local_z > 0 { min(1.0, 1.25 / local_z) } else { 1.0 }`,
/// `y = Animscale * clamp(local_z * 2/3, 0, 1)`.
#[must_use]
pub fn pinned_mddl_detail_wind_vertex_params(anim_scale: f32, local_z: f32) -> [f32; 2] {
    let ratio = if local_z > 0.0 {
        (1.25 / local_z).min(1.0)
    } else {
        1.0
    };
    [ratio, pinned_mddl_detail_wind_weight(anim_scale, local_z)]
}

/// Replay the pinned per-entry detail-doodad variation consumer
/// (`0x141b6f5c0`).
///
/// The seed key reuses the MDDL evaluator entry key:
/// `(attribute & 0xff) << 24 | (b & 0xff) << 16 | (a & 0xff) << 8 |
/// (out0 & 0xff)`. Three successive mix draws produce the size factor,
/// signed random, and rotation angle. The rotation base mirrors the
/// client's `(2pi - max_rad) + pi` and `((2pi - min_rad) + pi) - base`
/// f32 expression order.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn pinned_mddl_detail_variation(
    attribute: u16,
    entry: &MddlEntry,
    size_variation_min: f32,
    size_variation_max: f32,
    rotation_variation_min: f32,
    rotation_variation_max: f32,
    push_scale: f32,
    align_to_normal: bool,
) -> MddlDetailVariation {
    const DEG_TO_RAD: f32 = 0.017_453_292;
    const SIZE_QUANT: f32 = 127.5;
    const ROTATION_QUANT: f32 = 40.584_51;
    const RANDOM_QUANT: f32 = 255.000_02;
    let key = (u32::from(attribute & 0xff) << 24)
        | (u32::from(entry.b & 0xff) << 16)
        | (u32::from(entry.a & 0xff) << 8)
        | (entry.out0 & 0xff);
    let (_value, rng) = pinned_mddl_seed(key);
    let (rng, draw1) = pinned_mddl_mix_step(rng);
    let rand1 = f32::from_bits(0x3f80_0000 | (draw1 & 0x007f_ffff));
    let size_scale = size_variation_min + (rand1 - 1.0) * (size_variation_max - size_variation_min);
    let (rng, draw2) = pinned_mddl_mix_step(rng);
    let rand2 = f32::from_bits(0x3f80_0000 | (draw2 & 0x007f_ffff));
    let signed_random = if (draw2 as i32) < 0 {
        2.0 - rand2
    } else {
        rand2 - 2.0
    };
    let (_rng, draw3) = pinned_mddl_mix_step(rng);
    let rand3 = f32::from_bits(0x3f80_0000 | (draw3 & 0x007f_ffff));
    let max_rad = rotation_variation_max * DEG_TO_RAD;
    let min_rad = rotation_variation_min * DEG_TO_RAD;
    let two_pi = 2.0 * std::f32::consts::PI;
    let rotation_base = (two_pi - max_rad) + std::f32::consts::PI;
    let rotation_span = ((two_pi - min_rad) + std::f32::consts::PI) - rotation_base;
    let rotation_radians = rotation_base + (rand3 - 1.0) * rotation_span;
    let push_scale = if push_scale.is_nan() || push_scale < 0.0 {
        0.0
    } else if push_scale > 1.0 {
        1.0
    } else {
        push_scale
    };
    MddlDetailVariation {
        size_scale,
        rotation_radians,
        signed_random,
        push_scale,
        push_byte: (push_scale * 255.0) as i32 as u8,
        align_to_normal,
        size_byte: (size_scale * SIZE_QUANT) as i32 as u8,
        rotation_byte: (rotation_radians * ROTATION_QUANT) as i32 as u8,
        random_byte: (signed_random * RANDOM_QUANT) as i32 as u8,
    }
}

impl crate::group_parser::WmoGroup {
    /// Run the pinned MDDL/MOGX callback pipeline for this group.
    pub fn pinned_mddl_run(
        &self,
        state: &MddlState,
        group_index: u16,
    ) -> Result<MddlRun, MddlError> {
        let attribute = self.pinned_mogx_attribute(group_index);
        let areas = self.pinned_mogx_batch_triangle_areas();
        pinned_mddl_run(
            state,
            group_index,
            attribute,
            &self.render_batches,
            &areas,
            None,
        )
    }

    /// Decode one MDDL entry into the pinned barycentric surface placement
    /// (`0x141b6f78c`).
    #[must_use]
    pub fn pinned_mddl_detail_placement(&self, entry: &MddlEntry) -> Option<([f32; 3], [f32; 3])> {
        pinned_mddl_detail_placement(&self.vertex_indices, &self.vertex_positions, entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(start_index: u32, count: u16) -> MobaEntry {
        MobaEntry {
            bounding_box_min: [0; 3],
            bounding_box_max: [0; 3],
            start_index,
            count,
            min_index: 0,
            max_index: 0,
            flags: 0,
            material_id: 0,
        }
    }

    fn encode_state_magic1(
        density: f32,
        flag: u8,
        elements: &[(u8, &[(u32, u8)])],
        records: &[(u16, &[u8])],
    ) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&MDDL_MAGIC.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&density.to_le_bytes());
        data.push(flag);
        data.extend_from_slice(&(elements.len() as u16).to_le_bytes());
        for (tag, pairs) in elements {
            data.push(*tag);
            data.push(pairs.len() as u8);
            for (value, weight) in *pairs {
                data.extend_from_slice(&value.to_le_bytes());
                data.push(*weight);
            }
        }
        for (group, payload) in records {
            data.extend_from_slice(&group.to_le_bytes());
            data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            data.extend_from_slice(payload);
        }
        data
    }

    #[test]
    fn seed_and_mix_match_pinned_vectors() {
        assert_eq!(pinned_mddl_seed(0), (0, 0));
        assert_eq!(pinned_mddl_seed(1), (1, 0x0404_0404));
        assert_eq!(pinned_mddl_seed(0x1234), (0x1234, 0x1cc4_e860));
        assert_eq!(pinned_mddl_mix_step(0), (0xb8c8_d4d8, 0x16be_8aa9));
        assert_eq!(pinned_mddl_mix_step(1), (0xb8c8_d4d9, 0x9ac4_f18d));
        assert_eq!(
            pinned_mddl_mix_step(0x0404_0404),
            (0x00cc_d8dc, 0x3e34_d163)
        );
    }

    #[test]
    fn parses_magic_and_group_records() {
        let payload = [
            0u16.to_le_bytes(),
            0xffffu16.to_le_bytes(),
            0xffffu16.to_le_bytes(),
        ]
        .concat();
        let data = encode_state_magic1(
            0.5,
            7,
            &[(5, &[(111, 1), (0, 1)]), (0, &[(222, 2)])],
            &[(1, &payload)],
        );
        let state = MddlState::parse(&data, 2).unwrap();
        assert!(state.has_magic);
        assert_eq!(state.version, 1);
        assert_eq!(state.density, 0.5);
        assert_eq!(state.flag, 7);
        assert_eq!(state.size, data.len() as u32);
        assert_eq!(state.elements.len(), 2);
        assert_eq!(state.elements[0].tag, 5);
        assert_eq!(state.elements[0].pairs.len(), 2);
        assert_eq!(
            state.elements[0].pairs[0],
            MddlPair {
                value: 111,
                weight: 1
            }
        );
        assert_eq!(state.elements[0].total_weight, 2);
        assert_eq!(state.elements[1].total_weight, 2);
        assert_eq!(state.group_offsets[0], None);
        assert!(state.group_offsets[1].is_some());
    }

    #[test]
    fn rejects_bad_version_nan_density_and_bad_group() {
        let mut bad_version = MDDL_MAGIC.to_le_bytes().to_vec();
        bad_version.extend_from_slice(&2u16.to_le_bytes());
        bad_version.extend_from_slice(&1.0f32.to_le_bytes());
        assert_eq!(
            MddlState::parse(&bad_version, 1),
            Err(MddlError::InvalidVersion(2))
        );

        let mut nan = MDDL_MAGIC.to_le_bytes().to_vec();
        nan.extend_from_slice(&1u16.to_le_bytes());
        nan.extend_from_slice(&f32::NAN.to_le_bytes());
        nan.push(0);
        nan.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(MddlState::parse(&nan, 1), Err(MddlError::NonFiniteDensity));

        let data = encode_state_magic1(1.0, 0, &[], &[(3, &[0xff, 0xff])]);
        assert_eq!(
            MddlState::parse(&data, 2),
            Err(MddlError::GroupIndexOutOfRange)
        );
    }

    #[test]
    fn db2_scale_matches_ratio_squared_and_threshold() {
        let scale = pinned_mddl_db2_scale(100, 1.0, 0.5);
        assert!(scale.applied);
        assert_eq!(scale.group_scale, Some(0.5));
        assert_eq!(scale.output_len, 25);
        let skip = pinned_mddl_db2_scale(100, 1.0, 1.0);
        assert!(!skip.applied);
        assert_eq!(skip.group_scale, None);
        assert_eq!(skip.output_len, 100);
        let skip2 = pinned_mddl_db2_scale(100, 1.0, 1.5);
        assert!(!skip2.applied);
        assert_eq!(skip2.output_len, 100);
        assert_eq!(pinned_mddl_entry_hash(0x1234, 0x5678), 0xd3e9_bd4b);
    }

    #[test]
    fn build_and_mode1_evaluate_small_pipeline() {
        let payload = [
            0u16.to_le_bytes(),
            0x8000u16.to_le_bytes(),
            0xffffu16.to_le_bytes(),
            0xffffu16.to_le_bytes(),
        ]
        .concat();
        let data = encode_state_magic1(
            1.0,
            0,
            &[(23, &[(123, 255)]), (23, &[(456, 255)])],
            &[(0, &payload)],
        );
        let state = MddlState::parse(&data, 1).unwrap();
        let batches = [batch(0, 3)];
        let areas = [vec![0.25f32]];
        let build = pinned_mddl_build(&state, 0, &batches, &areas).unwrap();
        assert_eq!(build.batches[0].triangle_start, 0);
        assert_eq!(build.batches[0].triangles.len(), 1);
        let count = build.batches[0].triangles[0].count;
        assert!(count > 0, "expected stochastic sample count");
        let eval = pinned_mddl_evaluate(&state, 0, 0, &build, &areas).unwrap();
        assert_eq!(eval.emitted_total as usize, eval.entries.len());
        assert!(eval.entries.iter().all(|entry| entry.value == 123));
        assert_eq!(eval.triangle_hits[0][0], eval.emitted_total);
        let mut sorted = eval.entries.clone();
        pinned_mddl_sort_entries(&mut sorted);
        assert!(sorted.windows(2).all(|pair| {
            (pair[0].value, pair[0].sort_hash()) <= (pair[1].value, pair[1].sort_hash())
        }));
    }

    #[test]
    fn mode0_include_and_exclude_streams_select_samples() {
        let include_payload = [
            &0u16.to_le_bytes()[..],
            &0u16.to_le_bytes()[..],
            &[0x80, 0x01, 0xff, 0xff][..],
            &0xffffu16.to_le_bytes()[..],
            &0xffffu16.to_le_bytes()[..],
        ]
        .concat();
        let exclude_payload = [
            &1u16.to_le_bytes()[..],
            &0u16.to_le_bytes()[..],
            &[0x00, 0x01, 0xff, 0xff][..],
            &0xffffu16.to_le_bytes()[..],
            &0xffffu16.to_le_bytes()[..],
        ]
        .concat();
        let data = encode_state_magic1(
            1.0,
            0,
            &[(23, &[(77, 255)]), (23, &[(88, 255)])],
            &[(0, &include_payload), (1, &exclude_payload)],
        );
        let state = MddlState::parse(&data, 2).unwrap();
        let batches = [batch(0, 3)];
        let areas = [vec![1.0f32]];
        let build = pinned_mddl_build(&state, 0, &batches, &areas).unwrap();
        let count = build.batches[0].triangles[0].count;
        assert!(count >= 2, "expected multiple sample slots, got {count}");
        let include = pinned_mddl_evaluate(&state, 0, 0, &build, &areas).unwrap();
        let exclude = pinned_mddl_evaluate(&state, 1, 0, &build, &areas).unwrap();
        assert_eq!(include.triangle_hits[0][0], 1);
        assert_eq!(exclude.triangle_hits[0][0], count - 1);
        assert!(include.entries.iter().all(|entry| entry.value == 77));
        assert!(exclude.entries.iter().all(|entry| entry.value == 88));
    }

    #[test]
    fn detail_placement_uses_pinned_barycentric_weights() {
        let indices = [0u16, 1, 2];
        let positions = [
            crate::chunks::MovtEntry {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            crate::chunks::MovtEntry {
                x: 2.0,
                y: 0.0,
                z: 0.0,
            },
            crate::chunks::MovtEntry {
                x: 0.0,
                y: 3.0,
                z: 0.0,
            },
        ];
        let p0 = pinned_mddl_detail_placement(
            &indices,
            &positions,
            &MddlEntry {
                out0: 0,
                a: 65535,
                b: 0,
                value: 9,
            },
        )
        .unwrap();
        assert!((p0.0[0]).abs() < 1e-4 && (p0.0[1]).abs() < 1e-4);
        let p1 = pinned_mddl_detail_placement(
            &indices,
            &positions,
            &MddlEntry {
                out0: 0,
                a: 0,
                b: 65535,
                value: 9,
            },
        )
        .unwrap();
        assert!((p1.0[0] - 2.0).abs() < 1e-4 && p1.0[1].abs() < 1e-4);
        let p2 = pinned_mddl_detail_placement(
            &indices,
            &positions,
            &MddlEntry {
                out0: 0,
                a: 0,
                b: 0,
                value: 9,
            },
        )
        .unwrap();
        assert!(p2.0[0].abs() < 1e-4 && (p2.0[1] - 3.0).abs() < 1e-4);
        assert!((p2.1[2] - 1.0).abs() < 1e-4);
        assert_eq!(
            MddlEntry {
                out0: 0,
                a: 0,
                b: 0,
                value: 0xff12_3456
            }
            .doodad_id(),
            0x12_3456
        );
        assert!(
            pinned_mddl_detail_placement(
                &indices,
                &positions,
                &MddlEntry {
                    out0: 5,
                    a: 0,
                    b: 0,
                    value: 1
                },
            )
            .is_none()
        );
    }

    #[test]
    fn detail_variation_matches_pinned_vectors() {
        let entry = MddlEntry {
            out0: 7,
            a: 0x1234,
            b: 0xabcd,
            value: 0,
        };
        let variation =
            pinned_mddl_detail_variation(0x1234, &entry, 0.67, 1.33, 0.0, 360.0, 1.0, true);
        assert!((variation.size_scale - 0.784_325_66).abs() < 1e-6);
        assert!((variation.rotation_radians - 5.597_128).abs() < 1e-6);
        assert!((variation.signed_random + 0.961_681_84).abs() < 1e-6);
        assert_eq!(variation.push_scale, 1.0);
        assert_eq!(variation.push_byte, 255);
        assert!(variation.align_to_normal);
        assert_eq!(variation.size_byte, 100);
        assert_eq!(variation.rotation_byte, 227);
        assert_eq!(variation.random_byte, 11);
        let zero_entry = MddlEntry {
            out0: 0,
            a: 0,
            b: 0,
            value: 0,
        };
        let zero = pinned_mddl_detail_variation(0, &zero_entry, 0.67, 1.33, 0.0, 360.0, 2.0, false);
        assert!((zero.size_scale - 0.992_480_4).abs() < 1e-6);
        assert!((zero.rotation_radians - 5.009_406).abs() < 1e-6);
        assert!((zero.signed_random - 0.037_179_112).abs() < 1e-6);
        assert_eq!(zero.push_scale, 1.0);
        assert_eq!(zero.push_byte, 255);
        assert_eq!(zero.size_byte, 126);
        assert_eq!(zero.rotation_byte, 203);
        assert_eq!(zero.random_byte, 9);
        let default_orientation = pinned_mddl_detail_orientation([0.0, 0.0, 1.0], &zero);
        assert_eq!(default_orientation.axis_bytes, [127, 127, 255]);
        assert_eq!(default_orientation.angle_byte, 203);
        assert_eq!(default_orientation.quaternion[0], 0.0);
        assert_eq!(default_orientation.quaternion[1], 0.0);
        let mut aligned =
            pinned_mddl_detail_variation(0, &zero_entry, 1.0, 1.0, 0.0, 0.0, 1.0, true);
        aligned.rotation_radians = 0.0;
        let x_orientation = pinned_mddl_detail_orientation([1.0, 0.0, 0.0], &aligned);
        assert_eq!(x_orientation.axis_bytes, [127, 255, 127]);
        assert_eq!(x_orientation.angle_byte, 63);
        assert!(x_orientation.axis[1] > 0.999);
        let normal: [f32; 3] = [0.2, -0.3, 0.9];
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let unit = [normal[0] / len, normal[1] / len, normal[2] / len];
        let orientation = pinned_mddl_detail_orientation(unit, &aligned);
        let q = orientation.quaternion;
        let rotate = |v: [f32; 3]| {
            let qv = [q[0], q[1], q[2]];
            let cross = |a: [f32; 3], b: [f32; 3]| {
                [
                    a[1] * b[2] - a[2] * b[1],
                    a[2] * b[0] - a[0] * b[2],
                    a[0] * b[1] - a[1] * b[0],
                ]
            };
            let uv = cross(qv, v);
            let uuv = cross(qv, uv);
            [
                v[0] + 2.0 * (q[3] * uv[0] + uuv[0]),
                v[1] + 2.0 * (q[3] * uv[1] + uuv[1]),
                v[2] + 2.0 * (q[3] * uv[2] + uuv[2]),
            ]
        };
        let rotated = rotate([0.0, 0.0, 1.0]);
        for axis in 0..3 {
            assert!((rotated[axis] - unit[axis]).abs() < 1.0e-5);
        }
        assert!((pinned_mddl_detail_wind_weight(1.0, 0.75) - 0.5).abs() < 1.0e-6);
        assert_eq!(pinned_mddl_detail_wind_weight(1.0, -0.5), 0.0);
        assert_eq!(pinned_mddl_detail_wind_weight(1.0, 2.0), 1.0);
        assert_eq!(pinned_mddl_detail_wind_vertex_params(1.0, -0.5), [1.0, 0.0]);
        let [ratio, weight] = pinned_mddl_detail_wind_vertex_params(0.5, 0.75);
        assert!((ratio - 1.0).abs() < 1.0e-6);
        assert!((weight - 0.25).abs() < 1.0e-6);
        let [ratio, weight] = pinned_mddl_detail_wind_vertex_params(1.0, 2.5);
        assert!((ratio - 0.5).abs() < 1.0e-6);
        assert!((weight - 1.0).abs() < 1.0e-6);
        assert!((zero.wind_phase_radians() - 9.0 * std::f32::consts::TAU / 255.0).abs() < 1.0e-6);
    }

    #[test]
    fn missing_group_offset_returns_empty_run() {
        let payload = [0xffffu16.to_le_bytes(), 0xffffu16.to_le_bytes()].concat();
        let data = encode_state_magic1(1.0, 0, &[], &[(1, &payload)]);
        let state = MddlState::parse(&data, 2).unwrap();
        let run = pinned_mddl_run(&state, 0, 0, &[batch(0, 3)], &[vec![1.0f32]], None).unwrap();
        assert!(!run.group_present);
        assert!(run.sorted_entries.is_empty());
        let present = pinned_mddl_run(&state, 1, 0, &[batch(0, 3)], &[vec![1.0f32]], None).unwrap();
        assert!(present.group_present);
        assert!(present.sorted_entries.is_empty());
    }
}
