# Changelog

All notable changes to wow-m2 will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Optional particle, light, and texture-animation chunks now degrade to an empty list (with a
  warning) instead of aborting the whole model parse. Classic (v256) models with malformed cosmetic
  chunks still load their geometry, skin, and textures (#57, closes #56)
- Parse the complete legacy MD20 model inside the MD21 chunk using chunk-relative offsets instead
  of returning a stub model
- `.phys` parsing now decodes the `PHYS` version and `BOXS`, `SPHS`, `CAPS`, `SHAP`, `BODY`,
  `WELJ`, and `JOIN` chunks with byte-identical round-trip serialization and verbatim preservation
  of unknown chunks. `PhysicsData` exposes the parsed chunks instead of placeholder
  collision/material fields (BREAKING)
- Legacy `.anim` files are now stored as their exact raw payload instead of a synthetic `AFID`
  section and written back byte-identically. `AnimFile::parse_legacy_with_model` decodes bone
  translation, rotation, and scaling tracks through the owning M2 model's sequence descriptors.
  `AnimMetadata::Legacy` gains `raw_data`; the invented legacy writer layout and structure
  heuristics are removed (BREAKING)
- Advanced M2 chunk parsers now follow the documented wowdev.wiki layouts: `EXPT`/`EXP2`,
  `TXAC`, `PGD1`, `PABC`, `PADC`, `PSBC`, `PEDC`, `EDGF`, `NERF`, `DETL`, `PCOL`, `PFDC`,
  and raw preservation for undocumented payloads (`WFV1`-`WFV3`, `DBOC`, `AFRA`, `DPIV`).
  M2Array offsets inside chunks are honored, `PFDC` reuses the `.phys` parser, and the `PCOL`
  writer emits offsets matching its output arrays. Placeholder nested-emitter and waterfall
  parameter structures were removed (BREAKING)
- `.skel` parsing now decodes the `SKL1`, `SKS1`, `SKB1`, `SKA1`, `SKPD`, `AFID`, and
  `BFID` chunk stream, including `M2CompBone` records, key bone lookups, animation sequences,
  attachments, and the parent skeleton reference. `.bone` parsing now decodes the `BIDA` bone
  IDs and `BOMT` 4x4 offset matrices. The fabricated `BoneNode`, `AnimationTrack`,
  `InterpolationType`, and synthetic `.bone` keyframe structures were removed (BREAKING)

## [0.8.0] - 2026-11-30

### Changed

- Renamed the `serde-support` feature to `serde` (BREAKING)
- Removed the unused `bytes` dependency

### Fixed

- LDV1 chunk is parsed as the single 16-byte record documented on wowdev.wiki instead of an array
  of 14-byte levels (BREAKING: `LodData` fields changed; `LodLevel` and the LOD selection helpers
  were removed)

## [Unreleased]

### Added

- Extended M2 parser validation to The Burning Crusade (2.4.3) models
- Created TBC model test suite with Blood Elf and Draenei support
- Added version-specific documentation for vanilla (v256) vs TBC (v260) differences
- Implemented batch testing framework for multi-version model validation

### Fixed

- Fixed vanilla M2 embedded skin submesh parsing to use correct 32-byte alignment (empirically
  validated)
- Added version-aware submesh parsing to handle vanilla (32-byte) vs post-vanilla (48-byte) submesh
  structures
- Updated `SkinSubmesh::parse_with_version()` to correctly parse vanilla submeshes with 8×u16 +
  4×f32 layout
- Enhanced `parse_embedded_skin()` to accept M2 version parameter for proper submesh structure
  detection

### Validated

- Successfully tested TBC (v260) models: HumanMale, BloodElfMale, DraeneiMale (100% success rate)
- Confirmed embedded skin support for TBC models (v260-263 cutoff validated)
- Verified increased model complexity in TBC: more bones (140 vs 96) and larger file sizes

## [0.3.0] - 2025-08-07

### Changed

- Version bump to 0.3.0 for coordinated workspace release
- Updated dependencies and documentation

### Added

- Support for WotLK (Wrath of the Lich King) M2 model and skin formats
- Texture filename parsing functionality
- Support for old skin format in the skin-info command

### Changed

- Replaced custom BLP texture implementation with dependency on `wow-blp` crate
- `BlpTexture` is now a re-export of `wow_blp::BlpImage` for backwards compatibility

### Fixed

- Fixed mipmap offset and size arrays to use fixed-size arrays ([u32; 16]) instead of dynamic
  vectors

### Removed

- Custom BLP parsing implementation (moved to using `wow-blp` crate instead)

## [0.2.0] - 2025-06-28

### Added

- Initial release of wow-m2 crate
- Support for M2 model format parsing
- Header parsing with version detection
- Global sequences support
- Texture definitions and lookups
- Bone hierarchy parsing
- Vertex and triangle data access
- Skin file (.skin) support
- Animation sequence data
- Material and render flag support
- Bounding box calculations
- Model validation capabilities
