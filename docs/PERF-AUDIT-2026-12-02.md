# Auditoría de rendimiento en webs reales — 2026-12-02

Medido sobre `origin/main` con `target/release/render` (perfil release, 8 hilos de
rasterizado), ancho 1280, alto 800, fuentes del sistema. Todos los números son
conseguidos, no estimados: cada fila sale de un `--json` real y de un reloj de pared.

## 1. Qué pasaba

Tres webs grandes no cargaban o tardaban medio minuto. No era la red ni el layout:
eran dos fallos distintos con el mismo síntoma.

| Sitio | Antes | Ahora | Causa raíz |
|---|---|---|---|
| `github.com` | **OOM-killed** (SIGKILL, ~4 GiB) | 7,85 s (4699 items) | `ffmpeg` decodificaba **todo** el vídeo a RGBA en RAM |
| `youtube.com` | 29,7 s (2078 items) | **4,15 s** (1606 items) | bundle de 10,97 MB: parseo + interpretación secuenciales |
| `youtube.com/watch` | 37,3 s (1013 items) | **12,49 s** (626 items) | el mismo bundle más el segundo chunk de la SPA |
| `instagram.com` | 4,4 s | 3,44 s | scripts medianos |
| `x.com` | 2,9 s | 1,11 s | scripts pequeños; dominaba la red |
| `es.wikipedia.org` | 5,0 s | 4,55 s | sin cambios: no tiene scripts grandes |
| `archlinux.org` | 1,1 s | 1,1 s | sin scripts grandes |

## 2. Causa raíz nº 1 — el decodificador de medios no tenía presupuesto

`crates/render/src/media.rs` pide `decode_media(&bytes, &MediaLimits::default())`, y
`crates/image/src/media/external.rs` llamaba a `ffmpeg` con:

```text
ffmpeg -i input -map 0:v:0 -f rawvideo -pix_fmt rgba -
```

Dos problemas, ambos fatales:

1. `Command::output()` lee el pipe **hasta EOF** dentro de un `Vec`, y `-frames:v` no
   estaba puesto: el vídeo entero se decodificaba a RGBA. Un `<video>` de 1 minuto a
   1080p son ~10 GB de raw; el `Vec` crece duplicando, así que el asignador pide 4 GiB
   de golpe y el proceso muere. La traza lo dejó claro:
   `memory allocation of 4294967296 bytes failed` →
   `megi_image::media::external::run_ffmpeg` ← `decode_with_ffmpeg` ←
   `megi_render::media::decode_single_media_node`.
2. Los topes de `MediaLimits` (`max_video_frames: 64`, `max_audio_samples: 4M`) se
   comprobaban **después** de tener el buffer entero: servían para rechazar, no para
   evitar la reserva. Y `frame_bytes × 64` tampoco es un tope, porque crece con la
   resolución (4096² × 64 = 4,3 GiB).

GitHub tiene dos `<video>` (`hero-light-*.mp4` y el de Copilot Fusion en AV1), por eso
era la única web que tumbaba el navegador.

**Arreglo** (`crates/image/src/media/external.rs`):

- `run_ffmpeg(input, args, max_bytes)` lee con `take(max_bytes + 1)` y devuelve
  `MediaError::LimitExceeded` si se pasa, matando al hijo. Sin `Command::output`, sin
  buffer ilimitado, y `stderr` a `Stdio::null()`.
- El vídeo pide `-frames:v N`, con
  `N = min(max_video_frames, MAX_DECODED_BYTES / frame_bytes)` y
  `MAX_DECODED_BYTES = 96 MiB` como techo absoluto.
- El audio pide `-t <segundos>` derivado de `max_audio_samples`, y su pipe se corta en
  `max_audio_samples × channels × 4` bytes.

Regresión en `crates/image/tests/media/media_budget_tests.rs` (4 tests): el presupuesto
de frames llega a ffmpeg, el techo absoluto gana a `frame_bytes × frames`, un
presupuesto de audio minúsculo no produce un track completo, y el fixture sigue
reconociéndose como WebM.

## 3. Causa raíz nº 2 — un bundle de 11 MB cuesta 20 s

Perfilado offline del bundle real de YouTube
(`crates/js/tests/eval_profile.rs`, `#[ignore]`, `MEGI_PROFILE_FILE=…`):

```text
profile: 10965017 bytes, parse 8831 ms, evaluate 10308 ms, total 19140 ms
```

