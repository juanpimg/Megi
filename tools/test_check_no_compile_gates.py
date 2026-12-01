#!/usr/bin/env python3
"""Unit tests for tools/check_no_compile_gates.py (Python only)."""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace

MODULE_PATH = Path(__file__).with_name("check_no_compile_gates.py")
_spec = importlib.util.spec_from_file_location("check_no_compile_gates", MODULE_PATH)
runner = importlib.util.module_from_spec(_spec)
sys.modules["check_no_compile_gates"] = runner
_spec.loader.exec_module(runner)


class GateDefinitionTests(unittest.TestCase):
    def test_no_gate_invokes_cargo(self) -> None:
        for name, command in runner.GATES:
            self.assertNotIn("cargo", command, f"{name} must not compile")

    def test_all_expected_gates_are_present(self) -> None:
        names = {name for name, _ in runner.GATES}
        self.assertEqual(
            names,
            {
                "check_arch", "check_docs_links", "audit_coverage", "update_coverage",
                "parity_schema", "parity_baseline", "parity_docs", "parity_inventory",
                "parity_ledger", "deslop_doc", "real_site_snapshots", "doc_tool_refs",
                "tool_test_coverage", "real_site_manifest", "status_json",
                "work_packages", "python_syntax", "progress_consistency", "wp_board",
                "wpt_artifacts", "real_site_report", "conformance_freshness",
                "deslop_allowlist", "agent_index_refs", "workflow_scripts",
                "status_badges", "doc_images", "coverage_json", "real_site_html", "closed_work_packages", "toolchain_config", "workflow_metadata", "coverage_svg", "progress_svg", "conformance_badges", "coverage_html_areas", "fuzz_manifest", "fixture_links", "test262_artifacts", "milestone_index", "wp_schema_docs", "wp_generators", "wpt_manifest_files", "changelog_version", "wpt_report_md", "real_site_md5", "wp_generator_functions", "agents_constraints", "window_ui",
                "fixture_hashes", "milestone", "sbom", "production_allowlists",
                "production_dashboard", "python_tests", "main_guard", "depth_inventory",
                "wp_dashboard",
            },
        )

    def test_ci_mode_drops_duplicate_tests_and_relaxes_the_audit_ledger(self) -> None:
        gates = dict(runner.ci_gates())
        self.assertNotIn("python_tests", gates)
        self.assertEqual(
            gates["audit_coverage"], (runner.PY, "tools/audit_coverage.py", "--check")
        )
        # Everything else still blocks, including the newest structural gates.
        self.assertIn("main_guard", gates)
        self.assertIn("depth_inventory", gates)
        self.assertIn("production_dashboard", gates)

    def test_ci_mode_has_no_cargo(self) -> None:
        for name, command in runner.ci_gates():
            self.assertNotIn("cargo", command, f"{name} must not compile")

    def test_self_test_module_is_not_included_to_avoid_recursion(self) -> None:
        self.assertNotIn("tools.test_check_no_compile_gates", runner.TEST_MODULES)

    def test_all_unittest_modules_are_discovered(self) -> None:
        # #2446: the old hand-written list silently skipped failing modules.
        for module in (
            "tools.test_wpt_gate",
            "tools.test_check_arch",
            "tools.test_audit_coverage",
            "tools.test_real_site_check",
            "tools.test_wp_generate",
            "tools.test_vendor_wpt",
            "tools.test_bench_compare",
        ):
            with self.subTest(module=module):
                self.assertIn(module, runner.TEST_MODULES)

    def test_discovery_excludes_only_documented_non_test_modules(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tools").mkdir()
            for name in (
                "test_alpha.py",
                "test_beta.py",
                "test_check_no_compile_gates.py",
                "test_inspector.py",
                "not_a_test.py",
            ):
                (root / "tools" / name).write_text("# stub\n", encoding="utf-8")
            self.assertEqual(
                runner.discover_test_modules(root),
                ("tools.test_alpha", "tools.test_beta"),
            )

    def test_every_check_tool_is_represented_in_a_gate(self) -> None:
        root = runner.REPO_ROOT
        script_names = {path.stem for path in (root / "tools").glob("check_*.py")}
        script_args = {
            Path(arg).stem
            for _, command in runner.GATES
            for arg in command
            if arg.startswith("tools/") and arg.endswith(".py")
        }
        test_args = {
            arg
            for _, command in runner.GATES
            for arg in command
            if arg.startswith("tools.test_")
        }
        for name in sorted(script_names):
            with self.subTest(check=name):
                self.assertTrue(
                    name in script_args
                    or f"tools.test_{name}" in test_args
                    or name in runner.NON_GATE_TOOLS,
                    f"{name} has no compile-free gate and no documented exclusion",
                )

    def test_baseline_is_used_as_a_matching_report(self) -> None:
        gate = dict(runner.GATES)["parity_baseline"]
        self.assertEqual(gate[-1], runner.BASELINE)


class RunGatesTests(unittest.TestCase):
    def test_collects_exit_codes_and_output(self) -> None:
        calls: list[list[str]] = []

        def fake(command, **kwargs):
            calls.append(command)
            return SimpleNamespace(returncode=0 if len(calls) == 1 else 1, stdout="ok\n", stderr="")

        gates = (("first", ("python", "a.py")), ("second", ("python", "b.py")))
        results = runner.run_gates(Path("/repo"), gates, fake)
        self.assertEqual([item["code"] for item in results], [0, 1])
        self.assertEqual([item["name"] for item in results], ["first", "second"])
        self.assertEqual(results[0]["stdout"], "ok\n")
        self.assertEqual(calls[0], ["python", "a.py"])


class CliTests(unittest.TestCase):
    def test_real_run_passes_all_gates(self) -> None:
        result = subprocess.run([sys.executable, str(MODULE_PATH)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        self.assertIn(
            f"{len(runner.GATES)}/{len(runner.GATES)} compile-free gates passed",
            result.stdout,
        )
        self.assertNotIn("FAIL", result.stdout)

    def test_runner_has_no_cargo_in_its_own_source(self) -> None:
        source = MODULE_PATH.read_text(encoding="utf-8")
        self.assertNotIn('"cargo"', source)


if __name__ == "__main__":
    unittest.main()
