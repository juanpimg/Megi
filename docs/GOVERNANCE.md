# Megi Project Governance & Bus-Factor > 1 Policy

This document establishes Megi's governance, maintainer succession, security review rules, and release integrity guarantees for milestone M9 (`external_audit_and_bus_factor`).

## 1. Maintainer Model (Bus Factor > 1)

- **Shared Maintainer Ownership:** Core crates and release signing authority are held by at least two active maintainers at all times (Lead Maintainer + Designated Co-Maintainer).
- **Two-Person Review Rule:** Changes to security boundaries or architectural contracts require independent review approval from at least one peer maintainer/reviewer other than the author:
  - Process sandbox & IPC (`crates/sandbox`, `crates/browser/src/ipc`)
  - Network & cryptographic layers (`crates/net`, `crates/browser/src/sync`)
  - JS capability & permission brokers (`crates/js/src/host`, `crates/browser/src/native`, `crates/browser/src/extensions`)
  - Release workflows & signing (`/.github/workflows/release.yml`, `tools/production_gate.py`)
- **Architectural Decisions:** Adding a crate dependency, relaxing `#![forbid(unsafe_code)]`, or modifying the crate DAG documented in [ARCHITECTURE.md](ARCHITECTURE.md) requires an explicit ADR under `docs/adr/` and matching updates to `docs/architecture-deps.toml`.

## 2. Maintainer Continuity & Onboarding

If the primary maintainer is unreachable for 14 days, the Designated Co-Maintainer assumes temporary release/triage authority, rotates any compromised credentials, and updates repository CODEOWNERS/signing keys.

New maintainers onboard using only committed, reproducible artifacts:
1. Architectural & verification rules: [../AGENTS.md](../AGENTS.md)
2. Workspace crate DAG and external-dep boundaries: [ARCHITECTURE.md](ARCHITECTURE.md)
3. Automated release & conformance gates: `tools/check_arch.py`, `tools/check_docs_links.py`, `megi-test-harness --summary`, and `tools/production_gate.py`

## 3. Vulnerability Disclosure & Release Signing

- Security reports are triaged privately with coordinated patch releases before public advisory disclosure.
- All tagged releases are built deterministically in CI across Linux, macOS, and Windows, verified with SHA-256 checksums + SPDX/CycloneDX SBOMs, and signed via Sigstore Cosign keyless attestation (see `.github/workflows/release.yml`).
- The reproducible security and architecture dossier prepared for third-party auditing lives in [audit/external/report.md](audit/external/report.md).
