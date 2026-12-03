#!/usr/bin/env python3
"""Unit tests for tools/live_parity.py (Python only, no browser, no cargo)."""
from __future__ import annotations

import importlib.util
import sys
import tempfile
import unittest
from pathlib import Path

from PIL import Image

MODULE_PATH = Path(__file__).with_name("live_parity.py")
_spec = importlib.util.spec_from_file_location("live_parity", MODULE_PATH)
live_parity = importlib.util.module_from_spec(_spec)
sys.modules["live_parity"] = live_parity
_spec.loader.exec_module(live_parity)


def solid(path: Path, color: tuple[int, int, int]) -> None:
    Image.new("RGB", (live_parity.WIDTH, live_parity.HEIGHT), color).save(path)


class TileHeatTests(unittest.TestCase):
    def test_identical_captures_have_zero_heat(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            solid(root / "a.png", (255, 255, 255))
            solid(root / "b.png", (255, 255, 255))
            tiles = live_parity.tile_heat(root / "a.png", root / "b.png")
            self.assertEqual(len(tiles), live_parity.TILE_COLUMNS * live_parity.TILE_ROWS)
            self.assertEqual({tile["mean_abs_diff"] for tile in tiles}, {0.0})

    def test_heat_localises_the_changed_region(self) -> None:
        """A painted rectangle must be reported inside the tile that covers it."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            solid(root / "a.png", (255, 255, 255))
            changed = Image.new("RGB", (live_parity.WIDTH, live_parity.HEIGHT), (255, 255, 255))
            changed.paste((0, 0, 0), (0, 0, 128, 128))
            changed.save(root / "b.png")
            tiles = live_parity.tile_heat(root / "a.png", root / "b.png")
            worst = tiles[0]
            self.assertEqual((worst["x"], worst["y"]), (0, 0))
            self.assertAlmostEqual(worst["mean_abs_diff"], 255.0, places=3)
            self.assertEqual(tiles[-1]["mean_abs_diff"], 0.0)

    def test_channel_only_change_is_not_hidden(self) -> None:
        """The metric is max per channel, like tools/visual_parity.py (#2447)."""
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            solid(root / "a.png", (0, 0, 0))
            solid(root / "b.png", (0, 0, 40))
            tiles = live_parity.tile_heat(root / "a.png", root / "b.png")
            self.assertAlmostEqual(tiles[0]["mean_abs_diff"], 40.0, places=3)

    def test_size_mismatch_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            solid(root / "a.png", (255, 255, 255))
            Image.new("RGB", (10, 10), (255, 255, 255)).save(root / "b.png")
            with self.assertRaises(ValueError):
                live_parity.tile_heat(root / "a.png", root / "b.png")


class FontModeTests(unittest.TestCase):
    """The parity mode must resolve the same families as the reference engine."""

    def test_render_receives_system_fonts_by_default(self) -> None:
        calls: list[list[str]] = []
        original_run, original_render = live_parity.subprocess.run, live_parity.RENDER
        original_isfile = Path.is_file

        def fake_run(command, **_kwargs):
            calls.append(list(command))
            Path(command[2]).write_bytes(b"")
            return type("Process", (), {"returncode": 0, "stdout": "{}", "stderr": ""})()

        live_parity.subprocess.run = fake_run
        live_parity.RENDER = Path("/nonexistent/render")
        Path.is_file = lambda self: True  # the fake render writes the PNG itself
        try:
            with tempfile.TemporaryDirectory() as tmp:
                destination = Path(tmp) / "shot.png"
                live_parity.megi_capture("https://example.com", destination)
                live_parity.megi_capture("https://example.com", destination, system_fonts=False)
        finally:
            live_parity.subprocess.run, live_parity.RENDER = original_run, original_render
            Path.is_file = original_isfile

        self.assertIn("--system-fonts", calls[0])
        self.assertNotIn("--system-fonts", calls[1])

    def test_render_starts_from_an_empty_cookie_jar(self) -> None:
        # Chrome's capture carries cookies, so Megi's must be enabled too; a fresh
        # per-render jar is the equivalent starting state.
        calls: list[list[str]] = []
        original_run, original_render = live_parity.subprocess.run, live_parity.RENDER
        original_isfile = Path.is_file

        def fake_run(command, **_kwargs):
            calls.append(list(command))
            Path(command[2]).write_bytes(b"")
            return type("Process", (), {"returncode": 0, "stdout": "{}", "stderr": ""})()

        live_parity.subprocess.run = fake_run
        live_parity.RENDER = Path("/nonexistent/render")
        Path.is_file = lambda self: True
        try:
            with tempfile.TemporaryDirectory() as tmp:
                live_parity.megi_capture("https://example.com", Path(tmp) / "shot.png")
        finally:
            live_parity.subprocess.run, live_parity.RENDER = original_run, original_render
            Path.is_file = original_isfile

        self.assertIn("--cookies", calls[0])


class ManifestTests(unittest.TestCase):
    def test_manifest_entries_keep_only_sites_with_a_live_url(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            manifest = Path(tmp) / "real_sites.toml"
            manifest.write_text(
                '[[site]]\nid = "one"\nurl = "https://one.example/"\n'
                '[[site]]\nid = "two"\nurl = "https://two.example/"\nsnapshot = "two.html"\n',
                "utf-8",
            )
            entries = live_parity.sites(manifest)
            self.assertEqual([entry["id"] for entry in entries], ["one", "two"])

    def test_repository_manifest_is_readable(self) -> None:
        entries = live_parity.sites(live_parity.MANIFEST)
        self.assertGreaterEqual(len(entries), 4)
        self.assertTrue(all(str(entry["url"]).startswith("http") for entry in entries))


class MarkdownTests(unittest.TestCase):
    def test_table_orders_worst_site_first(self) -> None:
        report = {
            "clean": {
                "changed_pixels": 1,
                "changed_pct": 0.5,
                "mean_abs_diff": 0.2,
                "worst_tiles": [{"x": 0, "y": 0, "mean_abs_diff": 0.3}],
            },
            "noisy": {
                "changed_pixels": 9,
                "changed_pct": 42.0,
                "mean_abs_diff": 13.0,
                "worst_tiles": [{"x": 896, "y": 128, "mean_abs_diff": 44.5}],
            },
        }
        text = live_parity.markdown(report)
        lines = [line for line in text.splitlines() if line.startswith("| ") and "id" not in line]
        self.assertTrue(lines[0].startswith("| noisy |"))
        self.assertIn("(896, 128)", lines[0])
        self.assertTrue(lines[1].startswith("| clean |"))


class ChallengeTests(unittest.TestCase):
    """A challenged reference capture is not a parity measurement.

    phoronix.com answers Chrome headless with a Cloudflare interstitial while Megi renders
    the real page, so the score punished a faithful render. Such a site must be reported as
    skipped, not scored, and it must not be able to break the table.
    """

    def test_table_reports_a_challenged_site_as_skipped(self) -> None:
        report = {
            "phoronix": {
                "skipped": "the reference browser was challenged (just a moment)",
                "display_items": 900,
                "warnings": 2,
            },
            "clean": {
                "changed_pixels": 1,
                "changed_pct": 0.5,
                "mean_abs_diff": 0.2,
                "worst_tiles": [{"x": 0, "y": 0, "mean_abs_diff": 0.3}],
            },
        }
        text = live_parity.markdown(report)
        self.assertIn("| phoronix | — | — | — | the reference browser was challenged", text)
        self.assertTrue(
            text.index("| clean |") < text.index("| phoronix |"),
            "scored sites are listed first and skipped ones trail the table",
        )

    def test_every_marker_is_lower_case(self) -> None:
        for marker in live_parity.CHALLENGE_MARKERS:
            self.assertEqual(marker, marker.lower())

    def test_the_anubis_wall_is_recognised(self) -> None:
        # docs.fedoraproject.org and wiki.archlinux.org answer the reference browser
        # with Anubis, whose page says "Acceso denegado"; Megi gets the real page.
        for marker in ("acceso denegado", "anubis from techaro"):
            self.assertIn(marker, live_parity.CHALLENGE_MARKERS)


if __name__ == "__main__":
    unittest.main()