Es decir, **46 % parseo y 54 % ejecución**. Boa no tiene JIT y su parser va a ~1,2 MB/s.
Con `MEGI_TRACE_SCRIPTS=1` se ve que un único fichero explica casi todo el render:

```text
trace: 10965017 B  23742 ms classic https://www.youtube.com/s/_/ytmainappweb/…/kevlar_base…
trace:   841331 B      18 ms classic inline-script-12
trace:   109373 B      46 ms classic …/webcomponents-all-noPatch.js
```

Los otros 41 scripts suman menos de 200 ms. No hay nada que optimizar en el motor: el
coste es proporcional a los bytes que se le entregan.

**Decisión medida, no estética:** `DEFAULT_MAX_SCRIPT_BYTES` baja de 16 MiB a 2 MiB
(`crates/render/src/scripts/types.rs`). Un script que no cabe en 4 MiB cuesta más de
~7 s de reloj antes del primer pintado; saltarlo deja el resto de la página viva.
Medido:

| Límite por script | YouTube home | Items | GitHub | Items |
|---|---|---|---|---|
| 16 MiB | 24,7 s | 2078 | 34,1 s (scripting 4,4 s) | — |
| 4 MiB | 4,0 s | 1606 | 7,9 s (scripting 4,4 s) | 4699 |
| **2 MiB** | **4,1 s** | **1606** | **4,7 s (scripting 1,2 s)** | **4653** |

2 MiB gana porque el bundle grande de GitHub (2,97 MB) ya no se ejecuta y el resto de la
página —que el HTML del servidor trae completa— se pinta igual. Por debajo (1 MiB) se
pierden scripts pequeños legítimos: 4586 items y el mismo tiempo.

Además se añadió `--max-script-bytes N` para poder subirlo por sitio sin tocar código.

## 3-bis. Causa raíz nº 3 — subconjuntos de webfonts que no pueden pintar nada

Las hojas al estilo Google Fonts declaran una cara por script y peso (`latin`, `latin-ext`,
`cyrillic`, `greek`, `vietnamese`) con su `unicode-range`. El motor descargaba **todas** y solo
usaba `unicode-ranges` para elegir glifos después de tener el fichero: una página en latín
bajaba las tablas `glyf` cirílicas y griegas completas.

Arreglo en `crates/render/src/webfonts.rs`: `load_webfonts_for_document` recorre el texto del
documento, resume los codepoints usados en intervalos contiguos (`used_codepoint_ranges`, con
tope de 65 536) y descarta antes de descargar toda cara con `unicode-range` que no intersecte
(`ranges_intersect`, CSS Fonts 4 §4.5). Lo descartado se cuenta en `fonts_skipped`, separado de
`fonts_failed`, porque no es un fallo. Regresión en
`crates/render/tests/webfont_unicode_range_tests.rs` (2 tests, RED sin el filtro).

Medido en YouTube: `fonts` 1,29 s → 0,91 s y `font_bytes` 20,6 MB → 3,7 MB en la corrida con
subconjuntos. **Aviso honesto:** YouTube sirve hoy Roboto desde un CSS sin `unicode-range`
(11 caras, 20,6 MB, `fonts_skipped: 0`), así que en su caso el filtro no aplica y el coste
sigue ahí; el ahorro aparece en cualquier web con subsets, que es la mayoría de las que usan
Google Fonts.

## 3-ter. Causa raíz nº 4 — caras de una familia que nadie selecciona

El filtro anterior mira el texto; este mira los estilos. Una hoja puede declarar cinco pesos
de la misma familia y la página usar dos. Se recogen los pares `(familia, peso)` de los estilos
computados (`font_subsets::used_face_keys`) y se descarta antes de descargar toda cara que
ninguno seleccione (`face_is_used`, CSS Fonts 4 §5.1). Si el filtro dejaría el conjunto vacío
—página estilizada por script más tarde— no se aplica: se prefiere descargar de más a quedarse
sin tipografía.

Medido en `youtube.com`: `fonts` **1,23 s → 0,28 s**, `font_bytes` **20,6 MB → 0,12 MB**,
caras 11 → 1, `fonts_skipped: 51`. Total de la página **4,11 s → 3,01 s**. Regresión en
`crates/render/tests/webfont_unicode_range_tests.rs::a_weight_the_page_never_selects_is_not_fetched`
(RED sin el filtro, con una cara 700 apuntando a un fichero inexistente).

