#!/usr/bin/env python3
"""Build and render a catalog of M2 item models from raw extracted files.

Raw inputs are the files prepared by `scripts/m2-item-extract.py` (or any
equivalent extracted client tree): Item/ObjectComponents/**/*.m2 (+ .skin and
.blp) and DBFilesClient/ItemDisplayInfo.dbc.

The script:
  1. Parses ItemDisplayInfo.dbc into ModelName -> ModelTexture variants.
  2. Scans all raw ObjectComponents M2 models and builds a variant manifest.
  3. Renders the manifest with `m2_item_render` in parallel worker shards.
  4. Builds paginated contact sheets and JSON/CSV catalog metadata.

Manifest rows are: out_rel<TAB>model_rel<TAB>model_texture_0<TAB>model_texture_1
"""

from __future__ import annotations

import argparse
import concurrent.futures
import csv
import json
import os
import re
import struct
import subprocess
import sys
import time
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path

from PIL import Image, ImageDraw

REPO = Path(__file__).resolve().parent.parent
DEFAULT_RAW = Path("/data/bulk/wow-items/raw")
DEFAULT_OUT = Path("/data/bulk/wow-items")
DEFAULT_RENDERER = REPO / "target/release/examples/m2_item_render"
RELEASES = ["1.12.1", "2.4.3", "3.3.5a", "4.3.4", "5.4.8"]


def sanitize(value: str) -> str:
    return re.sub(r"[^A-Za-z0-9_.-]+", "_", value).strip("_") or "item"


def read_dbc_string(strings: bytes, offset: int) -> str:
    if offset < 0 or offset >= len(strings):
        return ""
    end = strings.find(b"\x00", offset)
    if end < 0:
        end = len(strings)
    return strings[offset:end].decode("utf-8", errors="replace")


def parse_item_display_dbc(path: Path) -> dict[str, dict[tuple[str, str], list[int]]]:
    data = path.read_bytes()
    if data[:4] != b"WDBC":
        raise ValueError(f"not a WDBC file: {path}")
    record_count, field_count, record_size, string_block_size = struct.unpack_from(
        "<IIII", data, 4
    )
    records_offset = 20
    strings_offset = records_offset + record_count * record_size
    strings = data[strings_offset : strings_offset + string_block_size]
    # ModelName/ModelTexture are fields 1/2 and 3/4 in every supported schema
    # (23-field vanilla and 25-field TBC/WotLK/Cata/MoP layouts).
    if field_count < 5:
        raise ValueError(f"unexpected ItemDisplayInfo field count {field_count}: {path}")
    variants: dict[str, dict[tuple[str, str], list[int]]] = defaultdict(
        lambda: defaultdict(list)
    )
    for index in range(record_count):
        row_offset = records_offset + index * record_size
        fields = struct.unpack_from(f"<{field_count}I", data, row_offset)
        display_id = fields[0]
        for model_slot in (1, 2):
            name_offset = fields[model_slot]
            texture_offset = fields[3 + (model_slot - 1)]
            model_name = read_dbc_string(strings, name_offset)
            if not model_name:
                continue
            lower = model_name.lower()
            if lower.endswith(".mdx"):
                model_name = model_name[:-4]
            elif lower.endswith(".m2"):
                model_name = model_name[:-3]
            model_stem = model_name.replace("\\", "/").rsplit("/", 1)[-1].lower()
            texture_name = read_dbc_string(strings, texture_offset)
            variants[model_stem][(texture_name, "")].append(display_id)
    return variants


def locate_dbc(raw_root: Path) -> Path | None:
    for path in raw_root.rglob("*"):
        if path.is_file() and path.name.lower() == "itemdisplayinfo.dbc":
            return path
    return None


def find_models(raw_root: Path) -> list[tuple[str, str, Path]]:
    models = []
    for path in raw_root.rglob("*"):
        if not path.is_file() or path.suffix.lower() != ".m2":
            continue
        if path.stat().st_size == 0:
            continue
        rel = path.relative_to(raw_root).as_posix()
        parts = rel.lower().split("/")
        if "item" not in parts or "objectcomponents" not in parts:
            continue
        idx = parts.index("objectcomponents")
        category = parts[idx + 1] if idx + 1 < len(parts) else "other"
        models.append((category, rel, path))
    models.sort(key=lambda item: (item[1].lower(), item[1]))
    return models


