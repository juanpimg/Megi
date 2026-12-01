# Presupuesto de `styles_pre_script` en sitios reales (2026-12-01)

`WP-SITE-wikipedia` sigue bloqueado por `styles_pre_script > 200 ms`. Estas
mediciones separan red de trabajo del motor para no repetir una optimización que
no ayuda.

## Medición release live

```bash
cargo build --release -p megi-render --locked
render https://es.wikipedia.org/wiki/Rust wiki.png --width 1024 --height 768 --json
```

- 4 hojas externas, 233 KB de CSS.
- `styles_pre_script`: **254–590 ms** según la corrida.
- `fetch` del documento: ~200 ms; el pre-script incluye red y cascada.

## Medición con el mismo CSS en disco (sin red)

Se descargaron el HTML y sus 4 hojas a `/tmp/opencode/wiki-local/`, se
reescribieron los `href` a rutas locales y se renderizó con `file://`:

- `fetch`: **0,5 ms**.
- `styles_pre_script`: **237 ms**.

Por tanto, el presupuesto de 200 ms es **trabajo de motor** (parseo CSS +
resolución de la cascada para el snapshot pre-script), no latencia de CDN.

## Prefetch paralelo: rechazado

Se probó a precargar las hojas externas con `ResourceLoader::load_many_checked`
antes del bucle secuencial:

- Prefetch de 3 URLs: 238 ms; `styles_pre_script` total: 376–554 ms.
- Sin prefetch (conexión keep-alive secuencial): 254–331 ms.

La precarga abre conexiones/TLS adicionales para el mismo origen y empeora el
resultado; se revirtió. El siguiente paso real es optimizar el parseo/resolución
de CSS (o revisar el presupuesto con una medición de motor separada), no la red.

## Desglose del motor (release, HTML+CSS local)

Instrumentación temporal de `collect_styles`, `resolve_base_styles_with_state` y
`finalize_resolved_styles` sobre el mismo corpus local (552 nodos, 1.153 reglas,
233 KB):

| Fase | Tiempo |
|---|---:|
| `collect_styles` (parseo CSS) | 90–131 ms |
| `resolve_base_styles` (cascada) | 64–80 ms |
| `finalize_resolved_styles` | 4–8 ms |
| **`styles_pre_script` local** | **158–212 ms** |

El motor ya está en torno al presupuesto; la corrida live añade la descarga de
los 233 KB. No hay un hot spot de un solo dígito que explique el fallo: para
cerrar el WP hace falta una optimización mayor del parseo/cascada o separar la
medida de red de la de motor. La instrumentación se retiró y no se fusionó.

## Cascada pre-script paralela: neutral a 552 nodos

Se probó a usar `resolve_document_cascade_parallel` con los workers por defecto
en la pasada pre-script (antes iba con `threads = 1`):

- Secuencial local: 158–212 ms.
- Paralelo local: 165–229 ms.
- PNG resultante byte-idéntico (md5 `17888e5164585be86d7a917444d4f4e5`).
- Live: 510–956 ms, dominado por la descarga de CSS.

El umbral paralelo (512 nodos) es demasiado bajo: para 552 nodos el coste de
crear hilos no compensa. Se revirtió; el siguiente paso sigue siendo reducir
parseo/cascada o separar red de motor, no añadir hilos.

## HN: el presupuesto live es un RTT, no el motor

Mismo HTML + `news.css` (7,4 KB) en local, release:

- `styles_pre_script` local: **30–59 ms**.
- Live (`https://news.ycombinator.com/`), 5 corridas: **206–253 ms**.
- `fetch` del documento live: 750–806 ms.

El motor está muy por debajo de 200 ms; la hoja tarda ~200 ms porque el
servidor tarda ~750 ms en servir el documento y la petición CSS paga su propio
RTT. Ninguna optimización de parseo/cascada mueve ese número. Para cerrar
`WP-SITE-hn` hace falta caché HTTP persistente/preconexión real o medir el
trabajo de motor separado de la red; no un cambio en el parser.

## Parseo vs compilación de reglas

Instrumentación dentro de `build_author_stylesheet_collection` (Wikipedia local,
1.153 reglas, 233 KB):

