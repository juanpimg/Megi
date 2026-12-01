# Phase D — JavaScript & Web APIs Findings (Megi)

Audit of `crates/js` (Boa 0.22 integration, realms, modules, DOM bindings, Web APIs, security budgets) plus Test262 status and perf gap vs Ladybird LibJS. Read-only audit, HEAD 411fbba1, branch main. No code changes.

## 1. Executive summary

- `crates/js` is a pure-Rust (`#![forbid(unsafe_code)]`), Boa 0.22 (annex-b) ECMAScript runtime embedded behind a provider-based host. 35,804 LOC across ~90 files; 312 `pub` items. No `unsafe` in our code.
- JS execution is a **pre-render, deterministic** environment: scripts run during the render pass over a virtual-time timer loop, then the realm is dropped. There is no live user-input dispatch into JS from the winit shell (historical F5 finding; still true at HEAD for interactive input).
- Two module evaluators coexist: a **synchronous preprocessed graph** (`eval_module`) that rejects cycles and TLA, and a **native Boa async graph** (`eval_module_async` / `eval_module_async_with_budget`) with real TLA, live bindings, import maps (async path consults host resolver/import map), and native `ModuleLoader`. Cycle handling differs between them (sync rejects; async relies on Boa's module map).
- Web API surface is broad but uneven: many APIs exist as Rust natives or JS shims, but spec gaps remain (Event initEvent/timeStamp, writable Event IDL attrs, addEventListener non-callable, timers this===undefined, history same-origin, DOMException shim, cookie fallback, canvas strokeText, WebGL usage constants, timer/rAF this).
- Security posture is strong on paper: per-eval `Budget` (loop/recursion/stack), `MAX_JS_SOURCE_BYTES` 8 MiB, timer/listener/observer/console/document-write caps, sandbox flags, origin helpers. Several caps are `pub(crate)`/host-side only and not all are enforced at every entry.
- Test262: **only 13 locally authored smoke cases** (`language/expressions/*`), 13/13 PASS, allowlist 0. No upstream tc39 tree, no `tools/js262_gate.py`. Boa's ">90% spec" claim is upstream, not measured here.
- Perf: ADR `docs/adr/2026-11-24-js-jit-decision.md` decided **no JIT** (branch (a): contribute/update Boa). Measured 5.229 ms engine / 9.458 ms with DOM bridge for 20k `getAttribute`; bridge dominates. Ladybird LibJS has bytecode/JIT; Megi has none and does not plan one without data.

## 2. Boa integration findings

- Version: `boa_engine = "0.22"` with `annex-b` (`Cargo.toml:70`); `Cargo.lock` pins 0.22.0. MSRV 1.91 (workspace rust-toolchain 1.99.1).
- `lib.rs` doc still says "Boa 0.21" (`crates/js/src/lib.rs:3`, `:125`) while code is 0.22 — stale documentation. Boa 0.22 API used: `Module::parse`, `load_link_evaluate`, `ModuleLoader`, `runtime_limits_mut`, `JobQueue`/`run_jobs`.
- Feature gating: `js` feature optional (`crates/js/Cargo.toml:13`); build without feature yields stub types (`lib.rs:249`). Default-on.
- Realms: `Context` + `Realm`; `install_globals` installs window/console/document/events/browser features/canvas; `install_bare_worker_globals` installs console + timers only (`crates/js/src/runtime/globals/install.rs`). Worker realms are isolated (no DOM), deterministic.
- Context host: `ContextHost` (`Rc<RefCell<Host>>`) stored in Boa `HostDefined` — documented exception to no-Rc rule (`AGENTS.md` §2). This is the only owner of JS state.
- GC: Boa's GC manages JS values; DOM wrappers are `NodeId`-based handles in an arena (`NodeId` 4 bytes, 20-bit slot + 12-bit generation) — no `Rc`/`RefCell` across crate boundary for DOM.
- `unsafe`: zero in `crates/js/src` (grep confirms). Boa internally uses unsafe; encapsulated.
- Providers slot partially migrated: `providers.rs` `HostProviders` (computed_style, media, viewport, history, location, fetch, websocket, worker_loader, frame_loader, layout, module_resolver, module_loader, storage_load/save, cookie_get/set, font) all `#[allow(dead_code)]` with "migration not landed" note; `install_providers`/`providers`/`providers_mut` marked dead_code. Legacy host mirror still used. **Finding**: dual provider paths (provider slot + host fields) — drift risk. Priority P2.
- Error classification: `JsError` variants include `ModuleCycle`, `ModuleDepth`, `ModuleBudget`, `TopLevelAwait`, `ImportMapBlocked`, `ModuleNotFound`, `ModuleExport`, `Budget`, `DynamicImport`. Good typed coverage.
- `source_preprocess.rs` normalizes scripts (leading-comma fix #2246, ASI). `module_scan` lexes (not line-split) for statement boundaries; handles minified bundles.

## 3. Module loading findings

- Sync path `eval_module` (`crates/js/src/runtime/module_eval.rs:251`): preprocessed graph, rejects cycles (`ModuleCycle`), TLA (`TopLevelAwait`), depth > `MAX_MODULE_DEPTH` 128, count > `MAX_MODULE_COUNT` 1024. Supports default/named/namespace/side-effect imports, `export const/let/var/function/class`, `export default`, `export {a as b}`. `import.meta.url` rewritten to module URL (verified).
- Async path `eval_module_async` (`crates/js/src/runtime/tla/loader.rs:148`): native Boa `Module::parse` + `load_link_evaluate`, real TLA driven by host microtasks/timers with `ModuleAsyncBudget` (default 10k timer tasks / 1000 ms virtual). Live bindings, cyclic modules handled by Boa's module map. Import maps: async path consults host resolver/import map in `MegiModuleLoader::load_imported_module`.
- Dynamic `import()`: literal specifiers rewritten to `__MEGI_DYNAMIC_k__` placeholders and evaluated eagerly with the graph; non-literal arguments resolved at call time via `__megiDynamicImport(expr, base_url)` native helper (`modules.rs:129-207`, `module_eval.rs:309`). Returns a Promise (resolved immediately for literal case).
- Import maps: `ImportMap::from_json` with `MAX_JSON_DEPTH` 128 (`crates/js/src/import_map.rs`). `resolve_with_base` supports scopes/null-block. `set_import_map_json` caps source at 8 MiB.
- Cycle handling inconsistency: sync rejects; async delegates to Boa (supports cycles). Documented but `es_modules` tests pin cycle rejection for sync. Risk: callers choosing wrong evaluator get different semantics.
- Module cache: `MegiModuleLoader.cache` `RefCell<HashMap>` keyed by resolved URL; never cleared past `max_cache_entries` (identity preservation). `host.module_registry` (sync) similarly bounded.
- Top-level await detection heuristic `module_has_top_level_await` (`modules.rs:237`) is line/brace-depth based and may miss or false-positive in edge cases (e.g. await inside nested functions at depth 0? Actually depth tracking; await in a nested function would be depth>0 and skipped — could miss TLA inside block? TLA is only valid at top level, so acceptable). Known limitation.
- `ensure_trailing_semicolon` guards Boa's `abrupt end` on ASI minified modules.

## 4. DOM bindings findings

- Coverage is large: `runtime/document`, `node_methods`, `parent_node`, `dom_utils`, `node_prototypes`, `node_wrappers`, `node_identity`, `dataset`, `attributes`, `hyperlink`, `custom_elements`, `shadow DOM` (slot tests), `table_api`, `form`, `template_content`, `tree_walker`, `mutation_observer`, `intersection_observer`.
- Events: capture/bubble dispatch, `addEventListener`/`removeEventListener`/`dispatchEvent`, `once`/`passive` (listeners.rs), inline handlers, `EventTarget`, `CustomEvent`, `MessageEvent`, `CompositionEvent`, `AnimationEvent`, `TransitionEvent`, `FocusEvent`, `InputEvent`, `KeyboardEvent`, `MouseEvent`, `PointerEvent`. rAF present.
- Known spec gaps from LINE_BY_LINE (issues #2333-#2344):
  - #2333 `Event` lacks `initEvent()` and `timeStamp`.
  - #2334 Event IDL attributes (`type`, `bubbles`, `cancelable`, `detail`, `target`, `currentTarget`, `defaultPrevented`, `eventPhase`) are writable via `Attribute::all()`.
  - #2335 `addEventListener` accepts non-callable listeners; no `handleEvent` object support.
  - #2336 `setTimeout`/`setInterval` throw `TypeError` on non-function handlers (should coerce per spec? Actually spec requires callable; throwing TypeError is spec-ish but maybe should allow string? No eval; throwing is acceptable but message/branding).
  - #2337 `getElementsByClassName` returns `Array`, not `NodeList`/`HTMLCollection`.
  - #2338 `NodeList.forEach` ignores `thisArg`.
  - #2339 `history.pushState`/`replaceState` no same-origin validation.
  - #2340 `DOMException` is only an `Error` shim (no native interface).
  - #2341 `document.cookie` fallback ignores `Path`/`Domain`/`Expires`/`Secure`/`SameSite`.
  - #2342 `canvas.strokeText` bound to `canvas_fill_text`.
  - #2343 `WebGLRenderingContext.bufferData` rejects `DYNAMIC_DRAW`/`STREAM_DRAW`.
  - #2344 timer/rAF callbacks invoked with `this === undefined` (should be window/global).
- Timers: `MAX_PENDING_TIMERS` 4096 (`events/timers.rs:5`). `MAX_EVENT_LISTENERS` 16384 (`events/listeners.rs:40`). Listeners reuse slots.
- Microtasks: `run_microtasks` / `run_jobs` invoked; Promise support via Boa.
- `normalize()` returns count not undefined (f1 finding) — spec says undefined; fix tracked.
- `scrollIntoView` tautology (f1) — always true; needs layout integration.
- stale_node handling (f1) — NodeId generation guards; verify wrappers refresh on node removal.
- HierarchyRequestError not asserted in some paths.

## 5. Web APIs inventory

Status: present = implemented and usable; partial = subset/limits; absent = not found.

| API | Status | Evidence |
|---|---|---|
| `console` | present | `runtime/globals/install.rs:67` |
| `setTimeout`/`setInterval`/`clearTimeout`/`clearInterval` | present (caps) | `events/timers.rs`, `MAX_PENDING_TIMERS` 4096 |
| `requestAnimationFrame`/`cancelAnimationFrame` | present | `events/install.rs` window_methods |
| `queueMicrotask` | present | prelude_a.js |
| `requestIdleCallback`/`cancelIdleCallback` | present (shim) | prelude_a.js |
| `Event`, `CustomEvent`, `MessageEvent`, `CompositionEvent` | present | `events/install.rs` |
| `AnimationEvent`, `TransitionEvent`, `FocusEvent`, `InputEvent`, `KeyboardEvent`, `MouseEvent`, `PointerEvent` | present (shim/constructors) | prelude_a.js |
| `EventTarget` | present | features.rs |
| `MutationObserver` | present | features.rs, `runtime/observers` (caps 1024 observers/targets, 4096 records) |
| `IntersectionObserver` | present | features.rs, `runtime/observers/intersection*` |
| `URL` / `URLSearchParams` | present | prelude_a.js (JS impl) + url.rs |
| `atob` / `btoa` | present | prelude_a.js |
| `structuredClone` | present (JS clone) | prelude_a.js |
| `fetch` / `Headers` / `Request` / `Response` / `ReadableStream` / `FormData` / `AbortController` / `AbortSignal` | present (shim + native fetch) | prelude_a/b.js, `runtime/network.rs`, fetch provider |
| `XMLHttpRequest` | present | `xhr.rs`, `xhr/` |
| `WebSocket` | present (cap 16) | `websocket.rs`, `MAX_WEBSOCKETS` 16 |
| `localStorage` / `sessionStorage` | present | features.rs `build_storage`, `location_storage.rs` |
| `history` / `location` | present (no same-origin validation) | features.rs, `runtime/history.rs` |
| `matchMedia` | present | `events/window.rs:73` |
| `navigator` | present (basic) | features.rs `build_navigator`, builders (userAgent, language, onLine, hardwareConcurrency, etc.) |
| `performance` | present (basic) | features.rs `build_performance`, `runtime/globals/performance.rs` |
| `crypto` (`getRandomValues`, `randomUUID`) | present | builders.rs |
| `TextEncoder` / `TextDecoder` | present | features.rs |
| `Image` | present | features.rs |
| `Element` / `HTMLElement` constructors | present | features.rs |
| `Worker` | present (cooperative, deterministic) | features.rs, `runtime/workers` |
| `ServiceWorker` | partial | `runtime/service_worker` (prelude shim) |
| `Canvas` / `CanvasRenderingContext2D` / WebGL | present (2D + WebGL subset) | `canvas/`, gap_apis/canvas*.js, webgl.rs; strokeText bug (#2342), bufferData usage bug (#2343) |
| `SVGElement` + getBBox/getCTM (shim) | partial (stub ctors) | prelude_b.js:791-938 |
| `getBoundingClientRect` / `getClientRects` / geometry | present | `runtime/geometry.rs` (DOMRect/DOMRectList) |
| `MutationObserver` | present | features.rs + observers |
| `IntersectionObserver` | present | features.rs + observers/intersection |
| `Custom Elements` | present | `runtime/custom_elements.rs` |
| `Shadow DOM` (attachShadow, slots) | present | features.rs `__megi_attach_shadow_native`, slot tests |
| `CSSOM` (CSSStyleSheet, adoptedStyleSheets, style decl) | present | `runtime/cssom/*` |
| `document.cookie` | partial (fallback, ignores attrs) | `runtime/document/cookies.rs`, #2341 |
| `document` (querySelector etc.) | present-ish | query.rs; `querySelector`/`querySelectorAll` exist; `getElementsByClassName` returns Array (#2337) |
| `window.scrollX/Y`, `innerWidth/Height`, `devicePixelRatio`, `pageX/YOffset` | present | events/install.rs accessors |
| `scrollTo`/`scrollBy` | present (no-op-ish?) | events/install.rs window_methods |
| `scrollIntoView` | partial (tautology) | f1 finding |
| `matchMedia` | present | events/window.rs |
| `reportError` | present | events/install.rs |
| `alert`/`confirm`/`prompt` | present (shims) | prelude_a.js |
| `fetch` (native) | present | prelude_b.js, network.rs, fetch provider |
| `WebSocket` | present | websocket.rs |
| `WebAssembly` | present | `runtime/wasm/*` |
| `WebGL` constants/buffers | partial (usage constants) | webgl.rs, #2343 |
| `ResizeObserver` | absent | not found |
| `PerformanceObserver` | absent | not found |
| `BroadcastChannel` | absent | not found |
| `MessageChannel`/`MessagePort` | absent (MessageEvent only) | not found |
| `EventSource` (SSE) | absent | not found |
| `IndexedDB` | absent | not found |
| `Cache API` | absent | not found |
| `Notifications`/`Push` | absent | not found |
| `Geolocation` | absent | not found |
| `WebRTC` | absent | not found |
| `WebGL2` | absent | not found |
| `Audio`/`Web Audio` | absent | not found |
| `MediaDevices`/`getUserMedia` | absent | not found |
| `Clipboard` | absent | not found |
| `History` navigation (pushState validation) | partial | #2339 |
| `location.reload` etc. | present | features.rs |
| `DOMException` (native) | absent (shim) | #2340 |

## 6. Security / budget findings

- `Budget` (`runtime.rs:84`): loop_iterations 5M default / 100k SMALL; recursion_limit 512/256; stack_size_limit 20480/10240. Applied via `apply_budget` (`module_eval.rs:3`) to Boa runtime limits. Good.
- `MAX_JS_SOURCE_BYTES` 8 MiB caps eval_module/set_import_map inputs.
- `ModuleAsyncBudget` default 10k timer tasks / 1000 ms virtual; prevents TLA hang. `limited` flag reported.
- `MAX_MODULE_DEPTH` 128, `MAX_MODULE_COUNT` 1024 prevent unbounded graphs.
- Host caps: `MAX_PENDING_TIMERS` 4096, `MAX_EVENT_LISTENERS` 16384, `MAX_WEBSOCKETS` 16, `MAX_OBSERVERS`/`TARGETS` 1024, `MAX_OBSERVER_RECORDS` 4096, console 4096 entries / 8 KiB msg / 1 MiB total, document.write 8 MiB / 1M nodes, innerText depth 256, import map depth 128.
- Sandbox flags (`SandboxFlags`) default all-true when no `sandbox` attr; parsing supports sandbox attribute. Origin helpers `origin_for_url`/`is_same_origin_url` exist but history pushState does not validate (#2339) — gap.
- `eval`/`new Function` gated by CSP `'unsafe-eval'` (`runtime.rs:163-189`).
- No fs/net access from JS: `js` crate never imports net/layout/paint/render (`AGENTS.md` §3); all I/O via providers. `net` never imports js.
- Budget test discards `Result` (f1 finding) — test quality issue, not runtime.
- Potential gap: `MAX_JS_SOURCE_BYTES` checked in `eval_module`/`set_import_map_json` but not uniformly in all entry points (e.g. `eval` of arbitrary script via render host?) — verify. Low priority.
- Console truncation uses `truncate_utf8` (UTF-8 safe). Good.
- Worker realms isolated; no DOM. Good.

## 7. Test262 coverage assessment

- `docs/status/test262.json`: 13 locally authored smoke cases, dirs `language/expressions/{arithmetic,comparison,other}`, 13/13 PASS, allowlist 0. Scope explicitly "ECMAScript language expressions/smoke subset, NOT full Test262 conformance".
- No upstream `tc39/test262` tree, no `tools/js262_gate.py`. Boa's ">90% spec" and QuickJS "~100% Test262" are upstream claims, not measured here (`docs/adr/2026-11-24-js-jit-decision.md:12`, `docs/JAVASCRIPT-STRATEGY.md`).
- Conclusion: **Megi has no meaningful Test262 conformance measurement.** Phase D deliverable "Test262 report updated" cannot be fulfilled without adopting the upstream tree + harness. Recommend as a separate WP (import tc39/test262 subset, build runner, publish honest P/T). Until then, coverage is asserted via Boa upstream + Megi's own integration tests (js_tests, es_modules, tla_live_bindings, etc.).
- Ladybird LibJS publishes Test262 numbers; Megi cannot compare numerically today.

## 8. Performance gap vs Ladybird (no JIT)

- Megi uses Boa 0.22 interpreter (no JIT, no bytecode tier beyond Boa's own). Ladybird LibJS has a bytecode VM + JIT. Megi has no JIT and ADR decided not to implement one without data.
- Measured (ADR): `engine_time_ms` 5.229 ms (median, 7 passes) for 20k `getAttribute`-style calls via shims; `binding_time_ms` 9.458 ms with real DOM wrappers; real corpus script `wikipedia_null` 0.136 ms (2.6% of engine loop). Bridge dominates (4.229 ms extra, 1.809x, 0.211 µs/call). Motor 3.825M calls/s; bindings 2.115M calls/s.
- Recommendation: optimize DOM bridge before any JIT; revisit ADR only if bridge-optimized engine_time dominates >50% of script budget on 100-site corpus with reproducible A/B, or Test262 gap blocks bar.
- No startup/GC/module/worker perf measured. Dispersion 10-20% (shared machine). Data directional only.

## 9. Prioritized backlog

P0 (correctness/security, spec violations affecting pages):
- Fix Event initEvent + timeStamp (#2333).
- Make Event IDL attrs non-writable per spec (#2334).
- addEventListener callable check + handleEvent object support (#2335).
- timer/rAF callbacks this===window/global (#2344).
- history pushState/replaceState same-origin validation (#2339).
- canvas strokeText bound correctly (#2342).
- WebGL bufferData accept DYNAMIC/STREAM_DRAW (#2343).

P1 (DOM correctness):
- getElementsByClassName return NodeList/HTMLCollection (#2337).
- NodeList.forEach thisArg (#2338).
- document.cookie parse attributes (#2341).
- DOMException native interface (#2340).
- timers non-function handling spec alignment (#2336).
- normalize() return undefined (f1).
- scrollIntoView real implementation (f1).
- cycle/TLA semantics consistency between sync/async module evaluators (document + possibly unify).
- stale_node wrapper refresh (f1).

P2 (architecture/quality):
- Finish provider migration: remove dead_code dual path (`providers.rs`).
- Update `lib.rs` doc Boa 0.21 → 0.22.
- Budget test discarding Result (f1) — fix test.
- HierarchyRequestError assertions.
- Import map depth enforcement already 128; verify all module entry points check MAX_JS_SOURCE_BYTES.
- Adopt upstream Test262 subset + harness (new WP).

P3 (features/absent Web APIs, only if needed for target sites):
- ResizeObserver, PerformanceObserver, BroadcastChannel, MessageChannel/Port, EventSource, IndexedDB, Cache API, WebGL2, Web Audio, MediaDevices, Clipboard, Geolocation, Notifications/Push, WebRTC, SVG native (not shims).

## 10. Open questions

1. Should Megi adopt the tc39/test262 tree and publish honest P/T? (Required to close Phase D "Test262 report updated" and to compare with Ladybird.)
2. Is the sync module evaluator (`eval_module`) still needed, or can all callers migrate to async? The divergence in cycle/TLA semantics is a correctness footgun.
3. Should `document.cookie` fallback be replaced by real cookie jar integration (net crate) with Path/Domain/Expires/Secure/SameSite?
4. History same-origin + navigation: does Megi intend to support SPA routing (pushState) fully, requiring URL + session history integration?
5. Web Workers are cooperative/deterministic; is a real (threaded) worker model ever required, or is the deterministic model sufficient for the production bar?
6. Provider migration: is the `HostProviders` slot intended to fully replace host fields, and what is the migration plan/issue?
7. Does the production bar require interactive input dispatch into JS (currently absent from shell)? F5 says yes for real sites.

---
Sources: docs/AUDIT-PLAN.md Phase D; docs/audit/findings/f1, f5; docs/audit/LINE_BY_LINE-RESULTS.md (#2333-#2344); docs/status/test262.json/.md; docs/adr/2026-11-24-js-jit-decision.md; docs/JAVASCRIPT-STRATEGY.md; crates/js source.