## 4. Dónde se va el tiempo ahora

Desglose de `RenderTimings` (segundos) en el estado posterior:

| Sitio | total | scripting | fetch | styles | fonts | items |
|---|---|---|---|---|---|---|
| youtube home | **3,01** | 0,73 | 0,37 | 0,47 | **0,28** | 1606 |
| youtube watch | **5,55** | 1,63 | 0,81 | 0,56 | 1,16 | 245 |
| github | **4,73** | 1,15 | 0,28 | 0,28 | 0,21 | 4653 |
| instagram | 3,44 | 1,89 | 0,45 | 0,00 | 0,51 | 64 |
| x.com | 1,11 | 0,10 | 0,39 | 0,01 | 0,32 | 101 |

- **`scripting` sigue siendo el cuello** en las webs con SPA: entre el 18 % y el 65 %
  del total, y es lo que separa YouTube watch (8,1 s) de YouTube home (0,8 s).
- **`fonts` baja a 0,28 s** en YouTube tras filtrar subconjuntos y pesos: queda una sola
  cara de 124 KB. El segundo coste pasa a ser `styles` (0,47 s).
- **`styles` (0,5 s) es parseo de CSS** de YouTube (~1,1 MB de CSS en 12 hojas), ya
  separado de la adquisición por `styles_fetch` (ver `docs/REAL-SITE-STYLE-BUDGET.md`).
- **`layout`, `paint` y `raster` no aparecen**: 46-50 ms y 16-40 ms en GitHub, 0,2 s en
  YouTube. El motor de layout no es el problema en webs pesadas.

## 4-bis. Segunda pasada: medir dentro del DOM no puede costar un layout

`event_loop` dominaba los renders lentos. Con `MEGI_TRACE_SCRIPTS=1` quedó a la vista que un solo
`run_until` ejecutaba **tres** callbacks de temporizador y tardaba 98 s: no había bucle en el
driver ni recorrido de nodos propio, sino trabajo dentro de un callback de DataTables que mide la
tabla mientras la construye.

El proveedor de layout forzado hacía un `layout_snapshot` completo por cada medición y comprobaba
el presupuesto *después* de calcular la firma de estilos, así que las miles de mediciones de una
misma tarea pagaban un layout entero cada una. Ahora `MAX_PASSES` es 8, hay un presupuesto de
1 500 ms acumulado entre pasadas y la comprobación ocurre antes de `style_dom_signature`,
devolviendo las rects ya cacheadas.

| Medida | Antes | Después |
|---|---|---|
| `iana.org/domains/root/db` total | 107,0 s | 10,6 s / 11,3 s |
| `iana.org/domains/root/db` `event_loop` | 98,8 s | 5,6 s |
| coste del callback de DataTables | 98,5 s | 5,4 s |

Escalado medido de `appendChild` sobre HTML sintético (lineal, sin coste cuadrático): 500 nodos
154 ms, 1000 → 200 ms, 2000 → 354 ms, 4000 → 642 ms, 8000 → 1155 ms (≈0,13 ms por nodo, con
parseo y pintado incluidos).

## 4-ter. Dónde está la memoria: tres mediciones que acotan el pico

`MEGI_TRACE_PHASES=1` ahora imprime el RSS tras parsear, tras ejecutar scripts, al cargar recursos
y antes de rasterizar, y `MEGI_TRACE_PHASES=1` también volca los contadores del realm (`nodes`,
`document_nodes`, `listeners`, `observers`, `records`, `scripts`, `console`).

| Medición | RSS | Nodos | Coste por nodo |
|---|---:|---:|---:|
| `iana` sin scripts (`--no-scripting`) | 284 MB | 44 908 | **6,3 KB** |
| `iana` con scripts | 1 275 MB | 44 908 | 28 KB |
| `wikipedia/Rust` | 100 MB | 1 264 | 79 KB (con todos los estilos del artículo) |
| DOM sintético, 20 000 nodos, sólo `innerHTML` | 123 MB | 20 000 | **4,8 KB** |

Conclusiones que se pueden defender con estos números:

1. El pico de `iana` no está en el layout ni en el raster: tras parsear son 25 MB y tras ejecutar
   los scripts ya son **1 221 MB**. El realm de DataTables añade ~990 MB sobre un DOM de 284 MB.
