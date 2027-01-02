//! Advanced rendering enhancement chunks for Legion+ M2 models
//!
//! Layouts follow the wowdev.wiki M2 chunk documentation. Fixed-size arrays in
//! chunks are addressed by `M2Array` headers whose offsets are relative to the
//! start of the chunk payload. Chunk payloads written by Blizzard align array
//! data to 16 bytes and pad the chunk payload to a 16-byte multiple; the
//! parsers respect any valid stored offset while writers emit that canonical
//! layout.

use std::io::{Read, Seek, Write};

use crate::chunks::infrastructure::ChunkReader;
use crate::chunks::phys::PhysicsData;
use crate::error::{M2Error, Result};
use crate::io_ext::WriteExt;

const ARRAY_ALIGNMENT: usize = 16;

fn read_chunk_payload<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Vec<u8>> {
    reader.seek_to_chunk_offset(0)?;
    let mut data = vec![0u8; reader.chunk_size() as usize];
    reader.read_exact(&mut data)?;
    Ok(data)
}

fn parse_array_header(payload: &[u8], label: &str) -> Result<(u32, u32)> {
    if payload.len() < 8 {
        return Err(M2Error::ParseError(format!(
            "{label} chunk too small for M2Array header: {} bytes",
            payload.len()
        )));
    }
    let count = u32::from_le_bytes(payload[0..4].try_into().unwrap());
    let offset = u32::from_le_bytes(payload[4..8].try_into().unwrap());
    Ok((count, offset))
}

fn array_bytes<'a>(
    payload: &'a [u8],
    count: u32,
    offset: u32,
    element_size: usize,
    label: &str,
) -> Result<&'a [u8]> {
    if count == 0 {
        return Ok(&[]);
    }
    let len = (count as usize)
        .checked_mul(element_size)
        .ok_or_else(|| M2Error::ParseError(format!("{label} array length overflow")))?;
    let start = offset as usize;
    let end = start
        .checked_add(len)
        .ok_or_else(|| M2Error::ParseError(format!("{label} array offset overflow")))?;
    payload.get(start..end).ok_or_else(|| {
        M2Error::ParseError(format!(
            "{label} array range {start}..{end} exceeds chunk size {}",
            payload.len()
        ))
    })
}

fn align_up(value: usize, alignment: usize) -> usize {
    (value + alignment - 1) & !(alignment - 1)
}

fn build_m2_array_payload(records: &[u8], count: u32) -> Result<Vec<u8>> {
    if count == 0 {
        return Ok(vec![0u8; 8]);
    }
    let mut payload = vec![0u8; ARRAY_ALIGNMENT];
    payload[0..4].copy_from_slice(&count.to_le_bytes());
    payload[4..8].copy_from_slice(&(ARRAY_ALIGNMENT as u32).to_le_bytes());
    payload.extend_from_slice(records);
    let padded = align_up(payload.len(), ARRAY_ALIGNMENT);
    payload.resize(padded, 0);
    Ok(payload)
}

fn build_m2_array_payload_from_items<T>(
    items: &[T],
    record_size: usize,
    mut write_item: impl FnMut(&mut Vec<u8>, &T) -> Result<()>,
) -> Result<Vec<u8>> {
    let expected = items.len().saturating_mul(record_size);
    let mut records = Vec::with_capacity(expected);
    for item in items {
        write_item(&mut records, item)?;
    }
    if records.len() != expected {
        return Err(M2Error::ValidationError(format!(
            "array record size {} does not match expected {}",
            records.len(),
            expected
        )));
    }
    build_m2_array_payload(
        &records,
        u32::try_from(items.len())
            .map_err(|_| M2Error::ValidationError("array count exceeds u32".to_string()))?,
    )
}

fn build_m2_array_payload_with_trailing(
    records: &[u8],
    count: u32,
    trailing: &[u8],
) -> Result<Vec<u8>> {
    if count == 0 && trailing.is_empty() {
        return Ok(vec![0u8; 8]);
    }
    let mut payload = vec![0u8; ARRAY_ALIGNMENT];
    payload[0..4].copy_from_slice(&count.to_le_bytes());
    payload[4..8].copy_from_slice(&(ARRAY_ALIGNMENT as u32).to_le_bytes());
    payload.extend_from_slice(records);
    payload.extend_from_slice(trailing);
    if trailing.is_empty() {
        let padded = align_up(payload.len(), ARRAY_ALIGNMENT);
        payload.resize(padded, 0);
    }
    Ok(payload)
}

/// A fixed-point half track used by `EXP2` alpha cutoff animations.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M2PartTrackFixed16 {
    /// Keyframe timestamps
    pub timestamps: Vec<i16>,
    /// Keyframe values
    pub values: Vec<i16>,
}

/// Extended particle record shared by `EXPT` and `EXP2`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtendedParticle {
    /// Z source offset
    pub z_source: f32,
    /// Color multiplier
    pub color_multiplier: f32,
    /// Alpha multiplier
    pub alpha_multiplier: f32,
    /// Per-particle alpha cutoff track (`EXP2` only)
    pub alpha_cutoff: Option<M2PartTrackFixed16>,
}

/// Extended particle data from `EXPT` (v1) or `EXP2` (v2).
#[derive(Debug, Clone, PartialEq)]
pub struct ExtendedParticleData {
    /// Version 1 for `EXPT`, 2 for `EXP2`
    pub version: u8,
    /// Particle records
    pub particles: Vec<ExtendedParticle>,
}

