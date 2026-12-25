//! Build negative-test copies of an ADT fixture.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example adt_mutate -- \
//!     <identity|vertex-height|dropped-layer|swapped-texture-ids|dropped-faces|corrupt-chunk> \
//!     <input.adt> <output.adt>

use std::error::Error;
use std::fs;
use wow_adt::BuiltAdt;
use wow_adt::adt_set::AdtSet;

fn mutate(name: &str, root: &mut wow_adt::RootAdt) -> Result<(), String> {
    match name {
        "identity" => {}
        "vertex-height" => {
            let chunk = root
                .mcnk_chunks
                .iter_mut()
                .find(|chunk| {
                    chunk
                        .heights
                        .as_ref()
                        .is_some_and(|heights| !heights.heights.is_empty())
                })
                .ok_or("no chunk with heights")?;
            let heights = chunk.heights.as_mut().expect("checked above");
            heights.heights[0] += 25.0;
        }
        "dropped-layer" => {
            let mut changed = false;
            for chunk in &mut root.mcnk_chunks {
                if let Some(layers) = &mut chunk.layers
                    && layers.layers.len() > 1
                {
                    layers.layers.truncate(1);
                    chunk.header.n_layers = 1;
                    changed = true;
                }
            }
            if !changed {
                return Err("no chunk with a removable overlay layer".to_string());
            }
        }
        "swapped-texture-ids" => {
            if root.textures.len() < 2 {
                return Err("fewer than two textures".to_string());
            }
            root.textures.swap(0, 1);
        }
        "dropped-faces" => {
            let mut changed = false;
            for chunk in &mut root.mcnk_chunks {
                if chunk.heights.is_some() {
                    chunk.header.set_holes_low_res(0x0001);
                    changed = true;
                }
            }
            if !changed {
                return Err("no chunks with heights".to_string());
            }
        }
        other => return Err(format!("unknown mutation '{other}'")),
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let mutation = args.next().ok_or("missing mutation")?;
    let input = args.next().ok_or("missing input")?;
    let output = args.next().ok_or("missing output")?;

    if mutation == "corrupt-chunk" {
        let mut bytes = fs::read(&input)?;
        if bytes.len() < 1024 {
            return Err("input too small to corrupt".into());
        }
        bytes.truncate(1024);
        fs::write(&output, &bytes)?;
        return Ok(());
    }

    let merged = AdtSet::load_from_path(&input)?.merge_primary()?;
    let version = merged.version;
    let mut root = merged;
    mutate(&mutation, &mut root).map_err(Box::<dyn Error>::from)?;
    let built = BuiltAdt::from_root_adt(root, Some(version));
    built.write_to_file(&output)?;
    Ok(())
}
