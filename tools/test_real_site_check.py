#!/usr/bin/env python3
"""Unit tests for tools/real_site_check.py (real-site render report)."""

from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("real_site_check.py")
_spec = importlib.util.spec_from_file_location("real_site_check", MODULE_PATH)
real_site_check = importlib.util.module_from_spec(_spec)
sys.modules["real_site_check"] = real_site_check
_spec.loader.exec_module(real_site_check)


class ClassifyTests(unittest.TestCase):
    def test_blank_page_when_no_display_items(self) -> None:
        result = real_site_check.classify({"display_items": 0, "warnings": [], "status": 200})
        self.assertEqual(result, "PÁGINA EN BLANCO")

    def test_degraded_when_warnings(self) -> None:
        result = real_site_check.classify(
            {"display_items": 42, "warnings": ["skipping image"], "status": 200}
        )
        self.assertEqual(result, "DEGRADADO")

    def test_pass_when_clean(self) -> None:
        result = real_site_check.classify(
            {
                "display_items": 42,
                "warnings": [],
                "status": 200,
                "images_failed": 0,
                "scripts_failed": 0,
            }
        )
        self.assertEqual(result, "PASS")

    def test_min_items_degrades(self) -> None:
        result = real_site_check.classify(
            {"display_items": 10, "warnings": [], "status": 200}, {"min_items": 100}
        )
        self.assertEqual(result, "DEGRADADO")

    def test_min_items_nonnumeric_sentinel_is_ignored(self) -> None:
        # #2202 / #2290: a non-numeric sentinel must degrade gracefully, not crash.
        result = real_site_check.classify(
            {"display_items": 10, "warnings": [], "status": 200}, {"min_items": "n/a"}
        )
        self.assertEqual(result, "PASS")

    def test_min_items_none_is_ignored(self) -> None:
        result = real_site_check.classify(
            {"display_items": 10, "warnings": [], "status": 200}, {"min_items": None}
        )
        self.assertEqual(result, "PASS")


class OfflineLimitationTests(unittest.TestCase):
    """A snapshot vendors only the document; missing subresources and host-dependent
    performance budgets are documented offline limits, not site degradation."""

    STATS = {
        "display_items": 4,
        "status": 200,
        "warnings": [
            "skipping script file:///s.js: file not found: /s.js",
            "skipping image file:///logo.png: file not found: /logo.png",
            "performance budget: total 7253 > 3s",
            "layout: overlapping boxes",
        ],
        "images_failed": 1,
        "scripts_failed": 1,
    }

    def test_offline_limits_are_extracted_and_counters_cleaned(self) -> None:
        cleaned, limitations, budgets = real_site_check.split_offline_limitations(
            self.STATS
        )
        self.assertEqual(len(limitations), 2)
        self.assertEqual(budgets, ["performance budget: total 7253 > 3s"])
        self.assertEqual(cleaned["images_failed"], 0)
        self.assertEqual(cleaned["scripts_failed"], 0)
        self.assertEqual(cleaned["warnings"], ["layout: overlapping boxes"])

    def test_unrelated_warning_still_degrades(self) -> None:
        cleaned, _, _ = real_site_check.split_offline_limitations(self.STATS)
        self.assertEqual(real_site_check.classify(cleaned, snapshot=True), "DEGRADADO")

    def test_clean_snapshot_with_offline_limits_passes(self) -> None:
        stats = dict(self.STATS, warnings=[
            "skipping script file:///s.js: file not found: /s.js",
            "skipping image file:///logo.png: file not found: /logo.png",
            "performance budget: total 7253 > 3s",
        ])
        cleaned, limitations, budgets = real_site_check.split_offline_limitations(stats)
        self.assertEqual(len(limitations), 2)
        self.assertEqual(len(budgets), 1)
        self.assertEqual(real_site_check.classify(cleaned, snapshot=True), "PASS")

    def test_nonlocal_file_url_is_an_offline_limitation(self) -> None:
        stats = {
            "display_items": 4,
            "status": 200,
            "warnings": [
                "skipping image file://thumb.wikimedia.org/x.png: file: URLs can only "
                "name the local host, got `thumb.wikimedia.org`"
            ],
            "images_failed": 1,
        }
        cleaned, limitations, budgets = real_site_check.split_offline_limitations(stats)
        self.assertEqual(len(limitations), 1)
        self.assertEqual(budgets, [])
        self.assertEqual(cleaned["images_failed"], 0)
        self.assertEqual(real_site_check.classify(cleaned, snapshot=True), "PASS")

    def test_snapshot_min_items_only_applies_to_the_offline_mode(self) -> None:
        stats = {"display_items": 4, "status": 200, "warnings": []}
        site = {"min_items": 5, "snapshot_min_items": 4}
        self.assertEqual(real_site_check.classify(stats, site, snapshot=True), "PASS")
        self.assertEqual(real_site_check.classify(stats, site, snapshot=False), "DEGRADADO")

    def test_render_one_snapshot_publishes_limits_and_skips_the_budget(self) -> None:
        fake = mock.Mock(returncode=0, stdout=json.dumps({
            "display_items": 4, "status": 200, "images_failed": 1,
            "warnings": [
                "skipping image file:///logo.png: file not found: /logo.png",
                "performance budget: total 5000 > 3s",
            ],
        }), stderr="")
        with tempfile.TemporaryDirectory() as root:
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake):
                result = real_site_check.render_one(
                    Path(root), {"id": "x", "snapshot": "x.html"}, live=False
                )
        self.assertEqual(result["result"], "PASS")
        self.assertEqual(result["images_failed"], 0)
        self.assertEqual(len(result["offline_limitations"]), 1)
        self.assertEqual(len(result["offline_budget_not_enforced"]), 1)

    def test_snapshot_html_documents_the_offline_limit(self) -> None:
        result = real_site_check._result(
            {"id": "x"}, "PASS", self.STATS, "", Path("x.png"), "snap"
        )
        result["offline_limitations"] = ["skipping image file:///logo.png"]
        result["offline_budget_not_enforced"] = ["performance budget: total 5000 > 3s"]
        html = real_site_check.render_html([result], mode="snapshot")
        self.assertIn("recurso(s) externos omitidos", html)
        self.assertIn("presupuesto de rendimiento no evaluado", html)
        self.assertIn("Modo offline", html)


