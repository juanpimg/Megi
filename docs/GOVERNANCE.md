# Megi Governance

## Maintainers and bus factor

Megi is maintained by the core engineering team. To keep the bus factor above 1,
every production change must be reviewable by at least two maintainers, and the
release process (`.github/workflows/release.yml`) is the single source of truth
for shipping artifacts.

## Review and merge policy

- Changes land through pull requests against `main`.
- The conformance gate (`tools/check_conformance.py`), the audit ledger
  (`tools/check_parity_ledger.py`) and the production gate
  (`tools/production_gate.py`) must be green before merge.
- Milestones close only when their `pending` list in `docs/status/progress.toml`
  is empty, as enforced by `tools/check_milestone.py`.

## Security reporting

See `SECURITY.md` for vulnerability disclosure. Security-sensitive changes
require sign-off from two maintainers.

## Release ownership

Releases are cut from `main` only, after `production_gate --strict` passes on
the target commit. Signed artifacts (cosign) are published by the release
workflow.
