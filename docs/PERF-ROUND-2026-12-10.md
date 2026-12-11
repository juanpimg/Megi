# Ronda de rendimiento 2026-12-10

Cifras **conseguidas** en esta máquina (2 vCPU, 3.8 GiB), build `--release`,
HEAD `bf7151f1`. No sustituyen la baseline r36; son un A/B local intercalado.

## Cambios

1. **Fragmentos HTML sin clonar el documento** (`megi-html`).
   `parse_fragment_into` parsea el fragmento en una arena temporal y lo importa;
   antes clonaba el documento completo en cada `innerHTML`/`outerHTML`/`document.write`.
2. **Relleno y composición SVG** (`megi-svg`).
   Lista de aristas activas y rango vertical por forma (byte-idéntico), camino
   rápido para píxeles interiores de un span, y salida directa para alpha opaco.
3. **Dibujo de imágenes 1:1** (`megi-raster`).
   Copia directa cuando el rect es entero y del tamaño intrínseco; el muestreo
   bilineal evita `pixel()`/`round()` por canal.
4. **Precarga y fuentes** (`megi-render`).
   Las imágenes ya no se precargan antes de parsear (bloqueaban el arranque);
   se elimina el `eprintln!` de depuración del preload; el barrido de codepoints
   de webfonts se omite si no hay `@font-face`, y el sondeo de tamaños de imagen
   usa un lote concurrente en vez de una petición por imagen.

## Resultados

### Corpus de 100 snapshots, `--no-network --no-scripting` (1 pasada)

| Métrica | Antes | Ahora | Ratio |
|---|---:|---:|---:|
| total, mediana | 349,0 ms | 258,4 ms | **1,35×** |
| total, suma | 48.155,7 ms | 37.264,9 ms | **1,29×** |
| `images`, suma | 15.795,2 ms | 10.162,3 ms | **1,55×** |
| `raster`, suma | 2.241,0 ms | 1.927,3 ms | 1,16× |

**0/100 PNG con md5 distinto**. Mayores mejoras: `sqlite_create_tbl` 2,05×,
`sqlite_expr` 1,79×, `wiki_tls` 1,75×, `rust_async` 2,64×.

### SVG aislado (63 KiB, 259 paths; 5 pasadas)

| Caso | Antes | Ahora |
|---|---:|---:|
| SVG trivial 800×600 (directo) | 289,8 ms | **81,2 ms** |
| mayor SVG de SQLite (directo) | 410,0 ms | **360,7 ms** |
| página con el SVG trivial | 140,8 ms | **74,6 ms** |

### `innerHTML` sobre un DOM de 8.000 nodos (300 escrituras)

| Métrica | Antes | Ahora | Ratio |
|---|---:|---:|---:|
| total | 1.984 ms | 711 ms | **2,8×** |
| `scripting` | 1.331 ms | 37 ms | **36×** |

Mismos 8.001 display items y 0 errores de consola.

### Live (release, 1024×768, una pasada)

| Sitio | Precarga imágenes ON | OFF | `decode_parse` |
|---|---:|---:|---:|
| tokio.rs | 26,59 s | **18,13 s** | 5,30 s → 0,68 s |
| iana.org/domains/root/db | 7,81 s | **7,39 s** | 0,82 s → 0,53 s |

### Ronda 2: cascada parcial para SVG inline

`host_style::resolve` resolvía **todo el documento** solo para leer el `color` y
la caja de los `<svg>` inline. Ahora `megi-css` expone
`resolve_styles_for_nodes_from_collection`, que resuelve únicamente los nodos
pedidos y su cadena de ancestros (con test de equivalencia contra la pasada
completa).

| Métrica (100 snapshots) | Ronda 1 | Ronda 2 | Ratio |
|---|---:|---:|---:|
| total, mediana | 258,4 ms | **213,2 ms** | 1,21× |
| total, suma | 37.264,9 ms | **29.960,6 ms** | 1,24× |
| `styles`, suma | 4.785,3 ms | **3.678,0 ms** | 1,30× |

**0/100 PNG con md5 distinto**. `sqlite_create_tbl` baja `styles` de 335 a
96 ms; `wiki_wasm` de 1.457 a 822 ms; `zig_learn` de 2.656 a 1.552 ms. Acumulado
desde la baseline de esta ronda: total mediana 349,0 → 213,2 ms (**1,64×**).

IANA live (2 pasadas intercaladas): `styles` 2,42–2,49 s → **1,30–1,33 s**
(1,87×); total 6,8–7,1 s → **6,1–6,6 s**; PNG md5 `455245…` idéntico en las
cuatro pasadas.

### Ronda 3: instrumentación de scripting y caché del sondeo de imágenes

`MEGI_TRACE_PHASES=1` ahora desglosa `scripting` en carga de scripts, sondeo de
imágenes y ejecución, y `images` en layout provisional, fetch y proceso. En
tokio.rs: `scripting` 7,9 s = **load 3,1 s + probe 4,8 s + execute 0,004 s**;
`images` 6,6 s = provisional 0,02 s + **fetch 5,69 s** + proceso 0,28 s (28 SVG).

El sondeo dejaba las imágenes en la caché HTTP, pero el escenario `no-cache`
obligaba a la fase de imágenes a revalidarlas **en serie** (27 entradas) y
costaba 5,7 s. Se añadió una caché de página para respuestas no-CORS del sondeo:
la fase de imágenes las consume directamente y ya no revalida.

| tokio.rs | Antes | Ahora |
|---|---:|---:|
| `images` | 6,56 s | **0,72–1,05 s** |
| total | 17,0 s | **12,2–14,3 s** |
| PNG md5 | `ab8c68e2…` | `ab8c68e2…` (idéntico) |

Acumulado de la sesión en tokio: 26,6 s → **12,2 s** (2,2×).

### Ronda 4: sondeo y scripts en la misma ola

El sondeo de imágenes ya no se ejecuta después de la carga de scripts: corre en
un `ResourceLoader` propio dentro de un `std::thread::scope` mientras el loader
principal descarga los scripts. Los recursos no-CORS vuelven al loader principal
para que la fase de imágenes los consuma. Además, el preload scanner ahora
respeta el modo CORS de cada `<script>`: los clásicos no-CORS se especulan; los
CORS y los módulos se dejan a la ola del script stage (una copia `no-cors`
especular fallaría la variante de caché).

| tokio.rs | Ronda 3 | Ronda 4 |
|---|---:|---:|
| `scripting` | 7,6 s | **5,1–8,3 s** (load y probe solapados) |
| total | 12,2–14,3 s | **9,3–12,4 s** |
| PNG md5 | `ab8c68e2…` | `ab8c68e2…` |

IANA: **5,93 s**, md5 `455245…`; scripting 0,33 s (load 0,005 / probe 0,17 /
execute 0,11). Acumulado tokio: 26,6 s → 9,3–12,4 s (**2,1–2,9×**).

### Corpus final de 100 snapshots

| Métrica | Baseline | Final | Ratio |
|---|---:|---:|---:|
| total mediana | 349,0 ms | **203,9–218,7 ms** | **1,60–1,71×** |
| total suma | 48.155,7 ms | **29.840,0–30.384,0 ms** | 1,58–1,61× |
| `fonts` suma | 5.484,7 ms | **1.892,6–1.924,6 ms** | 2,85–2,90× |
| `styles` suma | 6.169,5 ms | **3.558,0–3.641,3 ms** | 1,69–1,73× |
| `images` suma | 15.795,2 ms | **8.686,0–9.003,1 ms** | 1,75–1,82× |

**0/100 PNG con md5 distinto** respecto a la baseline original.

### Ronda 5: HTTP/2 multiplexado en el sondeo

`fetch_h2_same_origin_batch` abre **una** sesión TLS/HTTP-2 por origen y envía
varios streams para el sondeo de imágenes, en vez de un handshake por recurso.
Solo aplica a grupos no-CORS, sin cookies/proxy/range, con URLs HTTPS
deduplicadas; cualquier 3xx o error hace fallback al loader normal. El sondeo de
tokio pasa de 4,8 s a **0,27 s** (17,7×) y el total de 9,3–12,4 s a **5,7–7,4 s**.
IANA mantiene ~6,0–6,9 s y el sondeo baja a 0,11 s. md5 de tokio `ab8c68e2…` e
IANA `455245…`, idénticos.

### Comparación directa con Chrome y Firefox

`tools/browser_bench.py` lanza cada navegador headless con captura 1024×768 en
la misma máquina y mide pared, incluido el arranque; `about:blank` da el suelo
de arranque (≈4,0 s Chrome, ≈4,4 s Firefox). Ejecución de referencia (1 pasada;
el perfil de Chrome es nuevo y la red varía):