class BlankDomGateTests(unittest.TestCase):
    """#2269: JS may run cleanly yet leave an empty post-script DOM (SPA blank)."""

    def test_empty_post_script_dom_is_blank_even_with_display_items(self) -> None:
        result = real_site_check.classify(
            {
                "display_items": 2,
                "element_count": 0,
                "body_text": "",
                "status": 200,
                "warnings": [],
            }
        )
        self.assertEqual(result, "PÁGINA EN BLANCO")

    def test_hydrated_dom_still_passes(self) -> None:
        result = real_site_check.classify(
            {
                "display_items": 40,
                "element_count": 12,
                "body_text": "hydrated card",
                "status": 200,
                "warnings": [],
            }
        )
        self.assertEqual(result, "PASS")

    def test_allow_blank_site_may_have_empty_dom(self) -> None:
        result = real_site_check.classify(
            {
                "display_items": 2,
                "element_count": 0,
                "body_text": "",
                "status": 200,
                "warnings": [],
            },
            {"allow_blank": True},
        )
        self.assertEqual(result, "PASS")

    def test_result_carries_element_count_and_body_text(self) -> None:
        result = real_site_check._result(
            {"id": "x"},
            "PASS",
            {"display_items": 3, "element_count": 12, "body_text": "hydrated card"},
            "",
            Path("x.png"),
            "snap",
        )
        self.assertEqual(result["element_count"], 12)
        self.assertEqual(result["body_text"], "hydrated card")

    def test_result_defaults_element_count_and_body_text(self) -> None:
        result = real_site_check._result(
            {"id": "x"}, "PASS", {"display_items": 3}, "", Path("x.png"), "snap"
        )
        self.assertEqual(result["element_count"], 0)
        self.assertEqual(result["body_text"], "")


class PathTests(unittest.TestCase):
    def test_png_path_is_relative_to_report(self) -> None:
        from pathlib import Path

        self.assertEqual(real_site_check.png_relative("hn"), Path("real-sites/hn.png"))
        result = real_site_check._result(
            {"id": "hn", "name": "HN"},
            "PASS",
            {"display_items": 1},
            "",
            real_site_check.png_relative("hn"),
            "https://news.ycombinator.com",
        )
        self.assertEqual(result["png"], "real-sites/hn.png")
        html = real_site_check.render_html([result])
        self.assertIn("real-sites/hn.png", html)
        self.assertNotIn("docs/status/docs/status", html)


