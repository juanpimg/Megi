#!/usr/bin/env python3
"""Render a curated list of real websites and produce a visual report.

Default mode renders versioned HTML snapshots (deterministic, no network). Pass --live to
fetch the real URLs through Megi's own `render` pipeline (TLS, CSS, images, JS included).
Live runs use the release profile by default: the performance budget is a production
metric and debug timings are not comparable. `--debug` forces a debug diagnostic run.

    python3 tools/real_site_check.py              # snapshots (debug)
    python3 tools/real_site_check.py --live       # real network, release
    python3 tools/real_site_check.py --live --debug  # diagnostic debug run
    python3 tools/real_site_check.py --release    # force release for snapshots too
    python3 tools/real_site_check.py --refresh-hashes  # republish md5 of existing PNGs

Manifest sites that do not declare a ``snapshot`` are live-only: they have no
versioned HTML under tests/fixtures/real-sites, so the snapshot mode skips them
and republishes the skipped ids in the report instead of rendering a missing file.
"""

from __future__ import annotations

import argparse
import hashlib
import html
import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

try:
    import tomllib
except ModuleNotFoundError:  # pragma: no cover
    print("Python 3.11+ required (tomllib).", file=sys.stderr)
    sys.exit(1)

STATUS_DIR = Path("docs/status")
SITES_MANIFEST = STATUS_DIR / "real_sites.toml"
SNAPSHOT_DIR = Path("tests/fixtures/real-sites")
ISSUE_BASE = "https://github.com/juanpimg/Megi/issues/"


def png_relative(site_id: str) -> Path:
    """Path stored in the report, relative to docs/status/real-sites.html."""
    return Path("real-sites") / f"{site_id}.png"


def png_md5(path: Path) -> str:
    """MD5 of a captured PNG; empty string when the capture is absent (M2-MD5-EVIDENCE)."""
    try:
        return hashlib.md5(path.read_bytes()).hexdigest()
    except OSError:
        return ""


def load_sites(root: Path) -> list[dict]:
    path = root / SITES_MANIFEST
    try:
        manifest = tomllib.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        sys.exit(f"error: manifest not found: {path}")
    return list(manifest.get("site", []))


def snapshot_name(site: dict) -> str | None:
    """Vendored HTML snapshot of a site, or None when the site is live-only.

    A site without a ``snapshot`` key has no file under tests/fixtures/real-sites and
    can only be measured against the network; the snapshot mode must skip it instead
    of pointing the renderer at a path that does not exist.
    """
    snapshot = site.get("snapshot")
    if snapshot is None:
        return None
    return str(snapshot)


def live_only_ids(sites: list[dict]) -> list[str]:
    """Ids of the manifest sites that cannot be rendered without the network."""
    return [str(site.get("id", "?")) for site in sites if snapshot_name(site) is None]


def _failure_count(raw: object) -> int:
    if raw is None or raw == "":
        return 0
    try:
        return int(raw)
    except (TypeError, ValueError):
        # Non-numeric sentinel (e.g. "n/a") must surface as degraded rather than crash (#2202).
        return 1


# A snapshot only vendors the document: root-relative CSS/JS/images resolve to
# file:///... and are reported as skipped. That is a known offline limitation,
# not a site degradation; the count is published with the result instead.
MISSING_LOCAL_RESOURCE_RE = re.compile(
    r"^skipping (script|stylesheet|image|font) file://\S+?: "
    r"(?:file not found: |file: URLs can only name the local host)"
)
PERFORMANCE_BUDGET_RE = re.compile(r"^performance budget: ")


def split_offline_limitations(stats: dict) -> tuple[dict, list[str], list[str]]:
    """Separate documented offline limits from real degradation.

    A snapshot only vendors the document: missing CSS/JS/images and wall-clock
    performance budgets (which depend on the host and first-run font setup) are
    reported as explicit offline limitations instead of making every site
    DEGRADADO. The live run still enforces both.
    """
    warnings = stats.get("warnings") or []
    missing = [
        warning
        for warning in warnings
        if isinstance(warning, str) and MISSING_LOCAL_RESOURCE_RE.match(warning)
    ]
    budgets = [
        warning
        for warning in warnings
        if isinstance(warning, str) and PERFORMANCE_BUDGET_RE.match(warning)
    ]
    if not missing and not budgets:
        return stats, [], []
    cleaned = dict(stats)
    cleaned["warnings"] = [
        warning for warning in warnings if warning not in missing and warning not in budgets
    ]
    for kind, field in (
        ("image", "images_failed"),
        ("script", "scripts_failed"),
        ("font", "fonts_failed"),
    ):
        skipped = sum(
            1 for warning in missing if warning.startswith(f"skipping {kind} ")
        )
        if skipped and field in cleaned:
            cleaned[field] = max(0, _failure_count(cleaned.get(field)) - skipped)
    return cleaned, missing, budgets


