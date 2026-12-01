# Core Web Platform Findings (Fase C)

> Fecha: 2026-12-02 · HEAD `411fbba1` · Scope: crates `core`, `html`, `css`, `layout`, `paint`, `raster`, `fonts`, `svg`.
> Evidencia: código + `docs/audit/findings/{f1,f2,wave2}` + `LINE_BY_LINE-RESULTS.md`. Sin cambios de código.
> Severidad: P0 crash/security · P1 incorrectness · P2 perf · P3 cosmetic.

## 0. Resumen ejecutivo

- El núcleo web (HTML/CSS/layout/paint) es **maduro y conformante**: tokenizer 84 estados (`crates/html/src/tokenizer/types.rs`), 21 modos de inserción (`crates/html/src/tree_builder/types.rs`), serializer WHATWG §13.3; CSS cascade/@layer/@container/@media/custom props/calc; layout BFC/IFC/flex/grid/tables/positioned/sticky; paint display list + stacking + clipping; raster PNG/JPEG/GIF/WebP/VP8; fuentes WOFF1/2; SVG raster + SMIL.
- La mayoría de hallazgos de F1/F2 ya tienen fix en HEAD (Doctype PUBLIC/SYSTEM #2318, calc viewport instalado en render, gradient binary search #1416, float cap #1417, box-shadow budget #1415). Quedan **gaps funcionales reales** y **DoS/limits parciales**.
- Hallazgos dominantes: (1) CSS propiedades/unidades faltantes (#2321–#2332), (2) layout edge cases (flex wrap-reverse, display:contents anidado, grid names, absolute RTL, flex-grow mínimos), (3) paint text metrics (letter-spacing/word-spacing uniforme, decoraciones por font-size, vertical text), (4) image quality (JPEG chroma NN, VP8 loop filter luma-only, WebP ALPH method 1), (5) SVG text-anchor desalineado, (6) DoS: budget resets por elemento y uncharged work, (7) tests débiles (proptests vacuos, oráculos circulares).
- Estimación de completitud frente a Ladybird/Chromium: **HTML 95 %, CSS 80 %, Layout 85 %, Paint 90 %, Raster 85 %, Fonts 75 %, SVG 80 %** (funcional; excluye a11y/DevTools).

## 1. core — arena DOM

**Capacidades**: arena con generaciones 20-bit slot + 12-bit gen (`crates/core/src/lib.rs:75-113`); free list LIFO; detección de ciclos en `subtree_size` (`crates/core/src/clone.rs:11-43`); `clone_node` profundo con `MAX_CLONE_NODES` y slot budget (`clone.rs:55-80`); template contents propio en clon (`clone.rs:48-51`); `estimate_bytes` (`lib.rs:312`); parse límites anti-DoS (`tree_builder/types.rs:82-109`).

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | `insertBefore(nodo, nodo)` no reubica (#2316) | `crates/core/src/query/mutation.rs:57` |
| P1 | Atributos con namespace invisibles para getAttribute/hasAttribute (#2317) | `crates/core/src/node.rs:219` |
| P1 | `textContent` de `<template>` expone contenido inerte (#2320) | `crates/core/src/query/text.rs:108` |
| P2 | Generación 12 bits → ABA tras wrap documentado, no corregible sin ampliar handle | `crates/core/src/lib.rs:109-113` |
| P2 | `MAX_SLOTS` panic si arena llena (mitigado por `free_slots` en clone) | `crates/core/src/clone.rs:57-59` |
| P3 | `bidi.rs` 428 LOC (>400 objetivo) | `crates/layout/src/bidi.rs` |

**DoS/limits**: `MAX_CLONE_NODES`, `MAX_SLOTS`, `MAX_DEPTH` 4096, `MAX_NODES` 1e6, `MAX_INPUT_BYTES` 16 MiB (`tree_builder/types.rs:137-150`). Generación seed por documento (`lib.rs`). Free list LIFO.

**Test gaps**: proptest de arena con handles stale; property tests de generaciones (plan §6.2) no existen. `clone_node_into` rechaza Document source (test `arena_mutations.rs:137`).

## 2. html — tokenizer / tree builder / serializer

**Capacidades**: 84 estados tokenizer, 21 modos inserción, Adoption Agency, foster parenting, fragment parsing, `document.write` con budget (`browser.rs:175-209`), serializer §13.3 (Doctype solo nombre, #2318 fixed).

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P0 | Panic en fragment parser por byte-slice del context element (`&trimmed[..256]`) + wipe de Document (#1444/#1454) | `crates/html/src/tree_builder/fragment.rs` (ver f2) |
| P1 | Script sin cierre se ejecuta en EOF (#2315) | `crates/html/src/tree_builder/dispatch.rs:300` |
| P1 | System ID vacío clasifica mal modo quirks (#2319) | `crates/html/src/tree_builder/quirks.rs:34` |
| P1 | `innerHTML`/`outerHTML` rollback test no provoca rechazo (test débil) | `crates/html/tests/browser_api.rs:269-280` (f1) |
| P2 | Serializer vacío (`serializer_tests.rs` 1 byte) — cero tests WHATWG §13.3 | `crates/html/tests/serializer_tests.rs:1` (f1) |
| P2 | Proptests vacuos (`|| true`) | `crates/html/tests/proptest_html.rs:45,105` (f1) |
| P3 | `fast_hash`/entities tabla grande (2234 LOC) sin hallazgo | `crates/html/src/entities.rs` |

**DoS/limits**: `ParseOptions` defaults (max_depth 4096, max_nodes 1e6, max_input_bytes 16 MiB, max_text_bytes 16 MiB, max_active_formatting 256, max_written_bytes 4 MiB, max_script_executions 1024) (`tree_builder/types.rs:137-150`). Truncation en UTF-8 boundary.

**Test gaps**: serializer sin tests; proptests infalibles; fuzz `html_parse` existe (`fuzz/fuzz_targets/html_parse.rs`). Diferencial vs html5ever solo como oráculo de test.

## 3. css — tokenización / selectores / cascada / @layer / @container / @media / custom props / calc / gradientes / grid-flex

**Capacidades**: tokenización CSS L4; selectores L4; especificidad; cascada; `@layer` (blocks, nesting, compound/anonymous, `revert-layer`, fast path) (`crates/css/src/cascade/chunk5.rs`); `@container` (`crates/css/src/container.rs`, 423 LOC); `@media` (`media.rs`); custom props (`--x`, `var()`) (`custom.rs`, 620 LOC); `calc()` con px/em/rem/vh/vw/% + clamp; gradientes (linear/radial/conic) con binary search; grid/flex values; `@supports` (`cascade/chunk2/supports.rs`); `@import` (parser descarta layer/supports #2324).

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | CSS Nesting parseado pero nunca entra en cascada (`child_rules` descartados) (#2321) | `crates/css/src/cascade/chunk2.rs:232` |
| P2 | `translate()` porcentajes (#2322): código actual acepta `%` y resuelve (transform.rs:107, resolve:258); verificar consumo en paint — issue posiblemente stale | `crates/css/src/transform.rs:107` |
| P1 | `all: unset` y CSS-wide initial/unset no se computan (#2323) | `crates/css/src/shorthand/chunk1.rs:66` |
| P1 | `@import ... layer(...)`/`supports(...)` descartados (#2324) | `crates/css/src/parser/chunk2.rs:334` (`parse_import_rule`) |
| P1 | Unidades `<length>` ausentes: cm/mm/in/pc/ch/ex/vmin/vmax/dvh/svh/lvh (#2325) | `crates/css/src/properties/values/length.rs:40` |
| P1 | `@font-face unicode-range` ignorado (#2326) | `crates/css/src/parser/chunk2.rs:181` |
| P1 | `overflow-x/y` no computados; `overflow: x y` solo primer valor (#2327) | `crates/css/src/properties/computed/chunk3.rs:326` |
| P1 | `(prefers-reduced-motion: no-preference)` siempre false (#2328) | `crates/css/src/media/chunk2.rs:167` |
| P1 | `@supports (<prop>: <valor cualquiera>)` acepta inválidos (#2329) | `crates/css/src/cascade/chunk2/supports.rs:174` |
| P1 | `transform` no animable/transicionable; lista animables cerrada (#2330) | `crates/css/src/animation_runtime/chunk1.rs:317` |
| P1 | Animaciones de propiedades heredadas no re-heredan (#2331) | `crates/css/src/cascade/chunk6.rs:9` |
| P2 | `mask-image` (#2332): código actual soporta gradientes/multi-capa (`properties/mask.rs:24-50`); verificar consumo en paint — issue posiblemente stale | `crates/css/src/properties/mask.rs:24` |
| P2 | Rule nesting depth cap 32 (mitigado) | `crates/css/src/parser/chunk1.rs:104` (`MAX_RULE_NESTING`) |
| P2 | `match_scope` budget 200k pasos; reset por elemento si no hay StylePassScope | `crates/css/src/selector/chunk1.rs:8,130-141` |
| P2 | `calc(50vw)` default 1280×720 si viewport no instalado (#1469) | `crates/css/src/calc.rs:35-41` (mitigado en render: `styles.rs:88`) |
| P2 | `Color::parse` char-boundary panic fixed (#1445) | `crates/css/src/color.rs` |
| P2 | Proptests CSS comparan llamada consigo misma | `crates/css/tests/proptest_css.rs:76-92` (f1) |
| P2 | Sin tests @supports/@import/animation/numeric specificity | `crates/css/tests` (f1) |
| P3 | `numeric_ranges.rs` nuevo sin seguimiento en ledger | FINAL-REVIEW H1 |

**DoS/limits**: `MAX_RULE_NESTING` 32, `MAX_COMPONENT_NESTING` 256, `MAX_MATCH_STEPS` 200k, `MAX_FILTER_FUNCTIONS` 16, `MAX_TIME_MS` 1e7. Style pass scope compartido en render (`pipeline/styles.rs:88,134,151`).

**Test gaps**: proptests tautológicos; sin tests de @supports/@import/animation; `state_vars_calc` usa Debug substring.

## 4. layout — BFC/IFC/flex/grid/tables/positioned/sticky/margins/text

**Capacidades**: BFC/IFC; flex (wrap, gap, baseline, min/max, flex-grow/shrink); grid (tracks, placement, names, geometry); tables (advanced, borders, columns, legacy); positioned (absolute, relative, fixed, sticky); margin collapsing; text breaking; bidi (428 LOC); calc lengths.

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | `flex-wrap: wrap-reverse` no crea líneas: tratado como nowrap (#2345) | `crates/layout/src/flex/layout.rs:24` |
| P1 | `display: contents` anidado genera caja fantasma (#2346) | `crates/layout/src/tree_builder/box_for_node.rs:215-226` |
| P1 | Nombre de área grid sin `-start`/`-end` no resuelve (#2347) | `crates/layout/src/grid/names.rs:102-115` |
| P1 | Absoluto sobre-constrainido ignora `right` también en RTL (#2348) | `crates/layout/src/block/absolute.rs:163-193` |
| P1 | `flex-grow` descuenta mínimos de todos los items (#2349) | `crates/layout/src/flex/helpers.rs:266-285` |
| P2 | Float placement O(F²) mitigado con cap 4096 | `crates/layout/src/block/floats.rs:9-19` |
| P2 | Proptest layout vacuo (`if let Some(root)`) | `crates/layout/tests/proptest_layout.rs:110,...` (f1) |
| P2 | Flex baseline alignment solo acepta opción | `crates/layout/tests/flex.rs:321-338` (f1) |
| P2 | Tables column width solo `> 0.0` | `crates/layout/tests/tables.rs:826-829` (f1) |
| P3 | calc tests no usan em ni producto | `crates/layout/tests/calc.rs:196-262` (f1) |
| P3 | `bidi.rs` 531+ LOC (legacy oversized) | ARCHITECTURE-FINDINGS §3 |

**DoS/limits**: `MAX_FLOATS_PER_CONTEXT` 4096; `MAX_LAYOUT_DEPTH` (referenciado); `MAX_STACKING_CONTEXT_DEPTH` 256 en paint. Sticky sin scroll container (headless) (`positioning.rs:177-183`).

**Test gaps**: NaN/negative/subnormal width solo assert is_some + println (f1 P3); wall-clock thresholds; deep tree usa stack 8 MiB explícito.

## 5. paint — display list / stacking / clipping / effects / hit-test

**Capacidades**: display list (`DisplayList`, push clamped a 5e6) (`display/src/lib.rs:389,441`); stacking contexts (`painter/stacking.rs`, depth 256); clipping (overflow, clip-path); effects (filter, backdrop-filter, blend, mask, box-shadow, text-shadow); hit-testing (`hit_regions.rs`); forms input painting; parallel paint.

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | `background-clip: text` pierde máscara al agotar presupuesto y pinta fondo opaco (#2361) | `crates/paint/src/painter/backgrounds.rs:133-333` + `crates/raster/src/rasterizer/text/effects.rs:135-140` |
| P1 | Display list robustness vacua (`const { assert!(...) }`, 20k vs 106k) | `crates/paint/tests/robustness.rs:72-172` (f1) |
| P1 | Clipping tests cuentan pixels blancos sobre canvas entero (mask no implementada) | `crates/paint/tests/clipping.rs:257-334` (f1) |
| P2 | Text advance uniforme: `letter-spacing`/`word-spacing` como `ancho/chars` (#2365) | `crates/paint/src/painter/text.rs:66-159` + `crates/raster/src/rasterizer/text/cache.rs:224-256` |
| P2 | Decoraciones de texto con grosor/posición por font-size no métricas (#2369) | `crates/paint/src/painter/text.rs:231-249` |
| P2 | Bidi y texto vertical fuera de alcance; vertical apila glifos sin rotar (#2370) | `crates/fonts/src/lib.rs:50-57` + `crates/paint/src/painter/text.rs:85-116` |
| P2 | `effects.rs` cap assertion duplica const literal | `crates/paint/tests/effects.rs:115-123` (f1) |
| P3 | Hit-test regions / stacking no auditados en profundidad (fuera de scope) | — |

**DoS/limits**: `MAX_DISPLAY_LIST_ITEMS` 5e6 (`display/src/lib.rs:389`); `MAX_STACKING_CONTEXT_DEPTH` 256 (`painter.rs:243`); `PaintBudget` offscreen depth/pixels (`raster/dispatch/budget.rs`); shadow scratch charged.

**Test gaps**: robustness vacuo; clipping pixel-count sobre canvas entero; filters diversity tautology (`png_format.rs:157-167`).

## 6. raster — PNG encode/decode, filtros, caps

**Capacidades**: PNG (Adam7, filtros 0-4, Paeth, sub-byte scaling, tRNS/PLTE); GIF LZW/disposal; JPEG (progresivo); WebP VP8/VP8L/VP8X/ALPH/ANIM; EXIF orientation; inflate/DEFLATE propio con caps; `decode_scaled`; caps anti-DoS.

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | Submuestreo croma JPEG nearest-neighbour 4:2:0/4:2:2 (#2366) | `crates/image/src/jpeg/store.rs:75-100` |
| P1 | VP8 loop filter simple solo luma (#2367) | `crates/image/src/vp8_decoder/loop_filter.rs:74-82` |
| P1 | WebP ALPH comprimido (método 1) rechazado (#2368) | `crates/image/src/webp/mod.rs:27` + `container.rs:170-176` |
| P1 | EXIF orientation oracle circular (expected = apply_orientation under test) (#1461) | `crates/image/tests/exif.rs:55-74` (f1) |
| P2 | Gradient stop search O(log n) ya (fixed #1416) | `crates/raster/src/rasterizer/gradients/stops.rs:128-134` |
| P2 | Shadow layers charged (fixed #1415) | `crates/raster/src/rasterizer/shapes/draw.rs:214-216` |
| P2 | `MAX_GRADIENT_STOPS` 64 | `crates/raster/src/rasterizer/gradients/color.rs:11` |
| P3 | `MAX_ROUNDED_GROUP_PIXELS` / offscreen caps (ver budget.rs) | `crates/raster/src/rasterizer/dispatch/budget.rs` |

**DoS/limits**: inflate streaming con checksum; compresión ratio 1000:1, cap 64 MiB (f2-net); gzip bomb caps. `MAX_OFFSCREEN_PIXELS`, `MAX_OFFSCREEN_GROUP_DEPTH`. Fuzz targets: `image_decode`, `exif_parse`, `webp`, `font_decode`.

**Test gaps**: EXIF oracle circular; MD5 idéntico de los 8 fixtures; sin generator. `png_format.rs` filters tautology.

## 7. fonts — shaping, fallback, web fonts WOFF2, métricas

**Capacidades**: fontdb con fallback genérico; WOFF1 (`woff1.rs`) y WOFF2 (`web.rs` via woff2-patched); per-glyph fallback chain (cap 97); `scan_faces_for_char`; uncached failures; shaping básico; métricas.

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | Bidi y texto vertical fuera de alcance en fuentes; pintura vertical apila glifos sin rotar (#2370) | `crates/fonts/src/lib.rs:50-57` + `crates/paint/src/painter/text.rs:85-116` |
| P1 | `.notdef` count computado y descartado (test débil) | `crates/fonts/tests/font_engine.rs:192-197` (f1) |
| P2 | Fuentes WOFF2 validación de header manual; depende de woff2-patched 0.4 | `crates/fonts/src/web.rs:72-210` |
| P2 | Fallback DB global (OnceLock) → fallo permanente si carga falla (#1461) | f2 recurring class #2 |
| P2 | SVG `<text>` stroke por dilatación de cobertura (max) no contorno (#2371) | `crates/svg/src/raster/text.rs:225-238` + `canvas.rs:334-360` |
| P3 | `MAX_WOFF1_TABLES` 512, `MAX_WOFF1_BYTES` 64 MiB | `crates/fonts/src/woff1.rs:11-12` |

**DoS/limits**: `MAX_WOFF1_TABLES` 512, `MAX_WOFF1_BYTES` 64 MiB, fallback chain cap (97). Fuzz `font_decode`, `fonts_shape`.

**Test gaps**: `.notdef` count descartado; sin tests de shaping avanzado (kerning/ligatures) no verificado.

## 8. svg — rasterizador, text, filtros, animación

**Capacidades**: parser XML; document model; path flatten; transforms; gradient/pattern; filters/effects; SMIL animation (`smil.rs`, `smil_value.rs`); `<switch>`; text/tspan; raster canvas; inline SVG en render.

| Sev | Hallazgo | Evidencia |
|---|---|---|
| P1 | Cascada CSS de SVG usa especificidad máxima de la lista de selectores, no del que coincide (#2362) | `crates/svg/src/css/cascade.rs:14-23` |
| P1 | Combinador hijo `>` tratado como descendiente en CSS embebido SVG (#2363) | `crates/svg/src/css/parser.rs:100-117` |
| P1 | `text-anchor` calculado con medidas sin shaping pero pintan glifos con avances reales (#2364) | `crates/svg/src/raster/text.rs:101-111,190-203` + `crates/svg/src/text.rs:81-90` |
| P1 | SVG `<text>` stroke aproximado por dilatación (#2371) | `crates/svg/src/raster/text.rs:225-238` |
| P2 | Budget de clip/mask (#1267) y gradient O(n) por píxel (#1270) | f2-assets |
| P2 | Pattern cycles, `<switch>`, currentColor | f2-assets scope |
| P2 | `current_color.rs` corte de bytes UTF-8 puede panic (#2374) | `crates/render/src/inline_svg/current_color.rs:66` |
| P3 | SVG raster byte-idéntico golden (existente) | — |

**DoS/limits**: clip/mask budgets (f2); gradient stops cap 64 en raster pero SVG raster propio. Fuzz `svg_parse`, `svg_path`.

**Test gaps**: golden SVG byte-idéntico; sin tests de animación SMIL timing.

## 9. Gaps diferenciales vs Ladybird/Chromium

| Capacidad | Ladybird/Chromium | Megi | Brecha | Prioridad |
|---|---|---|---|---|
| CSS Nesting en cascada | Sí | Parseado, descartado | Alta | P1 |
| `@import layer/supports` | Sí | Descartado | Alta | P1 |
| Unidades físicas (cm/mm/in/pc/ch/ex/vmin/vmax/dvh) | Sí | Ausentes | Alta | P1 |
| `@font-face unicode-range` | Sí | Ignorado | Media | P1 |
| `overflow-x/y` independientes | Sí | Solo primer valor | Media | P1 |
| `mask-image` multi-capa/gradientes | Sí | Solo URL | Media | P1 |
| `transform` animable | Sí | No | Media | P1 |
| flex-wrap: wrap-reverse | Sí | No-op | Media | P1 |
| display: contents anidado | Sí | Caja fantasma | Media | P1 |
| Grid named areas sin sufijo | Sí | No resuelve | Media | P1 |
| positioned absolute RTL | Sí | Ignora right en RTL | Media | P1 |
| JPEG chroma upsampling | Sí (bilinear) | Nearest-neighbour | Media | P1 |
| WebP ALPH method 1 | Sí | Rechazado | Media | P1 |
| VP8 loop filter (chroma) | Sí | Solo luma | Media | P1 |
| Text letter/word-spacing | Sí (shaping) | Uniforme por char | Media | P2 |
| Text vertical (CJK) | Sí (rotado) | Apilado sin rotar | Baja | P2 |
| Bidi completo en paint | Sí | Fuera de alcance | Media | P2 |
| SVG text-anchor con shaping | Sí | Medidas sin shaping | Media | P1 |
| SVG stroke de text | Sí (contorno) | Dilatación | Baja | P2 |
| SVG CSS specificity (lista) | Sí | Máximo de lista | Media | P1 |
| SVG child combinator `>` | Sí | Como descendiente | Media | P1 |
| Compositor separado / async scroll | Sí | No (render directo) | Alta | P2 (M9/M10) |
| GPU rendering | Sí | CPU only (decisión) | Baja | — |

## 10. DoS / límites inventario

| Límite | Valor | Ubicación | Estado |
|---|---|---|---|
| Max nodes arena | 1e6 | `html/tree_builder/types.rs:88` | OK |
| Max depth | 4096 | `html/tree_builder/types.rs:86` | OK |
| Max input bytes | 16 MiB | `html/tree_builder/types.rs:95` | OK |
| Max text bytes | 16 MiB | `html/tree_builder/types.rs:98` | OK |
| Max attrs/elem | 4096 | `html/tree_builder/types.rs:91` | OK |
| Max active formatting | 256 | `html/tree_builder/types.rs:101` | OK |
| Max written bytes | 4 MiB | `html/tree_builder/types.rs:103` | OK |
| Max script execs | 1024 | `html/tree_builder/types.rs:105` | OK |
| Max clone nodes | (const) | `core/clone.rs` | OK |
| Max display list items | 5e6 | `display/src/lib.rs:389` | OK |
| Max stacking depth | 256 | `paint/painter.rs:243` | OK |
| Max rule nesting | 32 | `css/parser/chunk1.rs:104` | OK |
| Max component nesting | 256 | `css/parser/chunk1.rs:97` | OK |
| Max match steps | 200k | `css/selector/chunk1.rs:8` | Shared via StylePassScope |
| Max floats/context | 4096 | `layout/block/floats.rs:19` | OK |
| Max gradient stops | 64 | `raster/.../gradients/color.rs:11` | OK |
| Max shadow blur | (const) | `raster/shapes/draw.rs:169` | OK |
| Max offscreen pixels/depth | (const) | `raster/dispatch/budget.rs` | OK |
| Max WOFF1 tables | 512 | `fonts/woff1.rs:11` | OK |
| Max WOFF1 bytes | 64 MiB | `fonts/woff1.rs:12` | OK |
| Budget reset por elemento (match_scope) | — | `css/selector/chunk1.rs:130-141` | Parcial: solo si StylePassScope activo |
| Floats O(F²) | mitigado por cap | `layout/block/floats.rs` | OK |
| Box/text shadow charged | sí (fixed #1415) | `raster/shapes/draw.rs:216` | OK |
| gradient O(log n) | sí (fixed #1416) | `raster/.../stops.rs:132` | OK |

**Pendientes DoS**: budget resets en CSS selector si el caller no envuelve en `StylePassScope` (render lo hace; otros consumidores no). Paint `flatten` path para grupos anidados. SVG raster sin budget explícito verificado. Global `OnceLock` caches (fonts, TLS, PAC) convierten fallo transitorio en permanente (#1468/#1473/#1475) — Fase E.

## 11. Test gaps (core platform)

- `crates/html/tests/serializer_tests.rs` vacío (1 byte) — cero tests WHATWG §13.3 (f1 P1).
- Proptests HTML vacuos (`|| true`) (`proptest_html.rs:45,105`) (f1 P1).
- Proptests CSS comparan llamada consigo misma (`proptest_css.rs:76-92`) (f1 P2).
- Proptest layout vacuo (`if let Some(root)`) (f1 P2).
- Clipping tests cuentan pixels sobre canvas entero (f1 P1).
- Display list robustness vacua (`const { assert! }`, 20k vs 106k) (f1 P2).
- EXIF oracle circular (f1 P1).
- `.notdef` count descartado (f1 P2).
- Sin tests @supports/@import/animation/numeric specificity (f1 P2).
- Tables column width solo `> 0.0` (f1 P2).
- NaN/negative/subnormal width solo assert is_some (f1 P3).
- `calc` tests no usan em ni producto (f1 P3).
- Mutation testing no ejecutado (plan §6.4).
- ASan/Miri no ejecutados (plan §6.3).
- Diferencial vs oráculos (html5ever/cssparser) solo en tests, no en CI continuo.

## 12. Backlog priorizado

### P0 (crash/security)
- P0-1 Fragment parser byte-slice + wipe Document (#1444/#1454) — `crates/html/src/tree_builder/fragment.rs`.
- P0-2 Worker index OOB por `__megi_worker` escribible (#1465) — ya fixed (PR #1490).
- P0-3 `Color::parse` char-boundary panic (#1445) — fixed (PR #1477).
- P0-4 UTF-8 byte slice en inline SVG current_color (#2374) — `crates/render/src/inline_svg/current_color.rs:66`.

### P1 (incorrectness)
- P1-1 CSS Nesting en cascada (#2321).
- P1-2 `@import layer/supports` (#2324).
- P1-3 Unidades `<length>` físicas/relativas (#2325).
- P1-4 `translate()` porcentajes (#2322).
- P1-5 `all: unset` + CSS-wide (#2323).
- P1-6 `@font-face unicode-range` (#2326).
- P1-7 `overflow-x/y` (#2327).
- P1-8 `prefers-reduced-motion` (#2328).
- P1-9 `@supports` validación (#2329).
- P1-10 `transform` animable (#2330).
- P1-11 Animaciones heredadas re-heredan (#2331).
- P1-12 (moved) `mask-image` multi-capa (#2332) — verify; código actual soporta gradientes/multi-capa.
- P1-13 flex-wrap: wrap-reverse (#2345).
- P1-14 display: contents anidado (#2346).
- P1-15 Grid named areas (#2347).
- P1-16 Absolute RTL (#2348).
- P1-17 flex-grow mínimos (#2349).
- P1-18 Script sin cierre en EOF (#2315).
- P1-19 Quirks system ID vacío (#2319).
- P1-20 insertBefore(nodo,nodo) (#2316).
- P1-21 Namespace attrs (#2317).
- P1-22 template textContent (#2320).
- P1-23 JPEG chroma upsampling (#2366).
- P1-24 WebP ALPH method 1 (#2368).
- P1-25 VP8 loop filter chroma (#2367).
- P1-26 SVG cascade specificity lista (#2362).
- P1-27 SVG child combinator `>` (#2363).
- P1-28 SVG text-anchor con shaping (#2364).
- P1-29 SVG stroke text por dilatación (#2371).
- P1-30 background-clip: text mask (#2361).
- P1-31 EXIF oracle circular (test) (#1461).

### P2 (perf)
- P2-1 Budget resets CSS selector si no StylePassScope.
- P2-2 Paint text letter/word-spacing (#2365).
- P2-3 Decoraciones por métricas de fuente (#2369).
- P2-4 Bidi/texto vertical (#2370).
- P2-5 Float O(F²) ya mitigado (verificar).
- P2-6 Global OnceLock caches permanentes (#1468/#1473/#1475).
- P2-7 Render doble con scripting (#1471).
- P2-8 Calc viewport default 1280×720 si no instalado (#1469).
- P2-9 getBoundingClientRect frozen (#1470).
- P2-10 Dividir crates >20 kLOC y archivos >500 LOC (ARCHITECTURE-FINDINGS §3-4).
- P2-11 Tests débiles (proptests vacuos, oráculos circulares) — F1.

### P3 (cosmetic)
- P3-1 `bidi.rs`/`features.rs` oversized (legacy).
- P3-2 `numeric_ranges.rs` sin ledger.
- P3-3 Overlay color packing / find offset (shell, #2382/#2383).
- P3-4 SVG raster golden byte-idéntico (ya).

## 13. Preguntas abiertas

1. ¿Se prioriza CSS propiedades faltantes (P1-*) antes que layout edge cases? Recomendación: CSS first (afecta render de todos los sitios).
2. ¿Se acepta nearest-neighbour chroma como "correcto suficiente" o se exige bilinear? (barra de renderizado pixel-perfect sugiere bilinear.)
3. ¿Se implementa texto vertical/rotado o se documenta como fuera de barra mínima? (F1 crítico vs informativo.)
4. ¿Se amplía el handle de NodeId a 16+ bits de generación para evitar ABA? (cambio ABI, alto costo.)
5. ¿Se ejecuta mutation testing (cargo mutants) sobre html/css/layout? Requiere disco/tiempo.
6. ¿Se mantiene `MAX_RULE_NESTING=32` o se aumenta para sitios reales con nesting profundo (Tailwind)? Verificar con corpus.
7. ¿Se añade budget de SVG raster (clip/mask) explícito? f2-assets lo menciona.

---

*Generado por auditoría Fase C. Sin cambios de código. Fuentes: docs/audit/findings/{f1,f2,wave2}, LINE_BY_LINE-RESULTS.md, código verificado en HEAD 411fbba1.*