class ReportTests(unittest.TestCase):
    def test_report_links_issues_and_screenshots(self) -> None:
        results = [
            {
                "id": "hn",
                "name": "news.ycombinator.com",
                "source": "live",
                "result": "PÁGINA EN BLANCO",
                "display_items": 0,
                "warnings": ["layout produced no items"],
                "issue": 1011,
                "png": "real-sites/hn.png",
            }
        ]
        html = real_site_check.render_html(results)
        self.assertIn("issues/1011", html)
        self.assertIn("real-sites/hn.png", html)
        self.assertIn("PÁGINA EN BLANCO", html)
        self.assertIn("news.ycombinator.com", html)


class FailureReasonTests(unittest.TestCase):
    def test_blank_page_is_a_hard_failure(self) -> None:
        # #1681: classify() emits "PÁGINA EN BLANCO"; failure_reasons() must treat that exact
        # classification as a hard failure (the old "PÁGINA EN BLANK" string was never emitted).
        site = {"id": "blank", "name": "blank.example", "min_items": 1}
        result = {
            "id": "blank",
            "name": "blank.example",
            "result": real_site_check.classify({"display_items": 0, "warnings": [], "status": 200}),
            "display_items": 0,
        }
        reasons = real_site_check.failure_reasons([site], [result])
        self.assertTrue(reasons, "a blank page must be reported as a hard failure")
        self.assertIn("PÁGINA EN BLANCO", reasons[0])

    def test_every_degraded_signal_fails_the_command(self) -> None:
        # #2442: DEGRADADO used to be report-only, so a broken site exited 0.
        site = {"id": "x", "name": "x.example", "min_items": 1}
        signals = (
            ({"warnings": ["skipped image"]}, "warnings"),
            ({"status": 503}, "status 503"),
            ({"images_failed": 2}, "images_failed 2"),
            ({"scripts_failed": 1}, "scripts_failed 1"),
            ({"console_errors": 3}, "console_errors 3"),
        )
        for stats, expected in signals:
            with self.subTest(signal=expected):
                result = {
                    "id": "x", "name": "x.example", "result": "DEGRADADO",
                    "display_items": 5, **stats,
                }
                reasons = real_site_check.failure_reasons([site], [result])
                self.assertTrue(reasons, f"{expected} must fail the command")
                self.assertTrue(any(expected in reason for reason in reasons), reasons)

    def test_snapshot_min_items_is_used_offline(self) -> None:
        site = {"id": "x", "name": "x.example", "min_items": 5, "snapshot_min_items": 4}
        result = {
            "id": "x", "name": "x.example", "result": "PASS", "display_items": 4,
            "status": 200, "warnings": [], "images_failed": 0,
            "scripts_failed": 0, "console_errors": 0,
        }
        self.assertEqual(
            real_site_check.failure_reasons([site], [result], snapshot=True), []
        )
        self.assertTrue(
            real_site_check.failure_reasons([site], [result], snapshot=False)
        )

    def test_clean_pass_site_has_no_failure_reasons(self) -> None:
        site = {"id": "x", "name": "x.example", "min_items": 1}
        result = {
            "id": "x", "name": "x.example", "result": "PASS", "display_items": 5,
            "status": 200, "warnings": [], "images_failed": 0,
            "scripts_failed": 0, "console_errors": 0,
        }
        self.assertEqual(real_site_check.failure_reasons([site], [result]), [])

    def test_main_exits_nonzero_for_degraded_snapshot(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            manifest = Path(root) / "docs/status/real_sites.toml"
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text(
                '[[site]]\nid = "x"\nname = "X"\nsnapshot = "x.html"\n', encoding="utf-8"
            )
            fake = mock.Mock(
                returncode=0,
                stdout='{"display_items": 5, "warnings": [], "status": 200, "console_errors": 1}',
                stderr="",
            )
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake):
                with contextlib.redirect_stderr(io.StringIO()) as errors:
                    rc = real_site_check.main(["--root", root])
        self.assertEqual(rc, 1)
        self.assertIn("console_errors 1", errors.getvalue())


