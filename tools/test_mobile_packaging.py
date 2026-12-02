#!/usr/bin/env python3
"""M10#5 packaging & CI workflow checks for Android and iOS targets sharing `megi-webview`."""

from pathlib import Path
import unittest
import xml.etree.ElementTree as ET
import yaml


ROOT = Path(__file__).resolve().parent.parent


class MobilePackagingTests(unittest.TestCase):
    def test_android_manifest_gradle_and_kotlin_bridge(self) -> None:
        manifest = ROOT / "build-aux" / "android" / "AndroidManifest.xml"
        gradle = ROOT / "build-aux" / "android" / "build.gradle.kts"
        kt = ROOT / "build-aux" / "android" / "MegiWebViewBridge.kt"
        for p in (manifest, gradle, kt):
            self.assertTrue(p.is_file(), f"missing Android artifact: {p}")

        tree = ET.parse(manifest)
        root_el = tree.getroot()
        self.assertEqual(root_el.attrib.get("package"), "org.megi.browser")

        gradle_text = gradle.read_text(encoding="utf-8")
        self.assertIn("org.megi.browser", gradle_text)
        self.assertIn("arm64-v8a", gradle_text)
        self.assertIn("megi_webview", gradle_text)

        kt_text = kt.read_text(encoding="utf-8")
        self.assertIn("class MegiWebViewBridge", kt_text)
        self.assertIn("onTouch", kt_text)
        self.assertIn("onLifecycle", kt_text)

    def test_ios_plist_swift_package_and_bridge(self) -> None:
        plist = ROOT / "build-aux" / "ios" / "Info.plist"
        pkg = ROOT / "build-aux" / "ios" / "Package.swift"
        swift = ROOT / "build-aux" / "ios" / "MegiWebViewBridge.swift"
        for p in (plist, pkg, swift):
            self.assertTrue(p.is_file(), f"missing iOS artifact: {p}")

        tree = ET.parse(plist)
        self.assertEqual(tree.getroot().tag, "plist")
        self.assertIn("org.megi.browser", plist.read_text(encoding="utf-8"))

        pkg_text = pkg.read_text(encoding="utf-8")
        self.assertIn("MegiWebViewKit", pkg_text)
        self.assertIn(".iOS(.v15)", pkg_text)

        swift_text = swift.read_text(encoding="utf-8")
        self.assertIn("final class MegiWebViewBridge", swift_text)
        self.assertIn("load(url:", swift_text)

    def test_mobile_ci_workflow_covers_android_and_ios_over_megi_webview(self) -> None:
        wf = ROOT / ".github" / "workflows" / "mobile.yml"
        self.assertTrue(wf.is_file(), "missing .github/workflows/mobile.yml")
        data = yaml.safe_load(wf.read_text(encoding="utf-8"))
        jobs = data.get("jobs", {})
        self.assertIn("android", jobs)
        self.assertIn("ios", jobs)
        wf_text = wf.read_text(encoding="utf-8")
        self.assertIn("megi-webview", wf_text)
        self.assertIn("aarch64-linux-android", wf_text)
        self.assertIn("aarch64-apple-ios", wf_text)


if __name__ == "__main__":
    unittest.main()
