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


if __name__ == "__main__":
    unittest.main()
