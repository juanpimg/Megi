# Plan de Auditoría Megi — "Navegador completo, real y funcional"

> **Solo plan.** Este documento no modifica código ni artefactos generados. Define cómo auditar Megi línea por línea para medir su distancia a un navegador completo, real y funcional, comparándolo con motores open source de referencia (Ladybird, Servo, Firefox/Gecko, Chromium/Blink) y detectando huecos funcionales, fallos y bugs.
>
> Autor: agente lead · Fecha: 2026-12-01 · Repo: `/home/jp/Megi` (branch `main`, HEAD `99ad0a5c`).

---

## 0. Resumen ejecutivo

Megi es un motor web en Rust (19 crates, ~317 kLOC) con conformidad HTML5 verificada (4 suites, allowlist 0), 4.209 tests y hitos M0–M12 al 81 %. Sin embargo, "conformidad de parser" y "navegador completo" no son lo mismo. La auditoría debe responder, con evidencia por línea de código, a cuatro preguntas:

1. **¿Qué falta?** — capacidades de un navegador real ausentes o solo parciales (proceso de compositor separado, site isolation real, Web platform APIs, codecs, DevTools, a11y, etc.).
2. **¿Qué falla?** — comportamiento incorrecto frente a specs o frente a navegadores de referencia, incluso en suites que pasan.
3. **¿Qué bugs hay?** — defectos latentes detectables por fuzzing, property tests, sanitizers, análisis estático y revisión manual.
4. **¿Qué tan lejos estamos?** — métrica cuantitativa de distancia a "navegador completo" (no estimación de fase).

La auditoría se organiza en **8 fases** (A–H), cada una con entregables verificables, y se ejecuta sobre el código real, no sobre documentación. Ningún número se acepta sin comando de verificación.

**Barra de éxito (fijada por el usuario, 2026-12-01)**: Megi debe renderizar webs como cualquier navegador real. Los oráculos (Chromium/Firefox/Ladybird) se usan solo en tests diferenciales, nunca en producción.

---

## 1. Definición de "navegador completo, real y funcional"

Se toma como referencia la arquitectura documentada de Ladybird (multi-proceso) y las barras de Chromium/Firefox, adaptadas a las restricciones de Megi (Rust, `#![forbid(unsafe_code)]`, sin dependencias de parseo/layout/paint). Un navegador completo requiere, como mínimo, los siguientes subsistemas end-to-end:

| # | Subsistema | Ladybird (referencia) | Estado Megi actual (según docs/código) |
|---|---|---|---|
| S1 | Multi-proceso + IPC | UI, Hub, WebContent, RequestServer, Compositor, MediaServer, AudioServer, VideoDecoderServer, ImageDecoder (sandboxed), WebDriver, DevTools | Single-process; render en hilo de trabajo cancelable; sandbox Landlock solo en Linux |
| S2 | Render pipeline HTML/CSS/layout/paint | LibWeb + LibGfx display lists | Crates core/html/css/layout/paint/raster/render — maduro |
| S3 | JavaScript engine | LibJS (propio) | Boa 0.22 integrado; bindings DOM amplios |
| S4 | Networking (Fetch, HTTP/1.x/2, TLS, cache, cookies, CORS, proxy, HSTS, etc.) | RequestServer por sitio | net crate amplio (h1/h2, TLS, cache, cookies, proxy, Range, PSL) |
| S5 | Media (imagen, audio, video, WebRTC) | MediaServer + decoders sandboxed | Imagen (PNG/JPEG/GIF/WebP/AVIF) maduro; audio/video/WebRTC no |
| S6 | Storage (cookies, localStorage, IndexedDB, cache storage, OPFS) | Hub | cookies + Web Storage; resto no |
| S7 | Security (site isolation, CSP, CORP/COEP, sandbox, permissions, mixed content) | Site isolation; sandbox helpers | Sandbox crate básico; CSP/CORP/COEP/permissions parcial o ausente |
| S8 | UI shell (ventanas, pestañas, historial, descargas, settings, menús) | Qt frontend | browser crate con X11/Wayland, tabs, historial, descargas |
| S9 | Accessibility | Árbol a11y serializado + adaptadores AT-SPI/NSAccessibility | ADR-002, feature `a11y` (estado por verificar) |
| S10 | DevTools / WebDriver | DevTools + WebDriver service | No evidente en el workspace |
| S11 | Compositor (frames, scrolling async, input routing) | Compositor service separado | No separado; render directo a framebuffer |
| S12 | Web APIs platform (DOM, Events, Fetch, Workers, Canvas, SVG, WebGL, WebGPU, WebAudio, WebRTC, etc.) | Amplio | Subconjunto grande pero incompleto |
| S13 | Testing/conformance (WPT, Test262, CTS, fuzz, real sites) | test-web, WPT | html5lib + WPT CSS + Test262 + fuzz + real sites |
| S14 | Build/release/distribution (SBOM, firma, reproducibilidad) | CI | Workflows + cosign (según docs) |
| S15 | Documentación y gobernanza | — | Muy desarrollada (AGENTS, ARCHITECTURE, progress) |