| Sitio | Chrome | Firefox | Megi |
|---|---:|---:|---:|
| example.com | 5,30 s | 5,59 s | **0,27 s** |
| tokio.rs | 7,03–29,0 s | 6,98–9,76 s | **4,27–5,33 s** |
| iana.org/domains/root/db | 20,1–40,2 s | 20,4–21,9 s | **5,98–6,07 s** |

En las tres últimas pasadas Megi queda por delante de ambos navegadores en pared
total (incluido el arranque de cada uno); el suelo de arranque medido fue 5,2–6,0 s
Chrome y 4,5–5,6 s Firefox bajo carga ~2,8. No es un benchmark riguroso: Chrome
headless varía mucho (7–29 s en tokio) y el perfil/caché no se controla entre
navegadores.

### Ronda 6: HTTP/2 también para scripts

`prefetch_external_scripts` agrupa los scripts por origen y modo CORS y usa la
misma sesión HTTP/2 del sondeo (una por grupo). El bucle ordenado consume el
mapa prefetcheado antes del loader, así SRI/CSP/límites/charset siguen en un solo
sitio; si el grupo no cumple (cookies, proxy, CORS inválido, 3xx) se usa el
loader normal.

| tokio.rs | Ronda 5 | Ronda 6 |
|---|---:|---:|
| `scripting` | ~2,8 s | **0,55 s** (load 0,42 / probe 0,53 solapados) |
| total | 5,7–7,4 s | **4,83 s** |
| PNG md5 | `ab8c68e2…` | `ab8c68e2…` |

IANA: **6,0–6,35 s**, `scripting` 0,35 s, md5 `455245…`. Acumulado tokio:
26,6 s → **4,83 s (5,5×)**.

La cascada de IANA sigue en ~1,28 s. El perfil `performance` con el resolver
paralelo en la pasada pre-script no cambiaba nada porque el reparto se detenía
en los 15 hijos de `<body>` y toda la tabla caía en un worker. La ronda 7 lo
corrige.

### Ronda 7: reparto de la cascada por tamaño de subárbol

El frontier ya no se detiene por profundidad: expande el subárbol más grande
(`Document::subtree_size`) hasta que los trozos están equilibrados (ninguno
>75 % del trabajo con 2 workers) y haya al menos un trozo por worker. En IANA
baja hasta las **1.615 filas de la tabla** y reparte 806/810.

| IANA (`--profile performance`) | Antes | Ahora |
|---|---:|---:|
| `resolve` pre-script | 1,13 s | **1,00 s** (−11 %) |
| `resolve` final | 1,25 s | **1,17 s** (−6 %) |
| PNG md5 | `455245…` | `455245…` |

La ganancia está limitada por la máquina: `dsh web` consume ~57 % de un núcleo
y la carga media era 2,8, así que dos workers no escalan. En un host libre el
reparto por filas sí elimina el caso “una tabla = un worker”.

### Ronda 8: clave de caché desde las declaraciones prestadas

La caché de estilos se consultaba **después** de `owned_declarations`, que copia
cada nombre de propiedad a un `String` por elemento aunque el estilo ya estuviera
cacheado. Ahora `style_cache_key_matched` calcula la misma clave de 128 bits
directamente desde los ganadores prestados del cascade; solo el fallo de caché
materializa los nombres. La clave es bit a bit la misma (misma función de mezcla
y mismo orden XOR) y un test de la suite CSS cubre el camino.

| IANA | Antes | Ahora |
|---|---:|---:|
| `resolve` pre-script | 1,13 s | **0,92–0,95 s** (−17/−19 %) |
| `resolve` final | 1,25 s | **0,97–1,12 s** |
| `styles` fase | 1,28–1,36 s | **1,03–1,24 s** |
| PNG md5 | `455245…` | `455245…` |

### Ronda 9: perfil del matching y caché de revalidación

`MEGI_TRACE_PHASES=1` desglosa ahora la cascada en índice de candidatos, matching,
sharing, cómputo y pseudos. En IANA (27.976 elementos, 502.064 candidatos,
91.982 reglas casadas): índice 105 ms, **matching 388 ms**, sharing 158 ms,
pseudos 105 ms, compute 12 ms.

La revalidación de style sharing evaluaba cada selector de contexto dos veces
(nodo y candidato). Para selectores sin combinadores de hermanos ni pseudos
posicionales en el sujeto, todos los hermanos con los mismos atributos ven el
mismo contexto: se evalúa una vez por `(regla, selector, padre)` y se cachea en
el `SharingCache` de la pasada.

| IANA | Antes | Ahora |
|---|---:|---:|
| sharing | 158 ms | **90 ms** (−43 %) |
| `resolve` pre-script | 0,95–1,02 s | **0,91–0,94 s** |
| fase `styles` | 1,03–1,24 s | **1,03–1,05 s** |
| PNG md5 | `455245…` | `455245…` |

El matching (388 ms) sigue siendo el mayor coste single-thread; la caché de
revalidación no lo toca.

### Ronda 10: memoización del matching por fila (medida y descartada)

El perfil fino de IANA (27.976 elementos) da: índice de candidatos 105 ms,
**matching 388 ms**, sharing 90 ms, pseudos 105 ms, compute 12 ms, con 502.064
candidatos y 91.982 reglas casadas.

Se implementó una caché de `rule.matches_selector` por
`(regla, selector, padre, firma del sujeto)` para reutilizar el resultado entre
hermanos. Resultado: **matching 388 → 585 ms** y `resolve` 0,95 → 1,14 s; el
hashing de la firma y de la clave costaba más que las evaluaciones ahorradas.
También se probó una variante limitada a sujeto `*` por padre: sin cambio
(406–412 ms frente a 388–410). Ambas se revirtieron; el árbol queda limpio y el
md5 sigue siendo `455245…`.

La razón es que el style sharing ya resuelve una celda por fila y las demás
reutilizan el registro; el matching restante es **una vez por fila**, no por
celda. Para bajarlo hace falta memoizar entre filas con contexto equivalente
(paridad/módulo de `:nth-child`) o reducir el índice de candidatos, no una caché
por padre.

### Ronda 11: caché entre filas con contexto de ancestros (descartada)

Se probó la variante entre filas: clave `(regla, selector, firma de ancestros
con paridad de índice/tipo, firma del sujeto)`, limitada a selectores sin
combinadores de hermanos, sin pseudos posicionales en el sujeto y con
`:nth-*(2n[/+1])` como único pseudo estructural.

| IANA | Sin caché | Con caché entre filas |
|---|---:|---:|
| matching | 388 ms | **382–395 ms** |
| `resolve` pre-script | 0,95 s | **1,14–1,17 s** |
| PNG md5 | `455245…` | `455245…` |

No hay ganancia: el hashing de dos firmas (ancestros y sujeto) y de la clave de
cuatro campos cuesta tanto como las evaluaciones que evita, y el matching ya
ocurre una vez por fila. Revertida; árbol limpio.

### Ronda 12: style sharing entre padres (filas equivalentes)

El perfil mostró que el style sharing solo reutilizaba hermanos con el **mismo
padre**: en IANA resolvía 21.625 elementos y compartía 6.351, con 502.064
candidatos y 91.982 reglas casadas. Cada fila volvía a resolver sus celdas
idénticas.

Se generalizó el sharing a padres distintos con dos condiciones exactas:

1. La clave de estilo del padre coincide (mismo estilo heredado; la caché de
   estilos ya usa esa igualdad para sus propios aciertos).
2. Se revalidan en ambos elementos todos los selectores dependientes de
   contexto de la **unión** de las dos listas de candidatos. La unión es
   imprescindible: un ancestro puede estar podado por el Bloom de una lista y
   el registro compartido llevar declaraciones que el otro elemento no debe
   recibir (test `.muted span` incluido).

El nodo compartido sustituye a la entrada de origen (es equivalente y es el
hermano más reciente), y guarda los resultados de contexto ya probados. Para
evitar reevaluar selectores cuyo contexto es idéntico, se calcula una clave de
cadena de ancestros (tags, atributos y estado) y se omiten los selectores
«seguros» (sin combinadores de hermanos, pseudos posicionales, `:has`,
`:empty` ni shadow). La clave se calcula de forma perezosa, solo cuando hay una
comparación entre padres.

| IANA (27.976 elementos) | Antes | Ahora |
|---|---:|---:|
| elementos resueltos | 21.625 | **1.846** |
| compartidos | 6.351 | **26.130** (24.482 entre padres) |
| selectores casados | 91.982 | **9.030** |
| matching | 388–404 ms | **44–46 ms** (−89 %) |
| sharing | 90 ms | **350–360 ms** |
| `resolve` pre-script | 0,92–0,95 s | **0,82–0,84 s** |
| fase `styles` | 1,03–1,05 s | **0,86–0,88 s** (−16 %) |
| PNG md5 | `455245…` | `455245…` |

