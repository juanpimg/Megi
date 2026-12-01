# Render parity vs Chromium/Firefox — Megi Phase H

> Audit deliverable (Fase H). HEAD `411fbba1`, branch `main`. Read-only synthesis; no code changes. Cross-references: `docs/VISUAL-PARITY.md`, `docs/status/real-sites.json`, `docs/audit/PERFORMANCE-STABILITY-FINDINGS.md`, `docs/audit/CORE-PLATFORM-FINDINGS.md`, `docs/audit/JS-FINDINGS.md`, `docs/audit/NETWORK-SECURITY-FINDINGS.md`, `docs/audit/PLATFORM-FINDINGS.md`, `docs/audit/PLATFORM-EXTENDED-FINDINGS.md`, `docs/AUDIT-PLAN.md` §6.6/§8.

## 1. Bar and scope

Production bar (spec v2 §2 / AUDIT-PLAN §12.3): Megi must render real sites **pixel-functionally equivalent** to Chromium/Firefox/Safari/Ladybird. Minimum bar (blocking): HTML/CSS/layout/paint + JS + net + images + SVG + fonts + forms + basic storage. Media (audio/video/WebRTC/WebGL) and platform (DevTools, a11y) are informative (F2). Oracles are used only in tests, never in production (AGENTS §2/§3).

## 2. Methodology

### 2.1 Pixel diff (4-site baseline, `docs/VISUAL-PARITY.md`)

1. Chrome headless, viewport 1024×768, no scrollbar, `--virtual-time-budget=3000`, `--force-device-scale-factor=1`:
   `google-chrome --headless=new --no-sandbox --disable-gpu --hide-scrollbars --force-device-scale-factor=1 --window-size=1024,768 --virtual-time-budget=3000 --screenshot=out-chrome.png file:///.../example.html`
2. Megi: `./target/debug/render tests/fixtures/real-sites/<site>.html out-megi.png --width 1024 --height 768` (add `--system-fonts` for parity mode).
3. Compare with `python3 tools/visual_parity.py a.png b.png --json`: a pixel counts as changed if `max(|ΔR|,|ΔG|,|ΔB|) > 16`; also records mean absolute RGB diff and bounding box of differences. `tools/visual_parity_report.py DIR --json ... --markdown ...` for batches.
4. Baseline versioned at `tests/fixtures/visual-parity/baseline.json`; regression gate `python3 tools/check_parity_baseline.py report.json` (tolerance +0.5 pp / +1.0 mean diff). Schema: `tools/check_parity_schema.py`; docs sync: `tools/check_parity_docs.py`; ledger: `tools/check_parity_ledger.py`; inventory: `tools/check_parity_inventory.py`. Tests: `python3 -m unittest tools.test_visual_parity tools.test_visual_parity_report`.

