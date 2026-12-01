# Inventario de Megi — Auditoría (Fase A)

> Generado mecánicamente el 2026-12-01 sobre HEAD `411fbba1` (branch `main`).
> Fuente: `crates/*/src/**/*.rs`. LOC = líneas totales del archivo (incl. blanks/comments).
> Regenerar con `python3 tools/...` (script ad-hoc en /tmp/inv.py). Sin cambios de código.

## 1. Resumen por crate

| Crate | Archivos .rs | LOC | pub fn | pub struct | pub trait | pub enum | pub mod | tests (#[test]) | unsafe | unwrap/expect | todo!/unimpl! | panic! |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bench | 17 | 3858 | 30 | 8 | 0 | 1 | 0 | 23 | 0 | 32 | 0 | 2 |
| browser | 199 | 45594 | 637 | 124 | 0 | 33 | 38 | 634 | 6 | 787 | 0 | 10 |
| core | 29 | 5773 | 82 | 12 | 0 | 4 | 3 | 103 | 0 | 60 | 0 | 4 |
| css | 158 | 35348 | 218 | 65 | 0 | 79 | 21 | 526 | 0 | 288 | 0 | 20 |
| display | 6 | 1508 | 20 | 7 | 0 | 3 | 2 | 12 | 0 | 3 | 0 | 9 |
| fonts | 25 | 5633 | 48 | 8 | 0 | 2 | 6 | 66 | 1 | 139 | 0 | 3 |
| html | 60 | 15475 | 63 | 9 | 1 | 5 | 7 | 125 | 0 | 78 | 0 | 1 |
| image | 86 | 16099 | 49 | 11 | 0 | 7 | 11 | 156 | 5 | 162 | 0 | 26 |
| js | 248 | 53348 | 205 | 52 | 1 | 17 | 12 | 725 | 4 | 1570 | 0 | 26 |
| layout | 125 | 26206 | 44 | 4 | 1 | 2 | 7 | 357 | 0 | 272 | 0 | 9 |
| megi-rune | 13 | 3300 | 70 | 5 | 0 | 1 | 0 | 46 | 0 | 38 | 0 | 0 |
| net | 141 | 35047 | 323 | 49 | 2 | 23 | 34 | 545 | 23 | 1417 | 0 | 18 |
| paint | 64 | 13072 | 26 | 1 | 0 | 0 | 3 | 258 | 0 | 131 | 0 | 4 |
| raster | 40 | 7302 | 41 | 4 | 0 | 0 | 4 | 35 | 0 | 18 | 0 | 3 |
| render | 187 | 36305 | 75 | 40 | 0 | 12 | 11 | 576 | 8 | 966 | 0 | 78 |
| sandbox | 3 | 371 | 7 | 1 | 0 | 1 | 0 | 6 | 0 | 0 | 0 | 0 |
| svg | 64 | 11855 | 34 | 5 | 0 | 1 | 0 | 164 | 1 | 105 | 0 | 3 |
| test_harness | 27 | 4948 | 53 | 16 | 0 | 3 | 15 | 31 | 1 | 38 | 0 | 9 |
| webview | 6 | 1505 | 20 | 3 | 0 | 5 | 0 | 9 | 0 | 47 | 0 | 0 |
| **TOTAL** | 1498 | 322547 | 2045 | 424 | 5 | 199 | 174 | 4397 | 49 | 6151 | 0 | 225 |

**Total crates**: 19 · **Total archivos .rs**: 1498 · **Total LOC**: 322,547 · **Tests**: 4,397.

## 2. Archivos > 500 LOC (a dividir antes de auditar, regla AGENTS §4)

| Archivo | LOC |
|---|---:|
| `crates/js/src/runtime/globals/features.rs` | 924 |

Total archivos >500 LOC: **1**.

## 3. Uso de `unsafe`

El plan exige `#![forbid(unsafe_code)]` en crates lib. Ocurrencias de la palabra `unsafe`:

| Crate | Ocurrencias |
|---|---:|
| bench | 0 |
| browser | 6 |
| core | 0 |
| css | 0 |
| display | 0 |
| fonts | 1 |
| html | 0 |
| image | 5 |
| js | 4 |
| layout | 0 |
| megi-rune | 0 |
| net | 23 |
| paint | 0 |
| raster | 0 |
| render | 8 |
| sandbox | 0 |
| svg | 1 |
| test_harness | 1 |
| webview | 0 |

## 4. Fuzz targets

Listado de targets en `fuzz/`:

- `fuzz/fuzz_targets/body_stream.rs`
- `fuzz/fuzz_targets/charset.rs`
- `fuzz/fuzz_targets/compression.rs`
- `fuzz/fuzz_targets/container_queries.rs`
- `fuzz/fuzz_targets/cookie_parse.rs`
- `fuzz/fuzz_targets/css_animation.rs`
- `fuzz/fuzz_targets/css_parse.rs`
- `fuzz/fuzz_targets/dom_mutate.rs`
- `fuzz/fuzz_targets/dom_tree.rs`
- `fuzz/fuzz_targets/exif_parse.rs`
- `fuzz/fuzz_targets/font_decode.rs`
- `fuzz/fuzz_targets/fonts_shape.rs`
- `fuzz/fuzz_targets/h2_push.rs`
- `fuzz/fuzz_targets/hpack_decode.rs`
- `fuzz/fuzz_targets/html_parse.rs`
- `fuzz/fuzz_targets/http_head.rs`
- `fuzz/fuzz_targets/image_decode.rs`
- `fuzz/fuzz_targets/ipc_response.rs`
- `fuzz/fuzz_targets/ipc_wire.rs`
- `fuzz/fuzz_targets/js_eval.rs`
- `fuzz/fuzz_targets/js_module.rs`
- `fuzz/fuzz_targets/layout_resolve.rs`
- `fuzz/fuzz_targets/layout_tree.rs`
- `fuzz/fuzz_targets/media_flac.rs`
- `fuzz/fuzz_targets/net_file_url.rs`
- `fuzz/fuzz_targets/net_surface.rs`
- `fuzz/fuzz_targets/net_url.rs`
- `fuzz/fuzz_targets/paint_display_list.rs`
- `fuzz/fuzz_targets/render_pipeline.rs`
- `fuzz/fuzz_targets/selectors.rs`
- `fuzz/fuzz_targets/svg_parse.rs`
- `fuzz/fuzz_targets/svg_path.rs`
- `fuzz/fuzz_targets/text_boundary.rs`
- `fuzz/fuzz_targets/webp.rs`
- `fuzz/fuzz_targets/woff2_decode.rs`
- `fuzz/src/lib.rs`

Total archivos .rs en fuzz/: **36**.

## 5. Dependencias del workspace

Ver `Cargo.toml` (workspace) y `Cargo.lock`. Dependencias prohibidas (html5ever, cssparser, taffy, etc.) se verifican en Fase B.

## 6. Estructura del repositorio (top-level)

- `AGENTS.md`
- `CHANGELOG.md`
- `CONTRIBUTING.md`
- `Cargo.lock`
- `Cargo.toml`
- `LICENSE`
- `LICENSE-APACHE`
- `LICENSE-MIT`
- `PROGRESS.md`
- `README.md`
- `SECURITY.md`
- `cliff.toml`
- `crates/`
- `deny.toml`
- `docs/`
- `fuzz/`
- `rust-toolchain.toml`
- `tests/`
- `tools/`