El coste se movió del matching al sharing: quedan ~169.000 evaluaciones de
contexto, el 75 % de selectores «no seguros» (posicionales/estructurales) que
todavía se revalidan. `sharing.rs` se dividió en `sharing/key.rs` (hashes de
sujeto y ancestros) y `sharing/revalidate.rs` (revalidación), y el shim queda en
362 líneas.

**100 snapshots** (`--no-scripting`, 0/100 md5 distintos):

| Métrica | Baseline | Ronda 12 | Ratio |
|---|---:|---:|---:|
| total mediana | 349,0 ms | **186,9–188,2 ms** | **1,85–1,87×** |
| total suma | 48.155,7 ms | **27.757,0–28.369,0 ms** | 1,70–1,73× |
| `styles` mediana | 23,0 ms | **10,5–11,2 ms** | 2,07–2,19× |
| `styles` suma | 6.169,5 ms | **3.659,3–3.665,2 ms** | 1,68–1,69× |

Tokio mantiene `ab8c68e2…`; IANA queda en 5,1–5,3 s de pared con `styles`
0,86–0,88 s (las pasadas con carga alta llegan a 6,2 s, sobre todo por red).

### Ronda 13: riesgo precomputado, posición exacta y contexto reutilizado

El perfil del sharing (IANA) daba 391 ms: **revalidación 230 ms**, construcción de
contexto 70 ms y ~90 ms de escaneo/hashes. Las 116.629 evaluaciones restantes
incluían 65.520 de `:root`, que la clave de ancestros ya determina.

Cambios:

- `SharingRisk` se calcula **una vez al construir el índice**
  (`Safe`/`SubjectPosition`/`AncestorPosition`/`Sibling`/`Tree`) y viaja en
  `Candidate`; la revalidación ya no recorre el árbol de selectores por
  comparación.
- `:root` pasa a ser seguro: el elemento raíz no puede compartir entre padres
  (su padre es el nodo Document, sin clave de estilo) y cualquier otro elemento
  no lo casa. Se eliminan 65.520 evaluaciones.
- Clave de **posición exacta del sujeto** `(índice, desde el final, índice de
  tipo, desde el final de tipo)`, cacheada por nodo y calculada solo cuando hay
  un selector posicional del sujeto. Si coincide, el selector se omite:
  116.629 → **78.298** evaluaciones.
- Si la lista de candidatos del nodo compartido tiene el mismo hash que la de su
  origen, los resultados de contexto se mueven tal cual en vez de reconstruirse
  (`build` 70 → 23 ms).

| IANA | Ronda 12 | Ronda 13 |
|---|---:|---:|
| sharing | 379–391 ms | **312–317 ms** |
| revalidación | 230 ms | **152–154 ms** |
| construcción de contexto | 70 ms | **23 ms** |
| evaluaciones | 116.629 | **78.298** |
| `resolve` pre-script | 748–776 ms | **665 ms** |
| `styles` pre-script | 853–871 ms | **780 ms** |
| `styles` (A/B alterno, sin traza) | 868–896 ms | **792–796 ms** |
| `styles` (binario final, 2 pasadas) | — | **794–812 ms** |
| PNG md5 | `455245…` | `455245…` |

**100 snapshots** (A/B con los dos binarios seguidos, 0/100 md5 distintos):

| Métrica | Ronda 12 | Ronda 13 | Baseline |
|---|---:|---:|---:|
| total mediana | 208,4 ms | **197,8 ms** | 349,0 ms |
| total suma | 29.796,0 ms | **28.747,6 ms** | 48.155,7 ms |
| `styles` suma | 3.754,4 ms | **3.688,7 ms** | 6.169,5 ms |
| `images` suma | 9.212,2 ms | **8.662,4 ms** | 15.795,2 ms |

La mediana absoluta depende de la carga (la mejor pasada previa fue 186,9 ms);
la comparación alterna es la evidencia limpia de esta ronda. El binario final,
tras dividir el índice, da **190,1 ms de mediana y 27.957,7 ms de suma**
(1,84× / 1,72×), también con 0/100 md5. Tokio mantiene `ab8c68e2…` (4,61 s de
pared en la última pasada). Quedan ~19.000 evaluaciones de posición de ancestros y ~41.000 de
contextos con ancestros distintos; la siguiente palanca es una clave que
incluya posiciones de ancestros y solo los atributos que los selectores leen.

### Ronda 14: contexto proyectado y posiciones de ancestros

La ronda 13 dejaba 78.298 evaluaciones: 41.498 con contextos distintos y 19.189
de posición de ancestros. El desglose mostró que las diferencias **no** eran de
tags, clases ni ids (0 casos), sino de atributos no leídos: en IANA son los
`href` únicos de los `<a>` que envuelven a los spans.

Cambios:

- **Clave de posición de ancestros**: cadena de posiciones exactas
  `(índice, desde el final, tipo, tipo desde el final)` por ancestro. Elimina
  las 19.189 evaluaciones posicionales de ancestros, aunque su cálculo las
  compensa (sharing neutro); queda como base para la proyección.
- **Proyección del contexto**: en vez de hashear todos los atributos de los
  ancestros, solo se incluyen los que algún selector puede leer:
  clases/ids referenciados, nombres de atributos de selectores y los que leen
  pseudos (`lang`, `href`/`xlink:href`, estados de formulario, `data-megi-*`).
  El valor solo entra si el selector compara el valor (`[attr=...]`, `:lang`),
  no para `[attr]`, `:link` o `:visited`. Así los `href` únicos dejan de
  bloquear el sharing: **41.498 → 0** evaluaciones con contexto distinto.
- La proyección usa **máscaras de 64 bits** por clase/id/atributo en vez de
  `HashSet`/`HashMap`; las colisiones solo hacen la clave más estricta.
- Se incluyen los pseudos del **sujeto** en la proyección porque `:lang()` en
  el sujeto lee el `lang` de los ancestros. Añadidos tests de regresión
  (`subject_language_selectors_project_ancestor_lang`,
  `subject_language_revalidation_uses_ancestor_lang`) y de presencia vs valor.

| IANA | Ronda 13 | Ronda 14 |
|---|---:|---:|
| sharing | 312–317 ms | **292–299 ms** |
| revalidación | 152–154 ms | **105–106 ms** |
| evaluaciones | 78.298 | **17.611** (solo posición de sujeto) |
| contexto distinto | 41.498 | **0** |
| `resolve` pre-script | 665 ms | **647 ms** |
| `styles` pre-script | 745–757 ms | **722–730 ms** |
| `styles` (binario final) | 794–812 ms | **785–804 ms** |
| PNG md5 | `455245…` | `455245…` |

**100 snapshots** (A/B controlado con la ronda 13, 0/100 md5 distintos):
`styles` mediana 11,1 → **10,3 ms**; suma 3.772 → 3.848 ms (dentro del ruido).
La pasada final da **194,9 ms de mediana y 28.195,9 ms de suma** (1,79× / 1,71×),
con `styles` 1,99× de mediana. Tokio conserva `ab8c68e2…`.

Quedan 17.611 evaluaciones de posición del sujeto; la siguiente palanca sería
prefiltrar candidatos por posición antes de revalidar, o pasar a imágenes/red.

### Ronda 15: rasterizado SVG en paralelo

El perfil de imágenes mostró dos costes distintos: IANA paga **1,0–1,6 s de
layout provisional** (4.817 referencias, tamaños intrínsecos desconocidos),
mientras tokio paga **418 ms rasterizando 28 SVG en serie** (el layout final
solo cuesta 9 ms). El prefiltrar candidatos de sharing por posición se probó y
se revirtió: perdía sharing válido y subía `match` de 44 a 80 ms.

Para las imágenes:

- Los SVG únicos (deduplicados por la misma clave de caché que usa el loop) se
  rasterizan en paralelo con hilos scoped (hasta 4; lotes de ≥8). Los
  resultados se aplican **en orden de documento**, así que los presupuestos de
  píxeles/bytes, los aciertos de caché y el orden de warnings no cambian.
- Los duplicados no se pre-renderizan: el loop los resuelve por caché o cae al
  render secuencial, igual que antes.
- Los lotes pequeños (<8 SVG) y las máquinas de 1 CPU siguen en secuencial.

| Métrica | Antes | Ahora |
|---|---:|---:|
| tokio `images` | 678 ms | **508–518 ms** |
| tokio `total` | 4,7–6,0 s | **4,33 s** |
| IANA `images` | 1,26 s | **1,22 s** |
| md5 tokio / IANA | `ab8c…` / `455245…` | iguales |

**100 snapshots** (A/B controlado, 0/100 md5): total mediana 208,5 → **202,0 ms**
y suma 30.627 → **28.360 ms**; la pasada final da 201,6 ms de mediana (1,73×) /
suma 1,68×. El cambio ayuda sobre todo a páginas con muchos SVG (tokio), no a
las de pocos.

