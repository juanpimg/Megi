#!/usr/bin/env python3
"""M5 CI verification tests for the 3-OS sandbox matrix workflow."""

from pathlib import Path
import unittest
import yaml


ROOT = Path(__file__).resolve().parent.parent


class SandboxMatrixWorkflowTests(unittest.TestCase):
    def test_sandbox_matrix_workflow_covers_linux_macos_and_windows(self) -> None:
        wf = ROOT / ".github" / "workflows" / "sandbox-matrix.yml"
        self.assertTrue(wf.is_file(), f"missing {wf}")
        data = yaml.safe_load(wf.read_text(encoding="utf-8"))
        jobs = data.get("jobs", {})
        self.assertIn("sandbox-linux", jobs)
        self.assertIn("sandbox-macos", jobs)
        self.assertIn("sandbox-windows", jobs)
        text = wf.read_text(encoding="utf-8")
        self.assertIn("ubuntu-latest", text)
        self.assertIn("macos-14", text)
        self.assertIn("windows-latest", text)
        self.assertIn("megi-sandbox", text)
        self.assertIn("audit_negative_matrix.py", text)


if __name__ == "__main__":
    unittest.main()
