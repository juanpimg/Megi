# Roadmap delta — audit findings vs milestones M0–M12 (Phase H)

> Audit deliverable. HEAD `411fbba1`. Maps gaps/findings to existing milestones and identifies which need new milestones. Cross-references: `PROGRESS.md`, `docs/work-packages/depth-inventory.toml`, `docs/AUDIT-PLAN.md`, phase docs.

## 1. Milestone status (from PROGRESS.md)

| Milestone | Objective | Criteria | % | Status |
|---|---|---|---:|---|
| M0 | Verdad y cimiento | 7/7 | 100 | Closed |
| M1 | Interactividad | 4/4 | 100 | Closed |
| M2 | Profundidad declarativa | 5/5 | 100 | Closed |
| M3 | Frontera de seguridad | 5/5 | 100 | Closed |
| M4 | Componentes y persistencia | 6/6 | 100 | Closed |
| M5 | Plataforma nativa | 5/6 | 83 | Open (1 pending: sandbox 3 OS) |
| M6 | Gráficos y media | 5/6 | 83 | Open (1 pending: AVIF/JPEG XL) |
| M7 | Herramientas de desarrollador | 5/5 | 100 | Closed |
| M8 | Motor ofensivo | 5/5 | 100 | Closed |
| M9 | Producción | 3/5 | 60 | Open (2 pending: 100/100 sites, external audit + bus factor) |
| M10 | Plataforma extendida | 0/5 | 0 | Open |
| M11 | Integración nativa | 0/3 | 0 | Open |
| M12 | Cobertura media/legal | 2/2 | 100 | Closed |

Overall: 8/13 closed, 52/64 criteria (81 %).

## 2. Depth-inventory pending entries (12)

From `docs/work-packages/depth-inventory.toml`:

| ID | Gap | Milestone |
|---|---|---|
| m5-01 | Sandbox enforced on Linux, macOS, Windows | M5 |
| m6-01 | AVIF/JPEG XL decoders | M6 |
| m9-01 | 100/100 sites PASS (currently 26 sites, 11/26) | M9 |
| m9-02 | External audit + bus factor > 1 | M9 |
| m10-01 | WebGPU on performance profile | M10 |
| m10-02 | WebXR with device adapters | M10 |
| m10-03 | WebRTC complete (signaling, STUN/TURN, media) | M10 |
| m10-04 | Extensions with permissions and sync E2E | M10 |
| m10-05 | Mobile published on Android and iOS | M10 |
| m11-01 | File pickers and credential managers per OS | M11 |
| m11-02 | Notifications and permissions per OS with enforced matrix | M11 |
| m11-03 | Deep links and native printing | M11 |

## 3. Finding → milestone mapping

### 3.1 Findings covered by existing milestones (no new milestone needed)

