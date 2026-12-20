# Round-Trip and Write Contracts

The editing stack uses a lossless-first contract. Each format has an explicit
round-trip guarantee and a checked write path. Renderers, corpus sweeps, and
conversion tools are verification layers, not substitutes for these gates.

## Format Guarantees

| Format | No-edit round-trip | Write gate |
| --- | --- | --- |
| ADT | Byte-identical for root and split companion sets | `AdtSet::to_files_checked`, `AdtSet::write_to_dir` |
| WDT | Byte-identical | `WdtWriter::write_checked` |
| WDL | Byte-identical | `WdlParser::write_checked`, `WdlParser::to_bytes_checked` |
| WMO | Byte-identical for parsed roots and groups | `write_parsed_root_checked`, `write_parsed_group_checked` |
| BLP | Byte-identical for BLP1/BLP2 fixtures and corpus | `encode_blp_checked`; `encode_blp` reparses internal outputs |
| M2 (MD20) | Semantic and idempotent, not byte-identical | `M2Model::write_checked`, `M2Model::to_bytes_checked` |
| DBC (WDBC) | Semantic and deterministic, not byte-identical | `DbcWriter::write_records_checked` |
| MPQ | Content-preserving rebuild or V4 upgrade, not byte-identical | `rebuild_archive` with `verify: true` |

## ADT

Unknown top-level chunks, chunk order, `MCNK` subchunk order, extra
subchunks, and historical declared-size quirks are preserved verbatim. A
size-changing edit recalculates the affected declared sizes. Duplicate extra
subchunk IDs are emitted with their original multiplicity.

`AdtSet` is the write document. `to_files_checked` validates, serializes,
reparses, and revalidates the complete split set. `write_to_dir` stages every
file to a temporary sibling, validates all targets, backs up existing files,
swaps the full set, removes stale companions, and rolls back on failure.
`merge_primary` remains read-only preview; lossy companion merges are refused.

## WDT and WDL

Unknown top-level chunks and their order are preserved. WDL conversion
retains unknown top-level chunks. Checked writes validate before
serialization, serialize in memory, reparse, and revalidate before touching
the destination writer.

## WMO

Parsed root and group serialization preserves original chunk order and
verbatim unknown chunks. Checked writers run parser validation, serialize in
memory, reparse, and revalidate before writing. The older high-level
`WmoWriter` type path is not the parsed editing gate.

## BLP

BLP1 and BLP2 no-edit serialization is byte-identical, including declared
trailing bytes and sub-4x4 DXT mipmap sizing. `encode_blp` reparses in-memory
outputs and rejects mismatches; BLP0 files with external mipmaps skip that
in-memory comparison. `encode_blp_checked` rejects BLP0 external mipmaps
because their mipmap files are outside the single-file reparse boundary.

## M2

The supported game clients through 5.4.8 use legacy MD20 files. No-edit MD20
serialization is semantic and idempotent rather than byte-identical because
the writer normalizes raw section layout and offsets. Parsed structures, raw
animation blobs, embedded skins, and header arrays must survive; a second
write of the reparsed output must be byte-identical to the first.

Chunked MD21 parsing captures unknown top-level chunks for inspection, but
the editing write path targets legacy MD20 files.

## DBC

WDBC editing is semantic and deterministic, not byte-identical. The writer
rebuilds and deduplicates the string block, so original string offsets,
padding, and string ordering are not preserved. A schema must describe all
record fields; schema discovery is the bridge for real tables.

WDB2 and WDB5 writers support semantic conversion for the modeled header and
record layout. They are not byte-preserving containers for unmodeled DB2
field layouts or compression metadata. Checked writes reparse with the same
schema and compare every value, including nested arrays and resolved strings.

## MPQ

`rebuild_archive` guarantees file-name and file-content preservation for the
rebuildable archive contents. Archive bytes, hash/block table layout, and
compression choices are not preserved. Signature files and patch metadata
are excluded from rebuildable content checks. Format upgrades (for example
V1 to V4 with HET/BET tables) must preserve every rebuildable file's path and
contents and pass verification.

## Blender / Python Bridge

`ffi/wow-blender` exposes staged ADT editing transactions to Python and
Blender. Transactions edit in memory, run the format's checked serialize and
reparse gate, commit through the atomic split-set writer, and support rollback
to the last opened or committed state. The Blender add-on must call these
transaction APIs instead of writing format bytes directly.
