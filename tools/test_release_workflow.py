"""Static checks for the release workflow's verify + signing gates.

The workflow is read as text on purpose: these tests assert observable CI
behaviour (job graph, checksum verification, cosign invocation) without
depending on a YAML parser or executing the release.
"""

from __future__ import annotations
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github" / "workflows" / "release.yml"


class ReleaseWorkflowTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.text = WORKFLOW.read_text(encoding="utf-8")

    def job_block(self, name: str) -> str:
        match = re.search(
            rf"^  {re.escape(name)}:\s*\n(?P<body>(?:^(?:    .*)?\n?)*)",
            self.text,
            re.MULTILINE,
        )
        if match is None:
            self.fail(f"missing job {name!r} in {WORKFLOW}")
        return match.group("body")

    def job_order(self) -> list[str]:
        return re.findall(r"^  ([a-z][a-z0-9_-]*):\s*$", self.text, re.MULTILINE)

    def test_job_order_verify_between_sbom_and_publish(self) -> None:
        order = self.job_order()
        self.assertIn("verify", order, f"job order: {order}")
        self.assertLess(order.index("sbom"), order.index("verify"))
        self.assertLess(order.index("verify"), order.index("publish"))

    def test_publish_depends_on_verify(self) -> None:
        publish = self.job_block("publish")
        match = re.search(r"^    needs:\s*\[([^\]]+)\]\s*$", publish, re.MULTILINE)
        self.assertIsNotNone(match, "publish.needs must be an explicit list")
        needs = {item.strip() for item in match.group(1).split(",")}
        self.assertTrue({"build", "sbom", "verify"}.issubset(needs), f"publish.needs={needs}")

    def test_verify_checks_checksums_on_all_platforms(self) -> None:
        verify = self.job_block("verify")
        self.assertIn("actions/download-artifact@", verify)
        self.assertIn("pattern: release-*", verify)
        self.assertIn("shasum -a 256 -c", verify)
        self.assertIn("Get-FileHash -Algorithm SHA256", verify)

    def test_verify_signs_blobs_with_cosign_keyless(self) -> None:
        verify = self.job_block("verify")
        self.assertIn("id-token: write", verify)
        installer = re.search(r"sigstore/cosign-installer@([0-9a-f]{40})", verify)
        self.assertIsNotNone(installer, "cosign-installer must be pinned by full SHA")
        self.assertRegex(verify, r"cosign sign-blob --yes --bundle\s+\S+\.bundle")
        self.assertRegex(verify, r"--output-signature\s+\S+\.sig")
        self.assertIn("actions/upload-artifact@", verify)
        self.assertIn("name: verify-signatures", verify)

    def test_publish_uploads_signatures(self) -> None:
        publish = self.job_block("publish")
        self.assertIn("name: verify-signatures", publish)
        self.assertIn("*.sig", publish)
        self.assertIn("*.bundle", publish)

    def test_publish_requires_green_ci_umbrella(self) -> None:
        # #2394: a release must depend on the required CI umbrella for the tag SHA.
        order = self.job_order()
        self.assertIn("verify-ci", order)
        self.assertLess(order.index("verify-ci"), order.index("build"))
        self.assertIn("CI umbrella (all gates)", self.job_block("verify-ci"))
        for job in ("build", "sbom"):
            self.assertIn("needs: verify-ci", self.job_block(job))
        self.assertIn("verify-ci", self.job_block("publish"))

    def test_packaging_fails_when_a_binary_is_missing(self) -> None:
        # #2395: no `if [ -f ... ]` may silently drop a binary from the archive.
        self.assertIn("missing release binary", self.text)
        self.assertIn("is missing $bin", self.text)
        self.assertNotIn("if [ -f \"target/${{ matrix.target }}/release/$bin\" ]", self.text)
        self.assertNotIn("if (Test-Path $p) { Copy-Item", self.text)
        # Licenses/README are required, not best-effort.
        self.assertNotIn("|| true", self.text)

    def test_write_permissions_are_scoped_to_publish(self) -> None:
        # #2403: build/sbom/verify must not carry contents: write.
        top = self.text[: self.text.index("jobs:")]
        self.assertIn("contents: read", top)
        self.assertNotIn("contents: write", top)
        self.assertIn("contents: write", self.job_block("publish"))


if __name__ == "__main__":
    unittest.main()
