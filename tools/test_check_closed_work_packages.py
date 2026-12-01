#!/usr/bin/env python3
"""Unit tests for tools/check_closed_work_packages.py (Python only)."""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("check_closed_work_packages.py")
_spec = importlib.util.spec_from_file_location("check_closed_work_packages", MODULE_PATH)
checker = importlib.util.module_from_spec(_spec)
sys.modules["check_closed_work_packages"] = checker
_spec.loader.exec_module(checker)

GOOD = {"WP-DEPTH-a": {"id": "WP-DEPTH-a", "metric": "depth_closed", "commit": "abc1234"}}


class ValidateTests(unittest.TestCase):
    def test_valid_entry_passes(self) -> None:
        self.assertEqual(checker.validate(GOOD, lambda commit: True), [])

    def test_empty_registry_is_reported(self) -> None:
        self.assertEqual(checker.validate({}), ["closed.toml has no closed work packages"])

    def test_missing_fields_are_reported(self) -> None:
        problems = checker.validate({"WP-X-a": {"id": "WP-X-a"}}, lambda commit: True)
        self.assertIn("WP-X-a: missing or empty metric", problems)
        self.assertIn("WP-X-a: missing or empty commit", problems)

    def test_table_id_mismatch_is_reported(self) -> None:
        problems = checker.validate(
            {"WP-X-a": {"id": "WP-X-b", "metric": "m", "commit": "abc1234"}},
            lambda commit: True,
        )
        self.assertTrue(any("does not match table key" in p for p in problems))

    def test_invalid_table_key_is_reported(self) -> None:
        problems = checker.validate(
            {"bad-key": {"id": "bad-key", "metric": "m", "commit": "abc1234"}},
            lambda commit: True,
        )
        self.assertTrue(any("invalid table key" in p for p in problems))

    def test_non_ancestor_commit_is_reported(self) -> None:
        problems = checker.validate(GOOD, lambda commit: False)
        self.assertEqual(problems, ["WP-DEPTH-a: commit abc1234 is not an ancestor of HEAD"])

    def test_malformed_commit_is_reported(self) -> None:
        # #2453: a non-hex/truncated stamp must not bypass ancestry validation.
        for commit in ("no-es-un-sha", "abc123", "ABC1234", "abc1234\n"):
            with self.subTest(commit=commit):
                problems = checker.validate(
                    {"WP-X-a": {"id": "WP-X-a", "metric": "m", "commit": commit}},
                    lambda value: True,
                )
                self.assertTrue(
                    any("invalid commit" in problem for problem in problems),
                    f"malformed commit {commit!r} was accepted: {problems}",
                )

    def test_closed_but_still_queued_is_reported(self) -> None:
        # A reopened WP must leave closed.toml; otherwise the dashboard counts it
        # as closed and queued at the same time.
        problems = checker.validate(GOOD, lambda commit: True, {"WP-DEPTH-a"})
        self.assertEqual(len(problems), 1)
        self.assertIn("closed but also queued", problems[0])

    def test_queue_overlap_is_not_checked_when_omitted(self) -> None:
        self.assertEqual(checker.validate(GOOD, lambda commit: True), [])

    def test_malformed_commit_is_never_checked_as_ancestor(self) -> None:
        calls: list[str] = []

        def record(commit: str) -> bool:
            calls.append(commit)
            return True

        checker.validate(
            {"WP-X-a": {"id": "WP-X-a", "metric": "m", "commit": "no-es-un-sha"}},
            record,
        )
        self.assertEqual(calls, [])


class StateConsistencyTests(unittest.TestCase):
    def test_matching_state_and_registry_pass(self) -> None:
        state = {"in_progress": ["WP-Q"], "review": [], "done": ["WP-D"]}
        self.assertEqual(
            checker.validate_state(state, {"WP-D"}, {"WP-Q"}), []
        )

    def test_done_without_registry_entry_is_reported(self) -> None:
        problems = checker.validate_state({"done": ["WP-D"]}, set(), set())
        self.assertEqual(problems, ["state.json: done WP WP-D has no closed.toml entry"])

    def test_registry_entry_without_done_state_is_reported(self) -> None:
        problems = checker.validate_state({"done": []}, {"WP-D"}, set())
        self.assertEqual(problems, ["closed.toml: WP-D is not in state.json done"])

    def test_active_wp_missing_from_the_queue_is_reported(self) -> None:
        problems = checker.validate_state(
            {"in_progress": ["WP-Q"], "review": ["WP-R"], "done": []}, set(), {"WP-Q"}
        )
        self.assertIn("state.json: WP-R is in_progress/review but not in the queue", problems)

    def test_active_and_done_at_once_is_reported(self) -> None:
        problems = checker.validate_state(
            {"in_progress": ["WP-D"], "review": [], "done": ["WP-D"]}, {"WP-D"}, {"WP-D"}
        )
        self.assertIn("state.json: WP-D is both active and done", problems)


class CliTests(unittest.TestCase):
    def test_cli_accepts_the_real_registry(self) -> None:
        result = subprocess.run([sys.executable, str(MODULE_PATH)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("closed work packages OK", result.stdout)

    def test_cli_reports_missing_registry(self) -> None:
        result = subprocess.run(
            [sys.executable, str(MODULE_PATH), "--root", "/nonexistent"],
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 1)
        self.assertIn("CLOSED WP:", result.stderr)


if __name__ == "__main__":
    unittest.main()
