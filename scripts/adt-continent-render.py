#!/usr/bin/env python3
"""Render high-resolution top-down continent maps for every legacy client.

The script extracts continent ADT tiles from the installed MPQs, renders each
tile with `adt_render --top-only --fixed-tile --stats`, stitches the fixed-grid
tiles into one streaming PNG per continent, and records detailed timing and
throughput metrics.

Default output root is /data/bulk/wow-renders. Each client writes:

  work/<release>/adt/<Map>/...         resolved ADT split sets
  work/<release>/tiles/<Map>/*.png     per-tile fixed-grid renders
  <release>/<Map>/<Map>_<size>.png     stitched continent image
  performance.json / performance.csv / PERFORMANCE.md

Usage:
  cargo build --release -p warcraft-rs --example adt_render
  python3 scripts/adt-continent-render.py --size 512 --jobs 8

  # resume a partial extraction or restrict a run
  python3 scripts/adt-continent-render.py --clients 4.3.4 5.4.8 --skip-extract
"""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import hashlib
import importlib.util
import json
import os
import resource
import statistics
import struct
import subprocess
import sys
import time
import zlib
from datetime import datetime, timezone
from pathlib import Path

from PIL import Image

REPO = Path(__file__).resolve().parent.parent
DEFAULT_CLI = REPO / "target/debug/warcraft-rs"
DEFAULT_RENDERER = REPO / "target/release/examples/adt_render"
DEFAULT_OUT = Path("/data/bulk/wow-renders")
BACKGROUND = (16, 18, 24)
RENDER_RE = __import__("re").compile(
    r"rendered (\d+) chunks, (\d+) triangles, (\d+) water triangles, "
    r"(\d+)/(\d+) textures \((\d+) height layers\)"
)
STATS_PREFIX = "STATS "
PNG_ROW_CHUNK = 1 << 20

# Archives are listed in lookup priority order (first wins; patches first).
RELEASES = {
    "1.12.1": {
        "data_dir": "/data/bulk/wow/1.12.1/Data",
        "archives": [
            "patch-2.MPQ",
            "patch.MPQ",
            "terrain.MPQ",
            "texture.MPQ",
            "model.MPQ",
            "wmo.MPQ",
        ],
        "maps": ["Azeroth", "Kalimdor"],
        "patch_chain": False,
    },
    "2.4.3": {
        "data_dir": "/data/bulk/wow/2.4.3/Data",
        "archives": ["patch-2.MPQ", "patch.MPQ", "expansion.MPQ", "common.MPQ"],
        "maps": ["Azeroth", "Kalimdor", "Expansion01"],
        "patch_chain": False,
    },
    "3.3.5a": {
        "data_dir": "/data/bulk/wow/3.3.5a/Data",
        "archives": [
            "patch-3.MPQ",
            "patch-2.MPQ",
            "patch.MPQ",
            "lichking.MPQ",
            "expansion.MPQ",
            "common-2.MPQ",
            "common.MPQ",
        ],
        "maps": ["Azeroth", "Kalimdor", "Expansion01", "Northrend"],
        "patch_chain": False,
    },
    "4.3.4": {
        "data_dir": "/data/bulk/wow/4.3.4/4.3.4/Data",
        "archives": [
            "wow-update-base-15595.MPQ",
            "wow-update-base-15354.MPQ",
            "wow-update-base-15211.MPQ",
            "expansion3.MPQ",
            "expansion2.MPQ",
            "expansion1.MPQ",
            "world.MPQ",
            "world2.MPQ",
            "art.MPQ",
            "base-Win.MPQ",
            "base-OSX.MPQ",
            "alternate.MPQ",
            "enUS/locale-enUS.MPQ",
            "enUS/expansion1-locale-enUS.MPQ",
            "enUS/expansion2-locale-enUS.MPQ",
            "enUS/expansion3-locale-enUS.MPQ",
            "enUS/wow-update-enUS-15595.MPQ",
            "enUS/wow-update-enUS-15354.MPQ",
            "enUS/wow-update-enUS-15211.MPQ",
        ],
        "maps": ["Azeroth", "Kalimdor", "Expansion01", "Northrend"],
        "patch_chain": False,
    },
    "5.4.8": {
        "data_dir": "/data/bulk/wow/5.4.8/5.4.8/Data",
        "archives": [
            "wow-update-base-18273.MPQ",
            "wow-update-base-17898.MPQ",
            "wow-update-base-17688.MPQ",
            "wow-update-base-17645.MPQ",
            "wow-update-base-17538.MPQ",
            "wow-update-base-17345.MPQ",
            "wow-update-base-17325.MPQ",
            "wow-update-base-17266.MPQ",
            "wow-update-base-17116.MPQ",
            "wow-update-base-16965.MPQ",
            "wow-update-base-16844.MPQ",
            "wow-update-base-16650.MPQ",
            "wow-update-base-16516.MPQ",
            "wow-update-base-16357.MPQ",
            "wow-update-base-16309.MPQ",
            "wow-update-base-16057.MPQ",
            "wow-update-base-16048.MPQ",
            "wow-update-base-16016.MPQ",
            "expansion4.MPQ",
            "expansion3.MPQ",
            "expansion2.MPQ",
            "expansion1.MPQ",
            "world.MPQ",
            "texture.MPQ",
            "model.MPQ",
            "base-Win.MPQ",
            "base-OSX.MPQ",
            "alternate.MPQ",
        ],
        "maps": ["Azeroth", "Kalimdor", "Expansion01", "Northrend", "HawaiiMainLand"],
        "patch_chain": True,
    },
}