def classify(stats: dict, site: dict | None = None, snapshot: bool = False) -> str:
    """Classify one render result. Blank is a stronger signal than degraded."""
    try:
        items = int(stats.get("display_items", 0) or 0)
    except (TypeError, ValueError):
        items = 0
    if items <= 0:
        return "PÁGINA EN BLANCO"
    # #2269: `render --json` now reports the post-script DOM. A SPA can execute JS without
    # errors and still leave nothing behind; display_items alone misses that blank page.
    # Only apply the gate when both signals are present (older CLIs do not emit them), and
    # let manifests opt out for intentionally blank pages via `allow_blank = true`.
    if "element_count" in stats and "body_text" in stats:
        elements = _failure_count(stats.get("element_count"))
        body = stats.get("body_text")
        body_text = body.strip() if isinstance(body, str) else body
        if elements <= 0 and not body_text and not (site and site.get("allow_blank")):
            return "PÁGINA EN BLANCO"
    try:
        status = int(stats.get("status") or 200)
    except (TypeError, ValueError):
        status = 200
    warnings = stats.get("warnings") or []
    degraded = (
        bool(warnings)
        or status >= 400
        or _failure_count(stats.get("images_failed")) > 0
        or _failure_count(stats.get("scripts_failed")) > 0
        or _failure_count(stats.get("console_errors")) > 0
    )
    minimum_key = "snapshot_min_items" if snapshot else "min_items"
    if site and minimum_key in site:
        try:
            minimum = int(site[minimum_key])
        except (TypeError, ValueError):
            # Non-numeric sentinel (e.g. "n/a") must degrade rather than crash (#2202).
            minimum = 0
        if items < minimum:
            degraded = True
    return "DEGRADADO" if degraded else "PASS"


def _json_from(stdout: str) -> dict:
    for line in reversed(stdout.splitlines()):
        line = line.strip()
        if line.startswith("{"):
            try:
                return json.loads(line)
            except json.JSONDecodeError:
                continue
    return {}


def render_command(source: str, png_path: Path, release: bool = False) -> list[str]:
    """Build the cargo invocation; --release is opt-in and placed before cargo flags."""
    command = ["cargo", "run"]
    if release:
        command.append("--release")
    command.extend(
        [
            "-q",
            "-p",
            "megi-render",
            "--",
            source,
            str(png_path),
            "--width",
            "1024",
            "--height",
            "768",
            "--json",
        ]
    )
    return command


def render_one(root: Path, site: dict, live: bool, release: bool = False) -> dict:
    site_id = str(site["id"])
    if live:
        source = str(site["url"])
    else:
        snapshot = snapshot_name(site)
        if snapshot is None:
            raise ValueError(f"{site_id}: live-only site has no vendored snapshot")
        source = str(root / SNAPSHOT_DIR / snapshot)
    png_rel = png_relative(site_id)
    png_path = root / STATUS_DIR / png_rel
    png_path.parent.mkdir(parents=True, exist_ok=True)
    command = render_command(source, png_path, release)
    try:
        process = subprocess.run(
            command, cwd=root, capture_output=True, text=True, timeout=600, check=False
        )
    except subprocess.TimeoutExpired:
        return _result(site, "ERROR", {}, "timeout al renderizar", png_rel, source)
    if process.returncode != 0:
        detail = (process.stderr or process.stdout).strip().splitlines()
        message = detail[-1] if detail else "error al renderizar"
        return _result(site, "ERROR", {}, message, png_rel, source)
    stats = _json_from(process.stdout)
    snapshot = not live
    limitations: list[str] = []
    budgets_not_enforced: list[str] = []
    if snapshot:
        stats, limitations, budgets_not_enforced = split_offline_limitations(stats)
    result = _result(
        site,
        classify(stats, site, snapshot=snapshot),
        stats,
        "",
        png_rel,
        source,
        png_md5=png_md5(png_path),
    )
    if limitations:
        result["offline_limitations"] = limitations
    if budgets_not_enforced:
        result["offline_budget_not_enforced"] = budgets_not_enforced
    return result


