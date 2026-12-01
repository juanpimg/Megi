# Performance, Stability and Release Findings (Phase G)

Audit scope: `docs/PERFORMANCE.md` (r36 baseline), `docs/status/real-sites.json` (live release run 2026-12-01), `crates/bench`, `fuzz/`, `.github/workflows/*`, `tools/real_site_check.py`, `crates/core` arena memory, `crates/render` budgets. No code changes. HEAD `411fbba1` (audit baseline `a080249` for r36).

## 1. Executive summary

- **Benchmarks**: r36 reports `TOTAL 821,380 ms` (81 rows) and legacy `TOTAL 346,488 ms` (19 rows), all budget rows green with margin (`docs/PERFORMANCE.md` §3, §11). The numbers are **not reproducible across machines** and the r36 window ran at load 8.1–13.0; one discarded pass reached `1,322,919 ms`. CI reruns 3 passes on `ubuntu-24.04` and compares with a 20%/0.5 ms gate (`bench.yml`).
- **Memory**: `Document::estimate_bytes` (`crates/core/src/document.rs:129-158`) is an arena-capacity estimate for anti-DoS budgets, not allocator accounting; `about:memory`, `about:performance` and `about:crashes` render `unavailable` (`crates/browser/src/pages/about.rs:55-62`). No long-session leak tests were found; Boa GC is not driven by Megi and LSan is disabled for `js_eval`/`js_module`.
- **Stability**: the live release sweep covers **26 sites** (not the 100 required by M9): 11 `PASS`, 15 `DEGRADADO`, 4 console errors, 5 images failed, 4 scripts failed (`docs/status/real-sites.json`). Budget breaches are the dominant failure mode (11 of 15 degraded sites).
- **Release**: SBOM (`cargo-cyclonedx`, validated by `tools/check_sbom.py`), sha256 checksums and keyless cosign `sign-blob` bundles are implemented in `release.yml`. Cross-compilation is limited to 3 targets; no SLSA/provenance, no reproducible-build verification, MSRV `1.91` (`Cargo.toml:28`) is declared but not exercised in CI, which uses `1.99.1`.
- **Fuzzing**: 35 targets pass `check_fuzz_manifest.py`; nightly/soak workflows exist, but no crash artifacts or published run results are committed; evidence is retained 14 days as Actions artifacts.
- **Ladybird performance comparison**: not possible numerically in this audit (no Ladybird benchmark data or shared corpus in repo). Conceptual gaps remain: single process, no separate compositor, CPU raster, Boa interpreter without JIT.

## 2. Benchmark findings

### 2.1 Reproducibility and noise

- **B1 (P2) – Baseline captured on a loaded machine**: r36 ran at load 8.1–13.0 with browser/editor active; r32 ran at 1.69–1.83. `docs/PERFORMANCE.md` states absolute r36 values are not 1:1 comparable to r32 and valid comparison is per-row or A/B intercalated. Evidence: `docs/PERFORMANCE.md:6-19`, `:39-40`.
- **B2 (P2) – Discarded outlier**: a previous r36 batch at load 25 reached `TOTAL 1 322,919 ms` and was discarded; 7 new passes were run. Evidence: `docs/PERFORMANCE.md:18-19`.
- **B3 (P2) – Showcase rows are stale**: §11 marks `showcase render CLI` (25.37 ms) and `shell headless showcase` (26.28 ms) as r32 values “sin re-medir” because those CLI paths were not changed in r33–r36. Evidence: `docs/PERFORMANCE.md:267-268`.
- **B4 (P2) – Fallback measurer**: layout and pipeline benchmarks use a fallback font measurer, not production font metrics; showcase numbers also come from r32. Evidence: `docs/PERFORMANCE.md` header limitations (compressed summary).
- **B5 (P1) – No cross-machine baseline**: CI baseline is the same local hardware class? Actually CI runs Ubuntu runners; baseline is i7-12700H/CachyOS. `bench_compare.py` only fails when a row grows >20% and >0.5 ms, so small regressions on fast rows can pass. Evidence: `bench.yml:66-90`, `tools/bench_compare.py` (referenced).
- **B6 (P3) – No published Ladybird numbers**: no direct comparison data exists; only conceptual matrix in `docs/AUDIT-PLAN.md` §5.

### 2.2 Budget verdict (r36)

All declared budgets pass with margin (`docs/PERFORMANCE.md:262-273`):

