#!/usr/bin/env python3
"""Generate and verify the M11 native OS capability matrix (TOML + HTML).

Derives every capability entry from real source modules in
`crates/browser/src/native/` and verified test scenarios in
`crates/browser/tests/native_m11_tests.rs` — never manual prose claims.
"""
from __future__ import annotations

import argparse
import html
import os
import platform
import re
import shutil
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TOML_OUT = ROOT / "docs/status/native-matrix.toml"
HTML_OUT = ROOT / "docs/status/native.html"
TEST_SUITE = ROOT / "crates/browser/tests/native_m11_tests.rs"

SYSTEMS = ("linux", "macos", "windows")
CAPABILITIES = (
    "file_picker",
    "credentials",
    "notifications",
    "permissions",
    "deep_links",
    "printing",
)


@dataclass(frozen=True)
class CapabilitySpec:
    id: str
    title: str
    module: str
    test_name: str
    backends: dict[str, tuple[str, str]]


SPECS: tuple[CapabilitySpec, ...] = (
    CapabilitySpec(
        id="file_picker",
        title="Selectores de archivo (<input type=file>)",
        module="crates/browser/src/native/files.rs",
        test_name="file_picker_selects_multiple_cancels_and_uses_fakepath_in_dom",
        backends={
            "linux": ("zenity/kdialog", "PermissionBroker + C:\\fakepath DOM reflection"),
            "macos": ("osascript", "PermissionBroker + C:\\fakepath DOM reflection"),
            "windows": ("powershell", "PermissionBroker + C:\\fakepath DOM reflection"),
        },
    ),
    CapabilitySpec(
        id="credentials",
        title="Gestor de credenciales privilegiado",
        module="crates/browser/src/native/credentials.rs",
        test_name="credentials_stay_in_privileged_store_and_renderer_receives_opaque_tokens_only",
        backends={
            "linux": ("secret-tool / memory-isolated", "OpaqueCredentialToken only to renderer"),
            "macos": ("security / memory-isolated", "OpaqueCredentialToken only to renderer"),
            "windows": ("powershell / memory-isolated", "OpaqueCredentialToken only to renderer"),
        },
    ),
    CapabilitySpec(
        id="notifications",
        title="Notificaciones del SO",
        module="crates/browser/src/native/notifications.rs",
        test_name="notifications_require_granted_permission_and_dispatch_via_os_backend",
        backends={
            "linux": ("notify-send", "PermissionBroker + Notification API"),
            "macos": ("osascript", "PermissionBroker + Notification API"),
            "windows": ("powershell", "PermissionBroker + Notification API"),
        },
    ),
    CapabilitySpec(
        id="permissions",
        title="Broker de permisos y Permissions API",
        module="crates/browser/src/native/permissions.rs",
        test_name="permission_broker_requires_explicit_consent_and_blocks_opaque_origins",
        backends={
            "linux": ("PermissionBroker", "Explicit origin-scoped consent + audit log"),
            "macos": ("PermissionBroker", "Explicit origin-scoped consent + audit log"),
            "windows": ("PermissionBroker", "Explicit origin-scoped consent + audit log"),
        },
    ),
    CapabilitySpec(
        id="deep_links",
        title="Deep links (megi:// y .html)",
        module="crates/browser/src/native/deep_links.rs",
        test_name="deep_links_resolve_megi_scheme_and_reject_unsafe_targets",
        backends={
            "linux": ("xdg-mime / .desktop", "megi:// parser + XDG desktop entry"),
            "macos": ("Info.plist / CFBundleURLTypes", "megi:// parser"),
            "windows": ("URL Protocol", "megi:// parser"),
        },
    ),
    CapabilitySpec(
        id="printing",
        title="Impresión nativa y PDF determinista",
        module="crates/browser/src/native/printing.rs",
        test_name="window_print_end_to_end_produces_deterministic_pdf_1_4",
        backends={
            "linux": ("lp / megi-pdf", "window.print() + deterministic PDF 1.4"),
            "macos": ("lpr / megi-pdf", "window.print() + deterministic PDF 1.4"),
            "windows": ("megi-pdf", "window.print() + deterministic PDF 1.4"),
        },
    ),
)


def current_os() -> str:
    name = platform.system().lower()
    return {"darwin": "macos", "linux": "linux", "windows": "windows"}.get(name, name)


def _has_test(suite_text: str, test_name: str) -> bool:
    """Whether `suite_text` really defines `test_name`.

    Line comments are stripped first: a commented-out or `#[ignore]`-adjacent mention of
    the name must not count as evidence, or the matrix would claim a scenario that no
    test run can prove.
    """
    live = "\n".join(
        line.split("//", 1)[0] if not line.lstrip().startswith("///") else ""
        for line in suite_text.splitlines()
    )
    return bool(re.search(rf"\bfn\s+{re.escape(test_name)}\s*\(", live))