impl ExtendedParticleData {
    /// Parse `EXPT` (version 1) chunk payload.
    pub fn parse_expt<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if !payload.len().is_multiple_of(12) {
            return Err(M2Error::ParseError(format!(
                "EXPT chunk size {} is not a multiple of 12",
                payload.len()
            )));
        }
        let mut particles = Vec::with_capacity(payload.len() / 12);
        for record in payload.as_chunks::<12>().0 {
            particles.push(ExtendedParticle {
                z_source: f32::from_le_bytes(record[0..4].try_into().unwrap()),
                color_multiplier: f32::from_le_bytes(record[4..8].try_into().unwrap()),
                alpha_multiplier: f32::from_le_bytes(record[8..12].try_into().unwrap()),
                alpha_cutoff: None,
            });
        }
        Ok(Self {
            version: 1,
            particles,
        })
    }

    /// Parse `EXP2` (version 2) chunk payload.
    pub fn parse_exp2<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "EXP2")?;
        let records = array_bytes(&payload, count, offset, 28, "EXP2")?;
        let mut particles = Vec::with_capacity(count as usize);
        for record in records.as_chunks::<28>().0 {
            let z_source = f32::from_le_bytes(record[0..4].try_into().unwrap());
            let color_multiplier = f32::from_le_bytes(record[4..8].try_into().unwrap());
            let alpha_multiplier = f32::from_le_bytes(record[8..12].try_into().unwrap());
            let times_count = u32::from_le_bytes(record[12..16].try_into().unwrap());
            let times_offset = u32::from_le_bytes(record[16..20].try_into().unwrap());
            let values_count = u32::from_le_bytes(record[20..24].try_into().unwrap());
            let values_offset = u32::from_le_bytes(record[24..28].try_into().unwrap());

            let alpha_cutoff = if times_count == 0 && values_count == 0 {
                None
            } else {
                if times_count != values_count {
                    return Err(M2Error::ParseError(format!(
                        "EXP2 alpha cutoff timestamp count {} does not match value count {}",
                        times_count, values_count
                    )));
                }
                let times = array_bytes(
                    &payload,
                    times_count,
                    times_offset,
                    2,
                    "EXP2 alphaC cutoff times",
                )?;
                let values = array_bytes(
                    &payload,
                    values_count,
                    values_offset,
                    2,
                    "EXP2 alphaC cutoff values",
                )?;
                Some(M2PartTrackFixed16 {
                    timestamps: times
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|chunk| i16::from_le_bytes(*chunk))
                        .collect(),
                    values: values
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|chunk| i16::from_le_bytes(*chunk))
                        .collect(),
                })
            };

            particles.push(ExtendedParticle {
                z_source,
                color_multiplier,
                alpha_multiplier,
                alpha_cutoff,
            });
        }
        Ok(Self {
            version: 2,
            particles,
        })
    }

    /// Write `EXPT` or `EXP2` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        if self.version == 1 {
            for particle in &self.particles {
                if particle.alpha_cutoff.is_some() {
                    return Err(M2Error::ValidationError(
                        "EXPT particles cannot contain alpha cutoff tracks".to_string(),
                    ));
                }
                writer.write_f32_le(particle.z_source)?;
                writer.write_f32_le(particle.color_multiplier)?;
                writer.write_f32_le(particle.alpha_multiplier)?;
            }
            return Ok(());
        }
        if self.version != 2 {
            return Err(M2Error::ValidationError(format!(
                "unsupported extended particle version {}",
                self.version
            )));
        }
        if self.particles.is_empty() {
            writer.write_all(&0u32.to_le_bytes())?;
            writer.write_all(&0u32.to_le_bytes())?;
            return Ok(());
        }

        let count = u32::try_from(self.particles.len())
            .map_err(|_| M2Error::ValidationError("EXP2 particle count exceeds u32".to_string()))?;
        let records_offset = ARRAY_ALIGNMENT;
        let mut payload = vec![0u8; ARRAY_ALIGNMENT];
        payload[0..4].copy_from_slice(&count.to_le_bytes());
        payload[4..8].copy_from_slice(&(records_offset as u32).to_le_bytes());
        payload.resize(records_offset + self.particles.len() * 28, 0);

        let mut pending_tracks: Vec<(usize, &M2PartTrackFixed16)> = Vec::new();
        for (index, particle) in self.particles.iter().enumerate() {
            let base = records_offset + index * 28;
            payload[base..base + 4].copy_from_slice(&particle.z_source.to_le_bytes());
            payload[base + 4..base + 8].copy_from_slice(&particle.color_multiplier.to_le_bytes());
            payload[base + 8..base + 12].copy_from_slice(&particle.alpha_multiplier.to_le_bytes());
            if let Some(track) = &particle.alpha_cutoff {
                if track.timestamps.len() != track.values.len() {
                    return Err(M2Error::ValidationError(format!(
                        "EXP2 particle {} alpha cutoff timestamp/value count mismatch",
                        index
                    )));
                }
                let track_count = u32::try_from(track.timestamps.len()).map_err(|_| {
                    M2Error::ValidationError("EXP2 track count exceeds u32".to_string())
                })?;
                payload[base + 12..base + 16].copy_from_slice(&track_count.to_le_bytes());
                payload[base + 20..base + 24].copy_from_slice(&track_count.to_le_bytes());
                pending_tracks.push((base, track));
            }
        }

        for (base, track) in pending_tracks {
            let aligned = align_up(payload.len(), ARRAY_ALIGNMENT);
            payload.resize(aligned, 0);
            let times_offset = payload.len();
            payload[base + 16..base + 20].copy_from_slice(&(times_offset as u32).to_le_bytes());
            for value in &track.timestamps {
                payload.extend_from_slice(&value.to_le_bytes());
            }
            let aligned = align_up(payload.len(), ARRAY_ALIGNMENT);
            payload.resize(aligned, 0);

            let values_offset = payload.len();
            payload[base + 24..base + 28].copy_from_slice(&(values_offset as u32).to_le_bytes());
            for value in &track.values {
                payload.extend_from_slice(&value.to_le_bytes());
            }
            let aligned = align_up(payload.len(), ARRAY_ALIGNMENT);
            payload.resize(aligned, 0);
        }

        let padded = align_up(payload.len(), ARRAY_ALIGNMENT);
        payload.resize(padded, 0);
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// `TXAC` chunk: two unknown bytes per material plus particle emitter.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextureAnimationChunk {
    /// Raw two-byte records
    pub entries: Vec<[u8; 2]>,
}

impl TextureAnimationChunk {
    /// Parse `TXAC` chunk payload as an array of two-byte records.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if !payload.len().is_multiple_of(2) {
            return Err(M2Error::ParseError(format!(
                "TXAC chunk size {} is not a multiple of 2",
                payload.len()
            )));
        }
        Ok(Self {
            entries: payload.as_chunks::<2>().0.to_vec(),
        })
    }

    /// Write `TXAC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        for entry in &self.entries {
            writer.write_all(entry)?;
        }
        Ok(())
    }
}

/// `PGD1` chunk: one geoset per particle emitter.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParticleGeosetData {
    /// Geoset ID per particle emitter
    pub geosets: Vec<u16>,
}