El **layout provisional** de IANA sigue siendo el mayor coste de imágenes
(~1,0–1,6 s): es un layout completo con placeholders 300×150 para 4.817
imágenes sin tamaño. La siguiente palanca sería reutilizar tamaños del probe o
evitar ese layout, no el rasterizado.

### Ronda 16: límite del layout provisional de imágenes

El desglose mostró que el layout provisional de IANA (~1,0 s) es **121 ms de
árbol + 878 ms de flujo de bloques** con 4.817 placeholders 300×150; el layout
final con tamaños reales cuesta 425 ms de flujo. El probe pre-script no tenía
tamaños (`probe sizes=0`) porque descartaba los SVG al fallar `decode`; ahora
registra su tamaño intrínseco con el mismo parseo que usa la etapa de imágenes,
lo que además da a los scripts el `naturalWidth/Height` correcto de un SVG.

Pasar esos 512 tamaños al layout provisional **no** reduce el coste (siguen
4.305 placeholders), y paralelizar el flujo de bloques tampoco (955 ms frente a
878). Las dos variantes se descartaron.

La solución es un límite defensivo: por encima de
`MAX_PROVISIONAL_IMAGE_REFERENCES = 4096` referencias se omite el layout
provisional y se usa el fallback que ya existe cuando no hay geometría (orden
de documento, tope de `max_images`). Por debajo se mantiene la geometría exacta
para la banda. Así una página con miles de imágenes no puede gastar segundos
antes de la primera petición, y las páginas normales conservan el ranking.

| IANA | Antes | Ahora |
|---|---:|---:|
| `images` | 1,28 s | **0,19 s** |
| `layout` final | 0,53 s | **1,02 s** (frío) |
| `total` (A/B alterno) | 4,65–4,70 s | **4,22–4,34 s** |
| PNG md5 | `455245…` | `455245…` |

**100 snapshots:** 0/100 md5; total mediana **198,1 ms** (1,76×) y suma
**28.662,8 ms** (1,67×). Los tres fixtures que cambiaban al saltar siempre el
provisional (`tokio_rs`, `debian_org`, `nixos_wiki`; 40, 16 y 37 referencias)
conservan el layout provisional y vuelven a coincidir. Tokio mantiene
`ab8c68e2…`.

El límite cambia el ranking solo en páginas patológicas (>4096 referencias),
donde el coste del layout de placeholders es desproporcionado; queda documentado
como fallback de latencia acotada, no como geometría exacta.

### Ronda 17: deduplicación de peticiones warm repetidas

El perfil de tokio mostró `fonts` = 1,27 s. El desglose: la ola pedía **seis
caras que comparten dos woff2**, y la respuesta lleva `Cache-Control:
max-age=0, must-revalidate`. `load_many` gastaba una conexión warm por cada
petición de la ola, así que revalidaba el mismo font varias veces de forma
serial (~1,1 s para 16 KB; el loader aislado tarda 334 ms y el decode 7–18 ms).

Cambios en `ResourceLoader::load_many`:

- deduplicar por `(CORS, cache key)` antes de consumir el presupuesto de
  conexiones warm;
- recordar también el resultado de la rama de caché (revalidación), para que
  los duplicados de un recurso `max-age=0` no vuelvan a pedirlo;
- en el camino de una sola entrada pendiente, pedir una vez y compartir el
  `Arc` entre los índices duplicados (los errores siguen reintentando por
  índice).

Test de regresión con servidor local keep-alive: cuatro URLs duplicadas y
obsoletas deben revalidarse **una vez**. Verificado que falla sin el parche.

| tokio | Antes | Ahora |
|---|---:|---:|
| `fonts` | 1,27 s | **0,17–0,19 s** |
| `total` | 4,3–5,5 s | **3,20–3,36 s** |
| PNG md5 | `ab8c…` | `ab8c68e2…` |

IANA conserva `455245…`. **100 snapshots: 0/100 md5**, sin cambio de corpus
esperado: sus fuentes son archivos locales y no pasan por la rama warm HTTP
(pasada final 208,1 ms de mediana, 1,59× de suma bajo la carga de esa pasada).
El beneficio es de sitios reales con `@font-face` que repiten archivos.

### Ronda 19: caché de contexto sin el propio nodo

La caché de `context_key` guardaba el prefijo de cada ancestro **incluyéndolo**
(lo que necesita un hijo), pero también lo devolvía cuando se pedía la clave de
ese mismo nodo. Si un nodo se cacheaba al medir un hijo, su propia clave pasaba
a incluirse a sí mismo y dejaba de coincidir con la calculada antes del hijo.
El test de invariancia
`context_key_is_stable_after_children_populate_prefixes` falla con el código
anterior y pasa con el arreglo: la caché solo responde para **padres**; la
clave de un nodo se calcula siempre a partir del prefijo de su padre.

| IANA | Antes | Ahora |
|---|---:|---:|
| sharing | 345 ms | **339 ms** |
| PNG md5 | `455245…` | `455245…` |

**100 snapshots: 0/100 md5**; tokio conserva `ab8c…`; los tres tests del
showcase (file, HTTP y determinismo) pasan con el golden existente. El prewarm
de texto y la caché de hash proyectado se midieron y descartaron por marginales
(ver commits revertidos); el siguiente objetivo sigue siendo `styles`/matching y
la carga de scripts.

### Ronda 20: el preload especulativo bloqueaba el parseo

El desglose de `decode_parse` mostró que el tiempo no era parseo:

| | decode | preload | parse | shadow |
|---|---:|---:|---:|---:|
| IANA | 13,7 ms | **276 ms** | 285,7 ms | 8,7 ms |
| tokio | 0,04 ms | **575 ms** | 2,7 ms | 0,08 ms |

`preload_subresources` lanzaba las transferencias **de forma síncrona** antes de
parsear, así que bloqueaba el parser con todos los subrecursos. Las etapas
posteriores ya tienen sus propias olas HTTP/2 (scripts, probe de imágenes,
estilos), por lo que el preload era trabajo duplicado y serializado.

`RenderOptions::speculative_preload` pasa a **opt-in** (default `false`); la
opción sigue disponible para hosts que quieran calentar la caché asumiendo el
bloqueo. Los tests de preload ahora lo activan explícitamente.

| | Antes | Ahora |
|---|---:|---:|
| tokio `decode_parse` | 575 ms | **~10 ms** |
| tokio `total` | 2,92 s | **1,90–2,30 s** |
| IANA `decode_parse` | 276–584 ms | **313–391 ms** |
| IANA `total` | 4,29 s | **4,05 s** |
| md5 IANA / tokio | `455245…` / `ab8c…` | iguales |

**100 snapshots: 0/100 md5**. El corpus usa `--no-network`, donde el preload ya
era un no-op, así que no cambia; el beneficio es de páginas reales con
subrecursos de red. Sigue lejos del 100×: ahora el coste dominante de IANA es
`styles` (~0,8 s) y el layout frío (~1,0 s), y en tokio imágenes/scripts.

### Ronda 21: gate perezoso de geometría para el probe de imágenes

El probe de imágenes no estaba en la ruta crítica más allá de la carga de scripts:
en tokio `load=354–410 ms` y `probe=271–403 ms` corren en paralelo. Pero se hacía
`join` **antes de ejecutar** los scripts, así que la ejecución esperaba al más
lento aunque ningún script consultara geometría.

Ahora:

- el probe sigue lanzándose en segundo plano y precargando los bytes (es el
  prefetch que evita que la fase de imágenes tarde 3–5 s);
- la ejecución empieza al terminar la **carga de scripts**;
- `forced_layout` recibe un `ImageProbeGate`: el provider de geometría espera
  al probe **solo si un script consulta** `getBoundingClientRect`/offsets/etc.;
- el gate se señaliza también en pánico del hilo, así una consulta no puede
  quedarse colgada.

| IANA (A/B alterna) | Sin gate | Con gate |
|---|---:|---:|
| `scripting` | 278–286 ms | **249–276 ms** |
| `total` | 4.090–4.161 s | **3.846–3.872 s** |
| PNG md5 | `455245…` | `455245…` |

Tokio no cambia: su probe (335–452 ms) ya era más lento que la carga de scripts.
**100 snapshots: 0/100 md5** (sin scripting, el gate no interviene). Test
unitario: una consulta de geometría bloquea hasta `finish` y se libera con el
guard.

### Ronda 22: layout de tabla O(filas × celdas) → O(celdas)

El layout avanzado de la tabla de IANA (1.604 filas, 11.228 celdas) se desglosó
con `MEGI_TRACE_PHASES`: columnas 14 ms, bordes 13 ms, **medición de celdas
420 ms**, alturas 63 ms, posicionamiento 93 ms.

Las fases de alturas y posicionamiento recorrían **todas las celdas para cada
fila** (~18M comprobaciones cada una). Se indexan las celdas por su fila de
inicio; el orden dentro de cada fila se conserva.