def build_release_catalog(release: str, raw_root: Path, out_root: Path) -> tuple[list[str], list[dict], dict]:
    dbc_path = locate_dbc(raw_root)
    if dbc_path is None:
        raise RuntimeError(f"{release}: ItemDisplayInfo.dbc not found under {raw_root}")
    variants = parse_item_display_dbc(dbc_path)
    models = find_models(raw_root)
    manifest_lines: list[str] = []
    entries: list[dict] = []
    seen_slugs: dict[str, int] = defaultdict(int)
    missing_display_models = 0
    for category, model_rel, _path in models:
        stem = Path(model_rel).stem.lower()
        model_variants = None
        candidate = stem
        while candidate:
            if candidate in variants:
                model_variants = variants[candidate]
                break
            if "_" not in candidate:
                break
            candidate = candidate.rsplit("_", 1)[0]
        if not model_variants:
            missing_display_models += 1
            model_variants = {("", ""): []}
        for (texture0, texture1), display_ids in sorted(model_variants.items()):
            base_slug = Path(model_rel).stem
            if texture0 and texture0.lower() != stem:
                base_slug += "__" + sanitize(texture0)
            if texture1:
                base_slug += "__" + sanitize(texture1)
            slug = sanitize(base_slug)
            key = f"{category}/{slug.lower()}"
            count = seen_slugs[key]
            seen_slugs[key] = count + 1
            if count:
                slug = f"{slug}__v{count + 1}"
            out_rel = f"{release}/{category}/{slug}.png"
            manifest_lines.append(
                "\t".join([out_rel, model_rel, texture0, texture1])
            )
            entries.append(
                {
                    "release": release,
                    "category": category,
                    "slug": slug,
                    "model_rel": model_rel,
                    "model_name": Path(model_rel).stem,
                    "texture0": texture0,
                    "texture1": texture1,
                    "display_ids": sorted(set(display_ids)),
                    "out_rel": out_rel,
                }
            )
    catalog_dir = out_root / "catalog"
    catalog_dir.mkdir(parents=True, exist_ok=True)
    (catalog_dir / f"{release}.json").write_text(
        json.dumps(entries, indent=2) + "\n", encoding="utf-8"
    )
    stats = {
        "release": release,
        "dbc": str(dbc_path),
        "models": len(models),
        "variants": len(entries),
        "models_without_display_record": missing_display_models,
        "categories": dict(
            sorted(
                ((category, sum(1 for e in entries if e["category"] == category))
                 for category in {e["category"] for e in entries}),
                key=lambda item: (-item[1], item[0]),
            )
        ),
    }
    print(
        f"[catalog] {release}: {len(models)} models, {len(entries)} variants "
        f"({stats['categories']}), {missing_display_models} models without display records",
        flush=True,
    )
    return manifest_lines, entries, stats