2. El DOM solo cuesta ~6 KB por nodo (medido también en HTML sintético), así que un documento de
   45 000 nodos se lleva una cuarta parte de giga sin que haya JavaScript de por medio.
3. `boa_engine::gc::force_collect()` en el límite de la etapa de scripts libera lo que quedó
   inalcanzable (1 276 → 1 215 MB en `iana`, 493 MB en GitHub), pero no mueve el pico: lo que
   pesa sigue siendo alcanzable desde el DOM que la página construyó.

## 4-quater. Planificar sólo las caras que la página puede pintar

`FaceSources::plan` deduplica candidatas y sus oleadas transfieren la primera candidata de las
caras siguientes. Planificar **todas** las `@font-face` hacía que una oleada esperase por
subconjuntos que ningún elemento podía pintar: `tokio.rs` declara 36 caras, usa 6, y gastaba 3 s
esperando un subconjunto de 2 KB que se descartaba acto seguido.

Ahora se planifica sobre las caras que sobreviven al filtro de `unicode-range` y de peso. Los
recuentos (`fonts_loaded`, `fonts_skipped`), los topes de bytes y el límite por render no cambian.

| Sitio | Antes | Después | `fonts` |
|---|---:|---:|---:|
| `tokio.rs` | 6,27 s | **3,07 s** | 4,06 s → 0,89 s |
| `youtube.com` | — | 2,79 s | 0,19 s (1 cara) |
| `blog.rust-lang.org` | — | 1,52 s | 0,26 s (6 caras) |
| `rsms.me/inter` | — | 2,23 s | 1,17 s (24 caras) |

## 4-quinquies. Lo que NO es el problema (medido, para no repetirlo)

Tres hipótesis plausibles, las tres descartadas con instrumentos:

**Operaciones DOM.** Un banco por operación sobre 500 nodos (`/tmp/domops/*.html`, diferencias
contra una página base de 101 ms): `querySelectorAll` 200 llamadas +40 ms, `getBoundingClientRect`
2 000 llamadas +55 ms, `classList.toggle` 5 000 +28 ms, `getComputedStyle` 2 000 +16 ms,
`setAttribute` 5 000 +3 ms, `textContent` 2 000 +0 ms. Ninguna operación es catastrófica y
`appendChild` escala lineal (500 nodos 154 ms → 8 000 nodos 1 155 ms). El DOM del motor no tiene
un coste cuadrático escondido.

**Parseo de los bundles.** El script más caro de `doc.rust-lang.org/rustdoc/`
(`book-609e4cb8.js`, 30 932 B, 719 ms dentro de la página) se evalúa en **4 ms** cuando se
ejecuta aislado (`MEGI_PROFILE_FILE=… cargo test -p megi-js --release --test eval_profile`): lo
que cuesta es el trabajo que ese script dispara sobre el documento (resaltado de código de
`highlight.js` sobre todos los bloques), no su análisis sintáctico.

**Escalado del layout.** `zig_learn.html`, la página más pesada del corpus local (251 028
ítems), tarda lo mismo con 1 hilo que con 16: `layout` 0,50 s → 0,45 s, `total` 0,77 s → 0,68 s
(`--parallel-threads N`, bandera nueva). El paralelismo de bloques exige contenedores con ≥16
hijos paralelizables (`MIN_PARALLEL_BLOCK_CHILDREN` en `crates/layout/src/block/parallel.rs`) y
esta página es un bloque grande, así que la fase dominante es secuencial. El margen está en
paralelizar dentro de un contenedor grande, no en añadir hilos.

## 4-sexies. El filtro de caras entiende pesos variables e itálicas

Dos huecos en el filtro dejaban pasar descargas que ningún elemento podía usar:

- `font-weight: 100 900` (fuente variable) no parsea como `u16`, así que
  `face_is_used` devolvía «quizá» y se descargaba la cara. Ahora se interpreta como rango
  inclusivo y se compara con el peso que la página pide.
- Una cara `font-style: italic` se descargaba aunque ningún elemento fuese en cursiva. Ahora se
  descarta la itálica no seleccionada; la cara upright sigue cubriendo la familia, que es lo que
  hace el motor al sintetizar la oblicua (CSS Fonts 4 §5, `font-synthesis` por defecto).

Medido (`--json`, 1280×800):

