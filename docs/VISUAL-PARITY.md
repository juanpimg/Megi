# Paridad visual frente a otros motores

Este documento registra la comparación de Megi con **Google Chrome 157.0.8103.50**
sobre las instantáneas versionadas de sitios reales (`tests/fixtures/real-sites/`).
Es una medición de render, no una métrica de conformidad WPT.

## Metodología

1. Chrome headless, mismo viewport que Megi y sin scrollbar:
   ```bash
   google-chrome --headless=new --no-sandbox --disable-gpu --hide-scrollbars \
     --force-device-scale-factor=1 --window-size=1024,768 \
     --virtual-time-budget=3000 --screenshot=out-chrome.png \
     file:///home/jp/Megi/tests/fixtures/real-sites/example.html
   ```
   **`--headless=new` no es opcional.** El modo *headless* antiguo (sin `=new`)
   compone distinto: sobre `hn.html` produce otra maquetación (cuerpo de 993 px
   frente a 1009 px, fondo ligeramente distinto) y comparar sus capturas con las
   del modo nuevo da un 12,05 % de píxeles cambiados sin que Megi intervenga. Las
   referencias versionadas se capturaron con modo nuevo; cualquier referencia
   nueva debe usar exactamente las flags de arriba.

2. Megi, mismo viewport:
   ```bash
   ./target/debug/render tests/fixtures/real-sites/example.html out-megi.png \
     --width 1024 --height 768        # añadir --system-fonts para el modo de paridad
   ```
3. Comparación de los dos PNG con `python3 tools/visual_parity.py a.png b.png
   --json`: un píxel cuenta como *cambiado* si `max(|ΔR|,|ΔG|,|ΔB|) > 16`;
   además se registra la diferencia media absoluta de los tres canales y el
   bounding box de las diferencias. `--side salida.png` escribe una imagen
   lado a lado. Para un directorio con varias parejas,
   `python3 tools/visual_parity_report.py DIR --json salida.json --markdown salida.md`
   genera el informe completo. Ambas herramientas solo necesitan Pillow
   (`python3-pil`), no compilan Rust; sus tests son
   `python3 -m unittest tools.test_visual_parity tools.test_visual_parity_report`.

Las cifras de la tabla anterior están versionadas como baseline en
`tests/fixtures/visual-parity/baseline.json`. Para detectar regresiones sin
compilar:
`python3 tools/check_parity_baseline.py report.json` (tolerancia por defecto:
+0,5 puntos porcentuales y +1,0 de diferencia media). La propia baseline se
valida contra el manifiesto de sitios y su esquema con
`python3 tools/check_parity_schema.py`. La tabla de este documento se comprueba
contra la baseline mediante `python3 tools/check_parity_docs.py`. El registro de
todos estos artefactos en el ledger se comprueba con
`python3 tools/check_parity_ledger.py`, y que la lista de artefactos declarada
esté completa con `python3 tools/check_parity_inventory.py`.

Las capturas usadas para estas mediciones están bajo `/tmp/opencode/compare-out/`
(temporales, no versionadas); la herramienta y su metodología sí están versionadas.