impl ParticleGeosetData {
    /// Parse `PGD1` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "PGD1")?;
        let bytes = array_bytes(&payload, count, offset, 2, "PGD1")?;
        Ok(Self {
            geosets: bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u16::from_le_bytes(*chunk))
                .collect(),
        })
    }

    /// Write `PGD1` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let payload = build_m2_array_payload_from_items(&self.geosets, 2, |out, value| {
            out.extend_from_slice(&value.to_le_bytes());
            Ok(())
        })?;
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// `PABC` chunk: parent animation sequence lookup blacklist.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParentAnimationBlacklist {
    /// Animation sequence IDs present in the parent blacklist
    pub blacklisted_sequences: Vec<u16>,
}

impl ParentAnimationBlacklist {
    /// Parse `PABC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "PABC")?;
        let bytes = array_bytes(&payload, count, offset, 2, "PABC")?;
        Ok(Self {
            blacklisted_sequences: bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|chunk| u16::from_le_bytes(*chunk))
                .collect(),
        })
    }

    /// Write `PABC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let payload =
            build_m2_array_payload_from_items(&self.blacklisted_sequences, 2, |out, value| {
                out.extend_from_slice(&value.to_le_bytes());
                Ok(())
            })?;
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// A `M2TextureWeight` track descriptor stored in `PADC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextureWeight {
    /// Track interpolation type
    pub interpolation_type: u16,
    /// Global sequence or loop index
    pub global_sequence: u16,
    /// Outer timestamp array count
    pub timestamps_count: u32,
    /// Outer timestamp array offset
    pub timestamps_offset: u32,
    /// Outer value array count
    pub values_count: u32,
    /// Outer value array offset
    pub values_offset: u32,
}

/// `PADC` chunk: replacement parent texture weight tracks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParentAnimationData {
    /// Texture weight track descriptors
    pub texture_weights: Vec<TextureWeight>,
    /// Bytes following the descriptor array, preserved verbatim
    pub trailing_data: Vec<u8>,
}

impl ParentAnimationData {
    /// Parse `PADC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "PADC")?;
        let records = array_bytes(&payload, count, offset, 20, "PADC")?;
        let mut texture_weights = Vec::with_capacity(count as usize);
        for record in records.as_chunks::<20>().0 {
            texture_weights.push(TextureWeight {
                interpolation_type: u16::from_le_bytes(record[0..2].try_into().unwrap()),
                global_sequence: u16::from_le_bytes(record[2..4].try_into().unwrap()),
                timestamps_count: u32::from_le_bytes(record[4..8].try_into().unwrap()),
                timestamps_offset: u32::from_le_bytes(record[8..12].try_into().unwrap()),
                values_count: u32::from_le_bytes(record[12..16].try_into().unwrap()),
                values_offset: u32::from_le_bytes(record[16..20].try_into().unwrap()),
            });
        }
        let end = offset as usize + records.len();
        Ok(Self {
            texture_weights,
            trailing_data: payload.get(end..).unwrap_or_default().to_vec(),
        })
    }

    /// Write `PADC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let mut records = Vec::with_capacity(self.texture_weights.len() * 20);
        for track in &self.texture_weights {
            records.extend_from_slice(&track.interpolation_type.to_le_bytes());
            records.extend_from_slice(&track.global_sequence.to_le_bytes());
            records.extend_from_slice(&track.timestamps_count.to_le_bytes());
            records.extend_from_slice(&track.timestamps_offset.to_le_bytes());
            records.extend_from_slice(&track.values_count.to_le_bytes());
            records.extend_from_slice(&track.values_offset.to_le_bytes());
        }
        let count = u32::try_from(self.texture_weights.len())
            .map_err(|_| M2Error::ValidationError("PADC weight count exceeds u32".to_string()))?;
        let payload = build_m2_array_payload_with_trailing(&records, count, &self.trailing_data)?;
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// A `M2TrackBase` descriptor stored in `PEDC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParentEventTrack {
    /// Track interpolation type
    pub interpolation_type: u16,
    /// Global sequence or loop index
    pub global_sequence: u16,
    /// Sequence timestamp arrays count
    pub sequence_times_count: u32,
    /// Sequence timestamp arrays offset
    pub sequence_times_offset: u32,
}

/// One resolved timestamp-only parent event track from `PEDC`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResolvedParentEventTrack {
    /// Index into the parent event track array.
    pub index: usize,
    /// Track interpolation type field.
    pub interpolation_type: u16,
    /// Loop/global-sequence index; -1 means per-sequence playback.
    pub global_sequence: i16,
    /// Trigger timestamps in milliseconds per sequence index.
    pub sequence_times: Vec<Vec<u32>>,
}

impl ResolvedParentEventTrack {
    /// Trigger timestamps for one sequence.
    ///
    /// A track with a loop index (`!= -1`) uses timeline slot 0 for every
    /// sequence, matching the runtime event callback slot selection.
    #[must_use]
    pub fn timestamps_for_sequence(&self, sequence_index: usize) -> &[u32] {
        let slot = if self.global_sequence != -1 {
            0
        } else {
            sequence_index
        };
        self.sequence_times.get(slot).map_or(&[], Vec::as_slice)
    }
}

/// `PEDC` chunk: parent event timestamp tracks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParentEventData {
    /// Event track descriptors
    pub event_tracks: Vec<ParentEventTrack>,
    /// Resolved per-sequence timestamp arrays decoded from the chunk payload
    pub resolved_tracks: Vec<ResolvedParentEventTrack>,
    /// Bytes following the descriptor array, preserved verbatim
    pub trailing_data: Vec<u8>,
}

