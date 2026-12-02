# Megi Pre-Release Security & Architecture Audit Dossier

This dossier aggregates every reproducible security, memory-safety, conformance, and process-isolation artifact in the repository for independent third-party review (milestone M9#2, [../../GOVERNANCE.md](../../GOVERNANCE.md)).

## 1. Scope & Reproducible Evidence Summary

| Domain | Verified Invariant | Verification Command / Source |
|---|---|---|
| **Memory Safety** | `#![forbid(unsafe_code)]` enforced across all 19/19 workspace crates (`0` unsafe blocks) | `python3 tools/update_progress.py --check`, `python3 tools/check_arch.py` |
| **Dependency Discipline** | Zero external HTML, CSS, layout, paint, or image-layout engine dependencies | [../../ARCHITECTURE.md](../../ARCHITECTURE.md), `deny.toml` |
| **Renderer Process Sandbox** | Multi-tier isolation (`Linux` Landlock/no-new-privs live E2E; `macOS` Seatbelt SBPL; `Windows` Low-Integrity/Job policy + CI matrix) | `cargo test -p megi-sandbox`, `cargo test -p megi-browser --test sandbox_e2e_tests`, [../negative-matrix.toml](../negative-matrix.toml) |
| **Fuzzing Surface** | 35 libFuzzer/cargo-fuzz harnesses covering HTML, CSS, HTTP/2, H3, URL, PNG, JPEG, GIF, WebP, FLAC, WebM, SDP/RTC | `fuzz/fuzz_targets/*.rs` (validated by `tools/check_fuzz_manifest.py`) |
| **Zero-Allowlist Conformance** | HTML5 Tokenizer `7050/7050`, WPT adopted subset `596/596` (`allowlist = 0`), Test262 subset `13/13` (`allowlist = 0`) | `cargo run --release -p megi-test-harness -- --summary`, `tools/production_gate.py --check-allowlists` |
| **Supply Chain & Signing** | SHA-256 verification, SBOM artifacts, and Sigstore `cosign sign-blob` on release archives | `.github/workflows/release.yml`, `tools/test_release_workflow.py` |

## 2. Threat Model & Verified Controls (T1–T9)

- **T1/T2 Cookie Isolation:** `HttpOnly` and cross-site cookies are withheld from renderer IPC and forged cookie writes from renderer processes are rejected (verified in `crates/browser/tests/ipc_semantic_tests.rs`).
- **T3 Path Traversal & Host Grants:** Parent-owned file grants reject `..`, symlinks, and ungranted paths (`crates/browser/tests/file_grant_tests.rs`).
- **T5/T9 Subprocess Hardening:** Unresponsive renderers trigger deterministic watchdog termination; renderer subprocesses enforce `no_new_privs`, `dumpable=0`, Landlock rules on Linux, Seatbelt SBPL validation on macOS, and Low-Integrity SID (`S-1-16-4096`) policy on Windows.
- **Sync & Extensions Isolation (M10#4):** Extensions enforce MV3 manifest checks, per-extension storage namespaces, and origin consent; Sync payloads use pure-Rust PBKDF2-HMAC-SHA256 + CTR Encrypt-then-MAC (`crates/browser/src/{extensions,sync}`).

## 3. External Auditor Sign-Off Status

- **Repository Preparation:** Complete and reproducible from HEAD using `AGENTS.md` §6 and `tools/production_gate.py`.
- **Remaining Third-Party Attestation:** Independent external firm signature block to be appended upon formal engagement completion.
  - Auditor Organization: *Pending third-party engagement*
  - Reproducibility Check: PASS (all automated gates runnable offline from source)
