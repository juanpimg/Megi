#!/usr/bin/env python3
"""Production acceptance gate and status dashboard for Megi (M9).

Reads every metric exclusively from generated repository artifacts — never
estimates or hardcodes counts. Exits non-zero under ``--strict`` whenever
any of the 10 production bars in spec v2 §2 / M9 is incomplete.

Usage:
    python3 tools/production_gate.py
    python3 tools/production_gate.py --json
    python3 tools/production_gate.py --strict
    python3 tools/production_gate.py --check-allowlists
    python3 tools/production_gate.py --write-dashboard
    python3 tools/production_gate.py --check-dashboard
"""
from __future__ import annotations

import argparse
import html
import json
import sys
import tomllib
from pathlib import Path
from typing import Any

TOOLS_DIR = Path(__file__).resolve().parent
DEFAULT_ROOT = TOOLS_DIR.parent
if str(DEFAULT_ROOT) not in sys.path:
    sys.path.insert(0, str(DEFAULT_ROOT))

from tools import test262_gate, wpt_gate  # noqa: E402


def _bar(name: str, ok: bool, detail: str, scope: str = "") -> dict[str, Any]:
    return {
        "name": name,
        "ok": ok,
        "status": "PASS" if ok else "MISSING",
        "detail": detail,
        "scope": scope,
    }


def _check_wpt(root: Path) -> dict[str, Any]:
    report_p = root / "docs/status/wpt.json"
    baseline_p = root / "tests/wpt/baseline.json"
    allow_p = root / "tests/wpt/allowlist.toml"
    try:
        report = wpt_gate.load_report(report_p)
        baseline = wpt_gate.load_baseline(baseline_p)
        allow = wpt_gate.load_allowlist(allow_p)
        err = wpt_gate.check_gate(report, baseline, allow)
    except ValueError as exc:
        return _bar("wpt_allowlist_zero", False, f"artifact error: {exc}")
    if err is not None:
        return _bar("wpt_allowlist_zero", False, err)
    total = report["total"]
    passed = report["counts"]["pass"]
    ok = total > 0 and passed == total and len(allow) == 0
    return _bar(
        "wpt_allowlist_zero",
        ok,
        f"{passed}/{total} subtests PASS, allowlist={len(allow)}",
        scope="adopted WPT subset, NOT full WPT conformance",
    )


def _check_test262(root: Path) -> dict[str, Any]:
    report_p = root / "docs/status/test262.json"
    baseline_p = root / "tests/test262/baseline.json"
    allow_p = root / "tests/test262/allowlist.toml"
    try:
        report = test262_gate.load_report(report_p)
        baseline = test262_gate.load_baseline(baseline_p)
        allow = test262_gate.load_allowlist(allow_p)
        err = test262_gate.check_gate(report, baseline, allow)
    except ValueError as exc:
        return _bar("test262_allowlist_zero", False, f"artifact error: {exc}")
    if err is not None:
        return _bar("test262_allowlist_zero", False, err)
    total = report["total"]
    passed = report["counts"]["pass"]
    # Skips for runtime features the engine does not implement (e.g. proper tail
    # calls) are declared, not silent failures; anything else skipped is unproven.
    skipped = [r for r in report["results"] if r.get("status") == "SKIP"]
    unproven = [
        r
        for r in skipped
        if not str(r.get("reason", "")).startswith("unsupported feature ")
    ]
    ok = (
        total > 0
        and passed + len(skipped) == total
        and len(allow) == 0
        and not unproven
    )
    return _bar(
        "test262_allowlist_zero",
        ok,
        f"{passed}/{total} cases PASS, {len(skipped)} unsupported-feature skips, allowlist={len(allow)}",
        scope=str(report["epoch"].get("scope", "declared subset")),
    )


