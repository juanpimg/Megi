#!/usr/bin/env python3
"""Tests for the vendored Test262 tree pin (tools/test262_pin.py)."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from tools import test262_pin


class Test262PinTests(unittest.TestCase):
    def test_digest_changes_with_file_content(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp) / "tree"
            (tree / "a").mkdir(parents=True)
            (tree / "a/x.js").write_text("1;", encoding="utf-8")
            first, count = test262_pin.tree_digest(tree)
            self.assertEqual(count, 1)
            (tree / "a/x.js").write_text("2;", encoding="utf-8")
            second, _ = test262_pin.tree_digest(tree)
        self.assertNotEqual(first, second)

    def test_check_rejects_a_stale_digest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tree = root / "tree"
            tree.mkdir()
            (tree / "case.js").write_text("1;", encoding="utf-8")
            manifest = root / "MANIFEST.json"
            manifest.write_text(
                json.dumps(
                    {
                        "schema": test262_pin.SCHEMA,
                        "revision": "b0f0d09",
                        "tree_sha256": "0" * 64,
                        "files": 1,
                    }
                ),
                encoding="utf-8",
            )
            with self.assertRaises(ValueError) as caught:
                test262_pin.check(manifest, tree)
        self.assertIn("tree_sha256 mismatch", str(caught.exception))

    def test_write_refreshes_the_digest(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tree = root / "tree"
            tree.mkdir()
            (tree / "case.js").write_text("1;", encoding="utf-8")
            manifest = root / "MANIFEST.json"
            written = test262_pin.write(manifest, tree, "b0f0d09")
            checked = test262_pin.check(manifest, tree)
        self.assertEqual(written, checked)
        self.assertEqual(written["files"], 1)
        self.assertEqual(written["revision"], "b0f0d09")


if __name__ == "__main__":
    unittest.main()