def load_sweep_module():
    spec = importlib.util.spec_from_file_location(
        "adt_render_sweep", REPO / "scripts" / "adt-render-sweep.py"
    )
    if spec is None or spec.loader is None:
        raise RuntimeError("could not load adt-render-sweep.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def sha256_file(path: Path) -> str | None:
    if not path.is_file():
        return None
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def host_info() -> dict:
    cpu_model = None
    try:
        for line in Path("/proc/cpuinfo").read_text().splitlines():
            if line.startswith("model name"):
                cpu_model = line.split(":", 1)[1].strip()
                break
    except OSError:
        pass
    memory_total_kb = None
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                memory_total_kb = int(line.split()[1])
                break
    except OSError:
        pass
    return {
        "hostname": os.uname().nodename,
        "platform": os.uname().sysname,
        "kernel": os.uname().release,
        "cpu_model": cpu_model,
        "logical_cpus": os.cpu_count(),
        "memory_total_kb": memory_total_kb,
    }


def png_chunk(kind: bytes, data: bytes) -> bytes:
    return (
        struct.pack(">I", len(data))
        + kind
        + data
        + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
    )


class StreamingPng:
    """Stream RGB scanlines into a PNG without holding the full image."""

    def __init__(self, path: Path, width: int, height: int, level: int = 6):
        self.path = path
        self.file = path.open("wb")
        self.file.write(b"\x89PNG\r\n\x1a\n")
        self.file.write(
            png_chunk(
                b"IHDR",
                struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0),
            )
        )
        self.compressor = zlib.compressobj(level)
        self.buffer = bytearray()
        self.closed = False

    def write_row(self, row: bytes) -> None:
        self.buffer.extend(self.compressor.compress(b"\x00" + row))
        if len(self.buffer) >= PNG_ROW_CHUNK:
            self.flush_idat()

    def flush_idat(self) -> None:
        if self.buffer:
            self.file.write(png_chunk(b"IDAT", bytes(self.buffer)))
            self.buffer.clear()

    def finish(self) -> None:
        self.buffer.extend(self.compressor.flush())
        self.flush_idat()
        self.file.write(png_chunk(b"IEND", b""))
        self.file.close()
        self.closed = True

    def abort(self) -> None:
        if not self.closed:
            self.file.close()
            self.closed = True
            try:
                self.path.unlink()
            except OSError:
                pass