La auditoría debe cuantificar, por subsistema, el porcentaje de "completitud funcional" frente a Ladybird/Chromium, **no** frente a las fases internas de Megi.

---

## 2. Principios de la auditoría

1. **Código manda sobre docs.** Toda afirmación se verifica contra el código y sus tests. Los docs históricos se tratan como hipótesis.
2. **Línea por línea donde importa.** Los crates core/html/css/layout/paint/render/js/net/browser se leen archivo por archivo; los módulos > 500 LOC se dividen en submódulos antes de auditar (regla AGENTS §4).
3. **Evidencia reproducible.** Cada hallazgo cita `ruta:linea`, comando y salida. Sin salida, no hay hallazgo.
4. **Diferencial, no absoluto.** Se compara comportamiento con specs (WHATWG/W3C/RFC) y con Ladybird/Chromium cuando la spec es ambigua.
5. **No se arregla durante la auditoría.** Esta fase solo produce hallazgos y un backlog priorizado. Las correcciones son WPs posteriores.
6. **Sin cambios de código en esta fase.** Solo se permiten documentos nuevos bajo `docs/audit/`.

---

## 3. Metodología línea por línea

### 3.1 Inventario mecánico (automatizable)

Para cada crate, generar automáticamente:

- Lista de archivos `.rs` con LOC, módulos públicos, `pub fn`/`pub struct`/`pub trait`/`pub enum`.
- Grafo de dependencias internas (ya validado por `check_arch.py`).
- Uso de `unsafe` (debe ser 0 en lib crates), `unwrap`/`expect`, `as` casts, `todo!`/`unimplemented!`, `panic!`, `println!`/`dbg!`.
- Cobertura de tests: `cargo llvm-cov` por crate (si disco lo permite) o al menos `--list`.
- Fuzz targets que cubren el crate.

Comandos base:
```
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
python3 tools/check_arch.py
python3 tools/check_no_compile_gates.py
deslop-please --allow .deslop-please.allow
```

### 3.2 Revisión manual por archivo

Para cada archivo `.rs`:

1. Leer completo (≤ 500 LOC; si excede, dividir primero).
2. Identificar el contrato público y sus invariantes.
3. Verificar citas de spec (`// WHATWG ...`, `// RFC ...`). Ausencia de cita en lógica de spec = hallazgo.
4. Verificar manejo de errores: sin `unwrap`/`expect` en paths fallibles; errores tipados.
5. Verificar límites anti-DoS (caps documentados en AGENTS/ARCHITECTURE).
6. Verificar determinismo (sin `HashMap` iteration observable, sin tiempo real en tests).
7. Verificar tests: ¿hay test que falle si se rompe la lógica? ¿golden byte-idéntico?
8. Anotar en el ledger de auditoría (`docs/audit/LEDGER.tsv`).

