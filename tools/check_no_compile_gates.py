#!/usr/bin/env python3
"""Run every compile-free gate used by the visual-parity and audit work.

No Rust compilation: only Python stdlib tools, Pillow-based checkers and
``unittest`` modules. Intended for environments with limited disk space.

Usage:
    python3 tools/check_no_compile_gates.py [--root /path/to/repo]
    python3 tools/check_no_compile_gates.py --ci   # block the gates in the docs job

``--ci`` keeps the audit ledger non-strict (drift and unknown files are normal
on a pull request) and drops the ``python_tests`` gate because the same modules
already run as an explicit CI step; every other compile-free gate runs.
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

PY = sys.executable
BASELINE = "tests/fixtures/visual-parity/baseline.json"
REPO_ROOT = Path(__file__).resolve().parent.parent
# #2446: derive the test list from the filesystem so a new pure-Python test
# cannot silently escape the aggregate gate. Every exclusion must have a reason.
EXCLUDED_TEST_MODULES = {
    "test_check_no_compile_gates": "its CLI test re-runs every gate (recursion)",
    "test_inspector": "CLI tool with argparse subcommands, not a unittest module",
}
NON_GATE_TOOLS = {
    "check_no_compile_gates": "the runner itself; wiring it as a gate would recurse",
}


def discover_test_modules(root: Path) -> tuple[str, ...]:
    """Return every tools/test_*.py unittest module except documented exclusions."""
    tools = root / "tools"
    if not tools.is_dir():
        return ()
    return tuple(
        f"tools.{path.stem}"
        for path in sorted(tools.glob("test_*.py"))
        if path.stem not in EXCLUDED_TEST_MODULES
    )


TEST_MODULES = discover_test_modules(REPO_ROOT)
GATES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("check_arch", (PY, "tools/check_arch.py")),
    ("main_guard", (PY, "tools/check_main_guard.py")),
    ("check_docs_links", (PY, "tools/check_docs_links.py")),
    ("audit_coverage", (PY, "tools/audit_coverage.py", "--check", "--strict")),
    ("update_coverage", (PY, "tools/update_coverage.py", "--check")),
    ("parity_schema", (PY, "tools/check_parity_schema.py")),
    ("parity_baseline", (PY, "tools/check_parity_baseline.py", BASELINE)),
    ("parity_docs", (PY, "tools/check_parity_docs.py")),
    ("parity_inventory", (PY, "tools/check_parity_inventory.py")),
    ("parity_ledger", (PY, "tools/check_parity_ledger.py")),
    ("deslop_doc", (PY, "tools/check_deslop_doc.py")),
    ("real_site_snapshots", (PY, "tools/check_real_site_snapshots.py")),
    ("doc_tool_refs", (PY, "tools/check_doc_tool_refs.py")),
    ("tool_test_coverage", (PY, "tools/check_tool_test_coverage.py")),
    ("real_site_manifest", (PY, "tools/check_real_site_manifest.py")),
    ("status_json", (PY, "tools/check_status_json.py")),
    ("work_packages", (PY, "tools/check_work_packages.py")),
    ("wp_dashboard", (PY, "tools/wp_dashboard.py", "--check")),
    ("depth_inventory", (PY, "tools/depth_inventory.py", "--check")),
    ("python_syntax", (PY, "tools/check_python_syntax.py")),
    ("progress_consistency", (PY, "tools/check_progress_consistency.py")),
    ("wp_board", (PY, "tools/check_wp_board.py")),
    ("wpt_artifacts", (PY, "tools/check_wpt_artifacts.py")),
    ("real_site_report", (PY, "tools/check_real_site_report.py")),
    ("conformance_freshness", (PY, "tools/check_conformance_freshness.py")),
    ("deslop_allowlist", (PY, "tools/check_deslop_allowlist.py")),
    ("agent_index_refs", (PY, "tools/check_agent_index_refs.py")),
    ("workflow_scripts", (PY, "tools/check_workflow_scripts.py")),
    ("status_badges", (PY, "tools/check_status_badges.py")),
    ("doc_images", (PY, "tools/check_doc_images.py")),
    ("coverage_json", (PY, "tools/check_coverage_json.py")),
    ("real_site_html", (PY, "tools/check_real_site_html.py")),
    ("closed_work_packages", (PY, "tools/check_closed_work_packages.py")),
    ("toolchain_config", (PY, "tools/check_toolchain_config.py")),
    ("workflow_metadata", (PY, "tools/check_workflow_metadata.py")),
    ("coverage_svg", (PY, "tools/check_coverage_svg.py")),
    ("progress_svg", (PY, "tools/check_progress_svg.py")),
    ("conformance_badges", (PY, "tools/check_conformance_badges.py")),
    ("coverage_html_areas", (PY, "tools/check_coverage_html_areas.py")),
    ("fuzz_manifest", (PY, "tools/check_fuzz_manifest.py")),
    ("fixture_links", (PY, "tools/check_fixture_links.py")),
    ("test262_artifacts", (PY, "tools/check_test262_artifacts.py")),
    ("milestone_index", (PY, "tools/check_milestone_index.py")),
    ("wp_schema_docs", (PY, "tools/check_wp_schema_docs.py")),
    ("wp_generators", (PY, "tools/check_wp_generators.py")),
    ("wpt_manifest_files", (PY, "tools/check_wpt_manifest_files.py")),
    ("changelog_version", (PY, "tools/check_changelog_version.py")),
    ("wpt_report_md", (PY, "tools/check_wpt_report_md.py")),
    ("real_site_md5", (PY, "tools/check_real_site_md5.py")),
    ("wp_generator_functions", (PY, "tools/check_wp_generator_functions.py")),
    ("agents_constraints", (PY, "tools/check_agents_constraints.py")),
    # The real `--check` needs Chromium references and Megi captures that are
    # not versioned yet (#2290): wiring it here would fail on absent data and
    # fabricating either side is forbidden. Until then this named gate runs the
    # synthetic contract tests of the checker itself.
    ("window_ui", (PY, "-m", "unittest", "tools.test_check_window_ui")),
    ("fixture_hashes", (PY, "tools/check_fixture_hashes.py")),
    # check_milestone needs a criterion selector and check_sbom needs a
    # generated SBOM directory that is not versioned: their unit tests exercise
    # the checker itself without compiling or fabricating artifacts.
    ("milestone", (PY, "-m", "unittest", "tools.test_check_milestone")),
    ("sbom", (PY, "-m", "unittest", "tools.test_check_sbom")),
    ("production_allowlists", (PY, "tools/production_gate.py", "--check-allowlists")),
    ("production_dashboard", (PY, "tools/production_gate.py", "--check-dashboard")),
    ("python_tests", (PY, "-m", "unittest", *TEST_MODULES)),
)


def ci_gates() -> tuple[tuple[str, tuple[str, ...]], ...]:
    """Return the subset that is safe to block CI: no strict audit, no duplicate tests."""
    selected: list[tuple[str, tuple[str, ...]]] = []
    for name, command in GATES:
        if name == "python_tests":
            continue
        if name == "audit_coverage":
            selected.append((name, (PY, "tools/audit_coverage.py", "--check")))
            continue
        selected.append((name, command))
    return tuple(selected)


def run_gates(root: Path, gates=GATES, run=subprocess.run) -> list[dict]:
    """Execute each gate and return name/exit-code/output records."""
    results: list[dict] = []
    for name, command in gates:
        completed = run(list(command), cwd=root, capture_output=True, text=True)
        results.append(
            {
                "name": name,
                "code": completed.returncode,
                "stdout": completed.stdout,
                "stderr": completed.stderr,
            }
        )
    return results


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--ci", action="store_true", help="block every safe gate in the docs job")
    args = parser.parse_args(argv)
    gates = ci_gates() if args.ci else GATES
    results = run_gates(args.root.resolve(), gates)
    for item in results:
        status = "PASS" if item["code"] == 0 else "FAIL"
        print(f"{status} {item['name']} (exit {item['code']})")
        if item["code"] != 0:
            detail = (item["stderr"] or item["stdout"]).strip().splitlines()
            for line in detail[-6:]:
                print(f"    {line}")
    failures = sum(1 for item in results if item["code"] != 0)
    print(f"{len(results) - failures}/{len(results)} compile-free gates passed")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