| Sub-fase | Tiempo |
|---|---:|
| `parse_stylesheet` (tokenizar/parsear) | **64,5 ms** |
| `add_stylesheet` (compilar reglas, `@media`, índices) | **66,1 ms** |
| `resolve_base_styles` (cascada) | 64–80 ms |

El coste está repartido casi a partes iguales entre parseo y compilación; no hay
un único hot spot. Paralelizar solo el parseo de las 4 hojas ahorraría ~10 ms
(la hoja grande domina), insuficiente para el presupuesto y sin efecto en el
fallo live. Se retiró la instrumentación.

## Parseo directo de bloques anidados (aplicado)

`add_rules` serializaba cada bloque `@media`/`@supports`/`@layer`/`@container`
y lo volvía a tokenizar antes de parsearlo. Ahora `TokenStream::from_component_values`
aplana los `ComponentValue` ya tokenizados y `parse_stylesheet_from_values` los
parsea directamente, sin el round-trip a texto.

- Wikipedia local (release): `styles_pre_script` **151–165 ms** (antes 158–212 ms).
- PNG byte-idéntico (`17888e5164585be86d7a917444d4f4e5`).
- Tests de equivalencia: `parse_stylesheet_from_values(values)` ==
  `parse_stylesheet(serialize_component_values(values))`.
- Live sigue por encima de 200 ms porque añade la descarga de 233 KB.

## Parseo paralelo de hojas de nivel superior: neutral

Se precargaron las hojas externas y se parsearon en paralelo (hasta 4 hilos),
manteniendo el orden de la cascada y las advertencias:

- Wikipedia local: **153–209 ms** (antes 151–165 ms con parseo secuencial).
- HN local: 30 ms.
- PNG byte-idéntico.

La hoja de 196 KB domina el parseo; repartir las otras tres no compensa el
coste de hilos y la varianza. Se revirtió: el cuello real es el parser de esa
hoja, no la falta de paralelismo.

## Parser de la hoja grande tras el parseo directo

Medición por hoja (release, Wikipedia local):

| Hoja | Tokenize | Parse | Reglas |
|---|---:|---:|---:|
| 196.828 B | 11,4 ms | 12,0 ms | 445 |
| 18.768 B | 1,5 ms | 2,0 ms | 176 |
| 17.448 B | 0,5 ms | 0,8 ms | 121 |
| 8.595 B | 0,4 ms | 0,6 ms | 65 |

El parseo completo de las cuatro hojas suma **~29 ms**; la hoja de 196 KB
(tokenize 11,4 + parse 12,0) ya no es el cuello. El resto del coste local es la
cascada (64–80 ms) más compilación de reglas, y el live añade la descarga.
Optimizar más el tokenizer solo puede ahorrar unos pocos ms: no mueve el
presupuesto live de 200 ms.
## Perfil por fases e índice de selectores (aplicado, 2026-12-01)

Se perfiló la etapa completa con instrumentación temporal (timers `Instant`
gated por `MEGI_PROF`, ya retirada) sobre el snapshot local de Wikipedia y el de
github (2082 nodos, 2,56 MB de CSS en 19 hojas). No hay `perf` ni
`cargo-flamegraph` en la máquina (`perf_event_paranoid=2`), así que el reparto
sale de timers por fase, no de un muestreo.

Reparto de `styles_pre_script` en github local (≈220 ms instrumentado):

| fase | ms | % | dentro de la fase |
|---|---:|---:|---|
| `collect_styles` (parseo) | 50 | 23 % | tokenize 20; `Declaration::raw_value` (`serialize_component_values`) 10; reglas/bloques anidados ~20 |
| `collect_styles` (compilación) | 65 | 30 % | `parse_selectors` 19,6; `expand_declarations` 9; preludio serializado 6,3; inserción en el índice 4; resto (dispatch `@media`/`@supports`, `@layer`, push) ~26 |
| `resolve_base_styles` | 80 | 36 % | matching de candidatos 47; recolección de candidatos 21; `::before`/`::after` 18; `ComputedStyle::compute` 5,4; claves de caché + `owned_declarations` 1,7 |
| `finalize` | 4 | 2 % | — |