| Sitio | `fonts` | caras | bytes |
|---|---:|---:|---:|
| `iana.org/domains/root/db` | 0,96 s → **0,30 s** | 4 → 2 | 4,62 MB → **2,18 MB** |
| `blog.rust-lang.org` | 0,36 s | 6 → 3 | 119 612 B → **58 684 B** |
| `youtube.com`, `tokio.rs` | sin cambio | 1, 6 | — |

Total de `iana`: 8,17 s → 7,44 s.

## 4-septies. Lo que cuesta un nodo, y por qué el barrido en serie engaña

`std::mem::size_of` sobre las estructuras del motor (medido con un `example` temporal, borrado
después):

| Estructura | Bytes |
|---|---:|
| `megi_css::ComputedStyle` | **1 672** |
| `megi_layout::LayoutBox` | 232 |
| `megi_core::Node` | 112 |
| `megi_core::ElementData` | 80 |
| `megi_display::DisplayItem` | 128 |

`iana.org/domains/root/db` tiene 44 908 nodos de documento, así que solo los estilos computados
son 44 908 × 1 672 B ≈ **75 MB**; el resto del pico de 284 MB sin scripts se reparte entre la
arena del documento, la lista de pintado (236 458 ítems × 128 B ≈ 30 MB) y las imágenes. Cualquier
recorte serio de memoria pasa por adelgazar `ComputedStyle` (boxear los campos grandes) o por no
materializar estilo para nodos que no se pintan; no hay victoria barata ahí.

**El barrido en serie sobrestima.** Un barrido de las 122 webs en serie reportó `phoronix.com`
19,88 s, pero medido solo da **8,12 s** (`scripting` 5,06 s, 19 scripts, 409 539 B): los últimos
sitios del barrido pagan la contención de CPU y de red de los 120 renders anteriores. Las cifras
de esta auditoría se tomaron de uno en uno; la mediana del corpus live es 2,12 s.

## 4-octies. El pico de iana, desglosado por fase

Con `MEGI_TRACE_PHASES=1` y los hitos nuevos (`document`, `styles`, `fonts`, `images`) en
`crates/render/src/pipeline/resources.rs`:

| Hito | RSS |
|---|---:|
| `document` (HTML parseado, DOM construido) | 25 MB |
| `styles` (cascada completa) | **142 MB** (+117) |
| `fonts` | 144 MB (+2) |
| `images` | **260 MB** (+116) |
| `pre-raster` | 260 MB |

`https://www.iana.org/domains/root/db`, 44 908 nodos de documento. Dos conclusiones que antes eran
sospechas:

* **Los estilos computados cuestan 117 MB**, no los 75 MB que sugiere `size_of` × nodos: el mapa
  añade su sobrecarga de carga y coexiste con la colección de reglas y los pseudo-estilos.
* **Las imágenes cuestan 116 MB** y no dependen del presupuesto de píxeles por defecto: bajar
  `DEFAULT_MAX_TOTAL_DECODED_PIXELS` de 64 M a 32 M no movió el pico (ya se quedaba en ~29 M
  píxeles decodificados), así que el presupuesto no es la palanca aquí.

El DOM en sí son 25 MB: el coste está en lo que se construye *encima* de él.

## 4-octies. El mapa de estilos no es el culpable (medido)

`MEGI_TRACE_STYLES=1` imprime el tamaño exacto del mapa que sale del cálculo de estilos:

```
DBG styles len=27978 cap=28672 entry=1680 map_mb=45.9 content_mb=44.6
phase: document rss=25 MB  ->  phase: styles rss=142 MB
```

Con `iana.org/domains/root/db` y `--no-scripting`, el mapa está bien dimensionado (capacidad 28 672 para 27 978 entradas, sin sobreasignación) y ocupa **45,9 MB**: 44,6 MB de `ComputedStyle` (1 680 B cada uno) más el índice. Pero el paso sube el residente **117 MB**, así que ~71 MB son memoria transitoria del propio cálculo (mapas de declaraciones por nodo y sus claves), no el resultado.

Consecuencia que se dedujo entonces: adelgazar `ComputedStyle` sólo atacaría el 38 % del coste de ese paso, y adelgazarlo es un cambio que cruza `css`, `layout`, `paint` y `render`. La deducción de entonces («guardar `ComputedStyle` detrás de un puntero ya no ahorra nada») quedó **refutada por la medición de 4-decies**: el ahorro no venía de la capacidad del mapa, sino de que cada acierto de la caché y cada snapshot clonaban 1 680 B por nodo.