class RenderCommandTests(unittest.TestCase):
    def test_render_one_invokes_real_megi_render_package(self) -> None:
        # #1831: the package was renamed to `megi-render` in the modular split;
        # invoking `-p render` makes every site fail with "package not found".
        fake = mock.Mock(returncode=0, stdout='{"display_items": 1, "warnings": [], "status": 200}', stderr="")
        with tempfile.TemporaryDirectory() as root:
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake) as run:
                result = real_site_check.render_one(
                    Path(root), {"id": "hn", "name": "HN", "snapshot": "hn.html"}, live=False
                )
        command = run.call_args.args[0]
        self.assertEqual(command[command.index("-p") + 1], "megi-render")
        self.assertEqual(result["result"], "PASS")


class ReleaseFlagTests(unittest.TestCase):
    """M2-RELEASE-REMEASURE: live production timings use release; --debug opts out."""

    @staticmethod
    def _expected_command(release: bool) -> list[str]:
        prefix = ["cargo", "run"]
        if release:
            prefix.append("--release")
        return prefix + [
            "-q",
            "-p",
            "megi-render",
            "--",
            "snap.html",
            "docs/status/real-sites/x.png",
            "--width",
            "1024",
            "--height",
            "768",
            "--json",
        ]

    def test_render_command_defaults_to_debug(self) -> None:
        command = real_site_check.render_command(
            "snap.html", Path("docs/status/real-sites/x.png"), release=False
        )
        self.assertEqual(command, self._expected_command(release=False))

    def test_render_command_inserts_release_after_run(self) -> None:
        command = real_site_check.render_command(
            "snap.html", Path("docs/status/real-sites/x.png"), release=True
        )
        self.assertEqual(command, self._expected_command(release=True))

    def test_main_release_flag_reaches_cargo_command(self) -> None:
        fake = mock.Mock(
            returncode=0,
            stdout='{"display_items": 1, "warnings": [], "status": 200}',
            stderr="",
        )
        with tempfile.TemporaryDirectory() as root:
            manifest = Path(root) / "docs/status/real_sites.toml"
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text(
                '[[site]]\nid = "x"\nname = "X"\nsnapshot = "x.html"\n', encoding="utf-8"
            )
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake) as run:
                rc = real_site_check.main(["--release", "--root", root])
        self.assertEqual(rc, 0)
        command = run.call_args.args[0]
        self.assertEqual(command[:6], ["cargo", "run", "--release", "-q", "-p", "megi-render"])
        self.assertNotIn("--release", command[command.index("--") + 1 :])

    def test_live_defaults_to_release_and_debug_opts_out(self) -> None:
        fake = mock.Mock(
            returncode=0,
            stdout='{"display_items": 5, "warnings": [], "status": 200}',
            stderr="",
        )
        with tempfile.TemporaryDirectory() as root:
            manifest = Path(root) / "docs/status/real_sites.toml"
            manifest.parent.mkdir(parents=True, exist_ok=True)
            manifest.write_text(
                '[[site]]\nid = "x"\nname = "X"\nurl = "https://example.com"\n',
                encoding="utf-8",
            )
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake) as run:
                self.assertEqual(real_site_check.main(["--live", "--root", root]), 0)
            release_command = run.call_args.args[0]
            payload = json.loads(
                (Path(root) / "docs/status/real-sites.json").read_text(encoding="utf-8")
            )
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake) as run:
                self.assertEqual(
                    real_site_check.main(["--live", "--debug", "--root", root]), 0
                )
            debug_command = run.call_args.args[0]
        self.assertIn("--release", release_command)
        self.assertEqual(payload["profile"], "release")
        self.assertNotIn("--release", debug_command)

    def test_release_and_debug_are_mutually_exclusive(self) -> None:
        with self.assertRaises(SystemExit) as raised:
            with contextlib.redirect_stderr(io.StringIO()):
                real_site_check.main(["--live", "--release", "--debug"])
        self.assertEqual(raised.exception.code, 2)


