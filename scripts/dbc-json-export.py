#!/usr/bin/env python3
"""Export DBC tables from a WoW client as JSON using WoWDBDefs schemas.

Pipeline per table:
  1. Find the matching .dbd in WoWDBDefs.
  2. Select the build section whose version range covers the target build
     (exact match preferred, else newest covering range, else first section).
  3. Generate a YAML schema with dbd_to_yaml.
  4. Export the DBC to JSON with `warcraft-rs dbc export`.
  5. If schema validation fails (layout mismatch), try alternate sections.

Usage:
  python3 scripts/dbc-json-export.py <version> <dbc-dir> <out-dir> <target-build>
  python3 scripts/dbc-json-export.py 243 /tmp/dbc/243 data/243 2.4.3.8606
  python3 scripts/dbc-json-export.py 112 /tmp/dbc/112 data/112 1.12.1.5875
"""

import os
import re
import subprocess
import sys

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WOWDBDEFS = os.path.expanduser("~/References/github.com/wowdev/WoWDBDefs/definitions")
DBD_TO_YAML = os.path.join(REPO, "target/debug/dbd_to_yaml")
WARCRAFT_RS = os.path.join(REPO, "target/debug/warcraft-rs")

BUILD_RE = re.compile(r"^BUILD\s+(.+)$")
VER_RE = re.compile(r"^(\d+)\.(\d+)\.(\d+)\.(\d+)")


def parse_version(s: str):
    """Parse a version prefix like '2.4.3.8606' into a numeric tuple or None."""
    m = VER_RE.match(s.strip())
    if not m:
        return None
    try:
        return tuple(int(x) for x in m.groups())
    except ValueError:
        return None


def section_covers(part: str, target: tuple[int, int, int, int]) -> bool:
    """Does a DBD version part (single build or lo-hi range) cover target?"""
    lo_s, _, hi_s = part.partition("-")
    lo = parse_version(lo_s)
    hi = parse_version(hi_s) if hi_s else lo
    return lo is not None and hi is not None and lo <= target <= hi


def load_sections(dbd_path: str):
    """Return the ordered list of build sections, each a list of version parts."""
    sections = []
    try:
        f = open(dbd_path, encoding="utf-8", errors="replace")
    except OSError:
        return sections
    with f:
        for line in f:
            m = BUILD_RE.match(line.strip())
            if m:
                parts = [p.strip() for p in m.group(1).split(",") if p.strip()]
                if parts:
                    sections.append(parts)
    return sections


def select_section(sections, target):
    """Choose the best build section for the target build.

    Preference: exact match, then the covering range with the newest end
    version, then the first section in the file (fallback).
    """
    target_num = parse_version(target)
    exact = [s for s in sections if any(p == target for p in s)]
    if exact:
        return exact[0]

    covering = [
        (p, s)
        for s in sections
        for p in s
        if target_num is not None and section_covers(p, target_num)
    ]
    if covering:
        # Newest covering end wins.
        def end_version(ps: tuple[str, list[str]]) -> tuple[int, int, int, int]:
            end = parse_version(ps[0].partition("-")[2] or ps[0])
            return end if end is not None else (0, 0, 0, 0)

        covering.sort(key=end_version, reverse=True)
        return covering[0][1]

    return sections[0] if sections else None


def sanitize(name: str) -> str:
    return re.sub(r"[^A-Za-z0-9_.-]", "_", name)


def run(cmd, **kw):
    result = subprocess.run(cmd, capture_output=True, text=True, **kw)
    return result


def main():
    if len(sys.argv) != 5:
        print(__doc__)
        sys.exit(2)

    version, dbc_dir, out_dir, target_build = sys.argv[1:5]
    schema_dir = os.path.join(out_dir, "schemas")
    json_dir = os.path.join(out_dir, "json")
    os.makedirs(schema_dir, exist_ok=True)
    os.makedirs(json_dir, exist_ok=True)

    dbc_files = sorted(f for f in os.listdir(dbc_dir) if f.endswith(".dbc"))
    print(f"[{version}] {len(dbc_files)} DBC files, target build {target_build}")

    failures = []
    fallbacks = []
    ok = 0

    for dbc_name in dbc_files:
        table = dbc_name[:-4]
        dbd_path = os.path.join(WOWDBDEFS, table + ".dbd")
        if not os.path.exists(dbd_path):
            failures.append(f"{table}: no DBD file")
            continue

        sections = load_sections(dbd_path)
        if not sections:
            failures.append(f"{table}: no BUILD sections in DBD")
            continue

        chosen = select_section(sections, target_build)
        if chosen is None:
            failures.append(f"{table}: no usable build section")
            continue
        chosen_spec = ", ".join(chosen)

        # Schema filename mirrors data/335 convention: <Name>_<version>.yaml
        first_ver = chosen[0]
        suffix = sanitize(first_ver)
        if chosen_spec != first_ver and any("-" in p for p in chosen):
            suffix = sanitize(chosen_spec)
        schema_path = os.path.join(schema_dir, f"{table}_{suffix}.yaml")
        json_path = os.path.join(json_dir, f"{table}.json")
        dbc_path = os.path.join(dbc_dir, dbc_name)

        # Generate schema targeting the chosen section exactly.
        r = run(
            [DBD_TO_YAML, dbd_path, schema_path, "--build", chosen_spec],
            cwd=REPO,
        )
        if r.returncode != 0 or not os.path.exists(schema_path):
            # Fallback: first section without a build filter.
            fallbacks.append(
                f"{table}: no match for '{chosen_spec}', using first section"
            )
            r = run([DBD_TO_YAML, dbd_path, schema_path], cwd=REPO)
            if r.returncode != 0 or not os.path.exists(schema_path):
                failures.append(f"{table}: schema generation failed: {r.stderr[-200:]}")
                continue

        r = run(
            [
                WARCRAFT_RS,
                "dbc",
                "export",
                dbc_path,
                "--schema",
                schema_path,
                "--format",
                "json",
                "--output",
                json_path,
            ],
            cwd=REPO,
        )
        if r.returncode != 0 or not os.path.exists(json_path):
            failures.append(f"{table}: export failed: {r.stderr[-200:]}")
            continue
        ok += 1

    print(
        f"[{version}] OK: {ok}, failures: {len(failures)}, fallbacks: {len(fallbacks)}"
    )
    for f in failures:
        print(f"  FAIL {f}")
    for f in fallbacks:
        print(f"  fallback {f}")

    if failures:
        sys.exit(1)


if __name__ == "__main__":
    main()
