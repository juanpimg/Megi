# Real-Site Performance Audit and Navigation Latency Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Convertir el rendimiento de navegación en una métrica de primera clase y eliminar la clase de fallos en la que un clic parece no hacer nada porque el worker está renderizando una página completa durante decenas de segundos.

**Architecture:** Dos carriles que comparten la misma instrumentación. El carril de medición añade un timeline de navegación (clic → primer frame → página completa), RSS pico, benchmarks de fixtures reales y un gate de regresión. El carril de producto cambia el render de `ViewportFirst`: el primer frame visible se pinta sin esperar al documento completo, el worker completa el resto solo si la navegación sigue siendo la vigente, y el scroll usa bandas bajo demanda en lugar de rasterizar hasta 8192 px de una vez. El perfil determinista de tests se conserva; el perfil live es opt-in y nunca decide un golden.

**Tech Stack:** Rust 1.91, Boa 0.22, `megi-webview`, `megi-render`, `megi-bench`, `std::time::Instant`, Python 3 para el gate (sin dependencias nuevas).

**Spec:** `docs/superpowers/specs/2026-11-24-megi-ambition-design.md` §2 (p95 de render frío ≤250 ms en el corpus, sitios reales <2,5 s, RSS ≤100 MB), `docs/PERF-AUDIT-2026-12-02.md` (baseline de sitios reales), `docs/REAL-SITE-STYLE-BUDGET.md` (mediciones de CSS), `docs/PERFORMANCE.md` (metodología del bench).

## Global Constraints

- `#![forbid(unsafe_code)]`; cero `Rc`/`RefCell` en estado nuevo; DAG de `AGENTS.md` §3.
- Sin dependencias externas nuevas: el timeline y el gate usan `std`/Python.
- Archivos nuevos ≤400 líneas (tope 500); si un archivo existente crece, se divide antes de tocarlo.
- Determinismo: los tests y goldens usan `ScriptingLimits::default()`; `for_real_sites()` solo en el bench y en el perfil live.
- Los presupuestos no se suben para hacer pasar un test. Un presupuesto nuevo empieza como aviso y solo se vuelve duro con una medición reproducible adjunta.
- Los cambios de render deben dejar los PNG byte-idénticos salvo que el commit declare el md5 antiguo y el nuevo (AGENTS.md §5).
- Un test de rendimiento que dependa de una web externa se marca `#[ignore]` y se ejecuta en el nightly; CI solo corre fixtures locales.

## Baseline conseguido (no estimado)

Estas cifras son la evidencia de partida y no deben “mejorarse” cambiando el método:

| Medición | Valor | Fuente |
|---|---:|---|
| `github.com` release, 1280×800 | **4,73 s**, scripting 1,15 s, 4 653 items | `docs/PERF-AUDIT-2026-12-02.md` |
| `youtube.com` home release | **4,11 s**, scripting 0,73 s, fonts 1,23 s | ídem |
| `youtube.com/watch` release | **5,55 s**, scripting 1,63 s | ídem (tras cap de 2 MiB) |
| Wikipedia `Edad_Media`, 1264×675, native release | **11,7 s** | medición local 2026-12-03 |
| Wikipedia `Edad_Media`, 1264×8192, native release | **16,1 s** | medición local 2026-12-03 |
| Clic en enlace de la portada de Rune | worker recibe `NavigateLink`, pero el render de página completa bloquea **>2 min** | traza X11 2026-12-03 |
| Scroll de Rune (sin render de motor) | p95 **0,98 ms** | `cargo test -p megi-rune perf` |
| Chrome animado de Rune | p95 **7,0 ms** | `cargo test -p megi-rune perf` |

La causa del último fallo no es el hit-testing ni el enlace: el clic llega al worker con la URL correcta y
el worker se queda dentro de `WebView::load` porque `WebViewOptions::full_page = true` rasteriza el
documento completo (hasta 8192 px) y, en el modo actual, lo hace después de un sondeo de layout.
La UI sigue enseñando la página anterior, así que el usuario percibe “no hace nada”.

## Matriz de auditoría