impl ParentEventData {
    /// Parse `PEDC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "PEDC")?;
        let records = array_bytes(&payload, count, offset, 12, "PEDC")?;
        let mut event_tracks = Vec::with_capacity(count as usize);
        for record in records.as_chunks::<12>().0 {
            event_tracks.push(ParentEventTrack {
                interpolation_type: u16::from_le_bytes(record[0..2].try_into().unwrap()),
                global_sequence: u16::from_le_bytes(record[2..4].try_into().unwrap()),
                sequence_times_count: u32::from_le_bytes(record[4..8].try_into().unwrap()),
                sequence_times_offset: u32::from_le_bytes(record[8..12].try_into().unwrap()),
            });
        }
        let mut resolved_tracks = Vec::with_capacity(event_tracks.len());
        for (index, track) in event_tracks.iter().enumerate() {
            let descriptor_bytes = array_bytes(
                &payload,
                track.sequence_times_count,
                track.sequence_times_offset,
                8,
                "PEDC sequence times",
            )?;
            let mut sequence_times = Vec::with_capacity(descriptor_bytes.len() / 8);
            for descriptor in descriptor_bytes.as_chunks::<8>().0 {
                let times_count = u32::from_le_bytes(descriptor[0..4].try_into().unwrap());
                let times_offset = u32::from_le_bytes(descriptor[4..8].try_into().unwrap());
                let times_bytes =
                    array_bytes(&payload, times_count, times_offset, 4, "PEDC timestamps")?;
                sequence_times.push(
                    times_bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|times| u32::from_le_bytes(*times))
                        .collect(),
                );
            }
            resolved_tracks.push(ResolvedParentEventTrack {
                index,
                interpolation_type: track.interpolation_type,
                global_sequence: track.global_sequence as i16,
                sequence_times,
            });
        }
        let end = offset as usize + records.len();
        Ok(Self {
            event_tracks,
            resolved_tracks,
            trailing_data: payload.get(end..).unwrap_or_default().to_vec(),
        })
    }

    /// Write `PEDC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let mut records = Vec::with_capacity(self.event_tracks.len() * 12);
        for track in &self.event_tracks {
            records.extend_from_slice(&track.interpolation_type.to_le_bytes());
            records.extend_from_slice(&track.global_sequence.to_le_bytes());
            records.extend_from_slice(&track.sequence_times_count.to_le_bytes());
            records.extend_from_slice(&track.sequence_times_offset.to_le_bytes());
        }
        let count = u32::try_from(self.event_tracks.len())
            .map_err(|_| M2Error::ValidationError("PEDC track count exceeds u32".to_string()))?;
        let payload = build_m2_array_payload_with_trailing(&records, count, &self.trailing_data)?;
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// `PSBC` sequence bounds entry (`M2Bounds`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SequenceBounds {
    /// Minimum bounds
    pub min_bounds: [f32; 3],
    /// Maximum bounds
    pub max_bounds: [f32; 3],
    /// Bounding sphere radius
    pub radius: f32,
}

/// `PSBC` chunk: parent sequence bounds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParentSequenceBounds {
    /// Per-sequence bounds
    pub sequence_bounds: Vec<SequenceBounds>,
}

impl ParentSequenceBounds {
    /// Parse `PSBC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (count, offset) = parse_array_header(&payload, "PSBC")?;
        let records = array_bytes(&payload, count, offset, 28, "PSBC")?;
        let mut sequence_bounds = Vec::with_capacity(count as usize);
        for record in records.as_chunks::<28>().0 {
            let read_vec = |offset: usize| -> [f32; 3] {
                [
                    f32::from_le_bytes(record[offset..offset + 4].try_into().unwrap()),
                    f32::from_le_bytes(record[offset + 4..offset + 8].try_into().unwrap()),
                    f32::from_le_bytes(record[offset + 8..offset + 12].try_into().unwrap()),
                ]
            };
            sequence_bounds.push(SequenceBounds {
                min_bounds: read_vec(0),
                max_bounds: read_vec(12),
                radius: f32::from_le_bytes(record[24..28].try_into().unwrap()),
            });
        }
        Ok(Self { sequence_bounds })
    }

    /// Write `PSBC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let payload = build_m2_array_payload_from_items(&self.sequence_bounds, 28, |out, b| {
            for value in b.min_bounds.iter().chain(b.max_bounds.iter()) {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.extend_from_slice(&b.radius.to_le_bytes());
            Ok(())
        })?;
        writer.write_all(&payload)?;
        Ok(())
    }
}

/// `WFV1`, `WFV2`, or `WFV3` waterfall payload.
///
/// WFV1 and WFV2 have no documented internal layout. WFV3 carries fixed float
/// data that is passed directly to the shader; the raw payload is preserved
/// until a renderer requires named fields.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterfallEffect {
    /// Chunk version (1, 2, or 3)
    pub version: u8,
    /// Exact chunk payload
    pub raw_data: Vec<u8>,
}

impl WaterfallEffect {
    /// Parse a waterfall chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>, version: u8) -> Result<Self> {
        if !(1..=3).contains(&version) {
            return Err(M2Error::ParseError(format!(
                "Unsupported waterfall effect version: {}",
                version
            )));
        }
        Ok(Self {
            version,
            raw_data: read_chunk_payload(reader)?,
        })
    }

    /// Write a waterfall chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_all(&self.raw_data)?;
        Ok(())
    }
}

/// One `EDGF` edge fade record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EdgeFadeEntry {
    /// Three leading float values (`_0x0[2]` and `_0x8`)
    pub values: [f32; 3],
    /// Twelve trailing opaque bytes (`_0xC[0xC]`)
    pub tail: [u8; 12],
}

/// `EDGF` chunk: per-batch edge fade records.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EdgeFadeData {
    /// Edge fade records
    pub entries: Vec<EdgeFadeEntry>,
}

impl EdgeFadeData {
    /// Parse `EDGF` chunk payload as 24-byte records.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if !payload.len().is_multiple_of(24) {
            return Err(M2Error::ParseError(format!(
                "EDGF chunk size {} is not a multiple of 24",
                payload.len()
            )));
        }
        let mut entries = Vec::with_capacity(payload.len() / 24);
        for record in payload.as_chunks::<24>().0 {
            entries.push(EdgeFadeEntry {
                values: [
                    f32::from_le_bytes(record[0..4].try_into().unwrap()),
                    f32::from_le_bytes(record[4..8].try_into().unwrap()),
                    f32::from_le_bytes(record[8..12].try_into().unwrap()),
                ],
                tail: record[12..24].try_into().unwrap(),
            });
        }
        Ok(Self { entries })
    }

    /// Write `EDGF` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        for entry in &self.entries {
            for value in entry.values {
                writer.write_f32_le(value)?;
            }
            writer.write_all(&entry.tail)?;
        }
        Ok(())
    }
}

/// `NERF` chunk: model alpha distance coefficients.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelAlphaData {
    /// Two distance coefficients
    pub coefs: [f32; 2],
}

impl ModelAlphaData {
    /// Parse `NERF` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if payload.len() != 8 {
            return Err(M2Error::ParseError(format!(
                "NERF chunk should be 8 bytes, got {}",
                payload.len()
            )));
        }
        Ok(Self {
            coefs: [
                f32::from_le_bytes(payload[0..4].try_into().unwrap()),
                f32::from_le_bytes(payload[4..8].try_into().unwrap()),
            ],
        })
    }

    /// Write `NERF` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_f32_le(self.coefs[0])?;
        writer.write_f32_le(self.coefs[1])?;
        Ok(())
    }
}

