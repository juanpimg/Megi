#!/usr/bin/env python3
"""Unit tests for tools/check_real_site_snapshots.py (Python only)."""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("check_real_site_snapshots.py")
_spec = importlib.util.spec_from_file_location("check_real_site_snapshots", MODULE_PATH)
checker = importlib.util.module_from_spec(_spec)
sys.modules["check_real_site_snapshots"] = checker
_spec.loader.exec_module(checker)


class ValidateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.fixtures = Path(self.tmp.name)
        (self.fixtures / "example.html").write_text("<p>ok</p>", encoding="utf-8")

    def test_existing_snapshot_passes(self) -> None:
        self.assertEqual(
            checker.validate({"site": [{"id": "example", "snapshot": "example.html"}]}, self.fixtures),
            [],
        )

    def test_site_without_snapshot_is_live_only(self) -> None:
        # Live-only sites have no vendored file: they must not be reported missing.
        self.assertEqual(
            checker.validate({"site": [{"id": "example"}]}, self.fixtures), []
        )

    def test_counts_split_declared_and_live_only(self) -> None:
        manifest = {"site": [{"id": "a", "snapshot": "a.html"}, {"id": "b"}, {"id": "c"}]}
        self.assertEqual(checker.counts(manifest), (1, 2))

    def test_live_only_site_does_not_mask_a_missing_snapshot(self) -> None:
        problems = checker.validate(
            {"site": [{"id": "example"}, {"id": "gone", "snapshot": "gone.html"}]},
            self.fixtures,
        )
        self.assertEqual(
            problems,
            [f"gone: missing snapshot {(self.fixtures / 'gone.html').as_posix()}"],
        )

    def test_missing_snapshot_is_reported(self) -> None:
        problems = checker.validate(
            {"site": [{"id": "rust", "snapshot": "rust.html"}]}, self.fixtures
        )
        self.assertEqual(
            problems,
            [f"rust: missing snapshot {(self.fixtures / 'rust.html').as_posix()}"],
        )

    def test_empty_snapshot_is_reported(self) -> None:
        (self.fixtures / "empty.html").write_text("", encoding="utf-8")
        problems = checker.validate(
            {"site": [{"id": "x", "snapshot": "empty.html"}]}, self.fixtures
        )
        self.assertEqual(
            problems,
            [f"x: empty snapshot {(self.fixtures / 'empty.html').as_posix()}"],
        )

    def test_empty_snapshot_name_is_reported(self) -> None:
        problems = checker.validate({"site": [{"id": "x", "snapshot": ""}]}, self.fixtures)
        self.assertEqual(problems, ["x: empty snapshot name"])

    def test_manifest_without_sites_is_reported(self) -> None:
        self.assertEqual(checker.validate({}, self.fixtures), ["manifest has no [[site]] entries"])


class CliTests(unittest.TestCase):
    def test_cli_accepts_the_real_manifest(self) -> None:
        result = subprocess.run([sys.executable, str(MODULE_PATH)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        # Counts come from the manifest so the test survives growing the list to 100 sites.
        manifest = tomllib.loads(
            (Path(__file__).resolve().parent.parent / "docs/status/real_sites.toml").read_text(
                encoding="utf-8"
            )
        )
        declared, live_only = checker.counts(manifest)
        self.assertIn(
            f"real-site snapshots OK ({declared} snapshots, {live_only} live-only)",
            result.stdout,
        )

    def test_cli_reports_a_missing_fixture_directory(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--fixtures", tmp],
                capture_output=True,
                text=True,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn("SNAPSHOT:", result.stderr)


if __name__ == "__main__":
    unittest.main()
