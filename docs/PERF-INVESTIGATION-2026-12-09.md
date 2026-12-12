# Investigación del mayor hueco restante: rendimiento en sitios reales (2026-12-09)

Punto de partida: el informe live (`docs/status/real-sites.json`) da **51/122 sitios
PASS sin warnings** frente a la barra de 100. Esta ronda clasifica los 71 sitios
restantes por categoría de warning y mide las fases dominantes en sitios
representativos, para decidir dónde invertir.

## Clasificación de warnings (122 sitios live)

| Categoría | Warnings | Sitios |
|---|---:|---:|
| `performance budget: total` | 50 | 50 |
| `performance budget: backgrounds` | 32 | 32 |
| `console.warn` (27 son el aviso del TOC de Vector) | 30 | 27 |
| `performance budget: images` | 21 | 21 |
| `console.error` | 20 | 15 |
| `uncaught TypeError: not a ...` | 7 | 7 |
| `virtual-time budget exhausted` | 12 | 12 |
| `performance budget: styles_pre_script` | 2 | 2 |
| otros (fuentes, timer, scripts, CSP, cap de imágenes) | ~17 | ~10 |

Combinaciones por sitio: **20 sitios tienen SOLO warnings de rendimiento**, 23
tienen rendimiento + el aviso del TOC, y 12 tienen rendimiento + otros. El aviso
del TOC **nunca aparece solo**: arreglarlo sin arreglar rendimiento no mueve ningún
sitio. El clúster de rendimiento afecta a **59 sitios**, el mayor con diferencia.

## Fases dominantes en sitios reales (release, 1024×768, `--json`)

| Sitio | Total | Fase dominante |
|---|---:|---|
| docs.fedoraproject.org | 37,0 s | `scripting` 24,5 s (66 %), `decode_parse` 9,6 s (26 %) |
| tokio.rs | 28,2 s | `scripting` 14,0 s (50 %), `images` 7,0 s (25 %), `decode_parse` 4,5 s (16 %) |
| en.wikipedia.org/wiki/SVG | 14,9 s | `scripting` (realm + bundles), `backgrounds` 4,9 s |

Notas de método:

- `decode_parse` incluye el **precarga de subrecursos** (transferencias de red en lote),
  no solo el parseo: el HTML de fedora (20 KB) parsea en 2,8 ms y maqueta en 3,2 ms
  aislado, así que sus 9,6 s live son casi todos espera de red.
- `scripting` en una página trivial (`rust.html`, un script de 38 bytes) es ~1,6 s
  debug / 219 ms release de inicialización de Boa; en fedora/tokio son bundles reales.
- La VM nativa es ~5× más rápida que Boa en bucles (microbenchmarks), y los bindings
  DOM son el siguiente cuello (`js/hot-bindings` 9,5 s vs `js/hot-engine` 5,2 s).

## A/B motor Boa vs motor nativo (snapshots offline, release, misma máquina)

| Snapshot | Boa total / scripting | Nativo total / scripting | PNG md5 | Errores nativos |
|---|---:|---:|---|---|
| rust | 371 ms / 237 ms | 407 ms / 284 ms | idéntico | 0 |
| wikipedia | 348 ms / 205 ms | 364 ms / 235 ms | idéntico | 1 |
| hn | 160 ms / 0,7 ms | 167 ms / 0,7 ms | idéntico | 0 |

El motor nativo pinta exactamente igual pero aún es más lento de extremo a extremo
(el coste de inicialización de su realm y el intérprete en scripts reales superan
la ventaja de los microbenchmarks) y en wikipedia emite un error de consola que
Boa no produce. Decisión: no activarlo por defecto; la migración sigue, pero no
es todavía una palanca de rendimiento.

## Rodada 2026-12-09 (2): tokio.rs y shim XHR

- **tokio.rs live (release, 1024×768)**: total 28,6 s; `scripting` 12,35 s,
  `images` 8,26 s, `decode_parse` 5,65 s, `fonts` 0,99 s. Los 7 scripts
  (314 KB) suman ~640 ms de evaluación trazada, así que el resto del
  `scripting` es hidratación en callbacks/event loop y descargas, no el eval
  de bundles.
- **Imágenes**: de los 8,26 s, 28 SVG se rasterizan en 836 ms y hay 0
  decodificaciones raster; el resto es red. Paralelizar la decodificación no
  es una palanca para tokio.
- **Shim XHR perezoso** (mejora aplicada): snapshots offline en release,
  medianas de 5 pasadas: rust 371 → **267 ms**, wikipedia 348 → **281 ms**,
  con PNG **byte-idéntico** en ambos.

## A/B del motor nativo en una página JS pesada (tokio.rs live, release)

Dos pasadas alternas por motor:

| Motor | total | scripting | errores de consola | PNG |
|---|---|---:|---:|---|
| Boa | 27,7 / 26,7 s | 13,0 / 11,6 s | **0** | idéntico |
| Nativo | 27,8 / 25,5 s | 12,0 / 11,0 s | **7** | idéntico |

El nativo ejecutaba el scripting ~1 s más rápido, pero introducía 7 errores de
consola. Esos errores eran huecos del motor nativo (parser de bundles Next.js y
`Function` global), corregidos después: el bundle real de webpack ya se ejecuta
entero sin warnings. Repetición del A/B con los arreglos:

| Sitio | Boa total / scripting | Nativo total / scripting | Errores | PNG |
|---|---:|---:|---:|---|
| tokio.rs | 27,5 s / 12,3 s | **24,7 s / 10,6 s** | 0 / 0 | idéntico |
| docs.fedoraproject.org | 35,4 s / 23,5 s | 35,9 s / 23,7 s | 0 / 0 | idéntico |

