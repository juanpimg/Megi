#!/usr/bin/env python3
"""Tests for the upstream wptrunner bridge and expectation metadata.

The pure logic is exercised offline: status mapping, wptreport parsing,
per-test ``.ini`` generation, conditional values and the update round-trip.
Nothing here claims that wptrunner ran; the command builder is tested as text.
"""

from __future__ import annotations

import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

from tools import wpt_upstream

LINUX = {"product": "megi", "os": "linux", "version": "6.8", "processor": "x86_64"}


def report(results: list[dict], run_info: dict | None = None) -> dict:
    return {"run_info": dict(LINUX if run_info is None else run_info), "results": results}


def result(test: str, status: str, subtests: list[tuple[str, str]] | None = None) -> dict:
    return {
        "test": test,
        "status": status,
        "subtests": [{"name": name, "status": value} for name, value in (subtests or [])],
    }


def loaded(results: list[dict], run_info: dict | None = None) -> wpt_upstream.Report:
    return wpt_upstream.parse_report(report(results, run_info), "test")


class StatusTest(unittest.TestCase):
    def test_normalize_accepts_wptreport_statuses(self) -> None:
        for status in ("OK", "PASS", "FAIL", "TIMEOUT", "ERROR", "CRASH", "NOTRUN",
                       "SKIP", "PRECONDITION_FAILED"):
            self.assertEqual(wpt_upstream.normalize_status(status.lower()), status)

    def test_normalize_rejects_unknown_status(self) -> None:
        with self.assertRaisesRegex(ValueError, "UNKNOWN"):
            wpt_upstream.normalize_status("UNKNOWN")

    def test_expectation_status_hides_defaults(self) -> None:
        self.assertIsNone(wpt_upstream.expectation_status("OK", "test"))
        self.assertIsNone(wpt_upstream.expectation_status("PASS", "subtest"))
        self.assertEqual(wpt_upstream.expectation_status("TIMEOUT", "test"), "TIMEOUT")
        self.assertEqual(wpt_upstream.expectation_status("FAIL", "subtest"), "FAIL")


class MetadataFormatTest(unittest.TestCase):
    SIMPLE = (
        "[anb-parsing.html]\n"
        "  [even]\n"
        "    expected: FAIL\n"
    )
    CONDITIONAL = (
        "[anb-parsing.html]\n"
        "  type: testharness\n"
        "  [even]\n"
        "    expected:\n"
        '      if os == "linux": FAIL\n'
        '      if os == "windows": [TIMEOUT, FAIL]\n'
        "      PASS\n"
    )

    def test_parse_simple(self) -> None:
        metadata = wpt_upstream.parse_metadata(self.SIMPLE)
        entry = metadata["anb-parsing.html"]
        self.assertEqual(entry.subtests["even"].expected,
                         [(None, ("FAIL",))])

    def test_parse_conditional_keeps_order(self) -> None:
        metadata = wpt_upstream.parse_metadata(self.CONDITIONAL)
        entry = metadata["anb-parsing.html"]
        self.assertEqual(entry.values["type"], "testharness")
        self.assertEqual(
            entry.subtests["even"].expected,
            [('os == "linux"', ("FAIL",)),
             ('os == "windows"', ("TIMEOUT", "FAIL")),
             (None, ("PASS",))],
        )

    def test_round_trip_is_byte_identical(self) -> None:
        for text in (self.SIMPLE, self.CONDITIONAL):
            self.assertEqual(wpt_upstream.serialize_metadata(
                wpt_upstream.parse_metadata(text)), text)

    def test_rejects_indented_key_without_section(self) -> None:
        with self.assertRaisesRegex(ValueError, "section"):
            wpt_upstream.parse_metadata("  expected: FAIL\n")


