"""Tests for the seven WP generators (spec §4.3), including machine profile."""
import contextlib
import hashlib
import io
import json
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

from tools import wp_generate
from tools.wp_schema import validate_wp


class GeneratorTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def _write(self, relative: str, content: str) -> None:
        path = self.root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")

    def _generate(self, source: str, dry_run: bool = True):
        return wp_generate.generate(source, dry_run=dry_run, root=self.root)

    def test_sources_are_registered(self) -> None:
        self.assertEqual(
            set(wp_generate.SOURCES),
            {"wpt", "js262", "site", "fuzz", "audit", "depth", "user"},
        )

    def test_wpt_failure_becomes_valid_wp(self) -> None:
        self._write(
            "tests/wpt/results/latest.json",
            json.dumps({"failures": [
                {"test": "html/syntax.html", "subtest": "comment",
                 "expected": "PASS", "actual": "FAIL", "crate": "html", "milestone": "M0"},
            ]}),
        )
        wps = self._generate("wpt")
        self.assertEqual(len(wps), 1)
        self.assertTrue(wps[0].id.startswith("WP-WPT-"))
        self.assertEqual(wps[0].metric, "wpt_passed")
        validate_wp(vars(wps[0]))

    @staticmethod
    def _wpt_result(subtest: str = "declarations-trim-whitespace.html: --foo-1",
                    status: str = "FAIL") -> dict:
        """One result in the exact shape of docs/status/wpt.json (`megi-wpt-report/1`)."""
        test = "tests/wpt/css/css-syntax/declarations-trim-whitespace.html"
        return {
            "key": hashlib.sha256(f"{test}\0{subtest}".encode("utf-8")).hexdigest(),
            "test": test, "subtest": subtest, "status": status,
        }

    def _write_wpt_report(self, results: list[dict]) -> None:
        counts = {"pass": 0, "fail": 0, "timeout": 0, "notrun": 0, "error": 0}
        field = {"PASS": "pass", "FAIL": "fail", "TIMEOUT": "timeout",
                 "NOTRUN": "notrun", "harness_error": "error"}
        for result in results:
            counts[field[result["status"]]] += 1
        self._write("docs/status/wpt.json", json.dumps({
            "schema": "megi-wpt-report/1",
            "epoch": {"wpt_revision": "ab2ef95d3a7c512a6e7321688c80e428086af426",
                      "manifest_sha256": "76c28f3a8e5c527494dc4ef864cb46ca3b7250d80a509d17baa40034c1a2c615"},
            "run_info": {"harness": "megi-test-harness --summary (CSS Syntax seed)",
                         "scope": "3 vendored CSS Syntax fixtures; NOT full WPT conformance",
                         "adopted_subtests": len(results),
                         "dirs": ["tests/wpt/css/css-syntax"]},
            "counts": counts, "total": len(results), "results": results,
        }, ensure_ascii=False))

    def test_wpt_real_report_failure_becomes_valid_wp(self) -> None:
        result = self._wpt_result(status="FAIL")
        self._write_wpt_report([result])
        wps = self._generate("wpt")
        self.assertEqual(len(wps), 1)
        self.assertTrue(wps[0].id.startswith("WP-WPT-"))
        self.assertEqual(wps[0].metric, "wpt_passed")
        self.assertEqual(wps[0].file, result["test"])
        self.assertEqual(wps[0].expected, "PASS")
        self.assertIn(result["subtest"], wps[0].actual)
        self.assertIn("FAIL", wps[0].actual)
        self.assertIn("wpt_gate.py --check", wps[0].verify_cmd)
        validate_wp(vars(wps[0]))

    def test_wpt_real_report_all_pass_yields_no_wp(self) -> None:
        self._write_wpt_report([self._wpt_result(status="PASS")])
        self.assertEqual(self._generate("wpt"), [])

    def test_wpt_report_without_subtest_is_reported_as_invalid_not_generator_failure(self) -> None:
        """A forged key with a missing subtest must surface as an invalid report."""
        result = self._wpt_result(status="FAIL")
        result["test"] = ""
        del result["subtest"]
        result["key"] = hashlib.sha256(b"\0").hexdigest()
        self._write_wpt_report([result])
        self.assertEqual(self._generate("wpt"), [])
        with contextlib.redirect_stdout(io.StringIO()):
            _, errors = wp_generate.generate_all(self.root, dry_run=True)
        wpt_errors = [error for error in errors if error.startswith("wpt:")]
        self.assertTrue(wpt_errors, errors)
        self.assertIn("invalid report", wpt_errors[0])
        self.assertNotIn("unexpected generator failure", wpt_errors[0])

    def test_wpt_no_artifact_yields_no_wp(self) -> None:
        self.assertEqual(self._generate("wpt"), [])

    def _colliding_report(self) -> dict:
        """Two failures whose canonical keys share a 12-char prefix but differ afterwards."""
        prefix = "a" * 12
        return {
            "results": [
                {"key": prefix + "1" * 52, "test": "tests/wpt/a.html",
                 "subtest": "shared", "status": "FAIL"},
                {"key": prefix + "2" * 52, "test": "tests/wpt/b.html",
                 "subtest": "shared", "status": "FAIL"},
            ],
        }

    def test_wpt_keys_are_not_truncated_to_twelve_chars(self) -> None:
        """Distinct WPT failures sharing a key prefix must produce two work packages (#2451)."""
        report = self._colliding_report()
        self._write("docs/status/wpt.json", "{}")  # presence gate; loader is stubbed below
        with mock.patch.object(wp_generate, "load_wpt_report", return_value=report):
            wps = self._generate("wpt")
        self.assertEqual(len(wps), 2, [wp.id for wp in wps])
        self.assertEqual(len({wp.id for wp in wps}), 2)
        for wp, result in zip(wps, report["results"]):
            self.assertTrue(wp.id.startswith("WP-WPT-" + result["key"][:60]), wp.id)

    def test_js262_keys_are_not_truncated_to_twelve_chars(self) -> None:
        report = self._colliding_report()
        self._write("docs/status/test262.json", "{}")
        with mock.patch.object(wp_generate, "load_test262_report", return_value=report):
            wps = self._generate("js262")
        self.assertEqual(len(wps), 2, [wp.id for wp in wps])
        self.assertEqual(len({wp.id for wp in wps}), 2)
        for wp, result in zip(wps, report["results"]):
            self.assertTrue(wp.id.startswith("WP-JS-" + result["key"][:60]), wp.id)

    def test_real_slug_collision_is_reported_instead_of_silently_dropped(self) -> None:
        """A genuine 60-hex slug collision must surface as a diagnostic (#2451)."""
        prefix = "b" * 60
        report = {"results": [
            {"key": prefix + "1" * 4, "test": "tests/wpt/a.html",
             "subtest": "shared", "status": "FAIL"},
            {"key": prefix + "2" * 4, "test": "tests/wpt/b.html",
             "subtest": "shared", "status": "FAIL"},
        ]}
        self._write("docs/status/wpt.json", "{}")
        issues: list[str] = []
        with mock.patch.object(wp_generate, "load_wpt_report", return_value=report):
            wps = wp_generate.generate_wpt(self.root, issues)
        self.assertEqual(len(wps), 1)
        self.assertTrue(any("slug collision" in message for message in issues), issues)

    def test_wpt_duplicate_failures_are_deduped_by_id(self) -> None:
        failure = {"test": "html/syntax.html", "subtest": "comment",
                   "expected": "PASS", "actual": "FAIL"}
        self._write("tests/wpt/results/latest.json", json.dumps({"failures": [failure, failure]}))
        self.assertEqual(len(self._generate("wpt")), 1)

    def test_wpt_verify_command_goes_red_then_green(self) -> None:
        """The emitted verify_cmd must actually fail on a failing subtest and pass once fixed."""
        result = self._wpt_result(status="FAIL")
        self._write_wpt_report([result])
        wps = self._generate("wpt")
        self.assertEqual(len(wps), 1)
        self.assertIn("wpt_gate.py --check", wps[0].verify_cmd)
        gate = Path(wp_generate.__file__).resolve().parent / "wpt_gate.py"
        self._write("tests/wpt/baseline.json", json.dumps({
            "epoch": {"wpt_revision": "ab2ef95d3a7c512a6e7321688c80e428086af426",
                      "manifest_sha256": "76c28f3a8e5c527494dc4ef864cb46ca3b7250d80a509d17baa40034c1a2c615"},
            "passed": 1, "total": 1, "allowlist": [],
        }))
        self._write("tests/wpt/allowlist.toml", "")

        def run_gate() -> subprocess.CompletedProcess:
            return subprocess.run(
                [sys.executable, str(gate), "--check",
                 "--report", "docs/status/wpt.json",
                 "--baseline", "tests/wpt/baseline.json",
                 "--allowlist", "tests/wpt/allowlist.toml"],
                cwd=self.root, capture_output=True, text=True, check=False,
            )

        red = run_gate()
        self.assertEqual(red.returncode, 1, red.stdout + red.stderr)
        self.assertIn(result["key"], red.stderr)  # names the real failing subtest
        self._write_wpt_report([self._wpt_result(status="PASS")])
        green = run_gate()
        self.assertEqual(green.returncode, 0, green.stdout + green.stderr)

    def test_js262_failure_becomes_valid_wp(self) -> None:
        self._write(
            "tests/test262/results/latest.json",
            json.dumps({"failures": [{"test": "built-ins/Array/foo.js",
                                      "expected": "PASS", "actual": "FAIL", "milestone": "M8"}]}),
        )
        wps = self._generate("js262")
        self.assertEqual(len(wps), 1)
        self.assertEqual(wps[0].metric, "js262_passed")
        validate_wp(vars(wps[0]))

    def test_site_generator_skips_passing_sites(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "name": "example.com", "source": "https://example.com/",
             "result": "DEGRADADO",
             "warnings": ["console.error: TypeError: not a callable function"], "issue": 0},
            {"id": "hn", "name": "news.ycombinator.com", "result": "PASS", "warnings": []},
        ]}))
        wps = self._generate("site")
        self.assertEqual([wp.id for wp in wps], ["WP-SITE-example"])
        self.assertEqual(wps[0].metric, "sites_passed")
        self.assertIn("TypeError", wps[0].actual)

    def test_site_with_a_snapshot_targets_the_fixture_and_a_complete_verify_cmd(self) -> None:
        self._write("tests/fixtures/real-sites/example.html", "<html></html>")
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "name": "example.com", "source": "https://example.com/",
             "result": "DEGRADADO", "warnings": ["console error"], "issue": 0},
        ]}))
        wps = self._generate("site")
        self.assertEqual(wps[0].file, "tests/fixtures/real-sites/example.html")
        self.assertIn("tests/fixtures/real-sites/example.html", wps[0].verify_cmd)
        self.assertIn(".png", wps[0].verify_cmd)
        validate_wp(vars(wps[0]))

    def test_live_only_site_targets_its_source_url_instead_of_a_missing_fixture(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "adafruit", "name": "adafruit.com", "source": "https://www.adafruit.com/",
             "result": "DEGRADADO", "warnings": ["virtual-time budget exhausted"], "issue": 0},
        ]}))
        wps = self._generate("site")
        self.assertEqual(wps[0].file, "https://www.adafruit.com/")
        self.assertIn("https://www.adafruit.com/", wps[0].verify_cmd)
        validate_wp(vars(wps[0]))

    def test_site_without_snapshot_or_source_is_reported_and_skipped(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "ghost", "name": "ghost.example", "result": "DEGRADADO",
             "warnings": ["w"], "issue": 0},
        ]}))
        errors: list[str] = []
        wps = wp_generate.generate_site(self.root, errors)
        self.assertEqual(wps, [])
        self.assertTrue(any("ghost" in message for message in errors))

    def test_fuzz_crash_becomes_valid_wp(self) -> None:
        self._write("fuzz/artifacts/crash.json", json.dumps({"crashes": [
            {"target": "html_parse", "id": "abc123", "note": "stack overflow"},
        ]}))
        wps = self._generate("fuzz")
        self.assertEqual(len(wps), 1)
        self.assertEqual(wps[0].metric, "fuzz_crashes")
        validate_wp(vars(wps[0]))

    def test_audit_pending_row_becomes_valid_wp(self) -> None:
        self._write(
            "docs/audit/coverage.tsv",
            "path\tlines\tcategory\tphase\tauditor\tdate\tstatus\tfindings\tnotes\n"
            "docs/new.md\t10\tdocs\tF3\taudit\t2026-11-24\tpending\t-\tnot read\n"
            "docs/ok.md\t5\tdocs\tF3\taudit\t2026-11-24\tcovered\t-\tread\n",
        )
        wps = self._generate("audit")
        self.assertEqual(len(wps), 1)
        self.assertEqual(wps[0].metric, "audit_pending")
        self.assertIn("docs/new.md", wps[0].file)

    def test_depth_inventory_becomes_valid_wp(self) -> None:
        self._write(
            "docs/work-packages/depth-inventory.toml",
            '[[entry]]\nid = "M0-WPT-REPORT"\ngap = "informe WPT con P/T y SHA"\n'
            'spec = "spec v2 §4.3"\nverify_cmd = "python3 tools/check_arch.py"\n'
            'metric = "depth_closed"\nmilestone = "M0"\nimpact = 5\nfrequency = 3\n',
        )
        wps = self._generate("depth")
        self.assertEqual(len(wps), 1)
        self.assertEqual(wps[0].metric, "depth_closed")
        self.assertEqual(wps[0].priority, 15)

    def test_user_report_becomes_valid_wp(self) -> None:
        self._write("docs/work-packages/user-reports.json", json.dumps([
            {"number": 17, "title": "Broken site: example.com",
             "body": "blank page", "labels": ["broken_site"]},
        ]))
        wps = self._generate("user")
        self.assertEqual([wp.id for wp in wps], ["WP-USER-17"])
        self.assertEqual(wps[0].metric, "user_issues")

    def test_dry_run_writes_nothing_and_write_mode_persists_valid_toml(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "name": "example.com", "source": "https://example.com/",
             "result": "DEGRADADO", "warnings": ["console error"], "issue": 0},
        ]}))
        self._generate("site", dry_run=True)
        self.assertFalse((self.root / "docs/work-packages/queue").exists())
        self._generate("site", dry_run=False)
        files = list((self.root / "docs/work-packages/queue").glob("WP-SITE-*.toml"))
        self.assertEqual(len(files), 1)
        with files[0].open("rb") as handle:
            data = tomllib.load(handle)
        validate_wp(data)

    def test_site_error_detail_becomes_the_actual_gap(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "name": "example.com", "source": "https://example.com/",
             "result": "ERROR", "error": "timeout al renderizar", "warnings": [], "issue": 0},
        ]}))
        wps = self._generate("site")
        self.assertEqual(wps[0].actual, "timeout al renderizar")

    def test_multiline_values_round_trip_as_valid_toml(self) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "wikipedia", "name": "wikipedia", "source": "https://wikipedia.org/",
             "result": "DEGRADADO",
             "warnings": ["console.error: TypeError: x\n    at <main> (unknown:1)"], "issue": 0},
        ]}))
        self._generate("site", dry_run=False)
        path = self.root / "docs/work-packages/queue/WP-SITE-wikipedia.toml"
        with path.open("rb") as handle:
            data = tomllib.load(handle)
        self.assertIn("at <main>", validate_wp(data).actual)

    def _write_state(self, active: list[str] | None = None,
                     done: list[str] | None = None) -> None:
        self._write("docs/work-packages/state.json", json.dumps({
            "in_progress": active or [], "review": [], "done": done or [],
        }))

    def _write_closed(self, ids: list[str]) -> None:
        body = "".join(
            f'["{wid}"]\nid = "{wid}"\nmetric = "sites_passed"\ncommit = "abc1234"\n\n'
            for wid in ids
        )
        self._write("docs/work-packages/closed.toml", body)

    def _site(self, warnings: list[str]) -> None:
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "name": "example.com", "source": "https://example.com/",
             "result": "DEGRADADO", "warnings": warnings, "issue": 0},
        ]}))

    def test_existing_wp_is_refreshed_when_the_artifact_changes(self) -> None:
        self._site(["old warning"])
        self._generate("site", dry_run=False)
        self._site(["new warning"])
        self._generate("site", dry_run=False)
        text = (self.root / "docs/work-packages/queue/WP-SITE-example.toml").read_text(
            encoding="utf-8"
        )
        self.assertIn("new warning", text)
        self.assertNotIn("old warning", text)

    def test_wp_owned_by_an_agent_is_never_rewritten(self) -> None:
        self._write(
            "docs/work-packages/queue/WP-SITE-example.toml", 'id = "WP-SITE-example"\n'
        )
        self._write_state(active=["WP-SITE-example"])
        self._site(["new warning"])
        self._generate("site", dry_run=False)
        text = (self.root / "docs/work-packages/queue/WP-SITE-example.toml").read_text(
            encoding="utf-8"
        )
        self.assertEqual(text, 'id = "WP-SITE-example"\n')

    def test_done_wp_is_reopened_when_the_artifact_still_reports_a_gap(self) -> None:
        self._write_state(done=["WP-SITE-example"])
        self._write_closed(["WP-SITE-example"])
        self._site(["still failing"])
        self._generate("site", dry_run=False)
        state = json.loads(
            (self.root / "docs/work-packages/state.json").read_text(encoding="utf-8")
        )
        self.assertNotIn("WP-SITE-example", state["done"])
        closed = (self.root / "docs/work-packages/closed.toml").read_text(encoding="utf-8")
        self.assertNotIn("WP-SITE-example", closed)
        self.assertTrue(
            (self.root / "docs/work-packages/queue/WP-SITE-example.toml").is_file()
        )

    def test_closed_registry_entry_is_reopened_even_if_state_lost_it(self) -> None:
        # State and closed.toml can diverge after a manual edit; the artifact is
        # the authority: a still-failing site must not stay in closed.toml.
        self._write_state(done=[])
        self._write_closed(["WP-SITE-example"])
        self._site(["still failing"])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self._generate("site", dry_run=False)
        closed = (self.root / "docs/work-packages/closed.toml").read_text(encoding="utf-8")
        self.assertNotIn("WP-SITE-example", closed)
        self.assertIn("reopened WP-SITE-example", output.getvalue())

    def test_dry_run_reports_a_reopen_without_mutating_state_or_closed(self) -> None:
        self._write_state(done=["WP-SITE-example"])
        self._write_closed(["WP-SITE-example"])
        self._site(["still failing"])
        before = (self.root / "docs/work-packages/state.json").read_text(encoding="utf-8")
        closed_before = (self.root / "docs/work-packages/closed.toml").read_text(encoding="utf-8")
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self._generate("site", dry_run=True)
        self.assertIn("reopen WP-SITE-example", output.getvalue())
        self.assertEqual(
            (self.root / "docs/work-packages/state.json").read_text(encoding="utf-8"), before
        )
        self.assertEqual(
            (self.root / "docs/work-packages/closed.toml").read_text(encoding="utf-8"),
            closed_before,
        )

    def test_duplicate_ids_are_not_written_twice(self) -> None:
        self._write("docs/work-packages/user-reports.json", json.dumps([
            {"number": 17, "title": "Broken site", "body": "x", "labels": ["broken_site"]},
        ]))
        self._generate("user", dry_run=False)
        self._generate("user", dry_run=False)
        files = list((self.root / "docs/work-packages/queue").glob("WP-USER-17.toml"))
        self.assertEqual(len(files), 1)

    def test_profile_is_light_for_python_and_heavy_for_cargo(self) -> None:
        self._write(
            "docs/work-packages/depth-inventory.toml",
            '[[entry]]\nid = "docs-only"\ngap = "g"\nspec = "s"\n'
            'verify_cmd = "python3 tools/update_coverage.py --check"\n'
            'metric = "depth_closed"\nmilestone = "M0"\n'
            '[[entry]]\nid = "compile"\ngap = "g"\nspec = "s"\n'
            'verify_cmd = "cargo test -p megi-html"\n'
            'metric = "depth_closed"\nmilestone = "M0"\n',
        )
        wps = {wp.id: wp for wp in self._generate("depth")}
        self.assertEqual(wps["WP-DEPTH-docs-only"].profile, "light")
        self.assertEqual(wps["WP-DEPTH-compile"].profile, "heavy")


    def test_user_labels_as_github_objects(self) -> None:
        self._write("docs/work-packages/user-reports.json", json.dumps([
            {"number": 18, "title": "Crash", "body": "x", "labels": [{"name": "crash"}]},
        ]))
        self.assertEqual([wp.id for wp in self._generate("user")], ["WP-USER-18"])

    def test_one_bad_artifact_does_not_stop_other_sources(self) -> None:
        self._write("fuzz/artifacts/broken.json", "{not json")
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            {"id": "example", "source": "https://example.com/",
             "result": "DEGRADADO", "warnings": ["error"]},
        ]}))
        with contextlib.redirect_stdout(io.StringIO()):
            wps, errors = wp_generate.generate_all(self.root, dry_run=True)
        self.assertTrue(any(wp.id.startswith("WP-SITE-") for wp in wps))
        self.assertTrue(errors)
        self.assertIn("fuzz", errors[0])

    def test_main_returns_one_when_single_source_has_errors(self) -> None:
        self._write("tests/wpt/results/latest.json", "{not json")
        with contextlib.redirect_stdout(io.StringIO()):
            code = wp_generate.main(["wpt", "--root", str(self.root)])
        self.assertEqual(1, code)  # broken artifact must fail the CLI, not print-and-exit 0

    def test_main_returns_zero_for_healthy_source_without_artifact(self) -> None:
        with contextlib.redirect_stdout(io.StringIO()):
            code = wp_generate.main(["wpt", "--root", str(self.root)])
        self.assertEqual(code, 0)

    def test_numeric_fields_are_serialised_as_numbers(self) -> None:
        self._write("docs/work-packages/depth-inventory.toml",
                    '[[entry]]\nid = "x"\ngap = "g"\nspec = "s"\n'
                    'verify_cmd = "python3 tools/check_arch.py"\n'
                    'metric = "depth_closed"\nmilestone = "M0"\nimpact = 3\nfrequency = 4\n')
        self._generate("depth", dry_run=False)
        path = self.root / "docs/work-packages/queue/WP-DEPTH-x.toml"
        with path.open("rb") as handle:
            data = tomllib.load(handle)
        self.assertEqual(data["impact"], 3)
        self.assertEqual(data["frequency"], 4)

    def test_js262_id_uses_the_spec_prefix(self) -> None:
        self._write("tests/test262/results/latest.json", json.dumps({"failures": [
            {"test": "built-ins/Array/foo.js", "expected": "PASS", "actual": "FAIL"},
        ]}))
        self.assertEqual([wp.id for wp in self._generate("js262")],
                         ["WP-JS-built-ins-array-foo-js"])

    def test_invalid_json_and_wrong_containers_are_ignored(self) -> None:
        self._write("tests/wpt/results/latest.json", "{not json")
        self._write("tests/test262/results/latest.json", json.dumps({"failures": "oops"}))
        self._write("docs/status/real-sites.json", json.dumps({"results": {"id": "x"}}))
        self._write("fuzz/artifacts/broken.json", json.dumps({"crashes": [42, None, "x"]}))
        for source in ("wpt", "js262", "site", "fuzz"):
            with self.subTest(source=source):
                self.assertEqual(self._generate(source), [])

    def test_non_dict_entries_are_discarded(self) -> None:
        self._write("tests/wpt/results/latest.json", json.dumps({"failures": [
            "bad", 7, {"test": "html/ok.html"},
        ]}))
        self._write("docs/status/real-sites.json", json.dumps({"results": [
            "bad", {"id": "ok-site", "source": "https://ok.example/", "result": "DEGRADADO"},
        ]}))
        self._write("fuzz/artifacts/crash.json", json.dumps({"crashes": [
            "bad", {"target": "parse", "id": "1"},
        ]}))
        self.assertEqual([wp.id for wp in self._generate("wpt")], ["WP-WPT-html-ok-html"])
        self.assertEqual([wp.id for wp in self._generate("site")], ["WP-SITE-ok-site"])
        self.assertEqual([wp.id for wp in self._generate("fuzz")], ["WP-FUZZ-parse-1"])

    def test_bad_depth_inventory_is_ignored(self) -> None:
        self._write("docs/work-packages/depth-inventory.toml", "[[entry]\nid = 1\n")
        self.assertEqual(self._generate("depth"), [])

    def test_non_numeric_depth_fields_are_ignored(self) -> None:
        self._write(
            "docs/work-packages/depth-inventory.toml",
            '[[entry]]\nid = "x"\ngap = "g"\nspec = "s"\n'
            'verify_cmd = "python3 tools/check_arch.py"\n'
            'impact = "many"\nfrequency = "often"\n',
        )
        self.assertEqual(self._generate("depth"), [])

    def test_depth_wrong_entry_type_is_ignored(self) -> None:
        self._write("docs/work-packages/depth-inventory.toml", 'entry = "bad"\n')
        self.assertEqual(self._generate("depth"), [])

    def test_github_hyphen_label_is_accepted(self) -> None:
        self._write("docs/work-packages/user-reports.json", json.dumps([
            {"number": 19, "title": "Broken site", "body": "x",
             "labels": [{"name": "broken-site"}]},
        ]))
        self.assertEqual([wp.id for wp in self._generate("user")], ["WP-USER-19"])

    def test_gh_garbage_is_ignored(self) -> None:
        with mock.patch("tools.wp_generate.subprocess.run") as run:
            run.return_value = mock.Mock(returncode=0, stdout='{"oops": true}')
            self.assertEqual(self._generate("user"), [])

    def test_generate_all_deduplicates_colliding_ids(self) -> None:
        self._write("tests/wpt/results/latest.json", json.dumps({"failures": [
            {"test": "html/a.html", "subtest": "x"},
            {"test": "html/a.html", "subtest": "x"},
            {"test": "html/b.html", "subtest": "y"},
        ]}))
        # CI-DOCS-TOOLS-GH: WPT ID dedup only; stub the unrelated GitHub lookup.
        with contextlib.redirect_stdout(io.StringIO()), mock.patch(
            "tools.wp_generate.subprocess.run"
        ) as run:
            run.return_value = subprocess.CompletedProcess(
                args=["gh", "issue", "list"], returncode=0, stdout="[]", stderr=""
            )
            wps, errors = wp_generate.generate_all(self.root, dry_run=True)
        self.assertEqual(errors, [])
        self.assertEqual([wp.id for wp in wps],
                         ["WP-WPT-html-a-html-x", "WP-WPT-html-b-html-y"])

    def test_unknown_source_still_raises_value_error(self) -> None:
        with self.assertRaises(ValueError):
            self._generate("nope")


if __name__ == "__main__":
    unittest.main()
