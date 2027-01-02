//! MAID chunk - Map Area ID (FileDataIDs)

use crate::chunks::WDT_MAP_SIZE;
use crate::error::{Error, Result};
use std::io::{Read, Write};

/// Section types in MAID chunk
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaidSection {
    RootAdt,
    Obj0Adt,
    Obj1Adt,
    Tex0Adt,
    LodAdt,
    MapTexture,
    MapTextureN,
    MinimapTexture,
}

impl MaidSection {
    /// Get all sections in order
    pub fn all() -> &'static [MaidSection] {
        &[
            MaidSection::RootAdt,
            MaidSection::Obj0Adt,
            MaidSection::Obj1Adt,
            MaidSection::Tex0Adt,
            MaidSection::LodAdt,
            MaidSection::MapTexture,
            MaidSection::MapTextureN,
            MaidSection::MinimapTexture,
        ]
    }

    /// Get the section index
    pub fn index(&self) -> usize {
        match self {
            MaidSection::RootAdt => 0,
            MaidSection::Obj0Adt => 1,
            MaidSection::Obj1Adt => 2,
            MaidSection::Tex0Adt => 3,
            MaidSection::LodAdt => 4,
            MaidSection::MapTexture => 5,
            MaidSection::MapTextureN => 6,
            MaidSection::MinimapTexture => 7,
        }
    }

    /// Get section name for debugging
    pub fn name(&self) -> &'static str {
        match self {
            MaidSection::RootAdt => "root ADT",
            MaidSection::Obj0Adt => "_obj0.adt",
            MaidSection::Obj1Adt => "_obj1.adt",
            MaidSection::Tex0Adt => "_tex0.adt",
            MaidSection::LodAdt => "_lod.adt",
            MaidSection::MapTexture => "map texture",
            MaidSection::MapTextureN => "map normal texture",
            MaidSection::MinimapTexture => "minimap texture",
        }
    }
}

/// MAID chunk - Contains FileDataIDs for all map files.
///
/// On disk this is `MapFileDataIDs[64*64]`: 4096 tile entries of 32 bytes,
/// each entry holding 8 `u32` FileDataIDs (one per section) in tile-major order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaidChunk {
    /// 4096 tile entries in `[Y][X]` order; each entry has one u32 per section.
    entries: Vec<Vec<u32>>,
}

impl MaidChunk {
    pub fn new() -> Self {
        Self::with_section_count(MaidSection::all().len())
    }

    /// Get FileDataID for a specific section and tile
    pub fn get(&self, section: MaidSection, x: usize, y: usize) -> Option<u32> {
        if x >= WDT_MAP_SIZE || y >= WDT_MAP_SIZE {
            return None;
        }
        self.entries
            .get(y * WDT_MAP_SIZE + x)
            .and_then(|entry| entry.get(section.index()))
            .copied()
    }

    /// Set FileDataID for a specific section and tile
    pub fn set(
        &mut self,
        section: MaidSection,
        x: usize,
        y: usize,
        file_data_id: u32,
    ) -> Result<()> {
        if x >= WDT_MAP_SIZE || y >= WDT_MAP_SIZE {
            return Err(Error::InvalidChunkData {
                chunk: "MAID".to_string(),
                message: format!("Invalid tile coordinates: ({x}, {y})"),
            });
        }

        let entry =
            self.entries
                .get_mut(y * WDT_MAP_SIZE + x)
                .ok_or_else(|| Error::InvalidChunkData {
                    chunk: "MAID".to_string(),
                    message: format!("Invalid tile index: ({x}, {y})"),
                })?;

        let cell = entry
            .get_mut(section.index())
            .ok_or_else(|| Error::InvalidChunkData {
                chunk: "MAID".to_string(),
                message: format!("Invalid section index: {}", section.index()),
            })?;

        *cell = file_data_id;
        Ok(())
    }

    /// Get all FileDataIDs for root ADT files as \[Y\]\[X\] rows.
    pub fn get_root_adt_ids(&self) -> Vec<Vec<u32>> {
        let mut rows = vec![vec![0u32; WDT_MAP_SIZE]; WDT_MAP_SIZE];
        for (y, row) in rows.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                *cell = self.get(MaidSection::RootAdt, x, y).unwrap_or(0);
            }
        }
        rows
    }

    /// Check if a tile has any files
    pub fn has_tile(&self, x: usize, y: usize) -> bool {
        // A tile exists if it has a root ADT FileDataID
        self.get(MaidSection::RootAdt, x, y)
            .map(|id| id != 0)
            .unwrap_or(false)
    }

    /// Count tiles with ADT data
    pub fn count_existing_tiles(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.first().copied().unwrap_or(0) != 0)
            .count()
    }

    /// Check whether every FileDataID in the table is zero.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.iter().all(|&value| value == 0))
    }

    /// Get the number of sections in this MAID chunk
    pub fn section_count(&self) -> usize {
        self.entries.first().map_or(0, Vec::len)
    }

    /// Create from a specific number of sections (for version compatibility)
    pub fn with_section_count(section_count: usize) -> Self {
        Self {
            entries: vec![vec![0u32; section_count]; WDT_MAP_SIZE * WDT_MAP_SIZE],
        }
    }
}

