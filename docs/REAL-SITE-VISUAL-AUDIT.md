# Auditoría visual de los sitios reales (2026-12-01)

El manifiesto [docs/status/real_sites.toml](status/real_sites.toml) pasó de 4 a 26
sitios y `tools/real_site_check.py` solo responde «cuántas cajas hay». Este
documento responde la pregunta que ese número no contesta: **¿el render se parece
a la página, o solo hay cajas?**

Cada veredicto se apoya en números de la display list o del DOM, no en
impresiones. Los PNG citados están versionados en
[docs/status/real-sites/](status/real-sites/) y se regeneran con la herramienta.

## Método

Dos pasadas con el mismo binario release, `--width 1024 --height 768 --json`, sin
`--system-fonts` (ver [defecto 2](#2-el-coste-fijo-de---system-fonts-domina-cualquier-medición)),
separadas por minutos y sin cambios de código entre ellas:

```bash
# métricas completas (element_count, imágenes, fuentes, SVG inline, tiempos)
target/release/render https://doc.rust-lang.org/book/ch01-00-getting-started.html \
    /var/tmp/sites/rust_book.png --width 1024 --height 768 --json

# veredicto PASS/DEGRADADO y artefactos versionados
PATH=/home/jp/.cargo/bin:$PATH TMPDIR=/var/tmp CARGO_FORK_AUTO_UPDATE=0 \
CARGO_BUILD_JOBS=2 nice -n 19 python3 tools/real_site_check.py --live --release
```

- Los JSON completos por sitio viven en `/var/tmp/sites/<id>.json` (no
  versionados, son salida intermedia); los PNG sí se versionan.
- El veredicto PASS/DEGRADADO sale de [docs/status/real-sites.json](status/real-sites.json),
  generado por la herramienta; la tabla de abajo usa los JSON completos.
- Un sitio se considera **estructuralmente correcto** si (a) todo el contenido
  visible del DOM tiene caja con tamaño > 0, (b) no hay solapes entre bloques
  hermanos, (c) no hay desbordamiento horizontal fuera del viewport y (d) no hay
  texto invisible sin revelado posterior.

### Advertencia sobre `display_items`

`display_items` cuenta cajas **generadas por layout**, no píxeles pintados. En
`iana_tld` son 18036 cajas para una página que se ve vacía bajo la cabecera,
porque el sitio declara `#rzdb-body #ddtable { visibility: hidden }` y la tabla
solo aparece cuando corre su JS. Es decir: `min_items` detecta «render vacío»,
no «render invisible». Cualquier umbral nuevo debe leerse con esa cautela.

## Medición de los 26 sitios

`el` = `element_count`, `di` = `display_items`, `img` = `images_loaded/failed`,
`fnt` = `fonts_loaded/failed`, `iSVG` = `inline_svgs`, `sf` = `scripts_failed`,
`ce` = `console_errors`, `css` = `css_bytes/1024`, `tot` = `timings_us.total`,
`w` = número de warnings.

| id | el | di | img | fnt | iSVG | sf | ce | css KB | tot s | w | veredicto |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| example | 11 | 16 | 1/0 | 0/0 | 1 | 0 | 0 | 0 | 1.00 | 0 | PASS |
| rust | 197 | 241 | 9/0 | 45/0 | 0 | 0 | 0 | 104 | 9.33 | 2 | DEGRADADO |
| wikipedia | 520 | 442 | 6/0 | 0/0 | 0 | 0 | 0 | 227 | 1.04 | 0 | PASS |
| hn | 778 | 2728 | 1/0 | 0/0 | 0 | 0 | 0 | 7 | 1.76 | 0 | PASS |
| kernel_docs | 315 | 1318 | 1/0 | 0/0 | 0 | 0 | 0 | 35 | 0.77 | 0 | PASS |
| gnu_coreutils | 809 | 581 | 0/0 | 0/0 | 0 | 0 | 0 | 17 | 0.89 | 0 | PASS |
| commonmark | 11696 | 161147 | 1/0 | 0/0 | 0 | 0 | 0 | 2 | 1.16 | 0 | PASS |
| rust_book | 109 | 408 | 10/0 | 11/0 | 10 | 2 | 2 | 48 | 0.93 | 5 | DEGRADADO |
| sqlite_lang | 1401 | 1027 | 136/4 | 0/0 | 139 | 0 | 0 | 7 | 3.18 | 7 | DEGRADADO |
| npr_text | 71 | 85 | 0/0 | 0/0 | 0 | 0 | 0 | 1 | 0.20 | 0 | PASS |
| cnn_lite | 223 | 328 | 0/0 | 0/0 | 0 | 0 | 0 | 192 | 0.18 | 0 | PASS |
| lobsters | 813 | 9759 | 26/0 | 0/0 | 1 | 0 | 0 | 47 | 2.87 | 2 | DEGRADADO |
| phoronix | 672 | 9021 | 30/0 | 1/0 | 0 | 0 | 0 | 13 | 3.18 | 7 | DEGRADADO |
| httpbin_forms | 43 | 71 | 0/0 | 0/0 | 0 | 0 | 0 | 0 | 0.55 | 0 | PASS |
| iana_tld | 27961 | 18036 | 64/1 | 5/1 | 1 | 0 | 1 | 152 | 4.16 | 8 | DEGRADADO |
| wikipedia_svg | 4673 | 8589 | 21/0 | 0/0 | 0 | 0 | 0 | 238 | 1.99 | 2 | DEGRADADO |
| archlinux | 330 | 298 | 5/0 | 0/0 | 0 | 0 | 0 | 22 | 1.20 | 2 | DEGRADADO |
| jim_nielsen | 115 | 63 | 10/0 | 0/0 | 10 | 0 | 0 | 29 | 1.33 | 4 | DEGRADADO |
| daringfireball | 864 | 2338 | 5/0 | 0/0 | 0 | 0 | 0 | 24 | 2.65 | 3 | DEGRADADO |
| rust_blog | 1753 | 888 | 6/0 | 45/0 | 0 | 0 | 0 | 102 | 9.99 | 2 | DEGRADADO |
| pjrc_store | 325 | 477 | 4/0 | 0/0 | 0 | 0 | 0 | 2 | 2.49 | 1 | DEGRADADO |
| adafruit | 460 | 3575 | 31/0 | 4/0 | 6 | 1 | 1 | 417 | 2.13 | 3 | DEGRADADO |
| inter_fonts | 3701 | 68283 | 0/0 | 42/2 | 0 | 1 | 0 | 53 | 3.06 | 2 | DEGRADADO |
| wiby | 26 | 17 | 1/0 | 0/0 | 0 | 0 | 0 | 0 | 0.85 | 0 | PASS |
| suckless | 514 | 7345 | 2/0 | 0/0 | 0 | 0 | 0 | 1 | 0.86 | 0 | PASS |
| spacejam | 118 | 32 | 12/0 | 0/0 | 0 | 0 | 0 | 1 | 2.46 | 5 | DEGRADADO |

Reparto: **11 PASS / 15 DEGRADADO / 0 PÁGINA EN BLANCO / 0 ERROR**. El suelo de
cajas nunca dispara (el mínimo medido es `wiby` con 17 y su umbral es 5): lo que
degrada son los presupuestos de tiempo y los avisos de recursos, no la estructura.

## Veredicto estructural por sitio

### Correctos

- **spacejam** — el splash de 1996 se reproduce entero (logo SPACEJAM y los 10
  planetas). 118 elementos frente a 32 cajas no es un fallo: la página son
  imágenes dentro de `<map>`/`<area>`. Degrada solo por presupuestos de tiempo.
- **kernel_docs**, **gnu_coreutils**, **commonmark**, **npr_text**, **cnn_lite**,
  **httpbin_forms**, **wiby**, **suckless** — 0 warnings y `scripts_failed`/
  `console_errors`/`images_failed` en 0. `commonmark` sostiene 161147 cajas en
  1,16 s; `npr_text` y `cnn_lite` demuestran que sin CSS no se pierde contenido.
- **wikipedia** / **hn** / **example** — siguen correctos en esta pasada (los dos
  primeros estaban DEGRADADO en la línea base versionada: varianza del host, no
  regresión).

### Defectuosos, con evidencia

- **rust_book** (109 el → 408 cajas): catástrofe visual. Cuatro iconos `<svg>`
  de mdBook (`viewBox="0 0 448 512"`, pensados a `1em` = 16 px por
  `general-e96d0476.css:288 .fa-svg svg { width: 1em; height: 1em }`) se pintan a
  320–640 px y ocupan el viewport; el texto queda fuera de pantalla. Ver
  [defecto 1](#1-svg-inline-se-convierte-en-img-y-pierde-el-css-por-selector-de-tipo).
- **iana_tld** (27961 el → 18036 cajas): la tabla de 1511 filas existe en el DOM y
  en layout, pero está `visibility: hidden` hasta que DataTables la revela; el JS
  aborta (`timer callback failed`) y la página queda en cabecera + intro + banda
  vacía `min-height: 450px`. Prueba de que el layout no es el culpable: el
  `<table id="ddtable">` extraído a `/var/tmp/iana_table_full.html` con las mismas
  dos hojas se pinta con 16748 cajas y filas visibles.
- **adafruit** (460 el → 3575 cajas, 417 KB de CSS): el menú móvil se expande
  encima del contenido, aparecen dos cajas negras y las tarjetas de producto se
  solapan; `adafruit_shop.min.js` lanza `TypeError: not a callable function` en
  `getPossibleImpressions` y el DOM queda a medio revelar.
- **lobsters** (813 el → 9759 cajas): contenido íntegro pero inflado en vertical —
  3 historias en 768 px (≈210 px por fila frente a ≈60 esperados); `.caches` y
  los enlaces de dominio/autor se apilan en líneas propias.
- **sqlite_lang**: los 139 diagramas SVG inline se rasterizan bien, pero la barra
  superior muestra «PurchaSearch»: el enlace *Purchase* y el formulario *Search*
  se solapan (cajas inline en `#fmenu`). 4 diagramas se pierden como
  `data:image/svg+xml`.

  **Actualización (2026-12-01)**: corregido el truncado. El tope global de
  `megi-core` para un valor de atributo era 64 KiB y cortaba en seco el
  `src="data:image/svg+xml;base64,…"` sintético (los pikchr de sqlite rondan
  50 KiB de markup → ~67 KiB en base64). El tope es ahora 2 MiB, suficiente para
  el máximo de 1 MiB de markup inline más su expansión base64. Render local de
  `lang_select.html`: `inline_svgs=139`, `svgs_rendered=23`,
  `images_loaded=139`, `0` avisos `skipping image data:image/svg+xml` (antes
  `135/22` y 4 avisos). Regresión en
  `crates/render/tests/inline_svg_tests.rs::large_inline_svg_data_url_is_not_truncated`
  y en `crates/core/src/unit_tests/arena_traversal.rs::large_data_url_attribute_values_are_kept`.
- **archlinux** (330 el → 298 cajas): falta el logo de la cabecera. `navbar.css`
  declara `--archnavbar-logo: url("archlogo.svg")`; el motor resuelve ese `url()`
  contra la URL del documento (`https://archlinux.org/archlogo.svg` → **404
  text/html**, 3616 B) en vez de contra la hoja que la declara (la buena,
  `https://archlinux.org/static/archlinux_common_style/archlogo.svg` → 200
  `image/svg+xml`, 10609 B). Además la fecha de la noticia se superpone al titular
  (`archweb.css:432-436 #news .timestamp { float: right; margin: -1.8em .5em 0 0 }`).

  **Actualización (2026-12-01)**: el `url()` relativo ya se resuelve contra la hoja
  que lo declara (`crates/render/src/pipeline/css_urls.rs`), no contra el documento.
  Render release de `archlinux.org`: `background_images_loaded=1`,
  `background_images_failed=0`, sin el aviso de formato desconocido. Regresión en
  `crates/render/tests/external_css_url_tests.rs` y fixture
  `tests/fixtures/render/external_css_url/`.

  **Re-ejecución live (2026-12-01)**: `archlinux.org` ya no emite el aviso de
  `archlogo.svg`; quedan `total 4151 ms`, `styles_pre_script 360 ms` e
  `images 552 ms`. La propia re-ejecución de `rust-lang.org` destapó un pánico
  del rewriter al cortar los primeros cuatro bytes de una cadena UTF-8
  (`U+201C` antes de `url()`); corregido con `as_bytes().get(..4)` y regresión
  `a_unicode_character_before_url_does_not_split_inside_utf8`.
- **jim_nielsen** (115 el → 63 cajas): el contenido está, pero solo se ven 3-4
  entradas y la lupa se monta sobre el borde inferior del campo de búsqueda;
  4 warnings de `virtual-time budget exhausted`.
- **inter_fonts** (3701 el → 68283 cajas): el titular «The Inter typeface family»
  desborda sobre las dos columnas de texto y la muestra de glifos se solapa
  consigo misma; `glyph-inspector.js` no termina (`top-level await`).
- **daringfireball**: tema oscuro correcto, pero hay una caja gris de 425×48 px
  donde iba una imagen: el sitio referencia 659 imágenes y el motor corta en 500.
- **wikipedia_svg**: el texto del artículo se lee; el infobox y el TOC se apiñan y
  el borde derecho queda cortado en x=1024 («v · t e»).
- **phoronix**, **pjrc_store**, **rust**, **rust_blog** — sin defecto estructural
  demostrado; degradan por presupuestos (`fonts` 7461/7732 ms, `images`,
  `virtual-time`).

## Top-5 defectos (por número de sitios afectados)

### 1. `<svg>` inline se convierte en `<img>` y pierde el CSS por selector de tipo

`crates/render/src/inline_svg.rs:1-31` documenta el diseño: cada `<svg>` de nivel
superior «se reemplaza por un `<img>` HTML que conserva `class`, `id`, `style`,
`width`, `height`, `alt`, `role`, `title`, `aria-*` y `data-*`». El problema es lo
que **no** conserva: al ser un `img`, ninguna regla del autor cuyo selector nombre
el tipo `svg` vuelve a aplicar — ni `svg { … }`, ni `.fa-svg svg`, ni `svg.icon`.
El tamaño pasa a ser el intrínseco del recurso (`crates/render/src/svg_assets.rs:11-17`,
300×150 por defecto; con `viewBox`, las unidades del viewBox como píxeles).

Repro mínimo (release, 1024×768) sobre un `<svg viewBox="0 0 100 50">` con un
rectángulo rojo:

| variante | tamaño pintado | ¿CSS aplicado? |
| --- | --- | --- |
| `svg { width: 1em; height: 1em }` | 100×50 | no |
| `.fa-svg svg { width: 1em }` (clase entre comillas o sin ellas) | 100×49 | no |
| `svg { margin-left: 40px }` / `svg { display: block }` / `svg { max-width: 60px }` | ignorado (x0=0) | no |
| `<svg style="width: 20px; height: 10px">` | 20×10 | sí (estilo en línea) |
| `<svg width="24" height="12">` | 24×12 | sí (atributo de presentación) |
| sin CSS | 100×50 | — |

Afectados hoy: 6 sitios con `inline_svgs > 0` (`sqlite_lang` 139, `rust_book` 10,
`jim_nielsen` 10, `adafruit` 6, `iana_tld` 1, `lobsters` 1). El caso destructivo
es `rust_book`; en `jim_nielsen` explica la lupa descolocada.

### 2. El coste fijo de `--system-fonts` domina cualquier medición

Con `--system-fonts`, un documento trivial (`data:text/html,<h1>hi</h1>`) pasa de
18,2 ms a 4096,5 ms, y **todo** el incremento cae en `layout` (1,5 ms → 4049,8 ms)
con el warning `performance budget: total 4088 > 3s`. No depende de la página
(`text.npr.org`: `layout` 4091 ms con la opción, 663 ms sin ella).

Causa: `crates/render/src/pipeline/final_stage.rs:177-179` arranca el cronómetro de
`layout` y acto seguido pide `loaded_webfonts.database.identity_digest()`;
`crates/fonts/src/db/load.rs:28-50` hashea el nombre PostScript, las familias y
**todos los bytes** de cada cara (`for byte in data.iter() { mix(...) }`). Con las
1246 caras del sistema (776 MB en `/usr/share/fonts`) eso es trabajo O(bytes) del
host entero, cronometrado como si fuera layout de la página. Construir la base solo
cuesta ~26 ms (`crates/render/src/webfonts.rs:193-196`). Consecuencia práctica:
cualquier comparación de `total` o `layout` con `--system-fonts` mide el host.

**Actualización (2026-12-01)**: corregido. El digest ya no abre ni mapea cada
fichero de fuente: las caras con `Source::File`/`SharedFile` aportan su ruta y
`(len, mtime)` (una llamada `stat`, sin leer bytes); solo las caras en memoria
—bundled y `@font-face`— siguen aportando la muestra de bytes de #1218. Medición
release con `data:text/html,<h1>hi</h1>`, 800×600, tres ejecuciones en caliente:

```text
sin --system-fonts: total 35,8 / 36,4 ms · layout 0,4 ms
con --system-fonts: total 313,7 / 312,5 ms · layout 26,2 / 26,3 ms
                    fonts 254,7 / 255,7 ms
```

El `layout` baja de **4096,5 ms a ~26 ms** (×155) y el PNG es byte-idéntico entre
ejecuciones (`sha256 f2b8e932…`). Regresión en
`crates/fonts/src/db/tests.rs::file_backed_faces_change_the_digest_without_reading_their_bytes`.

**Actualización 2 (2026-12-01, índice persistente)**: el escaneo en frío ya no
lee y parsea 993 MB de fuentes en cada proceso. `crates/fonts/src/db/font_cache.rs`
guarda los `FaceInfo` en `$XDG_CACHE_HOME/megi/system-fonts.idx` (o
`$HOME/.cache`; `MEGI_FONT_CACHE` lo sobrescribe) y los revalida con un
fingerprint de rutas + `(len, mtime)` + directorios/configs de fontconfig. Un
acierto registra las caras desde el índice; solo los ficheros de las familias
que la página usa se abren después, para medir texto. Medición release con
`data:text/html,<h1>hi</h1>` y las 2.920 fuentes del host expulsadas de la page
cache con `posix_fadvise(DONTNEED)`:

```text
sin índice:  fonts 14484,4 ms · layout 44,9 ms · total 14617,9 ms
con índice:  fonts   105,5 ms · layout 42,0 ms · total   178,2 ms
```

PNG byte-idéntico (`sha256 f2b8e932…`). El precio es que **la primera** ejecución
tras instalar Megi (o tras cambiar una fuente) construye el índice y paga el
escaneo completo; las siguientes arrancan en frío sin leer las 2.920 fuentes.
La invalidación y el round-trip están cubiertos por
`crates/fonts/src/db/font_cache.rs`, tests `round_trip_preserves_faces_and_rejects_a_changed_tree`
y `corrupt_or_truncated_cache_is_rejected`.

### 3. Topes de imágenes por página (500 / 256)

Los recortes `images` aparecen en 8 sitios y son visibles: `daringfireball` deja
una caja gris de 425×48 px (659 referencias), `adafruit` cajas negras,
`wikimedia`/`wikipedia_svg` pierde fondos (`backgrounds 632 > 500`). `iana_tld`
declara 4816 imágenes; el tope histórico de 64 se elevó a **256** en
`7d36050e` para no recortar páginas densas (github 86, clarin 171), y el aviso
ahora dice `loading only the 256 nearest to the viewport (cap)`. La tabla de
1511 filas sigue oculta por el fallo de DataTables (defecto 5), así que los
iconos recortados no son visibles.

#### 3bis. El tope elige por visibilidad, no por orden del DOM (2026-12-01)

El recorte ya no corta por orden de aparición. Cuando `image_reference_bound(&document)
> max_images`, el pipeline hace **un único layout provisional** (sin tamaños de
imagen: `replaced_sizes: None`) y ordena los candidatos por la distancia entre su
caja y el viewport —primero los que lo intersectan, luego los más cercanos— con el
índice en el documento como desempate final. Es el criterio con el que un navegador
decide qué `loading="lazy"` baja ([WHATWG HTML §4.8.4.3.6](https://html.spec.whatwg.org/multipage/images.html#distance-from-the-viewport),
distancia desde el viewport) sobre la geometría de [CSS 2.2 §9.9](https://www.w3.org/TR/CSS22/visudet.html#containing-block-details).
La clave de orden termina en el índice del documento, así que el conjunto cargado es
**determinista** para un documento y un viewport dados, y sigue acotado por
`max_images` / `max_inline_svgs` (recuento de peticiones) y por
`max_total_image_bytes` / `max_total_decoded_pixels` (memoria); ningún presupuesto
sube.

Código: `crates/render/src/images/priority.rs` (`rank`, `laid_out_rects`),
`crates/render/src/images/sources.rs` (`collect_responsive_image_sources_for_viewport`,
`image_reference_bound`), `crates/render/src/pipeline/resources.rs` (layout
provisional) y `crates/render/src/images/load.rs` (aviso
`page references N images; loading only the M nearest to the viewport (cap)`).

**Separación de presupuestos (2026-12-01)**: `image_reference_bound` devuelve
`ImageReferenceBound { real, synthetic }`. El layout provisional solo se paga si
`real > max_images` o `synthetic > max_inline_svgs`; antes el total mezclaba
ambos y una página con 300 `<svg>` inline más dos `<img>` reales gastaba el
layout de geometría aunque el pase de inline-SVG ya hubiera recortado las
sintéticas a 256. El fixture
`tests/fixtures/render/many_inline_svgs.html` lo fija: `inline_svgs=256`,
`inline_svgs_capped=44`, `images_loaded=258` (256 sintéticas + 2 reales),
`images_capped=0`, sin aviso de recorte de imágenes reales. El test unitario
`real_images_and_inline_svg_replacements_count_against_different_budgets`
comprueba además que `needs_geometry(256, 256)` es falso con esas cuentas.
Medición local debug del mismo HTML antes/después: `images` 122,5 → 31,9 ms y
`total` 1.491,8 → 561,7 ms, con `inline_svgs=256`, `images_loaded=258` e
`images_capped=0` idénticos; el único cambio es que ya no se construye el árbol
provisional.
Tests: `crates/render/tests/image_priority_tests.rs` (mantiene la visible y descarta
las de `top:2000px`; raster idéntico en dos pasadas; página que cabe en el
presupuesto carga las 3) y las 5 pruebas unitarias de `priority.rs`.

**Reproducción del tope 64 (2026-12-01)**: el fixture
`tests/fixtures/render/image_priority_64.html` declara 70 referencias: seis rojas
fuera del viewport primero en el DOM y 64 azules visibles después. Con
`max_images = 64`, `a_64_reference_cap_keeps_every_visible_image` obtiene
`images_loaded=64`, `images_capped=6`, cero placeholders visibles y un raster
byte-idéntico en dos pasadas. Es el caso que el orden de documento fallaba:
gastaba seis slots en las imágenes de `top:5000px` y dejaba seis huecos visibles.

Medición 1024×768, mismo host, binario release del 2026-12-01 (`before` = `main`
`0f268c0`, `after` = este cambio), una pasada de cada uno sobre el mismo
contenido. La columna `imágenes` se midió con el tope 64 vigente entonces; el
default es 256 desde `7d36050e` y el criterio de ranking no cambió:

| sitio | imágenes | capped | bytes | cajas | md5 antes | md5 después | px placeholder |
|---|---|---|---|---|---|---|---|
| `daringfireball` | 5 | 0 | 600970 | 2338 | `994ede509988a11394cf468486ee9257` | idéntico | 20400 |
| `iana_tld` | 64 | 4752 | 37384 | 18036 | `73b7363f4b689cf803756e36318214f9` | idéntico | 11 |
| `adafruit` | 31 | 0 | 1298762 | 3566 | varía por petición | varía por petición | 54–70 |
| `wikipedia` (Main Page) | 23 | 0 | 306548 | 1900 | `beb4db38d2687aba93e9df60bacafb58` | idéntico | 15 |
| `wikimedia` | 16 | 0 | 191231 | 80 | `13e10d7ddb0c7fcc4095c3e21616ae35` | idéntico | 0 |

Lectura honesta de la tabla:

- **En los tres sitios exigidos el tope no ocultaba nada visible a 1024×768.** Con
  el criterio nuevo el PNG sale byte a byte idéntico (md5 igual) porque en `iana_tld`
  los 64 iconos más cercanos al viewport *son* los 64 primeros del DOM (tabla en
  orden) y porque el resto de la tabla no se pinta. La ganancia se prueba con el
  fixture, no con estos PNG; lo que sí se prueba aquí es que no hay regresión visual
  y que ningún presupuesto cambió.
- `adafruit` cambia de md5 entre **dos pasadas del mismo binario** (rotador de
  producto: `images_loaded` y `element_count` también bailan), así que su fila no
  atribuye nada a este cambio.
- La caja gris de 425×48 px de `daringfireball` **no es un recorte de imágenes**: la
  página declara 5 `<img>` y carga 5 (`images_capped=0`); la caja está en
  (374, 409) y su ancho es el 66 % del contenedor de
  `<input name="q" type="text" style="margin-right: 8px; width: 66%;">`. Es un
  control de formulario pintado por la ruta de *replaced elements*
  (`crates/paint/src/painter/images.rs` emite `DisplayItem::SolidColor` con
  `IMAGE_PLACEHOLDER` cuando no encuentra bitmap). El defecto 3 estaba mal
  atribuido en esa fila; el arreglo real es del pintor, no del tope.
- `iana_tld` sí gasta el presupuesto (4752 referencias descartadas) pero sus iconos
  recortados **no son visibles**: la tabla queda `visibility: hidden` porque
  DataTables lanza (defecto 5). Cargar los 4816 costaría ≈2,9 MB y ≈10 s
  (2,2 ms de rasterizado SVG por icono medidos), así que subir `DEFAULT_MAX_IMAGES`
  «a ojo» sería pagar latencia por píxeles que nadie ve; el tope de recuento es una
  cota de peticiones/CPU, no de memoria.
- Coste del criterio: el layout provisional solo se paga cuando el tope muerde. En
  `iana_tld` `timings_us.images` pasa de 151930 a 642658 (+490 ms de un render de
  ≈5 s, 27961 elementos); en `daringfireball`, `wikipedia` y `wikimedia` el
  presupuesto no se agota, no hay layout provisional y solo cambia el ruido de
  medida del host.

### 4. Fuentes web: de una petición por cara en serie a oleadas acotadas

`crates/render/src/webfonts.rs:204` recorre las caras con un `for` y llama a
`loader.load_checked(&url, true)` (línea 272) **una vez por cara**, esperando cada
respuesta antes de pedir la siguiente; existe un cargador por lotes sin usar,
`pub fn load_many_checked(&mut self, requests: &[(&Url, bool, bool)]) -> Vec<Result<Arc<Resource>, LoadError>>`
en `crates/net/src/loader/core.rs:201`. Con ~190 ms de TTFB por fichero medidos
desde este host (`curl` a los `woff2` de `blog.rust-lang.org`: `time_appconnect`
0,034 s, `time_starttransfer` 0,185–0,216 s), 45 caras son 7461 ms en `rust` y
7732 ms en `rust_blog` — el 80 % del render de esas dos páginas. Además el tope de
8 MiB por fuente descarta `NotoSans-Japanese` de `iana_tld` (9586480 B), y en
`inter_fonts` las 42 caras (5,8 MB) cuestan 1929 ms.

**Actualización (2026-12-01)**: corregido en `262d8a9c`. `crates/render/src/webfonts_fetch.rs`
planifica todos los candidatos `src` y pide **oleadas de hasta 12 caras** por
`ResourceLoader::load_many_checked`; el registro sigue recorriendo las caras en
orden de declaración, así que el PNG no depende del orden de llegada. Medición
del commit (release, 1024×768, mediana de cinco pasadas): `www.rust-lang.org`
`fonts` 818,9 → 479,9 ms (×1,71) y `blog.rust-lang.org` 919,7 → 465,8 ms
(×1,97), con `fonts_loaded`/`font_bytes`/md5 idénticos. El tope por fuente pasa
a 16 MiB (mitad del presupuesto de página de 32 MiB), así que
`NotoSans-Japanese` ya entra.

La medición local reproducible está en
`crates/render/tests/webfont_batch_tests.rs`: servidor HTTP en `127.0.0.1` con
120 ms de latencia por respuesta; 8 caras cargan en una oleada (pico ≥4, menos
de la mitad de la latencia serial), 45 caras —el caso de rust-lang— terminan en
menos de la mitad del coste serial, 20 caras nunca superan
`MAX_BATCH_CONCURRENCY=12`, los fallos avisan en orden de declaración y una cara
de 9,6 MB ya se registra. `cargo test -p megi-render --test webfont_batch_tests`
→ **6 passed**. La nota antigua de
[`REAL-SITE-STYLE-BUDGET.md`](REAL-SITE-STYLE-BUDGET.md) que describe el
prefetch de 45 URLs como neutral se refiere a otro experimento (pedir todo de
golpe, 8,62 s); no invalida la planificación por oleadas.

### 5. JS incompleto: contenido oculto u hojas de estilo recortadas

12 avisos `virtual-time budget exhausted` en 3 sitios y `TypeError` en 3 más. El
efecto no es cosmético: `iana_tld` mantiene su tabla en `visibility: hidden` hasta
que DataTables termina (nunca termina), `adafruit` deja el menú expandido encima
del contenido, `jim_nielsen` corta la lista en 3 entradas y `spacejam` pierde sus
temporizadores de 1996. Relacionado: 7 sitios avisan de
`styles_pre_script > 200 ms` (`daringfireball` 1090 ms, `rust_blog` 658 ms), que es
coste de cascada del motor, no latencia de red — ver
[REAL-SITE-STYLE-BUDGET.md](REAL-SITE-STYLE-BUDGET.md).

## Sitios descartados

Se midieron ~60 candidatos; estos no entraron al manifiesto:

- **Solo JS / sin contenido sin scripts**: `100r.co` (2 elementos, 5 cajas: el
  documento es un loader).
- **Autenticación o muro**: `tindie.com` y `raspberrypi.com` (403),
  `store.steampowered.com` (carrito y edad), `shop.rust-lang.org` (DNS NXDOMAIN).
- **TLS inválido**: `info.cern.ch` (certificado caducado).
- **Tiempo de espera de red**: `bettermotherfuckingwebsite.com`.
- **Demasiado degradados para aportar señal**: `olimex.com` (13,0 s / 9 scripts
  fallidos), `mouser.com` (31 elementos: página anti-bot), `reichelt.de`
  (8,5 s, 6 fuentes fallidas), `sparkfun.com` (11,4 s, 48 fuentes fallidas),
  `arduino.cc` (10 scripts, `href is not defined`), `neocities.org` (12,1 s).
- **Duplicados de categoría ya cubierta**: `mdn_table`/`mdn_grid`,
  `rfc9110`, `w3_html52`, `postgres_docs`, `python_docs` (docs con tablas ya
  representadas por `kernel_docs`, `gnu_coreutils` y `commonmark`),
  `css_tricks`, `smashingmagazine`, `joelonsoftware`, `simonwillison`,
  `paulgraham`, `brendangregg`, `danluu`, `marginalia`, `legiblenews` (blogs con
  el mismo perfil que `daringfireball`/`jim_nielsen`).

Los cuatro sitios dudosos que sí entraron (`archlinux`, `sqlite_lang`,
`rust_book`, `spacejam`) se quedaron a propósito: son los que documentan los
defectos 1, 3 y 5 con evidencia reproducible.

## `github.com`: por qué la hidratación de React deja la página en blanco

`https://github.com/` (1024×768, `--json`, sin `--system-fonts`) mide
`element_count 713`, `display_items 501`, `console_errors 4` y md5
`14e9b9294d51e0680afcf6faa36884b4`, con **solo la barra de navegación** pintada.
En Chromium el mismo documento pinta el árbol completo (1805 elementos, 4731 cajas
en el commit anterior, cuando las reacciones de elementos personalizados todavía no
corrían y el HTML SSR llegaba a pintarse).

La página no se «rinde distinto»: el `<react-app>` llama a `hydrateRoot` y React
**descarta el árbol SSR** y arranca un client render que no llega a pintar. La
secuencia causal, medida con la página real offline y un envoltorio de
`window.Error` que captura el `cause` de cada `Error` de React:

1. React 19 (`react-dom-client-35b308126995de85.js`) crea
   `Error(#423, {cause})` y `Error(#520, {cause})`: «error while hydrating, the
   entire root switched to client rendering». El `cause` real es
   `TypeError: cannot convert 'null' or 'undefined' to object`.
2. El `TypeError` lo lanza `react-core` (`CommitEffect` →
   `useEffectEvent`) al leer `ReactSharedInternals.H === null`.
3. `.H` es `null` porque el realm evaluaba **seis copias** del paquete `react`:
   `react-dom-client` escribía el dispatcher en una copia y `react-core` lo leía
   en otra. Chromium evalúa el módulo **una vez** (`HID=1`); aquí eran seis.

El origen es la identidad de módulos ES (ECMA-262 §16.2.1.6: un realm tiene
exactamente un Module Record por URL resuelto):

- el evaluador síncrono creaba su mapa `done` **por llamada**, así que cada
  `<script type="module">` reevaluaba todas sus dependencias;
- el cargador nativo de Boa cacheaba los `Module` por `(referente, especificador)`
  y hacía `cache.clear()` al llenarse, de modo que dos importadores del mismo
  archivo recibían Module Records distintos.

Arreglado: el mapa de módulos vive en el `Host` del realm (copias 6 → 2) y el
cargador nativo cachea por URL resuelta. Regresión cubierta por
`crates/js/tests/module_singleton_tests.rs` y por
`crates/render/tests/module_identity_tests.rs` con el fixture
`tests/fixtures/render/module_identity.html` (sin el arreglo, el fixture imprime
`fail:cannot convert 'null' or 'undefined' to object`, que es el mismo error que ve
la página real).

**Sigue en blanco, por un segundo defecto distinto**: con el arreglo, el `cause`
del `#423` pasa a ser `TypeError: not a callable function` en el zod v4 de GitHub
(`69023-b93972a910da273f.js:4:9669`, dentro de `e$`, al leer `shape`), y el
contenedor sigue vaciándose. Instrumentos usados y descartados para ese segundo
defecto: DOM idéntico al de Chrome (`diff` de 11 líneas en 7 723), comentarios y
marcadores de suspensión conservados, `Object.defineProperty`/`defineProperties`
conforme a la norma, descriptores `shape` creados siempre con `get` invocable,
zod 4.1.13 funcionando en aislamiento. Falta localizar la primitiva exacta
(inline cache de acceso a propiedades frente a mutaciones de prototipo es el
sospechoso con más evidencia circunstancial, sin prueba todavía).

### El ancho por defecto de un campo de texto

`<input>` sin `size` ni `value` caía al tamaño por defecto de un elemento reemplazado,
20×20 px: el campo de búsqueda de erlang.org medía 20 px y el `placeholder` se cortaba a
dos letras. HTML §4.10.5.3.5 dice que un campo de una línea mide **20 caracteres** salvo
que `size` diga otra cosa, así que ahora los tipos de texto (text, search, email, password,
url, tel) reciben ese ancho (~169 px con la fuente por defecto). El 20×20 queda para
checkbox, radio y compañía, que es su caja real.

Medido en el banco `/tmp/ph.html`: antes los cinco campos medían entre 30 y 70 px y el texto
salía cortado ("Se", "Buscar aq", "you@exar"); ahora cada uno mide lo que su contenido
necesita.

Efecto lateral honesto: el test `author_max_width_100_percent_still_caps_atomic_inline`
exigía que un `max-width:100%` de autor encogiera el control por debajo de 100 px, que era
consecuencia del ancho de 20 px. Chrome mide 504 px en ese mismo markup, así que la guarda
pasa a exigir que el control no baje de su ancho intrínseco.

## Paridad live Megi vs Chrome

Medición del **2026-12-02** con `tools/live_parity.py` (ver
[VISUAL-PARITY.md](VISUAL-PARITY.md#por-qué-las-instantáneas-no-pueden-medir-paridad-real)
para por qué las instantáneas versionadas no sirven para esto): 26 URLs del
manifiesto, viewport 1024×768, factor de escala 1, 3 s de tiempo virtual en Chrome,
binario release de Megi (fuentes del sistema, como Chrome), criterio de píxel
cambiado `max(|ΔR|,|ΔG|,|ΔB|) > 16`. `peor zona` es la baldosa 8×6 con mayor
diferencia media (coordenada de su esquina superior izquierda), útil para saber
*dónde* divergen antes de abrir el PNG. `phoronix` queda fuera de la tabla: Chrome
recibe un muro anti-bot y Megi la página real, así que el número no mediría
paridad (el script lo marca como omitido).

| id | antes | ahora | diff media | peor zona |
|---|---:|---:|---:|---|
| `cnn_lite` | 98.57 | **98.60** | 153.0 | (768,640) 210 |
| `adafruit` | 62.45 | **64.73** | 128.0 | (768,512) 248 |
| `pjrc_store` | 28.43 | **35.39** | 38.7 | (384,384) 145 |
| `spacejam` | 29.40 | **33.10** | 23.3 | (384,512) 75 |
| `inter_fonts` | 25.38 | **25.36** | 49.5 | (128,640) 132 |
| `iana_tld` | 24.53 | **24.48** | 12.4 | (0,0) 75 |
| `wikipedia_svg` | 20.82 | **20.29** | 20.5 | (768,256) 74 |
| `rust_blog` | 18.97 | **16.47** | 27.3 | (256,256) 131 |
| `suckless` | 17.38 | **15.55** | 19.3 | (256,512) 55 |
| `archlinux` | 26.13 | **15.19** | 11.1 | (768,256) 26 |
| `kernel_docs` | 15.15 | **15.12** | 15.3 | (256,256) 50 |
| `hn` | 14.15 | **14.19** | 13.2 | (256,384) 44 |
| `npr_text` | 12.73 | **13.07** | 14.9 | (256,512) 61 |
| `sqlite_lang` | 12.75 | **12.42** | 17.6 | (0,0) 72 |
| `lobsters` | 12.85 | **12.18** | 8.9 | (128,256) 34 |
| `daringfireball` | 12.00 | **12.12** | 9.3 | (128,640) 57 |
| `wiby` | 7.45 | **7.21** | 5.7 | (0,256) 61 |
| `httpbin_forms` | 6.24 | **6.44** | 5.0 | (0,256) 29 |
| `rust` | 5.18 | **5.21** | 5.6 | (384,384) 41 |
| `rust_book` | 4.75 | **4.75** | 7.3 | (128,128) 45 |
| `jim_nielsen` | 4.67 | **4.66** | 5.6 | (256,128) 42 |
| `example` | 7.77 | **7.77** | 7.0 | (384,384) 37 |

«antes» es la primera medición de la sesión y «ahora» la última, ambas con el mismo
tool y viewport. Que un sitio empeore unas centésimas **no** indica regresión: son
contenidos con fecha (portadas, listas de posts) y en varios casos la página es hoy
distinta a la del 2026-12-01. Los cambios de motor están medidos abajo, uno a uno.

### Qué se corrigió en esta sesión y cuánto movió

| arreglo | sitio(s) | antes → después |
|---|---|---|
| `document.scrollingElement` + `Element.scroll*` (el bundle de mdBook abortaba entero) | `rust_book` | errores 1 → 0, 403 → 1 caja |
| borde y relleno propios contados una sola vez en *shrink-to-fit* (CSS 2.2 §10.3.5/§10.3.9) | `archlinux` | 26.13 → 14.25 |
| suma de las carreras en línea para el ancho preferido + exclusión de flotantes medida desde el margen del hijo (§9.5) | `suckless` | 17.10 → 15.55 |
| `<body background>`/`<body text>` heredados y fondo propagado a la *canvas* (HTML §15.3.3, CSS Backgrounds §2.11.2) | `spacejam` | estrellas y pie rojo visibles (29.29 → 33.10, métrica engañada) |
| `<script>` insertados por JS se ejecutan, en `no-cors` como un `<script>` clásico (Fetch §4.1) | `adafruit`, `cnn_lite` | 6 → 6 scripts, 0 fallos; `CartModel` deja de fallar |
| `EventTarget.prototype` completo + `newTarget` + atributos IDL de `<script>` | `adafruit` | errores de consola 2 → 1 (queda el de media) |
| las caras de una webfont se resuelven por su propia clave, no por su nombre PostScript | `rust_blog` | 17.57 → 16.47 con el texto legible |
| `light-dark()` resuelto con el esquema usado (CSS Color 5 §2) | `example` | 99.98 → 7.77 |
| el escáner de declaraciones avanza siempre (punta no-ASCII en el haz de 814 KB de Wikipedia) | `wikipedia` | cuelgue de más de 600 s → 3,05 s y 14,65 % |
| `inline-flex` computa como caja atómica de nivel inline (CSS Display 3 §2.7) | `iana_tld` | tabla de 297.875 px de alto → 52.555 px (filas de 186 px → 29 px) |

### Ronda 37 (2026-12-02, tarde): medición real y tablas

Dos cambios de motor, ambos con test de regresión:

| arreglo | qué desbloquea | efecto medido |
|---|---|---|
| *layout forzado* en las APIs de medición (CSSOM View §3.3) | `getBoundingClientRect()`/`offsetWidth` recalculan cascada y layout cuando el árbol cambió, así que un nodo creado por script se puede medir en la misma tarea | DataTables calculaba **todas** sus columnas como `0px` en `iana_tld` y las escribía en un `<colgroup>`; ahora calcula anchos reales |
| `max-width` de una celda limita lo que aporta a su columna (CSS 2.2 §10.4) | el idioma `td { max-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis }` | la columna `col-manager` de `iana_tld` pasa de 1.916 px a 56 px dentro de una tabla de 1.024 |

Números de la ronda (mismo tool y viewport, `python3 tools/live_parity.py --out
/tmp/lpB`): `example` 7,77 · `rust` 5,21 · `rust_book` 4,75 · `jim_nielsen` 4,66 ·
`httpbin_forms` 6,45 · `wiby` 7,21 · `lobsters` 11,64 · `sqlite_lang` 12,42 ·
`daringfireball` 12,13 · `npr_text` 13,45 · `hn` 14,45 · `wikipedia` 14,60 ·
`archlinux` 15,01 · `kernel_docs` 15,12 · `suckless` 15,55 · `rust_blog` 16,47 ·
`wikipedia_svg` 20,32 · `inter_fonts` 25,36 · `iana_tld` 25,70 · `spacejam` 33,10 ·
`pjrc_store` 35,39 · `adafruit` 77,45 · `cnn_lite` 98,69 (panel de consentimiento).

`iana_tld` **empeora** (24,48 → 25,70) aunque su tabla ya no desborda: DataTables
ahora sí escribe anchos en el `<colgroup>`, pero los calcula sobre un clon cuya tabla
no está constreñida al contenedor, así que obtiene 4.477 px para la primera columna
(Chrome obtiene 179 px sobre un contenedor de 907). Falta que el algoritmo de tabla
comprima columnas cuando el ancho especificado es menor que la suma de mínimos —
CSS 2.2 §17.5.2.2 lo deja abierto y los navegadores comprimen.

### Ronda 40 (2026-12-02, noche): un documento siempre tiene raíz

Wikipedia era el único sitio del corpus con scripts que fallaban, y los dos fallos
tenían la misma forma: algo leía `document.documentElement`, `document.head` o
`document.body` y recibía `null`.

| fallo | causa | arreglo |
|---|---|---|
| `ReferenceError`/`TypeError: right-hand side of 'in' should be an object, got \`object\`` en `ReferenceTooltips.js` | `'ontouchstart' in document.documentElement` con `documentElement` a `null` | el documento de un realm siempre materializa `<html>`, `<head>` y `<body>` (WHATWG HTML §13.2.3, DOM §4.4) |
| `TypeError: cannot convert 'null' or 'undefined' to object` en `mw.loader.addScript` | `document.head.appendChild` con `head` a `null`, y después «stale DOM node handle» | el drenaje de scripts insertados desde un listener de ciclo de vida instala el documento en el realm antes de ejecutarlos |

El segundo fallo era el de fondo: el pipeline saca el documento del realm justo
después de los eventos de ciclo de vida para entregárselo al llamador, y acto
seguido drena los scripts que esos listeners insertaron (WHATWG HTML §4.12.1).
Ese drenaje corría contra el marcador vacío que deja la captura, así que los
handles guardados en la primera pasada quedaban stale y `document.head` era
`null`. Ahora el documento se instala para el drenaje y se vuelve a tomar
después, lo que además recoge lo que esos scripts tardíos mutaron.

`es.wikipedia.org/wiki/Rust`: `scripts_failed` 2 → 0, `console_errors` 0,
`display_items` 490. Los dos TypeErrors desaparecen; el porcentaje plano de
Wikipedia no cambia (14,6 %) porque el gadget añade tooltips, no maquetación.

### Ronda 41 (2026-12-02, cierre): estado del corpus de 122 sitios

`python3 tools/real_site_check.py --live --release` recorre hoy 122 URL. Ninguna
falla por maquetación: los avisos que quedan son de presupuesto de tiempo y de
tres sitios con particularidades externas. El desglose de causas, contado sobre
`docs/status/real-sites.json`:

| causa del aviso | sitios |
|---|---:|
| `total` > 3 s | 50 |
| `backgrounds` > 500 ms | 32 |
| `images` > 500 ms | 21 |
| `styles_pre_script` > 200 ms | 2 |

El desglose de un sitio lento típico (`en.wikipedia.org/wiki/HTTP/2`) muestra
dónde va el tiempo: `fetch` 545 ms, `images` 310 ms, `backgrounds` 752 ms,
`scripting` 1613 ms, `event_loop` 1529 ms, `layout` 6 ms, `paint` 1 ms. Es
decir: el motor gasta su presupuesto en **ejecutar el JavaScript de la página**,
no en maquetar ni en pintar, y la red explica la mitad restante. Cualquier
trabajo de rendimiento serio tiene que entrar en el intérprete (o en la caché de
scripts), no en el layout.

Sitios con errores reales de script, todos identificados y ninguno de maquetación:
`phoronix` (muro anti-bot de Cloudflare sirve un interstitial a Chrome y la página
real a Megi), `torproject` (`modernizr.js` llama a una entrada no invocable de
`Modernizr._q`), `adafruit` (una `<video>` con `NotSupportedError` por códec),
`inter_fonts` (top-level await que no cierra dentro del presupuesto), y el bundle
`ext.centralNotice` de Wikipedia (`TypeError: not a callable function` dentro de
un `mightThrow` de jQuery: el banner de recaudación, sin efecto en maquetación).

### Ronda 59 (2026-12-03): la fuente inicial cambia las métricas y destapa un float

Otro agente cambió la familia inicial a la estándar de Chromium (`ce1791f4`), así que re-medí ocho
sitios con el mismo método:

| Sitio | Antes | Ahora |
|---|---:|---:|
| archlinux | 15,19 % | **14,58 %** |
| daringfireball | 12,12 % | **11,22 %** |
| hn | 14,19 % | **13,97 %** |
| rust_blog | 16,47 % | 16,52 % |
| wikipedia_svg | 20,29 % | 20,32 % |
| wikipedia | 14,60 % | 14,60 % |
| npr_text | 13,07 % | 13,68 % |
| sqlite_lang | 12,42 % | **15,85 %** |

`sqlite.org/lang_select.html` empeoró 3,4 puntos. La captura lado a lado muestra la causa: su
cabecera usa `.logo { float: left }` y `.menu::before { content: ""; clear: both }`, y Megi coloca el
bloque `.menu` **al lado** del float en vez de dejar que fluya debajo. Un caso mínimo
(`/tmp/clr.html`: logo flotante a la izquierda + `.menu::before{content:"";clear:both}`) lo confirma:
Chrome da `left=8`, Megi `left=108`.

Arreglarlo de verdad exige que el formato inline evite los floats por sí mismo. Lo probé: quitar el
desplazamiento del bloque en `crates/layout/src/block/core.rs` hace que el caso mínimo coincida con
Chrome, pero **empeora las webs reales** — pjrc_store 35,39 → 37,68 %, sqlite_lang 15,85 → 17,21 %,
wikipedia 14,60 → 15,03 % — porque el acortado de líneas por float todavía no cubre todos los casos.
Así que el experimento se revirtió y queda como limitación conocida, no como arreglo.

### Ronda 52: los iconos SVG (2026-12-03)

Dos defectos hacían que los iconos de cualquier web con sprite salieran vacíos o diminutos.
Reproducido en mínimo (Chrome 233 px del icono, Megi 0):

1. **`<use href="#id">` no veía símbolos de otro `<svg>`.** El patrón de Bootstrap Icons:
   un `<svg width="0" height="0">` lleno de `<symbol>` y, más abajo, iconos sueltos que
   los referencian. Cada SVG inline se serializa a su propio `data:` URL y se rasteriza
   aislado, así que el símbolo no existía. SVG 2 §14.1 hace las referencias `#id`
   documentales, no locales al fragmento: el marcado ahora copia a un `<defs>` los
   símbolos que el fragmento referencia y no define.
2. **Un `<svg>` dimensionado solo por CSS no tenía tamaño intrínseco.** Sin `width`/
   `height` de atributo el rasterizador elegía su propio viewport (300×150 o el del
   `viewBox`) y el icono se estiraba desde ahí. Ahora el fragmento lleva el recuadro del
   autor cuando el elemento no declara ninguno — y solo si NO tiene `viewBox`, porque con
   `viewBox` el rasterizado intrínseco más el estiramiento ya es el mapeo correcto (forzarlo
   reescalaba el contenido, lo cazaron `inline_svg_css_box_tests`).

Efecto medido: `erlang.org` pinta el logo y los iconos del menú; el caso mínimo pasa de
0 a 30 px pintados. Regresión: `crates/render/src/inline_svg.rs::symbol_tests` (símbolo
compartido, símbolo local no duplicado, recuadro CSS).

3. **Un `<symbol>` no escalaba su `viewBox` al viewport del `<use>`.** `nested_viewport_transform`
   tomaba como viewport el `viewBox` del propio símbolo, así que el icono salía a su tamaño
   en unidades de usuario (9×10 px donde Chrome daba 32×43). SVG 2 §5.2 dice que el símbolo
   se compone en el viewport del `<use>`, que es el tamaño del propio `<use>` o, si no lo
   tiene, el del viewport donde está: ahora el `Builder` guarda el viewport intrínseco del
   documento y `nested_viewport_transform_in` lo usa como respaldo. El caso mínimo pasa a
   227 px pintados frente a 233 de Chrome.

### Lectura de la tabla

- **`cnn_lite` 98,6 %** no es un fallo de layout: Chrome pinta un diálogo de
  consentimiento de cookies inyectado por JS que Megi no llega a montar, y ese
  panel oscuro cubre casi todo el viewport. El texto de la página coincide línea a
  línea hasta que el panel lo tapa. Es una diferencia **funcional** (la cadena de
  cookies llega a Chrome y no a Megi), no de pintado.
- **`adafruit` 64,7 %** acumula defectos funcionales: el carrito ya construye su
  modelo, pero la ficha sigue sin media decodificable (`NotSupportedError`), la
  página no termina de estabilizarse antes del presupuesto de 5 s y los anuncios
  nunca llegan.
- los sitios donde Megi **compite en pintado puro** son los de contenido estático:
  `jim_nielsen` 4,66 %, `rust_book` 4,75 %, `rust` 5,21 %, `httpbin_forms` 6,44 %,
  `wiby` 7,21 %, `example` 7,77 %. El suelo de esta métrica es el *hinting* del
  texto: la página mínima de `example` tiene las cajas a ±1 px de Chrome y aún así
  marca 7,77 % solo por antialiasing de glifos. Ninguna página con texto puede bajar
  de ~5–8 % con este criterio.
- **`archlinux` 15,2 %** y **`suckless` 15,6 %** ya tienen la columna y la barra en
  su sitio; lo que queda es sustitución tipográfica (Chrome usa Liberation para
  `Verdana`/`Arial`) y el ancho automático de tablas.
- **`adafruit` 77,4 %** en la última corrida vuelve a su rango histórico (62–79 %
  según cookies y presupuesto): su JS ya mide, así que monta más interfaz que antes,
  pero la página no alcanza a estabilizarse en 5 s.
- **`pjrc_store` 35,4 %** subió respecto a la primera medición porque el motor ya
  respeta la exclusión de flotantes y esa página es un caso patológico: sus bloques
  de texto caen *al lado* de la barra lateral de 172 px, lo que desplaza todo el
  contenido 190 px. Es el sitio de referencia para atacar ancho automático de tablas.
- `spacejam` (33,1 %) mezcla dos efectos: el campo de estrellas y el pie ya se
  pintan, y la métrica castiga el detalle disperso (dos lienzos idénticos en negro
  puntúan mejor que uno correcto).

Reproducir: `python3 tools/live_parity.py --out /tmp/live-parity`; cada sitio deja
`<id>-megi.png`, `<id>-chrome.png` y `<id>-side.png` (lado a lado) y el resumen en
`/tmp/live-parity/parity.md`.

### Ronda 44 (2026-12-02): `document.implementation.hasFeature` y Modernizr

`www.torproject.org` fallaba su `static/js/modernizr.js` con
`TypeError: not a callable function` y dejaba `window.Modernizr` sin definir, así
que todo lo que depende de sus clases (`js`/`no-js`, detección de SVG) quedaba a
medias. La causa no era el bucle de `Modernizr._q` que señalaba la traza (el motor
informa la posición al final de la sentencia envolvente): el bundle llama
`t.implementation.hasFeature("http://www.w3.org/TR/SVG11/feature#Image","1.1")`
para detectar `svgasimg`, y `document.implementation.hasFeature` no existía.

`DOMImplementation.hasFeature(feature, version)` (DOM §4.5.1) es obsoleto pero
sigue en todos los navegadores, que contestan `true` a cualquier consulta. El shim
está en `crates/js/src/runtime/globals/features.rs` y el test en
`crates/js/tests/jquery_tests.rs::document_implementation_reports_every_feature_as_supported`.

Efecto medido en `https://www.torproject.org/`: `scripts_failed` 1 → 0,
`console_errors` 1 → 0. El aviso que queda es de presupuesto (`total` 3198 ms,
`images` 729 ms).

Lección de método: cuando la traza apunta a una columna que no es la de la
llamada, bisecar el bundle recortándolo y cerrando el IIFE
(`… ;}(window,document);`) localiza el tramo culpable sin depender de la posición
reportada.

### Ronda 45 (2026-12-03): flotantes de tabla y pistas de grid de Vector 2022

La captura de `es.wikipedia.org/wiki/Edad_Media` a 1264×675 enseñaba el artículo
empezando a 605 px, dos figuras flotantes una al lado de otra y el texto reducido a
106 px de ancho. La causa no era una regla de Wikipedia: eran seis defectos del
motor que se sumaban.

| Defecto | Norma | Arreglo | Regresión |
|---|---|---|---|
| Las celdas anónimas de tabla no aportaban ancho intrínseco (el `<img width=250>` contaba 0) | CSS 2.1 §17.2.1 | `AnonymousTableRow`/`AnonymousTableCell` entran en `collect_intrinsic_widths` | `tables/content.rs::anonymous_cells_contribute_their_replaced_child_width` |
| La leyenda `display: table-caption` dimensionaba la tabla flotante (923 px en vez de 256) | CSS 2.1 §17.4 | las leyendas no contribuyen al ancho intrínseco de su tabla | `float_tables.rs::a_floated_table_shrinks_to_its_cell_and_anchors_to_the_right_edge` |
| La exclusión del flotante usaba el ancho intrínseco erróneo (842 px sobre una figura de 0 px), así que el párrafo siguiente quedaba a 106 px | CSS 2.2 §9.5 | el ancho intrínseco correcto deja la exclusión en 280 px | ídem |
| `clear: right` no se aplicaba a los propios flotantes; las dos figuras de MediaWiki quedaban lado a lado | CSS 2.2 §9.5.2 | `place_float` baja el flotante al fondo de los flotantes del lado pedido | `float_clear.rs::clear_right_stacks_a_second_float_below_the_first` |
| `minmax(0, 59.25rem)` se trataba como fijo en su máximo y la columna `min-content` de Apariencia colapsaba a 0 | CSS Grid §12.6 | las pistas `minmax()` empiezan en su mínimo y crecen hasta su límite | `grid/regressions.rs::a_spanning_item_does_not_grow_rows_it_shares_with_a_flexible_track` |
| Un ítem que abarca filas `min-content` y una fila `1fr` repartía su altura entre las intrínsecas y añadía ~50 px de aire sobre el artículo | CSS Grid §12.5 | el ítem que cruza una pista flexible no se reparte en las intrínsecas | ídem |

Medición local (release, 1264×675, `target/release/render ... --json`):

| Métrica | Antes | Después | Chrome 1264×675 |
|---|---:|---:|---:|
| Altura del documento | 192 773 px | **66 636 px** | (71 311 px a 785 de ancho) |
| Ancho de `#mw2Q` | 0 px | **256 px** | 259 px |
| `#mw4Q` (párrafo) | 106 × 2 783 px | **667 × 391 px** | 737 × 520 px |
| `#bodyContent` y | 604,8 px | **123,6 px** | 167 px a 785 de ancho |
| Figura y texto | sin imágenes en el primer viewport | texto a 737 px y una figura a la derecha | igual |

La captura del viewport pasó de `9d5a92283f6520577e482d8d3957171d` a
`25a9a8aded2014a733a1e01df01eb985` (PNG live, no golden). La página ya no
desplaza el artículo bajo el pliegue y el ancho de línea coincide con Chrome.

**Actualización 2026-12-03:** el botón `vector-toc-toggle` ya mide 22 px (Chrome:
22 px). La causa no era el `<span>` oculto sino el **espacio colapsable**: los
nodos `"\n\t\t\t\t"` entre el icono y el span se medían como texto de 76 px en
`collect_intrinsic_widths`, y el shrink-to-fit del botón crecía a 96 px. CSS Text 3
§4.1.1 exige colapsar cada racha a un espacio (y conservar ese espacio entre
elementos en línea, que es lo que mantiene unido `title (domain)` en Hacker News).
Regresión: `crates/layout/tests/whitespace_intrinsic.rs`.

### Ronda 46 (2026-12-03): barrido tras la familia inicial de Chromium

`ce1791f4` cambió la familia inicial del motor a la estándar de Chromium, lo que mueve
las métricas de texto de todo el motor. Barrido completo (`python3 tools/live_parity.py
--out /tmp/lpR63`, 1024×768, fuentes del sistema, Chrome `--virtual-time-budget=3000`):

| Sitio | % cambiados | Diff media | Peor zona |
|---|---:|---:|---|
| cnn_lite | 98,60 | 153,3 | consentimiento de cookies (Chrome pinta un panel que Megi no monta) |
| adafruit | 73,95 | 104,1 | banner de consentimiento + `<video>` sin decodificar |
| pjrc_store | 34,41 | 38,0 | imagen del producto desplazada respecto al texto |
| spacejam | 33,44 | 23,7 | estrellas del fondo (ya a la fase correcta) |
| inter_fonts | 25,36 | 49,5 | tipografía variable |
| iana_tld | 24,19 | 14,4 | tabla de 1626 filas que desborda su contenedor |
| wikipedia_svg | 19,48 | 19,7 | banner `ext.centralNotice` |
| rust_blog | 16,56 | 27,5 | columna y métrica de Fira Sans |
| sqlite_lang | 15,85 | 24,3 | cabecera con flotante y `clear:both` |
| suckless | 15,55 | 19,3 | menú de una fila (correcto) frente a sustitución de fuente |
| archlinux | 14,86 | 10,7 | barra de navegación |
| hn | 13,72 | 12,9 | sustitución de Verdana |
| npr_text | 13,60 | 15,4 | métrica de texto |
| lobsters | 13,27 | 9,8 | sustitución de fuente |
| daringfireball | 11,22 | 8,5 | métrica de texto |
| example | 7,77 | 7,0 | suelo de rasterizado (antialiasing por glifo) |
| commonmark | 6,94 | 6,9 | ídem |
| rust | 5,21 | 5,6 | ídem |
| rust_book | 4,82 | 7,4 | ídem |
| jim_nielsen | 4,68 | 5,6 | ídem |
| rust_edition | 4,30 | 6,1 | ídem |

`gnu_coreutils` no puntúa: `TCP connect failed: connection timed out`, y `curl -m 20`
tampoco conecta desde este host. `phoronix` queda fuera porque Chrome recibe un muro
de verificación de Cloudflare.

Dos fallos de carga quedaron resueltos en esta ronda; ambos eran de red, no de
pintado:

- `https://68k.news/` (FrogNews) responde `301` a `http://frogfind.com/news` y el motor
  abortaba con *blocked mixed content*. `fetch_pooled_following_redirects` ignoraba
  `FetchOptions::allow_https_downgrade` (pasaba `false` literal) y el renderer nunca lo
  pedía para la navegación. Ahora la navegación sí lo activa (el bloqueo de contenido
  mixto sigue gobernando los subrecursos) y la página pinta 655 items sin errores.
- `https://www.gnu.org/...` no es un defecto del motor: el host no es alcanzable.

### Ronda 47 (2026-12-03): `display: flow-root` y flotantes en línea

`iana_tld` bajó de 24,19 % a **16,34 %** con dos arreglos de motor, ambos con test de
regresión y prueba de rojo→verde:

| Sitio | Antes | Después | Qué lo movió |
|---|---:|---:|---|
| iana_tld | 24,19 % | **16,34 %** | `#header { display: flow-root }` |
| archlinux | 14,86 % | 14,86 % | sin cambio |
| pjrc_store | 34,41 % | 34,41 % | sin cambio (su desfase es imagen/texto) |
| suckless | 15,55 % | 15,55 % | sin cambio |

1. **`display: flow-root` se parseaba como `block`.** El comentario del parser decía que
   así se conservaba la maquinaria de BFC, pero `establishes_independent_formatting_context`
   no incluye `Block`, de modo que `calculate_block_height` (§10.6.7) nunca encerraba los
   flotantes. En IANA, `#header` contiene un logo `float: left` y un menú `float: right`:
   medía **0 px de alto** y el `h1` se pintaba encima del logo. Ahora hay variante propia
   `Display::FlowRoot`, la caja es raíz de contexto de formato, y la cabecera mide 155 px.
2. **Un contenedor no sumaba los flotantes que caben en la misma línea.** En
   `collect_intrinsic_widths` un hijo flotado caía en la rama de bloques (`max`), así que
   `#nav` (`float: right` con cuatro `li` `float: left`) medía 84 px en lugar de 272 y el
   menú se dibujaba en vertical. CSS 2.2 §9.5 los coloca uno al lado del otro mientras
   quepa: el tamaño `max-content` es la suma y el `min-content` sigue siendo el mayor.

Ambos cambios son de motor, no del sitio: cualquier página con `flow-root` o con un
contenedor flotado de elementos flotados se pinta como en Chrome.

### Ronda 48 (2026-12-03): dos «99,9 %» que eran muros de bot

`fedora_docs` y `arch_wiki` puntuaban 99,91 % y 99,89 %: no era el motor, era la
referencia. Chrome headless recibe el challenge de **Anubis** (prueba de trabajo de
Techaro) con la página «Acceso denegado», mientras Megi obtiene el documento real. El
detector de muros de `tools/live_parity.py` ya conocía Cloudflare; ahora reconoce
`acceso denegado`, `access denied: error code`, `anubis from techaro` y
`protected by anubis`, y los dos sitios se reportan como omitidos en vez de penalizar
un render fiel.

Quedan dos sitios nuevos por encima del 40 % con captura válida:

| Sitio | % | Primer diagnóstico |
|---|---:|---|
| nixos_wiki | 58,69 | `cannot decode web font … roboto-flex-latin-wdth…`: fuente variable no soportada |
| postgresql_org | 57,69 | `.navbar` mide 994x156 (flex) frente a ~56 de Chrome: el `img.logo` sin dimensiones toma 300x150 |

El caso de `postgresql_org` apunta a un hueco estructural: las imágenes se decodifican
en la etapa `resources`, que corre **después** del scripting, así que cualquier medición
de `getBoundingClientRect` hecha por la página devuelve el tamaño por defecto del
elemento sustituido (300x150) y las librerías (DataTables, Bootstrap) toman decisiones
con datos falsos. En un `<img>` sin `width`/`height` eso se propaga al layout final sólo
si la página no vuelve a medir.

### Ronda 49 (2026-12-03): tres layouts por render y el tamaño de las imágenes

El caso mínimo (`/tmp/logo.html`, dos `<img>` del SVG `1594×1397` de erlang.org) traza
**tres** pasadas de layout en un solo render:

```
DBG img slot=6 from_api=None     map=None        # provisional (banda de imágenes)
DBG img slot=6 from_api=None     map=None        # scripting (forced layout)
DBG img slot=6 from_api=Some((1594.0,1397.0))    map=Some(2)   # final
```

Sólo la tercera conoce los tamaños. Cualquier medición que haga la página —`getBoundingClientRect`,
`offsetHeight`, lo que Bootstrap y DataTables usan para decidir— ocurre en la segunda y ve el
tamaño por defecto del elemento sustituido, `300×150` (`replaced_default_size`). Con `width="60"`
eso da **60×150** donde el navegador da 60×52, que en erlang.org y en postgresql.org deja la
cabecera 100 px más alta y empuja todo el contenido.

Dos consecuencias prácticas:

1. El tamaño intrínseco llega al layout final, así que la imagen se pinta bien; lo que queda mal
   es lo que la página decidió **antes** con números falsos.
2. `erlang_org` mide 240 px de cabecera **también con `--no-scripting`**, o sea que ahí el SVG no
   entra en el mapa de tamaños (el render de la página carga 10 imágenes y falla 1): el defecto
   del pase de medición explica los sitios que dependen de JS, y el SVG sin tamaño explica el
   resto.

El arreglo correcto es dar al provider de geometría una caché `URL → (ancho, alto)` alimentada
antes del stage de scripting (descarga de cabecera o decodificación de solo dimensiones), no
mover el orden del pipeline: `resources` construye la lista de nodos que el scripting va a
consultar, y adelantarlo cambiaría qué imágenes existen cuando la página decide cargarlas.

### Ronda 50 (2026-12-03): un sprite de 0×0 contaba como imagen rota

erlang.org inlina su banco de símbolos como `data:image/svg+xml;base64,...` con
`width="0" height="0"`. SVG 2 §7.2 dice que un `svg` externo con ancho o alto cero no
establece viewport y no pinta nada, pero el renderizador lo rechazaba con
`invalid SVG value: non-positive intrinsic size`, lo apuntaba como `images_failed` y dejaba
un aviso. Como `tools/real_site_check.py` marca el sitio entero como DEGRADADO ante
cualquier aviso, el efecto era desproporcionado.

Ahora `is_empty_sprite` reconoce el caso (ancho o alto declarado a cero en la etiqueta
raíz), la imagen cuenta como cargada con tamaño `0×0` y no se guarda bitmap. Medido en
erlang.org: `images_loaded 11`, `images_failed 0`, sin aviso de sprite. Queda un aviso
distinto y real en esa página: **pico de RSS 1085 MiB** para 670 ítems, que es la próxima
línea de trabajo de memoria.

### Ronda 56: el navbar era el mínimo automático del flex (arreglado)

La pista de la ronda anterior apuntaba a `crates/layout/src/flex`, y ahí estaba. Con `MEGI_DBG_FLEX=1` en el
cálculo de la altura de línea salió:

    DBG flex row items=9 lines=1 measured=108 sizes=[108.0, 85.0, 85.0, 85.0, 85.0, 85.0, 108.0, 85.0, 85.0]

Los `li` medían **85–108 px de alto** porque medían **28 px de ancho**: el texto se partía letra a letra. La causa
está en `crates/layout/src/flex/minimum.rs`: el tamaño mínimo automático (CSS Flexbox 1 §4.5) se recortaba
siempre con el espacio que quedaba en la línea (`auto_min_main = min_content.min(cap)`), así que cuando la línea
se llenaba los ítems se encogían **por debajo de su `min-content`** — justo lo que la norma prohíbe: el ítem
mantiene su tamaño mínimo y la línea desborda (§9.7).

Arreglo: el recorte se aplica **sólo** cuando el `min-content` del propio ítem ya es más ancho que el contenedor
(una palabra sin puntos de corte, que es el caso que el recorte quería resolver). En cualquier otro caso vale el
`min-content` puro.

Medido en la página real: `.navbar-collapse` pasa de `962×108` a `962×62`, el `ul` de `412×108` a `748×62` y cada
`li` de `28×108` a `62×62`, con el texto en una sola línea.

| sitio | antes | después |
|---|---:|---:|
| postgresql_org | 57,65 % | **51,75 %** |
| hn | 13,70 % | **13,45 %** |
| iana_tld | 16,21 % | 16,46 % |

`iana_tld` sube 0,25 puntos; el resto mejora. Regresión añadida:
`crates/layout/tests/flex/nav_wrap.rs::flex_items_keep_their_min_content_width_and_overflow_the_line` (dos ítems
de 56 px en una línea de 100 px deben seguir midiendo 56; era RED con `got 50`).

### Ronda 55: los 108 px del navbar, aislados hasta donde llegan los overrides

Cuatro experimentos más sobre la página real (cada uno, un `<style>` inyectado al principio del `<head>`):

| override | resultado |
|---|---|
| `.navbar-nav{display:block!important}` | `ul` pasa a `131×420`, el colapse a `962×420` → los overrides **sí** se aplican |
| `li{height:auto!important;align-self:flex-start!important}` | sin cambio: `ul 412×108`, `li 28×108` |
| `.navbar-collapse{height:auto!important;align-items:flex-start!important}` | sin cambio: 108 |
| `ul.navbar-nav{height:auto!important;align-items:flex-start!important;align-content:flex-start!important}` | sin cambio: 108 |

El contenido real de cada `li` mide lo que debe: `a.nav-link` es `inline`, `8×23`, `line-height: 22.8px`, sin padding,
y el `li` tiene `padding: 8px` → **39 px** de alto natural. Con `display:block` en el `ul` los nueve se apilan
(`9 × 46 ≈ 420`), así que el contenido está bien y el 108 nace del algoritmo flex: mientras el `ul` es `flex`,
ninguna de las tres propiedades que deberían romper el círculo (`height`, `align-items`, `align-content`) lo
cambia.

Con eso queda acotado a `crates/layout/src/flex`: la altura del contenedor con dirección `row` se está resolviendo
**antes** de que los ítems tengan su altura hipotética, y el valor que sobrevive es el de una línea media. El
siguiente paso ya no es sondear CSS sino poner un `dbg!` en el cálculo de la altura de línea del eje cruzado y
correrlo contra `/tmp/pg5.html`.

### Ronda 54: qué NO es el navbar de postgresql.org

Añadí tres sondas más y todas acotan el problema sin serlo todavía:

- **`ul.navbar-nav` sí es `flex`, `row`, `nowrap`** (leído con el `flexDirection`/`flexWrap` recién expuestos)
  y sus `li` están **en fila** (li0 en x=31, li1 en x=59), pero cada uno mide `28×108`: se estiran al alto del
  `ul`, que es 108.
- Los hijos del `.navbar-collapse` son `ul 412×108`, `form 400×38` y `form.theme 149×38`, y el propio
  `.navbar-collapse` reporta `height: 108px` como valor **usado**. O sea: hay una altura de 108 que entra por el
  contenedor y el 108 de los `li` es su consecuencia, no la causa.
- Clonando el `ul` recortado a 1…9 hijos (con `position: absolute`) las alturas salen `39, 78, 117, 156, 195,
  234, 273` — **+39 por hijo**, es decir el clon sí apila. Pero el mismo `ul` en su sitio está en fila. La
  diferencia entre ambos escenarios es lo que hay que explicar.
- Casos mínimos aislados **funcionan**: un `ul{display:flex;flex-direction:row;flex-wrap:nowrap}` con tres
  `li` mide `784×35` en flujo normal y `152×35` en `position:absolute`, con los `li` en fila. También pasa el
  test nuevo `crates/layout/tests/flex/nav_wrap.rs::row_flex_container_height_is_the_tallest_line_not_the_sum`
  (tres `li` con `display: list-item` → una línea de 19,2 px, no tres).

Queda como regresión el test de arriba y la conclusión operativa: el bug necesita el contexto de Bootstrap
(`.navbar-collapse` con altura usada definida) y hay que instrumentar `crates/layout/src/flex` con esa página,
no seguir con casos mínimos que pasan.

### Ronda 53: el navbar de postgresql.org, con la evidencia en contra

Seguí la barra de navegación con sondas propias y **descarté la hipótesis del `flex-wrap`**, que era la
buena pinta: forzando `.navbar{flex-wrap:nowrap!important}` la barra no baja a ~56 sino que **sube a 285**
(y con el `wrap` normal mide 156). Es decir, envolver no es lo que la hincha.

Lo medido, con `getBoundingClientRect` sobre los descendientes de `#pgNavbar`:

| elemento | con `wrap` (original) | forzando `nowrap` |
|---|---|---|
| `.navbar` | 994×156 | 994×285 |
| `.navbar-collapse` | 962×108 | 619×269 |
| `ul.navbar-nav` | 412×108 | 274×269 |
| cada `li.nav-item.p-2` | 28×108 … 56×108 | 21×269 … 56×269 |

Los anchos de los `li` son los naturales (28, 31, 41, 56, 44, 47, 38, 35, 53 y suman ~412), están **en fila**
(x = 31, 59, 91, 131…) y **todos comparten la altura del `ul`**: es un `align-items: stretch`. Pero forzar
`align-items: flex-start` en `.navbar` y en `.navbar-collapse` no cambia nada, y ningún hijo de los `li` llega
a 40 px de alto, así que la altura no viene de su contenido. La altura del `ul` (108 con `wrap`, 269 con
`nowrap`) **cambia con el modo de envolvimiento**, o sea que se está resolviendo en el reparto de líneas del
contenedor flex y no en el contenido.

Es un caso de `flex-wrap: wrap` con altura automática que Megi resuelve mal; el siguiente paso es instrumentar
`crates/layout/src/flex` (altura de línea frente a `align-content`) con este fixture mínimo, no seguir mirando
el CSS de postgresql. Queda abierto con esa pista.

Paridad tras la ronda, con el binario release reconstruido: `iana_tld` 16,21 %, `hn` 13,70 % (bajó desde 14,06),
`daringfireball` 11,22 %, `postgresql_org` 57,65 %.

### Ronda 52: postgresql.org y las dimensiones intrínsecas

`https://www.postgresql.org/` queda en 57,69 % sobre todo por la barra de navegación: mide **994×156** donde
Chrome pinta ~56. Sondas sobre el HTML local con `<base href>`:

- El `<img class="logo">` mide 64×32, así que la imagen no es la que hincha la barra.
- Los hijos del `.navbar` son `580×32` (marca), dos invisibles y `962×108` (`#pgNavbar.navbar-collapse`).
- Dentro, `ul.navbar-nav` es `flex` y mide `412×108` con sus **9 hijos en fila** (x = 31, 59, 91, 131…), pero
  **cada `li` mide `28×108`**: el `align-items: stretch` del flex los estira a la altura del contenedor y algo
  dentro pide 108.
- `flex-direction: row` desde un bloque `@media` sí se aplica (caso mínimo `/tmp/fd.html`: 3 items en fila, 1008×10),
  y `!important` dentro de `@media` también (`/tmp/imp.html`), así que no es la cascada de Bootstrap.
- A 1200 px de ancho la barra baja a 133, o sea que el exceso no desaparece al crecer el viewport.

Hipótesis viva: algún descendiente (el `<form>` de búsqueda o el `dropdown`) aporta 108 px de altura mínima y el
`stretch` lo reparte a todos los `li`. Falta medir cada descendiente por separado.

**Hallazgo colateral de la misma ronda:** `HTMLImageElement.naturalWidth` y `naturalHeight` no existían
(`undefined`, comprobado en dos sondas). Ya están implementados: el render publica la tabla
`NodeId → (ancho, alto)` con `JsRuntime::set_image_sizes` y los accessors viven en
`crates/js/src/runtime/image_element.rs` (sólo `<img>`, como manda WHATWG HTML §4.8.4). Sin la tabla publicada
reportan `0`, que es lo que un navegador da para una imagen sin cargar. Cablearlos al pipeline exige que la
descarga de imágenes ocurra antes del stage de scripting; hoy ocurre después.

### Ronda 51 (2026-12-03): el pico de 1 GB está en el rasterizado

`MEGI_TRACE_PHASES=1` ahora imprime `rss` y `hwm` (`VmHWM`, el máximo del proceso) en cada
frontera de etapa, con marcadores nuevos tras rasterizar y tras codificar el PNG. En
erlang.org (1024×768):

```
phase: resources   rss=65 MB   hwm=68 MB
phase: pre-raster  rss=70 MB   hwm=70 MB
phase: rastered    rss=1074 MB hwm=1087 MB
phase: png         rss=1077 MB hwm=1087 MB
```

Todo el pico cae dentro del rasterizado, no en el parseo, los estilos, las fuentes ni las
imágenes. Tres medidas que lo acotan:

| Variante | Pico |
|---|---:|
| con scripting, 1024×768 | 1087 MiB |
| con scripting, 512×384 | 64 MiB |
| sin scripting, 1024×768 | 46 MiB |
| sin `filter`/`box-shadow` (override CSS) | 1087 MiB |
| `--parallel-threads 1` / 2 / 4 | 1087 MiB |

Descartadas por instrumentación directa, todas con `MEGI_TRACE_PHASES=1`:

* `blur_rgba` no se ejecuta en la página (cero llamadas), así que no son los planos `f32`.
* Ningún `Pixmap::new` pide más de 4 Mpx (el propio lienzo son 786 kpx = 3 MB).
* Ningún grupo offscreen ni sombra reserva más de 2 Mpx contra el presupuesto de raster
  (`MAX_OFFSCREEN_PIXELS` son 64 Mpx, o sea 256 MB de techo, muy por debajo del pico).
* Las máscaras de glifos, las imágenes, los fondos y los canvas no son la causa: ocultarlos
  con `display:none` no baja el pico (1084–1088 MiB en las tres variantes).

Localizado con una sonda por ítem (`DBG before/after N` leyendo `VmRSS` dentro de
`paint_items`): en erlang.org la primera banda arranca en 72 MB y **el ítem 9, un `Text`**,
es el que salta a 1072 MB; los ítems 0–8 (colores, rectángulos redondeados, clips) no mueven
la cifra y la imagen siguiente entra ya con el pico hecho. Ese texto es monoespaciado, de
familia vacía, `font-size: 16px`, 43 caracteres y **rect de altura 0** — y no es una máscara
gigante: instrumentando `TextCache::mask` ninguna máscara pasa de 100 000 px. La sonda sobre
`TextCache::shape` cierra el diagnóstico: **ese único `shape()` tarda 740–825 ms y sube el RSS de 71 a 1072 MB**, mientras
los siguientes (familia `Montserrat`) tardan ~100 µs y no reservan nada. La causa es que un `font-family` vacío se
convierte en `["sans-serif"]`, `has_generic` es cierto y `Database::font_for_rendering` (`crates/fonts/src/db/shape.rs:75`)
llama a `system_generic_font` → `system_fallback_db()` (`crates/fonts/src/db.rs:318`, un `OnceLock<FontDatabase>` con
`FontDatabase::from_system()`), es decir **carga e indexa todas las fuentes instaladas del host durante el pintado**.
Encaja con todas las medidas: sólo con scripting (ese texto lo inyecta la página), escala con el viewport porque multiplica
las bandas que compiten por la misma inicialización, y `~/.cache/megi/` está vacío en este host, así que ni la caché de
índices amortigua el coste. El backtrace de `system_fallback_db()` lo confirma y precisa la ruta: `FontDatabase::font` ← `measure_text` ←
`final_stage`, es decir **la carga entra por la MEDICIÓN de texto del layout**, no por el rasterizado. Dos intentos
descartados en el mismo turno, ambos medidos con el mismo render: (a) preferir la cara local antes de
`system_generic_font` — sigue en 1086 MB, porque el inicializador también cuelga de `scan_faces_for_char`
(`crates/fonts/src/db/query.rs:321`) cuando la cadena local no cubre un carácter; (b) `taskset -c 0` — 1088 MB, así que
no es contención entre hilos. Arreglo propuesto (no aplicado): sacar la base del sistema del camino de medición
(medir con la base empaquetada y resolver fuentes reales sólo al pintar), que es además lo que hace un navegador.

**Arreglo aplicado** (`feat(fonts)`): `FontDatabase` gana `allow_system_fallback` (por defecto `true`) y el render lo
desactiva cuando no se pidió `--system-fonts` (`crates/render/src/webfonts.rs`), de modo que una base empaquetada nunca
escanea el host por su cuenta; `--system-fonts` sigue optando al conjunto completo. Medido en erlang.org (1024×768, misma
página, mismos 670 ítems): **1,51 s → 0,79 s** y **1086 MiB → 61 MiB** de pico residente; la paridad de los tres sitios
comprobados (erlang 47,61 %, postgresql 57,69 %, npr_text 13,58 %) no cambia, y la única diferencia de tests son los dos
fallos de `event_loop_tests` que ya existen en `HEAD`.

Escala con el **área del viewport al cuadrado** (4× de área → 16× de memoria) y sólo con
scripting activo, así que es una capa que el DOM crea y el rasterizador procesa a tamaño
completo: los sospechosos son los buffers `f32` de `crates/raster/src/rasterizer/blur/`
(`planes[index].resize(width * height, …)`, cuatro planos más scratch: 20 B por píxel) si
el rectángulo que reciben viene de una imagen de fondo y no del clip. Descartado el
paralelismo: el pico es idéntico con 1 hilo.

Lo que la tabla deja claro para las siguientes rondas: el suelo de rasterizado
(4–8 %) no se puede bajar con este métrico, y por encima de él las diferencias son
(a) sustitución de fuentes, (b) flotantes junto a bloques en flujo, (c) tablas que
desbordan, (d) paneles que sólo existen si el JS del sitio se ejecuta por completo.

### Ronda 46 (2026-12-03): gate completo y sprites de ancho cero

- La heurística de «sprite vacío» exigía un `<symbol>` además de una dimensión
  cero. Un `<svg width="0" height="10"><rect…>` ya no se cuenta como cargado:
  vuelve al camino de error, incrementa `images_failed` y deja el aviso de SVG.
  Regresión: `images/load.rs::a_zero_width_painted_svg_is_a_broken_image`.
- Las métricas verticales de fuente se redondean a píxeles CSS enteros, como
  Chromium; los tests de `fonts_integration` esperan `ascent 15`, `descent 4` y
  comparan la baseline de layout con tolerancia de medio píxel.
- `crates/image/tests/fixtures/png/basic.png` se regeneró desde
  `tests/fixtures/phase4/basic.html`; el decoder de imagen y el test de pintado
  vuelven a compartir la misma cadena (md5 `cb79927b… → 51931420…`).
- `cargo test --workspace -- --test-threads=1` → **4 708 passed, 0 failed,
  3 ignored**, sin `--skip`.
- `python3 tools/update_coverage.py --check` → up to date.