## 4-decies. Compartir el payload de `ComputedStyle` (arreglado)

Sonda nueva sobre la cascada real de `iana.org/domains/root/db` con `--no-scripting`
(instrumentación temporal en `crates/css/src/cascade/chunk4/document.rs`, retirada
después):

```text
style-stats: entries=27979 unique_fingerprints=98 unique_values=99 unique_keys=118 cache=58 seen=116 hits=27803
style-stats: entries=27978 unique_fingerprints=97 unique_values=98 unique_keys=117 cache=58 seen=114 hits=27803
```

Es decir, **99 estilos distintos para 27 978 elementos**: la caché por valor ya existente
acierta 27 803 veces, pero cada acierto inserta `cached.clone()` y copia los 1 680 B. Los
snapshots de estilos del pipeline y los clones de transiciones multiplican esa copia.
Adelgazar los campos (opción b) toca cuatro crates para ahorrar como mucho una fracción;
compartir el valor ya calculado (opción c) ataca la causa directa.

`crates/css/src/properties/computed/chunk1.rs` separa `ComputedStyleInner` (los campos,
sin cambios de semántica) de `ComputedStyle`, que pasa a ser un `Arc<ComputedStyleInner>`
de 8 bytes con `Deref`/`DerefMut` mediante `Arc::make_mut`: los 27 803 aciertos y los
snapshots comparten puntero, y la animación de un nodo copia el payload sólo cuando
escribe (copy-on-write). Se revisaron los dos constructores de struct en `chunk2.rs` y
`chunk3.rs` y un préstamo mutable en `crates/paint/tests/hit_testing.rs`.

Medición ANTES/DESPUÉS con `MEGI_TRACE_PHASES=1`, mismo binario release, misma URL y
mismas opciones (tres repeticiones; RSS de `phase: styles`):

| Hito | ANTES | DESPUÉS | Delta |
|---|---:|---:|---:|
| `document` | 25–26 MB | 25–26 MB | sin cambio |
| `styles` | **142 / 142 / 143 MB** | **39 / 40 / 40 MB** | **−~102 MB (−72 %)** |
| `fonts` | 146 MB | 49 MB | −97 MB |
| `images` | 148 MB | 76 MB | −72 MB |
| `png` (pico) | **149 MB** | **82 MB** | **−67 MB (−45 %)** |

El golden PNG es byte-idéntico antes y después (`md5sum
c79b2392cb8f487058aee0bfb90a2cae` en seis renders). Regresión nueva en
`crates/css/src/cascade/chunk5/tests/tests_more.rs`:
`identical_elements_share_one_style_payload_and_mutate_independently` comprueba con
`Arc::ptr_eq` que los elementos idénticos comparten payload y que escribir el estilo de
uno no altera al vecino. Test de tamaño en `crates/css/src/properties/computed.rs`
(`size_of::<ComputedStyle>() <= size_of::<Arc<()>>()`).

Descartadas con datos: (a) no materializar estilos de texto no aplica — la sonda da 0
textos estilizados; (b) boxear campos individuales ahorraría menos y cruza cuatro
crates; (d) reservar capacidad en los HashMap de `chunk5.rs` y bajar
`DEFAULT_MAX_TOTAL_DECODED_PIXELS` ya se había medido sin efecto.

## 4-nonies. Las imágenes de fondo se pedían de una en una (arreglado)

`load_backgrounds_with_pseudos` recorría las referencias y hacía `load_no_cors_checked` dentro del
bucle: una ida y vuelta por imagen. Las hojas de estilo y los `<img>` ya usaban el lote
(`load_many_checked`), así que el pase de fondos era el único que seguía secuencial.

Medido con un servidor local que retrasa 50 ms cada respuesta y sirve ocho fondos:

| | `backgrounds` | `total` |
|---|---:|---:|
| antes | 408 ms | 470 ms |
| después | 52 ms | 113 ms |

La segunda medida con lote dio 260 ms (el pool abre unas pocas conexiones por origen), así que la
ganancia depende del paralelismo disponible, pero el orden deja de ser lineal con el número de
imágenes. Regresión: `crates/render/tests/background_prefetch_tests.rs` sirve seis fondos con 60 ms
de retardo en hilos separados y exige que el total quede por debajo del sumatorio secuencial (era
RED con `took 409.636709ms for 6 images of 60ms each`).

