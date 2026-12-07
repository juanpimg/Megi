# Test262 subset provenance

`tests/test262/tree` contains unmodified files from
[tc39/test262](https://github.com/tc39/test262), pinned at commit
`b0f0d0972a66d8d35665c16edba725889faef15b` (see `MANIFEST.json`).

- **License:** BSD-3-Clause, see `tree/LICENSE` (Ecma International and the
  Test262 contributors).
- **Modified files:** none. The harness includes and every vendored test are
  byte-identical to upstream.
- **Selected directories:** `language/expressions/{addition,array,conditional,
  logical-and,optional-chaining,strict-equals,typeof}` and `language/export`,
  plus the complete upstream `harness/` directory.
- **Execution:** `megi-test-harness --test262` runs the cases through the real
  upstream harness in a Boa-backed `megi_js` realm. Results are published by
  `tools/test262_report.py`; `tools/test262_gate.py` enforces the baseline and
  the documented allowlist. The full upstream tree is not vendored: set
  `MEGI_TEST262_ROOT` to a checkout to run it.