| Tabla IANA | Antes | Ahora |
|---|---:|---:|
| alturas de fila | 63 ms | **0,7 ms** |
| posicionamiento | 93 ms | **19 ms** |
| total tabla | 618 ms | **479 ms** |
| layout completo | ~966 ms | **~893 ms** |
| render total | ~4,05 s | **3,74 s** |
| PNG md5 | `455245…` | `455245a1c68a183787fe5f8040a0a4e7` |

También se probó paralelizar la medición de celdas (420 ms) por rangos
disjuntos de `flat_cells`: empeoró a **561 ms** por contención en las cachés
compartidas con solo 2 vCPU, así que se revirtió.

**100 snapshots: 0/100 md5**; `layout` suma 1,47× frente al baseline.

### Ronda 23: medición de texto — caché de glifos y reutilización de la cadena

El layout de la tabla de IANA ejecuta 11.068 contextos inline (11.244 líneas).
Con `MEGI_TRACE_PHASES` se aisló la medición de texto: 5.111 fallos de la caché
de avances (41 KB de texto) costaban **168 ms**, porque cada palabra única
reparseaba el TTF dos veces (`ttf_parser::Face::parse`) para resolver glifo y
avance. Además, cada medición rehacía la consulta de la fuente primaria antes
de aprovechar la cadena de fallback ya cacheada.

Cambios:

- `FontDatabase::glyph_cache`: `(bytes de la cara, índice, carácter)` →
  `(glyph id, avance)`, con `None` para caracteres ausentes. Los caracteres sin
  glifo conservan el avance de `.notdef` de la cara primaria, que es lo que
  sumaba el camino anterior (imprescindible para no mover banderas/emoji).
- `cached_fallback_chain`: reutiliza la cadena cacheada (su primera entrada es
  la primaria) en lugar de resolver la familia en cada palabra.

| IANA (A/B alterna, sin traza) | Antes | Ahora |
|---|---:|---:|
| layout | 888–971 ms | **617 ms** |
| render total | 3,79–4,49 s | **3,43–3,65 s** |
| PNG md5 | `455245…` | `455245a1c68a183787fe5f8040a0a4e7` |

| Corpus (100 snapshots) | Antes | Ahora |
|---|---:|---:|
| total (mediana) | 349,0 ms | **203 ms** (1,72×; suma 1,79×) |
| fase `fonts` (mediana) | 41,1 ms | **18,6 ms** (2,21×; suma 2,75×) |
| suma `layout` | — | 1,76× |
| md5 | — | **0/100** |

Una primera versión ponía a 0 los caracteres sin glifo: cambió **5/100 PNG**
(banderas regionales 🇨🇦). El corpus lo detectó y se restauró el avance
`.notdef`; el test `measure_text_glyph_cache_preserves_widths_across_calls_and_databases`
fija esa igualdad bit a bit. Tokio conserva `ab8c68e22a29a615ceeaaff299433e0f`.

### Ronda 24: batching de texto en tablas y caché de máscaras de ancestros

Dos perfiles nuevos:

- **Parser HTML**: en IANA, `decode_parse` (349 ms) era casi todo tree building.
  Las celdas se construyen en modo `InCell`, que delega los caracteres en las
  reglas de `in body`, pero el *fast path* que agrupa texto solo se activaba en
  `InBody`. Cada carácter de cada celda se procesaba como token independiente
  (~140k tokens) con una asignación UTF-16 por carácter. El batching se extiende
  a `InCell` e `InCaption` (los únicos modos que delegan literalmente en
  `in body`): tokens 192.924 → 65.664 y bytes agrupados 896 → 128.156.
- **Índice de selectores**: `ancestor_element_mask` recorría y hasheaba la
  cadena completa de ancestros para cada elemento (110 ms por pasada y otra
  vez en pseudo-elementos). Ahora el scratch de la pasada guarda la máscara por
  nodo: `mask(child) = mask(parent) | claves(parent)`, así hermanos y filas
  repetidas reutilizan el prefijo. `index` 110 → 83 ms y `pseudo` 110 → 59 ms
  por pasada.

| Corpus (100 snapshots) | Antes | Ahora |
|---|---:|---:|
| total (mediana) | 349,0 ms | **194 ms** (1,80×; suma 1,73×) |
| `decode_parse` (mediana) | 9,3 ms | **7,6 ms** (1,23×) |
| `styles` (mediana) | 23,0 ms | **12,2 ms** (1,89×) |
| md5 | — | **0/100** |

IANA, A/B intercalado bajo carga alta (4 ejecuciones por binario):

| IANA | Antes | Ahora |
|---|---:|---:|
| `decode_parse` (mediana) | 474 ms | **264 ms** |
| `styles` (mediana) | 1.456 ms | **1.284 ms** |
| total (mediana) | 5.314 ms | **4.954 ms** |
| PNG md5 | `455245…` | `455245a1c68a183787fe5f8040a0a4e7` |

Tokio conserva `ab8c68e22a29a615ceeaaff299433e0f` (su HTML es pequeño: el
cambio es neutro). `cargo test -p megi-html`, `-p megi-css` y las suites de
render pasan completas.

### Ronda 25: reutilizar la cascada pre-script tras reemplazar un SVG inline

IANA ejecuta scripts pero el DOM queda **idéntico** (54.430 nodos, 0 cambios: se
comparó un fingerprint por nodo antes/después). La única mutación era la
sustitución de **un** `<svg>` inline (263 B) por un `<img>` sintético, y eso
cambiaba `style_dom_signature` → se descartaba el mapa pre-script y se pagaba otra
cascada completa (~870 ms).

Ahora la caché se comprueba **antes** del pase de SVG inline. Si la firma coincide
con el snapshot pre-script (los scripts no tocaron el DOM) y no hay shadow roots,
se reutilizan los estilos y `restyle_document` resuelve solo lo afectado con
`RestyleDamage::element_replaced`: direcciones del mapa de invalidación para los
tags viejo/nuevo y sus atributos (self, descendientes, hermanos posteriores,
ancestros `:has()`); `:has(+ …)` cae a la pasada completa. Los estilos de nodos
desasociados se purgan antes de `finalize`.

Además, `document_symbols` serializaba el HTML completo de **cualquier** elemento
con `id` (la tabla de IANA: 100 ms) aunque `<use>` solo puede referenciar
elementos SVG; ahora filtra por namespace. La firma pre-inline solo se calcula
cuando existe snapshot (el corpus sin scripts no paga el escaneo).

| IANA (A/B intercalado, 4 ejecuciones) | Antes | Ahora |
|---|---:|---:|
| `styles` (mediana) | 837 ms | **172 ms** |
| total (mediana) | 3.702 s | **2.938 s** |
| PNG md5 | `455245…` | `455245a1c68a183787fe5f8040a0a4e7` |

| Corpus (100 snapshots) | Antes | Ahora |
|---|---:|---:|
| total (mediana) | 182,4 ms | **181,8 ms** |
| md5 | — | **0/100** |

Tokio: `styles` 41,8 → **9,6 ms**; total dentro del ruido; mismo
`ab8c68e22a29a615ceeaaff299433e0f`. Nuevo test
`element_replacement_matches_a_cold_pass` compara el restyle incremental contra
una pasada fría con efectos de tag, combinador de hermanos y atributo.

### Ronda 26: cascada pre-script perezosa

La cascada pre-script se resolvía siempre que había scripts (~765 ms en IANA),
aunque solo es observable por `getComputedStyle`, las APIs de medición, la
timeline de animaciones y la base de transiciones. Ahora se recolectan las hojas
de estilo (que la pasada final necesita igualmente) y la cascada queda en un
`LazyStyleSnapshot` sobre una copia del DOM pre-script:

- `getComputedStyle`/geometría/timeline la resuelven bajo demanda (proveedores
  perezosos; la copia conserva los NodeIds).
- En el stage de recursos se compara `style_dom_signature`: si los scripts no
  mutaron el documento, la base de transiciones es idéntica a los estilos
  finales y **no se materializa**; la pasada final resuelve una sola vez.
- Si el DOM cambió y la página puede tener transiciones, se resuelve la copia y
  se usa como baseline (misma semántica que antes, incluido el estado inicial a
  t=0 del test de transiciones).
- El probe de imágenes ya no depende de que existan estilos pre-script, pero
  solo se lanza con scripts candidatos y hereda `allow_file` del documento
  (corrige el test de seguridad de documentos remotos con imágenes `file:`).

| IANA (A/B intercalado, 4 ejecuciones) | Antes | Ahora |
|---|---:|---:|
| trabajo pre-script | 765 ms | **137 ms** (solo recolección) |
| pasada final | 165 ms (restyle) | **735 ms** (cascada única) |
| trabajo de estilos total | 930 ms | **872 ms** |
| total (mediana) | 2.860 s | **2.830 s** |
| PNG md5 | `455245…` | `455245a1c68a183787fe5f8040a0a4e7` |