def _total_time_ms(stats: dict) -> float:
    timings = stats.get("timings_us")
    raw_total = timings.get("total", 0) if isinstance(timings, dict) else 0
    try:
        return round(float(raw_total) / 1000, 1)
    except (TypeError, ValueError):
        return 0.0


def _result(
    site: dict,
    result: str,
    stats: dict,
    error: str,
    png_rel: Path,
    source: str,
    png_md5: str = "",
) -> dict:
    return {
        "id": site["id"],
        "name": site.get("name", site["id"]),
        "note": site.get("note", ""),
        "source": source,
        "mode": "live" if source.startswith(("http://", "https://")) else "snapshot",
        "result": result,
        "display_items": stats.get("display_items", 0),
        "element_count": _failure_count(stats.get("element_count")),
        "body_text": stats.get("body_text") or "",
        "status": stats.get("status"),
        "warnings": list(stats.get("warnings") or []),
        "console_errors": _failure_count(stats.get("console_errors")),
        "images_failed": stats.get("images_failed", 0),
        "scripts_failed": stats.get("scripts_failed", 0),
        "time_ms": _total_time_ms(stats),
        "issue": site.get("issue", 0),
        "error": error,
        "png": png_rel.as_posix(),
        "png_md5": png_md5,
    }


def render_html(
    results: list[dict],
    mode: str = "snapshot",
    generated_at: str = "",
    profile: str = "",
    skipped_live_only: list[str] | None = None,
) -> str:
    counts = {key: sum(1 for item in results if item["result"] == key) for key in ("PASS", "DEGRADADO", "PÁGINA EN BLANCO", "ERROR")}
    rows = []
    for item in results:
        result = item["result"]
        color = "#2ea043" if result == "PASS" else ("#d29922" if result == "DEGRADADO" else "#da3633")
        issue = item.get("issue", 0)
        issue_link = f'<a href="{ISSUE_BASE}{issue}">#{issue}</a>' if issue else "—"
        warnings = "<br>".join(html.escape(str(w)) for w in item["warnings"][:4]) or "—"
        missing = len(item.get("offline_limitations") or [])
        if missing:
            warnings += (
                f"<br><span class='meta'>{missing} recurso(s) externos omitidos "
                f"(offline)</span>"
            )
        budgets = len(item.get("offline_budget_not_enforced") or [])
        if budgets:
            warnings += (
                "<br><span class='meta'>presupuesto de rendimiento no evaluado "
                "(offline)</span>"
            )
        note = html.escape(str(item.get("note", "")))
        digest = str(item.get("png_md5") or "")
        md5_label = (
            f"<br><span class='meta'>md5 <code title='md5 completo'>{html.escape(digest)}</code></span>"
            if digest
            else ""
        )
        rows.append(
            f"<tr><td><b>{html.escape(str(item['name']))}</b><br><span class='meta'>{note}</span></td>"
            f"<td style='color:{color}'><b>{result}</b></td>"
            f"<td>{item.get('display_items', 0)}</td><td>{item.get('time_ms', 0)} ms</td>"
            f"<td>{warnings}</td><td>{item.get('console_errors', 0)}</td><td>{issue_link}</td>"
            f"<td><a href='{html.escape(str(item['png']))}'><img src='{html.escape(str(item['png']))}' "
            f"alt='captura de {html.escape(str(item['name']))}' style='width:220px;border:1px solid #d0d7de'></a>"
            f"{md5_label}</td></tr>"
        )
    summary = " · ".join(f"{key}: {value}" for key, value in counts.items())
    offline_note = (
        "<div class=\"note\">Modo offline: los CSS/JS/imágenes no vendorizados y los "
        "presupuestos de rendimiento no se evalúan; se publican como limitaciones "
        "offline, no como degradación del sitio.</div>"
        if mode == "snapshot"
        else ""
    )
    skipped = list(skipped_live_only or [])
    skipped_note = (
        "<div class=\"note\">Sitios sin instantánea versionada: "
        f"{len(skipped)} solo se pueden medir contra la red, así que este informe offline "
        f"los omite (<code>{html.escape(', '.join(skipped))}</code>). "
        "Medirlos con <code>--live</code>.</div>"
        if skipped and mode == "snapshot"
        else ""
    )
    return f"""<!DOCTYPE html>
<html lang="es"><head><meta charset="utf-8"><title>Megi — render en webs reales</title>
<style>
body{{font:14px/1.5 -apple-system,Segoe UI,Helvetica,Arial,sans-serif;color:#1f2328;max-width:1200px;margin:2rem auto;padding:0 1rem}}
h1{{font-size:26px}} table{{border-collapse:collapse;width:100%}} th,td{{border:1px solid #d0d7de;padding:8px;text-align:left;vertical-align:top}}
th{{background:#f6f8fa}} .meta{{color:#57606a;font-size:12px}}
.note{{background:#fff8c5;border-left:4px solid #d29922;padding:10px 14px;margin:1rem 0}}
</style></head><body>
<h1>Megi — prueba real de render</h1>
<p class="meta">Modo: <b>{html.escape(mode)}</b>{' (' + html.escape(profile) + ')' if profile else ''}{' · capturado el ' + html.escape(generated_at) if generated_at else ''} · {summary} ·
generado por <code>tools/real_site_check.py</code> desde <code>docs/status/real_sites.toml</code>.
Refrescar con <code>python3 tools/real_site_check.py --live</code> (red) o sin flags (instantáneas).</p>
{offline_note}{skipped_note}
<div class="note">Esto es una comprobación de render de extremo a extremo, no una métrica de
conformidad. Una página en blanco (<code>display_items = 0</code>), avisos de imagen/layout o
errores de consola (<code>console_errors &gt; 0</code>) marcan el sitio como DEGRADADO aunque el
pipeline haya terminado sin error. Las capturas son PNG reales
producidos por <code>render</code>. Para medir cobertura de capacidades, ver
<a href="coverage.html">coverage.html</a>.</p>
<table><tr><th>Sitio</th><th>Resultado</th><th>display_items</th><th>Tiempo</th><th>Avisos</th><th>console_errors</th><th>Issue</th><th>Captura</th></tr>
{''.join(rows)}</table>
<p class="meta">Datos: <a href="real-sites.json">real-sites.json</a></p>
</body></html>
"""