| Área | Instrumento | Métrica | Tarea / gate |
|---|---|---|---|
| Ciclo de navegación | `NavigationTimeline` | clic→primer frame, clic→página completa, fases | 1, 5–7 |
| Red y recursos | `RenderStats.network`, `fetch`, `styles_fetch` | requests, bytes, RTT, caché, TLS | 3–4 |
| HTML y CSS | `decode_parse`, `styles`, `styles_pre_script` | ms por fase y por 1 000 nodos/reglas | 3–4, 8 |
| JavaScript | `scripting`, `event_loop`, `MEGI_TRACE_SCRIPTS` | bytes, parse ms, eval ms, scripts omitidos | 9–10 |
| Fuentes | `fonts`, `font_bytes`, `fonts_skipped` | caras descargadas vs usadas | ya en `main`; verificar en 3 |
| Imágenes/media | `images`, `backgrounds`, `peak_rss_bytes` | decode ms, bytes, RSS pico | 2–3, 11 |
| Layout | `layout` | ms, nodos, profundidad | bench existente + 3 |
| Paint/raster | `paint`, `raster`, PNG | ms, items, MPix/s | bench existente + 3 |
| Shell y scroll | `stress::perf` | p50/p95 por frame, RSS estable | 7–8, 11 |
| Memoria del proceso | `VmHWM`/`peak_rss_bytes` | RSS pico y crecimiento | 2, 11 |

El informe de Task 12 rellena una fila por área con el valor conseguido, el umbral y el comando
exacto que lo produce. Una celda sin medición no se considera auditada.

## Review Focus

Estos son los cinco fallos que la auditoría debe impedir, en orden de impacto:

1. **Clic en una página larga**: el primer frame actualizado debe aparecer en <500 ms en local y
   <2,5 s en una web real; nunca se queda la página anterior sin señal visible.
2. **Scroll antes de que llegue la página completa**: no debe haber bandas blancas ni saltos; el
   shell debe enseñar el estado “preparando el resto” y bloquear el scroll fuera de lo cargado.
3. **Navegación rápida/back-forward**: una respuesta vieja no puede pisar la nueva; la generación
   más reciente gana y el worker no completa la página de una navegación obsoleta.
4. **SPA pesada (YouTube)**: si se omite un script por tamaño o presupuesto, el usuario ve un
   aviso honesto y el resto de la página sigue viva; nunca un skeleton eterno.
5. **Memoria**: una página larga o una imagen alpha grande no puede llevar el proceso a OOM sin
   un error tipado; el RSS pico es una métrica del render, no una observación manual.

Cada línea tiene su test en la tarea que posee el código.

---

## File Structure

- `crates/webview/src/timeline.rs` (nuevo): marcas de navegación, duraciones y primer frame.
- `crates/webview/src/lib.rs`: `PageRender`, `content_height`, `render_full_page`.
- `crates/webview/src/region.rs` (nuevo): render de una banda vertical y su recorte.
- `crates/render/src/memory.rs` (nuevo): RSS pico y parser de `/proc/self/status`.
- `crates/render/src/pipeline/output.rs`: `peak_rss_bytes`, `content_height`.
- `crates/render/src/pipeline/budget.rs`: presupuesto de memoria y de primer frame.
- `crates/render/src/scripts/types.rs`: `scripts_skipped` y política de admisión.
- `crates/js/src/runtime/script_cache.rs` (nuevo): cache `fuente → Script`.
- `crates/megi-rune/src/state/render.rs` (nuevo): estado de render progresivo por pestaña.
- `crates/megi-rune/src/state/worker.rs`: dos fases y comprobación de generación.
- `crates/megi-rune/src/state/tabs.rs`: `page_complete`, `content_h`, límites de scroll.
- `crates/megi-rune/src/view/content.rs`: indicador “preparando el resto” y bandas.
- `crates/bench/src/benches/real_sites.rs` (nuevo): filas de fixtures reales.
- `tools/perf_audit.py` + `tools/test_perf_audit.py` (nuevos): matriz live/fixtures.
- `tools/perf_gate.py` + `tools/test_perf_gate.py` (nuevos): regresión contra baseline.
- `docs/PERF-AUDIT-2026-12-03.md` (nuevo): informe de la ronda de auditoría.
- `docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md`, `docs/AGENT-INDEX.md`: índice.

