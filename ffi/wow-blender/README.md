# wow-blender

PyO3 transaction bridge from warcraft-rs to Blender add-ons.

The add-on remains a thin UI layer. Parsing, validation, checked serialization,
and split-set atomic writes stay in the Rust format crates.

## Current Scope

`AdtTransaction` is the first staged editing transaction. It wraps `AdtSet`,
including split companions, and exposes:

- `open_adt(path)` / `AdtTransaction.open(path)`
- Chunk metadata via `chunks()` and `AdtChunk`
- MCVT height reads and staged edits (`get_heights`, `set_heights`,
  `set_height`, `set_outer_height`, `set_inner_height`)
- `validate()` before writing
- `preview_files()` to run the checked serialize-and-reparse gate in memory
- `commit(destination=None)` for the checked transactional split-set write
- `rollback()` to restore the last opened or committed state

The checked write paths for WMO, WDT, WDL, BLP, M2, and DBC are available in
their crates and can be bound next without changing the transaction model.

## Build

Normal workspace tests build the crate without the extension-module feature:

```bash
cargo test -p wow-blender
```

Build a loadable Python extension with:

```bash
cargo build -p wow-blender --release --features extension-module
```

The output is `target/release/libwow_blender.so` on Linux. Copy or symlink it
as `wow_blender.so` into a module directory on `PYTHONPATH` (or the Blender
extension wheel) before importing `wow_blender`.

## Python Usage

```python
import wow_blender

tx = wow_blender.open_adt("World/Maps/Azeroth/Azeroth_30_30.adt")
if tx.validate():
    raise RuntimeError(tx.validate())

tx.set_outer_height(0, 3, 4, 123.5)
assert tx.dirty
staged = tx.preview_files()  # checked serialize + reparse, no disk writes
tx.commit()                  # atomic split-set swap with rollback on failure
```