def write_manifest(path: Path, lines: list[str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")


def run_renderer_shards(
    renderer: Path,
    raw_root: Path,
    out_root: Path,
    release: str,
    manifest_lines: list[str],
    jobs: int,
    size: int,
) -> dict:
    work_dir = out_root / "work" / release
    shards_dir = work_dir / "shards"
    results_dir = work_dir / "results"
    if shards_dir.exists():
        for path in shards_dir.glob("*.tsv"):
            path.unlink()
    if results_dir.exists():
        for path in results_dir.glob("*.tsv"):
            path.unlink()
    shards_dir.mkdir(parents=True, exist_ok=True)
    results_dir.mkdir(parents=True, exist_ok=True)
    # Contiguous shards keep variants of the same model together in each worker.
    count = min(jobs, max(1, len(manifest_lines)))
    shards = [[] for _ in range(count)]
    for index, line in enumerate(manifest_lines):
        shards[index * count // max(1, len(manifest_lines))].append(line)
    shard_files = []
    for index, lines in enumerate(shards):
        path = shards_dir / f"shard-{index:02d}.tsv"
        write_manifest(path, lines)
        shard_files.append((index, path, len(lines)))
    out_dir = out_root / "renders"
    start = time.perf_counter()
    procs = []
    for index, shard_path, _line_count in shard_files:
        result_path = results_dir / f"shard-{index:02d}.tsv"
        log_path = results_dir / f"shard-{index:02d}.log"
        log_handle = log_path.open("w", encoding="utf-8")
        cmd = [
            str(renderer),
            "--assets-root", str(raw_root),
            "--manifest", str(shard_path),
            "--out", str(out_dir),
            "--results", str(result_path),
            "--size", str(size),
        ]
        proc = subprocess.Popen(cmd, stdout=log_handle, stderr=subprocess.STDOUT)
        procs.append((index, proc, log_handle, result_path, log_path))
    failures = []
    for index, proc, log_handle, result_path, log_path in procs:
        rc = proc.wait()
        log_handle.close()
        if rc != 0:
            detail = log_path.read_text(encoding="utf-8", errors="replace")[-500:]
            failures.append(f"shard {index} exit {rc}: {detail}")
    wall = time.perf_counter() - start
    ok = 0
    skipped = 0
    errors = []
    missing_texture_slots = 0
    rendered_triangles = 0
    missing_texture_names = defaultdict(int)
    for index, _shard_path, _line_count in shard_files:
        result_path = results_dir / f"shard-{index:02d}.tsv"
        if not result_path.is_file():
            continue
        for line in result_path.read_text(encoding="utf-8").splitlines():
            fields = line.split("\t")
            if fields and fields[0] == "OK":
                ok += 1
                try:
                    rendered_triangles += int(fields[3])
                    missing_texture_slots += int(fields[5])
                except (ValueError, IndexError):
                    pass
                if len(fields) > 6 and fields[6]:
                    for name in fields[6].split(","):
                        missing_texture_names[name.lower()] += 1
            elif fields and fields[0] == "SKIP":
                skipped += 1
            elif fields and fields[0] == "ERROR":
                errors.append("\t".join(fields[1:]))
    return {
        "manifest": len(manifest_lines),
        "rendered_items": ok,
        "skipped_items": skipped,
        "failed_items": len(errors),
        "missing_texture_slots": missing_texture_slots,
        "triangles_rendered": rendered_triangles,
        "render_wall_seconds": wall,
        "items_per_second": ok / wall if wall > 0 else None,
        "shards": count,
        "failures": failures,
        "errors": errors,
        "missing_texture_names": dict(
            sorted(missing_texture_names.items(), key=lambda item: (-item[1], item[0]))
        ),
    }


def build_sheet_page(task):
    (
        out_root,
        page_items,
        sheet_path,
        sheet_width,
        sheet_height,
        columns,
        rows,
    ) = task
    out_root = Path(out_root)
    canvas = Image.new(
        "RGB",
        (columns * sheet_width, rows * sheet_height),
        (10, 10, 12),
    )
    draw = ImageDraw.Draw(canvas)
    for slot, entry in enumerate(page_items):
        source_path = out_root / "renders" / entry["out_rel"]
        if not source_path.is_file():
            continue
        with Image.open(source_path) as source:
            thumb = source.convert("RGB").resize(
                (sheet_width, sheet_height), Image.Resampling.LANCZOS
            )
        col = slot % columns
        row = slot // columns
        x = col * sheet_width
        y = row * sheet_height
        canvas.paste(thumb, (x, y))
        label = entry["slug"]
        draw.rectangle(
            (x, y + sheet_height - 14, x + sheet_width, y + sheet_height),
            fill=(0, 0, 0),
        )
        draw.text((x + 3, y + sheet_height - 12), label[:64], fill=(230, 230, 230))
    sheet_path = Path(sheet_path)
    sheet_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(sheet_path, compress_level=3)
    return str(sheet_path.relative_to(out_root))


def build_contact_sheets(
    out_root: Path,
    entries: list[dict],
    jobs: int = 16,
    sheet_width: int = 192,
    sheet_height: int = 64,
    columns: int = 8,
    rows: int = 8,
) -> dict:
    """Create paginated per-category contact sheets from item renders."""
    by_category: dict[str, list[dict]] = defaultdict(list)
    for entry in entries:
        by_category[entry["category"]].append(entry)
    tasks = []
    for category, items in sorted(by_category.items()):
        items.sort(key=lambda entry: entry["slug"].lower())
        per_page = columns * rows
        for page in range(0, len(items), per_page):
            page_items = items[page : page + per_page]
            sheet_dir = out_root / "sheets" / page_items[0]["release"] / category
            sheet_path = sheet_dir / f"page-{page // per_page + 1:03d}.png"
            tasks.append(
                (
                    str(out_root),
                    page_items,
                    str(sheet_path),
                    sheet_width,
                    sheet_height,
                    columns,
                    rows,
                )
            )
    if not tasks:
        return {"pages": 0}
    with concurrent.futures.ProcessPoolExecutor(max_workers=min(jobs, len(tasks))) as pool:
        list(pool.map(build_sheet_page, tasks, chunksize=4))
    return {"pages": len(tasks)}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clients", nargs="+", default=RELEASES, choices=RELEASES)
    parser.add_argument("--raw-root", default=str(DEFAULT_RAW))
    parser.add_argument("--out", default=str(DEFAULT_OUT))
    parser.add_argument("--renderer", default=str(DEFAULT_RENDERER))
    parser.add_argument("--size", type=int, default=256)
    parser.add_argument("--jobs", type=int, default=8)
    parser.add_argument("--plan-only", action="store_true")
    parser.add_argument("--sheets", action="store_true")
    parser.add_argument("--no-render", action="store_true")
    parser.add_argument("--limit", type=int, default=None)
    args = parser.parse_args(argv)
    raw_root = Path(args.raw_root)
    out_root = Path(args.out)
    out_root.mkdir(parents=True, exist_ok=True)
    renderer = Path(args.renderer)
    if not args.plan_only and not args.no_render and not renderer.is_file():
        parser.error(f"renderer not found: {renderer}")
    report_path = out_root / "catalog" / "report.json"
    report = json.loads(report_path.read_text()) if report_path.is_file() else {"releases": {}}
    all_stats = report.setdefault("releases", {})
    for release in args.clients:
        release_raw = raw_root / release
        if not release_raw.is_dir():
            print(f"[catalog] skipping {release}: raw tree missing at {release_raw}", file=sys.stderr)
            continue
        manifest_lines, entries, stats = build_release_catalog(
            release, release_raw, out_root
        )
        manifest_path = out_root / "work" / release / "manifest.tsv"
        write_manifest(manifest_path, manifest_lines)
        if args.plan_only:
            all_stats[release] = {"catalog": stats}
            continue
        subset = manifest_lines
        if args.limit is not None:
            subset = manifest_lines[: args.limit]
        entry_stats = all_stats.get(release, {})
        entry_stats["catalog"] = stats
        if not args.no_render:
            render_stats = run_renderer_shards(
                renderer,
                release_raw,
                out_root,
                release,
                subset,
                args.jobs,
                args.size,
            )
            entry_stats["render"] = render_stats
            print(
                f"[render] {release}: {render_stats['rendered_items']}/{render_stats['manifest']} "
                f"items in {render_stats['render_wall_seconds']:.1f}s "
                f"({render_stats['items_per_second'] or 0:.1f} items/s), "
                f"skipped={render_stats['skipped_items']}, "
                f"failed={render_stats['failed_items']}, "
                f"missing_texture_slots={render_stats['missing_texture_slots']}",
                flush=True,
            )
        if args.sheets:
            sheet_start = time.perf_counter()
            sheet_entries = entries[: len(subset)] if args.limit is not None else entries
            entry_stats["sheets"] = build_contact_sheets(
                out_root, sheet_entries, jobs=max(1, min(16, args.jobs * 2))
            )
            entry_stats["sheets"]["seconds"] = time.perf_counter() - sheet_start
            print(
                f"[sheets] {release}: {entry_stats['sheets']['pages']} pages in "
                f"{entry_stats['sheets']['seconds']:.1f}s",
                flush=True,
            )
        all_stats[release] = entry_stats
        report["generated_at"] = datetime.now(timezone.utc).isoformat()
        (out_root / "catalog").mkdir(exist_ok=True)
        report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