def _check_real_sites(root: Path) -> dict[str, Any]:
    path = root / "docs/status/real-sites.json"
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        return _bar("real_sites_100", False, f"cannot read {path.name}: {exc}")
    results = data.get("results", [])
    if not isinstance(results, list):
        return _bar("real_sites_100", False, "real-sites.json results must be a list")
    # An offline snapshot run cannot prove the bar: it waives the live < 2.5 s budget and
    # only vendors the document, so its warnings are classified as offline limitations.
    if data.get("mode") == "snapshot":
        return _bar(
            "real_sites_100",
            False,
            "offline snapshot run; the bar requires live results with 0 warnings",
        )
    passing = sum(
        1
        for r in results
        if isinstance(r, dict) and r.get("result") == "PASS" and not r.get("warnings")
    )
    total = len(results)
    ok = total >= 100 and passing == total
    return _bar(
        "real_sites_100",
        ok,
        f"{passing}/{total} sites PASS with 0 warnings (production bar requires >=100)",
    )


def _load_matrix(root: Path) -> dict[str, Any] | None:
    path = root / "docs/audit/negative-matrix.toml"
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return None


def _check_sandbox_3os(matrix: dict[str, Any] | None) -> dict[str, Any]:
    if matrix is None:
        return _bar("sandbox_3os_enforced", False, "missing/invalid negative-matrix.toml")
    os_tbl = matrix.get("os", {})
    statuses: dict[str, str] = {}
    ok = True
    for name in ("linux", "macos", "windows"):
        entry = os_tbl.get(name, {})
        st = str(entry.get("status", "missing")) if isinstance(entry, dict) else "missing"
        slots = entry.get("slot_count", 0) if isinstance(entry, dict) else 0
        statuses[name] = f"{st}({slots})"
        if st != "pass" or not isinstance(slots, int) or slots < 12:
            ok = False
    summary = ", ".join(f"{k}={v}" for k, v in statuses.items())
    return _bar("sandbox_3os_enforced", ok, summary)


def _check_security_fuzz(root: Path, matrix: dict[str, Any] | None) -> dict[str, Any]:
    fuzz_dir = root / "fuzz/fuzz_targets"
    targets = len(list(fuzz_dir.glob("*.rs"))) if fuzz_dir.is_dir() else 0
    linux = (
        matrix.get("os", {}).get("linux", {})
        if isinstance(matrix, dict) and isinstance(matrix.get("os"), dict)
        else {}
    )
    linux_ok = (
        isinstance(linux, dict)
        and linux.get("status") == "pass"
        and isinstance(linux.get("slot_count"), int)
        and linux["slot_count"] >= 12
    )
    ok = targets >= 31 and linux_ok
    return _bar(
        "security_zero_leaks_and_fuzz",
        ok,
        f"fuzz_targets={targets} (need >=31), linux_negative_matrix={linux.get('status', 'missing')}",
    )


def _load_phases(root: Path) -> dict[str, dict[str, Any]]:
    path = root / "docs/status/progress.toml"
    try:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return {}
    phases = data.get("phase", [])
    return {
        str(p.get("id")): p
        for p in phases
        if isinstance(p, dict) and isinstance(p.get("id"), str)
    }


def _phase_closed(phases: dict[str, dict[str, Any]], phase_id: str) -> tuple[bool, int, int]:
    p = phases.get(phase_id)
    if not isinstance(p, dict):
        return False, 0, 0
    items = p.get("items", [])
    pending = p.get("pending", [])
    n_items = len(items) if isinstance(items, list) else 0
    n_pend = len(pending) if isinstance(pending, list) else 1
    return n_items > 0 and n_pend == 0, n_items, n_items + n_pend


def _check_media_graphics(phases: dict[str, dict[str, Any]]) -> dict[str, Any]:
    ok, done, total = _phase_closed(phases, "M6")
    return _bar("media_graphics_e2e", ok, f"M6 criteria {done}/{total}")


def _check_devtools_webdriver(phases: dict[str, dict[str, Any]]) -> dict[str, Any]:
    ok, done, total = _phase_closed(phases, "M7")
    return _bar("devtools_webdriver", ok, f"M7 criteria {done}/{total}")