## 5. Lo que queda por hacer, por orden de impacto

1. **Caché de compilación por origen.** El 46 % del coste de un bundle es parseo, y una
   SPA vuelve a evaluar los mismos ficheros al navegar (back/forward, recargas). Boa
   0.22 no serializa AST ni `Script` entre contextos, así que el caché solo puede vivir
   dentro de un mismo realm: guardar `(hash del fuente) → Script` y reutilizar el
   `Script` clonado en la segunda evaluación. Es la única vía de ahorro real sin JIT.
2. **Reparto de `fonts` (1,3 s en YouTube).** Cargar solo el subconjunto que el texto
   realmente usa, en vez de cada `@font-face` cuyo `unicode-range` solape con el
   documento.
3. **`scripting` en webs con muchos scripts medianos** (github 4,4 s con 5 scripts):
   aquí no hay un bundle gordo que saltar, así que el coste es del intérprete. Un
   perfilado por función (no solo por fichero) diría si hay patrones patológicos
   (getters/setters, proxies) que el motor resuelve mal.
4. **Medir memoria como métrica de primera clase.** Hoy el renderer no expone RSS pico;
   el OOM se descubrió matando procesos con `ulimit -v`. Añadir `peak_rss` a
   `RenderStats` y un presupuesto de memoria convertiría una clase entera de fallos en
   un error tipado.

## 6. Herramientas de diagnóstico añadidas

- `MEGI_TRACE_SCRIPTS=1` — bytes, milisegundos y origen de cada script ejecutado
  (`crates/render/src/scripts/execution.rs`).
- `MEGI_TRACE_PHASES=1` — RSS al entrar en recursos y antes de rasterizar
  (`crates/render/src/pipeline/final_stage.rs`).
- `MEGI_PROFILE_EVAL=1` — tiempo de `eval` por script, ya normalizado
  (`crates/js/src/runtime/api/core.rs`).
- `crates/js/tests/eval_profile.rs` (ignorado) — separa parseo de ejecución para un
  fichero dado.
- `--max-script-bytes N` — presupuesto por script sin recompilar.

## 7. Cómo reproducir esta tabla

```bash
cargo build --release -p megi-render
for url in https://www.youtube.com/ https://github.com/; do
  ./target/release/render "$url" /tmp/out.png --width 1280 --height 800 --json \
    | grep -o '"timings_us":{[^}]*}'
done
MEGI_TRACE_SCRIPTS=1 ./target/release/render https://www.youtube.com/ /tmp/yt.png 2>&1 \
  | grep '^trace:'
```

## 8. Verificación del cambio de estilos compartidos (rama `wt-stylemem`)

| Comando | Código |
|---|---:|
| `cargo fmt --all -- --check` | 0 |
| `cargo clippy -p megi-css -p megi-render --all-targets -- -D warnings` | 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 0 |
| `cargo check --workspace --no-default-features` | 0 |
| `cargo check --workspace --all-targets` | 0 |
| `cargo test -p megi-css` | 0 |
| `python3 tools/check_arch.py` | 0 (`39 legacy items (informational)`) |
| `python3 tools/check_docs_links.py` | 0 |
| `cargo test --workspace` | 101 — dos fallos preexistentes (ver abajo) |
| `deslop-please --allow .deslop-please.allow` | 1 — 22 hallazgos preexistentes en `megi-rune`/`megi-js`, ninguno en los ficheros tocados; en HEAD limpio da 23 |

`cargo test --workspace` falla en `crates/layout/tests/replaced.rs::test_other_replaced_defaults`
y `author_max_width_100_percent_still_caps_atomic_inline` con
`assertion failed: (replaced.dimensions.content.width - 20.0).abs() < 0.001` y
`author max-width:100% must still cap the input, got 160`. Se reproducen igual en un
worktree `HEAD` sin cambios (commit f3bf2fbc), así que son deuda del cambio previo de
ancho de `input[type=text]`, no una regresión de este trabajo.

Limitaciones: `Deref`/`DerefMut` hacen `Arc::make_mut` en cada acceso de escritura,
así que el coste de CPU por mutación de estilo es ahora una comparación de recuento de
referencias; ese coste de CPU no se ha medido de forma aislada; la medición
de RSS depende del entorno y de la versión de la página de IANA; el golden cubre una
URL concreta y el test de `Arc::ptr_eq` cubre la semántica de compartir/escribir.