> **Pendiente de remedir (#2447):** las cifras publicadas y la baseline se
> obtuvieron con la métrica anterior (`convert("L")`, luminancia), que
> subestimaba cambios en un solo canal. Desde la corrección de
> `tools/visual_parity.py`, el criterio es `max(|ΔR|,|ΔG|,|ΔB|) > 16`, como
> describe esta metodología. Al no estar versionadas las parejas PNG, la baseline
> no puede recalcularse de forma verificable: estos números se conservan como
> registro histórico y **no son comparables** con una medición nueva. Para
> republicarlos hace falta regenerar ambas capturas y ejecutar
> `python3 tools/visual_parity_report.py DIR --json ... --markdown ...` con el
> par Megi/Chrome del mismo commit.

## Resultados (1024×768, % de píxeles cambiados / diferencia media RGB)

| Sitio | Línea base | Tras `system-ui` + pistas legacy | Con `--system-fonts` |
|---|---:|---:|---:|
| example.com | 1,04 % / 1,354 | **0,92 % / 1,246** | 0,92 % / 1,246 |
| rust-lang.org | 12,02 % / 11,802 | 12,02 % / 11,802 | **10,78 % / 10,331** |
| news.ycombinator.com | 20,61 % / 29,686 | **19,97 % / 20,909** | **17,39 % / 18,653** |
| Wikipedia | 5,31 % / 5,256 | 5,31 % / 5,256 | **4,88 % / 4,911** |

Cambios que produjeron estas mejoras (todos en `main`):

- `bc7b61d3` — `system-ui`/`ui-sans-serif` se resuelven a la fuente por defecto del
  sistema (Noto Sans en Linux), como en Chrome. `example.com` pasa de 4 líneas de
  texto a 3, igual que el motor de referencia.
- `7c2f3a05` — pistas presentacionales HTML legacy: `bgcolor`, `width` en `<table>`
  y centrado de tablas hijas de `<center>`. HN recupera la cabecera naranja y la
  tabla centrada al 85 %.
- `55afeae6` — orden de `SANS_FALLBACKS` alineado con fontconfig.
- `4244abbb` — modo opt-in `--system-fonts` de `megi-render`: usa
  `FontDatabase::new_with_bundled_and_system_fonts()` para layout y paint. El modo
  por defecto sigue siendo determinista y **ningún golden cambió** (md5 verificados
  antes y después para `basic.rgba`, `showcase/golden.png`, `canvas_full/golden.png`
  y `webgl_triangle/golden.png`).
- `37b3cbb1` — `font-family` inicial es la fuente estándar de Chromium
  (`Times New Roman`, que fontconfig resuelve a Liberation Serif), coherente con
  `getComputedStyle` de Chrome en lugar de `sans-serif`.
- `Liberation Serif` se incorpora a las fuentes *bundled*: las páginas que no
  declaran tipografía (HN, HTML plano, 68k.news) pedían una serif y el modo
  determinista las pintaba con la sans de último recurso, más ancha que la
  referencia. El gate `hn_visual_parity_tests` baja de MAE 17.393 a 16.140
  (límite 18.0); los goldens de `basic`/`showcase`/`canvas_full`/`webgl_triangle`
  no cambiaron entonces porque fijan su propia `font-family` (ver la viñeta
  siguiente para el cambio de la sans).

- `Liberation Sans` y `DejaVu Sans Mono` se incorporan a las *bundled* junto a
  `Liberation Serif` (misma licencia SIL OFL 1.1): Chromium en Linux resuelve
  `sans-serif` a Arial → Liberation Sans y `monospace` a DejaVu Sans Mono, así que
  el modo determinista ya no pinta la sans con la DejaVu Sans de último recurso
  (más ancha) ni el `pre`/`code` de la hoja UA con una fuente proporcional. Efecto
  medido contra capturas de Chrome del mismo fichero `file://` a 1024×768: el
  golden `rust_nav` pasa de 1.34 % a 1.25 % de píxeles distintos (media 1.786 →
  1.722), `phase4/basic` de 8.78 % a 6.76 % (media 8.663 → 5.661) y `showcase` de
  26.13 % a 25.14 % (media 24.471 → 22.459). Los tres goldens y `dsd_slot` se
  rebendicen con el comando documentado en cada test; `hn_visual_parity_tests`
  sigue en MAE 16.140 porque HN no declara tipografía y va por la serif.
- Las métricas verticales de fuente se redondean a píxel CSS entero, como hace
  Chromium (`SkScalarRoundToScalar`): Liberation Serif a 16 px da ascenso 14 +
  descenso 3 + interlineado 1 = 18 px de `line-height: normal`, no 18.398 px.
  Sumar fracciones desalineaba cada caja de línea y el texto denso acumulaba
  deriva vertical. Con esto la cabecera de HN mide 24 px como en Chrome, la
  tabla de historias empieza en y=42 y las filas separadoras de 5 px se
  respetan; la diferencia frente a Chrome baja de 16.01 % a **14.55 %** (media
  15.733 → 10.904). Los goldens `rust_nav`, `hn_title_mojibake`, `wiki_tabs`,
  `phase4/basic` y `showcase` se rebendicen tras verificar la mejora contra
  capturas de Chrome (media 1.722 → 1.687, 1.912 → 1.004, 0.945 → 0.771,
  5.661 → 3.08 y 22.459 → 22.424).
- La hoja UA deja de mentir sobre las tablas antiguas: se elimina el parche
  `table[cellspacing="0"] { font-size: 10px; line-height: 21px }` (compensaba la
  única sans ancha empaquetada) y el centrado de `<center>` pasa a ser
  `center > table, center > form > table`; como selector descendiente también
  centraba la tabla interna de HN y desplazaba ~200 px cada historia.
- CSS 2.2 §17.5.3: un `height` especificado en `<tr>` se usa como altura mínima
  (filas separadoras de HN), y una caja reemplazada con `display: block`
  (`is_block_level_replaced`) se trata como bloque en la construcción del árbol,
  sin el descendente de la línea base del strut.
- HTML §15.3.2: pistas presentacionales del elemento `<font>` (`color`, `face` y
  `size`). `size` se mapea a las palabras clave de CSS Fonts con el valor mínimo
  histórico (`1`→`x-small` 10 px … `7`→`xxx-large` 48 px), acepta valores
  relativos `+n`/`-n` respecto al 3 y se recorta a `1..=7`, igual que Chrome; el
  mapeo se verificó con `getComputedStyle` en Chrome headless. Efecto medido:
  `frogfind` baja de 4.68 % a 4.33 % (media 4.548 → 3.600) y la cabecera de
  `68k.news` deja de ser negra y de 32 px para pintarse verde a 48 px como en
  la referencia, pero su MAE empeora (13.50 % → 13.77 %) porque el resto de la
  página queda ~23 px más abajo; ver la discrepancia de abajo.

- Las imágenes que no se pueden mostrar ya no reservan una caja gris de
  300×150: un `<img>` roto se maqueta como lo hace Chrome (WHATWG HTML §4.8.4.3),
  con su texto `alt` participando en la línea y sin recuadro de reemplazo. La
  etapa de imágenes de `render` marca el fallo con `megi_layout::BROKEN_IMAGE_SIZE`
  (una talla negativa imposible para una imagen real) y el constructor del árbol
  convierte el elemento en una caja inline (o bloque, si el autor lo pide) cuyo
  contenido es el `alt`; el icono de 16 px de Chrome se reserva como un espacio
  `em` porque el pintor no tiene glifo para él. Las imágenes *diferidas* (fuera de
  la banda del viewport) o *recortadas* por el presupuesto siguen mostrando el
  marcador gris, porque de ellas solo se desconoce el tamaño, no fallan. Efecto
  medido sobre las 11 instantáneas con referencia de Chrome (`--no-network`):
  `wayland_fd` 18.09 % → **7.48 %** (media 19.411 → 5.564), `rust` 11.98 % →
  **7.35 %** (12.126 → 10.539), `nginx_docs` 9.85 % → **4.21 %** (7.472 → 4.387),
  `lua_manual` 13.12 % → **8.79 %** (11.985 → 10.580), `frogfind` 4.33 % → 2.71 %
  y `wikipedia_en` 4.39 % → 3.86 %; la prueba de paridad de HN contra Chrome baja su
  MAE de **16.140 a 11.184** (su logo `y18.svg` y su `s.gif` son imágenes rotas en la
  instantánea). `gnu_gdb`, `68k.news`, `openbsd_faq` y `example` no cambian porque sus
  diferencias dominantes no son imágenes rotas.

### Discrepancias conocidas

- **Modo quirks y el margen superior del primer hijo del `body`.** En documentos
  `BackCompat` (sin doctype, HTML 3.2 —el de `68k.news—` o HTML 4.01 Transitional
  sin identificador de sistema) Chrome *descarta* el margen superior del primer
  bloque en flujo del `body` cuando se colapsa fuera de la página (`h1` con
  `margin-top: 21.44px` computed pero pintado en y=0); el margen propio del `body`
  se conserva, y un segundo bloque o un margen declarado por el autor sí se aplica.
  Los documentos *standards* y *limited quirks* no descartan nada. Megi aplica
  ahora la misma regla en `crates/layout/src/quirks.rs` (solo para
  `QuirksMode::Quirks`): pone a cero el margen superior de la cadena de
  colapso de primer hijo bajo el `body`, sin tocar el del `body` ni la geometría
  posterior. Antes del cambio `68k_news` quedaba ~23 px más abajo que Chrome
  (13.77 % de píxeles cambiados, diff media 16.357) y ahora 13.26 % / 14.716
  con la banda de ink del encabezado alineada con Chrome (19–59 vs 18–59).

## Corpus completo (100 sitios, snapshot local de cada motor)

Medición del **2026-12-02** sobre las parejas versionadas: Megi renderiza el snapshot
de `tests/fixtures/real-sites/` con `target/release/render` y Chrome headless el mismo
fichero `file://`, viewport 1024×768, tiempo virtual 3 s, umbral `max(|ΔR|,|ΔG|,|ΔB|) > 16`.
Ambos motores cargan las mismas hojas locales, así que la comparación mide layout y pintado,
no red. Es la baseline de `tests/fixtures/visual-parity/baseline.json`, y la tabla se valida
contra ella con `python3 tools/check_parity_docs.py`.

| Sitio | entrada | % cambiados / diff media |
|---|---|---:|
| `example` | snapshot | 0.92 % / 1.246 |
| `arch_wiki` | snapshot | 4.16 % / 4.657 |
| `wiki_http2` | snapshot | 5.16 % / 5.333 |
| `wiki_jpeg_xl` | snapshot | 5.16 % / 5.333 |
| `wiki_quic_en` | snapshot | 5.16 % / 5.333 |
| `wiki_sandbox` | snapshot | 5.16 % / 5.333 |
| `wiki_tls_en` | snapshot | 5.16 % / 5.333 |
| `wiki_wasm` | snapshot | 5.16 % / 5.333 |
| `wikipedia_en` | snapshot | 5.16 % / 5.282 |
| `frogfind` | snapshot | 5.21 % / 5.250 |
| `wikipedia` | snapshot | 5.31 % / 5.256 |
| `zig_learn` | snapshot | 5.32 % / 4.764 |
| `semver_org` | snapshot | 5.52 % / 5.390 |
| `wiki_webassembly` | snapshot | 5.81 % / 6.348 |
| `wiki_dns` | snapshot | 5.82 % / 6.348 |
| `wiki_git` | snapshot | 5.82 % / 6.349 |
| `wiki_utf8` | snapshot | 5.82 % / 6.350 |
| `wiki_webrtc` | snapshot | 5.82 % / 6.350 |
| `wiki_avif` | snapshot | 5.83 % / 6.348 |
| `wiki_sqlite` | snapshot | 5.83 % / 6.351 |
| `wiki_tls` | snapshot | 5.83 % / 6.357 |
| `wiki_webp` | snapshot | 5.83 % / 6.351 |
| `wiki_css` | snapshot | 5.84 % / 6.393 |
| `wiki_png` | snapshot | 5.84 % / 6.364 |
| `wiki_sha2` | snapshot | 5.84 % / 6.361 |
| `wiki_tcp` | snapshot | 5.84 % / 6.369 |
| `wiki_http` | snapshot | 5.85 % / 6.402 |
| `wiki_linux` | snapshot | 5.85 % / 6.395 |
| `wiki_jpeg` | snapshot | 5.87 % / 6.390 |
| `wiki_quic` | snapshot | 5.87 % / 6.391 |
| `wiki_unicode` | snapshot | 5.89 % / 6.444 |
| `wiki_ipv6` | snapshot | 5.92 % / 6.444 |
| `wiki_html` | snapshot | 5.96 % / 6.481 |
| `netbsd_org` | snapshot | 9.26 % / 7.472 |
| `lua_org` | snapshot | 9.64 % / 5.166 |
| `erlang_org` | snapshot | 10.08 % / 13.603 |
| `openbsd_org` | snapshot | 10.58 % / 8.166 |
| `rust_bindgen` | snapshot | 10.62 % / 11.133 |
| `nginx_docs` | snapshot | 10.92 % / 8.976 |
| `postgres_about` | snapshot | 11.09 % / 9.571 |
| `redis_docs` | snapshot | 11.10 % / 9.228 |
| `rust_std` | snapshot | 11.58 % / 9.324 |
| `openbsd_faq` | snapshot | 11.68 % / 13.581 |
| `sqlite_about` | snapshot | 11.83 % / 9.962 |
| `rust` | snapshot | 12.02 % / 11.802 |
| `nginx_org` | snapshot | 12.10 % / 9.917 |
| `fedora_docs` | snapshot | 12.11 % / 14.334 |
| `sqlite_create_tbl` | snapshot | 12.83 % / 12.156 |
| `sqlite_json1` | snapshot | 13.10 % / 10.908 |
| `sqlite_testing` | snapshot | 13.20 % / 11.485 |
| `ziglang_org` | snapshot | 13.99 % / 19.235 |
| `68k_news` | snapshot | 14.14 % / 16.055 |
| `libsdl_org` | snapshot | 14.20 % / 13.694 |
| `sqlite_expr` | snapshot | 14.24 % / 14.769 |
| `debian_intro` | snapshot | 14.27 % / 17.063 |
| `alpinelinux` | snapshot | 14.32 % / 14.060 |
| `sqlite_cintro` | snapshot | 14.46 % / 12.639 |
| `lua_manual` | snapshot | 14.50 % / 13.834 |
| `postgres_docs` | snapshot | 14.93 % / 15.125 |
| `gnu_gdb` | snapshot | 15.16 % / 21.148 |
| `sqlite_wasm_doc` | snapshot | 15.58 % / 14.376 |
| `sqlite_wal` | snapshot | 15.99 % / 14.567 |
| `sqlite_features` | snapshot | 16.09 % / 16.590 |
| `nodejs_about` | snapshot | 16.26 % / 35.560 |
| `sqlite_speed` | snapshot | 16.36 % / 15.294 |
| `sqlite_datatype` | snapshot | 16.60 % / 15.709 |
| `sqlite_indexes` | snapshot | 16.65 % / 15.295 |
| `racket_lang` | snapshot | 17.21 % / 12.757 |
| `sqlite_arch` | snapshot | 17.27 % / 12.964 |
| `perfect_web` | snapshot | 17.29 % / 24.997 |
| `sqlite_fts5` | snapshot | 17.30 % / 16.228 |
| `sqlite_rtree` | snapshot | 17.72 % / 16.963 |
| `sqlite_atomic` | snapshot | 17.76 % / 16.873 |
| `sqlite_faq` | snapshot | 18.24 % / 16.051 |
| `openssh_com` | snapshot | 18.49 % / 11.765 |
| `openssl_org` | snapshot | 18.61 % / 10.341 |
| `sqlite_strict` | snapshot | 18.75 % / 19.781 |
| `sqlite_locking` | snapshot | 18.93 % / 18.709 |
| `sqlite_pragma` | snapshot | 19.49 % / 20.303 |
| `hn` | snapshot | 19.97 % / 20.909 |
| `postgresql_org` | snapshot | 20.42 % / 18.985 |
| `wayland_fd` | snapshot | 21.40 % / 23.658 |
| `torproject` | snapshot | 25.56 % / 19.289 |
| `llvm_org` | snapshot | 26.27 % / 30.497 |
| `tokio_rs` | snapshot | 28.04 % / 18.654 |
| `rust_async` | snapshot | 30.02 % / 74.334 |
| `rust_cargo` | snapshot | 30.02 % / 74.334 |
| `rust_edition` | snapshot | 30.02 % / 74.334 |
| `rust_embedded` | snapshot | 30.02 % / 74.334 |
| `rust_miri` | snapshot | 30.02 % / 74.334 |
| `rust_nomicon` | snapshot | 30.02 % / 74.334 |
| `rust_reference` | snapshot | 30.02 % / 74.334 |
| `rust_rustc` | snapshot | 30.02 % / 74.334 |
| `rust_rustdoc` | snapshot | 30.02 % / 74.334 |
| `debian_org` | snapshot | 33.36 % / 18.497 |
| `toml_io` | snapshot | 41.05 % / 102.395 |
| `haproxy_org` | snapshot | 48.13 % / 50.341 |
| `curl_se` | snapshot | 52.01 % / 73.833 |
| `signal_org` | snapshot | 54.31 % / 86.976 |
| `nixos_wiki` | snapshot | 91.53 % / 35.628 |

## Live vs snapshots

La versión live de `example.com` ya no es la página de una sola frase: incluye
texto en varios idiomas (árabe, chino, ruso, francés, español), un SVG inline y
más tipografía. Comparada con Chrome da `bbox (305,151,719,768)`, 49.927 píxeles
cambiados y diferencia media 6,58. Estructuralmente coincide, pero la paridad
pixel a pixel depende de shaping bidi/CJK y del hinting.

## Diferencias restantes (por nombre)

1. **Hinting/antialiasing de glifos**: incluso forzando la misma familia, el
   snapshot de `example.com` conserva un 0,89–0,92 % de píxeles distintos.
2. **Fuentes en SVG inline**: resuelto — `svg_assets::render` recibe la base de
   datos de la página (bundled, `@font-face` y, con `--system-fonts`, sistema).
3. **Imagen rota/placeholder**: Chrome muestra icono + texto alternativo
3. **Imagen rota/placeholder**: Chrome muestra icono + texto alternativo
   (`Rust Logo`); Megi pinta el bloque gris con un marco, un icono y, si el
   elemento tiene `alt`, el texto alternativo dentro de la caja.
4. **Controles de formulario**: resuelto — `paint/forms.rs` dibuja la flecha de
   divulgación del `<select>`.
5. **Legacy parcial**: `align`, `width`, `bgcolor`, `cellpadding`, `cellspacing`,
   `valign`, `body text`, `body link/vlink/alink`, `img align/border/hspace/vspace`
   y `table border/bordercolor` ya se mapean. Quedan otros colores de tabla
   antiguos.
6. **Shaping complejo**: bidi/CJK/árabe de la página live. El shaping de
   árabe/hebreo ya detecta la dirección RTL del primer carácter fuerte; quedan
   el hinting/antialiasing y el shaping avanzado de CJK/árabe.
7. **Sustitución tipográfica**: Chrome resuelve `Verdana`, `Helvetica`, `Arial`…
   con fontconfig y obtiene caras distintas por familia; Megi colapsa casi todas
   en la misma cara de reserva. Medido a 10 pt con la misma cadena, `Verdana` mide
   217 px en Chrome y 250 px en Megi. Es hoy la mayor fuente de diferencia en
   `hn`, `wikipedia`, `sqlite` y `daringfireball`.
8. **Ancho automático de tablas**: `pjrc_store` anida `<table width="100%">` con
   `cellspacing`; el hint se respeta en un caso mínimo, pero la tabla no llena el
   viewport en el render real. Sospecha: `border-collapse` o el ancho mínimo
   intrínseco del contenido (las celdas tienen `white-space: nowrap`).

## Por qué las instantáneas no pueden medir paridad real

Las instantáneas de `tests/fixtures/real-sites/` conservan las rutas absolutas de
las páginas de origen (`/static/styles/app_*.css`, `/static/images/…`). Bajo
`file://` esas rutas resuelven fuera del árbol (`file:///static/…`) y fallan, así
que **ninguno de los dos motores carga el CSS**: la comparación publicada arriba
mide dos renders *sin estilo*. Eso explica que `rust.html` quede en ~12 % cuando
la página publicada con su CSS se parece mucho más (5,18 % medido en vivo), y que
las diferencias se concentren en métricas de párrafo y lista (márgenes por
defecto del UA stylesheet) en lugar de en el diseño real.

Para no depender de las instantáneas, la medición de paridad se hace ahora sobre
las URLs vivas con `tools/live_parity.py`: mismo viewport (1024×768, factor de
escala 1, 3 s de tiempo virtual), captura de Megi con el binario release y de
Chrome headless, y el mismo criterio de píxel cambiado que
`tools/visual_parity.py`, más un mapa de calor 8×6 que localiza la región que
diverge.

```bash
cargo build --release -p megi-render
python3 tools/live_parity.py --out /tmp/live-parity \
    --json /tmp/live-parity/report.json --markdown /tmp/live-parity/report.md
python3 -m unittest tools.test_live_parity        # tests del propio medidor
```

Los resultados de la primera pasada live están en
[`REAL-SITE-VISUAL-AUDIT.md`](REAL-SITE-VISUAL-AUDIT.md#paridad-live-megi-vs-chrome),
ordenados del sitio que más diverge al que menos, con el PNG lado a lado de cada
uno en `/tmp/live-parity/<id>-side.png`.

## Cómo contribuir sin compilar

- Medir con `google-chrome --headless` + `Pillow` y publicar nuevas filas en la
  tabla anterior.
- Añadir fixtures HTML pequeños que aísplen una diferencia concreta y describir
  el comportamiento esperado con la regla correspondiente (CSS Images 3 §4.2,
  CSS Backgrounds 3 §2.5, HTML presentational hints).
- Revisar el código fuente con `deslop-please --allow .deslop-please.allow` y
  reportar hallazgos, sin necesidad de `cargo build`.
- Ejecutar los gates Python puros: `tools/check_arch.py`,
  `tools/check_docs_links.py`, `tools/audit_coverage.py --check --strict`.
