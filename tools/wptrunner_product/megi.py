"""wptrunner product for Megi.

Megi serves W3C WebDriver classic HTTP commands and the BiDi WebSocket upgrade
on one loopback port (`--webdriver-bidi-port`, see
`crates/browser/src/webdriver.rs`), so this product launches the browser binary
itself instead of a separate driver process.

The module follows the wptrunner product contract (`check_args`,
`browser_kwargs`, `executor_kwargs`, `env_options`, a `Browser` subclass). The
contract drifts between wptrunner revisions, so every hook accepts `**kwargs`
and only the stable pieces are relied on. When `wptrunner` is not installed the
module falls back to an offline shim so the unit tests can run anywhere.
"""

from __future__ import annotations

import socket
import subprocess
import time

PRODUCT = "megi"
BROWSER_NAME = "megi"
DEFAULT_PORT = 4444
LOOPBACK = "127.0.0.1"

try:  # A real WPT checkout.
    from wptrunner.browsers.base import Browser, ExecutorBrowser, require_arg

    HAVE_WPTRUNNER = True
except ImportError:  # Offline: unit tests only.
    HAVE_WPTRUNNER = False

    class Browser:  # type: ignore[no-redef]
        """Offline stand-in for `wptrunner.browsers.base.Browser`."""

        init_kwargs: set[str] = set()

        def __init__(self, logger, **kwargs):
            self.logger = logger
            self.kwargs = kwargs

        def settings(self, test):
            return {}

    class ExecutorBrowser:  # type: ignore[no-redef]
        """Offline stand-in for `wptrunner.browsers.base.ExecutorBrowser`."""

        def __init__(self, **kwargs):
            self.kwargs = kwargs

    def require_arg(kwargs, name):  # type: ignore[misc]
        if not kwargs.get(name):
            raise ValueError(f"{name} is a required argument")


def build_command(binary, port=DEFAULT_PORT, extra_args=()):
    """Command line that starts Megi's WebDriver endpoint."""
    return [str(binary), "--webdriver-bidi-port", str(int(port)), *map(str, extra_args)]


def capabilities():
    """WebDriver capabilities matching Megi (W3C WebDriver §7.1)."""
    return {"alwaysMatch": {"browserName": BROWSER_NAME}}


def webdriver_url(port=DEFAULT_PORT):
    """Classic WebDriver HTTP base URL served by Megi."""
    return f"http://{LOOPBACK}:{port}"


def free_port():
    """Reserves an ephemeral loopback port for the browser endpoint."""
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind((LOOPBACK, 0))
        return sock.getsockname()[1]


def wait_for_port(port, timeout=30.0):
    """Waits until Megi accepts connections on `port` (or raises `TimeoutError`)."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection((LOOPBACK, port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.05)
    raise TimeoutError(f"Megi WebDriver did not listen on {LOOPBACK}:{port}")


class MegiBrowser(Browser):
    """Browser object that owns the Megi process serving WebDriver."""

    init_kwargs = {"binary", "webdriver_binary", "webdriver_args", "port", "extra_args"}

    def __init__(
        self,
        logger,
        binary,
        webdriver_binary=None,
        webdriver_args=None,
        port=None,
        extra_args=(),
        **kwargs,
    ):
        self.logger = logger
        self.binary = binary
        # Megi is its own driver; `webdriver_binary` is accepted for CLI symmetry
        # with other products but not launched separately.
        self.webdriver_binary = webdriver_binary
        self.webdriver_args = list(webdriver_args or ())
        self.port = int(port) if port else None
        self.extra_args = tuple(extra_args)
        self.process = None
        self.kwargs = kwargs

    def settings(self, test):
        return {}

    def start(self, group_metadata=None, **kwargs):
        self.port = self.port or free_port()
        command = build_command(
            self.binary, self.port, (*self.extra_args, *self.webdriver_args)
        )
        self.process = subprocess.Popen(command)
        wait_for_port(self.port)

    def stop(self, force=False):
        if self.process is None:
            return
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.process = None

    def cleanup(self):
        self.stop(force=True)

    def pid(self):
        return self.process.pid if self.process is not None else None

    def is_alive(self):
        return self.process is not None and self.process.poll() is None

    def executor_browser(self):
        return ExecutorBrowser, {"webdriver_url": webdriver_url(self.port)}


def check_args(**kwargs):
    """wptrunner hook: Megi needs the browser binary."""
    require_arg(kwargs, "binary")


def browser_kwargs(logger, test_type, run_info_data, config, **kwargs):
    """wptrunner hook: keyword arguments forwarded to `MegiBrowser`."""
    return {
        "binary": kwargs.get("binary"),
        "webdriver_binary": kwargs.get("webdriver_binary"),
        "webdriver_args": kwargs.get("webdriver_args"),
        "port": kwargs.get("webdriver_port") or kwargs.get("port"),
        "extra_args": tuple(kwargs.get("binary_args") or ()),
    }


def executor_kwargs(logger, test_type, test_worker_url, server_config, kwargs):
    """wptrunner hook: executor configuration including Megi capabilities."""
    result = {}
    try:
        from wptrunner.executors.base import executor_kwargs as base_executor_kwargs
    except ImportError:
        base_executor_kwargs = None
    if base_executor_kwargs is not None:
        try:
            result = dict(base_executor_kwargs(test_type, server_config, **kwargs))
        except TypeError:
            # wptrunner changed the signature: keep the minimal stable subset.
            result = {}
    result["capabilities"] = capabilities()
    result["close_after_done"] = True
    return result


def env_options():
    """wptrunner hook: the harness only needs a loopback server."""
    return {"server_host": LOOPBACK}


def update_properties():
    """wptrunner hook: run_info properties this product contributes."""
    return {"product": PRODUCT, "browserName": BROWSER_NAME}