Wikipedia local (552 nodos, 233 KB): pre-script 24 ms = `collect_styles` 14
(parseo 4,7 + compilación 6,4) + `resolve_base_styles` 9,5. `@media`/`@supports`
se evalúan al añadir cada hoja y quedan dentro del "resto" de compilación: no
hay un contador separado, su coste es el preludio serializado (medido) más el
matcheo del `MediaContext`, que en estas hojas no destaca.

Cuello real del matching: `candidates_total` era **3 154 461** (≈1 515 selectores
por elemento y por pasada) para 2 082 nodos. El 45,5 % de esos candidatos venían
del bucket `slow` (1 434 498), y de los 689 selectores `slow` la mayoría eran
`[hidden]`/`[data-*]`/`[aria-*]`: 362 selectores de atributo evaluados contra
*todos* los elementos.

### Cambios aplicados

1. `crates/css/src/cascade/index.rs` (nuevo, extraído de `chunk1.rs` que estaba
   en el tope de 500 líneas): el índice gana un cuarto bucket, `by_attribute`,
   con la clave tomada del último atributo del compuesto derecho (Selectors 4
   §6.1: los nombres de atributo se pliegan a ASCII minúscula en la comparación,
   así que la clave solo puede producir falsos positivos).
2. Los selectores cuyo compuesto derecho nombra un pseudo-elemento van a un
   índice propio (`Buckets` separados para elemento y pseudo-elemento).
   `CompoundSelector::matches` los rechaza de entrada (Selectors 4 §3.1) y
   `matches_for_pseudo` los exige, así que la separación es exacta: la pasada de
   elemento deja de evaluarlos y la de `::before`/`::after` deja de filtrar los
   de elemento.
   Los tests de equivalencia ya comparaban la cascada indexada contra la
   fuerza bruta, pero nada aseguraba que el índice *pode* trabajo; los tests
   contadores de `crates/css/src/cascade/index_tests.rs` fallan con el
   comportamiento anterior (un elemento sin `data-knob-N` recibía las 40 reglas
   de atributo como candidatas; la pasada de elemento recibía los selectores
   `::before`).

3. `crates/css/src/serialize.rs` (nuevo, extraído de `rule.rs`): un solo buffer
   con reserva previa en vez de una `String` por bloque/función anidada más
   `trim().to_string()`; números y escapes se formatean con `write!` en vez de
   `to_string()`/`format!`; identificadores planos se copian tal cual.
   De paso corrige un fallo real: `str::trim` recortaba U+00A0, que en CSS es
   contenido, no whitespace (§3.3). Test de contrato nuevo en
   `crates/css/tests/serialization.rs`.

### Medición (mismo binario, 5 repeticiones intercaladas A/B)

A = `c44d62d2`, B = cambio; mediana [rango] en ms, `--json` → `timings_us`:

| sitio | `styles_pre_script` A | B | Δ | PNG |
|---|---|---:|---:|---|
| github local (1024×4000) | 217,8 [214,7–242,4] | **195,0** [183,0–206,5] | −10,5 % | idéntico `2cfc6c546dd07796c27e3076ead1db07` |
| wikipedia local | 22,7 [21,3–25,4] | **21,6** [20,8–23,0] | −4,8 % | idéntico `17888e5164585be86d7a917444d4f4e5` |
| rust-lang local | 9,3 [8,4–9,9] | **8,9** [8,4–10,9] | −4,3 % | idéntico `6ea1330024a0d2db7eb4b7990171c780` |
| hn local | 4,6 [3,5–5,6] | **3,9** [3,5–5,4] | −15 % | idéntico `a9c805684ea730167c15328bb310c6f3` |

Live (misma tabla, 5 repeticiones): github 635,0 [626,1–777,1] → 599,3
[575,1–712,4]; wikipedia 131,1 [120,8–178,8] → 158,6 [121,6–318,9] (una corrida
de 318,9 ms de red arruina la mediana; el motor local dice −1,1 ms). En live el
PNG de github **no** es comparable byte a byte: la página cambia entre corridas
con el mismo binario (tres corridas seguidas dan tres md5 distintos).

Contadores internos del perfil (github local): `candidates_total`
3 154 461 → **584 020** (−81,5 %); bucket `slow` 1 434 498 → 680 814; matching
47 → 45 ms; pasada de pseudo-elementos 18 → 3,4 ms; `resolve_base_styles`
110 → 80 ms; preludio serializado 6,3 → 3,4 ms; `raw_value` 10 → 6,5 ms.

