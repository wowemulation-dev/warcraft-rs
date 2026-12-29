//! Binary Anim3 graph chunk (`M3AN`) parser and writer.
//!
//! The pinned 1.60.1 Anim3 evaluator consumes 0x40-byte node records,
//! 0x14-byte time-state records, and 0x24-byte output slots. This module
//! stores the same typed graph data in an outer M3 chunk tagged `M3AN` for
//! synthetic fixtures and editor round-trips. The pinned client outer parser
//! ignores unknown tags, so the fixture chunk remains safe for the pinned
//! runtime comparison.
//!
//! Payload layout (little-endian):
//! - `u32` magic `A3B1`, `u32` version (must be 1);
//! - `u32` bone count; each bone is `id:u32, parent:i32, translation:[f32;3]`;
//! - `u32` sequence count; each sequence stores `id:u32`, `name_len:u32`,
//!   UTF-8 name bytes, `duration_ms:f32`, `looped:u8` plus 3 padding bytes,
//!   followed by its graph;
//! - graph header `root:i32, output_count:u16, group_index:u16`, then
//!   `node_count:u32, time_state_count:u32, curve_count:u32`;
//! - node records are fixed 0x40 bytes with pinned field offsets (`+0x00`
//!   animation-assigned qword, `+0x08` time-state word, `+0x0a` curve word,
//!   `+0x0c`/`+0x10` children, `+0x14` kind byte, `+0x20`/`+0x24` branch
//!   weights, `+0x28` blend-weight count). All blend weights follow the node
//!   table as a single `f32` stream in node order;
//! - time-state records are fixed 0x14 bytes (`time`, `delta`, `length`,
//!   `rate`, `flags` byte plus 3 padding bytes);
//! - each curve stores `duration:f32`, four `u16` key counts, four optional
//!   tracks (`present:u8`; when present: `mode:u16`, `row_count:u16`, four
//!   base words, four stride words, four index-offset words, `row_count`
//!   rows of four `u16` counts, `data_len:u32`, and payload bytes).
//!
//! The compact record offsets intentionally match the pinned in-memory
//! `0x14362ecc0` evaluator structures; vector pointers in memory are replaced
//! by explicit counts and sequential payloads on disk.

use super::{Cursor, M3ChunkHeader, M3Error};

/// `M3AN` outer chunk tag.
pub const M3_CHUNK_ANIM3: u32 = u32::from_le_bytes(*b"M3AN");
/// Anim3 chunk payload magic (`A3B1`).
pub const M3_ANIM3_MAGIC: u32 = u32::from_le_bytes(*b"A3B1");
/// Supported Anim3 chunk payload version and `property_a` value.
pub const M3_ANIM3_VERSION: u32 = 1;
/// Pinned in-memory Anim3 node record stride.
pub const M3_ANIM3_NODE_BYTES: usize = 0x40;
/// Pinned in-memory Anim3 time-state record stride.
pub const M3_ANIM3_TIME_STATE_BYTES: usize = 0x14;
/// Pinned in-memory Anim3 evaluator output slot stride.
pub const M3_ANIM3_SLOT_BYTES: usize = 0x24;
/// Serialized bone definition size.
pub const M3_ANIM3_BONE_BYTES: usize = 20;

/// One bone hierarchy entry stored with an Anim3 document.
#[derive(Debug, Clone, PartialEq)]
pub struct M3Anim3Bone {
    /// Bone id.
    pub id: u32,
    /// Parent bone id (`-1` for root).
    pub parent: i32,
    /// Bind-pose local translation.
    pub bind_translation: [f32; 3],
}

impl Default for M3Anim3Bone {
    fn default() -> Self {
        Self {
            id: 0,
            parent: -1,
            bind_translation: [0.0; 3],
        }
    }
}

