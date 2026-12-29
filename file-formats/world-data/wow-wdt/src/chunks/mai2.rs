//! MAI2 chunk - extended map FileDataID table (Forever+).

use crate::chunks::{Chunk, WDT_MAP_SIZE, WDT_TILE_COUNT};
use crate::error::{Error, Result};
use std::io::{Read, Write};

/// Bytes per MAI2 tile entry: eight `u32` words.
pub const MAI2_TILE_BYTES: usize = 8 * 4;

/// Reserved words per MAI2 tile entry after the liquid-flow word.
///
/// The pinned 1.60.1 WDT parser (`0x141c2caa0`) copies only word 0 of each
/// 32-byte MAI2 entry into tile state `+0x40` and preserves words 1..7
/// verbatim; no client reader was located for the reserved words.
pub const MAI2_RESERVED_WORD_COUNT: usize = 7;

/// One tile's extended FileDataID entry (`MapFileDataIDs2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mai2Entry {
    /// Liquid-flow BLP FileDataID (R = +Y flow, G = -X flow, 128 = zero).
    pub liquid_flow_texture: u32,
    /// Seven reserved words preserved verbatim.
    pub reserved: [u32; MAI2_RESERVED_WORD_COUNT],
}

impl Mai2Entry {
    /// Decode an entry from eight little-endian words.
    #[must_use]
    pub fn from_words(words: [u32; 8]) -> Self {
        Self {
            liquid_flow_texture: words[0],
            reserved: [
                words[1], words[2], words[3], words[4], words[5], words[6], words[7],
            ],
        }
    }

    /// Encode this entry as eight little-endian words.
    #[must_use]
    pub fn to_words(self) -> [u32; 8] {
        [
            self.liquid_flow_texture,
            self.reserved[0],
            self.reserved[1],
            self.reserved[2],
            self.reserved[3],
            self.reserved[4],
            self.reserved[5],
            self.reserved[6],
        ]
    }

    /// True when any reserved word is non-zero.
    #[must_use]
    pub fn has_reserved_words(self) -> bool {
        self.reserved.iter().any(|&word| word != 0)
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
            entry.liquid_flow_texture == 0 && entry.reserved.iter().all(|&value| value == 0)
        })
    }

    /// Reserved words for one tile, preserved verbatim from the chunk.
    #[must_use]
    pub fn reserved_words(&self, x: usize, y: usize) -> Option<[u32; MAI2_RESERVED_WORD_COUNT]> {
        self.entries
            .get(y.checked_mul(WDT_MAP_SIZE)?.checked_add(x)?)
            .filter(|_| x < WDT_MAP_SIZE && y < WDT_MAP_SIZE)
            .map(|entry| entry.reserved)
    }

    /// Set reserved words for one tile while preserving byte-exact layout.
    pub fn set_reserved_words(
        &mut self,
        x: usize,
        y: usize,
        words: [u32; MAI2_RESERVED_WORD_COUNT],
    ) -> Result<()> {
        let index = Self::tile_index(x, y)?;
        self.entries[index].reserved = words;
        Ok(())
    }

    /// Number of tiles with at least one non-zero reserved word.
    #[must_use]
    pub fn reserved_nonzero_tiles(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.has_reserved_words())
            .count()
    }

    /// Total number of non-zero reserved words across all tiles.
    #[must_use]
    pub fn reserved_nonzero_words(&self) -> usize {
        self.entries
            .iter()
            .flat_map(|entry| entry.reserved.iter())
            .filter(|&&word| word != 0)
            .count()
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
    fn mai2_preserves_reserved_words_verbatim() {
        let mut mai2 = Mai2Chunk::new();
        assert_eq!(mai2.reserved_nonzero_tiles(), 0);
        assert_eq!(mai2.reserved_nonzero_words(), 0);
        assert_eq!(mai2.reserved_words(32, 48), Some([0; 7]));
        let reserved = [11, 22, 33, 44, 55, 66, 77];
        mai2.set_reserved_words(32, 48, reserved).unwrap();
        assert_eq!(mai2.reserved_words(32, 48), Some(reserved));
        assert_eq!(mai2.reserved_nonzero_tiles(), 1);
        assert_eq!(mai2.reserved_nonzero_words(), 7);
        assert!(mai2.set_reserved_words(64, 0, reserved).is_err());

        let mut buffer = Vec::new();
        mai2.write(&mut buffer).unwrap();
        let parsed = Mai2Chunk::read(
            &mut Cursor::new(buffer),
            Mai2Chunk::expected_size().unwrap(),
        )
        .unwrap();
        assert_eq!(parsed, mai2);
        assert_eq!(parsed.reserved_words(32, 48), Some(reserved));
    }

    #[test]
    fn mai2_rejects_wrong_size() {
        assert!(Mai2Chunk::read(&mut Cursor::new(vec![0u8; 4]), 4).is_err());
    }
}