def _check_performance(root: Path, phases: dict[str, dict[str, Any]]) -> dict[str, Any]:
    m8_ok, done, total = _phase_closed(phases, "M8")
    bench_path = root / "docs/status/bench-baseline.json"
    bench_ok = False
    try:
        parsed = json.loads(bench_path.read_text(encoding="utf-8"))
        bench_ok = isinstance(parsed, dict) and bool(parsed)
    except (OSError, ValueError):
        bench_ok = False
    ok = m8_ok and bench_ok
    return _bar(
        "performance_benchmarks",
        ok,
        f"M8 criteria {done}/{total}, bench-baseline.json={'present' if bench_ok else 'missing'}",
    )


def _check_signed_distribution(root: Path) -> dict[str, Any]:
    wf = root / ".github/workflows/release.yml"
    try:
        text = wf.read_text(encoding="utf-8")
    except OSError as exc:
        return _bar("signed_distribution", False, f"cannot read release.yml: {exc}")
    targets = (
        "x86_64-unknown-linux-gnu",
        "aarch64-apple-darwin",
        "x86_64-pc-windows-msvc",
    )
    missing_targets = [t for t in targets if t not in text]
    has_cosign = "cosign sign-blob" in text
    ok = has_cosign and not missing_targets
    return _bar(
        "signed_distribution",
        ok,
        f"3 targets={'ok' if not missing_targets else ','.join(missing_targets)}, cosign={has_cosign}",
    )


def _check_external_audit(root: Path, phases: dict[str, dict[str, Any]]) -> dict[str, Any]:
    has_audit = (root / "docs/audit/external/report.md").is_file()
    has_gov = (root / "docs/GOVERNANCE.md").is_file()
    m9 = phases.get("M9", {})
    pending = m9.get("pending", []) if isinstance(m9, dict) else []
    audit_pending = any(
        isinstance(entry, str) and ("auditoría" in entry.lower() or "bus factor" in entry.lower())
        for entry in (pending if isinstance(pending, list) else [])
    )
    ok = has_audit and has_gov and not audit_pending
    return _bar(
        "external_audit_and_bus_factor",
        ok,
        f"external_report={has_audit}, governance={has_gov}, m9_audit_pending={audit_pending}",
    )


def evaluate(root: Path) -> dict[str, Any]:
    """Evaluate all 10 production acceptance bars purely from artifacts under root."""
    matrix = _load_matrix(root)
    phases = _load_phases(root)
    bars = [
        _check_wpt(root),
        _check_test262(root),
        _check_real_sites(root),
        _check_sandbox_3os(matrix),
        _check_security_fuzz(root, matrix),
        _check_media_graphics(phases),
        _check_devtools_webdriver(phases),
        _check_performance(root, phases),
        _check_signed_distribution(root),
        _check_external_audit(root, phases),
    ]
    missing = [b["name"] for b in bars if not b["ok"]]
    passed_count = len(bars) - len(missing)
    return {
        "schema": "megi-production-gate/1",
        "overall_ready": len(missing) == 0,
        "passed_bars": passed_count,
        "total_bars": len(bars),
        "missing_bars": missing,
        "bars": bars,
    }


