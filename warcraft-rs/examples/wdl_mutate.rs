//! Build negative-test copies of a WDL fixture.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wdl_mutate -- \
//!     <identity|height|tile-removed|corrupt-chunk> <input.wdl> <output.wdl>

use std::error::Error;
use std::fs;
use std::io::Cursor;
use wow_wdl::parser::WdlParser;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mutation = args.next().ok_or("missing mutation")?;
    let input = args.next().ok_or("missing input")?;
    let output = args.next().ok_or("missing output")?;

    if mutation == "corrupt-chunk" {
        let mut bytes = fs::read(&input)?;
        bytes.truncate(4);
        fs::write(&output, &bytes)?;
        return Ok(());
    }

    let bytes = fs::read(&input)?;
    let parser = WdlParser::new();
    let mut wdl = parser.parse(&mut Cursor::new(bytes))?;
    match mutation.as_str() {
        "identity" => {}
        "height" => {
            let tile = wdl
                .heightmap_tiles
                .get_mut(&(32, 48))
                .ok_or("legacy WDL has no tile (32,48)")?;
            tile.outer_values[0] = tile.outer_values[0].wrapping_add(25);
        }
        "tile-removed" => {
            if wdl.heightmap_tiles.remove(&(32, 48)).is_none() {
                return Err("legacy WDL has no tile (32,48)".into());
            }
        }
        other => return Err(format!("unknown mutation '{other}'").into()),
    }

    let output_parser = WdlParser::with_version(wdl.version);
    let mut output_bytes = Cursor::new(Vec::new());
    output_parser.write(&mut output_bytes, &wdl)?;
    fs::write(&output, output_bytes.into_inner())?;
    Ok(())
}