| Corpus 100 snapshots | Antes | Ahora |
|---|---:|---:|
| total (mediana) | 181,8 ms | **182 ms** (sin cambios: sin scripts no hay cascada pre-script) |
| md5 | — | **0/100** |

Tokio conserva `ab8c68e22a29a615ceeaaff299433e0f`; las suites completas de
render y CSS pasan (incluido el test de transiciones a t=0).

**Siguiente palanca medida**: codificar el PNG cuesta **55–100 ms** (37% del
total de una página simple del corpus). El deflate propio ya está optimizado
(hash chains, filtros en una pasada, scratch reutilizado) y su salida es
byte-idéntica por los goldens; cambiarla exige decidir explícitamente el nuevo
md5 y verificar igualdad de píxeles. Descartados en esta ronda: prefetch de
fuentes con un loader frío (el TLS nuevo tarda ~800 ms frente a 162 ms en
caliente) y clonar la base de fuentes bundled (añade ~7 ms de layout por render).

### Ronda 27: deflate del PNG byte-idéntico

El perfil del corpus mostró que codificar el PNG costaba **55–100 ms** (37% de
`68k_news`: 58 ms de 157 ms; 100 ms en IANA), con el deflate propio como coste
dominante. Dos optimizaciones que preservan **exactamente** la secuencia de bits
(los goldens PNG siguen siendo byte-idénticos):

- Se elimina el prefill de hashes de 3 bytes sobre todo el buffer (6 MiB de
  scratch): cada posición se inserta una sola vez, así que el hash se calcula en
  el punto de inserción. Mismo estado de tablas y mismo parseo greedy.
- `BitWriter` vuelca una palabra de 32 bits con un solo `extend_from_slice` en
  vez de cuatro `push` con comprobación de capacidad, más el byte restante. Los
  bytes emitidos y su orden no cambian.

| Página (A/B pareado) | Antes | Ahora |
|---|---:|---:|
| `68k_news` | 158 ms | **140 ms** (−11%) |
| `wiki_sha2` | 284 ms | **272 ms** (−4%) |
| `sqlite_pragma` | 361 ms | **345 ms** (−4%) |
| IANA total (4 ejecuciones) | 2.842 s | **2.794 s** |
| PNG md5 | — | **idéntico** |

Corpus 100 páginas pareado: **0/100 md5**, mediana 181,7 → **181,0 ms** (la
página mediana tiene poco PNG; la mejora se concentra en las pesadas). IANA
conserva `455245a1c68a183787fe5f8040a0a4e7` y tokio
`ab8c68e22a29a615ceeaaff299433e0f`.

Queda como siguiente palanca el resto del deflate (búsqueda LZ77 e inserción de
cada posición, inherentes al formato) y, sobre todo, sharing CSS (~370 ms) y
layout (~607 ms) de IANA.

### Ronda 28: cadenas de fallback de fuentes sin clonar ni re-indexar

El perfil de las celdas de IANA mostró 5.111 fallos de la caché de avances
(41 ms de shaping) y ~50k mediciones de palabras. Cada medición clonaba el
`Vec<Font>` de la cadena de fallback (Strings de nombres por cara) y construía
la clave de la caché general, que **asigna un `Vec<String>` con cada familia en
minúsculas** y la hashea:

- La cadena se conserva como `Arc<Vec<Font>>`; ya no se clona por medición.
  Shaping 41,1 → **32,8 ms**.
- `FontDatabase::last_chain_match`: compara la lista de familias entrante con la
  última cadena (`eq_ignore_ascii_case`, sin asignar ni hashear). Shaping
  32,8 → **29,3 ms**; collect de celdas 144,8 → **140,2 ms**.
- La caché se reinicia en `new()`/`clone()` y cubre familia+peso+estilo; un test
  nuevo alterna familia/peso y compara contra una base fresca.

| Corpus 100 páginas (A/B pareado) | Antes | Ahora |
|---|---:|---:|
| total (mediana) | 202,6 ms | **195,9 ms** |
| delta pareado (mediana) | — | **−2,1 ms** |
| md5 | — | **0/100** |

IANA conserva `455245a1c68a183787fe5f8040a0a4e7` y tokio
`ab8c68e22a29a615ceeaaff299433e0f`. El efecto en el corpus es pequeño porque
solo las páginas con mucho texto único pagan los fallos de shaping; en IANA el
coste de shaping de las celdas baja un 29%.

### Ronda 29: fast-path de familia y métricas en el medidor de texto

El perfil de las celdas de IANA mostró ~50k mediciones de palabras y ~31k
consultas de métricas. Cada una hasheaba la cadena de `font-family` (a menudo una
lista larga tipo `-apple-system, BlinkMacSystemFont, "Segoe UI", …`) para las
cachés de familias/métricas.

`MeasurerCache` guarda ahora:

- `last_family`: comparación exacta de la cadena antes de hashear; una sola
  asignación al cambiar de familia (no por medición) y se invalida si la caché de
  familias se vacía por capacidad.
- `last_metrics`: memo del último `MetricsEntry` comparando familia + tamaño +
  `line-height` + peso + estilo; el valor es intrínseco a esas entradas y no
  queda obsoleto al limpiar los mapas.

| Corpus 100 páginas (A/B pareado) | Antes | Ahora |
|---|---:|---:|
| delta pareado (mediana) | — | **−6,8 ms por página** |
| delta pareado (media) | — | **−8,9 ms por página** |
| md5 | — | **0/100** |

Las medianas absolutas de los dos sweeps (179,0 vs 179,7 ms) quedan dentro del
ruido de carga del sistema; el estadístico fiable es el delta pareado por página,
que es negativo (el binario nuevo es más rápido en la mayoría de páginas).
IANA conserva `455245a1c68a183787fe5f8040a0a4e7` y tokio
`ab8c68e22a29a615ceeaaff299433e0f`; layout de IANA 578,7 ms en la ejecución de
validación.

### Ronda 30: codificador PNG por rachas con igualdad de píxeles

Decisión del usuario: se permite cambiar el flujo de bytes del PNG si los
píxeles decodificados son idénticos. No se añadió ninguna dependencia externa
(`AGENTS.md` §7 y la decisión D3 del encoder sin dependencias): se implementó
en `megi-raster` un codificador propio `zlib_compress_runs` de una pasada que
solo emite literales y coincidencias de distancia 1.

Las filas filtradas del PNG están dominadas por rachas de bytes iguales, así que
una pareja longitud/distancia-1 sustituye a la búsqueda LZ77 con cadenas de hash.
El flujo decodifica exactamente a las mismas scanlines; cambian los bytes del
IDAT y, por tanto, los goldens versionados.

Verificación (píxeles decodificados, no md5 del PNG):

| Corpus 100 páginas (A/B pareado) | Antes | Ahora |
|---|---:|---:|
| píxeles distintos | — | **0/100** |
| total (mediana) | 194,2 ms | **171,4 ms** |
| delta pareado (mediana) | — | **−21,8 ms por página** |
| bytes PNG totales | 10.206.002 | 15.411.577 (mediana ×1,345) |

| Página | Píxeles iguales | Bytes PNG | Total (8 ejecuciones alternadas) |
|---|---|---|---|
| IANA | sí | 74.896 → 111.989 | 2.994,6 → **2.869,7 ms**; delta pareado mediano **−63,2 ms** |
| tokio | sí | 129.485 → 207.549 | 2.029,6 → 2.179,8 ms; delta pareado mediano −98,5 ms, media −14,5 ms (ruido alto) |

**Goldens byte-exactos actualizados** (10 ficheros). Cada uno se regeneró con el
binario anterior, se comprobó que reproduce el golden de test píxel a píxel y
que el binario nuevo produce píxeles idénticos antes de sobrescribirlo:

| Golden | md5 antes | md5 después |
|---|---|---|
| `tests/fixtures/render/canvas_full/golden.png` | `45b3482a…` | `9147a265…` |
| `crates/render/tests/golden/dsd_slot.png` | `14379bbb…` | `55c26f25…` |
| `tests/fixtures/render/hn_title_mojibake.png` | `67ce3274…` | `d6cecd17…` |
| `crates/render/tests/golden/rust_nav.png` | `9711824b…` | `a761492d…` |
| `tests/fixtures/render/wiki_tabs.png` | `63ef30b5…` | `ef1df777…` |
| `tests/fixtures/render/webgl_triangle/golden.png` | `3d079f29…` | `83d3c6d1…` |
| `tests/fixtures/render/showcase/golden.png` | `a2a2eb45…` | `73b71378…` |
| `crates/render/tests/forms/golden/input_sizing.png` | `9d5ed782…` | `ea7fa30c…` |
| `crates/render/tests/forms/golden/input_pipeline.png` | `efb4608e…` | `643cedb0…` |
| `crates/render/tests/forms/golden/input_value_paint.png` | `b9316a21…` | `bce4a167…` |