### 3.3 Comparación diferencial con navegadores de referencia

Para cada capacidad Web Platform:

- Ejecutar el mismo input en Megi (`--screenshot`/`--headless`) y en Ladybird/Chromium/Firefox.
- Comparar PNG (pixel diff) y DOM serializado.
- Registrar divergencias.

Para JS: usar Test262 (ya integrado parcialmente) + casos manuales.

Para networking: usar `curl`/`h2spec`/`h1spec` y servidores de prueba.

### 3.4 Bug hunting intensivo

- **Fuzzing**: ampliar los 14 targets existentes; añadir targets para browser IPC, storage, media, CSS computed values, layout invariants. Ejecutar con ASan/UBSan en CI nocturna.
- **Property tests**: invariantes del DOM (arena, generaciones, ciclos), CSS specificity, layout (no NaN, no overflow negativo), paint (display list estable).
- **Sanitizers**: `cargo test` con `RUSTFLAGS="-Zsanitizer=address"` (nightly) sobre crates core/html/css/layout.
- **Mutation testing**: `cargo mutants` sobre módulos críticos (parser HTML, CSS cascade, layout BFC).
- **Static analysis**: `clippy` (ya), `cargo audit`, `cargo deny`, `cargo machete`, `cargo udeps`, `typos`.
- **Differential fuzzing**: comparar output de Megi vs. una implementación de referencia (e.g. `html5ever` solo como oráculo de test, nunca en producción) en fuzz harness.
- **Real-site sweep**: ejecutar `tools/real_site_check.py` sobre el top 100 y catalogar console_errors, crashes, renders rotos.

---

## 4. Fases de la auditoría

### Fase A — Inventario y línea base (1-2 días)

**Objetivo**: saber exactamente qué hay.

Entregables:
- `docs/audit/INVENTORY.md`: árbol de crates/módulos con LOC, pub items, tests, fuzz coverage.
- `docs/audit/BASELINE.md`: resultados de todos los gates (exit codes) en HEAD actual.
- `docs/audit/LEDGER.tsv`: plantilla de hallazgos (id, crate, file:line, categoría, severidad, descripción, evidencia, estado).

Comandos: `cargo test --workspace -- --list`, `python3 tools/check_arch.py`, `python3 tools/check_no_compile_gates.py`, `python3 tools/audit_coverage.py --check --strict`.

### Fase B — Arquitectura y dependencias (2-3 días)

**Objetivo**: verificar el DAG, los vetos absolutos y la política de dependencias.

Checklist:
- `#![forbid(unsafe_code)]` en los 18 crates lib (verificado por script).
- Cero `Rc`/`RefCell`/`Weak` salvo excepción documentada (ContextHost).
- Cero lifetimes públicos cross-crate.
- Cero deps prohibidas (html5ever, cssparser, taffy, etc.) — `cargo deny` + grep.
- Tamaño de archivos ≤ 500 LOC; crates ≤ 20 kLOC.
- Edges nuevos del DAG justificados.
- Comparar con Ladybird: Megi es single-process; documentar la brecha y si M10/M11 la cierran.

Entregable: `docs/audit/ARCHITECTURE-FINDINGS.md`.

### Fase C — Núcleo Web Platform: HTML/CSS/Layout/Paint (5-7 días)

**Objetivo**: auditar los crates más maduros línea por línea.

