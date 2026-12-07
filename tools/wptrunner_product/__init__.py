"""wptrunner product module for Megi.

`megi.py` is a drop-in `wptrunner.browsers` product: it launches the Megi
binary with its WebDriver port and hands wptrunner the classic HTTP/BiDi
endpoint Megi serves on loopback (see `crates/browser/src/webdriver.rs`).

wptrunner only imports products from its own package, so expose the module by
copying (or symlinking) it into a WPT checkout:

    cp tools/wptrunner_product/megi.py \
       "$WPT/tools/wptrunner/wptrunner/browsers/megi.py"

Then run (the exact invocation, also printed by `tools/wpt_upstream.py
--dry-run`):

    "$WPT/wpt" run --product megi \
        --binary target/debug/megi-native \
        --test-types testharness \
        --metadata target/wpt-meta \
        --no-manifest-download --no-manifest-update \
        --log-wptreport target/wptreport.json \
        dom/

`megi.py` imports `wptrunner.browsers.base` when it is available and falls
back to a tiny offline shim otherwise, so `test_megi.py` runs without wpt:

    python3 -m unittest discover -s tools/wptrunner_product
"""