| Row | r36 | Budget | Margin |
|---|---:|---:|---:|
| `pipeline/html-to-png` | 110.12 ms | ≤140 | 29.88 ms |
| `layout/realistic-1mb` | 35.76 ms | ≤45 | 9.24 ms |
| `css/resolve-styles-10k` | 12.85 ms | ≤35 | 22.15 ms |
| `paint/build-display-list` | 8.97 ms | ≤25 | 16.03 ms |
| `html/realistic-1mb` | 17.87 ms | ≤100 | 82.13 ms |
| `image/decode-png` | 2.55 ms | ≤6.6 (focus) | 4.05 ms |
| `render/html-to-png` | 7.61 ms | ≤20 (proposed) | 12.39 ms |

Finding: budgets are conservative and all pass even under high load, but they are **microbenchmarks on synthetic fixtures**, not end-to-end page budgets. The only real-page performance gate is the 3 s total budget in `crates/render/src/pipeline/budget.rs:20-24`.

### 2.3 DoS/performance budgets in the render pipeline

`PerformanceBudget` defaults (`crates/render/src/pipeline/budget.rs:19-27`):

- `total = 3 s`
- `styles_pre_script = 200 ms`
- `images = 500 ms`
- `backgrounds = 500 ms`

Breaches are reported as warnings, not failures (`budget.rs:47-80`). Real-site sweep shows 11 of 15 degraded sites breach at least one budget, mostly `total` (6 sites only `perf_budget`).

## 3. Memory findings

### 3.1 Arena estimate

- `Document::estimate_bytes` (`crates/core/src/document.rs:129-158`) sums:
  - `size_of::<Self>()`
  - `nodes.capacity() * size_of::<Node>()`
  - `generations`, `occupied`, `free_list` capacities
  - adopted style sheet array + `AdoptedStyleSheet::estimate_bytes`
  - `defined_custom_elements` name capacities
  - `node_payload_bytes(node)` for occupied slots (`crates/core/src/lib.rs:238-261`)
- `node_payload_bytes` accounts Text/Comment capacity, Doctype ids, PI target/data, Element local_name/prefix/attributes (capacity × `size_of::<Attribute>()` plus name/value/prefix) (`crates/core/src/lib.rs:239-261`).
- **M1 (P2)**: estimate is explicitly approximate and excludes allocator overhead, children vectors (slots are counted via arena capacity), potential `HashMap`/`BTreeMap` overhead for `defined_custom_elements` if not a Vec, and any non-DOM caches (style, layout, paint). It is suitable for anti-DoS gating, not for `about:memory`.
- **M2 (P1)**: no live memory diagnostics in product: `about:memory`, `about:performance`, `about:crashes` all return `about_unavailable_body` (`crates/browser/src/pages/about.rs:55-62`). There is no way for users or tests to observe memory use.

### 3.2 Leaks and long sessions

- Arena reuse is implemented (free list; fragment parse frees slots: `crates/html/src/tree_builder/fragment.rs:91`), and clone failure does not leak slots (`crates/core/tests/gap_api.rs:95`, `crates/core/src/clone.rs:367`).
- **M3 (P1)**: no long-session or repeated-navigation leak tests were found. Search found leak-related tests only for CSS cascade, clone slots, and security, not session lifecycle (`grep "leak"` across crates).
- **M4 (P2)**: paint path intentionally leaks a layout result by design in at least one place (commented); needs review but not identified as a user-visible leak in this audit.
- **M5 (P2)**: Boa GC is not explicitly invoked or tuned by Megi. `__megi_listeners` is rooted to keep `JsValue`s reachable (`events.rs` per compressed notes). Boa 0.22 (annex-b) is used; no JIT.

### 3.3 Fuzz sanitizer leak detection

- LSan is disabled for `js_eval` and `js_module` because Boa leaks ~56 bytes once per process (`fuzz-nightly.yml` matrix comments). This is documented as a third-party one-time allocation, but it means those two targets do not detect leaks. Evidence: `.github/workflows/fuzz-nightly.yml` js_eval/js_module matrix entries.

## 4. Stability and real-site findings

### 4.1 Sweep corpus and results

- Corpus: 26 sites defined in `real_sites.toml` (live run 2026-12-01, release profile): 11 `PASS`, 15 `DEGRADADO`, 0 blank pages (`docs/status/real-sites.json`).
- Totals: 4 console errors, 5 images failed, 4 scripts failed.
- Degradation breakdown:
  - 6 sites: performance budget only (`rust`, `lobsters`, `wikipedia_svg`, `archlinux`, `rust_blog`, `pjrc_store`)
  - 2 sites: JS error + performance budget (`adafruit`, `inter_fonts`)
  - 1 site: JS error + resource cap + performance budget (`iana_tld`)
  - 1 site: SVG render + performance budget (`sqlite_lang`)
  - 1 site: image format + virtual time + performance budget (`phoronix`)
  - 1 site: virtual time only (`jim_nielsen`)
  - 1 site: virtual time + performance budget (`spacejam`)
  - 1 site: other + performance budget (`daringfireball`)
  - 1 site: JS error + other (`rust_book`)