def failure_reasons(
    sites: list[dict], results: list[dict], snapshot: bool = False
) -> list[str]:
    """Reasons why the check must fail a pipeline (issues #1485 and #2442).

    A blank page, a render error, or fewer than the manifest's `min_items` are hard
    failures. Every signal that `classify()` uses to mark a site DEGRADADO is also a
    hard failure: warnings, HTTP status >= 400, failed images/scripts and console
    errors. A DEGRADADO site that looked green only in the HTML report must never
    leave the command with exit 0.

    Results are matched to sites by id, not by position: the snapshot mode renders a
    subset of the manifest (live-only sites are skipped) and positional pairing would
    compare every site against the wrong thresholds.
    """
    reasons: list[str] = []
    by_id = {str(site.get("id", "?")): site for site in sites}
    for item in results:
        site = by_id.get(str(item.get("id", "?")), {})
        name = item.get("name", site.get("id", "?"))
        if item.get("result") in ("ERROR", "PÁGINA EN BLANCO"):
            reasons.append(f"{name}: {item.get('result')}: {item.get('error', '')}")
            continue
        if item.get("result") == "DEGRADADO":
            warnings = item.get("warnings") or []
            if warnings:
                reasons.append(f"{name}: DEGRADADO: warnings: {'; '.join(map(str, warnings))}")
            status = _failure_count(item.get("status"))
            if status >= 400:
                reasons.append(f"{name}: DEGRADADO: status {status}")
            for field, label in (
                ("images_failed", "images_failed"),
                ("scripts_failed", "scripts_failed"),
                ("console_errors", "console_errors"),
            ):
                count = _failure_count(item.get(field))
                if count > 0:
                    reasons.append(f"{name}: DEGRADADO: {label} {count}")
        minimum_key = "snapshot_min_items" if snapshot else "min_items"
        try:
            minimum = int(site.get(minimum_key, 0))
        except (TypeError, ValueError):
            minimum = 0
        if minimum > 0:
            try:
                items = int(item.get("display_items", 0))
            except (TypeError, ValueError):
                items = 0
            if items < minimum:
                reasons.append(f"{name}: {items} items < min_items {minimum}")
    return reasons


