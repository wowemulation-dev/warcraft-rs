#!/usr/bin/env python3
"""Extract and render a full map sweep of WoW ADT terrain tiles.

Pipeline:
  1. List ADT files for each requested map in every MPQ archive.
  2. Extract each archive's ADTs separately, then select the first non-empty
     file per tile using the --archive order as priority (first wins).
  3. Render all selected tiles in parallel with adt_render.
  4. Write per-map tile lists, a sweep log, coverage overviews, and seamless
     top-down map previews.
  5. Validate render results (failures, missing textures, blank tiles) and
     exit non-zero if any tile failed validation.

Build prerequisites:
  cargo build -p warcraft-rs --bin warcraft-rs
  cargo build --release -p warcraft-rs --example adt_render

Usage:
  python3 scripts/adt-render-sweep.py \\
    --data-dir /data/bulk/wow/3.3.5a/Data \\
    --archive patch-3.MPQ --archive patch-2.MPQ --archive patch.MPQ \\
    --archive lichking.MPQ --archive expansion.MPQ --archive common-2.MPQ \\
    --archive enUS/patch-enUS-3.MPQ --archive enUS/patch-enUS-2.MPQ \\
    --archive enUS/patch-enUS.MPQ --archive enUS/lichking-locale-enUS.MPQ \\
    --archive enUS/expansion-locale-enUS.MPQ --archive enUS/locale-enUS.MPQ \\
    --map Northrend --map Azeroth \\
    --out /tmp/opencode/wotlk_sweep

Options:
  --archive may be an absolute path or a path relative to --data-dir.
  Repeatable; order is MPQ lookup priority (first archive wins).
  --patch-chain resolves map files through `warcraft-rs mpq extract --patch`
  for MoP+ update archives containing binary PTCH files.
  --render-arg passes one extra argument to adt_render, for example:
    --render-arg=--no-models
"""

import argparse
import concurrent.futures
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
DEFAULT_CLI = REPO / "target/debug/warcraft-rs"
DEFAULT_RENDERER = REPO / "target/release/examples/adt_render"
RENDER_RE = re.compile(
    r"rendered (\d+) chunks, (\d+) triangles, (\d+) water triangles, "
    r"(\d+)/(\d+) textures \((\d+) height layers\)"
)
BACKGROUND = (16, 18, 24)
OVERVIEW_CELL = 64
SEAMLESS_CELL = 128
# adt_render's ViewTransform reserves 30 px total (15 px per side).
TOP_FRAME_MARGIN = 15


def sanitize(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9_.-]", "_", name)


def chunks(items, size):
    for i in range(0, len(items), size):
        yield items[i:i + size]