El coste aceptado es PNG más grandes (mediana ×1,345 en el corpus), a cambio de
eliminar el trabajo superlineal de hash-chains en escaneos ya filtrados.

Tests: `megi-raster` (58/58, con round-trip del nuevo codificador por el inflater
propio), suite de goldens de `megi-render` tras la regeneración y `check_arch`
tras dividir los ficheros de `fonts` que superaban 500 líneas en `bundled.rs`,
`last_chain.rs` y `shape_metrics.rs`.

### Ronda 31: CRC slicing-by-8 y BitWriter de un solo flush (byte-idénticos)

Dos optimizaciones del encoder PNG que **no cambian ni un byte** de la
salida (mismos scanlines filtrados, mismo flujo DEFLATE, mismos checksums;
RFC 1950 §2.2/§9, PNG §5.4):

- `crc32_update` pasa de byte a byte a **slicing-by-8**: ocho tablas de
  256 entradas construidas en tiempo de compilación y ocho bytes por paso
  (con cola byte a byte). Es el coste dominante en las filas
  `png-encode-full/regions` con imagen no plana, donde el IDAT es grande.
- `BitWriter::write_bits` elimina el flush de un byte tras el de 32 bits:
  el resto es siempre < 32 bits (contrato `count <= 32`) y `finish` drena
  las 0–4 bytes restantes en orden LSB-first.

Fijado con tests de caracterización nuevos contra referencias
independientes: vectores CRC/Adler de Python `zlib` para 10.000 y 65.536
bytes LCG, pin de los scanlines filtrados de una imagen foto-ruido 64×48
(reproducido con una implementación Python independiente de los cinco
filtros §6.6) y pin del PNG completo 37×23 (3686 B, CRC `0x675e6fcf`).
Los goldens versionados no se tocan: `wiki_tabs_png_is_byte_identical`
(y canvas/dsd_slot) pasan byte a byte.

| Máquina A10-7300, release, `--filter png-encode` | Antes | Ahora | Ratio |
|---|---:|---:|---:|
| TOTAL (suma de medianas, 22 filas) | 678,1 ms | **479,4 ms** | **1,41×** |
| `png-encode-800x600-alpha` | 44,6 ms | **32,0 ms** | 1,39× |
| `png-encode-1024x768-alpha` | 77,0 ms | **57,3 ms** | 1,34× |
| `png-encode-full-800x600-10pct` | 41,5 ms | **28,1 ms** | 1,48× |
| `png-encode-full-1024x768-10pct` | 68,1 ms | **46,1 ms** | 1,48× |
| `png-encode-800x600` (plano) | 7,6 ms | **7,2 ms** | 1,05× |

Variante medida y **descartada**: scoring de filtros secuencial con
abandono anticipado (byte-idéntico, mismo pin verde), pero en A/B
intercalado ×3 perdió en alfa: 800×600 **36,3–37,5 → 68,9–70,0 ms** y
1024×768 **62,2 → 127,7–130,6 ms**: cinco pases sobre la fila cuestan más
que el escaneo combinado actual en esta máquina. Revertida.

Siguientes palancas medidas: Adler-32 con módulo diferido en u64, y el
scoring de filtros en un solo pase más barato (el predictor Paeth por
byte es el término caro), sin cambiar el filtro elegido.

### Ronda 32: Adler-32 diferido medido y descartado (sin cambio de código)

Se probaron dos reformulaciones del Adler-32 (RFC 1950 §9) con salida
byte-idéntica (pines de vectores `zlib` en verde en ambas), en A/B
intercalado ×3 contra el binario de `134f7057`, fila
`png-encode-800x600-alpha`:

| Variante | Medianas (3 rondas) | Veredicto |
|---|---|---|
| Base (bloques u32 de 8 B, módulo por chunk) | 37,1 / 37,3 / 36,9 ms | — |
| v1: módulo diferido u64, pesos inversos por byte | 38,7 / 39,5 / 39,7 ms | **descartada** (+6 %) |
| v2: bloques u64 con extracción explícita, pesos 8..1 | 38,5 / 38,7 / 38,5 ms | **descartada** (+5 %) |

La formulación vigente ya era la buena en esta CPU: sumas iteradas sobre
bloques fijos de 8 bytes que el compilador desrolla bien, con un solo
módulo por chunk de 5.552. El Adler es además una fracción pequeña del
encode (dominan el scoring de filtros y el escritor de literales
DEFLATE), así que ni la variante ganadora habría movido la fila. Árbol de
código limpio tras revertir; esta ronda queda solo documentada.

Siguientes palancas: scoring de filtros en un solo pase más barato (el
predictor Paeth por byte) sin cambiar el filtro elegido, y el lote de
literales del encoder runs para datos foto.

### Ronda 33: poda del scoring Paeth medida y descartada (sin cambio de código)

Variante sobre el escaneo combinado vigente: pre-pase barato con el coste
exacto de `None`, y flags de actividad por byte en el mismo escaneo para
dejar de acumular Sub/Up/Average/Paeth cuando su suma parcial alcanza el
coste `None` (en ese punto ya no puede ganar el desempate estricto, así
que el filtro elegido y los bytes emitidos no cambian; los pines de
scanlines filtrados y de PNG completo quedaron en verde).

Medida con un harness temporal aislado (60 iteraciones por patrón,
binarios intercalados ×3; mismo patrón foto-alfa y gradiente del bench):

| Patrón 800×600 | Base | Con poda | Veredicto |
|---|---:|---:|---|
| foto-alfa | 33,0 / 31,7 / 31,9 ms | 66,2 / 65,8 / 66,2 ms | **descartada (2,0×)** |
| gradiente | 30,3 / 30,3 / 30,3 ms | 60,7 / 60,7 / 60,7 ms | **descartada (2,0×)** |

Los CRC de salida son idénticos en ambas (`0x9cffcad4` foto,
`0x288b6a59` gradiente). La poda por byte sale el doble de cara: los
flags rompen la forma vectorizable del escaneo combinado (y en los
patrones del bench Paeth suele seguir vivo hasta el final de la fila,
porque su suma parcial no alcanza el coste `None`). Revertido; el
escaneo combinado actual sigue siendo la mejor formulación medida,
igual que concluyó la ronda 32 para el Adler.

Siguiente palanca: el lote de literales del encoder `runs` de DEFLATE
(dominante en datos foto, donde casi cada byte es un literal), sin
tocar la secuencia de símbolos.

### Ronda 34: lote de literales del encoder `runs` medido y descartado (sin cambio de código)

Dos variantes byte-idénticas (pines de PNG y CRC de salida idénticos en
duplex; RFC 1951 §3.2.6, códigos fijos):

- **v1, tramo literal empaquetado**: tabla `code|len<<16` de una carga y
  pre-escaneo del tramo sin runs ≥3 para empaquetar en registros locales.
  Harness aislado intercalado ×3: foto-alfa 33,2/33,0/33,2 ms frente a
  base 32,9/31,8/32,2 ms → **descartada** (el pre-escaneo cuesta lo que
  ahorra el empaquetado).
- **v2, tabla empaquetada por literal**: una sola carga código+longitud
  por literal, sin pre-escaneo. El harness aislado la midió ganadora
  (foto 30,6/30,5/30,8 frente a 31,6/31,7/31,6 ms), pero el bench
  canónico intercalado ×2 la dio **perdedora**: TOTAL png-encode
  490,7/488,9 frente a 480,3/477,4 ms (+2,3 %), y alfa/full-10pct más
  lentos en ambas rondas. Manda el bench canónico: el harness de un solo
  binario pequeño esconde efectos de layout/enlace → **descartada**.

El escritor vigente (`write_bits` inline con flush de 32 bits, ronda 31)
sigue siendo la mejor formulación medida. Lección de método: una
micro-ganancia de una carga no sobrevive al layout del binario real;
verificar siempre en `megi-bench` antes de quedarse un cambio.

### Ronda 35: medición de texto por defecto y línea simple pre-dimensionada

Tres micro-rutas byte-idénticas en `megi-layout`, atacando el coste por
palabra del IFC (muestreo de pilas sobre la fila `layout/realistic-1mb`:
IFC/tokenize y `measure_text` del measurer por defecto entre los marcos
calientes; fases medidas antes: árbol ~130 ms, bloque ~160 ms):

- `DefaultTextMeasurer::measure_text`: vía rápida ASCII (la longitud en
  bytes es el conteo de caracteres; el producto no cambia), evitando el
  bucle general de decodificación UTF-8 por palabra.
- Override `measure_text_styled` en el measurer por defecto: una sola
  llamada concreta en vez del doble salto vtable del default del trait
  (peso/estilo se ignoran en este measurer, como antes).