### Limitaciones

- El presupuesto de 200 ms **sigue incumplido**: github local queda en 195 ms de
  motor y en live se le suma la descarga de 2,5 MB de CSS; wikipedia live sigue
  dominada por RTT (≈110 ms de los 131).
- `parse_selectors` (19,6 ms) sigue partiendo de texto: `compile_style_rule`
  serializa el preludio y lo re-tokeniza. Eliminarlo exige un parser de
  selectores sobre `ComponentValue`, que es un cambio grande, no uno pequeño.
- `tokenize` (20 ms) es el tokenizador completo de la hoja y no se ha tocado.
- Los buckets de atributo y pseudo-elemento no reducen el bucket `slow`
  restante (327 selectores: pseudo-clases solas, `*`, `:root`), que sigue
  evaluándose contra todos los elementos.
## Cascada: selector vs construcción de estilo

Medición previa de `resolve_single_element` (Wikipedia local, 552 nodos) que
motivó el índice descrito arriba. El intento que se revirtió fue un **filtro en
tiempo de resolución** (marcar cada `Candidate` con su pseudo-elemento y saltar
`::before`/`::after` al resolver elementos): no movió la aguja (25,2–27,9 ms)
porque el coste estaba repartido entre selectores reales. El cambio que sí mide
es distinto: separa los buckets **al insertar** y recoge los candidatos de
pseudo una sola vez por elemento (18,3 → 3,4 ms), por eso ambos registros se
conservan: el negativo documenta qué no funcionó.

Perfilado de `resolve_single_element` (Wikipedia local, 552 nodos):

| Sub-fase | Tiempo |
|---|---:|
| `parse_inline_style` | 0,24 ms |
| hints presentacionales | 0,15 ms |
| `candidate_selectors` | 6,2 ms |
| matching de selectores | **25,3 ms** |
| `ComputedStyle::compute` | 16,3 ms |

El matching domina. Se probó a marcar cada `Candidate` con su pseudo-elemento y
saltar los `::before/::after` al resolver elementos normales: **sin cambio
medible** (25,2–27,9 ms). El coste está repartido entre muchos selectores
reales, no en reglas de pseudo mal filtradas; se revirtió.

## Intento descartado: volcar las 45 caras de una sola vez

Se cambió `load_webfonts_with_system_fonts` para precargar la primera fuente de
cada `@font-face` con `load_many_checked` (45 caras en rust-lang.org):

```text
prefetch de 45 URLs: 8,62 s
fonts_loaded:        45 / 45
fonts (render):      7,1–7,5 s  (igual que antes)
```

`load_many_checked` abre conexiones TLS por petición; con 2 vCPU y el CDN de
rust, el paralelismo no reduce el tiempo (el lote se comporta como secuencial).
El cambio se revirtió: no hay mejora medible y añadía complejidad. La vía real
para estos 7,5 s es multiplexación HTTP/2 real sobre una conexión o caché
persistente, no paralelizar conexiones.

Las cifras de este apartado son de otra ventana de red que las de
«Webfonts en oleadas acotadas», y no son intercambiables: aquí se pidió todo
de golpe y el lote se comportó como secuencial.

> **Nota (2026-12-01)**: este A/B quedó superado por `262d8a9c`, la
> planificación por oleadas de 12 caras que sí se fusionó y mejoró `fonts` de
> 818,9 a 479,9 ms en `www.rust-lang.org` y de 919,7 a 465,8 ms en
> `blog.rust-lang.org`. La conclusión «paralelizar conexiones no sirve» era
> específica de pedir las 45 a la vez en esta ventana de red, no del lote
> acotado con reutilización de conexiones inactivas.


## Webfonts en oleadas acotadas (aplicado)