---

### Task 1: Navigation timeline

**Files:**
- Create: `crates/webview/src/timeline.rs`
- Modify: `crates/webview/src/lib.rs`, `crates/megi-rune/src/state/worker.rs`, `crates/megi-rune/src/state/tabs.rs`
- Test: `crates/webview/tests/timeline_tests.rs`

**Interfaces:**
- Produces: `pub enum NavigationMark { Requested, DocumentReady, StylesReady, ScriptsDone, LayoutDone, FirstFrame, FullPageReady }`
- Produces: `pub struct NavigationTimeline { marks: Vec<(NavigationMark, Duration)>, pub first_frame: Option<Duration>, pub full_page: Option<Duration> }`
- Produces: `impl NavigationTimeline { pub fn mark(&mut self, mark: NavigationMark, at: Duration); pub fn at(&self, mark: NavigationMark) -> Option<Duration>; pub fn total(&self) -> Duration; }`
- Produces: `WebView::timeline(&self) -> Option<&NavigationTimeline>`; `NavResult.timeline: Option<NavigationTimeline>`; `Tab.timeline: Option<NavigationTimeline>`.

- [ ] **Step 1: Write the failing test** — carga una `data:` URL y exige que `Requested` y `DocumentReady` existan, que las marcas sean monotónicas y que `total()` no sea cero.
- [ ] **Step 2: Run** `cargo test -p megi-webview timeline_tests`; expected FAIL (`timeline` no existe).
- [ ] **Step 3: Implement** el tipo, guárdalo en `WebView` y márcalo en `load`; propaga el timeline al `NavResult` del worker y a `Tab`.
- [ ] **Step 4: Run** el test; expected PASS.
- [ ] **Step 5: Commit** `feat(webview): record a navigation timeline`.

### Task 2: Peak RSS and memory budget

**Files:**
- Create: `crates/render/src/memory.rs`
- Modify: `crates/render/src/pipeline/output.rs`, `crates/render/src/pipeline/final_stage.rs`, `crates/render/src/pipeline/budget.rs`, `crates/render/src/cli_json.rs`
- Test: `crates/render/src/memory.rs` (unit tests)

**Interfaces:**
- Produces: `pub fn peak_rss_bytes() -> u64` (Linux `/proc/self/status` `VmHWM`; 0 en otras plataformas).
- Produces: `RenderStats.peak_rss_bytes: u64`; `PerformanceBudget.max_rss_bytes: u64` (inicial 100 MiB, aviso).
- Consumes: `final_stage` después de rasterizar y antes de devolver `RenderOutput`.

- [ ] **Step 1: Write the failing test** — `parse_vm_hwm("Name:\tx\nVmHWM:\t  1234 kB\n") == 1_263_616`; un texto sin `VmHWM` devuelve 0.
- [ ] **Step 2: Run** `cargo test -p megi-render memory::`; expected FAIL.
- [ ] **Step 3: Implement** el parser y el campo; añade `peak_rss_bytes` al JSON y el aviso de presupuesto.
- [ ] **Step 4: Run** el test y `cargo test -p megi-render --lib`; expected PASS.
- [ ] **Step 5: Commit** `feat(render): report peak RSS and its budget`.

### Task 3: Real-site bench and audit runner

**Files:**
- Create: `crates/bench/src/benches/real_sites.rs`
- Modify: `crates/bench/src/benches/mod.rs`
- Create: `tools/perf_audit.py`, `tools/test_perf_audit.py`
- Test: `cargo run --release -p megi-bench -- --list | grep real-site`

**Interfaces:**
- Produces: filas `real-site/hn`, `real-site/rust`, `real-site/wikipedia` usando `tests/fixtures/real-sites/{hn,rust,wikipedia}.html` a 1280×800, sin red.
- Produces: `perf_audit.py --fixtures|--live --out PATH`; JSON con `site`, `mode`, `total_ms`, `scripting_ms`, `fonts_ms`, `peak_rss_bytes`.
- Consumes: `RenderStats.timings`, `RenderStats.peak_rss_bytes`, el loader `file://`.

