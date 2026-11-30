#!/usr/bin/env python3
"""Unit tests for tools/whatwg_spec.py (Python only, needs lxml)."""
from __future__ import annotations

import hashlib
import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

MODULE_PATH = Path(__file__).with_name("whatwg_spec.py")
_spec = importlib.util.spec_from_file_location("whatwg_spec", MODULE_PATH)
spec_tool = importlib.util.module_from_spec(_spec)
sys.modules["whatwg_spec"] = spec_tool
_spec.loader.exec_module(spec_tool)

HTML = """<!doctype html><html><body>
<h2 id='sec-one'><span class='secno'>1.</span> One &sect;</h2>
<p>Body text.</p>
<h3 id='sec-two'>Two &sect;</h3>
<p>More.</p>
</body></html>
"""


class FakeResponse:
    """Minimal urlopen response streaming ``data`` in chunks."""

    status = 200

    def __init__(self, data: bytes) -> None:
        self.data = data
        self.offset = 0

    def __enter__(self) -> "FakeResponse":
        return self

    def __exit__(self, *_args: object) -> bool:
        return False

    def read(self, size: int = -1) -> bytes:
        chunk = self.data[self.offset : self.offset + size]
        self.offset += len(chunk)
        return chunk


class ImportAndCacheTests(unittest.TestCase):
    def _cache_dir(self) -> Path:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        original = spec_tool.CACHE_DIR
        spec_tool.CACHE_DIR = Path(tmp.name)
        self.addCleanup(lambda: setattr(spec_tool, "CACHE_DIR", original))
        return spec_tool.CACHE_DIR

    def test_import_and_help_work_without_lxml(self) -> None:
        # #2454: lxml is only needed by the HTML extraction subcommands.
        script = (
            "import importlib.util, sys\n"
            "sys.modules['lxml'] = None\n"
            "spec = importlib.util.spec_from_file_location('whatwg_spec', sys.argv[1])\n"
            "mod = importlib.util.module_from_spec(spec)\n"
            "sys.modules['whatwg_spec'] = mod\n"
            "spec.loader.exec_module(mod)\n"
            "assert mod.build_parser() is not None\n"
        )
        result = subprocess.run(
            [sys.executable, "-c", script, str(MODULE_PATH)], capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_corrupt_cache_with_matching_size_is_redownloaded(self) -> None:
        cache = self._cache_dir()
        good = b"<html>" + b"x" * 94
        target = cache / "parsing.html"
        sidecar = cache / "parsing.html.sha256"
        target.write_bytes(good)
        sidecar.write_text(hashlib.sha256(good).hexdigest() + "\n", encoding="utf-8")
        target.write_bytes(b"y" * len(good))  # same size, different bytes
        with mock.patch.object(
            spec_tool.urllib.request, "urlopen", return_value=FakeResponse(good)
        ) as urlopen:
            path = spec_tool.ensure_cached("parsing.html")
        self.assertTrue(urlopen.called, "a hash mismatch must trigger a re-download")
        self.assertEqual(path.read_bytes(), good)
        self.assertEqual(sidecar.read_text().strip(), hashlib.sha256(good).hexdigest())

    def test_valid_hash_cache_hit_skips_network(self) -> None:
        cache = self._cache_dir()
        good = b"<html>payload</html>"
        target = cache / "parsing.html"
        target.write_bytes(good)
        (cache / "parsing.html.sha256").write_text(
            hashlib.sha256(good).hexdigest(), encoding="utf-8"
        )
        with mock.patch.object(
            spec_tool.urllib.request, "urlopen", return_value=FakeResponse(good)
        ) as urlopen:
            path = spec_tool.ensure_cached("parsing.html")
        self.assertFalse(urlopen.called)
        self.assertEqual(path, target)

    def test_cache_without_hash_sidecar_is_redownloaded(self) -> None:
        cache = self._cache_dir()
        good = b"<html>payload</html>"
        (cache / "parsing.html").write_bytes(good)
        with mock.patch.object(
            spec_tool.urllib.request, "urlopen", return_value=FakeResponse(good)
        ) as urlopen:
            spec_tool.ensure_cached("parsing.html")
        self.assertTrue(urlopen.called)
        self.assertTrue((cache / "parsing.html.sha256").is_file())


class ParseHeadingsTests(unittest.TestCase):
    def test_extracts_section_number_id_and_title(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "spec.html"
            path.write_text(HTML, encoding="utf-8")
            headings = spec_tool.parse_headings(path)
        self.assertEqual(len(headings), 2)
        self.assertEqual(headings[0][0], "1.")
        self.assertEqual(headings[0][1], "sec-one")
        self.assertEqual(headings[0][2], "One §")
        self.assertEqual(headings[1][1], "sec-two")
        self.assertEqual(headings[1][2], "Two §")

    def test_extract_section_text_joins_paragraphs(self) -> None:
        from lxml import html

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "spec.html"
            path.write_text(HTML, encoding="utf-8")
            heading = spec_tool.parse_headings(path)[0][3]
        text = spec_tool.extract_section_text(heading)
        self.assertIn("# 1. One § (#sec-one)", text)
        self.assertIn("Body text.", text)
        # A deeper heading belongs to this section; a same-level one would stop it.
        self.assertIn("Two §", text)

    def test_parser_is_available(self) -> None:
        self.assertIsNotNone(spec_tool.build_parser())


if __name__ == "__main__":
    unittest.main()
