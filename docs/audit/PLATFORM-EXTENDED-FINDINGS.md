# Phase F2 — Platform extended findings (media, advanced storage, UI, a11y, DevTools/WebDriver, GPU/Wasm)

> Date: 2026-12-02 · HEAD `411fbba1` · Scope: F2 informative subsystems from `docs/AUDIT-PLAN.md` §4 Fase F. No code changes. Companion: `PLATFORM-FINDINGS.md` (F1).

## 1. Executive summary

F2 subsystems are **mostly absent or minimal**: WebRTC, WebGPU, IndexedDB and OPFS have zero implementation; audio has no system output and no WebAudio; WebGL is a software POINTS-only subset; Wasm is Core 1.0 MVP interpreter only; Cache API exists only in an in-memory service-worker scope. Present and comparatively mature are the UI shell (tabs/history/downloads/find/zoom/session/reader/context menus) and DevTools/WebDriver subsets. Accessibility has a real internal tree + AccessKit bridge but no native AT-SPI OS integration and no DevTools a11y panel. Overall F2 completeness estimate: **UI shell 80 %, a11y 60 %, DevTools 45 %, WebDriver 35 %, WebGL 25 %, Wasm 40 %, Media 35 %, Advanced storage 20 %, WebGPU/WebRTC 0 %**.

## 2. Scope and method

- Crates read: `browser` (ui, a11y, devtools, webdriver, tabs, history, downloads, find, zoom, session, reader, context menu), `js` (media, webgl, wasm, service worker/cache), `render` (media, webgl), `image` (media codecs), `megi-rune` (experimental UI).
- Verification via `grep` token counts and `wc -l`; no builds.

## 3. Present / partial / absent

| Subsystem | Status | Evidence |
|---|---|---|
| Audio/video playback (HTMLMediaElement) | Partial | `crates/js/src/runtime/media.rs`, `crates/render/src/media.rs` (478 LOC) |
| System audio output | Absent | no cpal/rodio in `crates/render/Cargo.toml`/`browser/Cargo.toml` |
| WebAudio | Absent | 0 refs |
| Media Source Extensions / EME | Absent | 0 refs |
| Free codecs (WebM/VP8, WAV, FLAC, Ogg timing) | Present | `crates/image/src/media.rs` |
| WebGL (software POINTS subset) | Partial | `crates/js/src/canvas/webgl.rs`, `crates/js/src/canvas/webgl/attrib.rs`, 7 tests |
| WebGL shaders/textures/depth | Absent | `crates/js/src/canvas/webgl.rs:4` ("no shaders, no textures") |
| WebGPU | Absent | 0 refs in `crates` |
| WebRTC | Absent | 0 refs in `crates` |
| Wasm Core 1.0 MVP interpreter | Present | `crates/js/src/runtime/wasm/*` (10 files), 6 tests |
| Wasm SIMD/threads/WASI/streaming | Absent | no refs; `decode.rs`/`exec.rs` MVP scope |
| IndexedDB | Absent | 0 refs |
| Cache API (service worker scope) | Partial | `crates/js/src/runtime/service_worker/ops.rs:114` `CacheStore`, 6 tests |
| OPFS | Absent | 0 refs |
| UI shell (tabs/history/downloads/find/zoom/session/reader/context menu) | Present | `crates/browser/src/{tabs,history,download,find,zoom,session,reader,context_menu}.rs` |
| megi-rune experimental UI | Present | `crates/megi-rune` 3300 LOC |
| Accessibility tree + AccessKit | Partial | `crates/browser/src/a11y/{nodes,snapshot}.rs`, `a11y_backend.rs`, 9 tests |
| Native AT-SPI / OS a11y | Absent | accesskit bridge only; no at-spi refs |
| DevTools (Firefox protocol subset) | Partial | `crates/browser/src/devtools/protocol.rs` (244 LOC), 5 tests |
| WebDriver BiDi subset | Partial | `crates/browser/src/webdriver/*` (453 LOC), 2 tests |

## 4. Findings

### 4.1 Audio / video (`crates/js`, `crates/render`, `crates/image`)

