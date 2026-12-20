# warcraft-rs Examples

This directory contains examples demonstrating the usage of the warcraft-rs CLI tool.

## Available Examples

### tree_visualization_demo.rs

Demonstrates the tree visualization utility used by various CLI commands to display hierarchical
file format structures.

### m2_render.rs

Renders M2 model geometry with embedded pre-WotLK skins or external `.skin`
files to front/side PNG views. Run with `--out <dir> <model.m2>...`.

### wmo_render.rs

Renders WMO group geometry to front/side PNG views. Pass a root WMO (with
sibling groups) or explicit group files. Run with `--out <dir> <root-or-group.wmo>...`.

### adt_render.rs

Renders ADT terrain with BLP textures, mipmaps, MCAL layer blending, MCNR
normals, MCCV vertex colors, MCLV baked vertex lighting, MCSH shadows, terrain
holes, and typed MCLQ/MH2O liquid surfaces (water, ocean, magma, slime) to
oblique and north-up top-down PNG views. Loads split Cataclysm+ companions automatically. Textures are read from
one or more MPQ archives.

```bash
cargo run -p warcraft-rs --example adt_render --     --out OUT_DIR --mpq data/texture.MPQ --mpq data/common.MPQ world.adt
```

Use `--untextured` for fallback layer colors, `--mesh-only` for neutral shaded
terrain geometry without textures, models, or liquids, `--no-models` to skip
placed M2/WMO models, `--width`/`--height` to choose
render size, `--uv-repeat` (default 8, matching terrain shader tiling),
`--z-scale` for vertical exaggeration, and `--time` to sample MCLY animated
layer offsets.

## Running Examples

To run an example:

```bash
cargo run --example tree_visualization_demo
```

## CLI Usage

For CLI tool examples, see the main documentation or run:

```bash
cargo run -- --help
```

This will show all available commands and their usage.
