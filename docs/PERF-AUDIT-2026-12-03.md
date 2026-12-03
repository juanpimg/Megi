# Auditoría de rendimiento y latencia de navegación (2026-12-03)

Este informe cierra la ronda abierta por `docs/PERF-AUDIT-2026-12-02.md` y el
plan `docs/superpowers/plans/2026-12-03-performance-audit-plan.md`. Todas las
cifras son **conseguidas** con los comandos que aparecen al final; no hay
estimaciones.

## Qué fallaba

El clic en un enlace de la portada de Rune llegaba al worker con la URL correcta,
pero el worker se quedaba dentro de `WebView::load`: rasterizaba el documento
completo (hasta 8192 px) antes de enseñar nada. La UI mantenía la página anterior
durante más de dos minutos y el usuario percibía “no hace nada”.

La segunda causa era de maquetación: en Wikipedia, las celdas anónimas de tabla
no aportaban ancho intrínseco, la leyenda dimensionaba la tabla flotante y la
exclusión resultante (842 px) dejaba el párrafo a 106 px. El documento medía
192 773 px y el artículo empezaba a 605 px.

## Resultados

### Navegación (release, 1264×675)

| Medición | Antes | Ahora | Comando |
|---|---:|---:|---|
| Primer viewport de Wikipedia | 11,7 s (native) / >2 min (Rune) | **1,91 s** | `cargo test --release -p megi-webview --test viewport_first_tests -- --ignored --nocapture` |
| Página completa de Wikipedia (raster 8192) | 16,1 s | **4,19 s** | ídem |
| Altura del documento | 192 773 px | **86 340 px** (bundled) | ídem |
| `#bodyContent` y | 604,8 px | **123,6 px** | probe de layout (system fonts) |
| `#mw4Q` (párrafo) | 106 × 2 783 px | **667 × 391 px** | ídem |

El primer frame ya se pinta sin esperar al raster completo; el resto llega en
segundo plano y se descarta si la navegación cambió (`NavSender.latest`). El
scroll queda bloqueado con el aviso “Preparando el resto de la página…” hasta que
la página está completa.

### Corpus offline (1280×800, release, 3 pasadas)

`python3 tools/perf_audit.py --fixtures --runs 3 --out /tmp/perf-fixtures.json`:

| Sitio | total p50 | total p95 | scripting p50 | fonts p50 | RSS pico |
|---|---:|---:|---:|---:|---:|
| `hn` | 39,3 ms | 42,7 ms | 0,1 ms | 3,4 ms | 33 MiB |
| `rust` | 57,1 ms | 66,0 ms | 32,4 ms | 2,6 ms | 40 MiB |
| `wikipedia` | 130,4 ms | 292,9 ms | 32,2 ms | 2,9 ms | 174 MiB |

La varianza de `wikipedia` (p95 293 ms) es el coste de una primera pasada en frío
de fuentes/imágenes del snapshot, no un bucle; el máximo fue 311 ms.

### Maquetación

Seis defectos, cada uno con su norma y su regresión:

| Defecto | Norma | Arreglo | Test |
|---|---|---|---|
| Celdas anónimas de tabla sin ancho intrínseco | CSS 2.1 §17.2.1 | `AnonymousTableRow`/`AnonymousTableCell` en `collect_intrinsic_widths` | `tables/content.rs::anonymous_cells_contribute_their_replaced_child_width` |
| La leyenda dimensiona la tabla flotante | CSS 2.1 §17.4 | las leyendas no contribuyen al ancho de su tabla | `float_tables.rs::a_floated_table_shrinks_to_its_cell_and_anchors_to_the_right_edge` |
| Exclusión de 842 px sobre una figura de 0 px | CSS 2.2 §9.5 | ancho intrínseco correcto → exclusión de 280 px | ídem |
| `clear: right` ignorado en flotantes | CSS 2.2 §9.5.2 | `place_float` baja al fondo de los flotantes del lado | `float_clear.rs::clear_right_stacks_a_second_float_below_the_first` |
| `minmax(0, 59.25rem)` fijo en su máximo | CSS Grid §12.6 | base en el mínimo y crecimiento hasta el límite | `grid/regressions.rs::a_spanning_item_does_not_grow_rows_it_shares_with_a_flexible_track` |
| Ítem que cruza filas intrínsecas y `1fr` reparte altura | CSS Grid §12.5 | no se reparte si el span incluye una pista flexible | ídem |

La captura del viewport (PNG live, no golden) pasó de
`9d5a92283f6520577e482d8d3957171d` a `25a9a8aded2014a733a1e01df01eb985`.

### Instrumentación

- `NavigationTimeline`: `Requested`, `DocumentReady`, `FirstFrame`,
  `FullPageReady`; visible en DevTools.
- `RenderStats.peak_rss_bytes` (`VmHWM` en Linux) en el JSON y en DevTools, con
  presupuesto de aviso de 100 MiB (`PerformanceBudget::check_rss`).
- `WebView::render_region(top, height)`: rasteriza una banda con el mismo layout
  de altura completa; sus píxeles coinciden con el recorte de `render_full_page`
  (`crates/webview/tests/scroll_band_tests.rs`). Rune la usa desde `Tab.bands` y
  `NavTarget::Region`; `stress::bands` cubre un salto a 9000 px y el descarte de
  bandas al navegar.
- Cache de scripts por realm (`megi-js`): `scripts_parsed`, `scripts_reused` en
  `RenderStats`; el mismo fuente y nombre se evalúa sin reparsear.
- `scripts_skipped`: scripts descartados por tamaño/tipo/fallo, visibles en el
  shell como “Parte de esta página no se ejecutó (script demasiado grande)”.

## Verificación

```bash
cargo fmt --all -- --check                      # 0
cargo clippy --workspace --all-targets -- -D warnings  # 0
cargo test --workspace -- --test-threads=1     # 4 678 passed, 0 failed, 3 ignored
cargo test -p megi-webview --test scroll_band_tests  # 2 passed
cargo test -p megi-js --test script_cache_tests       # 2 passed
cargo test -p megi-render --test script_admission_tests # 2 passed
cargo run --release -p megi-test-harness -- --summary  # Conformance gate: PASS
python3 tools/check_arch.py                    # OK
python3 tools/audit_coverage.py --check --strict # 0 pending
```

## Límites conocidos

- El raster inicial sigue limitado a 8192 px; Rune pide bandas al acercarse al
  borde (`Tab.bands` + `NavTarget::Region`) y conserva la altura real del
  documento. La primera banda puede esperar al render de página completa si el
  worker sigue ocupado.
- El botón `vector-toc-toggle` de Wikipedia ya mide 22 px: la causa era el
  espacio colapsable de los nodos `"\n\t"` midiéndose como texto (76 px) en
  `collect_intrinsic_widths`. CSS Text 3 §4.1.1 lo colapsa a un espacio y
  conserva el separador entre elementos en línea.
- La baseline del gate incluye `real-site/{hn,rust,wikipedia}` (3 pasadas,
  mediana por fila) y `bench_compare.py` los compara con el mismo umbral.
- `tools/update_coverage.py --check` falla por el sello de conformidad obsoleto
  (`check_conformance_freshness.py`: STALE), previo a esta ronda; el harness se
  ejecutó y dio PASS, pero el sello no se actualiza a mano.
- El test de frame animado de Rune es sensible a la carga: en paralelo puede
  superar 16,67 ms; en serie pasa. No se bajó el umbral.
