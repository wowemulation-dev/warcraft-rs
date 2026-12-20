#!/usr/bin/env python3
"""Run no-edit round-trip verification against extracted real-client corpora.

The harness drives the per-crate integration tests. Each corpus test is marked
ignored so normal `cargo test` stays fast; this script runs them explicitly and
sets the corpus selection environment variable.

By default it looks for the standard sweep directories under /tmp/opencode:

  adt  WOW_ADT_CORPUS  /tmp/opencode/cata_sweep/adt:/tmp/opencode/mop_sweep/adt:/tmp/opencode/mapsweep/extracted
  wdt  WOW_WDT_CORPUS  /tmp/opencode/mapsweep/extracted
  wdl  WOW_WDL_CORPUS  /tmp/opencode/mapsweep/extracted
  m2   WOW_M2_CORPUS   /tmp/opencode/m2sweep/extracted
  wmo  WOW_WMO_CORPUS  /tmp/opencode/wmosweep/extracted
  blp  WOW_BLP_CORPUS  /tmp/opencode/blpsweep/extracted
  mpq  WOW_MPQ_CORPUS  /tmp/opencode/mpqsweep_rebuild.txt
  dbc  WOW_DBC_CORPUS  /tmp/opencode/cdbcsweep/extracted

Set the matching environment variable to override any corpus location. ADT,
WDT, WDL, M2, WMO, and BLP paths may be a colon-separated list of directories.
MPQ expects a `name|/path/to/archive.mpq` list file. DBC/DB2 corpus checks
round-trip WDBC files whose schema can be discovered; the separate fixture
runner covers WDB2/WDB5 conversions.

Examples:

  python3 scripts/real-corpus-roundtrip.py
  python3 scripts/real-corpus-roundtrip.py --format adt blp
  WOW_M2_CORPUS=/mnt/corpus/m2 python3 scripts/real-corpus-roundtrip.py -f m2
  python3 scripts/real-corpus-roundtrip.py --list
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_BASE = Path("/tmp/opencode")


@dataclass(frozen=True)
class Runner:
    fmt: str
    env_var: str | None
    default_value: str | None
    command: tuple[str, ...]
    description: str


RUNNERS: tuple[Runner, ...] = (
    Runner(
        "adt",
        "WOW_ADT_CORPUS",
        ":".join(
            str(DEFAULT_BASE / p)
            for p in ("cata_sweep/adt", "mop_sweep/adt", "mapsweep/extracted")
        ),
        (
            "cargo", "test", "-q", "-p", "wow-adt", "--test", "lib",
            "integration::real_corpus::test_real_adt_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "ADT root and split companion byte-identical round-trip",
    ),
    Runner(
        "wdt",
        "WOW_WDT_CORPUS",
        str(DEFAULT_BASE / "mapsweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-wdt", "--test", "lib",
            "integration::real_roundtrip::test_real_wdt_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "WDT byte-identical round-trip",
    ),
    Runner(
        "wdl",
        "WOW_WDL_CORPUS",
        str(DEFAULT_BASE / "mapsweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-wdl", "--test", "lib",
            "integration::real_roundtrip::test_real_wdl_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "WDL byte-identical round-trip",
    ),
    Runner(
        "m2",
        "WOW_M2_CORPUS",
        str(DEFAULT_BASE / "m2sweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-m2", "--test", "lib",
            "integration::real_roundtrip::test_real_m2_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "M2 and SKIN semantic/idempotent round-trip",
    ),
    Runner(
        "wmo",
        "WOW_WMO_CORPUS",
        str(DEFAULT_BASE / "wmosweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-wmo", "--test", "roundtrip_test",
            "test_real_wmo_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "WMO root/group byte-identical round-trip",
    ),
    Runner(
        "blp",
        "WOW_BLP_CORPUS",
        str(DEFAULT_BASE / "blpsweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-blp", "--test", "lib",
            "integration::roundtrip::test_real_blp_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "BLP byte-identical round-trip",
    ),
    Runner(
        "mpq",
        "WOW_MPQ_CORPUS",
        str(DEFAULT_BASE / "mpqsweep_rebuild.txt"),
        (
            "cargo", "test", "-q", "-p", "wow-mpq", "--test", "lib",
            "integration::real_archive::test_real_mpq_corpus_rebuild",
            "--", "--ignored", "--nocapture",
        ),
        "MPQ content-preserving rebuild and V4 upgrade",
    ),
    Runner(
        "dbc",
        "WOW_DBC_CORPUS",
        str(DEFAULT_BASE / "cdbcsweep/extracted"),
        (
            "cargo", "test", "-q", "-p", "wow-cdbc", "--test", "lib",
            "integration::writer_roundtrip::test_real_dbc_corpus_roundtrip",
            "--", "--ignored", "--nocapture",
        ),
        "DBC semantic round-trip over discoverable WDBC corpus files",
    ),
)


def corpus_value(runner: Runner) -> str | None:
    if runner.env_var is None:
        return None
    value = os.environ.get(runner.env_var)
    if value:
        return value
    return runner.default_value


def value_exists(runner: Runner, value: str | None) -> bool:
    if value is None:
        return True
    if runner.fmt == "mpq":
        return Path(value).is_file()
    return any(Path(part).is_dir() for part in value.split(os.pathsep) if part)


def run_runner(runner: Runner, strict: bool) -> int:
    value = corpus_value(runner)
    if not value_exists(runner, value):
        message = (
            f"[skip] {runner.fmt}: corpus not found"
            + (f" ({runner.env_var}={value})" if runner.env_var else "")
        )
        print(message, file=sys.stderr)
        return 2 if strict else 0

    env = os.environ.copy()
    if runner.env_var is not None and value is not None:
        env[runner.env_var] = value
    print(f"==> {runner.fmt}: {runner.description}", flush=True)
    completed = subprocess.run(runner.command, cwd=REPO_ROOT, env=env)
    return completed.returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "-f",
        "--format",
        action="extend",
        nargs="+",
        choices=[r.fmt for r in RUNNERS] + ["all"],
        help="format(s) to run (repeatable; default: all)",
    )
    parser.add_argument(
        "--list",
        action="store_true",
        help="print available runners and exit",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="fail when a requested corpus location is missing",
    )
    args = parser.parse_args()

    if args.list:
        for runner in RUNNERS:
            env = runner.env_var or "(none)"
            print(f"{runner.fmt:4}  {env:16}  {runner.description}")
        return 0

    selected = args.format or ["all"]
    if "all" in selected:
        runners = list(RUNNERS)
    else:
        wanted = set(selected)
        runners = [r for r in RUNNERS if r.fmt in wanted]

    failures: list[str] = []
    skipped: list[str] = []
    for runner in runners:
        status = run_runner(runner, args.strict)
        if status == 2:
            skipped.append(runner.fmt)
        elif status != 0:
            failures.append(runner.fmt)

    if skipped:
        print(f"skipped: {', '.join(skipped)}", file=sys.stderr)
    if failures:
        print(f"FAILED: {', '.join(failures)}", file=sys.stderr)
        return 1
    print("all selected real-corpus round-trip checks passed", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
