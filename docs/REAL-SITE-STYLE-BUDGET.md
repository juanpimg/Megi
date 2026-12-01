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

## Cascada: selector vs construcción de estilo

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

## Carga por lotes de fuentes web: sin mejora en este host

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