El defecto 4 de [`REAL-SITE-VISUAL-AUDIT.md`](REAL-SITE-VISUAL-AUDIT.md) medía
`fonts` a **7.461 / 7.732 ms** en `www.rust-lang.org` y `blog.rust-lang.org`
(45 caras, ~190 ms de TTFB cada una) porque `webfonts.rs` pedía una cara por
`load_checked`, en serie, mientras `load_many_checked` seguía sin usarse.
Ahora `crate::webfonts_fetch` planifica los candidatos `src` de toda la página y
pide **oleadas de hasta `megi_net::MAX_BATCH_CONCURRENCY` (12) caras** por
`load_many_checked`; el registro sigue recorriendo las caras en orden de
declaración, así que el PNG no cambia.

```bash
cargo build --release -p megi-render --locked
render https://www.rust-lang.org www.png --width 1024 --height 768 --json
render https://blog.rust-lang.org blog.png --width 1024 --height 768 --json
```

Siete corridas intercaladas antes/después por sitio (misma ventana de red,
mediana de `timings_us.fonts`; el máximo es la corrida con la CDN más fría):

| Sitio | `fonts` antes | después | factor | `total` antes | después | factor |
|---|---:|---:|---:|---:|---:|---:|
| www.rust-lang.org | 883.471 (máx 1.532.058) | **532.925** (máx 704.033) | **1,66×** | 1.402.031 | 1.162.006 | 1,21× |
| blog.rust-lang.org | 868.933 (máx 1.115.312) | **521.950** (máx 733.286) | **1,66×** | 1.837.461 | 1.371.005 | 1,34× |

`fonts_loaded = 45`, `fonts_failed = 0`, `font_bytes = 698.052`,
`display_items = 241 / 888` y el md5 del PNG
(`f875271928634a7a160669f27c4a6b64` / `317c922a65782a49db3414ac8fdcf317`) son
idénticos antes y después: se paga menos tiempo, no se pinta otra cosa. Además,
ni una corrida nueva dispara un aviso de `performance budget`, mientras que las
antiguas seguían avisando (`total 8.371 ms > 3s`, `styles_pre_script 702 ms > 200ms`).

El TTFB deja de pagarse 45 veces y se paga una vez por oleada, así que la
ganancia crece con lo fría que esté la CDN: en la misma ventana, la primera
corrida del binario antiguo con la caché del borde vacía costó
**6.955.955 / 7.291.903 µs** (www/blog) frente a ≤ 1.182.752 µs de todas las
corridas nuevas.

El suelo que queda son 4 oleadas × ~120 ms: `load_many` abre una conexión (TLS
completo) por worker, mientras que el bucle secuencial reutilizaba una conexión
caliente (~19 ms por fichero). Bajarlo exige reutilizar el pool en caliente
dentro de `load_many`, no más hilos.

### Tope por fichero: 8 MiB → 16 MiB (mitad del presupuesto de página)

El tope de 8 MiB descartaba una cara real: en
`https://www.iana.org/domains/root/db` la advertencia era
`web font .../NotoSans-Japanese.fdf96f36f855.ttf is too large (9586480 bytes > 8388608)`.
Ese fichero es un **TTF sin comprimir**, así que codificado == descodificado ==
**9,59 MB** de memoria del `FontDatabase` (que admite 64 MiB): cabe de sobra en
el presupuesto de página de 32 MiB (4,9 MB + 9,59 MB = 14,5 MB, 45 %).

| iana.org/domains/root/db | antes | después |
|---|---:|---:|
| `fonts_loaded` / `fonts_failed` | 5 / 1 | **6 / 0** |
| `font_bytes` | 4.909.516 | 14.495.996 |
| `timings_us.fonts` | 1.686.097 | 3.439.119 |
| md5 del PNG (1024×768) | `73b7363f…` | `73b7363f…` (idéntico) |