Sub-áreas:
- **core (arena DOM)**: invariantes de generaciones, free list, remoción de subtrees, detección de ciclos, `estimate_bytes`, `clone_node` de template. Comparar con Ladybird TreeNode (lista doblemente enlazada) y Blitz SlotMap.
- **html**: tokenizer 84 estados (7050/7050), tree builder 21 modos (3904/3904), serializer (230/230), Adoption Agency, foster parenting, `innerHTML`/`outerHTML`, `document.write`, scripting hooks, límites anti-DoS. Fuzz con inputs malformados; diferencial vs html5ever (solo oráculo de test).
- **css**: tokenización, selectores L4, especificidad, cascada, `@layer`, `@container`, `@media`, custom properties, `calc()`, gradientes, grid/flex values. Comparar con Ladybird CSS engine y `cssparser`/`selectors` (oráculos).
- **layout**: BFC/IFC, flex, grid, tables, positioned, sticky, margin collapsing, text breaking, font metrics. Invariantes: no NaN, no tamaños negativos, determinismo. Comparar con Ladybird layout (formatting contexts).
- **paint/display**: display list, stacking contexts, clipping, overflow, effects (filter, backdrop-filter, blend), hit-testing. Golden PNG byte-idéntico.
- **raster**: PNG encode/decode, filtros, caps.

Entregable: `docs/audit/CORE-PLATFORM-FINDINGS.md` con tabla de divergencias por spec section.

### Fase D — JavaScript y Web APIs (4-6 días)

**Objetivo**: medir cobertura Test262 y corrección de bindings.

Sub-áreas:
- Boa integration, realms, module loading (ESM, import maps, dynamic import, TLA).
- DOM bindings: Node/Element/Document, attributes, traversal, manipulation, events (capture/bubble, once/passive), timers, microtasks.
- Web APIs: Fetch, URL/URLSearchParams, Storage, History/Location, MutationObserver, Workers, Canvas, SVG, matchMedia, rAF, geometry, atob/btoa, structuredClone.
- Seguridad: budgets anti-DoS, no acceso a fs/red sin provider.
- Comparar con Ladybird LibJS (bytecode JIT — Megi no tiene JIT; documentar brecha de perf).

Entregables: Test262 report actualizado, `docs/audit/JS-FINDINGS.md`.

### Fase E — Red, seguridad y aislamiento (3-4 días)

**Objetivo**: auditar net crate y modelo de seguridad frente a un navegador real.

Sub-áreas:
- HTTP/1.1 y /2: framing, flow control, HPACK, PUSH_PROMISE, trailers, 100-continue, keep-alive, pooling.
- TLS: rustls config, cert validation, ALPN, h2c.
- Cache RFC 9111, cookies RFC 6265 (SameSite, PSL), CORS, Referrer-Policy, Range.
- Proxy (HTTP/HTTPS/SOCKS5/PAC opt-in), HSTS (¿existe?).
- Site isolation: Megi no tiene procesos separados por origen. Documentar gap vs Ladybird/Chromium.
- CSP, COOP/COEP/CORP, mixed content, permissions API.
- Sandbox: Landlock real (Linux), macOS/Windows `Unsupported`. Verificar 12 pruebas negativas.

Entregable: `docs/audit/NETWORK-SECURITY-FINDINGS.md`.

### Fase F — Media, storage, UI y plataforma (3-4 días)

**Objetivo**: auditar lo que convierte el motor en navegador usable, dividido en crítico (F1) e informativo (F2) según la barra de éxito.

Sub-áreas críticas (F1, bloquean la barra de renderizado):
- **Imagen**: PNG/JPEG/GIF/WebP/AVIF decoders, EXIF, scaled decode, caps. Fuzz. Comparar con Ladybird ImageDecoder (sandboxed).
- **SVG**: rasterizador, text, filtros, animación. Golden byte-idéntico.
- **Fuentes**: shaping, fallback, web fonts WOFF2, métricas.
- **Formularios**: focus, edición, submit, validación.
- **Storage básico**: cookies, localStorage/sessionStorage.

Sub-áreas informativas (F2, no bloquean la barra mínima):
- **Audio/video**: ¿existe? Probablemente no. Documentar gap (M6).
- **Storage avanzado**: IndexedDB, Cache API, OPFS. Documentar gaps.
- **UI shell**: tabs, historial, descargas, find-in-page, zoom, sesión persistente, chrome fast path, menú contextual, favicons, error pages. UX vs Ladybird Qt.
- **Accessibility**: ADR-002, tree serialization, AT-SPI/NSAccessibility. Verificar implementación real.
- **DevTools/WebDriver**: ¿existe? Documentar gap.
- **WebGL/WebGPU/WebRTC/Wasm**: documentar gaps (M10).