- [ ] **Step 1: Write the failing test** — `perf_audit.py` sobre un JSON sintético calcula p50/p95 y rechaza un registro sin `total_ms`; `--list` debe incluir las tres filas.
- [ ] **Step 2: Run** `python3 tools/test_perf_audit.py` y `cargo run --release -p megi-bench -- --list | grep real-site`; expected FAIL.
- [ ] **Step 3: Implement** el bench y el runner; `--live` lee la lista de `docs/PERF-AUDIT-2026-12-02.md` (hn, rust, wikipedia, youtube, github) y nunca corre en CI por defecto.
- [ ] **Step 4: Run** los tests y la lista; expected PASS.
- [ ] **Step 5: Commit** `test(bench): add real-site fixtures and a perf audit runner`.

### Task 4: Performance gate against the baseline

**Files:**
- Create: `tools/perf_gate.py`, `tools/test_perf_gate.py`
- Create: `docs/perf/bench-baseline.json` (generado con el bench release)
- Modify: `.github/workflows/` (nuevo `perf-nightly.yml`)

**Interfaces:**
- Produces: `perf_gate.py --baseline PATH --current PATH --max-regression 0.10`; compara por `name`, falla si la mediana sube >10 % o si desaparece una fila.
- Produces: un workflow nightly que corre fixtures, sube el JSON y publica un resumen; las webs live son informativas durante 3 ejecuciones antes de ser bloqueantes.

- [ ] **Step 1: Write the failing test** — baseline 100 ms/current 111 ms falla; baseline 100/current 105 pasa; una fila ausente falla con nombre.
- [ ] **Step 2: Run** `python3 tools/test_perf_gate.py`; expected FAIL.
- [ ] **Step 3: Implement** el gate, genera la baseline y añade el workflow.
- [ ] **Step 4: Run** el test y `python3 tools/perf_gate.py --baseline docs/perf/bench-baseline.json --current docs/perf/bench-baseline.json`; expected PASS.
- [ ] **Step 5: Commit** `test(perf): add a regression gate and nightly report`.

### Task 5: Viewport-first `WebView`

**Files:**
- Modify: `crates/webview/src/lib.rs`
- Create: `crates/webview/src/region.rs`
- Test: `crates/webview/tests/viewport_first_tests.rs`

**Interfaces:**
- Produces: `pub enum PageRender { FullPage, Viewport }`; `WebViewOptions.page_render: PageRender` (default `FullPage` para no cambiar browser/native; Rune usa `Viewport`).
- Produces: `WebFrame.content_height: u32` y `content_width: u32` desde `output.layout.dimensions.margin_box()`.
- Produces: `WebView::render_full_page(&mut self) -> Result<&WebFrame, WebError>`; `WebView::load` con `Viewport` rasteriza solo el viewport y deja `content_height` completo.
- Produces: `WebView::render_region(&mut self, top: u32, height: u32) -> Result<&WebFrame, WebError>` con `RenderOptions.scroll_y`.

- [ ] **Step 1: Write the failing test** — fixture local de 4 000 px: `load(Viewport)` devuelve `pixmap.height == 800` y `content_height >= 4 000`; `render_full_page()` devuelve `pixmap.height >= 4 000`; `render_region(1 600, 800)` devuelve 800 px y sus píxeles coinciden con el recorte de la página completa.
- [ ] **Step 2: Run** `cargo test -p megi-webview viewport_first`; expected FAIL.
- [ ] **Step 3: Implement** el modo, `content_height` y las dos operaciones; el modo `FullPage` conserva el comportamiento actual.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `feat(webview): render the first viewport before the full page`.

### Task 6: Two-phase worker and stale navigation skip

**Files:**
- Modify: `crates/megi-rune/src/state/worker.rs`, `crates/megi-rune/src/state/poll.rs`, `crates/megi-rune/src/state/tabs.rs`
- Test: `crates/megi-rune/src/stress/interact.rs` (nuevo caso)