El nativo gana claro en tokio y empata en fedora, con fidelidad idéntica y sin
errores en ambos. Decisión aplicada: `megi-render` elige el motor nativo cuando
el documento carga **≥128 KiB de scripts**; por debajo (donde su inicialización
pesa más) sigue Boa. Verificación del umbral: `nodejs_about` (244 KB inline) pasa
de 570 ms a 525 ms con PNG byte-idéntico (`c3704983…`) y 0 errores de consola,
mientras rust/wikipedia siguen en Boa sin cambios (244/279 ms, mismos md5).

## Gap-API prelude: split perezoso aplicado

La medición original era con Boa (`install_globals` 219 ms, ~108 ms de prelude).
Tras eliminar Boa (`a3556768`), el mismo prelude se evalúa en cada
`DomRuntime::new` en la VM nativa, y seguía dominando: experimento temporal
(saltar el eval del prelude) bajó el scripting de rust/wikipedia de
266/223 ms a **12/11 ms**. El prelude era ~95 % del scripting en páginas ligeras.

Estructura aprovechada: un IIFE externo que se cierra en la línea ~1007 de la
concatenación; lo que sigue corre a nivel superior. Enumeración dinámica previa
(`define` instrumentado): la región del IIFE tras `function Headers` (línea 292)
escribe `Headers`, `AbortSignal`, `AbortController`, `ReadableStream`,
`Response`, `__megi_test_pattern`, `FormData`, `Request`, `fetch`. De ellos, el
valor efectivo tras el restore de snapshot es el de la prelude en 7 (`Headers`,
`AbortSignal`, `ReadableStream`, `Response`, `__megi_test_pattern`, `Request`,
`fetch`); `AbortController` y `FormData` quedan en sus nativos (621/626).

Split aplicado (`vm/preludes/` en tres ficheros concatenados en un solo eval):
`prelude_early.js` (hasta `Headers`, más el instalador), `prelude_late.js`
(el cuerpo tardío dentro de la función `__megiLateBody`, que la VM parsea
perezosamente), `prelude_after.js` (cierre del IIFE, accessors perezosos para
los 7 globals y el resto de secciones a nivel superior). Los parches
`Response.json`/`Headers[Symbol.iterator]`/`AbortSignal.timeout`, que vivían en
la cola eager y habrían forzado la instalación al hacer `typeof`, se movieron
al cuerpo tardío. El host guarda los nativos de `AbortController`/`FormData`
como `__megi_native_*` y el instalador los restaura tras ejecutar el cuerpo,
igual que hacía el restore eager.

Resultados (release, medianas de 5, `--no-network`):

| Snapshot | Antes total/scripting | Después total/scripting | PNG md5 |
|---|---:|---:|---|
| rust | 361,5 / 265,8 ms | **113,5 / 22,8 ms** | `2a8ab752…` idéntico |
| wikipedia | 447,8 / 222,8 ms | **114,9 / 19,4 ms** | `4dead94c…` idéntico |
| nodejs_about | — | ~260 / ~33 ms | `c3704983…` idéntico, 0 errores |

Verificación: suite `megi-js` completa y `megi-js-native` (prelude/eval) verdes;
probe con acceso a los 7 globals (`fetch` rechaza sin red, `Headers`/`Request`/
`ReadableStream`/`AbortSignal.timeout`/`Response.json` funcionales) y página sin
tocarlos (scripting 24 ms). Nota preexistente, no de este cambio: el constructor
`Response` del prelude espera su forma interna (`bodyText`), así que
`new Response("hello").text()` da `""` igual que antes del split.

## Preludes de media/MSE: también perezosos

Los preludes `media_prelude.js` (551 líneas) y `mse_prelude.js` (676) se
evaluaban eager en cada `DomRuntime::new`; saltarlos ahorraba ~5-6 ms de
scripting. A diferencia del grupo fetch, no solo definen globals: parchean
`HTMLMediaElement.prototype` (y vía MSE, `src`/`duration`/`readyState`/`play`/
`pause`), `document` (`pictureInPicture*`, `exitPictureInPicture`),
`navigator` (`mediaCapabilities`, `requestMediaKeySystemAccess`) y
`URL.createObjectURL`/`revokeObjectURL`. Split aplicado con el mismo patrón:
cada prelude es ahora el cuerpo de una función (`__megiMediaBody` /
`__megiMseBody`, lazy-parsed) tras instaladores `__megiInstallMedia` /
`__megiInstallMse` con accessors en los globals (`HTMLMediaElement`, …,
`MediaSource`, `SourceBuffer`, `SourceBufferList`) y accessors virtuales en
los objetos anfitriónes parcheados. El instalador media cablea además las
cadenas `<video>`/`<audio>` (tag-protos nativos desde `__megiTagProtos`,
ahora también espejado en `window`) sobre los prototipos del prelude, como
hacía el wiring eager en Rust; MSE se instala al primer toque media, porque
parchea la interfaz ya creada.

Resultados (release, medianas de 5): rust scripting 22,7 → **19,5 ms**,
wikipedia 19,5 → **16,9 ms**, PNG md5 idénticos (`72b2f01a…` / `3951a411…`),
suite `megi-js` completa verde y probe de media/MSE (instanceof, métodos,
`MediaSource.isTypeSupported`) con 0 errores.

## Conclusión

El hueco más grande es el rendimiento de JS en páginas reales, y la palanca
principal es la **migración al motor nativo** (más el trabajo de bindings), no el
paint ni el layout (que suman milisegundos). Las mejoras de imágenes (25 % en
tokio) y el preload de red son las siguientes palancas.

## Límites de esta investigación

Mediciones de una sola pasada y máquina compartida: las proporciones son
robustas, los valores absolutos varían con carga y red. El informe no fija
umbrales nuevos; los presupuestos vigentes son los del producto.
