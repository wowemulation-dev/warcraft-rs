//! Build negative-test copies of a WDT fixture.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wdt_mutate -- \
//!     <identity|tile-area|tile-presence|corrupt-chunk> <input.wdt> <output.wdt>

use std::error::Error;
use std::fs;
use std::io::Cursor;
use wow_wdt::version::WowVersion;
use wow_wdt::{WdtReader, WdtWriter};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mutation = args.next().ok_or("missing mutation")?;
    let input = args.next().ok_or("missing input")?;
    let output = args.next().ok_or("missing output")?;

    if mutation == "corrupt-chunk" {
        let mut bytes = fs::read(&input)?;
        bytes.truncate(64);
        fs::write(&output, &bytes)?;
        return Ok(());
    }

    let bytes = fs::read(&input)?;
    let mut reader = WdtReader::new(Cursor::new(bytes), WowVersion::Classic);
    let mut wdt = reader.read()?;
    match mutation.as_str() {
        "identity" => {}
        "tile-area" => {
            let tile = wdt
                .main
                .get_mut(32, 48)
                .ok_or("legacy WDT has no tile (32,48)")?;
            tile.area_id = tile.area_id.wrapping_add(1);
        }
        "tile-presence" => {
            let tile = wdt
                .main
                .get_mut(32, 48)
                .ok_or("legacy WDT has no tile (32,48)")?;
            let present = tile.has_adt();
            tile.set_has_adt(!present);
        }
        other => return Err(format!("unknown mutation '{other}'").into()),
    }

    let mut output_bytes = Vec::new();
    WdtWriter::new(&mut output_bytes).write(&wdt)?;
    fs::write(&output, &output_bytes)?;
    Ok(())
}