**Interfaces:**
- Produces: `NavResult.full_page: bool`; `Tab.page_complete: bool`.
- Produces: `NavSender.latest: Arc<Mutex<HashMap<u64, u64>>>`; cada `send` actualiza la generación más nueva.
- Consumes: `WebView::load` (viewport), `WebView::render_full_page`.
- Behavior: el worker envía el frame del viewport con `full_page: false`; antes de completar comprueba que su generación sigue siendo la última; si no, descarta el render completo y no envía nada.

- [ ] **Step 1: Write the failing test** — dos navegaciones a páginas locales largas A y B; la última generación de la pestaña debe ser B y el frame completo de A no debe aplicarse. Un test más comprueba que un frame inicial deja `page_complete == false` y el segundo `true`.
- [ ] **Step 2: Run** `cargo test -p megi-rune two_phase -- --test-threads=1`; expected FAIL.
- [ ] **Step 3: Implement** el envío en dos fases y el chequeo de `latest`; propaga `page_complete` en `poll`.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `feat(rune): send the viewport frame before the full page`.

### Task 7: Shell viewport state and honest “preparing the rest”

**Files:**
- Modify: `crates/megi-rune/src/state/tabs.rs`, `crates/megi-rune/src/view/content.rs`, `crates/megi-rune/src/state/watchdog.rs`
- Test: `crates/megi-rune/src/stress/interact.rs`

**Interfaces:**
- Produces: `Tab::max_scroll_y` devuelve 0 mientras `!page_complete`, y el máximo real después.
- Produces: nodo `page-preparing` con el texto “Preparando el resto de la página…” bajo el viewport.
- Behavior: el primer frame se pinta, el chrome no se bloquea y un clic en otro enlace sigue enviando la nueva navegación.

- [ ] **Step 1: Write the failing test** — tras el primer frame de una página de 4 000 px, `page_complete == false`, `max_scroll_y() == 0` y `page-preparing` está en el árbol; tras el frame completo, `max_scroll_y() > 0` y el nodo desaparece.
- [ ] **Step 2: Run** `cargo test -p megi-rune viewport_frame -- --test-threads=1`; expected FAIL.
- [ ] **Step 3: Implement** el estado y el indicador; el watchdog de 20 s ya cubre el caso de que nunca llegue el frame completo.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `fix(rune): show the first frame and explain the pending page`.

### Task 8: Scroll bands and tile cache

**Files:**
- Modify: `crates/webview/src/lib.rs`, `crates/webview/src/region.rs`, `crates/render/src/pipeline/options.rs`
- Modify: `crates/megi-rune/src/state/tabs.rs`, `crates/megi-rune/src/view/content.rs`
- Test: `crates/webview/tests/scroll_band_tests.rs`, `crates/megi-rune/src/stress/interact.rs`

**Interfaces:**
- Produces: `RenderOptions.scroll_y: f32`; el pipeline traduce el display list lo justo para rasterizar la banda.
- Produces: `WebView::render_region(top, height)` (Task 5) y en `Tab` una caché `BTreeMap<u32, Pixels>` con la banda solicitada.
- Behavior: el shell pide la banda visible + una de prefetch; el scroll no rasteriza el documento entero.

- [ ] **Step 1: Write the failing test** — una página de 4 000 px produce tres bandas de 800 px cuyos píxeles son idénticos a los tres recortes de `render_full_page`. En Rune, pedir la banda 2 no bloquea el primer frame.
- [ ] **Step 2: Run** `cargo test -p megi-webview scroll_band`; expected FAIL.
- [ ] **Step 3: Implement** `scroll_y`/`translate_y`, `render_region` y la caché de bandas; el `FullPage` sigue siendo el fallback de snapshots y tests deterministas.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `feat(webview): rasterize scroll bands on demand`.

### Task 9: JS compile cache

**Files:**
- Create: `crates/js/src/runtime/script_cache.rs`
- Modify: `crates/js/src/runtime/api/core.rs`, `crates/js/src/runtime/module_eval.rs`
- Test: `crates/js/tests/script_cache_tests.rs`

