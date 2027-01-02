# Changelog

All notable changes to wow-blp will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `Compression::Raw3Duplicate` for BLP2 color encoding 4 (`COLOR_ARGB8888_2`),
  decoded as uncompressed BGRA while preserving the raw encoding byte
- BLP2 mipmap flag helpers: `BlpFlags::is_atlasable()` and
  `BlpHeader::is_atlasable()` for bit `0x10`
- Regression tests for BLP2 encoding 4, alpha-depth flags, mipmap flags, cube-map
  mip counts, and DXT/non-DXT preferred-format handling
- Regression test for the BLP palette RGB/BGR channel order (issue #54), using the real-world
  `yellowaura.blp` yellow aura texture. Decoding now asserts the aura renders yellow (R ≥ B)
  rather than cyan. Also wires up the missing `tests/lib.rs` entry point so the integration
  tests under `tests/integration/` are actually compiled and run

### Fixed

- BLP2 `has_mipmaps()` now reads only the low nibble of the field, and cube-map
  mip counts use the face size instead of the six-face strip width
- BLP2 alpha bit depth is masked to six bits (so `0x48` reports and decodes as
  8-bit alpha), and uncompressed Raw3 reports 8-bit alpha
- `parse_blp` no longer panics on a BLP mip whose `offset + size` overflows `u32` (issue #72).
  `check_bounds` now computes the end offset in `u64` and returns `Error::OutOfBounds`
  instead. This covers the RAW1, RAW3 and JPEG content paths
- DXT mip levels read the full `ceil(width/4) x ceil(height/4)` block grid, so mips whose
  side is not a multiple of 4 no longer lose blocks (issue #70)
- BLP2 files with any defined preferred-format value parse. Unmapped values are preserved
  as raw bytes and round-trip unchanged (issue #71)

## [0.8.0] - 2026-11-30

### Changed

- Removed the unused `bytes` dependency
- MSRV raised to Rust 1.98

## [0.3.0] - 2025-08-07

### Changed

- Version bump to 0.3.0 for coordinated workspace release
- Updated dependencies and documentation

## [0.2.0] - 2025-06-28

### Added

- Initial release of wow-blp crate
- Support for BLP texture format versions 0, 1, and 2
- JPEG compression support (BLP0/BLP1)
- Palette-based compression support
- DXT1, DXT3, DXT5 compression support (BLP2)
- Uncompressed BGRA format support
- Mipmap support with automatic generation
- Conversion to/from standard image formats (PNG, JPEG)
- Alpha channel preservation
- Command-line tool for BLP conversion