Entregable: `docs/audit/PLATFORM-FINDINGS.md` (F1 crítico) + `docs/audit/PLATFORM-EXTENDED-FINDINGS.md` (F2 informativo).

### Fase G — Performance, estabilidad y release (2-3 días)

**Objetivo**: verificar claims de rendimiento y robustez.

Sub-áreas:
- Benchmarks reproducibles (docs/PERFORMANCE.md), A/B documentados. Re-ejecutar y verificar.
- Memory: arena DOM estimate_bytes, leaks en sesiones largas, GC de JS (Boa).
- Estabilidad: real-site sweep (top 100), crashes, hangs, console_errors.
- Release: SBOM, firma cosign, reproducibilidad, MSRV, cross-compile.
- Comparar perf con Ladybird (si posible).

Entregable: `docs/audit/PERFORMANCE-STABILITY-FINDINGS.md`.

### Fase H — Síntesis y plan de acción (1-2 días)

**Objetivo**: convertir hallazgos en backlog priorizado.

Entregables:
- `docs/audit/FINDINGS.md` (regenerado por el motor de auditoría, no a mano) con todos los hallazgos.
- `docs/audit/RENDER-PARITY.md`: comparación pixel a pixel y funcional contra Chromium/Firefox sobre corpus de ≥ 50 sitios reales.
- `docs/audit/GAP-MATRIX.md`: matriz de subsistemas vs Ladybird/Chromium con % de completitud y brechas.
- `docs/audit/ROADMAP-DELTA.md`: qué hitos M0–M12 cubren los gaps y cuáles requieren hitos nuevos.
- `docs/audit/BUG-BACKLOG.md`: bugs priorizados por severidad (P0 crash/security, P1 incorrectness, P2 perf, P3 cosmetic).
- Actualización de `docs/work-packages` (generada) con WPs de auditoría.

---

## 5. Comparativa detallada con Ladybird (matriz de gaps)

| Capacidad | Ladybird | Megi | Brecha | Prioridad |
|---|---|---|---|---|
| Procesos separados (UI/Hub/Renderer/Compositor/Network) | Sí | No (single process + thread) | Alta | M10/M11 |
| Site isolation por origen | Sí | Política de SiteKey, sin proceso separado | Alta | M10 |
| Compositor separado + async scroll | Sí | No | Media | M9/M10 |
| ImageDecoder sandboxed | Sí | Decoders en proceso | Media | M3/M5 |
| Audio/Video playback | Sí (MediaServer) | No | Alta | M6 |
| WebRTC | Sí | No | Alta | M6/M10 |
| WebGL/WebGPU | Parcial | No | Alta | M6 |
| Canvas 2D | Sí | Sí (bindings) | Baja | — |
| SVG | Sí | Sí (amplio) | Baja | — |
| Storage (IndexedDB, Cache API, OPFS) | Sí | Parcial (cookies + Web Storage) | Alta | M4/M10 |
| Accessibility (AT-SPI/NSAccessibility) | Sí | ADR-002, por verificar | Media | M5/M11 |
| DevTools | Sí | No evidente | Media | M7 |
| WebDriver | Sí | No evidente | Media | M7/M10 |
| HSTS / Certificate Transparency | Parcial | Por verificar | Media | M3/M9 |
| CSP / COOP/COEP/CORP | Sí | Por verificar | Alta | M3 |
| Service Workers | Sí | No | Alta | M10 |
| Web Workers | Sí (proceso propio) | Cooperativos deterministas | Media | M6/M10 |
| WebAssembly | Sí (LibWasm) | No | Alta | M10 |
| Push notifications | Sí | No | Baja | M10 |
| Geolocation / Sensors / Permissions | Sí | No/parcial | Media | M10 |
| JIT en JS | Sí (LibJS) | No (Boa intérprete) | Media (perf) | M8/M9 |
| GPU rendering | Sí | No (CPU) | Baja (decisión de diseño) | — |

