# Comparación visual Megi vs Chrome (2026-12-02, sesión autónoma)

Medición sin compilar: se reutilizan las capturas versionadas de Megi en
`docs/status/real-sites/*.png` y se captura Chrome 157 headless a 1024×768
(`--virtual-time-budget=3000`, sin scrollbar) sobre los mismos fixtures/URLs.
Comparación con `tools/visual_parity.py` (umbral por canal `max(|ΔR|,|ΔG|,|ΔB|) > 16`).

## Sitios con HTML fijo (fixtures) — comparación significativa

| Sitio | % píxeles cambiados | diff media RGB | cajas | bbox de diferencias |
|---|---:|---:|---:|---|
| example.com | 3,92 % | 4,041 | 30 797 | [305,151,719,752] |
| rust-lang.org | 31,01 % | 50,841 | 243 881 | [0,8,1024,768] |
| news.ycombinator.com | 15,81 % | 17,360 | 124 337 | [83,8,941,768] |
| es.wikipedia.org (Rust) | 9,11 % | 10,456 | 71 652 | [8,9,1006,768] |

Causas principales (según `docs/REAL-SITE-VISUAL-AUDIT.md`):

- **rust-lang.org (31 %)**: SVG inline se rasteriza a tamaño intrínseco (viewBox en px)
  porque las reglas CSS por tipo (`svg { width: 1em }`, `.fa-svg svg`) ya se transfieren
  vía `crates/render/src/inline_svg/css_declarations.rs`, pero el host style solo se
  resuelve cuando el pipeline pasa su `StyleCollection` (hojas externas). El modo
  `--system-fonts` tampoco cambia este caso.
- **HN (15,8 %)**: inflado vertical (~210 px/fila vs ~60 esperados), `.caches` y
  enlaces de dominio/autor apilados. Pendiente de layout de líneas.
- **Wikipedia (9,1 %)**: infobox y TOC apiñados, borde derecho cortado en x=1024.
- **example (3,9 %)**: diferencias de fuente (bundled vs sistema).

## Sitios live (24/25) — comparación ruidosa por deriva de contenido

Los diffs live son altos y en su mayoría reflejan cambios de contenido (noticias, ads),
no de render. Los casos con bbox completo (adafruit 78 %, cnn_lite 98 %, iana_tld 24 %,
phoronix 23 %, pjrc_store 28 %, spacejam 29 %) merecen revisión individual contra
captura Megi del mismo commit antes de atribuirlos a un bug de render.

Casos con diff acotado y probablemente de render (no de contenido):

- archlinux 24,1 % — logo (resuelto en #2447, url() contra la hoja), fecha superpuesta al titular.
- inter_fonts 24,5 % — titular desbordando columnas.
- rust_blog 18,3 % — cabecera.
- wikipedia_svg 19,0 % — texto legible, infobox apiñado.
- daringfireball 10,4 % — placeholder gris 425×48 (tope de imágenes).

## Acción tomada en esta sesión (sin compilar)

1. `DEFAULT_MAX_IMAGES` 256 → **512** (`crates/render/src/images/types.rs`). Reduce
   placeholders en páginas densas (daringfireball 659 refs) manteniendo el tope de
   bytes totales (32 MiB) y el ranking por cercanía al viewport.
2. Comparación documentada arriba; herramientas Python verdes (68 tests).

## Top-3 gaps de código pendientes (requieren compilación + tests)

1. SVG inline → `<img>` pierde selectores por tipo en hojas externas (rust_book, jim_nielsen).
2. Float `margin: -1.8em` negativo en archlinux (fecha sobre titular).
3. Tope de imágenes por página: subir a 1024 con presupuesto de bytes por sitio.
