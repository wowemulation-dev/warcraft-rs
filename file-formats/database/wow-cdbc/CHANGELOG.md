# Changelog

All notable changes to wow-cdbc will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `TerrainMaterialTable` and `TerrainMaterialRecord` parse `TerrainMaterial.dbc`
  shader and environment-map records referenced by ADT `MCMT`

## [0.8.0] - 2026-11-30

### Changed

- Removed the unused `binrw` dependency
- MSRV raised to Rust 1.98

## [0.3.0] - 2025-08-07

### Changed

- Version bump to 0.3.0 for coordinated workspace release
- Updated dependencies and documentation

## [0.2.0] - 2025-06-28

### Added

- Initial release of wow-cdbc crate
- Support for parsing WoW client database (DBC) files
- DBD (Database Definition) file parsing for schema information
- Support for various DBC data types (strings, integers, floats)
- Localized string support
- Row-based data access
- Schema validation capabilities