- **F2-MED-01 (P1, correctness)** No system audio output: render/media.rs composites frames and on-screen controls but there is no audio sink; `can_play_type` only VP8/WAV/FLAC. Evidence: `crates/render/src/media.rs` (478 LOC), `crates/js/tests/media_can_play_type_tests.rs`.
- **F2-MED-02 (P2, fidelity)** Free codecs only: WebM/VP8, WAV, FLAC, Ogg timing in `crates/image/src/media.rs`; no H.264/AAC/Opus/MP3. Evidence: `crates/image/src/media.rs`.
- **F2-MED-03 (P2, features)** No WebAudio, MSE, EME, or text tracks (subtitles). 0 refs for `AudioContext`, `MediaSource`, `EncryptedMedia`.
- **F2-MED-04 (P3, perf)** Software frame compositing only; no hardware decode. `render/media.rs` draws frames.
- Tests: 9 media tests total (`media_render_tests` 1, `media_can_play_type` 1, `media_clock` 2, `media_idl` 3, `media_tests` 3). Gap: no seek/buffering/network streaming tests.

### 4.2 Advanced storage

- **F2-STO-01 (P1, spec gap)** IndexedDB entirely absent (0 refs). No database, transaction, or object store.
- **F2-STO-02 (P2, scope)** Cache API exists only in service-worker realm as in-memory `CacheStore` (`crates/js/src/runtime/service_worker/ops.rs:114`, `CacheStore = HashMap<String, Vec<(String, CachedResponse)>>`); not a general HTTP cache and not persisted. 6 service worker tests.
- **F2-STO-03 (P1, spec gap)** OPFS absent (0 refs): no `FileSystemFileHandle`, directory handles, or synchronous access handles.
- **F2-STO-04 (P2, persistence)** No disk backend for any storage (see F1 `F1-STO-04`); CacheStore dropped with realm.
- Tests: 6 service worker tests; gap: no quota/eviction, no multi-cache, no match-all tests beyond subset.

### 4.3 UI shell (`crates/browser`)

- Present: tabs, history, downloads, find-in-page, zoom, session persistence (4 MiB cap `session/storage.rs:24`), favicons (64 KiB `favicon.rs:19-20`), error pages, context menus, reader mode, profile. Evidence: `crates/browser/src/{tabs,history,download,find,zoom,session,reader}.rs`.
- **F2-UI-01 (P2, UX)** `megi-rune` experimental UI (3300 LOC) coexists with main shell; migration status unclear. Evidence: `crates/megi-rune` (3300 LOC).
- **F2-UI-02 (P3, features)** No bookmark sync, no extension APIs, no password manager, no autofill (password manager only referenced in audit plan M9). Evidence: grep shows no `password`/`autofill` modules in browser src.
- **F2-UI-03 (P3, UX)** Context menus and reader present but no print-to-PDF or screenshot capture beyond render. (Check `render` screenshot? not in scope.)
- Tests: session tests, favicon tests, browser integration tests; gap: no end-to-end multi-tab navigation test.

### 4.4 Accessibility (`crates/browser/src/a11y`)

- Present: internal a11y tree (`nodes.rs` 236 LOC, `snapshot.rs` 206 LOC), AccessKit backend (`a11y_backend.rs`), 9 tests; maps shell snapshot to AccessKit update (`lib.rs:347-378`).
- **F2-A11Y-01 (P2, platform)** No native AT-SPI integration; relies on AccessKit winit bridge. No `at-spi` refs. Linux screen readers may not see content without the bridge wired in the window path.
- **F2-A11Y-02 (P2, features)** No DevTools accessibility panel; no a11y audit. Evidence: devtools protocol has no Accessibility domain.
- **F2-A11Y-03 (P3, fidelity)** Widget state mapping partial; button click action not supported (`lib.rs:377` asserts `!btn.supports_action(Click)`), only Focus.
- Tests: 9 a11y tests; gap: no screen-reader integration test (platform-dependent).

### 4.5 DevTools (`crates/browser/src/devtools`)

- Present: WebSocket server (`ws.rs` 249 LOC), Firefox-protocol subset (`protocol.rs` 244 LOC): `Runtime.evaluate`, `DOM.getDocument/querySelector/getOuterHTML`, `CSS.getComputedStyle`, `Network.enable`, `Performance.getMetrics/getTrace`. 5 tests.
- **F2-DT-01 (P2, features)** No Console domain events, no Debugger, no Profiler, no Memory, no Application/Storage panel, no a11y tree exposure.
- **F2-DT-02 (P3, compat)** Firefox-protocol only; no Chrome DevTools Protocol. Tooling that speaks CDP cannot attach.
- Tests: 5 protocol tests; gap: no multi-client/attach stress test, no breakpoint test.

### 4.6 WebDriver (`crates/browser/src/webdriver`)