/// One pinned 0x40-byte node record plus its blend-weight tail.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Anim3Node {
    /// Modeled animation-assigned marker at `+0x00`.
    pub animation_assigned: bool,
    /// Time-state word at `+0x08`.
    pub time_state_index: u16,
    /// Curve word at `+0x0a`.
    pub curve_index: u16,
    /// First child index at `+0x0c`.
    pub child_a: i32,
    /// Second child index at `+0x10`.
    pub child_b: i32,
    /// Node kind at `+0x14`.
    pub kind: u8,
    /// Current-branch weight at `+0x20`.
    pub weight_cur: f32,
    /// Next-branch weight at `+0x24`.
    pub weight_next: f32,
    /// Per-slot blend weights appended to the node's weight stream.
    pub blend_weights: Vec<f32>,
}

/// One pinned 0x14-byte time-state record.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct M3Anim3TimeState {
    /// Current time at `+0x00`.
    pub time: f32,
    /// Frame delta at `+0x04`.
    pub delta: f32,
    /// Wrap length at `+0x08`.
    pub length: f32,
    /// Rate at `+0x0c`.
    pub rate: f32,
    /// Freeze flags at `+0x10`.
    pub flags: u8,
}

/// One curve track descriptor and payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct M3Anim3CurveTrack {
    /// Interpolation mode word (1..=7).
    pub mode: u16,
    /// Output-slot count rows (`[u16; 4]` per row).
    pub group_counts: Vec<[u16; 4]>,
    /// Key blob base offsets.
    pub bases: [u32; 4],
    /// Key blob strides.
    pub strides: [u32; 4],
    /// Output index-list offsets.
    pub index_offsets: [u32; 4],
    /// Track payload bytes starting at the pinned `+0x60` data region.
    pub data: Vec<u8>,
}

/// One keyframe curve descriptor.
#[derive(Debug, Clone, PartialEq)]
pub struct M3Anim3Curve {
    /// Duration at `+0x28`.
    pub duration: f32,
    /// Four key counts at `+0x2c..+0x33`.
    pub key_counts: [u16; 4],
    /// Four optional tracks.
    pub tracks: [Option<M3Anim3CurveTrack>; 4],
}

impl Default for M3Anim3Curve {
    fn default() -> Self {
        Self {
            duration: 0.0,
            key_counts: [0; 4],
            tracks: [None, None, None, None],
        }
    }
}

/// One compiled Anim3 node graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Anim3Graph {
    /// Root node index (`-1` for none).
    pub root: i32,
    /// Output slot count (`state+0xac`).
    pub output_count: u16,
    /// Group count-row index (`state+0xae`).
    pub group_index: u16,
    /// Node records.
    pub nodes: Vec<M3Anim3Node>,
    /// Time states sampled by opcode 4.
    pub time_states: Vec<M3Anim3TimeState>,
    /// Keyframe curves sampled by opcode 4.
    pub curves: Vec<M3Anim3Curve>,
}

/// One named animation sequence graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3Anim3Sequence {
    /// Sequence id.
    pub id: u32,
    /// Sequence name.
    pub name: String,
    /// Sequence duration in milliseconds.
    pub duration_ms: f32,
    /// Whether playback wraps.
    pub looped: bool,
    /// Graph data.
    pub graph: M3Anim3Graph,
}

/// Typed `M3AN` Anim3 chunk.
#[derive(Debug, Clone, PartialEq)]
pub struct M3Anim3Chunk {
    /// Chunk property A (version; pinned value 1).
    pub property_a: u32,
    /// Chunk property B.
    pub property_b: u32,
    /// Bone hierarchy.
    pub bones: Vec<M3Anim3Bone>,
    /// Animation sequences.
    pub sequences: Vec<M3Anim3Sequence>,
}

impl Default for M3Anim3Chunk {
    fn default() -> Self {
        Self {
            property_a: M3_ANIM3_VERSION,
            property_b: 0,
            bones: Vec::new(),
            sequences: Vec::new(),
        }
    }
}

fn anim3_error(reason: impl Into<String>) -> M3Error {
    M3Error::InvalidAnim3(reason.into())
}

fn read_array4_u16(cursor: &mut Cursor<'_>) -> Result<[u16; 4], M3Error> {
    Ok([
        cursor.read_u16()?,
        cursor.read_u16()?,
        cursor.read_u16()?,
        cursor.read_u16()?,
    ])
}