Esta matriz se refina en la Fase H con porcentajes medidos.

---

## 6. Bug hunting: plan específico

### 6.1 Fuzzing (ampliación)

Targets actuales (14): html_parse, css_parse, selectors, net_url, render_pipeline, js_eval, image_decode, exif_parse, hpack_decode, +6 más. Plan:
- Añadir targets: `dom_mutations`, `css_computed`, `layout_invariants`, `paint_display_list`, `js_dom_bindings`, `storage_parsing`, `media_sniffing`, `ipc_messages` (cuando exista IPC).
- Corpus: generar a partir de WPT + real sites + mutaciones.
- Ejecutar 24 h/semana en CI nocturna con ASan; triaje de crashes con `fuzz/artifacts`.

### 6.2 Property-based testing

- `proptest` sobre invariantes de arena DOM (generaciones, remoción, ciclos).
- CSS specificity: orden total, transitividad.
- Layout: no NaN/Inf, anchos no negativos, determinismo (mismo input → mismo output byte a byte).
- Paint: display list estable bajo reorden de nodos equivalentes.

### 6.3 Sanitizers

- ASan/UBSan sobre `core`, `html`, `css`, `layout` (nightly, en CI semanal).
- Miri sobre `core` (arena) si es viable.

### 6.4 Mutation testing

- `cargo mutants` sobre `html` (tokenizer/tree builder), `css` (cascade), `layout` (BFC).
- Objetivo: ≥ 80 % de mutantes detectados por tests.

### 6.5 Differential testing

- Oráculos: `html5ever` (solo en tests), `cssparser`+`selectors` (solo tests), Chromium headless (para renders).
- Comparar serialización DOM, computed styles, layout boxes, PNG.

### 6.6 Real-site sweep

- Top 100 sitios (ampliar desde los 4 actuales).
- Métricas: crash, hang (>30s), console_errors, render roto (manual sampling), memoria.
- Reportar en `docs/status/real-sites.json`.

---

## 7. Entregables y estructura de archivos

```
docs/audit/
├── INVENTORY.md
├── BASELINE.md
├── LEDGER.tsv
├── ARCHITECTURE-FINDINGS.md
├── CORE-PLATFORM-FINDINGS.md
├── JS-FINDINGS.md
├── NETWORK-SECURITY-FINDINGS.md
├── PLATFORM-FINDINGS.md
├── PERFORMANCE-STABILITY-FINDINGS.md
├── FINDINGS.md            (generado por tools/audit_coverage.py)
├── RENDER-PARITY.md
├── GAP-MATRIX.md
├── ROADMAP-DELTA.md
└── BUG-BACKLOG.md
```

Ninguno de estos archivos es "generado" por el motor actual excepto `FINDINGS.md`/`coverage.tsv`; los demás son documentos de auditoría nuevos. No se tocan `PROGRESS.md`, `docs/status/*`, `BOARD.md`.

---

## 8. Métricas de éxito de la auditoría

La auditoría se considera completa cuando:

1. Todos los crates (19) han sido leídos línea por línea y anotados en `LEDGER.tsv`.
2. `GAP-MATRIX.md` lista cada subsistema S1–S15 con % de completitud justificado con evidencia.
3. `BUG-BACKLOG.md` contiene todos los bugs encontrados, priorizados, con reproducción.
4. `tools/check_no_compile_gates.py` pasa (gates puros Python).
5. Al menos un fuzz target nuevo por subsistema de alto riesgo.
6. `cargo test --workspace` y `cargo clippy --workspace --all-targets -- -D warnings` verdes en HEAD auditado.
7. El usuario puede responder "¿qué nos falta para ser un navegador completo?" con números, no con opiniones.
8. `RENDER-PARITY.md` documenta la comparación pixel a pixel contra Chromium/Firefox sobre ≥ 50 sitios, con % de coincidencia por sitio.

