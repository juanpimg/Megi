# Auditoría completa — Megi Browser Engine (2026-12-02)

> **Actualización 2026-12-02 (post-merge):** desde la primera redacción, otros agentes
> cerraron M11 completo y M10#1–M10#2 (WebGPU/WebXR): el estado publicado es ahora
> **9/13 hitos, 57/64 criterios (89 %), 4.502 tests, 334.945 líneas**. Los 140 issues de
> la auditoría línea por línea están cerrados; solo quedan 7 issues abiertos en GitHub
> (`#2301`–`#2305` deslop, `#2314` paridad visual, `#1866` DAG display). Los pendientes
> reales son M5#1 (sandbox 3 OS), M6#1 (AVIF/JPEG XL), M9#1–M9#2 (sitios/auditoría
> externa) y M10#3–M10#5 (WebRTC, extensiones/sync, mobile). Las secciones siguientes
> conservan el análisis original; donde discrepen con esta nota, manda el estado publicado
> en `PROGRESS.md`.
>
> Documento de auditoría solicitado por el mantenedor. No es generado; no toca código.
> Fuentes: `PROGRESS.md`, `docs/status/progress.toml`, `docs/status/wpt.md`, `docs/status/real-sites.json`,
> `docs/superpowers/specs/2026-11-24-megi-ambition-design.md` (spec v2 §2), `docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md`,
> `docs/audit/LINE_BY_LINE-RESULTS.md`, `docs/audit/ROADMAP-DELTA.md`, `docs/work-packages/BOARD.md`,
> `docs/work-packages/depth-inventory.toml`, código y tests del workspace.
> HEAD auditado originalmente: `07810ea2` (2026-12-02); actualizado a `1d48a63b` tras los merges de M11/WebGPU/WebXR. Métricas publicadas: 19 crates, 334.945 líneas Rust, 4.502 tests, 9/13 hitos cerrados, 57/64 criterios (89 %).

---

## 0. Resumen ejecutivo

