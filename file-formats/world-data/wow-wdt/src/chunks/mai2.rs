//! MAI2 chunk - extended map FileDataID table (Forever+).

use crate::chunks::{Chunk, WDT_MAP_SIZE, WDT_TILE_COUNT};
use crate::error::{Error, Result};
use std::io::{Read, Write};

/// Bytes per MAI2 tile entry: eight `u32` words.
pub const MAI2_TILE_BYTES: usize = 8 * 4;

/// One tile's extended FileDataID entry (`MapFileDataIDs2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mai2Entry {
    /// Liquid-flow BLP FileDataID (R = +Y flow, G = -X flow, 128 = zero).
    pub liquid_flow_texture: u32,
    /// Seven reserved words preserved verbatim.
    pub unknown: [u32; 7],
}

impl Mai2Entry {
    /// Decode an entry from eight little-endian words.
    #[must_use]
    pub fn from_words(words: [u32; 8]) -> Self {
        Self {
            liquid_flow_texture: words[0],
            unknown: [
                words[1], words[2], words[3], words[4], words[5], words[6], words[7],
            ],
        }
    }

    /// Encode this entry as eight little-endian words.
    #[must_use]
    pub fn to_words(self) -> [u32; 8] {
        [
            self.liquid_flow_texture,
            self.unknown[0],
            self.unknown[1],
            self.unknown[2],
            self.unknown[3],
            self.unknown[4],
            self.unknown[5],
            self.unknown[6],
        ]
    }
}

/// MAI2 chunk - 64x64 tile table of extended FileDataIDs.
///
/// On disk this is `MapFileDataIDs2[64*64]`: 4096 tile entries of 32 bytes,
/// each holding eight `u32` FileDataIDs in tile-major order. The first word
/// is the liquid-flow texture referenced by the WDT MAI2 chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mai2Chunk {
    entries: Vec<Mai2Entry>,
}

impl Mai2Chunk {
    /// Create an all-zero MAI2 table.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: vec![Mai2Entry::default(); WDT_TILE_COUNT],
        }
    }

    /// Check whether every entry in the table is zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|entry| {
            entry.liquid_flow_texture == 0 && entry.unknown.iter().all(|&value| value == 0)
        })
    }

    /// Get the entry for a tile coordinate.
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> Option<&Mai2Entry> {
        if x >= WDT_MAP_SIZE || y >= WDT_MAP_SIZE {
            return None;
        }
        self.entries.get(y * WDT_MAP_SIZE + x)
    }

    /// Get the liquid-flow texture FileDataID for a tile.
    #[must_use]
    pub fn liquid_flow_texture(&self, x: usize, y: usize) -> Option<u32> {
        self.get(x, y).map(|entry| entry.liquid_flow_texture)
    }

    /// Set the liquid-flow texture FileDataID for a tile.
    pub fn set_liquid_flow_texture(&mut self, x: usize, y: usize, fdid: u32) -> Result<()> {
        let index = Self::tile_index(x, y)?;
        self.entries[index].liquid_flow_texture = fdid;
        Ok(())
    }

    fn tile_index(x: usize, y: usize) -> Result<usize> {
        if x >= WDT_MAP_SIZE || y >= WDT_MAP_SIZE {
            return Err(Error::InvalidChunkData {
                chunk: "MAI2".to_string(),
                message: format!("Invalid tile coordinates: ({x}, {y})"),
            });
        }
        Ok(y * WDT_MAP_SIZE + x)
    }
}

impl Default for Mai2Chunk {
    fn default() -> Self {
        Self::new()
    }
}

impl Chunk for Mai2Chunk {
    fn magic() -> &'static [u8; 4] {
        b"2IAM" // 'MAI2' reversed
    }

    fn expected_size() -> Option<usize> {
        Some(WDT_TILE_COUNT * MAI2_TILE_BYTES)
    }

    fn read(reader: &mut impl Read, size: usize) -> Result<Self> {
        let expected = WDT_TILE_COUNT * MAI2_TILE_BYTES;
        if size != expected {
            return Err(Error::InvalidChunkSize {
                chunk: "MAI2".to_string(),
                expected,
                found: size,
            });
        }

        let mut entries = Vec::with_capacity(WDT_TILE_COUNT);
        for _ in 0..WDT_TILE_COUNT {
            let mut words = [0u32; 8];
            for word in &mut words {
                let mut buf = [0u8; 4];
                reader.read_exact(&mut buf)?;
                *word = u32::from_le_bytes(buf);
            }
            entries.push(Mai2Entry::from_words(words));
        }

        Ok(Self { entries })
    }

    fn write(&self, writer: &mut impl Write) -> Result<()> {
        for entry in &self.entries {
            for word in entry.to_words() {
                writer.write_all(&word.to_le_bytes())?;
            }
        }
        Ok(())
    }

    fn size(&self) -> usize {
        self.entries.len() * MAI2_TILE_BYTES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn mai2_roundtrip() {
        let mut mai2 = Mai2Chunk::new();
        assert_eq!(mai2.liquid_flow_texture(32, 48), Some(0));
        mai2.set_liquid_flow_texture(32, 48, 7_771_414).unwrap();
        assert_eq!(mai2.liquid_flow_texture(32, 48), Some(7_771_414));
        assert!(mai2.set_liquid_flow_texture(64, 0, 1).is_err());

        let mut buffer = Vec::new();
        mai2.write(&mut buffer).unwrap();
        assert_eq!(buffer.len(), Mai2Chunk::expected_size().unwrap());
        let parsed = Mai2Chunk::read(
            &mut Cursor::new(buffer),
            Mai2Chunk::expected_size().unwrap(),
        )
        .unwrap();
        assert_eq!(parsed, mai2);
    }

    #[test]
    fn mai2_rejects_wrong_size() {
        assert!(Mai2Chunk::read(&mut Cursor::new(vec![0u8; 4]), 4).is_err());
    }
}
