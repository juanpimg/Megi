# Phase F1 — Platform critical findings (images, SVG, fonts, forms, basic storage)

> Date: 2026-12-02 · HEAD `411fbba1` · Scope: F1 critical subsystems from `docs/AUDIT-PLAN.md` §4 Fase F. No code changes. Evidence cited as `path:line`. Companion: `PLATFORM-EXTENDED-FINDINGS.md` (F2).

## 1. Executive summary

F1 critical capabilities are **implemented and mature** in the engine: image decoding (5 formats + animated WebP + AVIF + scaled decode + EXIF), SVG rasterizer with effects/gradients/CSS, font shaping and web fonts, browser-shell forms with JS constraint validation, and basic storage (RFC 6265 cookies + Web Storage with origin partitioning and a 1 MiB cap). None of these blocks the render bar on absence; the remaining gaps are **fidelity and DoS-hardening gaps**, not missing subsystems. The largest F1 risks are (a) in-process image decoders with no sandbox (Ladybird sandboxes `ImageDecoder`), (b) SVG filter/SMIL subset limits, (c) font limitations (no bidi/variable/color fonts), (d) `<select>` rendered as first option with no dropdown, and (e) storage that is in-memory by default with no on-disk persistence across processes.

Completeness vs. a real browser (F1 only): **Images 85 %, SVG 80 %, Fonts 75 %, Forms 70 %, Basic storage 75 %** (estimates, justified below).

## 2. Scope and method

- Crates read: `image`, `svg`, `fonts`, `browser` (forms, favicon, session), `js` (cookies, Web Storage), `net` (cookies), `render` (media/storage providers), `webview`.
- Verification: `grep` for format/feature tokens, `wc -l`, existing tests/fuzz targets, module docs. No builds run (disk-light audit).
- Cross-references: `docs/AUDIT-PLAN.md` §4 F1 (lines 194-199), §5 row S5/S6.

## 3. Present / partial / absent

| Subsystem | Status | Evidence (file:line) |
|---|---|---|
| Image decode (PNG/JPEG/GIF/WebP/AVIF) | Present | `crates/image/src/lib.rs:9-44`, `detect_format` `crates/image/src/lib.rs:144-165` |
| Animated images (WebP; GIF first frame) | Partial | `crates/image/src/lib.rs:13` (GIF first frame), `decode_animated` `crates/image/src/lib.rs:392-428` |
| Scaled decode | Present | `crates/image/src/scaled.rs`, `decode_scaled` re-export `crates/image/src/lib.rs:121` |
| EXIF orientation + thumbnail | Present | `apply_orientation` `crates/image/src/lib.rs:263-320`, `exif_thumbnail` `crates/image/src/lib.rs:327-336` |
| Color management (gAMA/iCCP/sRGB) | Absent | `crates/image/src/lib.rs:64-65` (ignored) |
| Image sandboxing | Absent | in-process decoders; audit plan S5 |
| SVG rasterizer + geometry | Present | `crates/svg/src/lib.rs:1-40` |
| SVG effects (clip/mask/filter) | Partial | `crates/svg/src/lib.rs:78-95` (filter subset) |
| SVG SMIL | Partial | `crates/svg/src/lib.rs:95` ("SMIL animation is partially supported") |
| SVG external refs/scripts/markers | Absent | `crates/svg/src/lib.rs:95` |
| Fonts system + web (WOFF1/WOFF2) | Present | `crates/fonts/src/lib.rs`, `crates/fonts/src/web.rs`, deps `crates/fonts/Cargo.toml:12-24` |
| Font shaping (rustybuzz) | Present | `crates/fonts/src/lib.rs` (HarfBuzz-compatible) |
| Bidi/vertical/variable/color fonts | Absent | `crates/fonts/src/lib.rs` "Supported today / documented limitations" |
| Forms (browser shell) | Present | `crates/browser/src/forms/*` (2510 LOC), `crates/browser/src/forms/model.rs:1-125` |
| JS constraint validation | Present | `crates/js/tests/form_tests.rs`, `crates/js/src/runtime/node_wrappers.rs:99-101` |
| `<select>` dropdown | Absent | `crates/browser/src/forms/model.rs:40` ("renders its first option; no dropdown yet") |
| Cookies (HTTP + JS) | Present | `crates/net/src/cookies/*`, `crates/js/src/runtime/document/cookies.rs:1-231` |
| localStorage / sessionStorage | Present | `crates/js/src/runtime/location_storage.rs:261-345`, `crates/js/src/runtime/globals/features.rs:191-197`, 1 MiB cap `location_storage.rs:296-302` |
| Storage on-disk persistence | Partial | `RenderStorage` in-memory shared `crates/render/src/scripts/types.rs:226-240`; no disk backend found |