**Interfaces:**
- Produces: `ScriptCache { entries: HashMap<u64, (String, boa_engine::Script)> }`; `ScriptCache::parse(&mut self, context, source, name) -> JsResult<Script>`; clave por longitud + hash, comparación de fuente en el hit para evitar colisiones.
- Consumes: `JsRuntime::eval` y `eval_module` (el cache es por realm, no global).
- Produces: `RenderStats.scripts_parsed` y `scripts_reused` (o `script_cache_hits`).

- [ ] **Step 1: Write the failing test** — evalúa dos veces el mismo fuente; `script_cache_hits == 1` y la segunda evaluación no incrementa `scripts_parsed`; dos fuentes distintas no comparten entrada.
- [ ] **Step 2: Run** `cargo test -p megi-js script_cache`; expected FAIL.
- [ ] **Step 3: Implement** el cache y los contadores; `Script` es `Clone` en Boa 0.22, pero el cache retiene la fuente para la comprobación exacta.
- [ ] **Step 4: Run**; expected PASS; añade una fila `js/reparse-1mb` al bench.
- [ ] **Step 5: Commit** `perf(js): reuse parsed scripts within a realm`.

### Task 10: Script admission and visible fallback

**Files:**
- Modify: `crates/render/src/scripts/types.rs`, `crates/render/src/scripts/execution.rs`, `crates/render/src/pipeline/output.rs`
- Modify: `crates/megi-rune/src/view/content.rs`
- Test: `crates/render/tests/script_admission_tests.rs`, `crates/megi-rune/src/stress/chrome_bits.rs`

**Interfaces:**
- Produces: `RenderStats.scripts_skipped: usize` y `RenderStats.scripts_skipped_bytes: usize`.
- Produces: warning `script skipped: N bytes > max_script_bytes` una sola vez por script; el shell lo convierte en un banner `script-skipped-banner` con “Parte de esta página no se ejecutó (script demasiado grande)”.
- Behavior: un `<noscript>` sigue siendo el fallback del documento; nunca se pinta un skeleton eterno.

- [ ] **Step 1: Write the failing test** — página local con `<script>` de 3 MiB (side effect `window.__run = 1`) y `<noscript>fallback</noscript>`: no se ejecuta el script, `scripts_skipped == 1` y el DOM contiene `fallback`; Rune muestra `script-skipped-banner`.
- [ ] **Step 2: Run** `cargo test -p megi-render script_admission`; expected FAIL.
- [ ] **Step 3: Implement** el contador, el warning y el banner; no cambies el límite de 2 MiB.
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `feat(render): report skipped scripts and show a fallback`.

### Task 11: Frame and memory regression suite

**Files:**
- Modify: `crates/megi-rune/src/stress/perf.rs`, `crates/render/tests/event_loop_tests/budgets.rs`
- Test: `cargo test -p megi-rune perf -- --test-threads=1`

**Interfaces:**
- Produces: un caso de scroll sobre una página de 8 000 px que exige p95 <16,67 ms y un RSS que no crece >16 MiB en 2 000 frames.
- Produces: un caso de página 1280×8192 con `peak_rss_bytes` informado y `PerformanceBudget.max_rss_bytes` como aviso.
- Behavior: el test falla con un mensaje que incluye p50/p95/max y el RSS antes/después.

- [ ] **Step 1: Write el test** con las cotas anteriores; hoy debe fallar por la ausencia de `page_complete`/RSS o por el frame completo.
- [ ] **Step 2: Run** `cargo test -p megi-rune perf -- --test-threads=1`; expected FAIL.
- [ ] **Step 3: Implement** los ajustes mínimos que hagan pasar el test (sin bajar las cotas).
- [ ] **Step 4: Run**; expected PASS.
- [ ] **Step 5: Commit** `test(perf): guard frame time and RSS on long pages`.

### Task 12: Audit report, docs and nightly

**Files:**
- Create: `docs/PERF-AUDIT-2026-12-03.md`
- Modify: `docs/PERFORMANCE.md`, `docs/PERF-AUDIT-2026-12-02.md`, `docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md`, `docs/AGENT-INDEX.md`
- Test: `python3 tools/check_docs_links.py`, `python3 tools/test_perf_audit.py`, `python3 tools/test_perf_gate.py`

