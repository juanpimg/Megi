#!/usr/bin/env python3
"""Compare Rune shell captures with the checked-in goldens.

Usage:
    python3 tools/check_rune_ui.py [--captures DIR] [--max-mae N]

The captures are produced by ``tools/capture_rune_ui.sh`` (or by hand with
``cargo run -p megi-rune -- --scene NAME --size 1000x700 --scale 1 --snap ...``).
MAE is the mean of ``(|dR| + |dG| + |dB|) / 3`` over every pixel; re-rendering the same
scene on the same machine is byte-identical, so the default threshold is 0.
"""
from __future__ import annotations

import argparse
import sys
from pathlib import Path

try:
    from PIL import Image, ImageChops, ImageStat
except ModuleNotFoundError:  # pragma: no cover - host package
    print("check_rune_ui: Pillow is required (python3-pil)", file=sys.stderr)
    raise SystemExit(2)

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "tests" / "fixtures" / "rune-ui"
SCENES = ("hn", "rust", "wikipedia")


def mae(first: Path, second: Path) -> float:
    with Image.open(first) as left, Image.open(second) as right:
        a = left.convert("RGB")
        b = right.convert("RGB")
    if a.size != b.size:
        raise ValueError(f"{first.name}: sizes differ, {a.size} vs {b.size}")
    diff = ImageChops.difference(a, b)
    # Sum of the three channels / 3 == mean absolute error over RGB.
    return sum(ImageStat.Stat(diff).mean) / 3.0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--captures", type=Path, default=ROOT / "target" / "rune-ui-captures")
    parser.add_argument("--max-mae", type=float, default=0.0)
    args = parser.parse_args()

    failures = 0
    for scene in SCENES:
        reference = FIXTURES / f"{scene}.png"
        capture = args.captures / f"{scene}.png"
        if not reference.is_file():
            print(f"check_rune_ui: missing golden {reference}", file=sys.stderr)
            return 2
        if not capture.is_file():
            print(
                f"check_rune_ui: missing capture {capture}; run tools/capture_rune_ui.sh",
                file=sys.stderr,
            )
            return 2
        try:
            value = mae(reference, capture)
        except ValueError as error:
            print(f"check_rune_ui: {error}", file=sys.stderr)
            return 2
        status = "OK" if value <= args.max_mae else "FAIL"
        print(f"{scene}: MAE={value:.4f} (max {args.max_mae:.1f}) {status}")
        if value > args.max_mae:
            failures += 1
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
