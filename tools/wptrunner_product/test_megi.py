"""Offline unit tests for the Megi wptrunner product.

wptrunner is not vendored here, so `megi.py` falls back to a minimal shim of
`wptrunner.browsers.base`; these tests exercise that shim (and one test reloads
the module against a fake `wptrunner` package to check the real import path).
"""

from __future__ import annotations

import importlib
import logging
import sys
import types
import unittest
from unittest import mock

import megi


class FakeProcess:
    """Minimal `subprocess.Popen` stand-in."""

    def __init__(self, command):
        self.command = command
        self.pid = 4321
        self.returncode = None
        self.terminated = False
        self.killed = False

    def poll(self):
        return self.returncode

    def terminate(self):
        self.terminated = True
        self.returncode = -15

    def wait(self, timeout=None):
        return self.returncode

    def kill(self):
        self.killed = True
        self.returncode = -9


class ProductSurfaceTests(unittest.TestCase):
    def test_build_command_starts_webdriver_on_the_requested_port(self):
        self.assertEqual(
            megi.build_command("/bin/megi-native", 4444),
            ["/bin/megi-native", "--webdriver-bidi-port", "4444"],
        )
        self.assertEqual(
            megi.build_command("/bin/megi-native", 9999, ("--title", "wpt")),
            [
                "/bin/megi-native",
                "--webdriver-bidi-port",
                "9999",
                "--title",
                "wpt",
            ],
        )

    def test_capabilities_match_megi_browser_name(self):
        self.assertEqual(
            megi.capabilities(), {"alwaysMatch": {"browserName": "megi"}}
        )

    def test_webdriver_url_is_loopback(self):
        self.assertEqual(megi.webdriver_url(4444), "http://127.0.0.1:4444")

    def test_free_port_is_a_valid_ephemeral_port(self):
        port = megi.free_port()
        self.assertGreater(port, 0)
        self.assertLess(port, 65536)

    def test_check_args_requires_a_binary(self):
        megi.check_args(binary="/bin/megi-native")
        with self.assertRaises(ValueError):
            megi.check_args()

    def test_browser_kwargs_forward_runner_configuration(self):
        kwargs = megi.browser_kwargs(
            logging.getLogger("test"),
            "testharness",
            {},
            None,
            binary="/bin/megi-native",
            webdriver_args=["--window-size", "800,600"],
            port=1234,
            binary_args=["--no-ipc-render"],
        )
        self.assertEqual(kwargs["binary"], "/bin/megi-native")
        self.assertEqual(kwargs["port"], 1234)
        self.assertEqual(kwargs["webdriver_args"], ["--window-size", "800,600"])
        self.assertEqual(kwargs["extra_args"], ("--no-ipc-render",))

    def test_executor_kwargs_add_capabilities_without_wptrunner(self):
        kwargs = megi.executor_kwargs(
            logging.getLogger("test"), "testharness", "http://127.0.0.1/wpt", {}, {}
        )
        self.assertEqual(kwargs["capabilities"], megi.capabilities())
        self.assertTrue(kwargs["close_after_done"])

    def test_env_options_and_properties(self):
        self.assertEqual(megi.env_options()["server_host"], "127.0.0.1")
        self.assertEqual(megi.update_properties()["product"], "megi")

    def test_browser_starts_the_binary_and_exposes_the_endpoint(self):
        logger = logging.getLogger("test")
        with (
            mock.patch.object(
                megi.subprocess,
                "Popen",
                side_effect=lambda command: FakeProcess(command),
            ) as popen,
            mock.patch.object(megi, "wait_for_port") as wait,
        ):
            browser = megi.MegiBrowser(logger, binary="/bin/megi-native", port=45123)
            browser.start()
            popen.assert_called_once_with(
                ["/bin/megi-native", "--webdriver-bidi-port", "45123"]
            )
            wait.assert_called_once_with(45123)
            self.assertTrue(browser.is_alive())
            self.assertEqual(browser.pid(), 4321)
            executor_browser, kwargs = browser.executor_browser()
            self.assertIs(executor_browser, megi.ExecutorBrowser)
            self.assertEqual(kwargs["webdriver_url"], "http://127.0.0.1:45123")
            browser.stop()
            self.assertFalse(browser.is_alive())

    def test_browser_without_a_process_is_harmless_to_stop(self):
        browser = megi.MegiBrowser(logging.getLogger("test"), binary="/bin/megi-native")
        browser.stop()
        self.assertFalse(browser.is_alive())
        self.assertIsNone(browser.pid())


class RealWptrunnerImportTests(unittest.TestCase):
    """`megi.py` must use the real base classes when wptrunner is importable."""

    def test_module_subclasses_the_installed_browser_base(self):
        package = types.ModuleType("wptrunner")
        package.__path__ = []
        browsers = types.ModuleType("wptrunner.browsers")
        browsers.__path__ = []
        base = types.ModuleType("wptrunner.browsers.base")

        class FakeBrowser:
            init_kwargs = set()

        class FakeExecutorBrowser:
            pass

        def fake_require_arg(kwargs, name):
            if not kwargs.get(name):
                raise ValueError(f"{name} is required")

        base.Browser = FakeBrowser
        base.ExecutorBrowser = FakeExecutorBrowser
        base.require_arg = fake_require_arg

        fakes = {
            "wptrunner": package,
            "wptrunner.browsers": browsers,
            "wptrunner.browsers.base": base,
        }
        with mock.patch.dict(sys.modules, fakes):
            reloaded = importlib.reload(megi)
            try:
                self.assertTrue(reloaded.HAVE_WPTRUNNER)
                self.assertTrue(issubclass(reloaded.MegiBrowser, FakeBrowser))
                self.assertIs(reloaded.ExecutorBrowser, FakeExecutorBrowser)
            finally:
                for name in fakes:
                    sys.modules.pop(name, None)
                importlib.reload(megi)


if __name__ == "__main__":
    unittest.main()