## 4. Findings

### 4.1 Images (`crates/image`)

- **F1-IMG-01 (P2, DoS)** Scaled decode uses nearest-neighbour resampling with documented aliasing; PNG row/column subsampling happens while unfiltering, JPEG/GIF/WebP subsample after decode. Evidence: `crates/image/src/lib.rs:46-56`. Impact: visual fidelity for downscaled large images.
- **F1-IMG-02 (P2, correctness)** GIF decodes only the first frame (`crates/image/src/lib.rs:13`); animated GIFs lose animation. WebP animated is supported (`decode_animated`, `crates/image/src/lib.rs:392-428`).
- **F1-IMG-03 (P2, fidelity)** No colour management: `gAMA`/`iCCP`/`sRGB` chunks are CRC-checked and ignored; samples are file-encoded values. Evidence: `crates/image/src/lib.rs:64-65`.
- **F1-IMG-04 (P1, security)** Decoders run in-process with no sandbox; Ladybird sandboxes `ImageDecoder`. Evidence: audit plan §5 row "ImageDecoder sandboxed"; `crates/image` has no sandbox dep (`crates/image/Cargo.toml`).
- **F1-IMG-05 (P3, correctness)** 16-bit PNG samples narrowed to 8 bits by keeping the MSB (`crates/image/src/lib.rs:30-31`); acceptable but lossy.
- **F1-IMG-06 (P3, limits)** EXIF thumbnail capped at 64 KiB payload and ≤2048 px/side (`crates/image/src/lib.rs:49-50`, `exif_thumbnail` `crates/image/src/lib.rs:327-336`).
- Anti-DoS: `PngLimits::default()` = 16384 px/side, 16 Mpx total, 64 MiB/chunk, 256 MiB IDAT (`crates/image/src/lib.rs:70-71`); `rgba_len` rejects overflow (`crates/image/src/lib.rs:239-255`); `apply_orientation` validates buffer length before indexing (`crates/image/src/lib.rs:277-284`).
- Fuzz: `fuzz/fuzz_targets/image_decode.rs`, `exif_parse.rs`, `webp.rs`. No fuzz for AVIF path? `avif` module present; check coverage. Open question.

### 4.2 SVG (`crates/svg`)

- **F1-SVG-01 (P2, fidelity)** Filter subset only `feGaussianBlur`, `feOffset`, `feFlood`+`feComposite` (`over`/`in`/`out`/`atop`); `feTile`, `feImage` and other primitives ignored. Evidence: `crates/svg/src/lib.rs:88-91`.
- **F1-SVG-02 (P2, fidelity)** SMIL animation only partially supported (`crates/svg/src/lib.rs:95`); `smil.rs`/`smil_value.rs` exist but full timing/events not guaranteed.
- **F1-SVG-03 (P3, fidelity)** No markers, `stroke-dasharray`, `vector-effect`, external references, scripts (`crates/svg/src/lib.rs:92-95`).
- **F1-SVG-04 (P3, correctness)** Group masks applied per flattened descendant shape (group compositing approximation) (`crates/svg/src/lib.rs:86`).
- **F1-SVG-05 (P3, CSS)** SVG `<style>` supports type/class/id compounds, descendant/child combinators, selector lists; no `@` rules, pseudo-classes (`crates/svg/src/lib.rs:92-93`).
- Anti-DoS: 1 MiB stylesheet, 4096 rules, 64 selectors/rule, 16 descendant compounds, 256 stops/gradient, 32 gradient hops, 4096 shapes/clip/mask, 16 filter primitives, blur radius 64 px, 64M-sample blur budget (`crates/svg/src/lib.rs:96-103`).
- Fuzz: `fuzz/fuzz_targets/svg_parse.rs`, `svg_path.rs`.
- Golden tests: `crates/browser/tests/favicon_svg.rs`; render svg fixtures (search `tests/fixtures/render`).

