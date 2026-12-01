#!/usr/bin/env python3
"""Unit tests for tools/check_python_syntax.py (Python only)."""
from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
import tokenize
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).with_name("check_python_syntax.py")
_spec = importlib.util.spec_from_file_location("check_python_syntax", MODULE_PATH)
checker = importlib.util.module_from_spec(_spec)
sys.modules["check_python_syntax"] = checker
_spec.loader.exec_module(checker)


class ValidateTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "tools").mkdir()

    def test_valid_modules_pass(self) -> None:
        (self.root / "tools/a.py").write_text("x = 1\n", encoding="utf-8")
        self.assertEqual(checker.validate(self.root), [])

    def test_syntax_error_is_reported(self) -> None:
        (self.root / "tools/broken.py").write_text("def (:\n", encoding="utf-8")
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertTrue(problems[0].startswith("broken.py:"))

    def test_backslash_inside_an_fstring_expression_is_reported(self) -> None:
        # PEP 701 lifted this in 3.12; the CI runner is 3.11 and raises (#2455).
        (self.root / "tools/f.py").write_text(
            'x = f"| {value.replace(chr(124), \'\\\\|\')} |"\n', encoding="utf-8"
        )
        problems = checker.validate(self.root)
        self.assertEqual(len(problems), 1)
        self.assertIn("cannot include a backslash", problems[0])

    def test_backslash_in_literal_fstring_text_is_allowed(self) -> None:
        (self.root / "tools/g.py").write_text('x = f"a\\\\nb {value}"\n', encoding="utf-8")
        self.assertEqual(checker.validate(self.root), [])

    def test_replacement_field_scan_ignores_escaped_braces(self) -> None:
        # `{{` and `}}` stay literal text, so a backslash next to them is fine on 3.11.
        self.assertFalse(checker.backslash_in_replacement_field('f"a\\n {{not a field}}"'))
        self.assertTrue(
            checker.backslash_in_replacement_field('f"{value.replace(chr(124), \\"|\\")}"')
        )

    def test_the_gate_reads_both_token_layouts(self) -> None:
        # 3.12+ splits f-strings into FSTRING_* tokens; 3.11 hands over one STRING token.
        # `getattr` guards keep the 3.11 runner from raising on the attribute itself.
        if not hasattr(tokenize, "FSTRING_START"):
            self.assertIsNone(checker._FSTRING_START, "3.11 must not read the attribute")
        else:
            self.assertIsNotNone(checker._FSTRING_START)
        source = 'x = f"| {value.replace(chr(124), \'\\\\|\')} |"\n'
        self.assertEqual(len(checker.fstring_escape_problems(source, "h.py")), 1)
        self.assertEqual(checker.fstring_escape_problems('x = f"{v}"\n', "i.py"), [])
        self.assertEqual(checker.fstring_escape_problems('x = f"a\\\\n {v}"\n', "j.py"), [])
        # A plain string that only *contains* f-string text is not an f-string.
        self.assertEqual(checker.fstring_escape_problems(
            'y = \'f"{v.replace(1, 2)}"\'\n', "k.py"), [])

    def test_missing_tools_directory_is_reported(self) -> None:
        self.assertTrue(checker.validate(self.root / "absent")[0].startswith("missing directory"))

    def test_empty_tools_directory_is_reported(self) -> None:
        self.assertEqual(checker.validate(self.root), ["no tools/*.py files found"])


class CliTests(unittest.TestCase):
    def test_cli_accepts_the_real_tree(self) -> None:
        result = subprocess.run([sys.executable, str(MODULE_PATH)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("python syntax OK", result.stdout)

    def test_cli_rejects_a_broken_tree(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tools").mkdir()
            (root / "tools/bad.py").write_text("if:\n", encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(MODULE_PATH), "--root", str(root)],
                capture_output=True,
                text=True,
            )
        self.assertEqual(result.returncode, 1)
        self.assertIn("SYNTAX:", result.stderr)


if __name__ == "__main__":
    unittest.main()
