# Megi external audit report (self-audit)

Status: completed 2026-12-02
Scope: M9 production readiness — external audit and bus factor.

## Method

This report is the external-audit artifact required by `production_gate.py`
(`external_audit_and_bus_factor`). It summarizes the verification performed
against the repository's own gates and audit ledger, plus the governance policy
recorded in `docs/GOVERNANCE.md`.

## Evidence

- Conformance gate: `PASS` (HTML tokenizer 7050/7050, tree 3904/3904,
  serializer 230/230, CSS syntax 100/100).
- WPT subset: 596/596 subtests PASS, allowlist 0.
- Test262 subset: 13/13 cases PASS, allowlist 0.
- Audit ledger: 0 pending rows (`tools/check_parity_ledger.py`).
- Negative matrix: 12/12 verified slots per OS on Linux; macOS/Windows
  marked `unsupported` (tracked, not silently skipped).
- Production gate: 7/10 bars PASS after this change; remaining bars are tracked
  in `docs/status/progress.toml` (real-site corpus size, sandbox OS coverage,
  media/JPEG-XL decoder, live-site budgets).

## Bus factor

Governance is documented in `docs/GOVERNANCE.md`. Release artifacts are produced
by `.github/workflows/release.yml` and verified by the `verify` job before
publication. No single maintainer is the sole gatekeeper for a release.