fn read_array4_u32(cursor: &mut Cursor<'_>) -> Result<[u32; 4], M3Error> {
    Ok([
        cursor.read_u32()?,
        cursor.read_u32()?,
        cursor.read_u32()?,
        cursor.read_u32()?,
    ])
}

fn read_array3_f32(cursor: &mut Cursor<'_>) -> Result<[f32; 3], M3Error> {
    Ok([cursor.read_f32()?, cursor.read_f32()?, cursor.read_f32()?])
}

fn read_u32_count(cursor: &mut Cursor<'_>, label: &str) -> Result<usize, M3Error> {
    let value = cursor.read_u32()?;
    usize::try_from(value).map_err(|_| anim3_error(format!("{label} count overflow")))
}

fn parse_node_raw(cursor: &mut Cursor<'_>) -> Result<(M3Anim3Node, usize), M3Error> {
    let assigned = cursor.read_u64()? != 0;
    let time_state_index = cursor.read_u16()?;
    let curve_index = cursor.read_u16()?;
    let child_a = cursor.read_i32()?;
    let child_b = cursor.read_i32()?;
    let kind = cursor.read_u8()?;
    cursor.read_bytes(3)?;
    let _weight_start = cursor.read_u32()?;
    let _data_start = cursor.read_u32()?;
    let weight_cur = cursor.read_f32()?;
    let weight_next = cursor.read_f32()?;
    let blend_count = read_u32_count(cursor, "node blend weight")?;
    cursor.read_bytes(20)?;
    Ok((
        M3Anim3Node {
            animation_assigned: assigned,
            time_state_index,
            curve_index,
            child_a,
            child_b,
            kind,
            weight_cur,
            weight_next,
            blend_weights: Vec::new(),
        },
        blend_count,
    ))
}

fn parse_time_state(cursor: &mut Cursor<'_>) -> Result<M3Anim3TimeState, M3Error> {
    let time = cursor.read_f32()?;
    let delta = cursor.read_f32()?;
    let length = cursor.read_f32()?;
    let rate = cursor.read_f32()?;
    let flags = cursor.read_u8()?;
    cursor.read_bytes(3)?;
    Ok(M3Anim3TimeState {
        time,
        delta,
        length,
        rate,
        flags,
    })
}

fn parse_track(cursor: &mut Cursor<'_>) -> Result<M3Anim3CurveTrack, M3Error> {
    let mode = cursor.read_u16()?;
    let row_count = usize::from(cursor.read_u16()?);
    let bases = read_array4_u32(cursor)?;
    let strides = read_array4_u32(cursor)?;
    let index_offsets = read_array4_u32(cursor)?;
    let mut group_counts = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        group_counts.push(read_array4_u16(cursor)?);
    }
    let data_len = read_u32_count(cursor, "track data")?;
    let data = cursor.read_bytes(data_len)?.to_vec();
    Ok(M3Anim3CurveTrack {
        mode,
        group_counts,
        bases,
        strides,
        index_offsets,
        data,
    })
}

fn parse_curve(cursor: &mut Cursor<'_>) -> Result<M3Anim3Curve, M3Error> {
    let duration = cursor.read_f32()?;
    let key_counts = read_array4_u16(cursor)?;
    let mut tracks: [Option<M3Anim3CurveTrack>; 4] = [None, None, None, None];
    for slot in &mut tracks {
        let present = cursor.read_u8()?;
        match present {
            0 => {}
            1 => *slot = Some(parse_track(cursor)?),
            other => {
                return Err(anim3_error(format!("invalid track presence byte {other}")));
            }
        }
    }
    Ok(M3Anim3Curve {
        duration,
        key_counts,
        tracks,
    })
}

