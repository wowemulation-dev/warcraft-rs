//! Build negative-test copies of a WMO root or group fixture.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example wmo_mutate -- \
//!     <identity|swapped-textures|moved-vertex|flipped-face|corrupt-chunk> \
//!     <input.wmo> <output.wmo>

use std::error::Error;
use std::fs;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use wow_wmo::{ParsedWmo, parse_wmo_with_metadata, write_parsed_group, write_parsed_root};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mutation = args.next().ok_or("missing mutation")?;
    let input = args.next().ok_or("missing input")?;
    let output = args.next().ok_or("missing output")?;

    if mutation == "corrupt-chunk" {
        let mut bytes = fs::read(&input)?;
        if bytes.len() < 256 {
            return Err("input too small to corrupt".into());
        }
        bytes.truncate(128);
        fs::write(&output, &bytes)?;
        return Ok(());
    }

    let parsed = parse_wmo_with_metadata(&mut BufReader::new(File::open(&input)?))?.wmo;
    let mut writer = BufWriter::new(File::create(&output)?);
    match parsed {
        ParsedWmo::Root(mut root) => {
            match mutation.as_str() {
                "identity" => {}
                "swapped-textures" => {
                    if root.textures.len() < 2 {
                        return Err("fewer than two textures".into());
                    }
                    root.textures.swap(0, 1);
                }
                "moved-vertex" | "flipped-face" => {
                    return Err(format!("{mutation} requires a WMO group").into());
                }
                other => return Err(format!("unknown mutation '{other}'").into()),
            }
            write_parsed_root(&mut writer, &root)?;
        }
        ParsedWmo::Group(mut group) => {
            match mutation.as_str() {
                "identity" => {}
                "moved-vertex" => {
                    let vertex = group
                        .vertex_positions
                        .first_mut()
                        .ok_or("group has no vertices")?;
                    vertex.x += 15.0;
                    vertex.z += 10.0;
                }
                "flipped-face" => {
                    if group.vertex_indices.len() < 3 {
                        return Err("group has no triangles".into());
                    }
                    for triangle in group.vertex_indices.as_chunks_mut::<3>().0 {
                        triangle.swap(1, 2);
                    }
                }
                "swapped-textures" => {
                    return Err("swapped-textures requires a WMO root".into());
                }
                other => return Err(format!("unknown mutation '{other}'").into()),
            }
            write_parsed_group(&mut writer, &group)?;
        }
    }
    Ok(())
}