def refresh_hashes(root: Path) -> int:
    """Recompute png_md5 from the captures already on disk; never invokes cargo.

    Rewrites JSON and HTML in place, preserving mode, generated_at, every result
    field and its classification. Running it twice produces identical bytes.
    """
    json_path = root / STATUS_DIR / "real-sites.json"
    html_path = root / STATUS_DIR / "real-sites.html"
    try:
        payload = json.loads(json_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        # Same clean exit as load_sites(): a missing or malformed report must
        # not surface as an uncaught traceback (#2290).
        sys.exit(f"error: {exc}")
    results = payload.get("results", [])
    for item in results:
        png_rel = str(item.get("png") or "")
        item["png_md5"] = png_md5(root / STATUS_DIR / png_rel) if png_rel else ""
    json_path.write_text(
        json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    html_path.write_text(
        render_html(
            results,
            payload.get("mode", "snapshot"),
            payload.get("generated_at", ""),
            payload.get("profile", ""),
            payload.get("skipped_live_only") or [],
        ),
        encoding="utf-8",
    )
    for item in results:
        print(f"{item['png_md5'] or '(missing)':>32}  {item.get('name', item.get('id', '?'))}")
    print(f"refreshed {len(results)} capture hash(es) in {json_path.relative_to(root)}")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Real-site render check for Megi.")
    parser.add_argument("--live", action="store_true", help="fetch real URLs instead of snapshots")
    parser.add_argument("--offline", action="store_true", help="use versioned snapshots (default)")
    parser.add_argument(
        "--release",
        action="store_true",
        help="force the release profile outside --live",
    )
    parser.add_argument(
        "--debug",
        action="store_true",
        help="force debug timings for a --live diagnostic run",
    )
    parser.add_argument(
        "--refresh-hashes",
        action="store_true",
        help="recompute png_md5 from existing PNGs without rendering (no cargo)",
    )
    parser.add_argument("--root", default=None)
    args = parser.parse_args(argv)
    root = Path(args.root).resolve() if args.root else Path(__file__).resolve().parent.parent

    if args.refresh_hashes:
        return refresh_hashes(root)
    if args.release and args.debug:
        parser.error("--release and --debug are mutually exclusive")

    live = args.live and not args.offline
    # Live measurements feed the production performance bar: debug timings are not
    # comparable, so release is the default and --debug is the explicit diagnostic path.
    release = args.release or (live and not args.debug)
    sites = load_sites(root)
    skipped = [] if live else live_only_ids(sites)
    selected = [site for site in sites if live or snapshot_name(site) is not None]
    if skipped:
        print(
            f"note: skipped {len(skipped)} live-only site(s) without a vendored snapshot "
            f"(use --live): {', '.join(skipped)}",
            file=sys.stderr,
        )
    results = [render_one(root, site, live, release) for site in selected]
    generated_at = datetime.now(timezone.utc).date().isoformat()
    payload = {
        "mode": "live" if live else "snapshot",
        "profile": "release" if release else "debug",
        "generated_at": generated_at,
        "results": results,
    }
    if skipped:
        payload["skipped_live_only"] = skipped
    json_path = root / STATUS_DIR / "real-sites.json"
    html_path = root / STATUS_DIR / "real-sites.html"
    json_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    html_path.write_text(
        render_html(results, payload["mode"], generated_at, payload["profile"], skipped),
        encoding="utf-8",
    )
    for item in results:
        print(f"{item['result']:>18}  {item['name']}  ({item['display_items']} items)")
    print(f"wrote {json_path.relative_to(root)} and {html_path.relative_to(root)}")
    failures = failure_reasons(sites, results, snapshot=not live)
    for reason in failures:
        print(f"FAIL: {reason}", file=sys.stderr)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
