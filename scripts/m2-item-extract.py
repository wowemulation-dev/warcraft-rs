#!/usr/bin/env python3
"""Prepare a raw extracted asset tree for M2 item rendering.

The renderer consumes only raw files from this tree; this helper is a one-time
extraction step from the installed client MPQ archives. It extracts:

  - Item/ObjectComponents/**/*.m2, *.skin, *.blp
  - every .blp referenced by those M2 models (glow/particle/ribbon layers
    may live outside Item/ObjectComponents)
  - DBFilesClient/ItemDisplayInfo.dbc

Files are resolved in patch priority order (first archive wins) and written
under <raw-root>/<release>/ with original relative paths preserved.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import os
import re
import struct
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DEFAULT_CLI = REPO / "target/debug/warcraft-rs"
DEFAULT_ROOT = Path("/data/bulk/wow-items/raw")
BS = chr(92)

RELEASES = {
    "1.12.1": {
        "data_dir": "/data/bulk/wow/1.12.1/Data",
        "archives": [
            "patch-2.MPQ", "patch.MPQ", "model.MPQ", "texture.MPQ", "dbc.MPQ",
        ],
    },
    "2.4.3": {
        "data_dir": "/data/bulk/wow/2.4.3/Data",
        "archives": [
            "enUS/patch-enUS-2.MPQ", "enUS/patch-enUS.MPQ",
            "patch-2.MPQ", "patch.MPQ", "expansion.MPQ", "common.MPQ",
            "enUS/expansion-locale-enUS.MPQ", "enUS/locale-enUS.MPQ",
        ],
    },
    "3.3.5a": {
        "data_dir": "/data/bulk/wow/3.3.5a/Data",
        "archives": [
            "enUS/patch-enUS-3.MPQ", "enUS/patch-enUS-2.MPQ", "enUS/patch-enUS.MPQ",
            "patch-3.MPQ", "patch-2.MPQ", "patch.MPQ", "lichking.MPQ",
            "expansion.MPQ", "common-2.MPQ", "common.MPQ",
            "enUS/lichking-locale-enUS.MPQ", "enUS/expansion-locale-enUS.MPQ",
            "enUS/locale-enUS.MPQ",
        ],
    },
    "4.3.4": {
        "data_dir": "/data/bulk/wow/4.3.4/4.3.4/Data",
        "archives": [
            "enUS/wow-update-enUS-15595.MPQ", "enUS/wow-update-enUS-15354.MPQ",
            "enUS/wow-update-enUS-15211.MPQ", "wow-update-base-15595.MPQ",
            "wow-update-base-15354.MPQ", "wow-update-base-15211.MPQ",
            "expansion3.MPQ", "expansion2.MPQ", "expansion1.MPQ",
            "world.MPQ", "world2.MPQ", "art.MPQ", "base-Win.MPQ", "alternate.MPQ",
            "enUS/locale-enUS.MPQ", "enUS/expansion1-locale-enUS.MPQ",
            "enUS/expansion2-locale-enUS.MPQ", "enUS/expansion3-locale-enUS.MPQ",
        ],
    },
    "5.4.8": {
        "data_dir": "/data/bulk/wow/5.4.8/5.4.8/Data",
        "archives": [
            "wow-update-base-18273.MPQ", "wow-update-base-17898.MPQ",
            "wow-update-base-17688.MPQ", "wow-update-base-17645.MPQ",
            "wow-update-base-17538.MPQ", "wow-update-base-17345.MPQ",
            "wow-update-base-17325.MPQ", "wow-update-base-17266.MPQ",
            "wow-update-base-17116.MPQ", "wow-update-base-16965.MPQ",
            "wow-update-base-16844.MPQ", "wow-update-base-16650.MPQ",
            "wow-update-base-16516.MPQ", "wow-update-base-16357.MPQ",
            "wow-update-base-16309.MPQ", "wow-update-base-16057.MPQ",
            "wow-update-base-16048.MPQ", "wow-update-base-16016.MPQ",
            "expansion4.MPQ", "expansion3.MPQ", "expansion2.MPQ", "expansion1.MPQ",
            "world.MPQ", "itemtexture.MPQ", "texture.MPQ", "model.MPQ",
            "misc.MPQ", "base-Win.MPQ", "alternate.MPQ",
        ],
    },
}


DBC_SOURCES = {
    "1.12.1": ("dbc.MPQ", ["patch.MPQ", "patch-2.MPQ"]),
    "2.4.3": ("enUS/locale-enUS.MPQ", ["enUS/patch-enUS.MPQ", "enUS/patch-enUS-2.MPQ"]),
    "3.3.5a": (
        "enUS/locale-enUS.MPQ",
        ["enUS/patch-enUS.MPQ", "enUS/patch-enUS-2.MPQ", "enUS/patch-enUS-3.MPQ"],
    ),
    "4.3.4": (
        "enUS/locale-enUS.MPQ",
        [
            "enUS/wow-update-enUS-15211.MPQ",
            "enUS/wow-update-enUS-15354.MPQ",
            "enUS/wow-update-enUS-15595.MPQ",
        ],
    ),
    "5.4.8": (
        "misc.MPQ",
        [
            "wow-update-base-16016.MPQ", "wow-update-base-16048.MPQ",
            "wow-update-base-16057.MPQ", "wow-update-base-16309.MPQ",
            "wow-update-base-16357.MPQ", "wow-update-base-16516.MPQ",
            "wow-update-base-16650.MPQ", "wow-update-base-16844.MPQ",
            "wow-update-base-16965.MPQ", "wow-update-base-17116.MPQ",
            "wow-update-base-17266.MPQ", "wow-update-base-17325.MPQ",
            "wow-update-base-17345.MPQ", "wow-update-base-17538.MPQ",
            "wow-update-base-17645.MPQ", "wow-update-base-17688.MPQ",
            "wow-update-base-17898.MPQ", "wow-update-base-18273.MPQ",
        ],
    ),
}


def wants(path: str) -> bool:
    parts = path.replace("/", BS).lower().split(BS)
    return "item" in parts and "objectcomponents" in parts and path.lower().endswith(
        (".m2", ".skin", ".blp")
    )


def run_checked(cmd, label):
    result = subprocess.run(cmd, capture_output=True, text=True, errors="replace")
    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"{label} failed rc={result.returncode}: {detail[:500]}")
    return result



def parse_m2_texture_names(path: Path) -> list[str]:
    """Read M2 texture filename strings from a legacy MD20 file.

    Only header fields up to the M2 texture array are needed. Layout matches
    WoW 1.12.1 through 5.4.8 (pre-Legion MD20).
    """
    try:
        data = path.read_bytes()
    except OSError:
        return []
    if len(data) < 0x60 or data[:4] != b"MD20":
        return []
    version = struct.unpack_from("<I", data, 4)[0]
    if version >= 274:
        return []
    offset = 0x14
    offset += 8 * 3  # global sequences, animations, animation lookup
    if version <= 263:
        offset += 8  # playable animation lookup
    offset += 8 * 3  # bones, key bone lookup, vertices
    offset += 8 if version <= 263 else 4  # views / num skin profiles
    offset += 8  # color animations
    if offset + 8 > len(data):
        return []
    count, array_offset = struct.unpack_from("<II", data, offset)
    if count == 0 or count > 100_000 or array_offset + count * 16 > len(data):
        return []
    names: list[str] = []
    for index in range(count):
        entry = array_offset + index * 16
        _, _, str_count, str_offset = struct.unpack_from("<IIII", data, entry)
        if str_count == 0 or str_offset >= len(data):
            continue
        end = min(len(data), str_offset + min(str_count, 260))
        raw = data[str_offset:end].split(b"\x00", 1)[0]
        if raw:
            names.append(raw.decode("latin1", errors="replace"))
    return names


def extract_referenced_textures(
    release: str,
    out_dir: Path,
    cli: Path,
    archives: list[Path],
    all_blp: dict[str, tuple[Path, str]],
    winners: dict[str, tuple[Path, str]],
    clean: bool,
) -> int:
    """Extract BLP files referenced by extracted item M2 models."""
    referenced: set[str] = set()
    for model in out_dir.rglob("*"):
        if model.is_file() and model.suffix.lower() == ".m2":
            for name in parse_m2_texture_names(model):
                normalized = name.replace("/", BS).lstrip(BS).lower()
                if normalized.endswith(".blp"):
                    referenced.add(normalized)
    by_archive: dict[Path, list[str]] = defaultdict(list)
    resolved = 0
    for key in sorted(referenced):
        if key in winners:
            resolved += 1
            continue
        candidate = all_blp.get(key)
        if candidate is None:
            basename = key.rsplit(BS, 1)[-1]
            candidate = all_blp.get(basename)
        if candidate is None:
            continue
        archive, path = candidate
        winners[key] = (archive, path)
        resolved += 1
        target = out_dir / path.replace(BS, "/")
        if not clean and target.is_file() and target.stat().st_size > 0:
            continue
        by_archive[archive].append(path)
    extracted = 0
    for archive in archives:
        paths = by_archive.get(archive)
        if not paths:
            continue
        for index in range(0, len(paths), 2000):
            batch = paths[index:index + 2000]
            run_checked(
                [
                    str(cli), "mpq", "extract", "--output", str(out_dir),
                    "--preserve-paths", str(archive), *batch,
                ],
                f"extract referenced textures {release} {archive.name}",
            )
            extracted += len(batch)
        print(
            f"[{release}] extracted {len(paths)} referenced textures "
            f"from {archive.name}",
            flush=True,
        )
    print(
        f"[{release}] referenced textures: {len(referenced)} found, "
        f"{resolved} resolved, {extracted} extracted",
        flush=True,
    )
    return extracted

def extract_release(release: str, root: Path, cli: Path, clean: bool) -> dict:
    cfg = RELEASES[release]
    data_dir = Path(cfg["data_dir"])
    out_dir = root / release
    if clean and out_dir.exists():
        import shutil
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    archives = []
    for name in cfg["archives"]:
        path = Path(name)
        if not path.is_absolute():
            path = data_dir / path
        if path.is_file():
            archives.append(path)
        else:
            print(f"[{release}] missing archive {path}", file=sys.stderr, flush=True)

    start = time.perf_counter()
    # Resolve each path to the highest-priority archive that contains it.
    winners: dict[str, tuple[Path, str]] = {}
    all_blp: dict[str, tuple[Path, str]] = {}
    all_blp_basenames: dict[str, tuple[Path, str]] = {}
    for archive in archives:
        if archive.name.lower().startswith("wow-update-"):
            continue
        result = run_checked([str(cli), "mpq", "list", str(archive)], f"list {archive}")
        count = 0
        for line in result.stdout.splitlines():
            path = line.strip()
            if not path or path.startswith("("):
                continue
            normalized = path.replace("/", BS)
            lower = normalized.lower()
            if lower.endswith(".blp"):
                if lower not in all_blp:
                    all_blp[lower] = (archive, path)
                basename = lower.rsplit(BS, 1)[-1]
                if basename not in all_blp_basenames:
                    all_blp_basenames[basename] = (archive, path)
            if not wants(normalized):
                continue
            key = lower
            if key in winners:
                continue
            winners[key] = (archive, path)
            count += 1
        if count:
            print(f"[{release}] list {archive.name}: {count} new files", flush=True)
    for basename, entry in all_blp_basenames.items():
        all_blp.setdefault(basename, entry)
    print(f"[{release}] selected {len(winners)} raw files", flush=True)

    by_archive: dict[Path, list[tuple[str, str]]] = defaultdict(list)
    existing = 0
    for key, (archive, path) in winners.items():
        target = out_dir / path.replace(BS, "/")
        if not clean and target.is_file() and target.stat().st_size > 0:
            existing += 1
            continue
        by_archive[archive].append((key, path))
    if existing:
        print(f"[{release}] skipping {existing} existing raw files", flush=True)

    extracted = 0
    for archive in archives:
        items = by_archive.get(archive)
        if not items:
            continue
        paths = [p for _, p in items]
        for index in range(0, len(paths), 2000):
            batch = paths[index:index + 2000]
            run_checked(
                [
                    str(cli), "mpq", "extract", "--output", str(out_dir),
                    "--preserve-paths", str(archive), *batch,
                ],
                f"extract {release} {archive.name}",
            )
            extracted += len(batch)
        print(f"[{release}] extracted {len(paths)} files from {archive.name}", flush=True)

    extract_referenced_textures(release, out_dir, cli, archives, all_blp, winners, clean)

    # ItemDisplayInfo.dbc may live in a patch archive; always resolve it via
    # the base archive + patch chain so binary PTCH files are applied.
    dbc_target = out_dir / "DBFilesClient" / "ItemDisplayInfo.dbc"
    if clean or not dbc_target.is_file() or dbc_target.stat().st_size == 0:
        base_name, patch_names = DBC_SOURCES[release]
        base = data_dir / base_name
        patches = [data_dir / name for name in patch_names if (data_dir / name).is_file()]
        if base.is_file():
            cmd = [
                str(cli), "mpq", "extract", str(base), "--output", str(out_dir),
                "--preserve-paths",
            ]
            for patch in patches:
                cmd.extend(["--patch", str(patch)])
            cmd.append("DBFilesClient" + BS + "ItemDisplayInfo.dbc")
            try:
                run_checked(cmd, f"patch-chain extract {release} ItemDisplayInfo.dbc")
                print(f"[{release}] extracted patched ItemDisplayInfo.dbc", flush=True)
            except Exception as error:
                print(f"[{release}] WARNING: {error}", file=sys.stderr, flush=True)

    elapsed = time.perf_counter() - start
    size = sum(p.stat().st_size for p in out_dir.rglob("*") if p.is_file())
    counts = defaultdict(int)
    for p in out_dir.rglob("*"):
        if p.is_file():
            counts[p.suffix.lower()] += 1
    print(
        f"[{release}] done in {elapsed:.1f}s: {dict(counts)} "
        f"({size / (1 << 20):.1f} MiB) -> {out_dir}",
        flush=True,
    )
    return {"release": release, "files": dict(counts), "bytes": size, "seconds": elapsed}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clients", nargs="+", default=list(RELEASES), choices=list(RELEASES))
    parser.add_argument("--root", default=str(DEFAULT_ROOT))
    parser.add_argument("--cli", default=str(DEFAULT_CLI))
    parser.add_argument("--clean", action="store_true")
    args = parser.parse_args(argv)
    root = Path(args.root)
    root.mkdir(parents=True, exist_ok=True)
    cli = Path(args.cli)
    if not cli.is_file():
        parser.error(f"warcraft-rs CLI not found: {cli}")
    failed = 0
    for release in args.clients:
        try:
            extract_release(release, root, cli, args.clean)
        except Exception as error:
            failed += 1
            print(f"[{release}] ERROR: {error}", file=sys.stderr, flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