CSS Fonts 4 §4.3.3 define la lista de candidatos `src`, no un presupuesto de
bytes, así que ambos topes son política del motor. El que protege la memoria es
el **total de página**; el tope por fichero existe solo para que una cara no
consuma el presupuesto entero y muera de hambre a las siguientes (#665). Por eso
queda definido como `MAX_WEB_FONT_TOTAL_BYTES / 2`, con dos aserciones en tiempo
de compilación: nunca por encima de `megi_net::http::DEFAULT_MAX_RESPONSE_BYTES`
(16 MiB, el techo real del transporte) y siempre la mitad exacta del presupuesto.
El coste medido es el del fichero: 9,59 MB de descarga en esa página, con el
viewport de 1024×768 byte-idéntico porque ningún glifo visible lo usa todavía.

## Hojas de estilo externas: una oleada antes de la cascada (aplicado)

`build_author_stylesheet_collection` recorría los `<link rel=stylesheet>` en orden y
esperaba cada TTFB antes de pedir el siguiente. Ahora calienta la caché del
`ResourceLoader` con una única oleada `load_many_checked` (máximo 12) antes del
recorrido; el recorrido sigue parseando y añadiendo las hojas en orden de
declaración, así que la cascada, SRI, CSP y los avisos de fallo no cambian.

Test local reproducible (`crates/render/tests/css_batch_tests.rs`): servidor HTTP
en `127.0.0.1`, cuatro hojas con 120 ms de latencia cada una. La aserción exige
`styles_pre_script < 240 ms` (la ruta serial costaría ~480 ms más parseo):

```bash
cargo test -p megi-render --test css_batch_tests
# 1 passed; styles_pre_script por debajo de dos latencias
```

Medición live release 1024×768 tras el cambio:

```text
archlinux.org: styles_pre_script 360 → 300 ms (total 4151 → 2150 ms, varianza de red)
www.rust-lang.org: styles_pre_script 900 → 672 ms (total y fonts dominados por la CDN)
```

Sigue por encima del presupuesto de 200 ms: la oleada elimina TTFBs seriales, pero
no el parseo/cascada ni la latencia de la CDN. No cierra `WP-SITE-archlinux` ni
`WP-SITE-rust`.

## Perfil por fases de `styles_pre_script` y dos optimizaciones de cascada (2026-12-01)

El `perf` del host no sirve (`perf_event_paranoid=2`), así que el reparto se hizo
con contadores `AtomicU64` temporales por fase, activados con `MEGI_PROF=1` y
retirados antes de commitear. Snapshots `file://` de los mismos sitios del gate
(HTML + hojas descargadas con `curl`, `--system-fonts`, 1024×768), una corrida
fría por sitio; `element_count` del JSON subestima el trabajo porque
`dom_summary` solo cuenta descendientes de `<body>`.

### Reparto medido (ms, corrida fría, binario instrumentado)

| sitio | token+parse hojas | selectores+decls | matching (`base_cascaded`) | clave de caché | `owned_declarations` | `compute` | pseudo | elementos resueltos | candidatos |
|---|---|---|---|---|---|---|---|---|---|
| `daringfireball.net` | 1,8 | — | 2,0 | 0,7 | 0,5 | 0,6 | 0,4 | 896 | 17 627 |
| `lobste.rs` | 2,4 | — | 1,4 | 0,1 | 0,2 | 0,5 | 0,4 | 813 | 11 100 |
| `blog.rust-lang.org` | 4,8 | 1,9 | 2,2 | 1,1 | 0,7 | 0,3 | 0,9 | 1 787 | 21 312 |
| `sqlite.org/lang_select.html` | 0,4 | — | 4,8 | 3,9 | 2,4 | 21,1 | 7,0 | 15 797 | 63 703 |
| `iana.org/domains/root/db` | 7,2 | 2,7 | 61,3 | 33,6 | 23,9 | 1,9 | 14,2 | 27 972 | 494 899 |
| `rsms.me/inter` | 3,4 | — | 8,9 | 3,7 | 2,3 | 8,1 | 2,6 | 3 730 | 78 816 |

Dos formas de derrochar tiempo distintas:

- **`iana.org`** (28 k elementos, 99,3 % de aciertos de caché): el coste está en
  el trabajo *por elemento* — hashear nombre+valor de cada declaración ganadora
  (33,6 ms), materializar `owned_declarations` (23,9 ms) aunque el estilo venga
  de la caché, y las inserciones en los mapas por nodo (~24 ms).
- **`sqlite.org`**: 12 354 de sus 15 797 elementos son `<path>`/`<polygon>/<text>`
  de diagramas pikchr con `style="..."` en línea. La cascada parseaba ese
  atributo por elemento (19,2 ms) y **excluía del caché** cualquier elemento con
  estilo en línea, así que cada uno pagaba además su `ComputedStyle::compute`
  completo (21,1 ms).

### Aplicado: clave de caché por identidad + caché de `style="..."`

1. `style_cache_key` identifica la declaración ganadora por *identidad*
   (`source_order` + `declaration_order` + nombre) en vez de rehashear su
   `raw_value`; el árbol ya está congelado en el `StyleCollection` durante la
   pasada. Con la clave calculada desde los ganadores, el acierto de caché se
   consulta **antes** de `owned_declarations`, así que un acierto ya no asigna un
   `String` por propiedad ni construye el mapa (23,9 ms → 0,3 ms en `iana.org`).
2. Los `style="..."` se memoizan por texto en un `InlineStyleCache` que reparte
   `Arc<[Declaration]>` inmutables: el atributo se parsea una vez por pasada y,
   al dejar de ser un buffer por elemento, los elementos con estilo en línea
   pasan por el caché como cualquier otro. Como todos los ganadores en línea
   comparten un `source_order` sintético, la clave incluye el valor solo en ese
   caso (`hash_values`), que es lo que impide que `color: red` y `color: blue`
   compartan estilo cacheado: el test
   `repeated_inline_styles_share_work_without_aliasing_colors` falla si se quita.
3. El bucket de tag del índice se lee con el nombre del elemento tal cual cuando
   ya está en minúsculas, sin `to_ascii_lowercase()` por elemento.

### Antes/después (binarios limpios, 7 corridas alternas, mediana)

`styles_pre_script` en ms; la máquina tenía otros agentes compilando (load
1,9–5,1 durante la tanda), por eso se alternan los dos binarios y se comparan
medianas y mínimos del mismo hueco de carga.

| sitio | antes | después | Δ |
|---|---|---|---|
| `daringfireball.net` (snapshot) | 7,45 | 6,99 | −6,2 % |
| `lobste.rs` (snapshot) | 9,18 | 8,47 | −7,7 % |
| `blog.rust-lang.org` (snapshot) | 14,45 | 13,56 | −6,2 % |
| `sqlite.org/lang_select.html` | 79,62 | 41,31 | **−48,1 %** |
| `es.wikipedia.org/wiki/Rust` (snapshot) | 3,64 | 3,20 | −12,1 % |
| `rsms.me/inter` | 21,26 | 20,50 | −3,6 % |
| `iana.org/domains/root/db` | 203,16 | 165,67 | **−18,5 %** |

PNG byte-idéntico (md5 iguales con el binario de `main` y con el nuevo) en los
siete: `df a5dadee5`, `lobsters fde1d816`, `rustblog 6086faa9`,
`sqlite 60c05a01`, `wiki 09581b90`, `inter 9098cf69`, `iana 0c5c5ae9`.

### Descartado: reservar capacidad de los mapas por nodo

Reservar `styles` y `style_keys` con el alto nivel del arena
(`doc.allocated()`) evitaba el rehashing: `sqlite.org` 79,6 → 38,2 ms y
`rsms.me/inter` −13 %, pero **`iana.org` empeoraba 41 ms** (166,4 → 207,3) porque
el arena cuenta también nodos de texto (decenas de miles en esa página) y solo
los elementos reciben estilo: la reserva sobraba por un factor grande y el
`mmap`+page faults de decenas de MB se comía la ganancia. Se revirtió. La
alternativa (contar elementos vivos antes de la pasada) necesita una API nueva en
`megi-core`; queda como candidato si `sqlite.org` vuelve a acercarse al
presupuesto.

### Qué sigue

`iana.org` sigue por encima de 200 ms y su techo ya no está en el trabajo
repetido: quedan 61 ms de *matching* (494 899 comparaciones, 111 ns cada una) y
~24 ms de inserciones en los mapas `NodeId → ComputedStyle`. Bajar eso pide o
menos candidatos por elemento (mejor índice) o cambiar el contrato de salida
(devolver un `Vec` indexado por slot en vez de dos `HashMap`), que es un cambio de
API de la cascada, no una optimización local.

Nota de red: en vivo estas páginas siguen dominadas por el `fetch` de las hojas
(`daringfireball.net` ~430 ms de `curl` en serie para 3 hojas de 25 KB), así que
el presupuesto de 200 ms en vivo no se cierra solo con motor; los sitios
mencionados arriba son los que sí están dominados por trabajo de cascada.