/// Client `DETL` record size. The 1.60.1 consumer indexes lights with a
/// 12-byte stride (`lea rax, [rdx + rdx*2]` then `lea rcx, [rcx + rax*4]`).
pub const DETL_RECORD_BYTES: usize = 12;

/// One `DETL` per-light record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DetlRecord {
    /// Light flags
    pub flags: u16,
    /// Shadow matrix scale as raw IEEE half-float bits
    pub scale_half: u16,
    /// Diffuse color multiplier as raw IEEE half-float bits
    pub diffuse_color_multiplier_half: u16,
    /// Unknown field at offset 0x06
    pub unknown0: u16,
    /// Unknown field at offset 0x08
    pub unknown1: u32,
}

/// `DETL` chunk: one lighting detail record per M2 light.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LightingDetails {
    /// Per-light records
    pub records: Vec<DetlRecord>,
}

impl LightingDetails {
    fn parse_payload(payload: &[u8], expected_count: Option<usize>) -> Result<Self> {
        let record_bytes = if let Some(count) = expected_count {
            let expected = count.checked_mul(DETL_RECORD_BYTES).ok_or_else(|| {
                M2Error::ParseError("DETL record count overflows byte length".to_string())
            })?;
            if count == 0 && !payload.is_empty() && payload.len().is_multiple_of(DETL_RECORD_BYTES)
            {
                payload.len()
            } else if payload.len() == expected {
                expected
            } else if payload.len() > expected
                && payload.len() <= expected + 15
                && payload[expected..].iter().all(|&byte| byte == 0)
            {
                // Real 1.60.1 chunks pad the packed 12-byte record array to a
                // 16-byte boundary (for one light: 12 record bytes + 4 zeros).
                expected
            } else {
                return Err(M2Error::ParseError(format!(
                    "DETL chunk size {} does not match {} records ({} bytes)",
                    payload.len(),
                    count,
                    expected
                )));
            }
        } else if payload.len().is_multiple_of(DETL_RECORD_BYTES) {
            payload.len()
        } else if payload.len().is_multiple_of(16)
            && payload
                .len()
                .checked_div(16)
                .and_then(|count| count.checked_mul(DETL_RECORD_BYTES))
                .is_some_and(|expected| {
                    expected <= payload.len() && payload[expected..].iter().all(|&byte| byte == 0)
                })
        {
            // Count-free parse fallback for a 16-byte aligned payload.
            (payload.len() / 16) * DETL_RECORD_BYTES
        } else {
            return Err(M2Error::ParseError(format!(
                "DETL chunk size {} does not match {DETL_RECORD_BYTES}-byte records",
                payload.len()
            )));
        };
        let mut records = Vec::with_capacity(record_bytes / DETL_RECORD_BYTES);
        for record in payload[..record_bytes].as_chunks::<DETL_RECORD_BYTES>().0 {
            records.push(DetlRecord {
                flags: u16::from_le_bytes(record[0..2].try_into().unwrap()),
                scale_half: u16::from_le_bytes(record[2..4].try_into().unwrap()),
                diffuse_color_multiplier_half: u16::from_le_bytes(record[4..6].try_into().unwrap()),
                unknown0: u16::from_le_bytes(record[6..8].try_into().unwrap()),
                unknown1: u32::from_le_bytes(record[8..12].try_into().unwrap()),
            });
        }
        Ok(Self { records })
    }

    /// Parse `DETL` chunk payload as packed 12-byte client records, accepting
    /// trailing zero alignment padding.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        Self::parse_payload(&payload, None)
    }

    /// Parse `DETL` chunk payload using the header light count, accepting
    /// trailing zero alignment padding up to 16 bytes.
    pub fn parse_with_count<R: Read + Seek>(
        reader: &mut ChunkReader<R>,
        count: usize,
    ) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        Self::parse_payload(&payload, Some(count))
    }

    /// Write `DETL` chunk payload as packed 12-byte client records.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        for record in &self.records {
            writer.write_u16_le(record.flags)?;
            writer.write_u16_le(record.scale_half)?;
            writer.write_u16_le(record.diffuse_color_multiplier_half)?;
            writer.write_u16_le(record.unknown0)?;
            writer.write_u32_le(record.unknown1)?;
        }
        Ok(())
    }
}

/// `RPID` chunk: recursive particle model FileDataIDs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecursiveParticleIds {
    /// FileDataIDs of models to load recursively
    pub model_ids: Vec<u32>,
}

impl RecursiveParticleIds {
    /// Parse `RPID` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if !payload.len().is_multiple_of(4) {
            return Err(M2Error::ParseError(format!(
                "RPID chunk size {} is not a multiple of 4",
                payload.len()
            )));
        }
        Ok(Self {
            model_ids: payload
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| u32::from_le_bytes(*chunk))
                .collect(),
        })
    }

    /// Write `RPID` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        for &id in &self.model_ids {
            writer.write_u32_le(id)?;
        }
        Ok(())
    }
}

/// `GPID` chunk: geometry particle model FileDataIDs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GeometryParticleIds {
    /// FileDataIDs of geometry models for particles
    pub model_ids: Vec<u32>,
}

impl GeometryParticleIds {
    /// Parse `GPID` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if !payload.len().is_multiple_of(4) {
            return Err(M2Error::ParseError(format!(
                "GPID chunk size {} is not a multiple of 4",
                payload.len()
            )));
        }
        Ok(Self {
            model_ids: payload
                .as_chunks::<4>()
                .0
                .iter()
                .map(|chunk| u32::from_le_bytes(*chunk))
                .collect(),
        })
    }

    /// Write `GPID` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        for &id in &self.model_ids {
            writer.write_u32_le(id)?;
        }
        Ok(())
    }
}

/// `DBOC` chunk payload (unknown purpose).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DbocChunk {
    /// Exact chunk payload
    pub data: Vec<u8>,
}

impl DbocChunk {
    /// Parse `DBOC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        Ok(Self {
            data: read_chunk_payload(reader)?,
        })
    }

    /// Write `DBOC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_all(&self.data)?;
        Ok(())
    }
}

/// `AFRA` chunk payload (not observed in shipped clients).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AfraChunk {
    /// Exact chunk payload
    pub data: Vec<u8>,
}

