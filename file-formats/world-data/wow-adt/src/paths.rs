//! ADT tile file naming conventions.

/// Parsed components of an ADT tile filename (`<Map>_<x>_<y>.adt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdtTileName<'a> {
    /// Map name prefix.
    pub map: &'a str,
    /// Tile X coordinate.
    pub tile_x: u32,
    /// Tile Y coordinate.
    pub tile_y: u32,
}

/// Parse an ADT tile filename or stem.
#[must_use]
pub fn parse_adt_tile_name(name: &str) -> Option<AdtTileName<'_>> {
    let stem = if name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(".adt") {
        &name[..name.len() - 4]
    } else {
        name
    };
    let (prefix, y) = stem.rsplit_once('_')?;
    let (map, x) = prefix.rsplit_once('_')?;
    if map.is_empty() {
        return None;
    }
    Some(AdtTileName {
        map,
        tile_x: x.parse().ok()?,
        tile_y: y.parse().ok()?,
    })
}

/// Build an ADT tile filename from a map stem and tile coordinates.
#[must_use]
pub fn adt_file_name(map: &str, tile_x: u32, tile_y: u32) -> String {
    format!("{map}_{tile_x}_{tile_y}.adt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_builds_tile_names() {
        let parsed = parse_adt_tile_name("Azeroth_30_47.adt").unwrap();
        assert_eq!(parsed.map, "Azeroth");
        assert_eq!((parsed.tile_x, parsed.tile_y), (30, 47));
        assert_eq!(adt_file_name(parsed.map, 31, 48), "Azeroth_31_48.adt");
    }
}
