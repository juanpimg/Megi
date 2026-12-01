# Gap matrix — Megi subsystems vs Ladybird/Chromium (Phase H)

> Audit deliverable. HEAD `411fbba1`. Completeness % are **functional vs a real browser** (Ladybird/Chromium), not vs internal phases. Evidence cited as `path:line` or phase doc. Refined from AUDIT-PLAN.md §5 with measured %.

## 1. Subsystem matrix S1–S15

| # | Subsystem | % | Evidence / justification |
|---|---|---:|---|
| S1 | Multi-process + IPC | 25 | Single process + cancelable render thread; renderer process pool ≤8 but render-only (`crates/browser/src/ipc/process_pool.rs`); no separate compositor/network/media/audio/image-decoder processes; sandbox Landlock Linux only (`crates/sandbox/src/lib.rs`). ARCHITECTURE-FINDINGS §5. |
| S2 | Render pipeline HTML/CSS/layout/paint | 90 | HTML 95, CSS 80, Layout 85, Paint 90, Raster 85 (CORE-PLATFORM §0). Tokenizer 84 states, 21 insertion modes, BFC/IFC/flex/grid/tables, display list + stacking, PNG/JPEG/GIF/WebP/VP8. Gaps: CSS nesting discarded, physical units, layout edge cases. |
| S3 | JavaScript engine | 70 | Boa 0.22, 35,804 LOC, broad DOM bindings, module graph, workers, canvas, WebGL subset. Gaps: Test262 only 13 smoke (no upstream tree), no JIT (ADR), dual module evaluators diverge, DOM API gaps #2333–#2344. JS-FINDINGS §1/§7/§8. |
| S4 | Networking (Fetch/HTTP/TLS/cache/cookies/CORS/proxy/HSTS) | 85 | HTTP/1.1+2+3, TLS rustls, RFC 9111 subset cache, RFC 6265 cookies, CORS, proxy, HSTS, mixed content, SRI, CSP 5 directives. Gaps: COOP/COEP/CORP absent, Permissions-Policy absent, h2 streams capped 8, response buffering, reduced PSL. NETWORK-SECURITY §1/§10. |
| S5 | Media (image/audio/video/WebRTC) | 55 | Images 85 (PNG/JPEG/GIF/WebP/AVIF, EXIF, scaled decode), SVG 80, fonts 75; audio/video partial 35 (WebM/VP8 keyframes, WAV, FLAC, Ogg timing; no system audio, no WebAudio/MSE/EME); WebRTC 0. PLATFORM-FINDINGS + PLATFORM-EXTENDED §4.1. |
| S6 | Storage (cookies/LS/IndexedDB/cache storage/OPFS) | 60 | Cookies + Web Storage (1 MiB cap, origin partitioned) present; IndexedDB 0, OPFS 0, Cache API in-memory SW only, no on-disk persistence. PLATFORM-FINDINGS §4.5 + PLATFORM-EXTENDED §4.2. |
| S7 | Security (site isolation/CSP/CORP/sandbox/permissions/mixed content) | 60 | Sandbox Linux enforced (12 negative probes), CSP 5 directives, mixed content, SRI, HSTS. Gaps: COOP/COEP/CORP 0, Permissions-Policy 0, CSP only 5/30+ directives, site isolation policy-only (≤8 renderer pool, no per-origin process), macOS/Windows sandbox Unsupported. NETWORK-SECURITY §9/§10/§13. |
| S8 | UI shell (tabs/history/downloads/settings/menus) | 80 | Tabs, history, downloads, find-in-page, zoom, session (4 MiB), favicons (64 KiB), error pages, context menus, reader mode, profile present (`crates/browser/src/{tabs,history,download,find,zoom,session,reader}.rs`). Gaps: no bookmark sync, no extensions, no password manager/autofill, no print-to-PDF dialog. PLATFORM-EXTENDED §4.3. |
| S9 | Accessibility | 60 | Internal a11y tree + AccessKit bridge, AT-SPI live verification, 9 tests (`crates/browser/src/a11y/*`). Gaps: no native AT-SPI integration beyond bridge, no DevTools a11y panel, widget state mapping partial (button Click not supported, `a11y_backend.rs:377`). PLATFORM-EXTENDED §4.4. |
| S10 | DevTools / WebDriver | 40 | Firefox-protocol subset (Runtime/DOM/CSS/Network/Performance), WebSocket server (`crates/browser/src/devtools/protocol.rs` 244 LOC); WebDriver BiDi subset (browsing context/input/script, 453 LOC). Gaps: no Console/Debugger/Profiler/Memory/Application domains, no CDP, no classic WebDriver, no cookies/storage/network interception. PLATFORM-EXTENDED §4.5/§4.6. |
| S11 | Compositor (frames/async scroll/input routing) | 20 | No separate compositor; render direct to framebuffer; no async scroll. ARCHITECTURE-FINDINGS §5. Render pipeline parallelizes style/layout/paint/raster via `ExecutionProfile` (`crates/render/src/pipeline/options.rs`) but not a compositor service. |
| S12 | Web APIs platform (DOM/Events/Fetch/Workers/Canvas/SVG/WebGL/WebGPU/WebAudio/WebRTC/Wasm) | 65 | Broad DOM/Events/Fetch/Workers/Canvas/SVG/WebGL (POINTS subset)/Wasm (MVP) present. Gaps: WebGL shaders/textures/depth 0, WebGPU 0, WebRTC 0, WebAudio 0, MSE/EME 0, ResizeObserver/PerformanceObserver/BroadcastChannel/MessageChannel/EventSource/IndexedDB/Cache API/global absent. JS-FINDINGS §5 + PLATFORM-EXTENDED. |
| S13 | Testing/conformance (WPT/Test262/CTS/fuzz/real sites) | 75 | HTML 7050/7050, tree 3904/3904, serializer 230/230, CSS Syntax 100/100 (allowlist 0); WPT 596/596 subset; Test262 13/13 smoke; 35 fuzz targets; real-site sweep 26 sites. Gaps: no upstream Test262 tree/harness, no differential fuzzing vs html5ever/cssparser in CI, no published fuzz crash triage, no top-100 real sites. PROGRESS.md + PERF-STABILITY §4.3. |
| S14 | Build/release/distribution (SBOM/signing/reproducibility) | 70 | SBOM (cargo-cyclonedx, `tools/check_sbom.py`), sha256 + keyless cosign bundles (`release.yml` verify job), 3 cross-compile targets. Gaps: no SLSA provenance, no reproducible-build verification, MSRV 1.91 declared not exercised (CI uses 1.99.1), no `cargo audit`/`cargo deny` in release, no Linux ARM/musl. PERF-STABILITY §5. |
| S15 | Documentation and governance | 95 | AGENTS.md, ARCHITECTURE.md, DAG check, progress model, ADRs, work packages, audit phases A–H. Gaps: megi-rune not in DAG (`architecture-deps.toml`), 2 oversized files, 6 crates >20 kLOC. ARCHITECTURE-FINDINGS. |

