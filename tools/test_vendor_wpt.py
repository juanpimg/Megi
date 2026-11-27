#!/usr/bin/env python3
"""Tests for the SHA-pinned WPT vendor manifest (plan Task 1)."""

from __future__ import annotations

import json
import subprocess
import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

from tools import vendor_wpt

ROOT = Path(__file__).resolve().parent.parent
FIXTURES = (
    "css/css-syntax/declarations-trim-whitespace.html",
    "css/css-syntax/input-preprocessing.html",
    "css/css-syntax/anb-parsing.html",
)
COUNTS = (9, 13, 8)
PIN = "ab2ef95d3a7c512a6e7321688c80e428086af426"


def manifest_bytes(wpt_dir: Path) -> list[dict]:
    entries = []
    for relative, count in zip(FIXTURES, COUNTS):
        data = (wpt_dir / relative).read_bytes()
        entries.append(
            {
                "path": relative,
                "sha256": vendor_wpt.sha256_bytes(data),
                "bytes": len(data),
                "license": "BSD-3-Clause",
                "kind": "testharness",
                "skip_reason": "",
                "dir": relative.rsplit("/", 1)[0],
                "subtest_count_expected": count,
            }
        )
    readme = (wpt_dir / "css/css-syntax/README.md").read_bytes()
    entries.append(
        {
            "path": "css/css-syntax/README.md",
            "sha256": vendor_wpt.sha256_bytes(readme),
            "bytes": len(readme),
            "license": "BSD-3-Clause",
            "kind": "skip",
            "skip_reason": "documentation (not a WPT fixture)",
            "dir": "css/css-syntax",
            "subtest_count_expected": 0,
        }
    )
    return entries


class VendorWptTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.wpt = self.root / "tests" / "wpt"
        self.wpt.mkdir(parents=True)
        for relative in FIXTURES:
            target = self.wpt / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes((ROOT / "tests" / "wpt" / relative).read_bytes())
        (self.wpt / "css/css-syntax/README.md").write_text("fixture README\n", encoding="utf-8")
        self.write({"revision": PIN, "source": "web-platform-tests/wpt", "phase": 1}, manifest_bytes(self.wpt))

    def write(self, revision: dict, entries: list[dict]) -> None:
        (self.wpt / "WPT-REVISION.json").write_text(json.dumps(revision, indent=2) + "\n", encoding="utf-8")
        (self.wpt / "MANIFEST.json").write_text(json.dumps(entries, indent=2) + "\n", encoding="utf-8")

    def test_valid_manifest_is_clean(self) -> None:
        self.assertEqual(vendor_wpt.check_manifest(self.root), [])

    def test_non_integer_phase_is_reported_with_clean_error(self) -> None:
        """A malformed `phase` (e.g. `[]`) must not crash the offline checker."""
        self.write(
            {"revision": PIN, "source": "web-platform-tests/wpt", "phase": []},
            manifest_bytes(self.wpt),
        )
        self.assertEqual(
            vendor_wpt.check_manifest(self.root),
            ["WPT-REVISION.json: phase must be one of [1, 2, 3], got []"],
        )

    def test_markdown_testharness_entry_is_reported(self) -> None:
        """#2433: prose must not be classified as an executable WPT fixture."""
        entries = manifest_bytes(self.wpt)
        entries[-1]["kind"] = "testharness"
        entries[-1]["skip_reason"] = ""
        self.write({"revision": PIN, "source": "web-platform-tests/wpt", "phase": 1}, entries)
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(
            any("requires a test file extension" in error for error in errors), errors
        )

    def test_testharness_without_subtests_is_reported(self) -> None:
        """#2434: an adopted fixture with zero subtests must be recorded as skip."""
        entries = manifest_bytes(self.wpt)
        entries[0]["subtest_count_expected"] = 0
        self.write({"revision": PIN, "source": "web-platform-tests/wpt", "phase": 1}, entries)
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(
            any("at least one expected subtest" in error for error in errors), errors
        )

    def test_vendor_classifies_readme_as_documentation(self) -> None:
        """#2433: README.md is skipped before the testharness default is applied."""
        source = self.root / "wpt-readme-source"
        source.mkdir()
        (source / "LICENSE").write_text("BSD 3-Clause\n", encoding="utf-8")
        fixture = source / "css/css-syntax/anb-parsing.html"
        fixture.parent.mkdir(parents=True)
        fixture.write_bytes(b"<title>anb</title>\n")
        (source / "css/css-syntax/README.md").write_text("prose\n", encoding="utf-8")
        # `vendor()` rewrites the whole manifest, so remove the other setUp fixtures
        # that this synthetic source does not provide.
        for relative in FIXTURES[:2]:
            (self.wpt / relative).unlink()
        # The pinned upstream commit is not present in this synthetic checkout;
        # only the rev-parse probe is stubbed, the vendor logic itself is real.
        with mock.patch.object(
            vendor_wpt.subprocess, "run",
            return_value=subprocess.CompletedProcess([], 0),
        ):
            vendor_wpt.vendor(source, PIN, ["css/css-syntax"], self.root)
        entries = {entry["path"]: entry for entry in vendor_wpt.load_manifest(self.root)}
        self.assertEqual(entries["css/css-syntax/README.md"]["kind"], "skip")
        self.assertEqual(
            entries["css/css-syntax/README.md"]["skip_reason"],
            "documentation (not a WPT fixture)",
        )
        self.assertEqual(entries["css/css-syntax/anb-parsing.html"]["kind"], "testharness")

    def test_undeclared_file_is_reported_with_path(self) -> None:
        extra = self.wpt / "css/css-syntax/extra.html"
        extra.write_bytes(b"<html></html>\n")
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any("css/css-syntax/extra.html" in error for error in errors), errors)

    def test_symlink_under_wpt_tree_is_rejected(self) -> None:
        """A link to an out-of-tree file must never be accepted as a vendored fixture (#2452)."""
        outside = self.root / "outside.html"
        outside.write_bytes(b"<html>outside</html>\n")
        link = self.wpt / "css/css-syntax/linked.html"
        link.symlink_to(outside)
        paths = [str(path) for path in vendor_wpt.declared_files(self.root)]
        self.assertNotIn("css/css-syntax/linked.html", paths, paths)
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any("symlink" in error and "linked.html" in error for error in errors), errors)

    def test_declared_fixture_replaced_by_symlink_is_rejected(self) -> None:
        relative = FIXTURES[0]
        outside = self.root / "outside.html"
        outside.write_bytes((self.wpt / relative).read_bytes())
        (self.wpt / relative).unlink()
        (self.wpt / relative).symlink_to(outside)
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any("symlink" in error and relative in error for error in errors), errors)

    def test_sha_mismatch_is_reported(self) -> None:
        target = self.wpt / FIXTURES[0]
        target.write_bytes(target.read_bytes() + b"<!-- drift -->\n")
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any("sha256" in error for error in errors), errors)

    def test_unknown_license_is_reported(self) -> None:
        entries = manifest_bytes(self.wpt)
        entries[0]["license"] = "Proprietary"
        self.write({"revision": PIN, "source": "web-platform-tests/wpt", "phase": 1}, entries)
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any("license" in error for error in errors), errors)

    def test_missing_declared_file_is_reported(self) -> None:
        (self.wpt / FIXTURES[1]).unlink()
        errors = vendor_wpt.check_manifest(self.root)
        self.assertTrue(any(FIXTURES[1] in error for error in errors), errors)

    def test_repository_manifest_is_byte_identical(self) -> None:
        self.assertEqual(vendor_wpt.check_manifest(ROOT), [])
        revision = vendor_wpt.load_revision(ROOT)
        self.assertEqual(revision["revision"], PIN)

    def test_repository_adopts_at_least_100_executable_subtests(self) -> None:
        """M4 floor: the manifest is the denominator; 100+ cases must be really executed."""
        adopted = sum(entry["subtest_count_expected"] for entry in vendor_wpt.load_manifest(ROOT))
        self.assertGreaterEqual(
            adopted,
            100,
            f"manifest adopts only {adopted} subtests; the M4 floor is 100",
        )

    def test_repository_adopted_fixtures_all_execute_subtests(self) -> None:
        """#2434: no testharness entry may inflate the adopted denominator with 0 tests."""
        zero = [
            entry["path"] for entry in vendor_wpt.load_manifest(ROOT)
            if entry["kind"] == "testharness" and entry["subtest_count_expected"] == 0
        ]
        self.assertEqual(zero, [])

    def test_repository_debt_dirs_declare_milestones_and_followups(self) -> None:
        """#2432: whole excluded directories carry an issue and a rebaseline milestone."""
        self.assertEqual(
            set(vendor_wpt.NOT_ADOPTED_DIRS), set(vendor_wpt.NOT_ADOPTED_DEBT)
        )
        manifest = vendor_wpt.load_manifest(ROOT)
        per_dir = Counter(
            entry["dir"] for entry in manifest
            if entry["kind"] == "skip" and entry["dir"] in vendor_wpt.NOT_ADOPTED_DEBT
        )
        for directory, (milestone, issues) in vendor_wpt.NOT_ADOPTED_DEBT.items():
            self.assertIn(milestone, {"M2", "M4"})
            self.assertTrue(issues.startswith("#"))
            self.assertIn(issues, vendor_wpt.NOT_ADOPTED_DIRS[directory])
            self.assertGreater(per_dir[directory], 0)

    def test_import_files_records_canvas_subset_without_dropping_existing_entries(self) -> None:
        """M6#3: explicit files can be adopted without revendoring whole directories."""
        source = self.root / "wpt-source"
        source.mkdir()
        (source / "LICENSE").write_text("BSD 3-Clause\n", encoding="utf-8")
        canvas_path = "2dcontext/drawing-rectangles-to-the-canvas/2d.fillRect.basic.html"
        fixture = source / canvas_path
        fixture.parent.mkdir(parents=True)
        fixture.write_bytes(b"<title>canvas</title>\n")
        subprocess.run(["git", "init", "-q", str(source)], check=True)
        subprocess.run(["git", "-C", str(source), "add", "."], check=True)
        subprocess.run(
            ["git", "-C", str(source), "-c", "user.email=test@example.invalid",
             "-c", "user.name=Test", "commit", "-qm", "fixture"],
            check=True,
        )
        subprocess_run = vendor_wpt.import_files(
            source, PIN, [canvas_path], self.root, verify_commit=False,
        )
        self.assertEqual(subprocess_run, [])
        entries = vendor_wpt.load_manifest(self.root)
        new = [entry for entry in entries if entry["path"].endswith("2d.fillRect.basic.html")]
        self.assertEqual(len(new), 1)
        self.assertEqual(new[0]["kind"], "testharness")
        self.assertEqual(new[0]["subtest_count_expected"], 1)
        self.assertEqual((self.wpt / canvas_path).read_bytes(), fixture.read_bytes())
        self.assertEqual(vendor_wpt.check_manifest(self.root), [])

    def _git_source(self, name: str, files: dict[str, bytes]) -> Path:
        source = self.root / name
        source.mkdir()
        (source / "LICENSE").write_text("BSD 3-Clause\n", encoding="utf-8")
        for relative, data in files.items():
            target = source / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(data)
        subprocess.run(["git", "init", "-q", str(source)], check=True)
        subprocess.run(["git", "-C", str(source), "add", "."], check=True)
        subprocess.run(
            ["git", "-C", str(source), "-c", "user.email=test@example.invalid",
             "-c", "user.name=Test", "commit", "-qm", "fixtures"],
            check=True,
        )
        return source

    def test_import_refuses_fixture_without_a_declared_subtest_count(self) -> None:
        """An unmapped webgl file must not inherit an invented count of 1 (#2452)."""
        relative = "webgl/not-in-the-count-map.html"
        source = self._git_source("wpt-source-unmapped", {relative: b"<title>unmapped</title>\n"})
        with self.assertRaises(ValueError) as caught:
            vendor_wpt.import_files(source, PIN, [relative], self.root, verify_commit=False)
        message = str(caught.exception)
        self.assertIn("subtest_count_expected", message)
        self.assertIn(relative, message)
        self.assertFalse((self.wpt / relative).exists())

    def test_import_refuses_symlink_source(self) -> None:
        source = self._git_source("wpt-source-linked", {"webgl/bufferSubData.html": b"real\n"})
        outside = self.root / "outside.html"
        outside.write_bytes(b"<title>outside</title>\n")
        link = source / "webgl/linked.html"
        link.symlink_to(outside)
        with self.assertRaises(ValueError) as caught:
            vendor_wpt.import_files(
                source, PIN, ["webgl/linked.html"], self.root, verify_commit=False,
            )
        self.assertIn("symlink", str(caught.exception))

    def test_import_refuses_symlink_target(self) -> None:
        source = self._git_source("wpt-source-target", {"webgl/bufferSubData.html": b"real\n"})
        outside = self.root / "outside.html"
        outside.write_bytes(b"<title>outside</title>\n")
        target = self.wpt / "webgl/bufferSubData.html"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.symlink_to(outside)
        with self.assertRaises(ValueError) as caught:
            vendor_wpt.import_files(
                source, PIN, ["webgl/bufferSubData.html"], self.root, verify_commit=False,
            )
        self.assertIn("symlink", str(caught.exception))
        self.assertEqual(outside.read_bytes(), b"<title>outside</title>\n")

    def test_import_files_records_webgl_fixture_and_support(self) -> None:
        """M6#4: the WebGL conformance case and its helper are adopted verbatim."""
        source = self.root / "wpt-source-webgl"
        source.mkdir()
        (source / "LICENSE").write_text("BSD 3-Clause\n", encoding="utf-8")
        fixture = source / "webgl/bufferSubData.html"
        fixture.parent.mkdir(parents=True)
        fixture.write_bytes(b"<title>bufferSubData</title>\n")
        helper = source / "webgl/common.js"
        helper.write_bytes(b"function getGl() {}\n")
        subprocess.run(["git", "init", "-q", str(source)], check=True)
        subprocess.run(["git", "-C", str(source), "add", "."], check=True)
        subprocess.run(
            ["git", "-C", str(source), "-c", "user.email=test@example.invalid",
             "-c", "user.name=Test", "commit", "-qm", "webgl fixture"],
            check=True,
        )
        errors = vendor_wpt.import_files(
            source,
            PIN,
            ["webgl/bufferSubData.html", "webgl/common.js"],
            self.root,
            verify_commit=False,
        )
        self.assertEqual(errors, [])
        entries = {entry["path"]: entry for entry in vendor_wpt.load_manifest(self.root)}
        self.assertEqual(entries["webgl/bufferSubData.html"]["kind"], "testharness")
        self.assertEqual(entries["webgl/bufferSubData.html"]["subtest_count_expected"], 1)
        self.assertEqual(entries["webgl/common.js"]["kind"], "support")
        self.assertEqual(vendor_wpt.check_manifest(self.root), [])


if __name__ == "__main__":
    unittest.main()
