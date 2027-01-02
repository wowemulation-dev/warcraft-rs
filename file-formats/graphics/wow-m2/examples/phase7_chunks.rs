//! Demonstration of modern M2 specialized chunks.

use std::io::Cursor;
use wow_m2::chunks::infrastructure::{ChunkHeader, ChunkReader};
use wow_m2::chunks::rendering_enhancements::*;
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
    println!("=== Phase 7 M2 chunks demo ===");

    let txac = TextureAnimationChunk {
        entries: vec![[0, 0], [0, 0]],
    };
    let mut payload = Vec::new();
    txac.write(&mut payload)?;
    let parsed = TextureAnimationChunk::parse(&mut reader(*b"TXAC", &payload)?)?;
    println!("TXAC: {} two-byte entries", parsed.entries.len());

    let pgd1 = ParticleGeosetData {
        geosets: vec![0, 3, 5],
    };
    let mut payload = Vec::new();
    pgd1.write(&mut payload)?;
    let parsed = ParticleGeosetData::parse(&mut reader(*b"PGD1", &payload)?)?;
    println!("PGD1: geosets {:?}", parsed.geosets);

    let dboc_payload = vec![0xAA; 16];
    let dboc = DbocChunk::parse(&mut reader(*b"DBOC", &dboc_payload)?)?;
    println!("DBOC: {} raw bytes", dboc.data.len());

    let afra_payload = vec![0x55; 4];
    let afra = AfraChunk::parse(&mut reader(*b"AFRA", &afra_payload)?)?;
    println!("AFRA: {} raw bytes", afra.data.len());

    let dpiv_payload = vec![0u8; 32];
    let dpiv = DpivChunk::parse(&mut reader(*b"DPIV", &dpiv_payload)?)?;
    println!("DPIV: {} raw bytes", dpiv.data.len());
    Ok(())
}
