#!/usr/bin/env python3
"""Unit tests for tools/check_main_guard.py (Python only)."""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("check_main_guard.py")
_spec = importlib.util.spec_from_file_location("check_main_guard", MODULE_PATH)
checker = importlib.util.module_from_spec(_spec)
sys.modules["check_main_guard"] = checker
_spec.loader.exec_module(checker)

GUARD = 'if __name__ == "__main__":\n    unittest.main()\n'


class ValidateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "tools").mkdir()

    def write(self, name: str, source: str) -> None:
        (self.root / "tools" / name).write_text(source, encoding="utf-8")

    def test_guard_as_last_statement_passes(self) -> None:
        self.write("test_ok.py", "import unittest\n\n\n" + GUARD)
        self.assertEqual(checker.validate(self.root), [])

    def test_class_after_guard_is_reported(self) -> None:
        self.write(
            "test_late.py",
            "import unittest\n\n" + GUARD + "\n\nclass Late(unittest.TestCase):\n    pass\n",
        )
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("test_late.py:", problems[0])
        self.assertIn("ClassDef 'Late'", problems[0])
        self.assertIn("never reaches it", problems[0])

    def test_function_after_guard_is_reported(self) -> None:
        self.write("test_late.py", GUARD + "\n\ndef helper():\n    return 1\n")
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("FunctionDef 'helper'", problems[0])

    def test_every_trailing_statement_is_reported(self) -> None:
        self.write("test_late.py", GUARD + "\nVALUE = 1\nOTHER = 2\n")
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 2)
        self.assertIn("Assign 'VALUE'", problems[0])
        self.assertIn("Assign 'OTHER'", problems[1])

    def test_reversed_comparison_is_still_a_guard(self) -> None:
        self.write(
            "test_ok.py",
            'if "__main__" == __name__:\n    pass\n\nVALUE = 1\n',
        )
        self.assertEqual(len(checker.validate(self.root)), 1)

    def test_module_without_guard_is_ignored(self) -> None:
        self.write("helper.py", "VALUE = 1\n\n\ndef later():\n    return VALUE\n")
        self.assertEqual(checker.validate(self.root), [])

    def test_guard_inside_a_function_does_not_count(self) -> None:
        self.write(
            "test_ok.py",
            "def build():\n"
            '    if __name__ == "__main__":\n'
            "        return 1\n"
            "    return 0\n\n"
            "VALUE = 2\n",
        )
        self.assertEqual(checker.validate(self.root), [])

    def test_syntax_error_is_left_to_check_python_syntax(self) -> None:
        self.write("broken.py", "def (:\n")
        self.assertEqual(checker.validate(self.root), [])

    def test_missing_tools_directory_is_reported(self) -> None:
        self.assertTrue(checker.validate(self.root / "absent")[0].startswith("missing directory"))


class CliTests(unittest.TestCase):
    def test_cli_accepts_the_real_tree(self) -> None:
        result = subprocess.run([sys.executable, str(MODULE_PATH)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("main guards OK", result.stdout)

    def test_cli_rejects_a_guarded_tree_with_trailing_code(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tools").mkdir()
            (root / "tools/test_late.py").write_text(
                GUARD + "\n\nclass Late(unittest.TestCase):\n    pass\n",
                encoding="utf-8",
            )
            result = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--root", str(root)],
                capture_output=True,
                text=True,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn("MAIN GUARD:", result.stderr)
        self.assertIn("Late", result.stderr)


if __name__ == "__main__":
    unittest.main()