class RobustnessTests(unittest.TestCase):
    def test_non_numeric_failure_counts_mark_site_degraded(self) -> None:
        self.assertEqual(
            real_site_check.classify({"display_items": 10, "images_failed": "n/a"}),
            "DEGRADADO",
        )
        self.assertEqual(
            real_site_check.classify({"display_items": 10, "scripts_failed": "n/a"}),
            "DEGRADADO",
        )
        self.assertEqual(
            real_site_check.classify({"display_items": 10, "images_failed": None, "scripts_failed": None}),
            "PASS",
        )

    def test_result_tolerates_non_dict_and_non_numeric_timings_us(self) -> None:
        res_int = real_site_check._result(
            {"id": "x"}, "PASS", {"timings_us": 123}, "", Path("x.png"), "snap"
        )
        self.assertEqual(res_int["time_ms"], 0.0)
        res_str = real_site_check._result(
            {"id": "x"}, "PASS", {"timings_us": {"total": "n/a"}}, "", Path("x.png"), "snap"
        )
        self.assertEqual(res_str["time_ms"], 0.0)


class ConsoleErrorTests(unittest.TestCase):
    """M1: console_errors from `render --json` must reach the report and the verdict."""

    def test_console_error_degrades_an_otherwise_clean_site(self) -> None:
        result = real_site_check.classify(
            {
                "display_items": 42,
                "status": 200,
                "warnings": [],
                "images_failed": 0,
                "scripts_failed": 0,
                "console_errors": 1,
            }
        )
        self.assertEqual(result, "DEGRADADO")

    def test_result_carries_console_errors(self) -> None:
        result = real_site_check._result(
            {"id": "x"},
            "DEGRADADO",
            {"display_items": 3, "console_errors": 2},
            "",
            Path("x.png"),
            "snap",
        )
        self.assertEqual(result["console_errors"], 2)

    def test_result_carries_scripts_failed_for_the_gate(self) -> None:
        result = real_site_check._result(
            {"id": "x"},
            "DEGRADADO",
            {"display_items": 3, "scripts_failed": 2},
            "",
            Path("x.png"),
            "snap",
        )
        self.assertEqual(result["scripts_failed"], 2)
        site = {"id": "x", "name": "x.example", "min_items": 1}
        self.assertTrue(real_site_check.failure_reasons([site], [result]))

    def test_result_tolerates_missing_console_errors(self) -> None:
        result = real_site_check._result(
            {"id": "x"}, "PASS", {"display_items": 3}, "", Path("x.png"), "snap"
        )
        self.assertEqual(result["console_errors"], 0)

    def test_render_html_displays_console_errors(self) -> None:
        item = {
            "id": "x",
            "name": "x.example",
            "result": "DEGRADADO",
            "display_items": 3,
            "warnings": [],
            "console_errors": 2,
            "issue": 0,
            "png": "real-sites/x.png",
        }
        html = real_site_check.render_html([item])
        self.assertIn("console_errors", html)
        self.assertIn(">2<", html)

    def test_render_one_propagates_console_errors(self) -> None:
        # The render CLI already emits `console_errors` in its JSON stats; the report
        # must carry the value through instead of silently dropping it.
        fake = mock.Mock(
            returncode=0,
            stdout='{"display_items": 5, "warnings": [], "status": 200, "console_errors": 1}',
            stderr="",
        )
        with tempfile.TemporaryDirectory() as root:
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake):
                result = real_site_check.render_one(
                    Path(root), {"id": "x", "name": "X", "snapshot": "x.html"}, live=False
                )
        self.assertEqual(result["console_errors"], 1)
        self.assertEqual(result["result"], "DEGRADADO")