---

## 9. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Disco insuficiente para builds completos | Usar `--profile light` (Python/docs/git), correr cargo en máquina con espacio; no actualizar `verified_commit` a mano |
| Auditoría demasiado larga sin valor | Entregables por fase; cada fase cierra con documento |
| Confundir "fase interna verde" con "navegador completo" | Matriz contra Ladybird/Chromium, no contra M0–M12 |
| Generar hallazgos sin evidencia | Regla: sin comando+salida, no hay hallazgo |
| Tocar código accidentalmente | Solo crear archivos en `docs/audit/`; revisar `git diff` al final |

---

## 10. Lo que NO hace este plan

- No corrige bugs ni implementa features.
- No modifica código, tests ni artefactos generados.
- No fusiona PRs ni toca `main`.
- No instala dependencias nuevas.
- No ejecuta builds pesados sin confirmación de disco.

---

## 11. Orden de ejecución recomendado

```
A (inventario) → B (arquitectura) → C (core platform) → D (JS) → E (red/seguridad)
→ F (media/ui/plataforma) → G (perf/estabilidad) → H (síntesis)
```

Las fases C, D, E pueden paralelizarse entre agentes si no comparten archivos (regla AGENTS §1.2). Cada fase produce su documento antes de pasar a la siguiente.

---

## 12. Decisiones confirmadas (2026-12-01)

El usuario ha fijado las siguientes decisiones, que gobiernan el resto del plan:

1. **Objetivo final: paridad de renderizado con cualquier navegador real.** Megi debe ser capaz de renderizar webs como cualquier otro navegador web (Chromium/Firefox/Safari/Ladybird). La barra de éxito no es "pasar suites internas" sino "mismo resultado visual y funcional que un navegador real".
2. **Otros motores SÍ se pueden usar como oráculos de comparación y tests.** Chromium headless, Firefox, Ladybird y motores de referencia (html5ever, cssparser, selectors, taffy) se usan como oráculos en tests diferenciales y fuzzing, **nunca** como dependencias de producción (veto AGENTS §2/§3 se mantiene).
3. **Prioridad #1: renderizado pixel-perfect y funcionalidad web real.** Los gaps de media (audio/video/WebRTC/WebGL) y de plataforma (DevTools, a11y) se auditan pero no bloquean la barra de "renderizar webs como cualquier navegador"; la barra mínima es: HTML/CSS/layout/paint + JS + red + imágenes + SVG + fuentes + formularios + storage básico.
4. **Alcance de auditoría**: incluye `megi-rune` (UI experimental) como crate adicional, marcado como "experimental, fuera de la barra de producción" pero auditado para no introducir deuda.

Consecuencias para el plan:
- La Fase C (core platform) y la Fase D (JS) pasan a ser **críticas** y bloqueantes.
- La Fase F (media/UI/plataforma) se divide: F1 (imágenes/SVG/fuentes/formularios/storage básico) crítico; F2 (audio/video/WebRTC/WebGL/DevTools/a11y) informativo.
- Se añade un nuevo entregable en la Fase H: `docs/audit/RENDER-PARITY.md` con la comparación pixel a pixel contra Chromium/Firefox sobre el corpus de sitios reales.
- El corpus de real sites se amplía de 4 a ≥ 50 sitios (top por tráfico) para la barra de renderizado.

## 12b. Preguntas abiertas restantes

1. ¿Hay presupuesto de disco/tiempo para ASan + Miri + mutation testing?
2. ¿Se prioriza primero "navegador usable" (M9) o "navegador completo" (M10–M12)? (Recomendación: M9 primero, porque unifica la barra de renderizado.)

---

*Fin del plan. Siguiente paso: aprobación del usuario y arranque de la Fase A.*