def stitch_continent(rows, tile_size: int, out_path: Path, png_level: int = 6) -> dict:
    """Stitch fixed 512-grid tile PNGs using O(row) memory."""
    start = time.perf_counter()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    pngs = {
        (row["x"], row["y"]): row["png"]
        for row in rows
        if row.get("png") is not None and row["png"].is_file()
    }
    if not rows:
        raise RuntimeError("cannot stitch an empty tile list")
    xs = [row["x"] for row in rows]
    ys = [row["y"] for row in rows]
    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    cols = max_x - min_x + 1
    grid_rows = max_y - min_y + 1
    width = cols * tile_size
    height = grid_rows * tile_size
    bg_tile = bytes(BACKGROUND) * (tile_size * tile_size)
    tile_stride = tile_size * 3
    png = StreamingPng(out_path, width, height, png_level)
    try:
        for line in range(grid_rows):
            y = min_y + line
            tile_row: list[bytes] = []
            for col in range(cols):
                x = min_x + col
                tile_path = pngs.get((x, y))
                if tile_path is None:
                    tile_row.append(bg_tile)
                    continue
                with Image.open(tile_path) as source:
                    image = source.convert("RGB")
                    if image.size != (tile_size, tile_size):
                        image = image.resize(
                            (tile_size, tile_size), Image.Resampling.LANCZOS
                        )
                    tile_row.append(image.tobytes())
            for local_y in range(tile_size):
                start_offset = local_y * tile_stride
                end_offset = start_offset + tile_stride
                scanline = b"".join(
                    tile[start_offset:end_offset] for tile in tile_row
                )
                png.write_row(scanline)
        png.finish()
    except BaseException:
        png.abort()
        raise
    stitch_seconds = time.perf_counter() - start
    return {
        "path": str(out_path),
        "width": width,
        "height": height,
        "cols": cols,
        "rows": grid_rows,
        "min_x": min_x,
        "max_x": max_x,
        "min_y": min_y,
        "max_y": max_y,
        "tiles_present": len(pngs),
        "png_bytes": out_path.stat().st_size,
        "stitch_seconds": stitch_seconds,
    }


def resolve_tile_lists(work_dir: Path, maps: list[str]) -> dict:
    tiles = {}
    for map_name in maps:
        tsv = work_dir / f"tiles-{map_name.lower()}.tsv"
        if not tsv.is_file():
            raise RuntimeError(f"missing tile list for {map_name}: {tsv}")
        map_tiles = {}
        for line in tsv.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            x, y, path = line.split("\t")
            map_tiles[(int(x), int(y))] = Path(path)
        tiles[map_name] = map_tiles
    return tiles


def parse_render_stdout(stdout: str):
    stats = None
    render_match = None
    for line in stdout.splitlines():
        match = RENDER_RE.search(line)
        if match:
            render_match = tuple(int(value) for value in match.groups())
        if line.startswith(STATS_PREFIX):
            try:
                stats = json.loads(line[len(STATS_PREFIX) :])
            except json.JSONDecodeError:
                stats = None
    return render_match, stats


def render_one(
    renderer: Path,
    out_dir: Path,
    archives: list[Path],
    render_args: list[str],
    size: int,
    row: dict,
):
    mpq_args = []
    for archive in archives:
        mpq_args.extend(["--mpq", str(archive)])
    cmd = [
        str(renderer),
        "--out",
        str(out_dir),
        "--width",
        str(size),
        "--height",
        str(size),
        "--top-only",
        "--fixed-tile",
        "--stats",
        *mpq_args,
        *render_args,
        str(row["adt"]),
    ]
    start = time.perf_counter()
    proc = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    elapsed = time.perf_counter() - start
    return row, proc.returncode, proc.stdout, proc.stderr, elapsed


def percentile(values: list[float], fraction: float) -> float | None:
    if not values:
        return None
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, int(round((len(ordered) - 1) * fraction))))
    return ordered[index]


