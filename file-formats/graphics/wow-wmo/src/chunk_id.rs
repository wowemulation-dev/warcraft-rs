use binrw::{BinRead, BinWrite};
use std::fmt;

/// A 4-byte chunk identifier for WMO files
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, BinRead, BinWrite)]
#[br(little)]
#[bw(little)]
pub struct ChunkId {
    pub bytes: [u8; 4],
}

impl ChunkId {
    /// Create a ChunkId from a 4-byte array (as they appear in memory/string form)
    pub fn from_bytes(bytes: [u8; 4]) -> Self {
        // Store bytes reversed for little-endian file format
        Self {
            bytes: [bytes[3], bytes[2], bytes[1], bytes[0]],
        }
    }

    /// Get the chunk ID as a string
    pub fn as_str(&self) -> &'static str {
        // The bytes are stored reversed in the file
        // so we match against the reversed patterns
        match &self.bytes {
            b"REVM" => "MVER",
            b"DHOM" => "MOHD",
            b"TMOM" => "MOMT",
            b"XTOM" => "MOTX", // Added
            b"NGOM" => "MOGN",
            b"IGOM" => "MOGI",
            b"BSOM" => "MOSB",
            b"VPOM" => "MOPV",
            b"TPOM" => "MOPT",
            b"RPOM" => "MOPR",
            b"VVOM" => "MOVV", // Added
            b"VBOM" => "MOVB", // Added
            b"BVOM" => "MOVB", // Alternative pattern found in vanilla files
            b"SDOM" => "MODS", // Added
            b"NDOM" => "MODN", // Added
            b"VFOM" => "MFOV",
            b"HPOM" => "MOPH",
            b"BGOM" => "MOGB",
            b"TLOM" => "MOLT",
            b"DDOM" => "MODD",
            b"GDMM" => "MDDG",
            b"GFOM" => "MFOG",
            b"GOFM" => "MFOG", // Alternative pattern found in vanilla files
            b"BOFM" => "MFOB",
            b"DEFM" => "MFED",
            b"HGFM" => "MFGH",
            b"HBFM" => "MFBH",
            b"HSFM" => "MFSH",
            b"DLFM" => "MFLD",
            b"DVAM" => "MAVD",
            b"GVAM" => "MAVG",
            b"DVBM" => "MBVD",
            b"IDDM" => "MDDI",
            b"LDDM" => "MDDL",
            b"2IGM" => "MGI2",
            b"DVPM" => "MPVD",
            b"XMOM" => "MOMX",
            b"NTOM" => "MOTN",
            b"ISOM" => "MOSI",
            b"DLNM" => "MNLD",
            b"PVCM" => "MCVP",
            b"VUOM" => "MOUV",
            b"EPOM" => "MOPE",
            b"VLOM" => "MOLV",
            b"IDOM" => "MODI",
            b"3MOM" => "MOM3",
            b"OMOM" => "MOMO",
            b"DIFG" => "GFID",
            b"PGOM" => "MOGP",
            // Group file chunks
            b"YPOM" => "MOPY",
            b"IVOM" => "MOVI",
            b"TVOM" => "MOVT",
            b"RNOM" => "MONR",
            b"VTOM" => "MOTV",
            b"ABOM" => "MOBA",
            b"RLOM" => "MOLR",
            b"RDOM" => "MODR",
            b"NBOM" => "MOBN",
            b"RBOM" => "MOBR",
            b"VCOM" => "MOCV",
            b"2COM" => "MOC2",
            b"QILM" => "MLIQ",
            b"XGOM" => "MOGX",
            b"2YPM" => "MPY2",
            b"XVOM" => "MOVX",
            b"GQOM" => "MOQG",
            b"IROM" => "MORI",
            b"BROM" => "MORB",
            b"ATOM" => "MOTA",
            b"SBOM" => "MOBS",
            _ => "????",
        }
    }
}

impl fmt::Display for ChunkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::ChunkId;

    #[test]
    fn maps_newer_root_and_group_chunk_ids() {
        for id in [
            *b"MOUV", *b"MOPE", *b"MOLV", *b"MODI", *b"MOM3", *b"MOMO", *b"MOGX", *b"MPY2",
            *b"MOVX", *b"MOQG", *b"MFOB", *b"MFED", *b"MFGH", *b"MFBH", *b"MFSH", *b"MFLD",
            *b"MAVD", *b"MAVG", *b"MBVD", *b"MDDI", *b"MDDL", *b"MGI2", *b"MPVD", *b"MOMX",
            *b"MOTN", *b"MOSI", *b"MNLD",
        ] {
            let expected = std::str::from_utf8(&id).unwrap();
            assert_eq!(ChunkId::from_bytes(id).as_str(), expected);
        }
    }
}
