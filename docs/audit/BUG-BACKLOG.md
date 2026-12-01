# Bug backlog — Megi audit (Phase H)

> Consolidated, prioritized bugs. Read-only synthesis; no code changes. Sources: `docs/audit/{CORE-PLATFORM,JS,NETWORK-SECURITY,PLATFORM,PLATFORM-EXTENDED,PERFORMANCE-STABILITY}-FINDINGS.md`, `docs/audit/LINE_BY_LINE-RESULTS.md`, `docs/audit/findings/*`. IDs reuse phase-doc IDs where possible. Severity: P0 crash/security · P1 incorrectness · P2 perf · P3 cosmetic. Status: open unless marked fixed.

## P0 — crash / security (fix before any release)

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| CORE-P0-1 | `crates/html/src/tree_builder/fragment.rs` | P0 | Panic in fragment parser from byte-slice of context element (`&trimmed[..256]`) plus wipe of Document (#1444/#1454). | CORE-PLATFORM §2; LINE_BY_LINE | WP-html-fragment-safety |
| CORE-P0-2 | `crates/css/src/color.rs` | P0 | `Color::parse` char-boundary panic (#1445). | CORE-PLATFORM §3 | **fixed** PR #1477 |
| CORE-P0-3 | `crates/js/src/runtime/workers/*` | P0 | Worker index OOB via writable `__megi_worker` (#1465). | CORE-PLATFORM §12 | **fixed** PR #1490 |
| CORE-P0-4 | `crates/render/src/inline_svg/current_color.rs:66` | P0 | UTF-8 byte slice in inline SVG current_color (#2374) can panic. | CORE-PLATFORM §8; LINE_BY_LINE #2374 | WP-svg-utf8-safety |
| F2-P1-GL | `crates/js/src/canvas/webgl.rs:4` | P1→P0? | WebGL absence is not a crash; listed under P1 in F2. Not a crash. (see P1) | — | — |

## P1 — incorrectness (blocks render bar)

### Core platform

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| CORE-P1-1 | `crates/core/src/query/mutation.rs:57` | P1 | `insertBefore(node, node)` does not relocate (#2316). | CORE-PLATFORM §1 | WP-dom-mutations |
| CORE-P1-2 | `crates/core/src/node.rs:219` | P1 | Namespaced attributes invisible to getAttribute/hasAttribute (#2317). | CORE-PLATFORM §1 | WP-dom-attrs |
| CORE-P1-3 | `crates/core/src/query/text.rs:108` | P1 | `textContent` of `<template>` exposes inert content (#2320). | CORE-PLATFORM §1 | WP-template |
| CORE-P1-4 | `crates/html/src/tree_builder/dispatch.rs:300` | P1 | Unclosed script executes at EOF (#2315). | CORE-PLATFORM §2 | WP-html-scripting |
| CORE-P1-5 | `crates/html/src/tree_builder/quirks.rs:34` | P1 | Empty System ID misclassifies quirks mode (#2319). | CORE-PLATFORM §2 | WP-html-quirks |
| CORE-P1-6 | `crates/css/src/cascade/chunk2.rs:232` | P1 | CSS Nesting parsed but never cascaded (`child_rules` discarded) (#2321). | CORE-PLATFORM §3 | WP-css-nesting |
| CORE-P1-7 | `crates/css/src/shorthand/chunk1.rs:66` | P1 | `all: unset` and CSS-wide initial/unset not computed (#2323). | CORE-PLATFORM §3 | WP-css-wide |
| CORE-P1-8 | `crates/css/src/parser/chunk2.rs:334` | P1 | `@import ... layer(...)`/`supports(...)` discarded (#2324). | CORE-PLATFORM §3 | WP-css-import |
| CORE-P1-9 | `crates/css/src/properties/values/length.rs:40` | P1 | Missing length units cm/mm/in/pc/ch/ex/vmin/vmax/dvh/svh/lvh (#2325). | CORE-PLATFORM §3 | WP-css-units |
| CORE-P1-10 | `crates/css/src/parser/chunk2.rs:181` | P1 | `@font-face unicode-range` ignored (#2326). | CORE-PLATFORM §3 | WP-css-fontface |
| CORE-P1-11 | `crates/css/src/properties/computed/chunk3.rs:326` | P1 | `overflow-x/y` not computed; only first value (#2327). | CORE-PLATFORM §3 | WP-css-overflow |
| CORE-P1-12 | `crates/css/src/media/chunk2.rs:167` | P1 | `prefers-reduced-motion: no-preference` always false (#2328). | CORE-PLATFORM §3 | WP-css-media |
| CORE-P1-13 | `crates/css/src/cascade/chunk2/supports.rs:174` | P1 | `@supports` accepts invalid values (#2329). | CORE-PLATFORM §3 | WP-css-supports |
| CORE-P1-14 | `crates/css/src/animation_runtime/chunk1.rs:317` | P1 | `transform` not animable/transitional (#2330). | CORE-PLATFORM §3 | WP-css-anim |
| CORE-P1-15 | `crates/css/src/cascade/chunk6.rs:9` | P1 | Inherited-property animations don't re-inherit (#2331). | CORE-PLATFORM §3 | WP-css-anim |
| CORE-P1-16 | `crates/layout/src/flex/layout.rs:24` | P1 | `flex-wrap: wrap-reverse` no-op (#2345). | CORE-PLATFORM §4 | WP-layout-flex |
| CORE-P1-17 | `crates/layout/src/tree_builder/box_for_node.rs:215-226` | P1 | Nested `display: contents` phantom box (#2346). | CORE-PLATFORM §4 | WP-layout-contents |
| CORE-P1-18 | `crates/layout/src/grid/names.rs:102-115` | P1 | Grid named area without `-start`/`-end` won't resolve (#2347). | CORE-PLATFORM §4 | WP-layout-grid |
| CORE-P1-19 | `crates/layout/src/block/absolute.rs:163-193` | P1 | Over-constrained absolute ignores `right` in RTL (#2348). | CORE-PLATFORM §4 | WP-layout-abs |
| CORE-P1-20 | `crates/layout/src/flex/helpers.rs:266-285` | P1 | `flex-grow` subtracts minima from all items (#2349). | CORE-PLATFORM §4 | WP-layout-flex |
| CORE-P1-21 | `crates/paint/src/painter/backgrounds.rs:133-333` | P1 | `background-clip: text` loses mask under budget, paints opaque (#2361). | CORE-PLATFORM §5 | WP-paint-bgclip |
| CORE-P1-22 | `crates/image/src/jpeg/store.rs:75-100` | P1 | JPEG chroma upsampling nearest-neighbour (#2366). | CORE-PLATFORM §6 | WP-image-jpeg |
| CORE-P1-23 | `crates/image/src/vp8_decoder/loop_filter.rs:74-82` | P1 | VP8 loop filter simple only luma (#2367). | CORE-PLATFORM §6 | WP-image-vp8 |
| CORE-P1-24 | `crates/image/src/webp/mod.rs:27` + `container.rs:170-176` | P1 | WebP ALPH compressed (method 1) rejected (#2368). | CORE-PLATFORM §6 | WP-image-webp |
| CORE-P1-25 | `crates/svg/src/css/cascade.rs:14-23` | P1 | SVG CSS cascade uses max specificity of selector list (#2362). | CORE-PLATFORM §8 | WP-svg-css |
| CORE-P1-26 | `crates/svg/src/css/parser.rs:100-117` | P1 | SVG child combinator `>` treated as descendant (#2363). | CORE-PLATFORM §8 | WP-svg-css |
| CORE-P1-27 | `crates/svg/src/raster/text.rs:101-111,190-203` | P1 | SVG `text-anchor` measured without shaping (#2364). | CORE-PLATFORM §8 | WP-svg-text |
| CORE-P1-28 | `crates/svg/src/raster/text.rs:225-238` | P1 | SVG `<text>` stroke approximated by dilation (#2371). | CORE-PLATFORM §8 | WP-svg-text |
| CORE-P1-29 | `crates/image/tests/exif.rs:55-74` | P1 (test) | EXIF orientation oracle circular (#1461). | CORE-PLATFORM §6 | WP-image-tests |

### JavaScript / Web APIs

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| JS-P0-1 | `crates/js` Event impl | P1 | Event lacks `initEvent()` and `timeStamp` (#2333). | JS-FINDINGS §4 | WP-js-events |
| JS-P0-2 | `crates/js` Event IDL | P1 | Event IDL attrs writable via `Attribute::all()` (#2334). | JS-FINDINGS §4 | WP-js-events |
| JS-P0-3 | `crates/js` listeners | P1 | `addEventListener` accepts non-callable; no `handleEvent` (#2335). | JS-FINDINGS §4 | WP-js-events |
| JS-P0-4 | `crates/js` timers/rAF | P1 | Timer/rAF callbacks invoked with `this === undefined` (#2344). | JS-FINDINGS §4 | WP-js-timers |
| JS-P0-5 | `crates/js/runtime/history.rs` | P1 | `history.pushState`/`replaceState` no same-origin validation (#2339). | JS-FINDINGS §4 | WP-js-history |
| JS-P0-6 | `crates/js` canvas | P1 | `canvas.strokeText` bound to `canvas_fill_text` (#2342). | JS-FINDINGS §4 | WP-js-canvas |
| JS-P0-7 | `crates/js` webgl | P1 | `WebGLRenderingContext.bufferData` rejects DYNAMIC_DRAW/STREAM_DRAW (#2343). | JS-FINDINGS §4 | WP-js-webgl |
| JS-P1-1 | `crates/js` dom query | P1 | `getElementsByClassName` returns Array not NodeList/HTMLCollection (#2337). | JS-FINDINGS §4 | WP-js-dom |
| JS-P1-2 | `crates/js` NodeList | P1 | `NodeList.forEach` ignores `thisArg` (#2338). | JS-FINDINGS §4 | WP-js-dom |
| JS-P1-3 | `crates/js/src/runtime/document/cookies.rs` | P1 | `document.cookie` fallback ignores Path/Domain/Expires/Secure/SameSite (#2341). | JS-FINDINGS §4 | WP-js-cookies |
| JS-P1-4 | `crates/js` DOMException | P1 | `DOMException` only an Error shim (#2340). | JS-FINDINGS §4 | WP-js-dom |
| JS-P1-5 | `crates/js` timers | P1 | Timers non-function handling spec alignment (#2336). | JS-FINDINGS §4 | WP-js-timers |
| JS-P1-6 | `crates/js` normalize | P1 | `normalize()` returns count not undefined. | JS-FINDINGS §4 | WP-js-dom |
| JS-P1-7 | `crates/js` scrollIntoView | P1 | `scrollIntoView` tautology (no layout integration). | JS-FINDINGS §4 | WP-js-scroll |
| JS-P1-8 | `crates/js` modules | P1 | Cycle/TLA semantics diverge between sync `eval_module` and async `eval_module_async`. | JS-FINDINGS §3 | WP-js-modules |
| JS-P1-9 | `crates/js/src/lib.rs:3,125` | P2/P3 | Stale doc says Boa 0.21 (code is 0.22). | JS-FINDINGS §2 | WP-js-docs |
| JS-P1-10 | `crates/js/src/providers.rs` | P2 | Dual provider paths (HostProviders slot + host fields) drift risk. | JS-FINDINGS §2 | WP-js-providers |

### Network / security

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| NET-P0-1 | crates (all) | P0 | COOP/COEP/CORP not implemented anywhere (grep 0). | NETWORK-SECURITY §10.2 | WP-net-coop |
| NET-P0-2 | crates (all) | P0 | Permissions-Policy not implemented (grep 0). | NETWORK-SECURITY §10.3 | WP-net-permissions |
| NET-P1-1 | `crates/net/src/http/h2/*` | P1 | h2c upgrade bugs (#2354, #2358) and PUSH_PROMISE ID validation (#2353) — verify against HEAD. | NETWORK-SECURITY §2.2 | WP-net-h2 |
| NET-P1-2 | `crates/net/src/csp.rs` | P1 | CSP only 5 directives (frame-ancestors, base-uri, form-action, upgrade-insecure-requests, report-only, trusted-types missing). | NETWORK-SECURITY §10.1 | WP-net-csp |
| NET-P1-3 | `crates/net/src/psl.rs` | P1 | Reduced PSL (not full list) → public-suffix squatting risk. | NETWORK-SECURITY §5 | WP-net-psl |
| NET-P1-4 | `crates/net/src/proxy.rs` | P1 | WebSocket client omits `Origin` unless FetchOptions::origin set (#2359). | NETWORK-SECURITY §2.4 | WP-net-ws |
| NET-P1-5 | `crates/net/src/hsts.rs` | P1 | HSTS no built-in preload list; global store persists across sessions; no CT. | NETWORK-SECURITY §8 | WP-net-hsts |
| NET-P1-6 | `crates/sandbox/src/lib.rs` | P1 | Sandbox `Unsupported` on macOS/Windows. | NETWORK-SECURITY §13; m5-01 | WP-sandbox-os |
| NET-P2-1 | `crates/net/src/h2/mod.rs:60-65` | P2 | MAX_CONCURRENT_STREAMS = 8 vs RFC default 100 (deliberate, document). | NETWORK-SECURITY §2.2 | WP-net-h2-config |
| NET-P2-2 | `crates/net/src/cache.rs` | P2 | Cache: no stale-while-revalidate, partial/206, Vary beyond 2, compression-aware keys. | NETWORK-SECURITY §4 | WP-net-cache |

### Platform F1 (critical)

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| F1-IMG-01 | `crates/image/src/lib.rs:46-56` | P2 | Scaled decode nearest-neighbour aliasing. | PLATFORM-FINDINGS §4.1 | WP-image-scale |
| F1-IMG-02 | `crates/image/src/lib.rs:13` | P2 | GIF only first frame (animated lost). | PLATFORM-FINDINGS §4.1 | WP-image-gif |
| F1-IMG-03 | `crates/image/src/lib.rs:64-65` | P2 | No color management (gAMA/iCCP/sRGB ignored). | PLATFORM-FINDINGS §4.1 | WP-image-color |
| F1-IMG-04 | `crates/image` (no sandbox dep) | P1 | Decoders in-process, no sandbox. | PLATFORM-FINDINGS §4.1 | WP-image-sandbox |
| F1-FRM-01 | `crates/browser/src/forms/model.rs:40` | P1 | `<select>` renders only first option; no dropdown. | PLATFORM-FINDINGS §4.4 | WP-forms-select |
| F1-FRM-02 | `crates/browser/src/forms/model.rs:63-86` | P2 | File inputs treated as text; no file picker. | PLATFORM-FINDINGS §4.4 | WP-forms-file |
| F1-FRM-03 | `crates/browser/src/forms/model.rs:78-82` | P2 | No date/number/color widgets. | PLATFORM-FINDINGS §4.4 | WP-forms-widgets |
| F1-STO-01 | `crates/browser/src/main.rs:58-62` | P2 | Cookie jars in-memory; no on-disk persistence. | PLATFORM-FINDINGS §4.5 | WP-storage-persist |
| F1-STO-04 | `crates/render/src/scripts/types.rs:226-240` | P2 | RenderStorage in-memory only; no disk backend. | PLATFORM-FINDINGS §4.5 | WP-storage-persist |
| F1-STO-05 | `crates/render/src/scripts/types.rs:234-240` | P2 | No third-party partitioning beyond origin. | PLATFORM-FINDINGS §4.5 | WP-storage-partition |
| F1-SVG-01 | `crates/svg/src/lib.rs:88-91` | P2 | Filter subset (only feGaussianBlur/feOffset/feFlood+Composite). | PLATFORM-FINDINGS §4.2 | WP-svg-filters |
| F1-SVG-02 | `crates/svg/src/lib.rs:95` | P2 | SMIL partial. | PLATFORM-FINDINGS §4.2 | WP-svg-smil |
| F1-FNT-01 | `crates/fonts/src/lib.rs` | P2 | No bidi/vertical/variable/color fonts. | PLATFORM-FINDINGS §4.3 | WP-fonts-bidi |

### Platform F2 (informative)

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| F2-MED-01 | `crates/render/src/media.rs` | P1 | No system audio output. | PLATFORM-EXTENDED §4.1 | WP-media-audio |
| F2-STO-01 | crates (0 refs) | P1 | IndexedDB entirely absent. | PLATFORM-EXTENDED §4.2 | WP-storage-idb |
| F2-STO-03 | crates (0 refs) | P1 | OPFS absent. | PLATFORM-EXTENDED §4.2 | WP-storage-opfs |
| F2-GL-01 | `crates/js/src/canvas/webgl.rs:4` | P1 | WebGL no shaders/textures/depth/FBOs. | PLATFORM-EXTENDED §4.7 | WP-webgl-depth |
| F2-GPU-01 | crates (0 refs) | P1 | WebGPU entirely absent. | PLATFORM-EXTENDED §4.8 | WP-webgpu |
| F2-RTC-01 | crates (0 refs) | P1 | WebRTC entirely absent. | PLATFORM-EXTENDED §4.8 | WP-webrtc |
| F2-A11Y-01 | `crates/browser/src/a11y/*` | P2 | No native AT-SPI OS integration. | PLATFORM-EXTENDED §4.4 | WP-a11y-os |
| F2-DT-01 | `crates/browser/src/devtools/protocol.rs` | P2 | No Console/Debugger/Profiler/Memory/Application domains. | PLATFORM-EXTENDED §4.5 | WP-devtools-domains |
| F2-WD-01 | `crates/browser/src/webdriver/*` | P2 | No classic WebDriver endpoint. | PLATFORM-EXTENDED §4.6 | WP-webdriver-classic |

### Performance / stability

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| PERF-P1-1 | `crates/render/src/pipeline/budget.rs:47-80` | P1 | Budget breaches are warnings, not failures; 11/15 degraded sites. | PERF-STABILITY §2.3/§4 | WP-perf-budgets |
| PERF-P1-2 | `crates/browser/src/pages/about.rs:55-62` | P1 | about:memory/performance/crashes render `unavailable`. | PERF-STABILITY §3.1 | WP-about-memory |
| PERF-P1-3 | (no tests) | P1 | No long-session leak tests; Boa GC not driven. | PERF-STABILITY §3.2 | WP-leak-tests |
| PERF-P1-4 | `.github/workflows/*` | P1 | MSRV 1.91 declared but not exercised (CI uses 1.99.1). | PERF-STABILITY §5.2 | WP-msrv-ci |
| PERF-P1-5 | `.github/workflows/release.yml` | P1 | No SLSA provenance / reproducible-build verification. | PERF-STABILITY §5.2 | WP-release-provenance |
| PERF-P2-1 | `docs/PERFORMANCE.md:6-19` | P2 | Baseline captured on loaded machine (load 8.1–13.0); not reproducible. | PERF-STABILITY §2.1 | WP-bench-repro |
| PERF-P2-2 | `docs/PERFORMANCE.md:267-268` | P2 | Showcase rows stale (r32 values, not remeasured). | PERF-STABILITY §2.1 | WP-bench-refresh |
| PERF-P2-3 | `fuzz-nightly.yml` | P2 | LSan disabled for js_eval/js_module (Boa ~56 B leak). | PERF-STABILITY §3.3 | WP-fuzz-lsan |

### Architecture

| ID | File:line | Sev | Description | Evidence | Suggested WP |
|---|---|---|---|---|---|
| ARCH-P2-1 | `crates/js/src/runtime/globals/features.rs` (924 LOC) | P2 | Oversized file (>500 LOC). | ARCHITECTURE-FINDINGS §3 | WP-split-features |
| ARCH-P2-2 | `crates/layout/src/bidi.rs` (531+ LOC) | P2 | Oversized file (>500 LOC). | ARCHITECTURE-FINDINGS §3 | WP-split-bidi |
| ARCH-P2-3 | `crates/{js,browser,render,css,net,layout}` | P2 | 6 crates >20 kLOC (plan ≤20 kLOC). | ARCHITECTURE-FINDINGS §4 | WP-split-crates |
| ARCH-P2-4 | `docs/architecture-deps.toml` | P3 | `megi-rune` not in DAG manifest. | ARCHITECTURE-FINDINGS §1 | WP-dag-rune |

## P2 — perf (selected, non-blocking)

- CSS selector budget resets per element if no StylePassScope (`crates/css/src/selector/chunk1.rs:8,130-141`).
- Paint text letter/word-spacing uniform (`crates/paint/src/painter/text.rs:66-159`).
- Text decorations by font-size not metrics (`crates/paint/src/painter/text.rs:231-249`).
- Bidi/vertical text out of scope (`crates/fonts/src/lib.rs:50-57`, `crates/paint/src/painter/text.rs:85-116`).
- Float O(F²) mitigated by cap 4096 (`crates/layout/src/block/floats.rs:9-19`).
- Global OnceLock caches permanent on transient failure (#1468/#1473/#1475).
- Render double with scripting (#1471).
- Calc viewport default 1280×720 if not installed (#1469, mitigated in render `styles.rs:88`).
- getBoundingClientRect frozen (#1470).
- `mask-image` multi-capa (#2332) — verify; code already supports gradients/multi-capa (`crates/css/src/properties/mask.rs:24-50`).
- `translate()` percentages (#2322) — verify; code already accepts `%` (`crates/css/src/transform.rs:107`).

## P3 — cosmetic

- `bidi.rs`/`features.rs` oversized (legacy).
- `numeric_ranges.rs` untracked in ledger (FINAL-REVIEW H1).
- Overlay color packing / find offset (#2382/#2383) (shell).
- SVG raster golden byte-idéntico (already).
- `lib.rs` stale Boa version doc (JS-P1-9).
- Various test-quality issues (proptests vacuous, oracles circular) — F1 lists.

## Counts

- P0: 4 (1 fixed: CORE-P0-2; 1 fixed: CORE-P0-3) → 2 open P0.
- P1: ~60 (core 29 + JS 18 + net 6 + platform F1 4 + platform F2 6 + perf 5 + arch 0).
- P2: ~30+ (listed selected).
- P3: ~10.

Total open P0/P1 referenced in LEDGER.tsv (below).

## Notes

- No code was modified. All entries cite phase docs; verify against code before fixing (AGENTS §1.3: code is truth).
- Suggested WP names are proposals; actual WPs must be registered in `docs/work-packages/BOARD.md` (generated).
- Test-quality issues (proptest vacuous, circular oracles) are listed in phase docs §"Test gaps"; not duplicated here except where they mask correctness (EXIF oracle).
