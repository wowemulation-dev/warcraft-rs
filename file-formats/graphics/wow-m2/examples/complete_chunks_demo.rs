//! Demonstration of modern M2 chunk parsing and serialization.
//!
//! Every chunk payload follows the wowdev.wiki M2 chunk documentation.

use std::io::Cursor;
use wow_m2::chunks::infrastructure::{ChunkHeader, ChunkReader};
use wow_m2::chunks::rendering_enhancements::*;
use wow_m2::chunks::phys::PhysicsData;
use wow_m2::error::Result;

fn reader(magic: [u8; 4], payload: &[u8]) -> Result<ChunkReader<Cursor<&[u8]>>> {
    ChunkReader::new(
        Cursor::new(payload),
        ChunkHeader {
            magic,
            size: payload.len() as u32,
        },
    )
}

fn main() -> Result<()> {
    println!("=== M2 advanced chunk demo ===");

    let psbc = ParentSequenceBounds {
        sequence_bounds: vec![SequenceBounds {
            min_bounds: [-1.0, -2.0, -3.0],
            max_bounds: [1.0, 2.0, 3.0],
            radius: 3.5,
        }],
    };
    let mut payload = Vec::new();
    psbc.write(&mut payload)?;
    let parsed = ParentSequenceBounds::parse(&mut reader(*b"PSBC", &payload)?)?;
    println!("PSBC: {} bounds", parsed.sequence_bounds.len());

    let pedc = ParentEventData {
        event_tracks: vec![ParentEventTrack {
            interpolation_type: 1,
            global_sequence: 0xFFFF,
            sequence_times_count: 0,
            sequence_times_offset: 0,
        }],
        resolved_tracks: Vec::new(),
        trailing_data: Vec::new(),
    };
    let mut payload = Vec::new();
    pedc.write(&mut payload)?;
    let parsed = ParentEventData::parse(&mut reader(*b"PEDC", &payload)?)?;
    println!("PEDC: {} event tracks", parsed.event_tracks.len());

    let pcol = CollisionMeshData {
        vertex_positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        face_normals: vec![[0.0, 0.0, 1.0]],
        indices: vec![0, 1, 2],
        flags: vec![0],
        ..Default::default()
    };
    let mut payload = Vec::new();
    pcol.write(&mut payload)?;
    let parsed = CollisionMeshData::parse(&mut reader(*b"PCOL", &payload)?)?;
    println!(
        "PCOL: {} vertices, {} normals, {} indices",
        parsed.vertex_positions.len(),
        parsed.face_normals.len(),
        parsed.indices.len()
    );

    let physics = PhysicsData {
        version: 0,
        chunks: Vec::new(),
    };
    let pfdc = PhysicsFileDataChunk {
        physics,
        padding: vec![0; 6],
    };
    let mut payload = Vec::new();
    pfdc.write(&mut payload)?;
    let parsed = PhysicsFileDataChunk::parse(&mut reader(*b"PFDC", &payload)?)?;
    println!(
        "PFDC: PHYS v{}, {} padding bytes",
        parsed.physics.version,
        parsed.padding.len()
    );
    Ok(())
}
