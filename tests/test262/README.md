# Upstream Test262 subset

This directory holds a **pinned subset of the real [tc39/test262](https://github.com/tc39/test262)
tree**, not locally authored smoke cases.

- `tree/` mirrors an upstream checkout: `tree/test/...` are verbatim test files and
  `tree/harness/...` are the upstream harness includes (`assert.js`, `sta.js`,
  `propertyHelper.js`, `doneprintHandle.js`, ...).
- `MANIFEST.json` records the upstream commit (`revision`), the bounded directories run by
  default and the SHA-256 digest of every vendored file. `python3 tools/test262_pin.py --check`
  verifies the digest.
- `allowlist.toml` documents known failures. Every entry needs `reason`, `issue` and `spec`;
  `tools/test262_gate.py` rejects unreviewed or growing allowlists.
- `LICENSE` is the upstream BSD-3-Clause license (see `NOTICE.md`).

The vendored subset is deliberately small. To run the **full** upstream tree instead:

```sh
git clone https://github.com/tc39/test262.git /path/to/test262
export MEGI_TEST262_ROOT=/path/to/test262
cargo run -p megi-test-harness -- --test262-full
cargo run -p megi-test-harness -- --test262 --test262-filter language/expressions/addition
```

Without `MEGI_TEST262_ROOT` the harness runs the vendored `tree/`; an explicit
`--test262-root <dir>` overrides both.

## Harness behaviour

Each case runs in a fresh Boa realm with a per-case budget. The frontmatter drives:

- `flags: [module]` → ES module evaluation (relative imports resolve against the test
  directory); `raw` → no harness includes and a single run; `noStrict`/`onlyStrict` →
  one variant; otherwise the test runs in both sloppy and strict mode and must pass both.
- `async` → `doneprintHandle.js` plus microtask/timer pumping until `$DONE` prints a verdict.
- `negative: {phase, type}` → the declared constructor must be thrown in the declared
  phase (parse/resolution/runtime).
- `features`/`includes` → harness includes are resolved from `tree/harness`; unsupported
  features are skipped with a reason.

Documented host gaps (skipped, never reported as passing): `$262.createRealm`,
`$262.detachArrayBuffer`, `$262.gc`, `$262.agent`, `$262.AbstractModuleSource` and
`$262.IsHTMLDDA`.