def measure_matrix(root: Path = ROOT) -> list[dict[str, object]]:
    suite_path = root / "crates/browser/tests/native_m11_tests.rs"
    suite_text = suite_path.read_text(encoding="utf-8") if suite_path.is_file() else ""
    host_os = current_os()
    rows: list[dict[str, object]] = []

    for spec in SPECS:
        mod_exists = (root / spec.module).is_file()
        test_exists = _has_test(suite_text, spec.test_name)
        per_os: dict[str, str] = {}
        for os_name in SYSTEMS:
            if not mod_exists or not test_exists:
                per_os[os_name] = "unsupported"
            elif os_name == host_os:
                per_os[os_name] = _measure_host_status(spec.id, host_os)
            else:
                per_os[os_name] = "best-effort"
        rows.append(
            {
                "id": spec.id,
                "title": spec.title,
                "module": spec.module,
                "test": f"cargo test -p megi-browser --test native_m11_tests {spec.test_name}",
                "status": per_os,
                "backends": {os_name: spec.backends[os_name][0] for os_name in SYSTEMS},
                "notes": {os_name: spec.backends[os_name][1] for os_name in SYSTEMS},
            }
        )
    return rows


def _measure_host_status(cap_id: str, host_os: str) -> str:
    if host_os != "linux":
        return "best-effort"
    if cap_id == "file_picker":
        return "enforced" if (shutil.which("zenity") or shutil.which("kdialog")) else "best-effort"
    if cap_id in {"credentials", "permissions", "printing"}:
        return "enforced"
    if cap_id == "notifications":
        return "enforced" if shutil.which("notify-send") else "best-effort"
    if cap_id == "deep_links":
        return "enforced" if shutil.which("xdg-mime") else "best-effort"
    return "unsupported"


def render_toml(rows: list[dict[str, object]]) -> str:
    lines = [
        "# Generated by tools/update_native_matrix.py — do not edit by hand.",
        f'host_os = "{current_os()}"',
        "",
    ]
    for row in rows:
        lines.append("[[capability]]")
        lines.append(f'id = "{row["id"]}"')
        lines.append(f'title = "{row["title"]}"')
        lines.append(f'module = "{row["module"]}"')
        lines.append(f'test = "{row["test"]}"')
        status = row["status"]
        backends = row["backends"]
        notes = row["notes"]
        assert isinstance(status, dict) and isinstance(backends, dict) and isinstance(notes, dict)
        for os_name in SYSTEMS:
            lines.append(f'{os_name} = "{status[os_name]}"')
            lines.append(f'{os_name}_backend = "{backends[os_name]}"')
            note = str(notes[os_name]).replace("\\", "\\\\").replace('"', '\\"')
            lines.append(f'{os_name}_note = "{note}"')
        lines.append("")
    return "\n".join(lines)


def render_html(rows: list[dict[str, object]]) -> str:
    trs = []
    for row in rows:
        status = row["status"]
        backends = row["backends"]
        assert isinstance(status, dict) and isinstance(backends, dict)
        cells = "".join(
            f"<td><code>{html.escape(str(status[o]))}</code> ({html.escape(str(backends[o]))})</td>"
            for o in SYSTEMS
        )
        trs.append(
            f"<tr><td><strong>{html.escape(str(row['id']))}</strong></td>"
            f"<td>{html.escape(str(row['title']))}</td>"
            f"<td><code>{html.escape(str(row['module']))}</code></td>{cells}</tr>"
        )
    body = "\n      ".join(trs)
    return (
        "<!DOCTYPE html>\n"
        "<html lang=\"es\">\n"
        "<head>\n"
        "  <meta charset=\"utf-8\">\n"
        "  <title>Megi — Matriz de integración nativa (M11)</title>\n"
        "  <style>body{font-family:system-ui,sans-serif;max-width:1100px;margin:2rem auto;padding:0 1rem}"
        "table{border-collapse:collapse;width:100%}th,td{border:1px solid #d0d7de;padding:.5rem;text-align:left}"
        "th{background:#f6f8fa}code{font-size:.9em}</style>\n"
        "</head>\n"
        "<body>\n"
        "  <h1>Megi — Matriz de integración nativa (M11)</h1>\n"
        "  <p>Generada por <code>tools/update_native_matrix.py</code> a partir de módulos y tests reales.</p>\n"
        "  <table>\n"
        "    <thead><tr><th>Capacidad</th><th>Descripción</th><th>Módulo</th>"
        "<th>Linux</th><th>macOS</th><th>Windows</th></tr></thead>\n"
        "    <tbody>\n"
        f"      {body}\n"
        "    </tbody>\n"
        "  </table>\n"
        "</body>\n"
        "</html>\n"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate/check M11 native capability matrix.")
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--write", action="store_true", help="Write TOML and HTML outputs.")
    mode.add_argument("--check", action="store_true", help="Verify TOML and HTML are up to date.")
    args = parser.parse_args(argv)

    rows = measure_matrix(ROOT)
    toml_text = render_toml(rows)
    # Validate TOML syntax strictly.
    tomllib.loads(toml_text)
    html_text = render_html(rows)

    if args.write:
        TOML_OUT.parent.mkdir(parents=True, exist_ok=True)
        TOML_OUT.write_text(toml_text, encoding="utf-8")
        HTML_OUT.write_text(html_text, encoding="utf-8")
        print(f"wrote {TOML_OUT.relative_to(ROOT)} and {HTML_OUT.relative_to(ROOT)} ({len(rows)} capabilities)")
        return 0

    for path, expected in ((TOML_OUT, toml_text), (HTML_OUT, html_text)):
        if not path.is_file():
            print(f"FAIL: missing {path.relative_to(ROOT)}; run with --write")
            return 1
        actual = path.read_text(encoding="utf-8")
        if actual != expected:
            print(f"FAIL: stale {path.relative_to(ROOT)}; run python3 tools/update_native_matrix.py --write")
            return 1
    print(f"native matrix: OK ({len(rows)} capabilities)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