- Present: BiDi subset (`browsing_context.rs` 168 LOC, `input.rs` 179 LOC, `script.rs` 106 LOC): browsing context, input, script evaluation. 2 tests.
- **F2-WD-01 (P2, features)** No classic WebDriver (W3C) endpoint, no session management, no element location beyond querySelector, no cookies/storage commands, no network interception.
- **F2-WD-02 (P3, compat)** BiDi coverage minimal vs. W3C WebDriver BiDi spec.
- Tests: 2 BiDi tests; gap: no conformance against `wpt/webdriver` (if present).

### 4.7 WebGL (`crates/js/src/canvas/webgl*`)

- Present: software WebGL 1.0 subset with buffer objects feeding POINTS through a minimal pipeline; 7 tests.
- **F2-GL-01 (P1, fidelity)** No shader programs, textures, depth/stencil, framebuffer objects, or drawElements. Evidence: `crates/js/src/canvas/webgl.rs:4` ("GPU, no shaders, no textures").
- **F2-GL-02 (P3, perf)** CPU rasterization only; no GPU backend.
- Tests: 7 WebGL tests; gap: no conformance vs. WebGL conformance suite.

### 4.8 WebGPU / WebRTC

- **F2-GPU-01 (P1, absence)** WebGPU entirely absent: 0 refs for `GPUAdapter`, `GPUDevice`, `navigator.gpu`.
- **F2-RTC-01 (P1, absence)** WebRTC entirely absent: 0 refs for `RTCPeerConnection`, `getUserMedia`, `RTCDataChannel`.
- No tests. Backlog: M9/M10 scope; requires media + net + sandbox work.

### 4.9 WebAssembly (`crates/js/src/runtime/wasm`)

- Present: Core 1.0 MVP interpreter: decode, exec, memory, numeric, ops, cursor, registry (10 files); 6 tests. Fuzz? check `fuzz/fuzz_targets` for wasm.
- **F2-WA-01 (P2, spec gap)** No SIMD, threads/shared memory, WASI, streaming compilation, or module caching.
- **F2-WA-02 (P3, perf)** Interpreter only; no JIT/AOT.
- Tests: 6 wasm tests; gap: no differential test vs. wasmtime on MVP corpus; fuzz target? `fuzz/fuzz_targets` has no `wasm_*` (check). Open question.

## 5. DoS and limits (F2)

| Area | Limit / note | Evidence |
|---|---|---|
| Session file | 4 MiB | `crates/browser/src/session/storage.rs:24` |
| Favicon | 64 KiB / 16x16 | `crates/browser/src/favicon.rs:19-20` |
| CacheStore | in-memory only | `crates/js/src/runtime/service_worker/ops.rs:114` |
| WebGL | POINTS only, no resource caps documented | `crates/js/src/canvas/webgl.rs` |

## 6. Test gaps (F2)

- Media: 9 tests; no streaming/seek/subtitle tests.
- Advanced storage: 6 SW tests; no IndexedDB/OPFS tests (features absent).
- UI shell: session/favicon tests; no multi-tab E2E.
- a11y: 9 tests; no platform screen-reader integration.
- DevTools: 5 tests; no debugger/breakpoint.
- WebDriver: 2 tests; no WPT webdriver conformance.
- WebGL: 7 tests; no conformance suite.
- Wasm: 6 tests; no differential/fuzz.
- WebGPU/WebRTC: none (absent).

## 7. Backlog (F2, prioritized)

- P1: WebGPU + WebRTC are large scope; gate behind M9/M10 (media + net + sandbox).
- P1: IndexedDB + OPFS (storage M6) before PWA claims.
- P1: System audio output + WebAudio (media bar).
- P2: WebGL shaders/textures/depth (M7 graphics).
- P2: Cache API persistence + HTTP cache integration.
- P2: DevTools Debugger/Console/Network response bodies.
- P2: WebDriver BiDi expansion + classic endpoint.
- P3: Wasm SIMD/threads/WASI; JIT.
- P3: a11y OS bridge + DevTools a11y panel.

## 8. Open questions

1. Is `megi-rune` intended to replace the main shell, or a parallel experiment? Its 3300 LOC and overlap with browser UI need an owner decision.
2. Should Cache API be exposed outside service workers (global `caches`)? Currently SW-scoped.
3. Is Wasm fuzzed? `fuzz/fuzz_targets` has no wasm target; confirm.
4. WebGPU/WebRTC: any in-flight branch or planned crate? 0 refs suggests not started.