### 4.3 Fonts (`crates/fonts`)

- **F1-FNT-01 (P2, correctness/i18n)** No bidirectional text (bidi) reordering; vertical text, variable-font axes, color/bitmap fonts out of scope. Evidence: `crates/fonts/src/lib.rs` "Supported today / documented limitations".
- **F1-FNT-02 (P2, metrics)** `x-height`/`cap-height` approximated when absent (`crates/fonts/src/lib.rs`).
- **F1-FNT-03 (P3, fidelity)** Unshaped `measure_text` ignores kerning/ligatures; shaped width available via `shape` (`crates/fonts/src/lib.rs`).
- **F1-FNT-04 (P3, shaping)** Kerning/ligatures not applied across fallback boundaries (`crates/fonts/src/lib.rs`).
- Present: system fonts via `fontdb` (lazy), WOFF1 (`miniz_oxide`) and WOFF2 (`woff2-patched` Apache-2.0) decoding, LTR shaping via `rustybuzz`, metrics from `hhea`/`OS/2`, per-glyph fallback. Evidence: `crates/fonts/Cargo.toml:12-24`, `crates/fonts/src/web.rs`, `crates/fonts/src/woff1.rs`.
- Anti-DoS: pure-Rust, `#![forbid(unsafe_code)]`; `FontError` typed; no panics on untrusted font data (`crates/fonts/src/lib.rs`).
- Fuzz: `fuzz/fuzz_targets/font_decode.rs`, `fonts_shape.rs`.

### 4.4 Forms (`crates/browser`, `crates/js`)

- **F1-FRM-01 (P1, UX)** `<select>` renders only its first option; no dropdown. Evidence: `crates/browser/src/forms/model.rs:40` ("no dropdown yet").
- **F1-FRM-02 (P2, UX)** File inputs treated as text inputs (`FormControlKind::from_element` maps unknown types incl. `file` to `TextInput`) (`crates/browser/src/forms/model.rs:63-86`); no file picker wired in this crate (file grants exist separately: `crates/browser/tests/file_grant_tests.rs`).
- **F1-FRM-03 (P2, UX)** No specialized date/number/color widgets; all map to `TextInput` (`crates/browser/src/forms/model.rs:78-82`).
- **F1-FRM-04 (P3, validation)** Constraint validation subset: JS `checkValidity`/`reportValidity`/`setCustomValidity` present (`crates/js/src/runtime/node_wrappers.rs:99-101`), tests in `crates/js/tests/form_tests.rs` (5 tests) covering ValidityState flags, submitter, `formnovalidate`.
- Present: focus model, editing, submit, live DOM mutation, widget painting (`crates/browser/src/forms/*.rs`), 20 unit tests (`crates/browser/src/forms/tests.rs`).
- Browser forms module size: 2510 LOC across 9 files (`crates/browser/src/forms`).

### 4.5 Basic storage — cookies + Web Storage

- Cookies:
  - **F1-STO-01 (P2, persistence)** Cookie jars are in-memory by default; `--cookies` shares a jar across renders of one process (`crates/browser/src/main.rs:58-62`, `crates/browser/src/cli/args.rs`). No on-disk cookie store found. Cross-process persistence absent.
  - **F1-STO-02 (P2, correctness)** JS `document.cookie` fallback implements RFC 6265 §5.3/§5.4 with path/domain/expiry/secure/samesite (`crates/js/src/runtime/document/cookies.rs:1-231`), including path-scoping fix #2341. `HttpOnly` rejected from script (`cookies.rs:135-137`).
  - **F1-STO-03 (P3, security)** Fallback parser uses manual date parsing (`parse_http_date_ms`, `crates/js/src/runtime/document/cookies.rs:184-221`) with limited RFC 1123 support; malformed dates silently ignored.
  - Net cookie jar + PSL present (`crates/net/src/cookies/*`, `crates/net/src/psl.rs`); fuzz `fuzz/fuzz_targets/cookie_parse.rs`.