impl AfraChunk {
    /// Parse `AFRA` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        Ok(Self {
            data: read_chunk_payload(reader)?,
        })
    }

    /// Write `AFRA` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_all(&self.data)?;
        Ok(())
    }
}

/// `DPIV` chunk payload (unknown purpose, observed as 32 bytes).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DpivChunk {
    /// Exact chunk payload
    pub data: Vec<u8>,
}

impl DpivChunk {
    /// Parse `DPIV` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        Ok(Self {
            data: read_chunk_payload(reader)?,
        })
    }

    /// Write `DPIV` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        writer.write_all(&self.data)?;
        Ok(())
    }
}

/// `PCOL` chunk: collision mesh with offset-addressed arrays.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CollisionMeshData {
    /// Vertex position count
    pub vertex_pos_count: u32,
    /// Vertex position offset
    pub vertex_pos_offset: u32,
    /// Face normal count
    pub face_norm_count: u32,
    /// Face normal offset
    pub face_norm_offset: u32,
    /// Index count
    pub index_count: u32,
    /// Index offset
    pub index_offset: u32,
    /// Flags count
    pub flags_count: u32,
    /// Flags offset
    pub flags_offset: u32,
    /// Vertex positions
    pub vertex_positions: Vec<[f32; 3]>,
    /// Face normals
    pub face_normals: Vec<[f32; 3]>,
    /// Indices
    pub indices: Vec<u16>,
    /// Flags
    pub flags: Vec<u16>,
}

fn parse_vec3_array(payload: &[u8], count: u32, offset: u32, label: &str) -> Result<Vec<[f32; 3]>> {
    let bytes = array_bytes(payload, count, offset, 12, label)?;
    Ok(bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|chunk| {
            [
                f32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                f32::from_le_bytes(chunk[8..12].try_into().unwrap()),
            ]
        })
        .collect())
}

fn parse_u16_array(payload: &[u8], count: u32, offset: u32, label: &str) -> Result<Vec<u16>> {
    let bytes = array_bytes(payload, count, offset, 2, label)?;
    Ok(bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| u16::from_le_bytes(*chunk))
        .collect())
}

impl CollisionMeshData {
    /// Parse `PCOL` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        if payload.len() < 32 {
            return Err(M2Error::ParseError(format!(
                "PCOL chunk too small for header: {} bytes",
                payload.len()
            )));
        }
        let mut header = [0u32; 8];
        for (i, value) in header.iter_mut().enumerate() {
            let base = i * 4;
            *value = u32::from_le_bytes(payload[base..base + 4].try_into().unwrap());
        }
        let vertex_positions =
            parse_vec3_array(&payload, header[0], header[1], "PCOL vertex positions")?;
        let face_normals = parse_vec3_array(&payload, header[2], header[3], "PCOL face normals")?;
        let indices = parse_u16_array(&payload, header[4], header[5], "PCOL indices")?;
        let flags = parse_u16_array(&payload, header[6], header[7], "PCOL flags")?;

        Ok(Self {
            vertex_pos_count: header[0],
            vertex_pos_offset: header[1],
            face_norm_count: header[2],
            face_norm_offset: header[3],
            index_count: header[4],
            index_offset: header[5],
            flags_count: header[6],
            flags_offset: header[7],
            vertex_positions,
            face_normals,
            indices,
            flags,
        })
    }

    /// Write `PCOL` chunk payload with offsets matching the emitted arrays.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        let vertex_count = u32::try_from(self.vertex_positions.len())
            .map_err(|_| M2Error::ValidationError("PCOL vertex count exceeds u32".to_string()))?;
        let face_count = u32::try_from(self.face_normals.len())
            .map_err(|_| M2Error::ValidationError("PCOL face count exceeds u32".to_string()))?;
        let index_count = u32::try_from(self.indices.len())
            .map_err(|_| M2Error::ValidationError("PCOL index count exceeds u32".to_string()))?;
        let flags_count = u32::try_from(self.flags.len())
            .map_err(|_| M2Error::ValidationError("PCOL flags count exceeds u32".to_string()))?;

        let vertex_pos_offset = 32u32;
        let face_norm_offset = vertex_pos_offset
            .checked_add(vertex_count.checked_mul(12).ok_or_else(|| {
                M2Error::ValidationError("PCOL vertex data size overflow".to_string())
            })?)
            .ok_or_else(|| M2Error::ValidationError("PCOL offset overflow".to_string()))?;
        let index_offset = face_norm_offset
            .checked_add(face_count.checked_mul(12).ok_or_else(|| {
                M2Error::ValidationError("PCOL normal data size overflow".to_string())
            })?)
            .ok_or_else(|| M2Error::ValidationError("PCOL offset overflow".to_string()))?;
        let flags_offset = index_offset
            .checked_add(index_count.checked_mul(2).ok_or_else(|| {
                M2Error::ValidationError("PCOL index data size overflow".to_string())
            })?)
            .ok_or_else(|| M2Error::ValidationError("PCOL offset overflow".to_string()))?;

        writer.write_u32_le(vertex_count)?;
        writer.write_u32_le(vertex_pos_offset)?;
        writer.write_u32_le(face_count)?;
        writer.write_u32_le(face_norm_offset)?;
        writer.write_u32_le(index_count)?;
        writer.write_u32_le(index_offset)?;
        writer.write_u32_le(flags_count)?;
        writer.write_u32_le(flags_offset)?;

        for position in &self.vertex_positions {
            for value in position {
                writer.write_f32_le(*value)?;
            }
        }
        for normal in &self.face_normals {
            for value in normal {
                writer.write_f32_le(*value)?;
            }
        }
        for index in &self.indices {
            writer.write_u16_le(*index)?;
        }
        for flag in &self.flags {
            writer.write_u16_le(*flag)?;
        }
        Ok(())
    }
}

/// `PFDC` chunk: inline `.phys` payload padded to a multiple of 16 bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct PhysicsFileDataChunk {
    /// Parsed `.phys` data
    pub physics: PhysicsData,
    /// Trailing zero padding preserved for round-trips
    pub padding: Vec<u8>,
}

impl PhysicsFileDataChunk {
    /// Parse `PFDC` chunk payload.
    pub fn parse<R: Read + Seek>(reader: &mut ChunkReader<R>) -> Result<Self> {
        let payload = read_chunk_payload(reader)?;
        let (physics, padding) = PhysicsData::parse_with_trailing_padding(&payload)?;
        Ok(Self {
            physics,
            padding: padding.to_vec(),
        })
    }