def render_dashboard(report: dict[str, Any]) -> str:
    """Render deterministic HTML status dashboard for docs/status/production.html."""
    verdict = (
        f"PRODUCTION READY ({report['passed_bars']}/{report['total_bars']} bars PASS)"
        if report["overall_ready"]
        else f"NOT PRODUCTION READY ({report['passed_bars']}/{report['total_bars']} bars PASS)"
    )
    badge_bg = "#137333" if report["overall_ready"] else "#b06000"
    rows = []
    for bar in report["bars"]:
        color = "#137333" if bar["ok"] else "#c5221f"
        scope_cell = html.escape(bar["scope"] or "-")
        rows.append(
            "      <tr>"
            f"<td><code>{html.escape(bar['name'])}</code></td>"
            f"<td style=\"color:{color};font-weight:600\">{html.escape(bar['status'])}</td>"
            f"<td>{html.escape(bar['detail'])}</td>"
            f"<td>{scope_cell}</td>"
            "</tr>"
        )
    table_rows = "\n".join(rows)
    missing_line = (
        "All acceptance bars are green."
        if not report["missing_bars"]
        else "Blocking bars: " + ", ".join(report["missing_bars"])
    )
    return (
        "<!DOCTYPE html>\n"
        "<html lang=\"en\">\n"
        "<head>\n"
        "  <meta charset=\"utf-8\">\n"
        "  <title>Megi Production Acceptance Gate</title>\n"
        "  <style>\n"
        "    body { font-family: system-ui, sans-serif; max-width: 980px; margin: 2rem auto; padding: 0 1rem; color: #1f2328; }\n"
        "    .badge { display: inline-block; padding: 0.35rem 0.75rem; border-radius: 6px; color: #fff; font-weight: 700; }\n"
        "    table { width: 100%; border-collapse: collapse; margin-top: 1.25rem; }\n"
        "    th, td { border: 1px solid #d0d7de; padding: 0.55rem 0.75rem; text-align: left; font-size: 0.92rem; }\n"
        "    th { background: #f6f8fa; }\n"
        "  </style>\n"
        "</head>\n"
        "<body>\n"
        "  <h1>Megi Production Acceptance Gate</h1>\n"
        f"  <p><span class=\"badge\" style=\"background:{badge_bg}\">{html.escape(verdict)}</span></p>\n"
        f"  <p>{html.escape(missing_line)}</p>\n"
        "  <table>\n"
        "    <thead>\n"
        "      <tr><th>Bar</th><th>Status</th><th>Measured Artifact Evidence</th><th>Declared Scope / Notes</th></tr>\n"
        "    </thead>\n"
        "    <tbody>\n"
        f"{table_rows}\n"
        "    </tbody>\n"
        "  </table>\n"
        "</body>\n"
        "</html>\n"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    parser.add_argument("--json", action="store_true", help="Emit full JSON evaluation report")
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Exit non-zero unless all 10 production bars are green",
    )
    parser.add_argument(
        "--check-allowlists",
        action="store_true",
        help="Exit 0 iff WPT and Test262 gates pass with zero allowlist entries",
    )
    parser.add_argument(
        "--write-dashboard",
        action="store_true",
        help="Regenerate docs/status/production.html from current artifacts",
    )
    parser.add_argument(
        "--check-dashboard",
        action="store_true",
        help="Verify docs/status/production.html matches current artifacts",
    )
    args = parser.parse_args(argv)
    root = args.root.resolve()
    report = evaluate(root)
    dashboard_path = root / "docs/status/production.html"

    if args.write_dashboard:
        dashboard_path.parent.mkdir(parents=True, exist_ok=True)
        dashboard_path.write_text(render_dashboard(report), encoding="utf-8")

    if args.check_dashboard:
        expected = render_dashboard(report)
        try:
            actual = dashboard_path.read_text(encoding="utf-8")
        except OSError as exc:
            print(f"production_gate: missing {dashboard_path}: {exc}", file=sys.stderr)
            return 1
        if actual != expected:
            print(
                "production_gate: docs/status/production.html is stale "
                "(re-run tools/production_gate.py --write-dashboard)",
                file=sys.stderr,
            )
            return 1

    if args.check_allowlists:
        by_name = {b["name"]: b for b in report["bars"]}
        for key in ("wpt_allowlist_zero", "test262_allowlist_zero"):
            bar = by_name[key]
            if not bar["ok"]:
                print(f"production_gate: {key} FAILED: {bar['detail']}", file=sys.stderr)
                return 1

    if args.json:
        print(json.dumps(report, indent=2))
    elif not args.check_allowlists and not args.check_dashboard and not args.write_dashboard:
        print(
            f"production_gate: {report['passed_bars']}/{report['total_bars']} bars PASS"
            + ("" if report["overall_ready"] else f"; missing: {', '.join(report['missing_bars'])}")
        )
    elif args.check_allowlists and not args.json:
        print("production_gate: allowlists=0 PASS (WPT + Test262)")

    if args.strict and not report["overall_ready"]:
        print(
            f"production_gate --strict FAIL: missing {', '.join(report['missing_bars'])}",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