**Weighted overall (blocking bar S2+S3+S4+S5(core)+S6(basic)+S7(core)):** ~78 %. Full browser (incl. S1/S10/S11/S12 extended/S14): ~65 %.

## 2. Ladybird comparison table (AUDIT-PLAN §5 refined with measured %)

Refined from AUDIT-PLAN.md §5 "Comparativa detallada con Ladybird" with measured Megi % and current status at HEAD `411fbba1`.

| Capability | Ladybird | Megi (measured) | Brecha | Prioridad / Milestone |
|---|---|---|---|---|
| Procesos separados (UI/Hub/Renderer/Compositor/Network/Media/Audio/Video/ImageDecoder/DevTools/WebDriver) | Sí | No (single process + thread) — 25 % | Alta | M10/M11 |
| Site isolation por origen | Sí (proceso por sitio) | SiteKey policy, sin proceso separado — 60 % | Alta | M10 |
| Compositor separado + async scroll | Sí | No (render directo a framebuffer) — 20 % | Media | M9/M10 |
| ImageDecoder sandboxed | Sí | En proceso (decoders in-process) — 85 % | Media | M3/M5 |
| Audio/Video playback | Sí (MediaServer) | Parcial (WebM/VP8 keyframes, WAV, FLAC, Ogg timing; sin audio output) — 35 % | Alta | M6 |
| WebRTC | Sí | No — 0 % | Alta | M6/M10 |
| WebGL/WebGPU | Parcial | WebGL POINTS subset 25 %; WebGPU 0 % | Alta | M6 |
| Canvas 2D | Sí | Sí (bindings, WPT 2dcontext subset) — 90 % | Baja | — |
| SVG | Sí | Sí (raster + text + filtros + SMIL parcial) — 80 % | Baja | — |
| Storage (IndexedDB, Cache API, OPFS) | Sí | Parcial (cookies + Web Storage) — 60 % | Alta | M4/M10 |
| Accessibility (AT-SPI/NSAccessibility) | Sí | ADR-002 implementado, AccessKit bridge, AT-SPI live verified — 60 % | Media | M5/M11 |
| DevTools | Sí | Firefox-protocol subset (Runtime/DOM/CSS/Network/Performance) — 45 % | Media | M7 |
| WebDriver | Sí | BiDi subset (browsing context/input/script) — 35 % | Media | M7/M10 |
| HSTS / Certificate Transparency | Parcial | HSTS (RFC 6797 subset, in-process store) — 60 %; CT 0 % | Media | M3/M9 |
| CSP / COOP/COEP/CORP | Sí | CSP 5 directives; COOP/COEP/CORP 0 % — 40 % | Alta | M3 |
| Service Workers | Sí | Fase 1 en memoria (register/activate/fetch cache, offline demo) — 70 % | Alta | M10 |
| Web Workers | Sí (proceso propio) | Cooperativos deterministas — 60 % | Media | M6/M10 |
| WebAssembly | Sí (LibWasm) | Core 1.0 MVP intérprete — 40 % | Alta | M10 |
| Push notifications | Sí | No — 0 % | Baja | M10 |
| Geolocation / Sensors / Permissions | Sí | No/parcial (Permissions-Policy 0) — 10 % | Media | M10 |
| JIT en JS | Sí (LibJS) | No (Boa intérprete, ADR (a)) — 0 % | Media (perf) | M8/M9 |
| GPU rendering | Sí | No (CPU only, decisión de diseño) — 0 % | Baja (decisión) | — |
| Sandboxing (helpers por OS) | Sí | Landlock Linux enforced; macOS/Windows Unsupported — 40 % | Alta | M5 |
| ImageDecoder sandboxed | Sí | En proceso — 0 % (sandbox) | Media | M3/M5 |