impl Default for MaidChunk {
    fn default() -> Self {
        Self::new()
    }
}

impl super::Chunk for MaidChunk {
    fn magic() -> &'static [u8; 4] {
        b"DIAM" // 'MAID' reversed
    }

    fn read(reader: &mut impl Read, size: usize) -> Result<Self> {
        const TILE_COUNT: usize = WDT_MAP_SIZE * WDT_MAP_SIZE;
        const BYTES_PER_TILE_SECTION: usize = TILE_COUNT * 4;

        if !size.is_multiple_of(BYTES_PER_TILE_SECTION) {
            return Err(Error::InvalidChunkData {
                chunk: "MAID".to_string(),
                message: format!(
                    "Size {size} is not a multiple of tile-table size {BYTES_PER_TILE_SECTION}"
                ),
            });
        }

        let section_count = size / BYTES_PER_TILE_SECTION;
        let mut entries = Vec::with_capacity(TILE_COUNT);

        // Tile-major: each tile stores section_count consecutive u32 FileDataIDs.
        for _ in 0..TILE_COUNT {
            let mut entry = Vec::with_capacity(section_count);
            for _ in 0..section_count {
                let mut buf = [0u8; 4];
                reader.read_exact(&mut buf)?;
                entry.push(u32::from_le_bytes(buf));
            }
            entries.push(entry);
        }

        Ok(Self { entries })
    }

    fn write(&self, writer: &mut impl Write) -> Result<()> {
        for entry in &self.entries {
            for &file_data_id in entry {
                writer.write_all(&file_data_id.to_le_bytes())?;
            }
        }
        Ok(())
    }

    fn size(&self) -> usize {
        self.entries.iter().map(|entry| entry.len() * 4).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunks::Chunk;

    #[test]
    fn test_maid_new() {
        let maid = MaidChunk::new();
        assert_eq!(maid.section_count(), 8);
        assert_eq!(maid.count_existing_tiles(), 0);
    }

    #[test]
    fn test_maid_set_get() {
        let mut maid = MaidChunk::new();

        // Set some FileDataIDs
        maid.set(MaidSection::RootAdt, 10, 20, 12345).unwrap();
        maid.set(MaidSection::Obj0Adt, 10, 20, 23456).unwrap();

        // Verify
        assert_eq!(maid.get(MaidSection::RootAdt, 10, 20), Some(12345));
        assert_eq!(maid.get(MaidSection::Obj0Adt, 10, 20), Some(23456));
        assert_eq!(maid.get(MaidSection::RootAdt, 0, 0), Some(0));

        assert!(maid.has_tile(10, 20));
        assert!(!maid.has_tile(0, 0));
        assert_eq!(maid.count_existing_tiles(), 1);
    }

    #[test]
    fn test_maid_read_write() {
        let mut maid = MaidChunk::new();

        // Set some test data
        maid.set(MaidSection::RootAdt, 0, 0, 100).unwrap();
        maid.set(MaidSection::RootAdt, 63, 63, 200).unwrap();
        maid.set(MaidSection::Tex0Adt, 32, 32, 300).unwrap();

        // Write to buffer
        let mut buffer = Vec::new();
        maid.write(&mut buffer).unwrap();

        // Read back
        let mut reader = std::io::Cursor::new(buffer);
        let read_maid = MaidChunk::read(&mut reader, maid.size()).unwrap();

        // Verify
        assert_eq!(read_maid.get(MaidSection::RootAdt, 0, 0), Some(100));
        assert_eq!(read_maid.get(MaidSection::RootAdt, 63, 63), Some(200));
        assert_eq!(read_maid.get(MaidSection::Tex0Adt, 32, 32), Some(300));
        assert_eq!(read_maid.section_count(), maid.section_count());
    }

    #[test]
    fn test_maid_variable_sections() {
        // Test with fewer sections (e.g., early BfA versions)
        let maid = MaidChunk::with_section_count(5);
        assert_eq!(maid.section_count(), 5);

        // Test with more sections (e.g., later versions)
        let maid = MaidChunk::with_section_count(10);
        assert_eq!(maid.section_count(), 10);
    }

    #[test]
    fn test_maid_tile_major_layout() {
        // Real MAID: 4096 tiles * 8 u32, tile-major.
        let mut data = vec![0u8; 4096 * 8 * 4];
        // Tile (x=3, y=2): triangle index = 2*64+3 = 131
        let base = 131 * 8 * 4;
        data[base..base + 4].copy_from_slice(&111u32.to_le_bytes());
        data[base + 4..base + 8].copy_from_slice(&222u32.to_le_bytes());
        // Tile (x=63, y=63): root section value
        let last = (63 * 64 + 63) * 8 * 4;
        data[last..last + 4].copy_from_slice(&999u32.to_le_bytes());

        let mut reader = std::io::Cursor::new(data);
        let maid = MaidChunk::read(&mut reader, 4096 * 8 * 4).unwrap();
        assert_eq!(maid.get(MaidSection::RootAdt, 3, 2), Some(111));
        assert_eq!(maid.get(MaidSection::Obj0Adt, 3, 2), Some(222));
        assert_eq!(maid.get(MaidSection::RootAdt, 63, 63), Some(999));
    }
}
