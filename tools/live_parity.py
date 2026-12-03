#!/usr/bin/env python3
"""Measure visual parity between Megi and a reference engine on *live* URLs.

The versioned snapshots under ``tests/fixtures/real-sites/`` keep the absolute
resource paths of the pages they were captured from (``/static/styles/app_*.css``),
so under ``file://`` those stylesheets resolve outside the tree and neither engine
loads them: a snapshot comparison measures two *unstyled* renders. This tool
compares the live pages instead, where every resource resolves, so the metric means
"how close is Megi to Chrome on the page as published".

Usage:
    python3 tools/live_parity.py --out /tmp/live-parity            # whole manifest
    python3 tools/live_parity.py --out DIR --site hn --site rust   # a few ids
    python3 tools/live_parity.py --out DIR --json DIR/report.json --markdown DIR/report.md

Megi renders with ``--system-fonts`` by default so both engines resolve the same
families; ``--bundled-fonts`` measures the hermetic font database instead (the two
numbers answer different questions and are not comparable).

Requires Pillow (``python3-pil``) and a reference browser (``--chrome``, default
``google-chrome-stable``). Both captures use the same 1024x768 viewport, device
scale factor 1 and a 3 s virtual-time budget. No Rust compilation happens here: it
consumes files and writes PNGs, a JSON report, a Markdown table and, per site, a
side-by-side PNG plus the list of worst difference tiles.
"""
from __future__ import annotations

import argparse
import json
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

try:
    from PIL import Image, ImageChops
except ModuleNotFoundError:  # pragma: no cover - depends on host packages
    print("live_parity: Pillow is required (python3-pil)", file=sys.stderr)
    sys.exit(2)

try:
    from visual_parity import compare_images, side_by_side
except ModuleNotFoundError:  # imported as tools.live_parity from the repo root
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    from visual_parity import compare_images, side_by_side

ROOT = Path(__file__).resolve().parent.parent
MANIFEST = ROOT / "docs/status/real_sites.toml"
RENDER = ROOT / "target/release/render"
WIDTH, HEIGHT = 1024, 768
TILE_COLUMNS, TILE_ROWS = 8, 6
TIMEOUT_SECONDS = 600


def sites(manifest: Path) -> list[dict]:
    """Return the manifest's ``[[site]]`` entries that carry a live URL."""
    with manifest.open("rb") as handle:
        document = tomllib.load(handle)
    return [site for site in document.get("site", []) if site.get("url")]


def tile_heat(megi: Path, chrome: Path) -> list[dict]:
    """Mean absolute difference per tile, worst first.

    The page is cut into ``TILE_COLUMNS`` x ``TILE_ROWS`` cells and each cell gets
    the mean ``max(|dR|, |dG|, |dB|)`` over its pixels, so a report points at the
    region that diverges instead of only saying "12 % of the page differs".
    """
    with Image.open(megi) as left, Image.open(chrome) as right:
        a = left.convert("RGB")
        b = right.convert("RGB")
    if a.size != b.size:
        raise ValueError(f"capture sizes differ: {a.size} vs {b.size}")
    diff = ImageChops.difference(a, b)
    channels = diff.split()
    magnitude = channels[0]
    for channel in channels[1:]:
        magnitude = ImageChops.lighter(magnitude, channel)
    width, height = magnitude.size
    tiles: list[dict] = []
    for row in range(TILE_ROWS):
        y0 = row * height // TILE_ROWS
        y1 = (row + 1) * height // TILE_ROWS
        for column in range(TILE_COLUMNS):
            x0 = column * width // TILE_COLUMNS
            x1 = (column + 1) * width // TILE_COLUMNS
            cell = magnitude.crop((x0, y0, x1, y1))
            total = sum(cell.histogram()[index] * index for index in range(256))
            mean = total / (cell.size[0] * cell.size[1])
            tiles.append(
                {
                    "x": x0,
                    "y": y0,
                    "width": x1 - x0,
                    "height": y1 - y0,
                    "mean_abs_diff": round(mean, 3),
                }
            )
    tiles.sort(key=lambda tile: tile["mean_abs_diff"], reverse=True)
    return tiles