- `try_format_simple_text_line`: un primer pase valida la forma de línea
  simple (un estilo, tokens palabra/espacio/hifenación), acumula anchos
  en el mismo orden y dimensiona el texto exacto; el segundo construye
  el `String` con una sola asignación en vez de crecimiento amortizado.
  El contenido y las sumas f32 son idénticos.

| A10-7300, bench intercalado ×3 | Base | Ahora | Ratio |
|---|---:|---:|---:|
| `layout/realistic-1mb` | 307,2 ms | **291,6 ms** | **1,05×** |
| `layout/sticky-text-1mb` | 240,5 ms | **225,7 ms** | **1,07×** |

Fidelidad: `cargo test -p megi-layout` completo en verde y goldens de
`megi-render` (canvas, wiki_tabs, dsd_slot) byte-idénticos.

### Ronda 36: fast-paths sin asignación en los fixups del árbol de cajas

La fase de construcción del árbol (~130 ms de la fila realista, medida en
la ronda 35) asignaba en cada elemento: `split_blocks_out_of_inlines`
creaba un `Vec` de salida nuevo más un `Vec` de un elemento por hijo
incluso cuando ningún inline contenía bloques, y los fixups de tablas
asignaban dos `Vec` por fila/grupo/tabla aunque los hijos ya fueran
válidos. Cuatro fast-paths que devuelven la entrada intacta cuando ningún
hijo cambiaría (misma secuencia de cajas; CSS 2.2 §9.2.1.1/§17):

- `split_blocks_out_of_inlines`: sin hijo inline con un hijo directo de
  nivel bloque, ningún hijo se divide (la misma condición que usa
  `split_inline_box`); se devuelve el `Vec` de entrada.
- `table_fixup_children`: con solo hijos de nivel fila, el bucle empuja
  cada hijo en orden y no envuelve ni descarta nada.
- `row_group_fixup_children` / `row_fixup_children`: con todos los hijos
  ya filas/celdas, el buffer pendiente queda siempre vacío.

| A10-7300, bench intercalado ×3 | Base (r35) | Ahora | Ratio |
|---|---:|---:|---:|
| `layout/realistic-1mb` | 291,5 ms | **269,1 ms** | **1,08×** |
| `layout/sticky-text-1mb` | 226,3 ms | **207,5 ms** | **1,09×** |

Fidelidad: `cargo test -p megi-layout` completo en verde y goldens de
`megi-render` (canvas, wiki_tabs, dsd_slot) byte-idénticos.

### Ronda 37: un solo lookup de estilo por hijo de elemento en el tree builder

El bucle de hijos de `build_box_for_node` consultaba el mapa de estilos
tres veces por hijo de elemento: `is_contents` (display), la presencia
para el estilo heredado de anónimos (`styles.get(..).is_none()`) y la
propia del callee — tres hashes SipHash de la misma clave por elemento.
Ahora el bucle hace un único `styles.get` por hijo de elemento (los
nodos de texto ni lo hacen: su resultado era siempre `None`) y pasa el
`&ComputedStyle` ya obtenido al callee como `fetched_style`; los nodos
de texto y otros no-elemento pasan `None`, que la rama de texto ignora.
Los sitios raíz/paralelos pasan su único fetch igual. Mismo árbol de
cajas resultante (CSS Display 3 §2.5 intacto).

| A10-7300, bench intercalado ×3 | Base (r36) | Ahora | Ratio |
|---|---:|---:|---:|
| `layout/realistic-1mb` | 270,0 ms | **261,8 ms** | **1,03×** |
| `layout/sticky-text-1mb` | 207,3 ms | **203,2 ms** | **1,02×** |

Fidelidad: `cargo test -p megi-layout` completo en verde y goldens de
`megi-render` (canvas, wiki_tabs, dsd_slot) byte-idénticos.

### Ronda 38: coste de la igualdad en el interning de estilos, medido y descartado (sin cambio de código)

Diagnóstico temporal (revertido) para acotar la igualdad completa de
`ComputedStyle` en cada hit del bucket de fingerprint del
`StyleCache` de layout: confiar en el fingerprint y saltar el `eq`
daba, intercalado ×2, realista 246,2/247,4 ms frente a base
261,7/258,8 ms y sticky 193,2/195,7 frente a 201,3/199,8 ms. La cota
superior del `eq` es ~13 ms en la fila realista (~5 %).

**No se puede cobrar**: auditoría de `ComputedStyle::compute_fingerprint`
(`crates/css/src/properties/computed/chunk2.rs`) frente a los campos de
`ComputedStyleInner`: el fingerprint es parcial a propósito — mezcla
solo la *longitud* de `font_family` y de `counter_reset`/
`counter_increment`, el espejo `overflow` (no `overflow_x`/`overflow_y`
por separado) y no mezcla `top/right/bottom/left`, `z_index`,
`border_color`/`border_style`, `background_image` ni `transform`. Dos
estilos que difieren solo en esos campos comparten bucket y solo el
`eq` evita compartirlos por error (contadores, recorte vertical y
desplazamientos cambiarían lo pintado). Saltarlo sería incorrecto
aunque los pines del bench no lo noten.

La vía exacta rápida es identidad de asignación (compartir
`Arc<ComputedStyle>` desde la cascada hasta layout en vez de clonar a
`HashMap<NodeId, ComputedStyle>` owned): es un cambio de API
cross-crate (css → paint → layout → render) que queda registrado como
trabajo futuro, no como micro-opt. Código sin cambios tras revertir el
diagnóstico; esta ronda queda solo documentada.

### Ronda 39: hash Fx del testigo de texto del memo intrínseco

Diagnóstico temporal (revertido) acotando el hash SipHash del testigo
de texto en `IntrinsicMemo::measure` (cada probe de una caja de texto
rehasheaba su contenido): ~3 ms en ambas filas intercalado ×2. Se
sustituye por un hash Fx (rotar-xor-multiplicar sobre chunks de 8
bytes, resto por byte): sigue siendo una huella de 64 bits del texto
completo para el testigo, sin el coste del SipHash por probe.

| A10-7300, bench intercalado ×3 | Base (r37) | Ahora | Ratio |
|---|---:|---:|---:|
| `layout/realistic-1mb` | 262,0 ms | **260,4 ms** | **1,01×** |
| `layout/sticky-text-1mb` | 202,5 ms | **202,0 ms** | **1,00×** |

Ganancia pequeña (el diagnóstico sin hash ya marcaba la cota en
~1,2–1,8 %): se conserva por consistente en la fila realista (3/3
rondas) y sin cambio semántico. Fidelidad: `cargo test -p megi-layout`
completo en verde y goldens de `megi-render` byte-idénticos.

### Ronda 40: FxHash en las cachés del `FontTextMeasurer` (ruta caliente)

La ruta de producción del IFC mide cada palabra con
`measure_text_styled`: lock del mutex de la caché + `get` SipHash en
`advances` (y `ensure_family`/`metrics` en los caminos de familia/métricas).
Los tres mapas de `MeasurerCache` pasan a un hasher FxHash en árbol
(rotar-xor-multiplicar sobre chunks de 8 bytes, sin dependencias
nuevas): solo cambia la colocación en buckets — la igualdad de clave
sigue verificando cada hit, y los anchos devueltos no cambian.

Medido con harness temporal sobre el pipeline real (documento realista
de 1 MiB, `layout_document_with_measurer` con
`FontTextMeasurer::bundled()`, pin geométrico del árbol idéntico en
todas las corridas), intercalado ×3:

| Fase | Base (SipHash) | Ahora (FxHash) |
|---|---:|---:|
| caché caliente (hits) | 359,7 ms/layout | **357,0 ms** |
| caché fría (measurer nuevo/página) | 422,3 ms/layout | **422,3 ms** |

Ganancia pequeña y solo en caliente (~0,7 %, 3/3 rondas): en frío el
coste lo domina el shaping de las palabras distintas, no el hash. Se
conserva por consistente en la ruta de hits repetidos (forced layouts
de scripts sobre la misma página reutilizan el measurer).

Fidelidad: pin geométrico idéntico (105.573 cajas, misma suma), `cargo
test -p megi-layout` completo en verde, goldens de `megi-render`
byte-idénticos.

## Límites

- Las cifras live dependen de red/CDN; las de snapshots son deterministas.
- Sigue lejos del objetivo 100×: IANA usa ~0,77–0,79 s en `styles` (matching
  44 ms, **sharing 292 ms**) y ~1,0 s de layout final frío; el corpus queda en
  ~1,6–1,8×. Tokio ya baja a ~3,2–3,4 s. Las siguientes palancas son el layout
  frío de IANA, el intérprete JS (script load/probe en tokio) y `decode_parse`.
  La comparación con Chrome/Firefox es de pared y no controla perfiles ni caché.
- `cargo test -p megi-render --lib` pasa completo (incluido
  `huge_console_messages_are_bounded_in_entries_and_warnings`), verificado
  junto al gate §6.