    /// Write `PFDC` chunk payload.
    pub fn write<W: Write>(&self, writer: &mut W) -> Result<()> {
        self.physics.write(writer)?;
        writer.write_all(&self.padding)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::infrastructure::ChunkHeader;
    use std::io::Cursor;

    fn reader(payload: &[u8], magic: [u8; 4]) -> ChunkReader<Cursor<Vec<u8>>> {
        let header = ChunkHeader {
            magic,
            size: payload.len() as u32,
        };
        ChunkReader::new(Cursor::new(payload.to_vec()), header).unwrap()
    }

    #[test]
    fn test_exp2_roundtrip_with_alpha_cutoff() {
        let input = ExtendedParticleData {
            version: 2,
            particles: vec![ExtendedParticle {
                z_source: 2.0,
                color_multiplier: 1.0,
                alpha_multiplier: 1.0,
                alpha_cutoff: Some(M2PartTrackFixed16 {
                    timestamps: vec![-1, 100],
                    values: vec![0, 16384],
                }),
            }],
        };
        let mut data = Vec::new();
        input.write(&mut data).unwrap();
        assert_eq!(data.len(), 80);
        let parsed = ExtendedParticleData::parse_exp2(&mut reader(&data, *b"EXP2")).unwrap();
        assert_eq!(parsed.particles.len(), 1);
        let track = parsed.particles[0].alpha_cutoff.as_ref().unwrap();
        assert_eq!(track.timestamps, vec![-1, 100]);
        assert_eq!(track.values, vec![0, 16384]);
        let mut roundtrip = Vec::new();
        parsed.write(&mut roundtrip).unwrap();
        assert_eq!(roundtrip, data);
    }

    #[test]
    fn test_exp2_empty_particle_matches_padded_layout() {
        let input = ExtendedParticleData {
            version: 2,
            particles: vec![ExtendedParticle {
                z_source: 0.0,
                color_multiplier: 1.0,
                alpha_multiplier: 1.0,
                alpha_cutoff: None,
            }],
        };
        let mut data = Vec::new();
        input.write(&mut data).unwrap();
        assert_eq!(data.len(), 48);
        assert_eq!(&data[0..8], &[1, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(data[8..16], [0u8; 8]);
        assert_eq!(data[16..28], {
            let mut v = Vec::new();
            v.extend_from_slice(&0.0f32.to_le_bytes());
            v.extend_from_slice(&1.0f32.to_le_bytes());
            v.extend_from_slice(&1.0f32.to_le_bytes());
            v
        });
        let parsed = ExtendedParticleData::parse_exp2(&mut reader(&data, *b"EXP2")).unwrap();
        assert_eq!(parsed, input);
    }

    #[test]
    fn test_txac_and_pgd1_roundtrip() {
        let txac = TextureAnimationChunk {
            entries: vec![[0, 0], [1, 2], [0, 0]],
        };
        let mut data = Vec::new();
        txac.write(&mut data).unwrap();
        assert_eq!(
            TextureAnimationChunk::parse(&mut reader(&data, *b"TXAC")).unwrap(),
            txac
        );

        let pgd1 = ParticleGeosetData {
            geosets: vec![0, 1, 2, 3, 4],
        };
        let mut data = Vec::new();
        pgd1.write(&mut data).unwrap();
        // canonical header + 8-byte pad + 10 bytes records, padded to 32
        assert_eq!(data.len(), 32);
        assert_eq!(&data[0..8], &[5, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(
            ParticleGeosetData::parse(&mut reader(&data, *b"PGD1")).unwrap(),
            pgd1
        );
    }

    #[test]
    fn test_parent_chunks_use_m2array_header() {
        let pabc = ParentAnimationBlacklist {
            blacklisted_sequences: vec![1, 5, 10],
        };
        let mut data = Vec::new();
        pabc.write(&mut data).unwrap();
        assert_eq!(&data[0..8], &[3, 0, 0, 0, 16, 0, 0, 0]);
        assert_eq!(
            ParentAnimationBlacklist::parse(&mut reader(&data, *b"PABC")).unwrap(),
            pabc
        );

        let psbc = ParentSequenceBounds {
            sequence_bounds: vec![SequenceBounds {
                min_bounds: [-1.0, -2.0, -3.0],
                max_bounds: [1.0, 2.0, 3.0],
                radius: 5.0,
            }],
        };
        let mut data = Vec::new();
        psbc.write(&mut data).unwrap();
        assert_eq!(
            ParentSequenceBounds::parse(&mut reader(&data, *b"PSBC")).unwrap(),
            psbc
        );

        let padc = ParentAnimationData {
            texture_weights: vec![TextureWeight {
                interpolation_type: 1,
                global_sequence: 0xFFFF,
                timestamps_count: 2,
                timestamps_offset: 64,
                values_count: 2,
                values_offset: 72,
            }],
            trailing_data: vec![0; 32],
        };
        let mut data = Vec::new();
        padc.write(&mut data).unwrap();
        assert_eq!(
            ParentAnimationData::parse(&mut reader(&data, *b"PADC")).unwrap(),
            padc
        );

        let mut pedc_payload = Vec::new();
        pedc_payload.extend_from_slice(&1u32.to_le_bytes());
        pedc_payload.extend_from_slice(&16u32.to_le_bytes());
        pedc_payload.extend_from_slice(&[0u8; 8]);
        pedc_payload.extend_from_slice(&1u16.to_le_bytes());
        pedc_payload.extend_from_slice(&0xFFFFu16.to_le_bytes());
        pedc_payload.extend_from_slice(&2u32.to_le_bytes());
        pedc_payload.extend_from_slice(&28u32.to_le_bytes());
        pedc_payload.extend_from_slice(&2u32.to_le_bytes());
        pedc_payload.extend_from_slice(&44u32.to_le_bytes());
        pedc_payload.extend_from_slice(&1u32.to_le_bytes());
        pedc_payload.extend_from_slice(&52u32.to_le_bytes());
        pedc_payload.extend_from_slice(&100u32.to_le_bytes());
        pedc_payload.extend_from_slice(&250u32.to_le_bytes());
        pedc_payload.extend_from_slice(&400u32.to_le_bytes());
        let pedc = ParentEventData {
            event_tracks: vec![ParentEventTrack {
                interpolation_type: 1,
                global_sequence: 0xFFFF,
                sequence_times_count: 2,
                sequence_times_offset: 28,
            }],
            resolved_tracks: vec![ResolvedParentEventTrack {
                index: 0,
                interpolation_type: 1,
                global_sequence: -1,
                sequence_times: vec![vec![100, 250], vec![400]],
            }],
            trailing_data: pedc_payload[28..].to_vec(),
        };
        let mut data = Vec::new();
        pedc.write(&mut data).unwrap();
        assert_eq!(data, pedc_payload);
        let parsed = ParentEventData::parse(&mut reader(&data, *b"PEDC")).unwrap();
        assert_eq!(parsed, pedc);
        assert_eq!(
            parsed.resolved_tracks[0].timestamps_for_sequence(0),
            &[100, 250]
        );
        assert_eq!(parsed.resolved_tracks[0].timestamps_for_sequence(1), &[400]);
    }

    #[test]
    fn test_edgf_nerf_detl_roundtrip() {
        let edgf = EdgeFadeData {
            entries: vec![EdgeFadeEntry {
                values: [1.0, 2.0, 3.0],
                tail: [7u8; 12],
            }],
        };
        let mut data = Vec::new();
        edgf.write(&mut data).unwrap();
        assert_eq!(data.len(), 24);
        assert_eq!(
            EdgeFadeData::parse(&mut reader(&data, *b"EDGF")).unwrap(),
            edgf
        );

        let nerf = ModelAlphaData { coefs: [2.5, 0.5] };
        let mut data = Vec::new();
        nerf.write(&mut data).unwrap();
        assert_eq!(data.len(), 8);
        assert_eq!(
            ModelAlphaData::parse(&mut reader(&data, *b"NERF")).unwrap(),
            nerf
        );

        let detl = LightingDetails {
            records: vec![DetlRecord {
                flags: 0x1234,
                scale_half: 0x3C00,
                diffuse_color_multiplier_half: 0x3800,
                unknown0: 0,
                unknown1: 0xDEADBEEF,
            }],
        };
        let mut data = Vec::new();
        detl.write(&mut data).unwrap();
        assert_eq!(data.len(), DETL_RECORD_BYTES);
        assert_eq!(
            LightingDetails::parse(&mut reader(&data, *b"DETL")).unwrap(),
            detl
        );
        // Real 1.60.1 payloads are one packed 12-byte record plus 4 zero
        // alignment bytes.
        let client_payload = [
            0x00, 0x00, 0x1c, 0x23, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ];
        let parsed =
            LightingDetails::parse_with_count(&mut reader(&client_payload, *b"DETL"), 1).unwrap();
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(parsed.records[0].scale_half, 0x231c);
        assert_eq!(parsed.records[0].diffuse_color_multiplier_half, 0x3c00);
        let from_unpadded =
            LightingDetails::parse_with_count(&mut reader(&client_payload[..12], *b"DETL"), 1)
                .unwrap();
        assert_eq!(from_unpadded, parsed);
        // Non-zero trailing alignment bytes are rejected.
        let mut bad_padding = client_payload;
        bad_padding[12] = 1;
        assert!(LightingDetails::parse_with_count(&mut reader(&bad_padding, *b"DETL"), 1).is_err());
        assert!(LightingDetails::parse(&mut reader(&data[..8], *b"DETL")).is_err());
    }

    #[test]
    fn test_waterfall_unknown_payload_preserved() {
        let payload = vec![0xDE, 0xAD, 0xBE, 0xEF];
        let effect = WaterfallEffect::parse(&mut reader(&payload, *b"WFV2"), 2).unwrap();
        assert_eq!(effect.version, 2);
        assert_eq!(effect.raw_data, payload);
        let mut out = Vec::new();
        effect.write(&mut out).unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn test_waterfall_v3_payload_preserved() {
        let payload: Vec<u8> = (0..80).map(|i| i as u8).collect();
        let effect = WaterfallEffect::parse(&mut reader(&payload, *b"WFV3"), 3).unwrap();
        assert_eq!(effect.raw_data, payload);
    }

    #[test]
    fn test_particle_ids_and_raw_chunks() {
        let data = vec![1, 2, 3, 4, 5, 6, 7, 8];
        let rpid = RecursiveParticleIds::parse(&mut reader(&data, *b"RPID")).unwrap();
        assert_eq!(rpid.model_ids, vec![0x04030201, 0x08070605]);
        let dpid = DpivChunk::parse(&mut reader(&data, *b"DPIV")).unwrap();
        assert_eq!(dpid.data, data);
    }

    #[test]
    fn test_pcol_offsets_match_emitted_arrays() {
        let mesh = CollisionMeshData {
            vertex_pos_count: 1,
            vertex_pos_offset: 0,
            face_norm_count: 1,
            face_norm_offset: 0,
            index_count: 3,
            index_offset: 0,
            flags_count: 1,
            flags_offset: 0,
            vertex_positions: vec![[1.0, 2.0, 3.0]],
            face_normals: vec![[0.0, 0.0, 1.0]],
            indices: vec![0, 0, 0],
            flags: vec![0xF],
        };
        let mut data = Vec::new();
        mesh.write(&mut data).unwrap();
        let parsed = CollisionMeshData::parse(&mut reader(&data, *b"PCOL")).unwrap();
        assert_eq!(parsed.vertex_positions, mesh.vertex_positions);
        assert_eq!(parsed.face_normals, mesh.face_normals);
        assert_eq!(parsed.indices, mesh.indices);
        assert_eq!(parsed.flags, mesh.flags);
        assert_eq!(parsed.vertex_pos_offset, 32);
        assert_eq!(parsed.face_norm_offset, 44);
        assert_eq!(parsed.index_offset, 56);
        assert_eq!(parsed.flags_offset, 62);
        assert_eq!(data.len(), 64);
    }

    #[test]
    fn test_pfdc_roundtrips_phys_with_padding() {
        let physics = PhysicsData {
            version: 0,
            chunks: Vec::new(),
        };
        let mut raw = Vec::new();
        physics.write(&mut raw).unwrap();
        raw.extend_from_slice(&[0u8; 6]); // pad 10-byte PHYS stream to 16
        let pfdc = PhysicsFileDataChunk::parse(&mut reader(&raw, *b"PFDC")).unwrap();
        assert_eq!(pfdc.physics, physics);
        assert_eq!(pfdc.padding.len(), 6);
        let mut out = Vec::new();
        pfdc.write(&mut out).unwrap();
        assert_eq!(out, raw);
    }
}