| Finding group | Source | Milestone | Notes |
|---|---|---|---|
| Sandbox 3 OS (m5-01) | PLATFORM-EXTENDED / NET-SEC | M5 | Landlock Linux done; macOS/Windows `Unsupported` (`crates/sandbox/src/lib.rs`). |
| AVIF/JPEG XL (m6-01) | PLATFORM-FINDINGS F1-IMG | M6 | Decoders absent; WebP/VP8/FLAC done. |
| 100/100 sites (m9-01) | PERF-STABILITY §4 | M9 | Corpus 26, 11/26 PASS; needs ≥50 expansion (RENDER-PARITY §6). |
| External audit + bus factor (m9-02) | — | M9 | Process/governance, not code. |
| WebGPU/WebXR/WebRTC/Extensions/Mobile (m10-*) | PLATFORM-EXTENDED F2 | M10 | Absent subsystems. |
| File pickers/credentials/notifications/deep links (m11-*) | PLATFORM-EXTENDED F2 | M11 | OS integration. |
| CSS correctness gaps (#2321–#2332) | CORE-PLATFORM §3 | M2 (depth) / M9 | Declarative depth; needed for render bar. |
| Layout edge cases (#2345–#2349) | CORE-PLATFORM §4 | M2 / M9 | Same. |
| Paint text metrics (#2361,#2365,#2369,#2370) | CORE-PLATFORM §5 | M2 / M9 | Same. |
| Image decode fidelity (JPEG chroma, VP8 loop, WebP ALPH) | CORE-PLATFORM §6 | M6 / M9 | Image fidelity for render bar. |
| SVG text/CSS (#2362–#2364,#2371) | CORE-PLATFORM §8 | M6 / M9 | Same. |
| JS DOM API gaps (#2333–#2344) | JS-FINDINGS §4 | M1 / M9 | Interactivity + render bar. |
| Test262 adoption | JS-FINDINGS §7 | M8 / M9 | Honest P/T; M8 (engine) + M9 (production). |
| COOP/COEP/CORP + Permissions-Policy | NETWORK-SECURITY §10 | M3 / M9 | Security frontier; M3 closed but these are new scope. |
| CSP completeness | NETWORK-SECURITY §10.1 | M3 / M9 | Same. |
| Site isolation (real process per origin) | NETWORK-SECURITY §9 | M10 | Structural. |
| Sandbox macOS/Windows | NETWORK-SECURITY §13 | M5 | Pending m5-01. |
| Memory diagnostics (about:memory) | PERF-STABILITY §3 | M9 | Production observability. |
| MSRV build + SLSA + reproducible builds | PERF-STABILITY §5 | M9 / M14? | Release hardening. |

### 3.2 Findings that need NEW milestones or new sub-milestones

The existing M0–M12 do not explicitly cover the following audit findings; recommend adding either new criteria to existing milestones or new milestones M13/M14.

1. **Render parity / real-site performance bar (M9 gap).** M9 has "100/100 sites PASS" but no pixel-diff threshold. Recommend M9 criterion: "≥50 sites with published % pixel diff vs Chromium ≤ 5 % median, 0 console errors" (RENDER-PARITY §5/§6). This is a refinement of m9-01, not a new milestone.

2. **JS Test262 conformance as a measured bar (M8/M9 gap).** M8 closed on JIT decision; Test262 only 13 smoke. Recommend a new M8 criterion or M9 criterion: "upstream tc39/test262 subset imported with honest P/T published, allowlist 0" (JS-FINDINGS §7). Currently no milestone tracks Test262 depth. **Suggest new sub-milestone M8.1 or M9 criterion.**

3. **Multi-process architecture (S1/S11).** No milestone explicitly requires separate compositor/network/media processes. M10 covers "platform extended" but not core process model. **Suggest new milestone M13 "Process architecture"** (or fold into M10 criteria) covering: separate compositor service, network service, sandboxed image decoder process, site isolation by process. This is the largest structural gap (ARCHITECTURE-FINDINGS §5, NETWORK-SECURITY §9).

4. **Memory safety diagnostics & long-session stability.** No milestone tracks `about:memory`, leak tests, Boa GC driving. M9 (production) is the closest. Recommend M9 criterion: "long-session leak test (N navigations) + memory estimate exposed." (PERF-STABILITY §3.)

5. **Release hardening (SLSA, reproducible builds, MSRV).** M9 covers distribution; release hardening (SLSA provenance, reproducible builds, MSRV build) is not an explicit criterion. Recommend M9 criterion or new M13 sub-criterion. (PERF-STABILITY §5.)

6. **Accessibility OS integration (M5/M11 gap).** M5 has "accesibilidad progresiva" but AT-SPI live verification landed; native AT-SPI/NSAccessibility bridge and DevTools a11y panel are not explicit criteria. M11 (integración nativa) is closest. Recommend M11 criterion. (PLATFORM-EXTENDED §4.4.)

7. **DevTools/WebDriver depth.** M7 closed with subset; no milestone requires Debugger/Profiler/CDP/classic WebDriver. M10 or a new milestone. (PLATFORM-EXTENDED §4.5/§4.6.)

8. **Media completeness (audio output, WebAudio, MSE, EME).** M6 covers graphics/media; audio/video landed (keyframes only) but system audio output, WebAudio, MSE, EME are not criteria. Recommend M6 criteria or M10. (PLATFORM-EXTENDED §4.1, M12 already documents EME legal limit.)

9. **Advanced storage (IndexedDB, OPFS, Cache API persistence).** M4 covers components/persistence; IndexedDB/OPFS absent. M10 closest. Recommend M10 criterion. (PLATFORM-EXTENDED §4.2.)

10. **WebGL/WebGPU/WebRTC/Wasm depth.** M6/M10 cover; no specific criteria for shaders/textures/depth (WebGL) or SIMD/threads (Wasm). Recommend M10 criteria. (PLATFORM-EXTENDED §4.7/§4.8/§4.9.)

## 4. Recommended new milestones (proposal)

Proposed additions (subject to owner approval; milestones are logical dependencies without dates per AGENTS §0):

- **M13 — Process architecture & real site isolation** (new): separate compositor service, network service (or at least sandboxed), site isolation by process, sandbox on 3 OSes with negative-matrix enforced. Covers S1, S7, S11 structural gaps. Entry: M9 render bar green.
- **M14 — Platform completeness (extended)** (refinement of M10/M11): DevTools Debugger/Profiler/CDP, classic WebDriver, native a11y bridges, file pickers/credentials/notifications, WebGPU, WebRTC signaling, advanced storage persistence. Could be folded into M10/M11 criteria instead of a new milestone.

Alternatively, avoid new milestones and add criteria to M9/M10/M11 as listed in §3.2. The audit recommends the latter (lower churn) but flags that M10/M11 are currently 0 % and very broad; splitting may be clearer.

## 5. Mapping summary (counts)

- Existing milestones with open criteria directly addressing audit findings: M5 (1), M6 (1), M9 (2), M10 (5), M11 (3) = 12 pending depth-inventory entries + audit findings.
- Audit findings not mapped to any milestone criterion: Test262 depth, process architecture, memory diagnostics, release hardening (SLSA/reproducible/MSRV), DevTools/WebDriver depth, media output, advanced storage, WebGL/WebGPU depth, a11y OS bridge. These are tracked here and in `BUG-BACKLOG.md` but not in `PROGRESS.md` milestones.
- New milestones proposed: M13 (process architecture), optionally M14 (platform completeness refinement). Decision required from owner.

## 6. Evidence index

- `PROGRESS.md` (milestone criteria and %)
- `docs/work-packages/depth-inventory.toml` (12 pending entries)
- `docs/AUDIT-PLAN.md` §5 (Ladybird matrix), §4 (phases)
- `docs/audit/ARCHITECTURE-FINDINGS.md`, `CORE-PLATFORM-FINDINGS.md`, `JS-FINDINGS.md`, `NETWORK-SECURITY-FINDINGS.md`, `PLATFORM-FINDINGS.md`, `PLATFORM-EXTENDED-FINDINGS.md`, `PERFORMANCE-STABILITY-FINDINGS.md`
- `docs/audit/RENDER-PARITY.md`, `docs/audit/GAP-MATRIX.md`