- Web Storage:
  - Present: full Storage API, 1 MiB cap per realm, `QuotaExceededError`, opaque-origin `SecurityError` (`crates/js/src/runtime/location_storage.rs:261-345`), insertion-order maps (`crates/js/src/host/types.rs:356`).
  - Origin partitioning in render: `RenderStorage.by_origin` prevents cross-origin reads (`crates/render/src/scripts/types.rs:234-240`).
  - WebView shares a `RenderStorage` by default (`crates/webview/src/lib.rs:119-136`).
  - **F1-STO-04 (P2, persistence)** `RenderStorage` is in-memory only; no disk backend. `sessionStorage` is per-render by design (`crates/render/src/scripts/types.rs:228`).
  - **F1-STO-05 (P2, security)** No top-level-site / third-party partitioning beyond origin; no CHIPS/Partitioned cookies.

## 5. DoS and limits (F1)

| Area | Limit | Evidence |
|---|---|---|
| PNG side | 16384 px | `crates/image/src/lib.rs:70` |
| PNG total pixels | 16 Mpx | `crates/image/src/lib.rs:70` |
| IDAT | 256 MiB | `crates/image/src/lib.rs:71` |
| Web Storage | 1 MiB/realm | `crates/js/src/runtime/location_storage.rs:296-302` |
| Favicon payload | 64 KiB | `crates/browser/src/favicon.rs:19-20` |
| SVG stylesheet | 1 MiB | `crates/svg/src/lib.rs:96-103` |
| Session file | 4 MiB | `crates/browser/src/session/storage.rs:24` |
| Favicon dimensions | 16x16 | `crates/browser/src/favicon.rs` |

## 6. Test gaps (F1)

- Image: 22 test files in `crates/image/tests`; fuzz `image_decode`, `exif_parse`, `webp`. Gap: no fuzz for AVIF decode path; no golden byte-idéntico suite for scaled decode aliasing.
- SVG: fuzz `svg_parse`, `svg_path`; golden tests for render fixtures. Gap: no differential test vs. a reference rasterizer for filters.
- Fonts: fuzz `font_decode`, `fonts_shape`. Gap: no bidi/vertical tests (feature absent); no web-font (WOFF2) fuzz target beyond `woff2_decode.rs`.
- Forms: 20 browser + 5 JS tests. Gap: no end-to-end submit/navigation test in browser shell; no `<select>` dropdown tests (feature absent).
- Storage: 6 cookie + 3 storage tests. Gap: no persistence round-trip test across processes; no quota eviction test beyond cap.

## 7. Backlog (F1, prioritized)

- P1: sandbox image decoders (Landlock/OS) or at least size/time caps audit (`F1-IMG-04`).
- P1: `<select>` dropdown + keyboard navigation (`F1-FRM-01`).
- P2: color management opt-in (sRGB at least) (`F1-IMG-03`).
- P2: animated GIF support (`F1-IMG-02`).
- P2: on-disk cookie + localStorage persistence (`F1-STO-01`, `F1-STO-04`).
- P2: SVG filter expansion + SMIL timing (`F1-SVG-01`, `F1-SVG-02`).
- P2: bidi + variable fonts (`F1-FNT-01`).
- P3: file/date/number widgets (`F1-FRM-02/03`); SVG markers/dasharray; font metrics accuracy.

## 8. Open questions

1. Is AVIF decode fuzzed anywhere? `fuzz/fuzz_targets` has no `avif_*` target (only `image_decode`, `webp`). Confirm whether `image_decode` covers AVIF signature path.
2. Does the browser shell install a `StorageProvider` for on-disk localStorage? No usage found (`grep` returned none); confirm intended persistence model.
3. Are animated GIFs expected in F1 bar? Plan §12.3 makes images critical; animated GIF is common. Decide scope.
4. Should image decoders be moved behind a separate process (M10) or just capped? Security review needed.