class Md5EvidenceTests(unittest.TestCase):
    """M2-MD5-EVIDENCE: every published capture must carry stable md5 evidence."""

    @staticmethod
    def _png_bytes() -> bytes:
        return b"\x89PNG\r\n\x1a\n" + b"fixture-payload"

    def test_png_md5_is_hex_digest_of_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "x.png"
            path.write_bytes(self._png_bytes())
            expected = hashlib.md5(self._png_bytes()).hexdigest()
            self.assertEqual(real_site_check.png_md5(path), expected)

    def test_png_md5_missing_file_is_empty(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(real_site_check.png_md5(Path(tmp) / "missing.png"), "")

    def test_result_carries_png_md5(self) -> None:
        digest = "0123456789abcdef0123456789abcdef"
        result = real_site_check._result(
            {"id": "x"},
            "PASS",
            {"display_items": 3},
            "",
            Path("real-sites/x.png"),
            "snap",
            png_md5=digest,
        )
        self.assertEqual(result["png_md5"], digest)

    def test_result_defaults_png_md5_to_empty(self) -> None:
        result = real_site_check._result(
            {"id": "x"}, "PASS", {"display_items": 3}, "", Path("real-sites/x.png"), "snap"
        )
        self.assertEqual(result["png_md5"], "")

    def test_render_one_propagates_png_md5(self) -> None:
        fake = mock.Mock(
            returncode=0,
            stdout='{"display_items": 1, "warnings": [], "status": 200}',
            stderr="",
        )
        with tempfile.TemporaryDirectory() as root:
            png_path = Path(root) / "docs/status/real-sites/x.png"
            png_path.parent.mkdir(parents=True, exist_ok=True)
            png_path.write_bytes(self._png_bytes())
            with mock.patch.object(real_site_check.subprocess, "run", return_value=fake):
                result = real_site_check.render_one(
                    Path(root), {"id": "x", "name": "X", "snapshot": "x.html"}, live=False
                )
        self.assertEqual(result["png_md5"], hashlib.md5(self._png_bytes()).hexdigest())

    def test_render_html_shows_png_md5(self) -> None:
        item = {
            "id": "x",
            "name": "x.example",
            "result": "DEGRADADO",
            "display_items": 3,
            "warnings": [],
            "console_errors": 0,
            "issue": 0,
            "png": "real-sites/x.png",
            "png_md5": "abcdef0123456789abcdef0123456789",
        }
        html = real_site_check.render_html([item])
        self.assertIn("md5", html)
        self.assertIn(item["png_md5"][:8], html)


class RefreshHashesTests(unittest.TestCase):
    """--refresh-hashes republishes evidence from existing PNGs, never via cargo."""

    @staticmethod
    def _seed(root: str) -> tuple[dict, bytes]:
        status = Path(root) / "docs/status"
        (status / "real-sites").mkdir(parents=True, exist_ok=True)
        png_bytes = b"\x89PNG\r\n\x1a\n" + b"refresh-fixture"
        (status / "real-sites/x.png").write_bytes(png_bytes)
        result = {
            "id": "x",
            "name": "x.example",
            "source": "https://x.example",
            "mode": "live",
            "result": "DEGRADADO",
            "display_items": 7,
            "status": 200,
            "warnings": ["performance budget: total 9 > 3s"],
            "console_errors": 0,
            "images_failed": 0,
            "time_ms": 42.0,
            "issue": 1011,
            "error": "",
            "png": "real-sites/x.png",
        }
        payload = {"mode": "live", "generated_at": "2026-11-24", "results": [result]}
        (status / "real-sites.json").write_text(
            json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
        )
        return payload, png_bytes

    @staticmethod
    def _no_cargo():
        return mock.patch.object(
            real_site_check.subprocess,
            "run",
            side_effect=AssertionError("cargo must not run in --refresh-hashes"),
        )

    def test_refresh_hashes_rewrites_json_without_cargo(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            payload, png_bytes = self._seed(root)
            with self._no_cargo():
                rc = real_site_check.main(["--refresh-hashes", "--root", root])
            self.assertEqual(rc, 0)
            updated = json.loads(
                (Path(root) / "docs/status/real-sites.json").read_text(encoding="utf-8")
            )
            self.assertEqual(updated["mode"], payload["mode"])
            self.assertEqual(updated["generated_at"], payload["generated_at"])
            self.assertEqual(len(updated["results"]), 1)
            new_result = dict(updated["results"][0])
            self.assertEqual(new_result.pop("png_md5"), hashlib.md5(png_bytes).hexdigest())
            self.assertEqual(new_result, payload["results"][0])

    def test_refresh_hashes_writes_html_with_hash(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            _, png_bytes = self._seed(root)
            with self._no_cargo():
                real_site_check.main(["--refresh-hashes", "--root", root])
            page = (Path(root) / "docs/status/real-sites.html").read_text(encoding="utf-8")
            self.assertIn(hashlib.md5(png_bytes).hexdigest()[:8], page)

    def test_refresh_hashes_is_idempotent(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            self._seed(root)
            paths = [
                Path(root) / "docs/status/real-sites.json",
                Path(root) / "docs/status/real-sites.html",
            ]
            with self._no_cargo():
                first = real_site_check.main(["--refresh-hashes", "--root", root])
                snapshots = [path.read_bytes() for path in paths]
                second = real_site_check.main(["--refresh-hashes", "--root", root])
            self.assertEqual((first, second), (0, 0))
            self.assertEqual([path.read_bytes() for path in paths], snapshots)

    def test_refresh_hashes_missing_json_exits_cleanly(self) -> None:
        # #2290: a missing report must produce `error: ...` like load_sites(),
        # not an uncaught FileNotFoundError traceback.
        with tempfile.TemporaryDirectory() as root:
            with self._no_cargo():
                with self.assertRaises(SystemExit) as caught:
                    real_site_check.main(["--refresh-hashes", "--root", root])
            self.assertIn("error:", str(caught.exception))
            self.assertIn("real-sites.json", str(caught.exception))

    def test_refresh_hashes_malformed_json_exits_cleanly(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            status = Path(root) / "docs/status"
            status.mkdir(parents=True, exist_ok=True)
            (status / "real-sites.json").write_text("{not json", encoding="utf-8")
            with self._no_cargo():
                with self.assertRaises(SystemExit) as caught:
                    real_site_check.main(["--refresh-hashes", "--root", root])
            self.assertIn("error:", str(caught.exception))


class LiveOnlySiteTests(unittest.TestCase):
    """A site without a vendored snapshot is measured against the network only."""

    @staticmethod
    def _fake() -> mock.Mock:
        return mock.Mock(
            returncode=0,
            stdout='{"display_items": 5, "warnings": [], "status": 200}',
            stderr="",
        )

    def _manifest(self, root: str) -> None:
        manifest = Path(root) / "docs/status/real_sites.toml"
        manifest.parent.mkdir(parents=True, exist_ok=True)
        manifest.write_text(
            '[[site]]\nid = "snap"\nname = "Snap"\nurl = "https://example.com"\n'
            'snapshot = "snap.html"\nmin_items = 1\n'
            '\n[[site]]\nid = "liveonly"\nname = "Live"\nurl = "https://example.org"\n'
            'min_items = 1\n',
            encoding="utf-8",
        )

    def test_snapshot_mode_skips_live_only_sites(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            self._manifest(root)
            with mock.patch.object(
                real_site_check.subprocess, "run", return_value=self._fake()
            ) as run:
                with contextlib.redirect_stderr(io.StringIO()) as errors:
                    rc = real_site_check.main(["--root", root])
            payload = json.loads(
                (Path(root) / "docs/status/real-sites.json").read_text(encoding="utf-8")
            )
            html = (Path(root) / "docs/status/real-sites.html").read_text(encoding="utf-8")
        self.assertEqual(rc, 0)
        self.assertEqual(run.call_count, 1, "a live-only site must not be rendered offline")
        self.assertEqual([item["id"] for item in payload["results"]], ["snap"])
        self.assertEqual(payload["skipped_live_only"], ["liveonly"])
        self.assertIn("live-only", errors.getvalue())
        self.assertIn("1 solo se pueden medir contra la red", html)

    def test_live_mode_renders_every_site(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            self._manifest(root)
            with mock.patch.object(
                real_site_check.subprocess, "run", return_value=self._fake()
            ) as run:
                rc = real_site_check.main(["--live", "--root", root])
            payload = json.loads(
                (Path(root) / "docs/status/real-sites.json").read_text(encoding="utf-8")
            )
        self.assertEqual(rc, 0)
        self.assertEqual(run.call_count, 2)
        self.assertNotIn("skipped_live_only", payload)

    def test_render_one_rejects_a_live_only_site_offline(self) -> None:
        with tempfile.TemporaryDirectory() as root:
            with self.assertRaises(ValueError):
                real_site_check.render_one(Path(root), {"id": "x"}, live=False)

    def test_failure_reasons_match_by_id_when_results_are_a_subset(self) -> None:
        # Positional pairing would compare "snap" against the live-only site's thresholds.
        sites = [
            {"id": "liveonly", "name": "Live", "min_items": 50},
            {"id": "snap", "name": "Snap", "min_items": 1},
        ]
        result = {
            "id": "snap", "name": "Snap", "result": "PASS", "display_items": 5,
            "status": 200, "warnings": [], "images_failed": 0,
            "scripts_failed": 0, "console_errors": 0,
        }
        self.assertEqual(real_site_check.failure_reasons(sites, [result]), [])


if __name__ == "__main__":
    unittest.main()