**Interfaces:**
- Produces: informe con baseline, p50/p95, RSS, causas raíz, decisiones y comandos de reproducción.
- Produces: entrada del plan en el master y en el índice de agentes.
- Produces: workflow nightly que publica JSON + resumen y no bloquea PRs hasta tener tres ejecuciones estables.

- [ ] **Step 1: Write the failing check** — `check_docs_links.py` falla si el informe enlaza un fixture inexistente; el test del gate falla si el informe no cita `peak_rss_bytes`.
- [ ] **Step 2: Run** los checks; expected FAIL.
- [ ] **Step 3: Escribe** el informe con las mediciones de Tasks 1–11 y actualiza los índices.
- [ ] **Step 4: Run** `python3 tools/check_docs_links.py` y los tests de herramientas; expected PASS.
- [ ] **Step 5: Commit** `docs(perf): publish the real-site audit and close the plan`.

---

## Execution Order

```
Tasks 1–2 (instrumentación) → Task 3–4 (baseline/gate) → Tasks 5–8 (viewport + bandas)
→ Tasks 9–10 (JS) → Task 11 (regresión) → Task 12 (informe)
```

Tasks 1–4 can run in parallel with Tasks 5–6 after the timeline contract lands. Tasks 7–8 depend on 5–6. Tasks 9–10 are independent of the shell once the timeline exists. Task 11 is the regression gate; Task 12 is the close-out.

## Self-Review

- **Spec coverage:** §2 performance bar → Tasks 1–4 and 11; cold navigation latency → 5–8; JS/real-site cost → 9–10; memory → 2/11; documentation → 12.
- **Step scan:** every task has a failing test, a command, a minimal implementation and a commit; no “handle edge cases” placeholders.
- **Type consistency:** `NavigationTimeline`, `PageRender`, `WebFrame.content_height`, `NavResult.full_page`, `Tab.page_complete`, `RenderStats.peak_rss_bytes`, `WebView::render_region` are named once and reused.
- **Review Focus:** each of the five failure modes has a test in Tasks 5–8 or 10–11.
- **Proportion:** the plan fixes the measured bottleneck first (full-page render) and only then optimizes JS; it does not re-plan the font subsetting or 2 MiB script cap already shipped on `main`.

## Estado (2026-12-03)

| Tarea | Estado | Evidencia |
|---|---|---|
| 1. Timeline | Hecha | `crates/webview/src/timeline.rs`; visible en DevTools |
| 2. RSS pico y presupuesto | Hecha | `crates/render/src/memory.rs`, `peak_rss_bytes` en JSON y `check_rss` (100 MiB) |
| 3. Bench de sitios reales | Hecha | `real-site/{hn,rust,wikipedia}` + `tools/perf_audit.py` |
| 4. Gate de rendimiento | Hecha | `bench.yml` + `tools/bench_compare.py`; `docs/status/bench-baseline.json` incluye `real-site/{hn,rust,wikipedia}` (addendum `real-sites-r39`) |
| 5. Viewport-first | Hecha | #2491; `load_viewport`/`render_full_page` |
| 6. Worker de dos fases | Hecha | #2491; `NavSender.latest` descarta navegaciones obsoletas |
| 7. Estado del shell | Hecha | #2491; `page_complete`, `max_scroll_y`, `page-preparing` |
| 8. Bandas de scroll | Hecha | `WebView::render_region` + `scroll_y`/`raster_height`; `Tab.bands` pide y cachea bandas al acercarse al borde de 8192 px, con `stress::bands` |
| 9. Cache de scripts | Hecha | `crates/js/src/runtime/script_cache.rs`; `scripts_parsed`/`scripts_reused` |
| 10. Admisión y fallback | Hecha | `scripts_skipped` + banner `script-skipped-banner` |
| 11. Suite de frames/RSS | Hecha | `stress::perf` (scroll/RSS) + presupuesto RSS |
| 12. Informe y docs | Hecha | `docs/PERF-AUDIT-2026-12-03.md` |

Las bandas ya se piden desde Rune; el worker las renderiza con el layout de altura
completa y la generación de navegación descarta las de un documento anterior.