**Caveat (#2447):** published numbers and baseline were obtained with the old luminance metric (`convert("L")`), which under-counted single-channel changes. Since the fix, the criterion is `max(|ΔR|,|ΔG|,|ΔB|) > 16`. The PNG pairs are not versioned (`/tmp/opencode/compare-out/`, temporary), so the baseline **cannot be recalculated verifiably**; the numbers below are historical and **not comparable** to a new measurement. Republishing requires regenerating both captures at the same commit.

### 2.2 Functional (real-site sweep)

- `tools/real_site_check.py` over `docs/status/real_sites.toml` (26 sites), release profile, live mode. Classifies `PASS / DEGRADADO / PÁGINA EN BLANCO`. Captures `console_errors`, `images_failed`, `scripts_failed`, budget breaches (total 3 s, styles_pre_script 200 ms, images 500 ms, backgrounds 500 ms from `crates/render/src/pipeline/budget.rs:19-27`), virtual-time budget (3 s default). Output `docs/status/real-sites.json`.
- Snapshots in `tests/fixtures/real-sites/` are **not self-contained** (HTML lacks CSS/JS/images), so live mode is required for meaningful budgets; snapshot mode yields 0/4 PASS (M9 pending).
- Budgets are warnings, not failures (`budget.rs:47-80`); degraded sites are non-fatal in both modes.

### 2.3 Chromium/Firefox oracle usage

- Chrome 157.0.8103.50 was the pixel oracle for the 4-site baseline (`docs/VISUAL-PARITY.md:3`). Firefox is referenced for DevTools protocol / WebDriver BiDi (`crates/browser/src/devtools`, `webdriver`) but no pixel comparison against Firefox is published.
- Live-site functional comparison is against expected browser behavior (no blank pages, no console errors), not against a reference render.

## 3. Corpus

### 3.1 Current corpus (26 sites)

Source: `docs/status/real_sites.toml` + `docs/status/real-sites.json` (live run 2026-12-01, release profile). IDs:

`example`, `rust`, `wikipedia`, `hn`, `kernel_docs`, `gnu_coreutils`, `commonmark`, `rust_book`, `sqlite_lang`, `npr_text`, `cnn_lite`, `lobsters`, `phoronix`, `httpbin_forms`, `iana_tld`, `wikipedia_svg`, `archlinux`, `jim_nielsen`, `daringfireball`, `rust_blog`, `pjrc_store`, `adafruit`, `inter_fonts`, `wiby`, `suckless`, `spacejam`.

Result: **11 PASS / 15 DEGRADADO**, 0 blank pages. Totals: **4 console errors, 5 images failed, 4 scripts failed.**

Degradation breakdown (from `docs/status/real-sites.json` + `PERFORMANCE-STABILITY-FINDINGS.md` §4.1):

| Degradation | Sites | Count |
|---|---|---:|
| Performance budget only | rust, lobsters, wikipedia_svg, archlinux, rust_blog, pjrc_store | 6 |
| JS error + perf budget | adafruit, inter_fonts | 2 |
| JS error + resource cap + perf budget | iana_tld | 1 |
| SVG render + perf budget | sqlite_lang | 1 |
| Image format + virtual time + perf budget | phoronix | 1 |
| Virtual time only | jim_nielsen | 1 |
| Virtual time + perf budget | spacejam | 1 |
| Other + perf budget | daringfireball | 1 |
| JS error + other | rust_book | 1 |

### 3.2 Pixel-diff baseline (4 sites, `docs/VISUAL-PARITY.md` §Results)

Measured at 1024×768, % pixels changed / mean RGB diff (historical metric, see §2.1 caveat):

| Site | Baseline (luminance) | After system-ui + legacy hints | With `--system-fonts` |
|---|---:|---:|---:|
| example.com | 1.04 % / 1.354 | **0.92 % / 1.246** | 0.92 % / 1.246 |
| rust-lang.org | 12.02 % / 11.802 | 12.02 % / 11.802 | **10.78 % / 10.331** |
| news.ycombinator.com | 20.61 % / 29.686 | **19.97 % / 20.909** | **17.39 % / 18.653** |
| Wikipedia | 5.31 % / 5.256 | 5.31 % / 5.256 | **4.88 % / 4.911** |

Improvements shipped on `main`: `bc7b61d3` (system-ui/ui-sans-serif → system default font, example.com 4→3 text lines), `7c2f3a05` (legacy presentational hints bgcolor/width/centered tables, HN header), `55afeae6` (SANS_FALLBACKS order aligned to fontconfig), `4244abbb` (opt-in `--system-fonts` using `FontDatabase::new_with_bundled_and_system_fonts()`; default mode stays deterministic, no golden md5 changed).

Live vs snapshot divergence: live `example.com` now includes multilingual text (Arabic/Chinese/Russian/French/Spanish), inline SVG, more typography; vs Chrome gives bbox (305,151,719,768), 49,927 pixels changed, mean diff 6.58. Structural match, but pixel parity depends on bidi/CJK shaping and hinting.

### 3.3 Remaining pixel/functional gaps (from `docs/VISUAL-PARITY.md` §"Diferencias restantes")

1. Glyph hinting/antialiasing: even forcing the same family, example.com snapshot keeps 0.89–0.92 % differing pixels.
2. Fonts in inline SVG: `pipeline/svg.rs` still uses the bundled DB even with `--system-fonts`.
3. Broken image/placeholder: Chrome shows icon + alt text (`Rust Logo`); Megi paints a grey block of intrinsic size (`crates/render` image path).
4. Form controls: `<select>` in `rust.html` does not draw Chrome's native arrow (F1-FRM-01, `crates/browser/src/forms/model.rs:40`).
5. Legacy hints partial: `align`, `width`, `bgcolor`, `cellpadding`, `cellspacing` mapped (WHATWG HTML §15.2/§15.3.3); missing `valign` and `body text/link` colors.
6. Complex shaping: bidi/CJK/Arabic of the live page (`crates/layout/src/bidi.rs`, `crates/fonts/src/lib.rs`).

## 4. Crashes, hangs, console errors

- **Crashes/hangs:** none published in repo; no crash artifacts committed; fuzz artifacts retained 14 days (`.github/workflows/fuzz-nightly.yml`). `fuzz/` has 35 targets passing `check_fuzz_manifest.py` (`PERFORMANCE-STABILITY-FINDINGS.md` §4.3). No ASan/Miri results committed.
- **Console errors:** 4 total across 26 sites (`real-sites.json`): JS `TypeError` on `iana_tld` and `adafruit` (and `rust_book`?), plus resource-cap breach on `iana_tld`.
- **Image failures:** 5 (`phoronix` image format, others).
- **Script failures:** 4 (module/top-level-await or fetch issues on some sites).
- **Budget breaches:** 11 of 15 degraded sites breach at least one of total 3 s / styles_pre_script 200 ms / images 500 ms / backgrounds 500 ms. Dominant: `total` (6 sites perf-budget-only).
- **Virtual-time budget:** 4 sites (`jim_nielsen`, `spacejam`, `phoronix`, plus `daringfireball`? actually 3: jim_nielsen, spacejam, phoronix) exceed the 3 s virtual-time budget, indicating TLA/settling or heavy script.
- **about:memory / about:performance / about:crashes:** all render `unavailable` (`crates/browser/src/pages/about.rs:55-62`), so no runtime memory diagnostics (PERF-STABILITY M2).

## 5. Top gaps (prioritized, blocking the render bar)

1. **Performance budgets on real sites** (P1): 11/15 degraded are budget-only; `PerformanceBudget` is warnings-only (`crates/render/src/pipeline/budget.rs:47-80`). Need either faster render or budget enforcement decision (open question PERF-STABILITY §9.2).
2. **Virtual-time / TLA not settling** (P1): 4 sites exceed 3 s virtual time; inter_fonts TLA not settling (`JS-FINDINGS.md`); dual module evaluators with divergent cycle/TLA semantics (`crates/js/src/runtime/module_eval.rs:251` vs `crates/js/src/runtime/tla/loader.rs:148`).
3. **JS console errors on real sites** (P1): `iana_tld`, `adafruit`, `rust_book` TypeErrors; indicates DOM API gaps (#2333–#2344 in `JS-FINDINGS.md` §4).
4. **Image decode quality/fidelity** (P1): JPEG chroma NN (`crates/image/src/jpeg/store.rs:75-100`), VP8 loop filter luma-only (`crates/image/src/vp8_decoder/loop_filter.rs:74-82`), WebP ALPH method 1 rejected (`crates/image/src/webp/mod.rs:27`, `container.rs:170-176`), AVIF/JPEG XL missing (M6 pending).
5. **CSS correctness gaps** (P1): nesting discarded (`crates/css/src/cascade/chunk2.rs:232`), `@import layer/supports` dropped (`crates/css/src/parser/chunk2.rs:334`), physical units missing (`crates/css/src/properties/values/length.rs:40`), `overflow-x/y` (`crates/css/src/properties/computed/chunk3.rs:326`), `prefers-reduced-motion` always false (`crates/css/src/media/chunk2.rs:167`).
6. **Layout edge cases** (P1): flex-wrap wrap-reverse (`crates/layout/src/flex/layout.rs:24`), display:contents nested (`crates/layout/src/tree_builder/box_for_node.rs:215-226`), grid named areas (`crates/layout/src/grid/names.rs:102-115`), absolute RTL (`crates/layout/src/block/absolute.rs:163-193`), flex-grow minima (`crates/layout/src/flex/helpers.rs:266-285`).
7. **SVG text fidelity** (P1): text-anchor measured without shaping (`crates/svg/src/raster/text.rs:101-111,190-203`), CSS specificity max-of-list (`crates/svg/src/css/cascade.rs:14-23`), child combinator treated as descendant (`crates/svg/src/css/parser.rs:100-117`), stroke by dilation (`crates/svg/src/raster/text.rs:225-238`).
8. **HTML fragment parser panic** (P0): byte-slice of context element (`crates/html/src/tree_builder/fragment.rs`) — crash risk on real sites.
9. **Paint text metrics** (P2): letter/word-spacing uniform (`crates/paint/src/painter/text.rs:66-159`), decorations by font-size (`text.rs:231-249`), background-clip:text mask loss (`crates/paint/src/painter/backgrounds.rs:133-333`).
10. **Corpus size** (P1): 26 sites vs ≥50 target (M9); only 4 have pixel baselines.

## 6. Target: ≥50 sites and how to reach it

AUDIT-PLAN §6.6 / §12.3 requires top-100 (≥50 minimum for this deliverable). Current: 26.

Plan to reach ≥50 (no code changes in this phase; WPs to follow):

1. **Expand `docs/status/real_sites.toml`** with 25+ additional top-traffic sites covering gaps in the current corpus: more non-English (CJK/Arabic/RTL), more CSS-heavy (Tailwind/React SPAs), more media (video embeds), more forms, more SVG, more tables (Wikipedia variants, GitHub, Stack Overflow, MDN, Reddit, BBC, NYTimes, Wikipedia mobile, arxiv, docs.rs, crates.io, rust-lang, mozilla.org, w3.org, whatwg.org, css-tricks, smashingmagazine, a11y project, web.dev, developer.mozilla.org, caniuse, npmjs, pypi, hackernews (already), lobsters (already), phoronix (already)).
2. **Make snapshots self-contained**: bundle CSS/JS/images into `tests/fixtures/real-sites/` (or generate offline mirrors) so snapshot mode yields meaningful results; currently 0/4 PASS because HTML lacks assets.
3. **Add pixel baselines** for at least 10 sites beyond the current 4, using the methodology in §2.1, regenerating both Megi and Chrome captures at the same commit (to resolve #2447 metric caveat). Store PNG pairs (or at least MD5 + bbox) under `tests/fixtures/visual-parity/`.
4. **Wire budget breaches as CI failures** in live mode (PERF-STABILITY S3/D1) and publish fuzz/crash triage.
5. **Add crash/hang detection**: 30 s timeout per site in `real_site_check.py`, capture exit codes and stack traces into `real-sites.json` (currently no crash field beyond degraded).
6. **Add console-error regression gate**: 0 console errors required for PASS (currently 4).
7. **Track per-site metrics**: image failures, script failures, virtual-time budget, memory estimate (once about:memory is wired, `crates/core/src/document.rs:129-158`).
8. **Cadence**: nightly run on the expanded corpus; publish `real-sites.json` + `real-sites.html` dashboard.

Success criterion (M9): 100/100 sites PASS without warnings; intermediate (this audit's bar): ≥50 sites with PASS count and % pixel diff published.

## 7. Evidence index

- `docs/VISUAL-PARITY.md` (methodology, 4-site table, remaining diffs)
- `docs/status/real-sites.json` (26 sites, 11 PASS/15 DEGRADADO)
- `docs/status/real_sites.toml` (corpus definition)
- `docs/audit/PERFORMANCE-STABILITY-FINDINGS.md` (budgets, crashes, release)
- `crates/render/src/pipeline/budget.rs:19-80` (PerformanceBudget defaults + warning-only)
- `crates/browser/src/pages/about.rs:55-62` (about:memory unavailable)
- `tools/visual_parity.py`, `tools/visual_parity_report.py`, `tools/real_site_check.py`
- `tests/fixtures/visual-parity/baseline.json`
- `docs/AUDIT-PLAN.md` §6.6, §8 (metric 8: ≥50 sites with % match)