class ReportTest(unittest.TestCase):
    def test_loads_run_info_and_results(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "wptreport.json"
            path.write_text(json.dumps(report([result("/a.html", "OK", [("x", "FAIL")])])))
            loaded = wpt_upstream.load_report(path)
        self.assertEqual(loaded.run_info["os"], "linux")
        self.assertEqual(loaded.results[0].subtests[0].name, "x")

    def test_rejects_empty_results(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "empty.json"
            path.write_text(json.dumps(report([])))
            with self.assertRaisesRegex(ValueError, "no results"):
                wpt_upstream.load_report(path)

    def test_rejects_relative_test_id(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "bad.json"
            path.write_text(json.dumps(report([result("a.html", "OK")])))
            with self.assertRaisesRegex(ValueError, "absolute"):
                wpt_upstream.load_report(path)


class GenerationTest(unittest.TestCase):
    def test_single_report_is_unconditional(self) -> None:
        files = wpt_upstream.generate_metadata(
            [loaded([result("/css/anb.html", "OK", [("odd", "PASS"), ("even", "FAIL")])])],
            properties=["product", "os"],
        )
        self.assertEqual(files, {"css/anb.html.ini": {
            "anb.html": wpt_upstream.Entry(subtests={
                "even": wpt_upstream.Entry(expected=[(None, ("FAIL",))]),
            }),
        }})

    def test_test_level_timeout_is_recorded(self) -> None:
        files = wpt_upstream.generate_metadata(
            [loaded([result("/css/input.html", "TIMEOUT")])], properties=[])
        self.assertEqual(files["css/input.html.ini"]["input.html"].expected,
                         [(None, ("TIMEOUT",))])

    def test_two_reports_become_conditions(self) -> None:
        windows = {"product": "megi", "os": "windows", "version": "11", "processor": "x86_64"}
        files = wpt_upstream.generate_metadata(
            [loaded([result("/css/anb.html", "OK", [("even", "FAIL")])]),
             loaded([result("/css/anb.html", "OK", [("even", "PASS")])], windows)],
            properties=["os"],
        )
        self.assertEqual(files["css/anb.html.ini"]["anb.html"].subtests["even"].expected,
                         [('os == "linux"', ("FAIL",))])

    def test_intermittent_statuses_are_ordered(self) -> None:
        files = wpt_upstream.generate_metadata(
            [loaded([result("/css/anb.html", "OK", [("even", "TIMEOUT")]),
                     result("/css/anb.html", "OK", [("even", "FAIL")])])],
            properties=[],
        )
        self.assertEqual(files["css/anb.html.ini"]["anb.html"].subtests["even"].expected,
                         [(None, ("FAIL", "TIMEOUT"))])

    def test_query_variants_share_one_file(self) -> None:
        files = wpt_upstream.generate_metadata(
            [loaded([result("/css/anb.html?variant=2", "TIMEOUT")])], properties=[])
        self.assertEqual(list(files), ["css/anb.html.ini"])
        self.assertIn("anb.html?variant=2", files["css/anb.html.ini"])


class UpdateTest(unittest.TestCase):
    EXISTING = (
        "[anb.html]\n"
        "  [even]\n"
        "    expected:\n"
        '      if os == "windows": TIMEOUT\n'
        '      if os == "linux": FAIL\n'
        "\n"
        "[untouched.html]\n"
        "  expected: ERROR\n"
    )

    def test_update_replaces_matching_condition_and_keeps_others(self) -> None:
        metadata = wpt_upstream.parse_metadata(self.EXISTING)
        observations = wpt_upstream.observe(
            [loaded([result("/css/anb.html", "OK", [("even", "PASS")])])],
            properties=["os"],
        )
        changed, removed = wpt_upstream.update_metadata(metadata, observations, full=False)
        entry = metadata["anb.html"]
        self.assertEqual(entry.subtests["even"].expected, [('os == "windows"', ("TIMEOUT",))])
        self.assertIn("untouched.html", metadata)
        self.assertEqual(changed, 1)
        self.assertEqual(removed, 0)

    def test_full_update_drops_stale_conditions(self) -> None:
        metadata = wpt_upstream.parse_metadata(self.EXISTING)
        observations = wpt_upstream.observe(
            [loaded([result("/css/anb.html", "OK", [("even", "PASS")])])],
            properties=["os"],
        )
        wpt_upstream.update_metadata(metadata, observations, full=True)
        self.assertNotIn("anb.html", metadata)

    def test_update_removes_empty_file_entry(self) -> None:
        metadata = wpt_upstream.parse_metadata("[a.html]\n  expected: TIMEOUT\n")
        observations = wpt_upstream.observe(
            [loaded([result("/a.html", "OK")])], properties=[])
        changed, removed = wpt_upstream.update_metadata(metadata, observations, full=False)
        self.assertEqual(dict(metadata), {})
        self.assertEqual(removed, 1)


class CommandTest(unittest.TestCase):
    def args(self, tmp: Path, **overrides) -> dict:
        wpt_root = tmp / "wpt"
        (wpt_root / "tools/wptrunner/wptrunner/browsers").mkdir(parents=True)
        (wpt_root / "wpt").write_text("#!/usr/bin/env python3\n")
        binary = tmp / "megi-native"
        binary.write_text("#!/bin/sh\n")
        binary.chmod(0o755)
        base = {
            "wpt_root": wpt_root,
            "binary": binary,
            "webdriver_binary": None,
            "product": "megi",
            "tests": tmp / "tests",
            "metadata": tmp / "meta",
            "report": tmp / "wptreport.json",
            "test_path": "css/css-syntax/",
        }
        base.update(overrides)
        return base

    def test_run_command_is_exact(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            args = self.args(Path(tmp))
            command = wpt_upstream.build_run_command(**args)
        self.assertEqual(command, [
            str(args["wpt_root"] / "wpt"), "run",
            "--binary", str(args["binary"]),
            "--metadata", str(args["metadata"]),
            "--tests", str(args["tests"]),
            "--no-manifest-download", "--no-manifest-update",
            "--log-wptreport", str(args["report"]),
            "--test-types", "testharness",
            "megi", "css/css-syntax/",
        ])

    def test_webdriver_binary_is_forwarded(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            args = self.args(Path(tmp), webdriver_binary=Path(tmp) / "webdriver")
            command = wpt_upstream.build_run_command(**args)
        self.assertIn("--webdriver-binary", command)
        self.assertEqual(command[command.index("--webdriver-binary") + 1],
                         str(Path(tmp) / "webdriver"))

    def test_check_reports_missing_product_module(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            args = self.args(Path(tmp))
            problems = wpt_upstream.check_inputs(**args)
        self.assertTrue(any("megi.py" in problem for problem in problems), problems)

    def test_check_passes_with_product_and_binary(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            args = self.args(Path(tmp))
            (args["wpt_root"] / "tools/wptrunner/wptrunner/browsers/megi.py").write_text("")
            args["tests"].mkdir(parents=True)
            (args["tests"] / "css/css-syntax").mkdir(parents=True)
            problems = wpt_upstream.check_inputs(**args)
        self.assertEqual(problems, [])

    def test_dry_run_cli_prints_command(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            args = self.args(Path(tmp))
            (args["wpt_root"] / "tools/wptrunner/wptrunner/browsers/megi.py").write_text("")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = wpt_upstream.main([
                    "--dry-run", "--wpt-root", str(args["wpt_root"]),
                    "--binary", str(args["binary"]),
                    "--tests", str(args["tests"]),
                    "--metadata", str(args["metadata"]),
                    "--report", str(args["report"]),
                    "--test-path", "css/css-syntax/",
                ])
        self.assertEqual(code, 0)
        self.assertIn("wpt run", out.getvalue())
        self.assertIn("--log-wptreport", out.getvalue())

    def test_report_mode_requires_metadata(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "wptreport.json"
            path.write_text(json.dumps(report([result("/a.html", "OK")])))
            with self.assertRaises(SystemExit) as raised:
                with contextlib.redirect_stderr(io.StringIO()):
                    wpt_upstream.main(["--report", str(path)])
        self.assertEqual(raised.exception.code, 2)


class WriteTest(unittest.TestCase):
    def test_write_and_merge_expectations(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "meta"
            first = [loaded([result("/css/anb.html", "OK", [("even", "FAIL")])])]
            wpt_upstream.write_metadata(root, wpt_upstream.generate_metadata(first, []))
            path = root / "css/anb.html.ini"
            self.assertTrue(path.is_file())
            second = [loaded([result("/css/anb.html", "OK", [("even", "PASS")])])]
            observations = wpt_upstream.observe(second, properties=[])
            metadata = wpt_upstream.parse_metadata(path.read_text())
            changed, removed = wpt_upstream.update_metadata(metadata, observations, full=False)
            wpt_upstream.write_metadata(root, {"css/anb.html.ini": metadata})
            self.assertEqual((changed, removed), (0, 2))
            self.assertFalse(path.exists())


if __name__ == "__main__":
    unittest.main()