def process_map(
    release: str,
    map_name: str,
    tiles: dict,
    config: dict,
    archives: list[Path],
    args,
    client_dir: Path,
    work_dir: Path,
) -> dict:
    tile_rows = [
        {
            "map": map_name,
            "x": x,
            "y": y,
            "adt": path,
            "png": client_dir / "tiles" / map_name / f"{Path(path).stem}.png",
        }
        for (x, y), path in sorted(tiles.items())
    ]
    tile_out_dir = client_dir / "tiles" / map_name
    tile_out_dir.mkdir(parents=True, exist_ok=True)
    if args.clean:
        for row in tile_rows:
            if row["png"].exists():
                row["png"].unlink()
    rows_to_render = [
        row for row in tile_rows if args.resume and row["png"].is_file()
    ]
    reused = len(rows_to_render)
    pending = [row for row in tile_rows if not (args.resume and row["png"].is_file())]
    print(
        f"[render] {release} {map_name}: {len(pending)} pending, {reused} reused",
        flush=True,
    )

    failures = []
    stats_by_coord = {}
    timings = []
    render_start = time.perf_counter()
    progress_step = max(25, min(200, len(pending) // 10 or 1))
    if pending:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
            futures = {
                pool.submit(
                    render_one,
                    Path(args.renderer),
                    tile_out_dir,
                    archives,
                    args.render_arg,
                    args.size,
                    row,
                ): row
                for row in pending
            }
            for index, future in enumerate(
                concurrent.futures.as_completed(futures), 1
            ):
                row, rc, stdout, stderr, elapsed = future.result()
                key = (row["x"], row["y"])
                if rc != 0:
                    failures.append(
                        f"{map_name}_{row['x']}_{row['y']}: rc={rc}: "
                        f"{(stderr or stdout).strip()[:300]}"
                    )
                    continue
                render_match, stats = parse_render_stdout(stdout)
                if row["png"].is_file() and stats is not None:
                    stats_by_coord[key] = (render_match, stats)
                    timings.append(elapsed)
                elif "skipping " in stderr or "skipping " in stdout:
                    stats_by_coord[key] = (render_match, stats)
                else:
                    failures.append(
                        f"{map_name}_{row['x']}_{row['y']}: missing output or stats: "
                        f"{(stderr or stdout).strip()[:300]}"
                    )
                if index % progress_step == 0 or index == len(pending):
                    elapsed_total = time.perf_counter() - render_start
                    print(
                        f"[render] {release} {map_name}: {index}/{len(pending)} "
                        f"elapsed={elapsed_total:.1f}s",
                        flush=True,
                    )
    render_wall = time.perf_counter() - render_start

    # Validate and aggregate per-tile stats.
    rendered_tiles = 0
    empty_tiles = 0
    partial_tiles = 0
    total_triangles = 0
    total_water_triangles = 0
    total_textures_loaded = 0
    total_textures = 0
    total_prepare_ms = 0.0
    total_renderer_ms = 0.0
    total_save_ms = 0.0
    total_tile_ms = 0.0
    for row in tile_rows:
        key = (row["x"], row["y"])
        entry = stats_by_coord.get(key)
        if entry is None:
            if not (args.resume and row["png"].is_file()):
                failures.append(f"{map_name}_{row['x']}_{row['y']}: no render result")
            continue
        render_match, stats = entry
        if stats is None:
            # Empty all-hole tile skipped by renderer.
            empty_tiles += 1
            continue
        rendered_tiles += 1
        if render_match is not None:
            chunks, triangles, water_triangles, loaded, total, _layers = render_match
            if chunks != 256:
                partial_tiles += 1
            if loaded < total and not args.allow_missing_textures:
                failures.append(
                    f"{map_name}_{row['x']}_{row['y']}: missing textures {loaded}/{total}"
                )
            total_textures_loaded += loaded
            total_textures += total
            total_triangles += triangles
            total_water_triangles += water_triangles
        total_prepare_ms += float(stats.get("prepare_ms", 0.0))
        total_renderer_ms += float(stats.get("render_ms", 0.0))
        total_save_ms += float(stats.get("save_ms", 0.0))
        total_tile_ms += float(stats.get("total_ms", 0.0))

    out_path = client_dir / map_name / f"{map_name}_{args.size}.png"
    stitch_info = stitch_continent(
        tile_rows, args.size, out_path, args.png_compress_level
    )
    mean_tile_ms = statistics.fmean(timings) * 1000 if timings else None
    median_tile_ms = statistics.median(timings) * 1000 if timings else None
    p95_tile_ms = (
        percentile([value * 1000 for value in timings], 0.95) if timings else None
    )
    pixels_rendered = rendered_tiles * args.size * args.size
    map_report = {
        "tile_count": len(tile_rows),
        "rendered_tiles": rendered_tiles,
        "reused_tiles": reused,
        "empty_tiles": empty_tiles,
        "partial_chunk_tiles": partial_tiles,
        "failed_tiles": len(
            [item for item in failures if item.startswith(f"{map_name}_")]
        ),
        "triangles": total_triangles,
        "water_triangles": total_water_triangles,
        "textures_loaded": total_textures_loaded,
        "textures_total": total_textures,
        "render_wall_seconds": render_wall,
        "tiles_per_second": rendered_tiles / render_wall if render_wall > 0 else None,
        "megapixels_per_second": pixels_rendered / render_wall / 1e6
        if render_wall > 0
        else None,
        "mean_tile_wall_ms": mean_tile_ms,
        "median_tile_wall_ms": median_tile_ms,
        "p95_tile_wall_ms": p95_tile_ms,
        "renderer_prepare_ms_total": total_prepare_ms,
        "renderer_render_ms_total": total_renderer_ms,
        "renderer_save_ms_total": total_save_ms,
        "renderer_total_ms_sum": total_tile_ms,
        "stitch": stitch_info,
        "image": stitch_info["path"],
        "image_dimensions": [stitch_info["width"], stitch_info["height"]],
        "image_megapixels": stitch_info["width"] * stitch_info["height"] / 1e6,
        "image_bytes": stitch_info["png_bytes"],
    }
    print(
        f"[done] {release} {map_name}: {rendered_tiles} tiles, "
        f"{stitch_info['width']}x{stitch_info['height']} "
        f"({stitch_info['png_bytes'] / (1 << 20):.1f} MiB), "
        f"render={render_wall:.1f}s stitch={stitch_info['stitch_seconds']:.1f}s",
        flush=True,
    )
    return {"report": map_report, "failures": failures}


def process_release(release: str, args, sweep, out_root: Path) -> dict:
    config = RELEASES[release]
    client_dir = out_root / release
    work_dir = out_root / "work" / release
    work_dir.mkdir(parents=True, exist_ok=True)
    client_dir.mkdir(parents=True, exist_ok=True)
    data_dir = Path(config["data_dir"])
    archives = sweep.resolve_archives(data_dir, config["archives"])
    maps = config["maps"]
    print(f"[release] {release}: {len(maps)} maps, {len(archives)} archives", flush=True)
    extraction_seconds = 0.0
    if args.skip_extract:
        tiles = resolve_tile_lists(work_dir, maps)
        if args.extraction_seconds is not None:
            extraction_seconds = args.extraction_seconds
        print(f"[extract] {release}: reused existing tile lists", flush=True)
    else:
        extraction_start = time.perf_counter()
        found = sweep.discover_archives(Path(args.cli), archives, maps)
        if config["patch_chain"]:
            tiles = sweep.extract_archives_patch_chain(
                Path(args.cli), archives, found, work_dir / "adt", maps
            )
        else:
            tiles = sweep.extract_archives(
                Path(args.cli),
                archives,
                found,
                work_dir / "extracted",
                work_dir / "adt",
                maps,
            )
        sweep.write_tile_lists(work_dir, maps, tiles)
        extraction_seconds = time.perf_counter() - extraction_start
        print(f"[extract] {release}: {extraction_seconds:.1f}s", flush=True)

    failures = []
    map_reports = {}
    render_wall_total = 0.0
    stitch_total = 0.0
    client_child_before = resource.getrusage(resource.RUSAGE_CHILDREN)
    for map_name in maps:
        result = process_map(
            release,
            map_name,
            tiles[map_name],
            config,
            archives,
            args,
            client_dir,
            work_dir,
        )
        map_reports[map_name] = result["report"]
        failures.extend(result["failures"])
        render_wall_total += result["report"]["render_wall_seconds"]
        stitch_total += result["report"]["stitch"]["stitch_seconds"]
    client_child_after = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu_seconds = (client_child_after.ru_utime - client_child_before.ru_utime) + (
        client_child_after.ru_stime - client_child_before.ru_stime
    )
    # Note: ru_maxrss for RUSAGE_CHILDREN is the max over all terminated
    # children in the process, so this is an upper bound for any one renderer.
    max_child_rss_kb = client_child_after.ru_maxrss
    rendered_tiles = sum(report["rendered_tiles"] for report in map_reports.values())
    pixels = sum(
        report["rendered_tiles"] * args.size * args.size
        for report in map_reports.values()
    )
    report = {
        "maps": map_reports,
        "tile_count": sum(report["tile_count"] for report in map_reports.values()),
        "rendered_tiles": rendered_tiles,
        "empty_tiles": sum(report["empty_tiles"] for report in map_reports.values()),
        "failed_tiles": len(failures),
        "triangles": sum(report["triangles"] for report in map_reports.values()),
        "water_triangles": sum(
            report["water_triangles"] for report in map_reports.values()
        ),
        "extraction_seconds": extraction_seconds,
        "extraction_cached": args.skip_extract,
        "render_wall_seconds": render_wall_total,
        "stitch_seconds": stitch_total,
        "total_seconds": extraction_seconds + render_wall_total + stitch_total,
        "tiles_per_second": rendered_tiles / render_wall_total
        if render_wall_total > 0
        else None,
        "megapixels_per_second": pixels / render_wall_total / 1e6
        if render_wall_total > 0
        else None,
        "render_cpu_seconds": cpu_seconds,
        "render_cpu_cores_used": cpu_seconds / render_wall_total
        if render_wall_total > 0
        else None,
        "render_cpu_utilization_percent": (
            cpu_seconds / render_wall_total / (os.cpu_count() or 1) * 100.0
            if render_wall_total > 0
            else None
        ),
        "max_child_rss_kb": max_child_rss_kb,
        "failures": failures,
    }
    print(
        f"[client] {release}: {rendered_tiles} tiles in {render_wall_total:.1f}s, "
        f"{report['tiles_per_second']:.2f} tiles/s, "
        f"{report['megapixels_per_second']:.2f} Mpx/s, failures={len(failures)}",
        flush=True,
    )
    return report


def write_reports(out_root: Path, report: dict, args) -> None:
    (out_root / "performance.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )
    csv_path = out_root / "performance.csv"
    fields = [
        "release",
        "map",
        "tiles",
        "rendered",
        "empty",
        "partial_chunk_tiles",
        "failures",
        "triangles",
        "water_triangles",
        "render_wall_seconds",
        "tiles_per_second",
        "megapixels_per_second",
        "mean_tile_wall_ms",
        "median_tile_wall_ms",
        "p95_tile_wall_ms",
        "renderer_prepare_ms_total",
        "renderer_render_ms_total",
        "renderer_save_ms_total",
        "stitch_seconds",
        "width",
        "height",
        "image_megapixels",
        "image_bytes",
        "render_cpu_seconds",
    ]
    with csv_path.open("w", newline="", encoding="utf-8") as handle:
        writer = csv.DictWriter(handle, fieldnames=fields)
        writer.writeheader()
        for release, client in report["releases"].items():
            for map_name, map_data in client["maps"].items():
                writer.writerow(
                    {
                        "release": release,
                        "map": map_name,
                        "tiles": map_data["tile_count"],
                        "rendered": map_data["rendered_tiles"],
                        "empty": map_data["empty_tiles"],
                        "partial_chunk_tiles": map_data["partial_chunk_tiles"],
                        "failures": map_data["failed_tiles"],
                        "triangles": map_data["triangles"],
                        "water_triangles": map_data["water_triangles"],
                        "render_wall_seconds": f"{map_data['render_wall_seconds']:.6f}",
                        "tiles_per_second": (
                            f"{map_data['tiles_per_second']:.6f}"
                            if map_data["tiles_per_second"] is not None
                            else ""
                        ),
                        "megapixels_per_second": (
                            f"{map_data['megapixels_per_second']:.6f}"
                            if map_data["megapixels_per_second"] is not None
                            else ""
                        ),
                        "mean_tile_wall_ms": (
                            f"{map_data['mean_tile_wall_ms']:.3f}"
                            if map_data["mean_tile_wall_ms"] is not None
                            else ""
                        ),
                        "median_tile_wall_ms": (
                            f"{map_data['median_tile_wall_ms']:.3f}"
                            if map_data["median_tile_wall_ms"] is not None
                            else ""
                        ),
                        "p95_tile_wall_ms": (
                            f"{map_data['p95_tile_wall_ms']:.3f}"
                            if map_data["p95_tile_wall_ms"] is not None
                            else ""
                        ),
                        "renderer_prepare_ms_total": f"{map_data['renderer_prepare_ms_total']:.3f}",
                        "renderer_render_ms_total": f"{map_data['renderer_render_ms_total']:.3f}",
                        "renderer_save_ms_total": f"{map_data['renderer_save_ms_total']:.3f}",
                        "stitch_seconds": f"{map_data['stitch']['stitch_seconds']:.6f}",
                        "width": map_data["image_dimensions"][0],
                        "height": map_data["image_dimensions"][1],
                        "image_megapixels": f"{map_data['image_megapixels']:.3f}",
                        "image_bytes": map_data["image_bytes"],
                        "render_cpu_seconds": f"{client['render_cpu_seconds']:.6f}",
                    }
                )

    lines = [
        "# High-Resolution Continent Render Performance",
        "",
        f"Generated: {report['generated_at']}",
        "",
        "## Configuration",
        "",
        f"- Tile size: {report['options']['size']} px/tile",
        f"- Parallel render jobs: {report['options']['jobs']}",
        f"- Models: {'enabled' if not report['options']['no_models'] else 'disabled'}",
        f"- Renderer: `{report['renderer']['path']}`",
        f"- CPU: {report['host'].get('cpu_model')} ({report['host'].get('logical_cpus')} logical CPUs)",
        f"- Total memory: {report['host'].get('memory_total_kb', 0) / (1024 * 1024):.1f} GiB",
        "",
        "## Release Totals",
        "",
        "| Release | Tiles | Rendered | Failed | Triangles | Render s | Stitch s | Extraction s | Total s | Tiles/s | Mpx/s | CPU cores |",
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for release, client in report["releases"].items():
        extract_text = (
            "cached"
            if client.get("extraction_cached")
            else f"{client['extraction_seconds']:.2f}"
        )
        lines.append(
            "| {release} | {tiles} | {rendered} | {failed} | {triangles:,} | "
            "{render:.2f} | {stitch:.2f} | {extract} | {total:.2f} | "
            "{tps:.2f} | {mpx:.2f} | {cores:.2f} |".format(
                release=release,
                tiles=client["tile_count"],
                rendered=client["rendered_tiles"],
                failed=client["failed_tiles"],
                triangles=client["triangles"],
                render=client["render_wall_seconds"],
                stitch=client["stitch_seconds"],
                extract=extract_text,
                total=client["total_seconds"],
                tps=client["tiles_per_second"] or 0,
                mpx=client["megapixels_per_second"] or 0,
                cores=client["render_cpu_cores_used"] or 0,
            )
        )
    lines.extend(
        [
            "",
            "## Maps",
            "",
            "| Release | Map | Tiles | Image | Render s | Stitch s | Tiles/s | Mpx/s | Mean ms | P95 ms | PNG MiB |",
            "| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
    )
    for release, client in report["releases"].items():
        for map_name, map_data in client["maps"].items():
            width, height = map_data["image_dimensions"]
            lines.append(
                "| {release} | {map} | {tiles} | {w}x{h} | {render:.2f} | "
                "{stitch:.2f} | {tps:.2f} | {mpx:.2f} | {mean:.1f} | {p95:.1f} | {mib:.1f} |".format(
                    release=release,
                    map=map_name,
                    tiles=map_data["rendered_tiles"],
                    w=width,
                    h=height,
                    render=map_data["render_wall_seconds"],
                    stitch=map_data["stitch"]["stitch_seconds"],
                    tps=map_data["tiles_per_second"] or 0,
                    mpx=map_data["megapixels_per_second"] or 0,
                    mean=map_data["mean_tile_wall_ms"] or 0,
                    p95=map_data["p95_tile_wall_ms"] or 0,
                    mib=map_data["image_bytes"] / (1 << 20),
                )
            )
    failures = [
        (release, message)
        for release, client in report["releases"].items()
        for message in client["failures"]
    ]
    if failures:
        lines.extend(["", "## Failures", ""])
        for release, message in failures[:100]:
            lines.append(f"- `{release}` {message}")
        if len(failures) > 100:
            lines.append(f"- ... and {len(failures) - 100} more")
    else:
        lines.extend(["", "No render failures."])
    (out_root / "PERFORMANCE.md").write_text("\n".join(lines) + "\n", encoding="utf-8")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Render high-resolution editable client continents and measure performance."
    )
    parser.add_argument(
        "--clients",
        nargs="+",
        default=list(RELEASES),
        choices=list(RELEASES),
        help="Client releases to render.",
    )
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    parser.add_argument("--cli", default=str(DEFAULT_CLI))
    parser.add_argument("--renderer", default=str(DEFAULT_RENDERER))
    parser.add_argument("--size", type=int, default=512)
    parser.add_argument("--jobs", type=int, default=8)
    parser.add_argument(
        "--render-arg",
        action="append",
        default=[],
        metavar="ARG",
        help="Extra argument passed to adt_render (repeatable).",
    )
    parser.add_argument(
        "--no-models",
        action="store_true",
        help="Forward --no-models to adt_render (faster, not full scene).",
    )
    parser.add_argument(
        "--allow-missing-textures",
        action="store_true",
        help="Do not fail a map when a tile reports missing textures.",
    )
    parser.add_argument(
        "--clean",
        action="store_true",
        help="Delete existing per-tile renders before rendering.",
    )
    parser.add_argument(
        "--resume",
        action="store_true",
        help="Keep existing per-tile renders and render only missing ones.",
    )
    parser.add_argument(
        "--skip-extract",
        action="store_true",
        help="Reuse existing work/<release>/tiles-*.tsv and extracted ADTs.",
    )
    parser.add_argument("--png-compress-level", type=int, default=6)
    parser.add_argument(
        "--extraction-seconds",
        type=float,
        default=None,
        help="Override extraction timing when --skip-extract is used.",
    )
    args = parser.parse_args(argv)
    if args.no_models:
        args.render_arg.append("--no-models")
    if args.size <= 0 or args.jobs <= 0:
        parser.error("--size and --jobs must be positive")
    if not Path(args.cli).is_file():
        parser.error(f"warcraft-rs CLI not found: {args.cli}")
    if not Path(args.renderer).is_file():
        parser.error(f"adt_render not found: {args.renderer}")
    out_root = Path(args.out)
    out_root.mkdir(parents=True, exist_ok=True)
    sweep = load_sweep_module()
    report_path = out_root / "performance.json"
    if report_path.is_file():
        report = json.loads(report_path.read_text(encoding="utf-8"))
    else:
        report = {
            "generated_at": datetime.now(timezone.utc).isoformat(),
            "host": host_info(),
            "renderer": {
                "path": str(Path(args.renderer).resolve()),
                "sha256": sha256_file(Path(args.renderer)),
                "mtime": datetime.fromtimestamp(
                    Path(args.renderer).stat().st_mtime, timezone.utc
                ).isoformat(),
            },
            "git_revision": subprocess.run(
                ["git", "-C", str(REPO), "rev-parse", "HEAD"],
                capture_output=True,
                text=True,
                check=False,
            ).stdout.strip(),
            "options": {
                "size": args.size,
                "jobs": args.jobs,
                "render_args": args.render_arg,
                "no_models": args.no_models,
                "full_scene": not args.no_models,
            },
            "releases": {},
        }
    report["generated_at"] = datetime.now(timezone.utc).isoformat()
    report["options"] = {
        "size": args.size,
        "jobs": args.jobs,
        "render_args": args.render_arg,
        "no_models": args.no_models,
        "full_scene": not args.no_models,
    }
    report["renderer"] = {
        "path": str(Path(args.renderer).resolve()),
        "sha256": sha256_file(Path(args.renderer)),
        "mtime": datetime.fromtimestamp(
            Path(args.renderer).stat().st_mtime, timezone.utc
        ).isoformat(),
    }
    all_failures = 0
    for release in args.clients:
        client_report = process_release(release, args, sweep, out_root)
        report["releases"][release] = client_report
        all_failures += len(client_report["failures"])
        write_reports(out_root, report, args)
    write_reports(out_root, report, args)
    print(f"[report] {out_root / 'PERFORMANCE.md'}", flush=True)
    return 1 if all_failures else 0


if __name__ == "__main__":
    sys.exit(main())