## 3. Evidence index (phase docs)

- `docs/audit/ARCHITECTURE-FINDINGS.md` (DAG, vetos, crate/file sizes, Ladybird structural gap)
- `docs/audit/CORE-PLATFORM-FINDINGS.md` (HTML/CSS/Layout/Paint/Raster/Fonts/SVG %)
- `docs/audit/JS-FINDINGS.md` (Boa, modules, DOM, Web APIs, Test262, perf)
- `docs/audit/NETWORK-SECURITY-FINDINGS.md` (HTTP/TLS/cache/cookies/CORS/proxy/HSTS/site isolation/CSP/COOP/COEP/CORP/sandbox)
- `docs/audit/PLATFORM-FINDINGS.md` (Images/SVG/Fonts/Forms/Storage F1)
- `docs/audit/PLATFORM-EXTENDED-FINDINGS.md` (UI/a11y/DevTools/WebDriver/WebGL/Wasm/Media/Advanced storage/WebGPU/WebRTC)
- `docs/audit/PERFORMANCE-STABILITY-FINDINGS.md` (perf, memory, stability, release)
- `docs/AUDIT-PLAN.md` §1 (S1–S15 definition), §5 (Ladybird matrix)
- `PROGRESS.md` (milestone criteria)
- `docs/work-packages/depth-inventory.toml` (pending entries)
