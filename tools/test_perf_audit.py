#!/usr/bin/env python3
"""Unit tests for tools/perf_audit.py."""

from __future__ import annotations

import importlib.util
import sys
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("perf_audit.py")
_spec = importlib.util.spec_from_file_location("perf_audit", MODULE_PATH)
perf_audit = importlib.util.module_from_spec(_spec)
sys.modules["perf_audit"] = perf_audit
_spec.loader.exec_module(perf_audit)


def record(total: float, scripting: float = 1.0, fonts: float = 0.5, peak: int = 1024) -> dict:
    return {
        "site": "wikipedia",
        "mode": "fixtures",
        "total_ms": total,
        "scripting_ms": scripting,
        "fonts_ms": fonts,
        "peak_rss_bytes": peak,
    }


class PercentileTests(unittest.TestCase):
    def test_interpolates_between_neighbours(self) -> None:
        self.assertAlmostEqual(perf_audit.percentile([100.0, 200.0], 0.5), 150.0)
        self.assertAlmostEqual(perf_audit.percentile([10.0], 0.95), 10.0)

    def test_rejects_empty_and_out_of_range(self) -> None:
        with self.assertRaises(ValueError):
            perf_audit.percentile([], 0.5)
        with self.assertRaises(ValueError):
            perf_audit.percentile([1.0], 1.5)


class StatsTests(unittest.TestCase):
    def test_render_json_becomes_the_audit_record(self) -> None:
        stats = {
            "timings_us": {"total": 2_500_000, "scripting": 250_000, "fonts": 1_500},
            "peak_rss_bytes": 42_000,
        }
        got = perf_audit.record_from_stats(stats, "wikipedia", "live")
        self.assertEqual(got["total_ms"], 2500.0)
        self.assertEqual(got["scripting_ms"], 250.0)
        self.assertEqual(got["fonts_ms"], 1.5)
        self.assertEqual(got["peak_rss_bytes"], 42_000)
        self.assertEqual(got["mode"], "live")

    def test_missing_timings_are_rejected(self) -> None:
        with self.assertRaises(ValueError):
            perf_audit.record_from_stats({}, "hn", "fixtures")
        with self.assertRaises(ValueError):
            perf_audit.record_from_stats(
                {"timings_us": {"total": 1.0, "scripting": 1.0}}, "hn", "fixtures"
            )


class SummaryTests(unittest.TestCase):
    def test_groups_by_site_and_reports_p50_and_p95(self) -> None:
        summary = perf_audit.summarize([record(100.0), record(200.0), record(300.0)])
        self.assertEqual(len(summary), 1)
        entry = summary[0]
        self.assertEqual(entry["runs"], 3)
        self.assertAlmostEqual(entry["total_ms"], 200.0)
        self.assertAlmostEqual(entry["total_ms_p95"], 290.0)
        self.assertEqual(entry["total_ms_max"], 300.0)

    def test_rejects_a_record_without_total(self) -> None:
        broken = record(1.0)
        del broken["total_ms"]
        with self.assertRaises(ValueError):
            perf_audit.summarize([broken])


class CorpusTests(unittest.TestCase):
    def test_fixture_mode_selects_the_three_snapshots(self) -> None:
        root = Path(__file__).resolve().parent.parent
        selected = perf_audit.corpus("fixtures", root)
        self.assertEqual(set(selected), {"hn", "rust", "wikipedia"})
        for site, path in selected.items():
            self.assertTrue(Path(path).exists(), f"{site} snapshot exists")
            self.assertTrue(path.endswith(f"real-sites/{site}.html"))


if __name__ == "__main__":
    unittest.main()
