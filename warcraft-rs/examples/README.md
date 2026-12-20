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