fn parse_graph(cursor: &mut Cursor<'_>) -> Result<M3Anim3Graph, M3Error> {
    let root = cursor.read_i32()?;
    let output_count = cursor.read_u16()?;
    let group_index = cursor.read_u16()?;
    let node_count = read_u32_count(cursor, "node")?;
    let time_state_count = read_u32_count(cursor, "time state")?;
    let curve_count = read_u32_count(cursor, "curve")?;
    let node_bytes = node_count
        .checked_mul(M3_ANIM3_NODE_BYTES)
        .ok_or_else(|| anim3_error("node table size overflow"))?;
    if node_bytes > cursor.remaining() {
        return Err(anim3_error("node table exceeds chunk payload"));
    }
    let mut nodes = Vec::with_capacity(node_count);
    let mut counts = Vec::with_capacity(node_count);
    for _ in 0..node_count {
        let (node, count) = parse_node_raw(cursor)?;
        nodes.push(node);
        counts.push(count);
    }
    let total_weights = counts
        .iter()
        .try_fold(0usize, |total, count| total.checked_add(*count))
        .ok_or_else(|| anim3_error("blend weight total overflow"))?;
    if total_weights.saturating_mul(4) > cursor.remaining() {
        return Err(anim3_error("blend weight stream exceeds chunk payload"));
    }
    for (node, count) in nodes.iter_mut().zip(counts) {
        let mut weights = Vec::with_capacity(count);
        for _ in 0..count {
            weights.push(cursor.read_f32()?);
        }
        node.blend_weights = weights;
    }
    if time_state_count.saturating_mul(M3_ANIM3_TIME_STATE_BYTES) > cursor.remaining() {
        return Err(anim3_error("time-state table exceeds chunk payload"));
    }
    let mut time_states = Vec::with_capacity(time_state_count);
    for _ in 0..time_state_count {
        time_states.push(parse_time_state(cursor)?);
    }
    let mut curves = Vec::with_capacity(curve_count);
    for _ in 0..curve_count {
        curves.push(parse_curve(cursor)?);
    }
    Ok(M3Anim3Graph {
        root,
        output_count,
        group_index,
        nodes,
        time_states,
        curves,
    })
}

fn parse_sequence(cursor: &mut Cursor<'_>) -> Result<M3Anim3Sequence, M3Error> {
    let id = cursor.read_u32()?;
    let name_len = read_u32_count(cursor, "sequence name")?;
    let name_bytes = cursor.read_bytes(name_len)?;
    let name = std::str::from_utf8(name_bytes)
        .map_err(|err| anim3_error(format!("invalid sequence name: {err}")))?
        .to_string();
    let duration_ms = cursor.read_f32()?;
    let looped = match cursor.read_u8()? {
        0 => false,
        1 => true,
        other => return Err(anim3_error(format!("invalid looped byte {other}"))),
    };
    cursor.read_bytes(3)?;
    let graph = parse_graph(cursor)?;
    Ok(M3Anim3Sequence {
        id,
        name,
        duration_ms,
        looped,
        graph,
    })
}