def run_checked(cmd, label):
    result = subprocess.run(
        cmd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if result.returncode != 0:
        detail = result.stderr.strip() or result.stdout.strip()
        raise RuntimeError(f"{label} failed (rc={result.returncode}): {detail}")
    return result


def resolve_archives(data_dir: Path, names):
    archives = []
    for name in names:
        path = Path(name)
        if not path.is_absolute():
            path = data_dir / path
        if not path.is_file():
            raise RuntimeError(f"archive not found: {path}")
        archives.append(path)
    return archives


def discover_archives(cli: Path, archives, maps):
    """Return {archive: {map: set(paths)}} from `warcraft-rs mpq list`."""
    wanted = {name.lower(): name for name in maps}
    found = {archive: {name: set() for name in maps} for archive in archives}
    for archive in archives:
        result = run_checked(
            [str(cli), "mpq", "list", str(archive)],
            f"mpq list {archive}",
        )
        for raw_line in result.stdout.splitlines():
            path = raw_line.strip().replace("/", "\\")
            parts = path.lower().split("\\")
            if "maps" not in parts:
                continue
            map_index = parts.index("maps")
            if map_index + 1 >= len(parts) - 1:
                continue
            map_lower = parts[map_index + 1]
            if map_lower not in wanted:
                continue
            basename = parts[-1]
            is_adt = re.match(
                rf"{re.escape(map_lower)}_(\d+)_(\d+)"
                r"(?:_[a-z0-9_]+)?\.adt$",
                basename,
            )
            is_wdt = basename == f"{map_lower}.wdt"
            if is_adt or is_wdt:
                found[archive][wanted[map_lower]].add(raw_line.strip())
    return found


def extract_archives(
    cli: Path, archives, found, extracted_root: Path, resolved_root: Path, maps
):
    """Extract archives and resolve per-file priority into one tree per map."""
    extracted_dirs = {archive: {} for archive in archives}
    resolved_dirs = {}
    for map_name in maps:
        resolved_dir = resolved_root / sanitize(map_name)
        if resolved_dir.exists():
            shutil.rmtree(resolved_dir)
        resolved_dir.mkdir(parents=True, exist_ok=True)
        resolved_dirs[map_name] = resolved_dir

    for index, archive in enumerate(archives):
        archive_label = archive.name
        for map_name in maps:
            files = sorted(found[archive][map_name])
            if not files:
                continue
            dest = (
                extracted_root
                / f"{index:02d}-{sanitize(archive.stem)}"
                / sanitize(map_name)
            )
            if dest.exists():
                shutil.rmtree(dest)
            dest.mkdir(parents=True, exist_ok=True)
            for file_batch in chunks(files, 150):
                run_checked(
                    [
                        str(cli),
                        "mpq",
                        "extract",
                        "--output",
                        str(dest),
                        "--preserve-paths",
                        str(archive),
                        *file_batch,
                    ],
                    f"mpq extract {archive_label} {map_name}",
                )
            extracted_dirs[archive][map_name] = dest
            print(
                f"[extract] {archive_label} {map_name}: {len(files)} files",
                flush=True,
            )

    # Copy in reverse priority so higher-priority archives overwrite lower
    # ones per file. Cata+ maps split tiles into root/_obj/_tex files, and
    # the renderer needs the winning root plus its companions in one directory.
    for archive in reversed(archives):
        for map_name in maps:
            dest = extracted_dirs[archive].get(map_name)
            if dest is None:
                continue
            resolved_dir = resolved_dirs[map_name]
            for path in sorted(dest.rglob("*")):
                if not path.is_file() or path.stat().st_size == 0:
                    continue
                if path.suffix.lower() not in (".adt", ".wdt"):
                    continue
                target = resolved_dir / path.name
                if target.exists():
                    target.unlink()
                try:
                    os.link(path, target)
                except OSError:
                    shutil.copy2(path, target)

    tiles = {name: {} for name in maps}
    for map_name in maps:
        map_lower = map_name.lower()
        for path in sorted(resolved_dirs[map_name].rglob("*")):
            if not path.is_file() or path.suffix.lower() != ".adt":
                continue
            match = re.match(
                rf"{re.escape(map_lower)}_(\d+)_(\d+)\.adt$",
                path.name,
                re.IGNORECASE,
            )
            if match:
                key = (int(match.group(1)), int(match.group(2)))
                tiles[map_name][key] = path
        print(
            f"[resolve] {map_name}: {len(tiles[map_name])} tiles "
            f"in {resolved_dirs[map_name]}",
            flush=True,
        )
    return tiles


def extract_archives_patch_chain(cli: Path, archives, found, resolved_root: Path, maps):
    """Resolve files through the MPQ patch chain into one directory per map."""
    tiles = {name: {} for name in maps}
    for map_name in maps:
        relevant = [archive for archive in archives if found[archive][map_name]]
        resolved_dir = resolved_root / sanitize(map_name)
        if resolved_dir.exists():
            shutil.rmtree(resolved_dir)
        resolved_dir.mkdir(parents=True, exist_ok=True)
        if not relevant:
            print(f"[resolve] {map_name}: 0 tiles in {resolved_dir}", flush=True)
            continue

        # --archive is highest-priority first; the CLI patch chain wants a
        # base archive and patches in increasing priority order.
        base = relevant[-1]
        patches = list(reversed(relevant[:-1]))
        unique_files = {}
        for archive in relevant:
            for path in found[archive][map_name]:
                unique_files.setdefault(path.lower(), path)
        files = sorted(unique_files.values())
        for file_batch in chunks(files, 150):
            cmd = [
                str(cli),
                "mpq",
                "extract",
                str(base),
                "--output",
                str(resolved_dir),
                "--preserve-paths",
            ]
            for patch in patches:
                cmd.extend(["--patch", str(patch)])
            cmd.extend(file_batch)
            run_checked(
                cmd,
                f"mpq patch-chain extract {map_name}",
            )
        map_lower = map_name.lower()
        for path in sorted(resolved_dir.rglob("*")):
            if not path.is_file() or path.suffix.lower() != ".adt":
                continue
            match = re.match(
                rf"{re.escape(map_lower)}_(\d+)_(\d+)\.adt$",
                path.name,
                re.IGNORECASE,
            )
            if match:
                key = (int(match.group(1)), int(match.group(2)))
                tiles[map_name][key] = path
        print(
            f"[resolve] {map_name}: {len(tiles[map_name])} tiles "
            f"in {resolved_dir}",
            flush=True,
        )
    return tiles


def write_tile_lists(out_dir: Path, maps, tiles):
    for map_name in maps:
        tsv_path = out_dir / f"tiles-{sanitize(map_name.lower())}.tsv"
        with tsv_path.open("w", encoding="utf-8") as f:
            for (x, y), path in sorted(tiles[map_name].items()):
                f.write(f"{x}\t{y}\t{path}\n")


def render_sweep(
    renderer: Path,
    archives,
    rows,
    render_dir: Path,
    width: int,
    height: int,
    jobs: int,
    render_args,
):
    render_dir.mkdir(parents=True, exist_ok=True)
    mpq_args = []
    for archive in archives:
        mpq_args.extend(["--mpq", str(archive)])

    def render_one(row):
        cmd = [
            str(renderer),
            "--out",
            str(render_dir),
            "--width",
            str(width),
            "--height",
            str(height),
            *mpq_args,
            *render_args,
            str(row["adt"]),
        ]
        result = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
        )
        return row, result.returncode, result.stdout.strip(), result.stderr.strip()

    results = []
    start = time.time()
    total = len(rows)
    progress_step = max(1, min(250, max(25, total // 10)))
    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
        for index, item in enumerate(pool.map(render_one, rows), 1):
            results.append(item)
            if index % progress_step == 0 or index == total:
                elapsed = time.time() - start
                print(
                    f"[render] {index}/{total} tiles elapsed={elapsed:.1f}s",
                    flush=True,
                )
    return results


def load_pillow(no_sheets: bool):
    try:
        from PIL import Image, ImageChops
    except ImportError as error:
        if not no_sheets:
            raise RuntimeError(
                "Pillow is required for preview sheets; install pillow or "
                "pass --no-sheets"
            ) from error
        return None, None
    return Image, ImageChops


def write_sheets(Image, map_name, map_rows, out_dir: Path, width: int, height: int):
    present = [
        row
        for row in map_rows
        if row.get("png") is not None and row["png"].is_file()
    ]
    if not present:
        return
    xs = [row["x"] for row in present]
    ys = [row["y"] for row in present]
    min_x, max_x = min(xs), max(xs)
    min_y, max_y = min(ys), max(ys)
    cols = max_x - min_x + 1
    grid_rows = max_y - min_y + 1

    overview = Image.new(
        "RGB", (cols * OVERVIEW_CELL, grid_rows * OVERVIEW_CELL), BACKGROUND
    )
    seamless = Image.new(
        "RGB", (cols * SEAMLESS_CELL, grid_rows * SEAMLESS_CELL), BACKGROUND
    )
    inner_size = max(height - TOP_FRAME_MARGIN * 2, 1)
    for row in present:
        with Image.open(row["png"]) as source:
            image = source.convert("RGB")
        # Top view is the square region after the oblique view (left width).
        top = image.crop((width, 0, width + height, height))
        col = row["x"] - min_x
        line = row["y"] - min_y
        overview.paste(
            top.resize(
                (OVERVIEW_CELL, OVERVIEW_CELL),
                Image.Resampling.LANCZOS,
            ),
            (col * OVERVIEW_CELL, line * OVERVIEW_CELL),
        )
        inner = top.crop(
            (
                TOP_FRAME_MARGIN,
                TOP_FRAME_MARGIN,
                TOP_FRAME_MARGIN + inner_size,
                TOP_FRAME_MARGIN + inner_size,
            )
        )
        seamless.paste(
            inner.resize(
                (SEAMLESS_CELL, SEAMLESS_CELL),
                Image.Resampling.LANCZOS,
            ),
            (col * SEAMLESS_CELL, line * SEAMLESS_CELL),
        )

    stem = sanitize(map_name.lower())
    overview_path = out_dir / f"{stem}_overview_top.png"
    seamless_path = out_dir / f"{stem}_seamless_top.png"
    overview.save(overview_path)
    seamless.save(seamless_path)
    print(f"[sheets] {map_name}: {overview_path} ({overview.size})")
    print(f"[sheets] {map_name}: {seamless_path} ({seamless.size})")


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Extract, render, and validate a full WoW ADT map sweep."
    )
    parser.add_argument(
        "--data-dir",
        default=".",
        help="WoW Data directory; relative --archive paths resolve here.",
    )
    parser.add_argument(
        "--archive",
        action="append",
        required=True,
        metavar="MPQ",
        help="MPQ archive in lookup priority order (first wins). Repeatable.",
    )
    parser.add_argument(
        "--map",
        action="append",
        required=True,
        dest="maps",
        metavar="NAME",
        help="Map name, e.g. Azeroth, Kalimdor, Expansion01, Northrend.",
    )
    parser.add_argument("--out", required=True, help="Output directory.")
    parser.add_argument(
        "--cli",
        default=str(DEFAULT_CLI),
        help=f"warcraft-rs CLI binary (default: {DEFAULT_CLI}).",
    )
    parser.add_argument(
        "--renderer",
        default=str(DEFAULT_RENDERER),
        help=f"adt_render binary (default: {DEFAULT_RENDERER}).",
    )
    parser.add_argument("--width", type=int, default=900)
    parser.add_argument("--height", type=int, default=720)
    parser.add_argument(
        "--jobs",
        type=int,
        default=min(16, os.cpu_count() or 1),
        help="Parallel render jobs (default: min(16, CPU count)).",
    )
    parser.add_argument(
        "--render-arg",
        action="append",
        default=[],
        metavar="ARG",
        help="Extra argument passed to adt_render. Repeatable.",
    )
    parser.add_argument(
        "--no-sheets",
        action="store_true",
        help="Skip overview/seamless PNG sheets and blank-tile check.",
    )
    parser.add_argument(
        "--patch-chain",
        action="store_true",
        help="Resolve files through the MPQ patch chain (required for MoP+ "
        "update archives containing PTCH patch files).",
    )
    args = parser.parse_args(argv)

    cli = Path(args.cli)
    renderer = Path(args.renderer)
    if not cli.is_file():
        print(f"error: warcraft-rs CLI not found: {cli}", file=sys.stderr)
        return 2
    if not renderer.is_file():
        print(
            f"error: adt_render not found: {renderer}\n"
            "build it with: cargo build --release -p warcraft-rs "
            "--example adt_render",
            file=sys.stderr,
        )
        return 2
    try:
        Image, ImageChops = load_pillow(args.no_sheets)
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    try:
        maps = list(dict.fromkeys(args.maps))
        data_dir = Path(args.data_dir)
        archives = resolve_archives(data_dir, args.archive)
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    out_dir = Path(args.out)
    extracted_root = out_dir / "extracted"
    resolved_root = out_dir / "adt"
    render_dir = out_dir / "renders"
    out_dir.mkdir(parents=True, exist_ok=True)

    print(
        f"[setup] maps={', '.join(maps)} archives={len(archives)} "
        f"jobs={args.jobs} size={args.width}x{args.height}",
        flush=True,
    )
    try:
        found = discover_archives(cli, archives, maps)
        if args.patch_chain:
            tiles = extract_archives_patch_chain(
                cli, archives, found, resolved_root, maps
            )
        else:
            tiles = extract_archives(
                cli, archives, found, extracted_root, resolved_root, maps
            )
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    write_tile_lists(out_dir, maps, tiles)

    rows = []
    for map_name in maps:
        for (x, y), adt in sorted(tiles[map_name].items()):
            rows.append(
                {
                    "map": map_name,
                    "x": x,
                    "y": y,
                    "adt": adt,
                    "png": render_dir / f"{adt.stem}.png",
                }
            )
    if not rows:
        print("error: no ADT tiles found for requested maps", file=sys.stderr)
        return 1

    try:
        raw_results = render_sweep(
            renderer,
            archives,
            rows,
            render_dir,
            args.width,
            args.height,
            args.jobs,
            args.render_arg,
        )
    except RuntimeError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    log_path = out_dir / "sweep.log"
    stats = {}
    issues = []
    empty_tiles = {map_name: 0 for map_name in maps}
    partial_chunks = {map_name: 0 for map_name in maps}
    textureless = any(
        arg in ("--mesh-only", "--untextured") for arg in args.render_arg
    )
    with log_path.open("w", encoding="utf-8") as log:
        for row, rc, stdout, stderr in raw_results:
            key = (row["map"], row["x"], row["y"])
            log.write(
                f"[{row['map']}_{row['x']}_{row['y']}] rc={rc} "
                f"path={row['adt']}\n{stdout}\n{stderr}\n"
            )
            if rc != 0:
                issues.append(
                    (row["map"], f"{key}: render failed rc={rc}: {stderr[:160]}")
                )
                continue
            if not row["png"].is_file():
                issues.append(
                    (row["map"], f"{key}: output image missing: {row['png']}")
                )
                continue
            match = RENDER_RE.search(stdout)
            if match:
                stats[key] = tuple(int(value) for value in match.groups())
            blank = False
            if Image is not None:
                with Image.open(row["png"]) as source:
                    image = source.convert("RGB")
                background = Image.new("RGB", image.size, BACKGROUND)
                difference = ImageChops.difference(image, background)
                blank = difference.getbbox() is None
            if match:
                (
                    loaded_chunks,
                    triangles,
                    _water,
                    loaded_textures,
                    total_textures,
                    _height_layers,
                ) = stats[key]
                if loaded_textures < total_textures and not textureless:
                    issues.append(
                        (
                            row["map"],
                            f"{key}: missing textures "
                            f"{loaded_textures}/{total_textures}",
                        )
                    )
                if loaded_chunks != 256:
                    partial_chunks[row["map"]] += 1
                if triangles == 0:
                    # Cataclysm+ maps contain all-hole placeholder tiles.
                    empty_tiles[row["map"]] += 1
                elif blank:
                    issues.append((row["map"], f"{key}: blank render"))
            elif blank:
                issues.append((row["map"], f"{key}: blank render"))
        log.write(
            "# summary: "
            f"{len(rows)} tiles, {len(issues)} issues\n"
        )

    if not args.no_sheets:
        for map_name in maps:
            map_rows = [row for row in rows if row["map"] == map_name]
            write_sheets(
                Image, map_name, map_rows, out_dir, args.width, args.height
            )

    for map_name in maps:
        map_keys = [
            (row["map"], row["x"], row["y"])
            for row in rows
            if row["map"] == map_name
        ]
        map_stats = [stats[key] for key in map_keys if key in stats]
        map_failures = sum(1 for name, _ in issues if name == map_name)
        total_triangles = sum(item[1] for item in map_stats)
        water_tiles = sum(1 for item in map_stats if item[2] > 0)
        water_triangles = sum(item[2] for item in map_stats)
        print(
            f"[summary] {map_name}: {len(map_keys)} tiles, "
            f"{total_triangles} triangles, {water_tiles} water tiles, "
            f"{water_triangles} water triangles, "
            f"{partial_chunks[map_name]} partial-chunk tiles, "
            f"{empty_tiles[map_name]} empty-terrain tiles, "
            f"{map_failures} issues"
        )
    print(f"[summary] {len(rows)} tiles, {len(issues)} issues -> {out_dir}")
    if issues:
        for _, issue in issues[:50]:
            print(f"[issue] {issue}")
        if len(issues) > 50:
            print(f"[issue] ... and {len(issues) - 50} more")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
