#!/usr/bin/env python3
"""Per-run navigation timings for the real-site corpus.

The audit runner is intentionally a thin wrapper over the release `render` binary:
the same `render_url` pipeline the shell uses, the same JSON fields
(`timings_us`, `peak_rss_bytes`), and no second measurement path to drift.

    python3 tools/perf_audit.py --fixtures --out /tmp/perf-fixtures.json
    python3 tools/perf_audit.py --live --runs 3 --out /tmp/perf-live.json

`--fixtures` is deterministic and offline (versioned HTML snapshots).
`--live` fetches the sites and is meant for the nightly/manual audit, never for CI.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SCHEMA = "megi-perf-audit-v1"
VIEWPORT = (1280, 800)
METRICS = ("total_ms", "scripting_ms", "fonts_ms", "peak_rss_bytes")

FIXTURES = {
    "hn": "tests/fixtures/real-sites/hn.html",
    "rust": "tests/fixtures/real-sites/rust.html",
    "wikipedia": "tests/fixtures/real-sites/wikipedia.html",
}

LIVE = {
    "hn": "https://news.ycombinator.com/",
    "rust": "https://www.rust-lang.org/",
    "wikipedia": "https://en.wikipedia.org/wiki/HTTP/2",
    "youtube": "https://www.youtube.com/",
    "github": "https://github.com/",
}


def percentile(values: list[float], fraction: float) -> float:
    """Linear-interpolated percentile; `fraction` is in [0, 1]."""
    if not values:
        raise ValueError("percentile of an empty sample")
    if not 0.0 <= fraction <= 1.0:
        raise ValueError("percentile fraction must be in [0, 1]")
    ordered = sorted(values)
    position = (len(ordered) - 1) * fraction
    lower = int(position)
    upper = min(lower + 1, len(ordered) - 1)
    weight = position - lower
    return ordered[lower] + (ordered[upper] - ordered[lower]) * weight


def record_from_stats(stats: dict, site: str, mode: str) -> dict:
    """Converts the render JSON of one run into the audit record."""
    timings = stats.get("timings_us")
    if not isinstance(timings, dict):
        raise ValueError(f"{site}: render JSON has no timings_us object")
    for key in ("total", "scripting", "fonts"):
        if not isinstance(timings.get(key), (int, float)):
            raise ValueError(f"{site}: timings_us.{key} is missing or not numeric")
    peak = stats.get("peak_rss_bytes", 0)
    if not isinstance(peak, int):
        raise ValueError(f"{site}: peak_rss_bytes is missing or not an integer")
    return {
        "site": site,
        "mode": mode,
        "total_ms": round(timings["total"] / 1000.0, 3),
        "scripting_ms": round(timings["scripting"] / 1000.0, 3),
        "fonts_ms": round(timings["fonts"] / 1000.0, 3),
        "peak_rss_bytes": peak,
    }


def summarize(records: list[dict]) -> list[dict]:
    """Groups per-run records by (site, mode) and reports p50/p95/max."""
    if not records:
        return []
    groups: dict[tuple[str, str], list[dict]] = {}
    for record in records:
        if not isinstance(record, dict):
            raise ValueError("each record must be an object")
        for key in ("site", "mode", *METRICS):
            if key not in record:
                raise ValueError(f"record is missing {key!r}: {record!r}")
        for key in METRICS:
            if not isinstance(record[key], (int, float)):
                raise ValueError(f"record {key!r} is not numeric: {record!r}")
        groups.setdefault((record["site"], record["mode"]), []).append(record)

    summary = []
    for (site, mode), runs in sorted(groups.items()):
        entry = {"site": site, "mode": mode, "runs": len(runs)}
        for metric in METRICS:
            values = [float(run[metric]) for run in runs]
            if metric == "peak_rss_bytes":
                entry[metric] = int(percentile(values, 0.5))
                entry[f"{metric}_p95"] = int(percentile(values, 0.95))
                entry[f"{metric}_max"] = int(max(values))
            else:
                entry[metric] = round(percentile(values, 0.5), 3)
                entry[f"{metric}_p95"] = round(percentile(values, 0.95), 3)
                entry[f"{metric}_max"] = round(max(values), 3)
        summary.append(entry)
    return summary


def corpus(mode: str, root: Path) -> dict[str, str]:
    """Resolves the selected corpus to render inputs (paths or URLs)."""
    if mode == "live":
        return dict(LIVE)
    return {site: str((root / relative).resolve()) for site, relative in FIXTURES.items()}


def render_once(
    render: Path,
    target: str,
    output: Path,
    viewport: tuple[int, int],
) -> dict:
    """Runs the release renderer once and returns its JSON metadata."""
    command = [
        str(render),
        target,
        str(output),
        "--width",
        str(viewport[0]),
        "--height",
        str(viewport[1]),
        "--json",
    ]
    completed = subprocess.run(command, capture_output=True, text=True, check=False)
    if completed.returncode != 0:
        tail = completed.stderr.strip().splitlines()[-3:]
        raise RuntimeError(f"{' '.join(command)} failed: {' | '.join(tail)}")
    try:
        return json.loads(completed.stdout)
    except json.JSONDecodeError as error:
        raise RuntimeError(f"{target}: renderer did not print JSON ({error})") from error


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fixtures", action="store_true", help="offline HTML snapshots")
    mode.add_argument("--live", action="store_true", help="render the real URLs")
    parser.add_argument("--out", type=Path, required=True, help="JSON output path")
    parser.add_argument("--runs", type=int, default=3, help="timed runs per site")
    parser.add_argument(
        "--render",
        type=Path,
        default=Path("target/release/render"),
        help="release renderer binary",
    )
    parser.add_argument("--root", type=Path, default=Path("."), help="workspace root")
    args = parser.parse_args(argv)

    if args.runs < 1:
        parser.error("--runs must be at least 1")
    if not args.render.exists():
        parser.error(
            f"{args.render} is missing; build it with "
            "`cargo build --release -p megi-render --bin render`"
        )
    selected = "live" if args.live else "fixtures"
    targets = corpus(selected, args.root)
    records: list[dict] = []
    with tempfile.TemporaryDirectory(prefix="megi-perf-audit-") as tmp:
        for site, target in targets.items():
            for run in range(args.runs):
                output = Path(tmp) / f"{site}-{run}.png"
                stats = render_once(args.render, target, output, VIEWPORT)
                records.append(record_from_stats(stats, site, selected))
    document = {
        "schema": SCHEMA,
        "mode": selected,
        "runs": args.runs,
        "generated_unix_ms": int(time.time() * 1000),
        "viewport": {"width": VIEWPORT[0], "height": VIEWPORT[1]},
        "records": records,
        "summary": summarize(records),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {args.out} ({len(records)} runs, {len(document['summary'])} sites)")
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (RuntimeError, ValueError) as error:
        print(f"perf_audit: {error}", file=sys.stderr)
        raise SystemExit(1)
