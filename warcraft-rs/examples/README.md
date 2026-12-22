# warcraft-rs Examples

This directory contains examples demonstrating the usage of the warcraft-rs CLI tool.

## Available Examples

### tree_visualization_demo.rs

Demonstrates the tree visualization utility used by various CLI commands to display hierarchical
file format structures.

### m2_render.rs

Renders M2 model geometry to side/front PNG views with embedded pre-WotLK
skins or external `.skin` profiles. Supports skinning, billboard bones, M2
lights, animated texture/color/transparency tracks, particles, ribbons, and
pre-6.x legacy `.anim` files. Use `--skin N`, `--animation ID`,
`--time SECONDS`, and `--debug-markers` for inspection.

### wmo_render.rs

Renders WMO group geometry to front/side PNG views. Pass a root WMO with
sibling groups or explicit group files. Supports pre-6.x WMO materials and
shader layers, vertex colors, MOLR lights, MFOG fog, MLIQ liquids, internal
MODD/MODN doodads, and portal/visible-block debug markers. Use
`--doodad-set N`, `--no-doodads`, `--time SECONDS`, and `--debug-markers`.

### adt_render.rs

Renders ADT terrain with BLP textures, mipmaps, MCAL layer blending, MCNR
normals, MCCV vertex colors, MCLV baked vertex lighting, MCSH shadows, terrain
holes, and typed MCLQ/MH2O liquid surfaces (water, ocean, magma, slime) to
oblique and north-up top-down PNG views. Loads split Cataclysm+ companions
automatically and supports Cataclysm `_tex1`/`_obj1` LOD files with `--lod 1`.
Placed M2/WMO models include lights, fog, terrain-material environment maps,
internal WMO doodads, and debug markers. Textures are read from one or more
MPQ archives.

```bash
cargo run -p warcraft-rs --example adt_render --     --out OUT_DIR --mpq data/texture.MPQ --mpq data/common.MPQ world.adt
```

Use `--untextured` for fallback layer colors, `--mesh-only` for neutral shaded
terrain geometry without textures, models, or liquids, `--no-models` to skip
placed M2/WMO models, `--width`/`--height` to choose
render size, `--uv-repeat` (default 8, matching terrain shader tiling),
`--z-scale` for vertical exaggeration, `--time` to sample MCLY animated
layer offsets, `--lod 0|1` to select split terrain LOD companions, and
`--debug-markers` to overlay audio emitters, flight bounds, predicted-texture
cells, WMO portals/visible blocks/lights/fog, and M2 attachments/cameras/
events/lights.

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