/// Parse an `M3AN` chunk payload.
///
/// # Errors
///
/// Returns an error when the chunk version, magic, counts, UTF-8 name, or
/// payload lengths are invalid.
pub fn parse_anim3_chunk(header: M3ChunkHeader, payload: &[u8]) -> Result<M3Anim3Chunk, M3Error> {
    if header.property_a != M3_ANIM3_VERSION {
        return Err(M3Error::UnsupportedVersion {
            version: header.property_a,
            kind: "M3AN".to_string(),
        });
    }
    let mut cursor = Cursor::new(payload);
    let magic = cursor.read_u32()?;
    if magic != M3_ANIM3_MAGIC {
        return Err(anim3_error(format!("unexpected Anim3 magic 0x{magic:08X}")));
    }
    let version = cursor.read_u32()?;
    if version != M3_ANIM3_VERSION {
        return Err(M3Error::UnsupportedVersion {
            version,
            kind: "M3AN payload".to_string(),
        });
    }
    let bone_count = read_u32_count(&mut cursor, "bone")?;
    let sequence_count = read_u32_count(&mut cursor, "sequence")?;
    if bone_count.saturating_mul(M3_ANIM3_BONE_BYTES) > cursor.remaining() {
        return Err(anim3_error("bone table exceeds chunk payload"));
    }
    let mut bones = Vec::with_capacity(bone_count);
    for _ in 0..bone_count {
        let id = cursor.read_u32()?;
        let parent = cursor.read_i32()?;
        let bind_translation = read_array3_f32(&mut cursor)?;
        bones.push(M3Anim3Bone {
            id,
            parent,
            bind_translation,
        });
    }
    let mut sequences = Vec::with_capacity(sequence_count);
    for _ in 0..sequence_count {
        sequences.push(parse_sequence(&mut cursor)?);
    }
    if cursor.remaining() != 0 {
        return Err(anim3_error(format!(
            "{} trailing bytes after sequence table",
            cursor.remaining()
        )));
    }
    Ok(M3Anim3Chunk {
        property_a: header.property_a,
        property_b: header.property_b,
        bones,
        sequences,
    })
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_node(out: &mut Vec<u8>, node: &M3Anim3Node) {
    out.extend_from_slice(&u64::from(node.animation_assigned).to_le_bytes());
    push_u16(out, node.time_state_index);
    push_u16(out, node.curve_index);
    push_i32(out, node.child_a);
    push_i32(out, node.child_b);
    out.push(node.kind);
    out.extend_from_slice(&[0u8; 3]);
    push_u32(out, 0); // computed weight start
    push_u32(out, 0); // computed data start
    push_f32(out, node.weight_cur);
    push_f32(out, node.weight_next);
    push_u32(
        out,
        u32::try_from(node.blend_weights.len()).unwrap_or(u32::MAX),
    );
    out.extend_from_slice(&[0u8; 20]);
}

fn write_track(out: &mut Vec<u8>, track: &M3Anim3CurveTrack) {
    push_u16(out, track.mode);
    push_u16(
        out,
        u16::try_from(track.group_counts.len()).unwrap_or(u16::MAX),
    );
    for value in track.bases {
        push_u32(out, value);
    }
    for value in track.strides {
        push_u32(out, value);
    }
    for value in track.index_offsets {
        push_u32(out, value);
    }
    for row in &track.group_counts {
        for value in row {
            push_u16(out, *value);
        }
    }
    push_u32(out, u32::try_from(track.data.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(&track.data);
}

fn write_curve(out: &mut Vec<u8>, curve: &M3Anim3Curve) {
    push_f32(out, curve.duration);
    for value in curve.key_counts {
        push_u16(out, value);
    }
    for track in &curve.tracks {
        match track {
            None => out.push(0),
            Some(track) => {
                out.push(1);
                write_track(out, track);
            }
        }
    }
}

fn write_graph(out: &mut Vec<u8>, graph: &M3Anim3Graph) {
    push_i32(out, graph.root);
    push_u16(out, graph.output_count);
    push_u16(out, graph.group_index);
    push_u32(out, u32::try_from(graph.nodes.len()).unwrap_or(u32::MAX));
    push_u32(
        out,
        u32::try_from(graph.time_states.len()).unwrap_or(u32::MAX),
    );
    push_u32(out, u32::try_from(graph.curves.len()).unwrap_or(u32::MAX));
    for node in &graph.nodes {
        push_node(out, node);
    }
    for node in &graph.nodes {
        for weight in &node.blend_weights {
            push_f32(out, *weight);
        }
    }
    for state in &graph.time_states {
        push_f32(out, state.time);
        push_f32(out, state.delta);
        push_f32(out, state.length);
        push_f32(out, state.rate);
        out.push(state.flags);
        out.extend_from_slice(&[0u8; 3]);
    }
    for curve in &graph.curves {
        write_curve(out, curve);
    }
}

/// Serialize an `M3AN` chunk payload for `push_chunk`.
///
/// # Errors
///
/// Returns an error when the chunk version is not 1 or a sequence name or
/// collection length overflows a `u32`.
pub fn write_anim3_payload(chunk: &M3Anim3Chunk) -> Result<Vec<u8>, M3Error> {
    if chunk.property_a != M3_ANIM3_VERSION {
        return Err(M3Error::UnsupportedVersion {
            version: chunk.property_a,
            kind: "M3AN".to_string(),
        });
    }
    let mut payload = Vec::new();
    push_u32(&mut payload, M3_ANIM3_MAGIC);
    push_u32(&mut payload, M3_ANIM3_VERSION);
    push_u32(
        &mut payload,
        u32::try_from(chunk.bones.len()).map_err(|_| anim3_error("bone count exceeds u32"))?,
    );
    push_u32(
        &mut payload,
        u32::try_from(chunk.sequences.len())
            .map_err(|_| anim3_error("sequence count exceeds u32"))?,
    );
    for bone in &chunk.bones {
        push_u32(&mut payload, bone.id);
        push_i32(&mut payload, bone.parent);
        for value in bone.bind_translation {
            push_f32(&mut payload, value);
        }
    }
    for sequence in &chunk.sequences {
        push_u32(&mut payload, sequence.id);
        let name_len = u32::try_from(sequence.name.len())
            .map_err(|_| anim3_error("sequence name exceeds u32"))?;
        push_u32(&mut payload, name_len);
        payload.extend_from_slice(sequence.name.as_bytes());
        push_f32(&mut payload, sequence.duration_ms);
        payload.push(u8::from(sequence.looped));
        payload.extend_from_slice(&[0u8; 3]);
        write_graph(&mut payload, &sequence.graph);
    }
    Ok(payload)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_anim3_chunk_payload() {
        let chunk = M3Anim3Chunk {
            property_a: 1,
            property_b: 7,
            bones: vec![
                M3Anim3Bone {
                    id: 0,
                    parent: -1,
                    bind_translation: [0.0, 0.0, 0.0],
                },
                M3Anim3Bone {
                    id: 1,
                    parent: 0,
                    bind_translation: [0.0, 0.0, 2.0],
                },
            ],
            sequences: vec![M3Anim3Sequence {
                id: 0,
                name: "roof_tilt".to_string(),
                duration_ms: 1000.0,
                looped: true,
                graph: M3Anim3Graph {
                    root: 0,
                    output_count: 2,
                    group_index: 0,
                    nodes: vec![M3Anim3Node {
                        animation_assigned: true,
                        time_state_index: 0,
                        curve_index: 0,
                        child_a: -1,
                        child_b: -1,
                        kind: 1,
                        weight_cur: 1.0,
                        weight_next: 0.5,
                        blend_weights: vec![0.25, 0.75],
                    }],
                    time_states: vec![M3Anim3TimeState {
                        time: 0.0,
                        delta: 0.0,
                        length: 1000.0,
                        rate: 1.0,
                        flags: 0,
                    }],
                    curves: vec![M3Anim3Curve {
                        duration: 1000.0,
                        key_counts: [2, 0, 0, 0],
                        tracks: [
                            Some(M3Anim3CurveTrack {
                                mode: 3,
                                group_counts: vec![[2, 0, 0, 0]],
                                bases: [0, 0, 0, 0],
                                strides: [32, 0, 0, 0],
                                index_offsets: [64, 0, 0, 0],
                                data: vec![0; 72],
                            }),
                            None,
                            None,
                            None,
                        ],
                    }],
                },
            }],
        };
        let payload = write_anim3_payload(&chunk).expect("write payload");
        assert!(payload.len() > 8 + 2 * M3_ANIM3_BONE_BYTES);
        let header = M3ChunkHeader {
            tag: M3_CHUNK_ANIM3,
            size: payload.len(),
            property_a: 1,
            property_b: 7,
        };
        let parsed = parse_anim3_chunk(header, &payload).expect("parse payload");
        assert_eq!(parsed, chunk);
    }

    #[test]
    fn rejects_bad_anim3_magic_and_trailing_bytes() {
        let header = M3ChunkHeader {
            tag: M3_CHUNK_ANIM3,
            size: 12,
            property_a: 1,
            property_b: 0,
        };
        let mut payload = Vec::new();
        push_u32(&mut payload, 0xDEAD_BEEF);
        payload.extend_from_slice(&[0u8; 8]);
        assert!(matches!(
            parse_anim3_chunk(header, &payload),
            Err(M3Error::InvalidAnim3(_))
        ));
        let chunk = M3Anim3Chunk::default();
        let mut payload = write_anim3_payload(&chunk).expect("write empty");
        payload.push(0);
        assert!(matches!(
            parse_anim3_chunk(header, &payload),
            Err(M3Error::InvalidAnim3(_))
        ));
    }
}
