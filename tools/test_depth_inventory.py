#!/usr/bin/env python3
"""Unit tests for tools/depth_inventory.py (Python only)."""
from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("depth_inventory.py")
_spec = importlib.util.spec_from_file_location("depth_inventory", MODULE_PATH)
checker = importlib.util.module_from_spec(_spec)
sys.modules["depth_inventory"] = checker
_spec.loader.exec_module(checker)

MANIFEST = {
    "phase": [
        {"id": "M5", "items": ["closed"], "pending": ["Sandbox en 3 SO"]},
        {
            "id": "M6",
            "items": [],
            "pending": ["AVIF/JPEG XL", "Audio y vídeo"],
        },
    ]
}


class BuildEntriesTests(unittest.TestCase):
    def test_only_pending_criteria_become_entries(self) -> None:
        entries = checker.build_entries(MANIFEST)
        self.assertEqual([entry["id"] for entry in entries], ["m5-01", "m6-01", "m6-02"])
        self.assertEqual([entry["gap"] for entry in entries],
                         ["Sandbox en 3 SO", "AVIF/JPEG XL", "Audio y vídeo"])

    def test_verify_command_uses_stable_text_match(self) -> None:
        entry = checker.build_entries(MANIFEST)[0]
        self.assertEqual(
            entry["verify_cmd"],
            "python3 tools/check_milestone.py M5 --match 'Sandbox en 3 SO'",
        )
        self.assertEqual(entry["metric"], "depth_closed")
        self.assertEqual(entry["milestone"], "M5")

    def test_text_with_backticks_is_shell_quoted(self) -> None:
        manifest = {"phase": [{"id": "M10", "pending": ["WebGPU sobre perfil `performance`"]}]}
        command = checker.build_entries(manifest)[0]["verify_cmd"]
        self.assertIn("--match 'WebGPU sobre perfil `performance`'", command)

    def test_malformed_phases_are_skipped(self) -> None:
        entries = checker.build_entries({"phase": ["nope", {"id": ""}, {"id": "M1", "pending": "x"}]})
        self.assertEqual(entries, [])

    def test_blank_pending_text_is_skipped(self) -> None:
        entries = checker.build_entries({"phase": [{"id": "M1", "pending": [" ", ""]}]})
        self.assertEqual(entries, [])


class RenderTests(unittest.TestCase):
    def test_render_is_deterministic_and_toml_safe(self) -> None:
        entries = checker.build_entries(MANIFEST)
        first = checker.render(entries)
        second = checker.render(entries)
        self.assertEqual(first, second)
        self.assertIn("[[entry]]", first)
        self.assertIn('id = "m6-02"', first)
        self.assertIn(json.dumps("Audio y vídeo", ensure_ascii=False), first)
        self.assertTrue(first.startswith("# Inventario"))


class ValidateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "docs/status").mkdir(parents=True)
        (self.root / "docs/work-packages").mkdir(parents=True)
        (self.root / "docs/work-packages/queue").mkdir()
        self.write_progress(MANIFEST)

    def write_progress(self, manifest: dict) -> None:
        body = ""
        for phase in manifest["phase"]:
            body += f'[[phase]]\nid = "{phase["id"]}"\n'
            body += "items = [" + ", ".join(json.dumps(item) for item in phase.get("items", [])) + "]\n"
            body += "pending = [" + ", ".join(json.dumps(item) for item in phase.get("pending", [])) + "]\n\n"
        (self.root / "docs/status/progress.toml").write_text(body, encoding="utf-8")

    def write_inventory(self, body: str) -> None:
        (self.root / "docs/work-packages/depth-inventory.toml").write_text(body, encoding="utf-8")

    def write_queue(self, ids: list[str]) -> None:
        for wid in ids:
            (self.root / f"docs/work-packages/queue/{wid}.toml").write_text(
                f'id = "{wid}"\n', encoding="utf-8"
            )

    def write_state(self, active: list[str]) -> None:
        (self.root / "docs/work-packages/state.json").write_text(
            json.dumps({"in_progress": active, "review": [], "done": []}), encoding="utf-8"
        )

    def test_matching_artifact_and_queue_pass(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root))
        self.write_queue(sorted(checker.expected_ids(self.root)))
        self.assertEqual(checker.validate(self.root), [])

    def test_stale_artifact_is_reported(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root) + "\n[[entry]]\nid = \"old\"\n")
        self.write_queue(sorted(checker.expected_ids(self.root)))
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("is stale", problems[0])

    def test_missing_artifact_is_reported(self) -> None:
        self.assertTrue(checker.validate(self.root)[0].startswith("cannot read"))

    def test_missing_queued_wp_is_reported(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root))
        self.write_queue(["WP-DEPTH-m5-01"])
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 2)
        self.assertTrue(all("missing queued work package" in p for p in problems))

    def test_stale_queued_wp_is_reported(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root))
        self.write_queue(sorted(checker.expected_ids(self.root)) + ["WP-DEPTH-m0-99"])
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("WP-DEPTH-m0-99", problems[0])
        self.assertIn("no longer pending", problems[0])

    def test_owned_stale_wp_is_not_reported_nor_pruned(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root))
        self.write_queue(sorted(checker.expected_ids(self.root)) + ["WP-DEPTH-m0-99"])
        self.write_state(["WP-DEPTH-m0-99"])
        self.assertEqual(checker.validate(self.root), [])
        self.assertEqual(checker.prune(self.root), [])
        self.assertTrue((self.root / "docs/work-packages/queue/WP-DEPTH-m0-99.toml").is_file())

    def test_prune_removes_only_stale_depth_wps(self) -> None:
        self.write_inventory(checker.expected_inventory(self.root))
        self.write_queue(sorted(checker.expected_ids(self.root)) + ["WP-DEPTH-m0-99", "WP-SITE-example"])
        removed = checker.prune(self.root)
        self.assertEqual(removed, ["docs/work-packages/queue/WP-DEPTH-m0-99.toml"])
        self.assertTrue((self.root / "docs/work-packages/queue/WP-SITE-example.toml").is_file())

    def test_unknown_pending_milestone_is_ignored(self) -> None:
        self.write_progress({"phase": [{"id": "", "pending": ["x"]}]})
        self.assertEqual(checker.build_entries({"phase": [{"id": "", "pending": ["x"]}]}), [])


class CliTests(unittest.TestCase):
    def test_write_then_check_round_trips(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs/status").mkdir(parents=True)
            (root / "docs/work-packages/queue").mkdir(parents=True)
            (root / "docs/status/progress.toml").write_text(
                '[[phase]]\nid = "M5"\npending = ["Sandbox"]\n', encoding="utf-8"
            )
            write = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--root", str(root), "--write"],
                capture_output=True, text=True,
            )
            self.assertEqual(write.returncode, 0, write.stderr)
            (root / "docs/work-packages/queue/WP-DEPTH-m5-01.toml").write_text(
                'id = "WP-DEPTH-m5-01"\n', encoding="utf-8"
            )
            check = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--root", str(root), "--check"],
                capture_output=True, text=True,
            )
        self.assertEqual(check.returncode, 0, check.stderr)
        self.assertIn("depth inventory OK", check.stdout)

    def test_check_rejects_a_stale_artifact(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "docs/status").mkdir(parents=True)
            (root / "docs/work-packages/queue").mkdir(parents=True)
            (root / "docs/status/progress.toml").write_text(
                '[[phase]]\nid = "M5"\npending = ["Sandbox"]\n', encoding="utf-8"
            )
            (root / "docs/work-packages/depth-inventory.toml").write_text(
                "[[entry]]\nid = \"old\"\n", encoding="utf-8"
            )
            result = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--root", str(root), "--check"],
                capture_output=True, text=True,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn("DEPTH INVENTORY:", result.stderr)

    def test_cli_accepts_the_real_tree(self) -> None:
        result = subprocess.run(
            [sys.executable, str(MODULE_PATH), "--check"], capture_output=True, text=True
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("depth inventory OK", result.stdout)


if __name__ == "__main__":
    unittest.main()