def megi_capture(source: str, destination: Path, system_fonts: bool = True) -> dict:
    """Render ``source`` with Megi's release binary and return its ``--json`` payload."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    command = [
        str(RENDER),
        source,
        str(destination),
        "--width",
        str(WIDTH),
        "--height",
        str(HEIGHT),
        "--json",
        # Chrome loads the pages with a cookie jar, so the reference capture sees
        # the consent banners and personalisation a fresh profile would get. Megi's
        # jar is per render and starts empty, which is the same starting state.
        "--cookies",
    ]
    if system_fonts:
        command.append("--system-fonts")
    process = subprocess.run(
        command,
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=TIMEOUT_SECONDS,
        check=False,
    )
    if not destination.is_file():
        raise RuntimeError(
            f"megi render produced no PNG (exit {process.returncode}): "
            f"{process.stderr.strip()[:400]}"
        )
    try:
        return json.loads(process.stdout)
    except json.JSONDecodeError:
        return {}


def chrome_capture(source: str, destination: Path, chrome: str) -> None:
    """Screenshot ``source`` with the reference browser at the same viewport."""
    shutil.rmtree(destination, ignore_errors=True)
    destination.parent.mkdir(parents=True, exist_ok=True)
    process = subprocess.run(
        [
            chrome,
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--hide-scrollbars",
            "--force-device-scale-factor=1",
            f"--window-size={WIDTH},{HEIGHT}",
            "--virtual-time-budget=3000",
            f"--screenshot={destination}",
            source,
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=TIMEOUT_SECONDS,
        check=False,
    )
    if not destination.is_file():
        raise RuntimeError(
            f"chrome screenshot failed (exit {process.returncode}): "
            f"{process.stderr.strip()[:400]}"
        )


#: Markers of a bot wall in the reference browser. Chrome headless gets challenged where a
#: normal visit does not (phoronix.com served a Cloudflare interstitial, so Megi's faithful
#: render scored 23 % "wrong" against a page that was never the real one). A site whose
#: reference capture is a challenge cannot measure parity and is reported as skipped.
CHALLENGE_MARKERS = (
    "just a moment",
    "verificacion de seguridad",
    "verificación de seguridad",
    "checking your browser",
    "attention required",
    "enable javascript and cookies to continue",
    "ddos protection by",
    "cf-browser-verification",
    "cf-challenge",
    "captcha-delivery.com",
    # Anubis (Techaro) proof-of-work wall: docs.fedoraproject.org and
    # wiki.archlinux.org answer Chrome with it while Megi gets the real page.
    "acceso denegado",
    "access denied: error code",
    "anubis from techaro",
    "protected by anubis",
)


def challenge_page(source: str, chrome: str) -> str | None:
    """Return the marker that proves ``source`` served a bot wall to the reference browser."""
    try:
        process = subprocess.run(
            [
                chrome,
                "--headless=new",
                "--no-sandbox",
                "--disable-gpu",
                "--virtual-time-budget=3000",
                "--dump-dom",
                source,
            ],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=TIMEOUT_SECONDS,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    dom = (process.stdout or "").lower()
    return next((marker for marker in CHALLENGE_MARKERS if marker in dom), None)


def measure(site: dict, out: Path, chrome: str, threshold: int, system_fonts: bool = True) -> dict:
    """Capture both engines for one site and return its parity entry."""
    site_id = str(site["id"])
    source = str(site["url"])
    megi_png = out / f"{site_id}-megi.png"
    chrome_png = out / f"{site_id}-chrome.png"
    payload = megi_capture(source, megi_png, system_fonts)
    chrome_capture(source, chrome_png, chrome)
    blocked = challenge_page(source, chrome)
    if blocked is not None:
        return {
            "id": site_id,
            "url": source,
            "skipped": f"the reference browser was challenged ({blocked})",
            "display_items": payload.get("display_items"),
            "warnings": len(payload.get("warnings", []) or []),
        }
    entry = {
        "id": site_id,
        "url": source,
        **compare_images(megi_png, chrome_png, threshold),
    }
    side_by_side(megi_png, chrome_png, out / f"{site_id}-side.png")
    entry["worst_tiles"] = tile_heat(megi_png, chrome_png)[:4]
    entry["display_items"] = payload.get("display_items")
    entry["warnings"] = len(payload.get("warnings", []) or [])
    return entry


def markdown(report: dict) -> str:
    """Render the report as the Markdown table published in docs/VISUAL-PARITY.md."""
    lines = [
        "| id | Píxeles cambiados | % | Diff media | Peor zona (x,y) |",
        "|---|---:|---:|---:|---|",
    ]
    for site_id, entry in sorted(
        report.items(),
        key=lambda item: item[1].get("changed_pct", -1.0),
        reverse=True,
    ):
        if "skipped" in entry:
            lines.append(f"| {site_id} | — | — | — | {entry['skipped']} |")
            continue
        worst = entry["worst_tiles"][0]
        lines.append(
            f"| {site_id} | {entry['changed_pixels']} | {entry['changed_pct']} "
            f"| {entry['mean_abs_diff']} | ({worst['x']}, {worst['y']}) "
            f"{worst['mean_abs_diff']} |"
        )
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True, help="directory for captures")
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--site", action="append", help="site id (may be repeated)")
    parser.add_argument("--chrome", default="google-chrome-stable")
    parser.add_argument("--threshold", type=int, default=16)
    parser.add_argument(
        "--bundled-fonts",
        action="store_true",
        help="render with the hermetic bundled font database instead of system fonts",
    )
    parser.add_argument("--json", type=Path, help="write the JSON report here")
    parser.add_argument("--markdown", type=Path, help="write the Markdown table here")
    args = parser.parse_args(argv)

    if not RENDER.is_file():
        print(f"live_parity: missing {RENDER} (cargo build --release -p megi-render)", file=sys.stderr)
        return 2
    if shutil.which(args.chrome) is None:
        print(f"live_parity: no reference browser named {args.chrome!r}", file=sys.stderr)
        return 2

    selected = sites(args.manifest)
    if args.site:
        wanted = set(args.site)
        selected = [site for site in selected if str(site["id"]) in wanted]
        missing = wanted - {str(site["id"]) for site in selected}
        if missing:
            print(f"live_parity: unknown site id(s): {', '.join(sorted(missing))}", file=sys.stderr)
            return 2
    if not selected:
        print("live_parity: the manifest has no site with a live url", file=sys.stderr)
        return 2

    args.out.mkdir(parents=True, exist_ok=True)
    report: dict[str, dict] = {}
    failures = 0
    for site in selected:
        site_id = str(site["id"])
        try:
            report[site_id] = measure(
                site, args.out, args.chrome, args.threshold, not args.bundled_fonts
            )
        except (RuntimeError, ValueError, subprocess.TimeoutExpired) as error:
            failures += 1
            print(f"live_parity: {site_id}: {error}", file=sys.stderr)
            continue
        entry = report[site_id]
        if "skipped" in entry:
            print(f"{site_id}: skipped ({entry['skipped']})", file=sys.stderr, flush=True)
            continue
        print(
            f"{site_id}: {entry['changed_pct']}% changed, mean {entry['mean_abs_diff']}",
            flush=True,
        )

    if args.json:
        args.json.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", "utf-8")
    if args.markdown:
        args.markdown.write_text(markdown(report), "utf-8")
    print(markdown(report), end="")
    return 0 if report and failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
