"""Unit tests for M11 native OS capability matrix generation and freshness."""
from __future__ import annotations

import unittest

from tools import update_native_matrix as matrix


class NativeMatrixTests(unittest.TestCase):
    def test_measure_matrix_covers_all_six_capabilities(self) -> None:
        rows = matrix.measure_matrix()
        ids = tuple(row["id"] for row in rows)
        self.assertEqual(ids, matrix.CAPABILITIES)

    def test_rendered_toml_and_html_are_valid_and_deterministic(self) -> None:
        rows = matrix.measure_matrix()
        toml_a = matrix.render_toml(rows)
        toml_b = matrix.render_toml(rows)
        self.assertEqual(toml_a, toml_b)
        parsed = matrix.tomllib.loads(toml_a)
        self.assertEqual(len(parsed["capability"]), 6)

        html_text = matrix.render_html(rows)
        self.assertIn("file_picker", html_text)
        self.assertIn("credentials", html_text)

    def test_missing_module_reports_unsupported_on_every_system(self) -> None:
        rows = {row["id"]: row for row in matrix.measure_matrix()}
        for row in rows.values():
            self.assertEqual(set(row["status"]), set(matrix.SYSTEMS))

    def test_absent_source_module_makes_the_capability_unsupported(self) -> None:
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = matrix.measure_matrix(root)
        for row in rows:
            self.assertEqual(row["status"], dict.fromkeys(matrix.SYSTEMS, "unsupported"))

    def test_has_test_matches_only_a_real_fn_definition(self) -> None:
        suite = "fn file_picker_selects() {}\n"
        self.assertTrue(matrix._has_test(suite, "file_picker_selects"))
        self.assertFalse(matrix._has_test("// fn file_picker_selects()\n", "file_picker_selects"))

    def test_stale_outputs_are_reported_and_write_refreshes_them(self) -> None:
        import tempfile
        from pathlib import Path
        from unittest import mock

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            outputs = (root / "matrix.toml", root / "nature.html")
            with mock.patch.object(matrix, "ROOT", root), mock.patch.object(
                matrix, "TOML_OUT", outputs[0]
            ), mock.patch.object(matrix, "HTML_OUT", outputs[1]):
                self.assertEqual(matrix.main(["--check"]), 1, "missing outputs must fail")
                self.assertEqual(matrix.main(["--write"]), 0)
                self.assertEqual(matrix.main(["--check"]), 0, "fresh outputs must pass")


if __name__ == "__main__":
    unittest.main()