### 4.2 Stability gaps vs. M9 bar

- **S1 (P1)**: M9 requires 100/100 sites; current corpus is 26 sites and 11/26 pass. The audit plan’s real-site sweep asks for top 100 (`docs/AUDIT-PLAN.md` §6.6).
- **S2 (P1)**: Snapshot mode is not self-contained: snapshot HTML lacks CSS/JS/images, so live mode is required for meaningful budgets; live-only sites are skipped in snapshot mode (compressed notes).
- **S3 (P2)**: `real_site_check.py` classifies `PASS/DEGRADADO/PÁGINA EN BLANCO` and treats budgets as warnings, not failures, in snapshot mode; live mode enforces budgets but still records degraded sites as non-fatal. Evidence: `tools/real_site_check.py`.
- **S4 (P2)**: Console errors are few (4 total) but include a JS `TypeError` on `iana_tld` plus resource-cap breach; script failures (4) indicate JS module/top-level-await or fetch issues on some sites.
- **S5 (P2)**: No crash/hang triage artifacts are committed; fuzz artifacts are retained 14 days and no published run results exist in repo.

### 4.3 Fuzzing status

- 35 targets, all corpus dirs present (`python3 tools/check_fuzz_manifest.py` → `fuzz manifest OK (35 targets)`).
- Nightly: build gate on PR/push; scheduled runs 10 critical targets × 600 s and 25 × 300 s; UBSan smoke 120 s on 6 targets; corpus cache; ASan enabled. Evidence: `.github/workflows/fuzz-nightly.yml`.
- Soak: weekly Saturday, 4 shards, 5 h default, optional self-hosted 24 h. Evidence: `.github/workflows/fuzz-soak.yml`.
- **F1 (P2)**: No published fuzz run results or crash triage in repo; only workflow definitions and corpus. Claims of “no published runs” are accurate.
- **F2 (P2)**: Differential fuzzing against `html5ever`/`cssparser` (oracles) is planned but not evidenced in targets; mutation testing target (≥80% mutants detected) not evidenced.

## 5. Release and distribution findings

### 5.1 SBOM and signing

- `release.yml` sbom job runs `cargo cyclonedx --all --format json --override-filename sbom`, collects `*sbom*.json`, and validates with `tools/check_sbom.py` (requires at least one CycloneDX JSON). Evidence: `.github/workflows/release.yml` sbom job, `tools/check_sbom.py`.
- `verify` job checks sha256 for tar.gz and zip, installs cosign, and creates keyless `sign-blob` bundles (`.bundle` + `.sig`) for every `megi-*` blob. Evidence: `release.yml` verify job.
- **R1 (P2)**: SBOM is per-crate CycloneDX; no consolidated BOM or vulnerability scan (`cargo audit`/`cargo deny`) is wired into release. `cargo-deny` is available locally but not evidenced in workflows.

### 5.2 Reproducibility and provenance

- **R2 (P1)**: No SLSA provenance attestation, no reproducible-build verification, no build-info metadata comparison. Only sha256 + cosign bundles.
- **R3 (P2)**: Artifacts are built on GitHub runners with `Swatinem/rust-cache`; no deterministic build flags or source-date-epoch handling evidenced.
- **R4 (P2)**: MSRV declared as `1.91` in `Cargo.toml:28` and inherited by all crates, but CI uses `1.99.1` (`bench.yml`, `release.yml`). No MSRV build job was found.

### 5.3 Cross-compilation

- Targets: `x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc` (release matrix). Evidence: `release.yml` build job.
- **R5 (P2)**: No Linux ARM, no musl/static Linux, no Windows ARM. Production gate also requires sandbox on 3 OSes (M9), but macOS/Windows sandbox is currently `Unsupported` per audit plan.

### 5.4 Distribution contents

- Release includes `megi`, `megi-render`, `megi-test-harness`, `megi-bench` binaries plus LICENSE/README/CHANGELOG (per compressed notes). No DevTools/WebDriver binaries are evidenced.

## 6. DoS limits and resource caps

Evidence from `crates/render/src`:

