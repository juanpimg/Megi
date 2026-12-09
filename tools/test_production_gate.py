#!/usr/bin/env python3
"""Unit and contract tests for tools/production_gate.py (M9#4 & M9 production bar)."""
from __future__ import annotations

import json
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

TOOLS_DIR = Path(__file__).resolve().parent
REPO_ROOT = TOOLS_DIR.parent
if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from tools import production_gate  # noqa: E402
from tools import test262_gate, wpt_gate  # noqa: E402


def _write_json(path: Path, data: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def _write_clean_suite(
    report_path: Path,
    baseline_path: Path,
    allowlist_path: Path,
    epoch: dict[str, str],
    test_name: str,
    schema: str | None = None,
) -> None:
    key = wpt_gate.canonical_key(test_name, "case-1")
    report: dict[str, object] = {
        "epoch": epoch,
        # Only the Test262 schema tracks feature skips; WPT derives no skip count.
        "counts": {
            "pass": 1,
            "fail": 0,
            "timeout": 0,
            "notrun": 0,
            **({"skip": 0} if schema is not None else {}),
            "error": 0,
        },
        "total": 1,
        "results": [
            {"key": key, "test": test_name, "subtest": "case-1", "status": "PASS"}
        ],
    }
    if schema is not None:
        report["schema"] = schema
    _write_json(report_path, report)
    _write_json(
        baseline_path,
        {"epoch": epoch, "passed": 1, "total": 1, "allowlist": []},
    )
    allowlist_path.parent.mkdir(parents=True, exist_ok=True)
    allowlist_path.write_text("# clean allowlist\n", encoding="utf-8")


def _build_all_green_repo(root: Path) -> None:
    _write_clean_suite(
        root / "docs/status/wpt.json",
        root / "tests/wpt/baseline.json",
        root / "tests/wpt/allowlist.toml",
        {"wpt_revision": "abc", "manifest_sha256": "111"},
        "dom/slot.html",
    )
    _write_clean_suite(
        root / "docs/status/test262.json",
        root / "tests/test262/baseline.json",
        root / "tests/test262/allowlist.toml",
        {"manifest_sha256": "222", "scope": "subset"},
        "language/expressions/addition.js",
        schema=test262_gate.SCHEMA,
    )
    sites = [
        {"id": f"s{i}", "result": "PASS", "warnings": [], "console_errors": 0}
        for i in range(100)
    ]
    _write_json(root / "docs/status/real-sites.json", {"results": sites})

    matrix_text = "\n".join(
        [
            'schema = 1',
            '[os.linux]',
            'status = "pass"',
            'slot_count = 12',
            '[os.macos]',
            'status = "pass"',
            'slot_count = 12',
            '[os.windows]',
            'status = "pass"',
            'slot_count = 12',
            '',
        ]
    )
    neg = root / "docs/audit/negative-matrix.toml"
    neg.parent.mkdir(parents=True, exist_ok=True)
    neg.write_text(matrix_text, encoding="utf-8")

    fuzz_dir = root / "fuzz/fuzz_targets"
    fuzz_dir.mkdir(parents=True, exist_ok=True)
    for i in range(31):
        (fuzz_dir / f"target_{i}.rs").write_text("// stub\n", encoding="utf-8")

    _write_json(root / "docs/status/bench-baseline.json", {"suites": {}})
    prog = root / "docs/status/progress.toml"
    prog.parent.mkdir(parents=True, exist_ok=True)
    prog.write_text(
        '\n'.join(
            [
                '[[phase]]',
                'id = "M6"',
                'items = ["ok"]',
                'pending = []',
                '[[phase]]',
                'id = "M7"',
                'items = ["ok"]',
                'pending = []',
                '[[phase]]',
                'id = "M8"',
                'items = ["ok"]',
                'pending = []',
                '[[phase]]',
                'id = "M9"',
                'items = ["Audit OK", "Bus factor >= 3"]',
                'pending = []',
                '',
            ]
        ),
        encoding="utf-8",
    )

    wf = root / ".github/workflows/release.yml"
    wf.parent.mkdir(parents=True, exist_ok=True)
    wf.write_text(
        "targets: x86_64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc\n"
        "run: cosign sign-blob\n",
        encoding="utf-8",
    )
    ext = root / "docs/audit/external/report.md"
    ext.parent.mkdir(parents=True, exist_ok=True)
    ext.write_text("# Audit\n", encoding="utf-8")
    gov = root / "docs/GOVERNANCE.md"
    gov.parent.mkdir(parents=True, exist_ok=True)
    gov.write_text("# Governance\n", encoding="utf-8")


class ProductionGateTests(unittest.TestCase):
    def test_strict_gate_fails_on_partial_bars_and_lists_missing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_all_green_repo(root)
            # Break real-sites (< 100) and remove Windows sandbox support.
            _write_json(
                root / "docs/status/real-sites.json",
                {"results": [{"id": "s0", "result": "PASS", "warnings": []}]},
            )
            (root / "docs/audit/external/report.md").unlink()

            report = production_gate.evaluate(root)
            self.assertFalse(report["overall_ready"])
            self.assertIn("real_sites_100", report["missing_bars"])
            self.assertIn("external_audit_and_bus_factor", report["missing_bars"])
            self.assertNotIn("wpt_allowlist_zero", report["missing_bars"])
            self.assertEqual(
                production_gate.main(["--root", str(root), "--strict"]), 1
            )

        # The real repo must stay honest about whichever bars are still short: read the
        # report and assert it agrees with the state it measured, instead of pinning the
        # bars that happened to be missing when this test was written.
        real_report = production_gate.evaluate(REPO_ROOT)
        known = {entry["name"] for entry in real_report["bars"]}
        for bar in real_report["missing_bars"]:
            self.assertIn(bar, known, f"{bar} is not a known bar")
        self.assertEqual(
            real_report["overall_ready"], not real_report["missing_bars"]
        )
        expected = 0 if real_report["overall_ready"] else 1
        self.assertEqual(
            production_gate.main(["--root", str(REPO_ROOT), "--strict"]), expected
        )

    def test_offline_snapshot_sites_do_not_satisfy_the_production_bar(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_all_green_repo(root)
            # 100 clean results, but from the offline snapshot run.
            _write_json(
                root / "docs/status/real-sites.json",
                {
                    "mode": "snapshot",
                    "results": [
                        {"id": f"s{i}", "result": "PASS", "warnings": []}
                        for i in range(100)
                    ],
                },
            )
            report = production_gate.evaluate(root)
            self.assertIn("real_sites_100", report["missing_bars"])

    def test_strict_gate_passes_only_when_all_ten_bars_are_green(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_all_green_repo(root)
            report = production_gate.evaluate(root)
            self.assertTrue(report["overall_ready"])
            self.assertEqual(report["missing_bars"], [])
            self.assertEqual(len(report["bars"]), 10)
            self.assertEqual(
                production_gate.main(["--root", str(root), "--strict"]), 0
            )

    def test_allowlists_zero_fails_when_allowlist_non_empty(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_all_green_repo(root)
            (root / "tests/wpt/allowlist.toml").write_text(
                '[[allow]]\nkey = "k"\ntest = "t"\nsubtest = "s"\n'
                'reason = "r"\nissue = "#1"\nspec = "s"\n',
                encoding="utf-8",
            )
            self.assertEqual(
                production_gate.main(["--root", str(root), "--check-allowlists"]), 1
            )

    def test_allowlists_zero_passes_on_real_repo(self) -> None:
        self.assertEqual(
            production_gate.main(["--root", str(REPO_ROOT), "--check-allowlists"]), 0
        )

    def test_dashboard_freshness_check_detects_staleness(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _build_all_green_repo(root)
            self.assertEqual(
                production_gate.main(["--root", str(root), "--write-dashboard"]), 0
            )
            self.assertEqual(
                production_gate.main(["--root", str(root), "--check-dashboard"]), 0
            )
            dash = root / "docs/status/production.html"
            dash.write_text("<html>stale</html>\n", encoding="utf-8")
            self.assertEqual(
                production_gate.main(["--root", str(root), "--check-dashboard"]), 1
            )


if __name__ == "__main__":
    unittest.main()
