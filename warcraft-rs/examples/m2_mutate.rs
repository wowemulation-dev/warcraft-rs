//! Build negative-test copies of an M2 fixture.
//!
//! Usage:
//!   cargo run -p warcraft-rs --example m2_mutate -- \
//!     <identity|moved-vertex|moved-bone|corrupt-chunk> <input.m2> <output.m2>

use std::error::Error;
use std::fs;
use wow_m2::M2Model;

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

    let format = M2Model::load(&input)?;
    let mut model = format.model().clone();
    match mutation.as_str() {
        "identity" => {}
        "moved-vertex" => {
            let vertex = model.vertices.first_mut().ok_or("model has no vertices")?;
            vertex.position.x += 15.0;
            vertex.position.z += 10.0;
        }
        "moved-bone" => {
            if model.bones.is_empty() {
                return Err("model has no bones".into());
            }
            for bone in &mut model.bones {
                bone.pivot.x += 15.0;
                bone.pivot.z += 10.0;
            }
        }
        other => return Err(format!("unknown mutation '{other}'").into()),
    }
    model.save(&output)?;
    Ok(())
}