- Performance budgets: 3 s total, 200 ms styles, 500 ms images, 500 ms backgrounds (`pipeline/budget.rs:19-24`).
- Web fonts: 128 fonts, 16 MiB each, 32 MiB total; WOFF2 decode in-tree (`lib.rs` webfonts section).
- Backgrounds: `DEFAULT_MAX_BACKGROUNDS`, `DEFAULT_MAX_BACKGROUND_BYTES`, `DEFAULT_MAX_TOTAL_BACKGROUND_BYTES` (`lib.rs:161-163`).
- Inline SVG: 1 MiB per SVG, 8 MiB total (`inline_svg.rs:62-64`).
- Scripts: 8 MiB per script, 32 MiB total, 32 MiB fetch, virtual-time budget (`scripts/types.rs:11-32`).
- Images: `max_image_dim` CLI option; caps documented in `lib.rs`.
- DOM clone: arena budget via `clone_node_with_budget` and `MAX_CLONE_NODES` (`core/src/clone.rs:58-91`).
- CSS custom properties: substitution budget to avoid exponential blowup (`css/src/custom/chunk1.rs:60-72`).
- Selector matching: `with_match_budget` (`css/src/selector/chunk3.rs:172`).
- Frames: `MAX_FRAME_DEPTH`, `MAX_FRAMES_PER_PAGE` (`lib.rs` frames section).
- Keep-alive HTTP/1.1 pools and layout depth cap mentioned in performance docs.

Finding **D1 (P2)**: budgets are reported as warnings, not enforced; pages can still render slowly. This is intentional (render succeeds), but real-site regressions rely on manual triage of `real-sites.json`.

## 7. Test gaps

- No top-100 real-site coverage (26 sites only).
- No long-session memory leak tests.
- No MSRV build in CI.
- No reproducible-build verification.
- No published fuzz crash triage or differential fuzzing.
- No Ladybird/Chromium pixel-diff corpus beyond existing golden PNGs (showcase/basic/phase4).
- `about:memory` unavailable, so memory tests cannot assert on diagnostics.
- Showcase render/shell rows not remeasured in r36.

## 8. Prioritized backlog

P0 (crash/security/correctness):
- None newly identified in this phase; fuzz has no published crashes.

P1:
1. Expand real-site corpus to top 100 and require 100/100 PASS for M9 (S1).
2. Add long-session leak tests (repeated navigation/render) and drive/verify Boa GC (M3, M5).
3. Expose memory diagnostics or at least an internal `estimate_bytes`-based metric for tests (M2).
4. Add MSRV build job at 1.91 and document toolchain policy (R4).
5. Add SLSA/provenance or at least reproducible-build verification (R2).

P2:
6. Remeasure showcase render/shell rows in a dedicated low-load window and update baseline (B3, B4).
7. Make real-site budget breaches fail CI in live mode (S3, D1).
8. Publish fuzz run summaries/crash triage (F1) and add differential fuzzing (F2).
9. Consolidate SBOM and add `cargo deny`/`cargo audit` to release (R1).
10. Add Linux ARM/musl targets if distribution requires them (R5).

P3:
11. Document Ladybird performance comparison methodology once a shared corpus exists (B6).

## 9. Open questions

1. Is the r36 baseline intended to be updated to a clean low-load machine, or is load 8–13 acceptable for all future comparisons?
2. Should `PerformanceBudget` breaches become hard failures for release, or remain warnings?
3. Does `defined_custom_elements` use a `Vec`/`BTreeMap`/`HashMap`? If the latter, `estimate_bytes` undercounts iteration/heap overhead.
4. Which memory allocator/accounting method should back `about:memory` (system allocator stats vs. arena estimates)?
5. Are there any fuzz crashes in the 14-day Actions artifacts that require triage? (Not visible in repo.)
6. Which Ladybird build/version should be the performance oracle, and is there a shared site corpus?

## 10. Evidence index

- `docs/PERFORMANCE.md` (r36 baseline, budgets, history)
- `docs/status/real-sites.json` (26 sites, 11 pass / 15 degraded)
- `docs/AUDIT-PLAN.md` (Phase G, §5 matrix, §6.6)
- `crates/core/src/document.rs:129-158`, `crates/core/src/lib.rs:238-261`
- `crates/browser/src/pages/about.rs:55-62`
- `crates/render/src/pipeline/budget.rs:1-81`
- `crates/render/src/lib.rs` (resource caps)
- `crates/render/src/inline_svg.rs:62-64`
- `crates/render/src/scripts/types.rs:11-32`
- `.github/workflows/bench.yml`, `fuzz-nightly.yml`, `fuzz-soak.yml`, `release.yml`
- `tools/check_sbom.py`, `tools/check_fuzz_manifest.py`, `tools/real_site_check.py`
- `Cargo.toml:28` (MSRV 1.91)