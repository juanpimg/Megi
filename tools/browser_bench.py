#!/usr/bin/env python3
"""Rough same-machine load+render comparison: Megi vs Chrome vs Firefox.

Each browser is launched as its normal process and asked for a 1024x768 screenshot,
so the wall time includes process startup. `about:blank` measures that startup
floor; subtract it to approximate the page cost. This is a manual tool, not a CI
gate: browser versions, profiles and the network move the absolute numbers.
"""
import argparse
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

REPO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_MEGI = os.path.join(REPO, "target", "release", "render")
DEFAULT_SITES = [
    "about:blank",
    "https://example.com",
    "https://tokio.rs",
    "https://www.iana.org/domains/root/db",
]


def run(command, timeout):
    started = time.perf_counter()
    try:
        result = subprocess.run(
            command,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=timeout,
        )
        ok = result.returncode == 0
    except subprocess.TimeoutExpired:
        ok = False
    return (time.perf_counter() - started) * 1000.0, ok


def median_ms(command_for, reps, timeout):
    values = []
    for index in range(reps):
        wall, ok = run(command_for(index), timeout)
        if ok:
            values.append(wall)
    return statistics.median(values) if values else None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sites", nargs="*", default=DEFAULT_SITES)
    parser.add_argument("--reps", type=int, default=2)
    parser.add_argument("--blank-reps", type=int, default=3)
    parser.add_argument("--megi", default=os.environ.get("MEGI_RENDER", DEFAULT_MEGI))
    parser.add_argument("--timeout", type=int, default=120)
    args = parser.parse_args()

    chrome = shutil.which("google-chrome") or shutil.which("chromium")
    firefox = shutil.which("firefox")
    if not os.path.exists(args.megi):
        sys.exit(f"missing Megi binary: {args.megi} (build with cargo build --release -p megi-render)")
    out = tempfile.mkdtemp(prefix="megi-browser-bench-")
    profile = os.path.join(out, "chrome-profile")
    # Always warm the browser profile before the first target so the startup floor
    # is measured under the same conditions as the pages.
    if "about:blank" not in args.sites:
        args.sites.insert(0, "about:blank")

    def chrome_cmd(url, index):
        return [
            chrome,
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--hide-scrollbars",
            "--window-size=1024,768",
            f"--user-data-dir={profile}",
            f"--screenshot={out}/chrome-{index}.png",
            url,
        ]

    def firefox_cmd(url, index):
        return [
            firefox,
            "--headless",
            "--window-size=1024,768",
            "--screenshot",
            f"{out}/firefox-{index}.png",
            url,
        ]

    def megi_cmd(url, index):
        return [
            args.megi,
            url,
            f"{out}/megi-{index}.png",
            "--width",
            "1024",
            "--height",
            "768",
            "--json",
        ]

    print(f"output: {out}")
    print(f"{'site':38} {'chrome':>10} {'firefox':>10} {'megi':>10}")
    blank = {}
    for site in args.sites:
        reps = args.blank_reps if site == "about:blank" else args.reps
        c = median_ms(lambda i: chrome_cmd(site, i), reps, args.timeout) if chrome else None
        f = median_ms(lambda i: firefox_cmd(site, i), reps, args.timeout) if firefox else None
        m = (
            median_ms(lambda i: megi_cmd(site, i), reps, args.timeout)
            if site != "about:blank"
            else None
        )
        if site == "about:blank":
            blank = {"chrome": c, "firefox": f}
        fmt = lambda value: f"{value:9.0f}ms" if value else "        -"
        print(f"{site:38} {fmt(c):>10} {fmt(f):>10} {fmt(m):>10}")
    if blank:
        print(
            "\nstartup floor: "
            f"chrome {blank.get('chrome') or 0:.0f} ms, "
            f"firefox {blank.get('firefox') or 0:.0f} ms"
        )
    return 0


if __name__ == "__main__":
    sys.exit(main())