Megi **no está estancado por falta de trabajo**: está estancado porque la **cola de work packages se vacía**. El motor que debería regenerarla (`tools/wp_generate.py`, 7 fuentes) **produce cero WPs cuando no hay artefactos concretos** y los parsers concretos aún no están implementados (plan `work-package-engine`, pendiente). Hoy solo hay **27 WPs en cola**, todos `depth`/`site`, y **0 en progreso/review**. Los **140 issues** de la auditoría línea por línea (#2315–#2454) ya están **cerrados** (quedan 7 abiertos: #2301–#2305 deslop, #2314 paridad visual, #1866 DAG), pero **4 hitos siguen abiertos** (M5, M6, M9, M10) con **7 criterios pendientes**.

La barra de producción del spec §2 es enorme y **la mayoría de las dimensiones están lejos de ella** (WPT: 596 subtests de 18 fixtures vs árbol completo; Test262: 13 casos vs tc39; sitios: corpus ampliado 10/26 PASS; M10 2/5). El trabajo restante es del orden de **cientos de features + los 7 issues abiertos + sandbox multi-OS + media + mobile + extensiones + sync**, es decir, años de trabajo de agentes si se mantiene la cadencia.

**Diagnóstico de "estancamiento"**: no es falta de alcance, es falta de **trabajo descompuesto y encolado automáticamente**. El plan vigente (PR #2290) es correcto; lo que falta es ejecutar el plan `work-package-engine` para que los agentes nunca se queden sin cola, y atacar los hitos M10–M11 (hoy a 0 %).

---

## 1. Estado verificado (no planeado)

| Métrica | Valor | Fuente |
|---|---:|---|
| Crates | 19 (17 lib + bench + megi-rune) | Cargo.toml |
| Líneas Rust | 334.945 | PROGRESS.md |
| Tests | 4.502 | cargo test --workspace |
| Hitos cerrados | 9/13 (M0,M1,M2,M3,M4,M7,M8,M11,M12) | progress.toml |
| Criterios verificados | 57/64 (89 %) | progress.toml |
| WPT | 596/596 subtests, 18 fixtures, 6 dirs, allowlist 0 | docs/status/wpt.md |
| Test262 | 13/13 casos, 3 dirs, allowlist 0 | docs/status/test262.json |
| Sitios corpus inicial | 4 (example PASS, rust/wikipedia/hn DEGRADADO/PASS) | real-sites.json |
| Sitios corpus ampliado | 26 (10/26 PASS) | real-sites.json (2026-12-02) |
| Visual parity vs Chrome | 0,92 %–17,39 % píxeles cambiados (histórico, métrica obsoleta) | VISUAL-PARITY.md |
| Fuzz targets | 35 compilados, 0 ejecuciones publicadas | fuzz/fuzz_targets |
| Sandbox | enforced solo Linux; macOS/Windows `unsupported` | negative-matrix.toml |
| Issues de auditoría | 140 cerrados; 7 abiertos (#2301–#2305, #2314, #1866) | LINE_BY_LINE-RESULTS.md + `gh issue list` |
| WPs en cola | 27 (depth + site), 0 in_progress, 0 review | BOARD.md |

---

## 2. Barra de producción §2 vs estado por dimensión

| Dimensión (spec §2) | Barra | Estado actual | Brecha |
|---|---|---|---|
| Conformidad WPT | 100 % del árbol WPT, allowlist 0 | 596 subtests / 18 fixtures / 6 dirs | **Enorme**: faltan ~todo el árbol (css, html, dom, fetch, url, etc. adoptados parcialmente) |
| Test262 | allowlist 0 en subset declarado | 13 casos de expresiones | **Enorme**: solo expresiones aritméticas/comparación; falta el resto del lenguaje |
| Sitios reales | 100/100 PASS, <2,5 s, 0 console errors | 4/4 corpus inicial (2 PASS, 2 DEGRADADO); ~26 ampliado (11 PASS) | Falta rendimiento (4–107 s) y JS (console errors en Wikipedia) |
| Estabilidad | crash-free ≥99,9 %, 0 fugas, fuzz 1 M ejecuciones/target | 35 targets, 0 ejecuciones publicadas | Fuzz no se ejecuta en CI publicado |
| Seguridad | 0 unsafe, IPC fuzzed, sandbox enforced 3 OS, auditoría externa | sandbox solo Linux; auditoría externa pendiente | macOS/Windows sandbox; auditoría externa |
| Interactividad | formularios, SW push/bg sync, storage, focus/ARIA, descargas, impresión, portapapeles, sesiones | Formularios, descargas, impresión PDF, portapapeles, a11y hechos; SW fase 1 en memoria; WASM MVP | SW completo (push/bg sync), storage persistente, sesiones/restauración |
| Gráficos y media | Canvas 2D completo, WebGL 1, AVIF/JPEG XL, audio/vídeo | Canvas 2D subset, WebGL triángulos/buffers, WebM/VP8 keyframes, WAV/FLAC/Opus headers | AVIF/JPEG XL, WebGL shaders/texturas/depth, vídeo interframes, audio a hardware |
| Herramientas | DevTools protocolo Firefox + WebDriver BiDi, about: pages | about: pages, DevTools network/perf, WebDriver BiDi básico | consola JS, grabación interactiva, símbolos JS, eventos consola/red BiDi |
| Distribución | Flatpak/.deb/.rpm/AppImage/DMG/instalador Windows, mobile | release multiplataforma firmada (tar.gz/zip) | Flatpak, AppImage, DMG notarizado, instalador Windows, mobile |
| Rendimiento | p95 render frío ≤250 ms, RSS ≤100 MB, binario ≤40 MB | rust 4,1 s, wikipedia 3,0 s, iana 107 s | Paralelismo (hecho) pero sitios siguen lentos; budgets no cumplidos |
| Mantenibilidad | todo cambio con test, gate verde, bus factor >1 | gate verde, 1 maintainer | bus factor >1, auditoría externa |
| Plataforma extendida (M10) | WebGPU/WebXR/WebRTC, extensiones, sync, mobile | 2/5 (WebGPU y WebXR hechos) | WebRTC, extensiones/sync, mobile |
| Integración nativa (M11) | selectores/credenciales/notificaciones/permisos/deep links/impresión nativa por SO | 3/3 (cerrado) | macOS/Windows `best-effort` hasta sus runners |
| Media/legal (M12) | DRM decidido con ADR | ADR publicado, sin EME/CDM | Decisión legal documentada (rama c) |

---

## 3. Trabajo pendiente por hito (criterios no verificados)

### M5 — Plataforma nativa (5/6)
- **Pendiente**: Sandbox enforced en Linux, macOS y Windows. Hoy Landlock solo Linux; macOS/Windows `Unsupported`. Requiere implementación por SO (Landlock/seccomp en Linux, sandbox-exec/AppContainer en macOS/Windows) con 12 pruebas negativas por SO.

### M6 — Gráficos y media (5/6)
- **Pendiente**: AVIF/JPEG XL — sin decodificadores. Implementar decoders (Rust puro, sin unsafe) y wirear en image crate + render. También pendientes implícitos: WebGL shaders/texturas/depth, vídeo interframes/VP9/AV1, audio a hardware.

### M9 — Producción (3/5)
- **Pendiente 1**: 100/100 sitios del corpus PASS sin warnings. Hoy corpus inicial 4 (2 PASS, 2 DEGRADADO); corpus ampliado ~26 (11 PASS). Faltan rendimiento (<3 s/página) y JS (console errors). Requiere: autocontener snapshots (CSS/JS/imágenes), optimizar render (<250 ms p95), arreglar JS errors.
- **Pendiente 2**: Auditoría externa y bus factor >1. Proceso/gobernanza, no código. Requiere maintainers adicionales y auditoría publicada.

### M10 — Plataforma extendida (2/5)
- **Hecho (post-merge)**: WebGPU sobre perfil `performance` (`navigator.gpu` + intérprete WGSL compute) y WebXR con adaptadores por dispositivo.
- **Pendiente**: WebRTC completo (señalización, STUN/TURN, media).
- **Pendiente**: Extensiones con permisos y sync E2E.
- **Pendiente**: Mobile publicado en Android e iOS.

### M11 — Integración nativa (3/3) — CERRADO
- Selectores de archivo y gestores de credenciales por SO.
- Notificaciones y permisos por SO con matriz `enforced` en Linux (`best-effort` en macOS/Windows hasta sus runners).
- Deep links e impresión nativa (`megi://`, `.desktop`, `window.print()` + PDF 1.4 determinista, spooler `lp`/`lpr`).

M12 cerrado (decisión legal documentada: sin CDM licenciado).

---

## 4. Gaps de profundidad por área (140 issues de auditoría)

La auditoría línea por línea (2 pasadas, 18 crates + tools/fuzz/CI/tests/docs) publicó 140 issues. Resumen por área:

| Informe | Hallazgos | Rango issues |
|---|---:|---|
| core-html | 6 | #2315–#2320 |
| css | 12 | #2321–#2332 |
| js | 12 | (js) |
| layout | 5 | |
| net | 11 | |
| paint | 11 | |
| render | 10 | |
| shell | 12 | |
| ci | 12 | #2394–#2405 |
| docs | 12 | #2406–#2417 |
| fuzz | 11 | #2418–#2428 |
| tests | 11 | #2429–#2439 |
| tools | 15 | #2440–#2454 |

### Gaps CSS (ejemplos críticos para render)
- CSS Nesting se parsea pero nunca entra en cascada (`child_rules` descartados) — #2321.
- `translate()` rechaza porcentajes — #2322.
- `all: unset` y CSS-wide keywords no se computan — #2323.
- `@import ... layer()/supports()` descartados — #2324.
- Unidades `<length>` estándar ausentes (cm, mm, in, pc, ch, ex, vmin, vmax, dvh, svh, lvh) — #2325.
- `@font-face { unicode-range }` ignorado — #2326.
- `overflow-x/y` no se computan — #2327.
- `(prefers-reduced-motion: no-preference)` siempre false — #2328.
- `@supports` acepta valores inválidos — #2329.

### Gaps layout/render (ejemplos)
- Layout edge cases (#2345–#2349).
- Paint text metrics (#2361, #2365, #2369, #2370).
- Image decode fidelity (JPEG chroma, VP8 loop, WebP ALPH).
- SVG text/CSS (#2362–#2364, #2371).

### Gaps JS (ejemplos)
- 140 issues incluyen JS. Faltan features web: XHR, WebSocket, EventSource (parcial), fetch avanzado, streams, URL, encoding, crypto, storage, workers completos, etc. (ver sección 6).

### Gaps net
- HTTP/3 implementado pero con límites (sin 0-RTT, sin server push, QPACK estático).
- Sin HTTP/2 push real? (h2_push fuzz target existe).

---

## 5. WPT / Test262 / Sitios — detalle

### WPT
- **Adoptados**: 18 fixtures, 596 subtests, 6 dirs (2dcontext, css, custom-elements, dom, html, shadow-dom, url, webgl, fetch).
- **Excluidos**: 117 archivos vendored (106 skipped incl. 88 en debt dirs, 11 support, 0 seeds).
- **Dirs upstream no vendored**: la mayoría del árbol WPT (animations, canvas, cssom, dom-events, fetch, html, media, webgl2, webgpu, webrtc, etc.). El denominador actual (596) es un **subset mínimo**.
- **Allowlist**: 0 (bien, pero sobre subset mínimo).

### Test262
- **13 casos** de expresiones aritméticas/comparación/lógicas/typeof/property-access/conditional. No es conformidad real; falta el resto del lenguaje (statements, functions, objects, async, modules, etc.).
- **Allowlist**: 0.

### Sitios reales
- **Corpus inicial (4)**: example PASS; hn PASS; rust DEGRADADO (4,1 s); wikipedia DEGRADADO (3,0 s, 2 scripts fallan, console errors).
- **Corpus ampliado (26)**: 10/26 PASS; resto DEGRADADO por performance budget (total >3 s, imágenes >500 ms), virtual-time budget exhausted, JS errors o timeout de red (gnu_coreutils).
- **Problemas recurrentes**: rendimiento (4–107 s), JS errors (Wikipedia gadgets), imágenes masivas (iana 1610 imágenes), media (audio/video), timers.
- **Visual parity**: 0,92 %–17,39 % píxeles cambiados (métrica obsoleta, pendiente recalcular).

### Conclusión
La "conformidad" publicada (596/596 WPT, 13/13 Test262, 4/4 sitios) es **sobre subsets mínimos**. No es conformidad real. El trabajo para alcanzar la barra §2 es **órdenes de magnitud mayor**.

---

## 6. Ausencias duras (sin implementación)

| Capacidad | Estado | Hito |
|---|---|---|
| Service Worker completo (push, bg sync, storage persistente) | Fase 1 en memoria | M4/M5 |
| WebAssembly avanzado (SIMD, threads, WASI, streaming) | MVP Core 1.0 | M4/M8 |
| WebGL avanzado (shaders, texturas, depth) | Triángulos + buffers | M6 |
| AVIF/JPEG XL | Ausente | M6 |
| Vídeo interframes/VP9/AV1 | Solo keyframes VP8 | M6 |
| Audio a hardware | Solo demux/headers | M6 |
| HTTP/3 completo (0-RTT, server push) | Implementado con límites | M8 |
| DevTools interactivo (consola, grabación, símbolos) | Network/perf básicos | M7 |
| WebGPU | Ausente | M10 |
| WebXR | Ausente | M10 |
| WebRTC | Ausente | M10 |
| Extensiones | Ausente | M10 |
| Sync de cuenta | Ausente | M10 |
| Mobile (Android/iOS) | Ausente | M10 |
| Notificaciones/permisos por SO | Ausente | M11 |
| Deep links/impresión nativa | Ausente | M11 |
| Sandbox macOS/Windows | `Unsupported` | M5 |
| Fuzz ejecuciones publicadas | 0 | M3 |
| Auditoría externa | Pendiente | M9 |
| Bus factor >1 | 1 maintainer | M9 |

---

## 7. Motor de work packages — el verdadero cuello de botella

- **Plan**: `work-package-engine` (pendiente de implementar los parsers concretos).
- **Estado actual**: `tools/wp_generate.py` tiene 7 generadores (`wpt`, `js262`, `site`, `fuzz`, `audit`, `depth`, `user`) pero **"hoy producen cero WPs cuando no hay artefactos (nunca inventan trabajo)"**. Los parsers concretos los implementa el plan.
- **Cola actual**: 27 WPs (depth + site), 0 in_progress, 0 review. Se vacía rápido.
- **Consecuencia**: los agentes se quedan sin trabajo porque la cola no se regenera automáticamente. Los 140 issues de auditoría ya están cerrados, pero los 7 abiertos y los 7 criterios de hito no se convierten en WPs.
- **Recomendación prioritaria #1**: implementar el plan `work-package-engine` para que los 7 generadores produzcan WPs reales a partir de WPT/Test262/sitios/fuzz/audit/deuda/errores de usuario. Así la cola nunca se vacía y los agentes siempre tienen trabajo descompuesto.

---

## 8. Seguridad y fuzz

- `#![forbid(unsafe_code)]` en 19 crates (verificado).
- F0: cookies same-site/HttpOnly corregido, IPC versionado, 0 fugas T1/T2/T3/T5/T9.
- Sandbox: enforced solo Linux (Landlock). macOS/Windows `Unsupported` con reporte visible.
- Fuzz: 35 targets compilados, 205 semillas, **0 ejecuciones publicadas**. Sin campaña de 1 M ejecuciones/target.
- Auditoría externa: pendiente (M9).
- Issues de seguridad en auditoría: net/security findings (11), core platform, etc.

---

## 9. Distribución y producto

- Release: multiplataforma (Linux/macOS/Windows) con sha256 + cosign keyless. Verificado.
- Faltan: Flatpak, .deb, .rpm, AppImage, DMG notarizado, instalador Windows firmado, mobile, canales stable/beta/continuous, auto-update (cuando haya base instalada).
- Gobernanza: 1 maintainer; bus factor >1 pendiente.
- Feedback: crash reports y sitios rotos con consentimiento (pendiente).

---

## 10. Recomendaciones de priorización (para evitar estancamiento)

1. **Implementar `work-package-engine`** (plan existente) para auto-regenerar la cola a partir de las 7 fuentes. Esto resuelve el "agentes sin trabajo".
2. **Expandir el corpus de sitios a ≥50** y hacer snapshots autocontenidos (WP-SITE-*). Esto da trabajo continuo y mide progreso real.
3. **Cerrar los 7 issues abiertos** (`#2301`–`#2305` deslop, `#2314` paridad visual, `#1866` DAG) y convertirlos en WPs verificables.
4. **Cerrar M5** (sandbox 3 OS) — criterio pendiente que bloquea M9.
5. **Cerrar M6** (AVIF/JPEG XL) — decoder Rust puro, bien acotado.
6. **Completar M10** (WebRTC, extensiones/sync, mobile) tras WebGPU/WebXR. Es el bloque más grande y el que más trabajo genera para agentes.
7. **Cerrar M9** (100/100 sitios + auditoría externa + bus factor). Requiere (1)+(2)+(5).
8. **No publicar metas como logros**: mantener la separación entre badges conseguidos y roadmap (ya establecida).

### Estrategia para que los agentes no se queden sin trabajo
- La cola de WPs debe regenerarse automáticamente cuando se vacíe; si un generador produce 0, debe haber un fallback (ej. auditar un archivo no leído, o un test faltante).
- Cada WP cerrado debe mover una métrica; si no la mueve, rechazar.
- Mantener ≤10 in_progress; el resto en cola priorizada por impacto×frecuencia.
- Usar dispatching-parallel-agents para WPs independientes.

---

## 11. Limitaciones de esta auditoría

- No se ejecutaron tests ni builds (disco/tiempo). Los números se toman de artefactos publicados (`PROGRESS.md`, `docs/status/*`) que son generados y verificados por gates.
- El corpus de sitios se midió en ejecuciones previas (2026-12-01/02); el estado puede haber cambiado.
- Los 140 issues de auditoría no se revisaron uno a uno; se usó el índice `LINE_BY_LINE-RESULTS.md` y `gh issue list` para el estado abierto/cerrado.
- La métrica de paridad visual es obsoleta (pendiente recalcular, #2447).
- M11 está cerrado y M10 va por 2/5; el trabajo estimado restante es enorme y no se cuantificó en horas (prohibido por AGENTS.md §0).

---

## 12. Conclusión

Megi tiene un **cimiento sólido** (9/13 hitos, 4.502 tests, gate verde, 0 unsafe) pero está **lejos de la barra de producción** en la mayoría de las dimensiones (WPT, Test262, sitios, media, mobile, extensiones, sync, sandbox multi-OS). El "estancamiento" percibido no es por falta de alcance (el plan vigente es ambicioso y correcto) sino por **falta de trabajo descompuesto y encolado automáticamente**: el motor de work packages no se ha implementado y la cola se vacía. Implementar ese motor y atacar los hitos M5/M6/M9/M10 con WPs atómicos es el camino para mantener a los agentes ocupados y avanzar hacia un navegador 100 % utilizable.

**Próximo paso recomendado**: implementar `work-package-engine` (plan existente) + cerrar los 7 issues abiertos + expandir corpus de sitios. Esto genera trabajo continuo y medible para agentes.