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

**Decisión medida, no estética:** `DEFAULT_MAX_SCRIPT_BYTES` baja de 16 MiB a 4 MiB
(`crates/render/src/scripts/types.rs`). Un script que no cabe en 4 MiB cuesta más de
~7 s de reloj antes del primer pintado; saltarlo deja el resto de la página viva.
Medido:

| Límite por script | YouTube home | Items | GitHub | Items |
|---|---|---|---|---|
| 16 MiB | 24,7 s | 2078 | 34,1 s | — |
| **4 MiB** | **4,0 s** | **1606** | **7,9 s** | **4699** |

Además se añadió `--max-script-bytes N` para poder subirlo por sitio sin tocar código.

## 4. Dónde se va el tiempo ahora

Desglose de `RenderTimings` (segundos) en el estado posterior:

| Sitio | total | scripting | fetch | styles | fonts | items |
|---|---|---|---|---|---|---|
| youtube home | 4,15 | 0,76 | 0,37 | 0,51 | 1,29 | 1606 |
| youtube watch | 12,49 | 8,13 | 0,81 | 0,52 | 1,27 | 626 |
| github | 7,85 | 4,39 | 0,28 | 0,26 | 0,21 | 4699 |
| instagram | 3,44 | 1,89 | 0,45 | 0,00 | 0,51 | 64 |
| x.com | 1,11 | 0,10 | 0,39 | 0,01 | 0,32 | 101 |

- **`scripting` sigue siendo el cuello** en las webs con SPA: entre el 18 % y el 65 %
  del total, y es lo que separa YouTube watch (8,1 s) de YouTube home (0,8 s).
- **`fonts` (1,3 s) es el segundo coste** en YouTube: son las webfonts del tema, no
  layout; `fonts_loaded` es alto porque el CSS declara familias por subconjunto.
- **`styles` (0,5 s) es parseo de CSS** de YouTube (~1,1 MB de CSS en 12 hojas), ya
  separado de la adquisición por `styles_fetch` (ver `docs/REAL-SITE-STYLE-BUDGET.md`).
- **`layout`, `paint` y `raster` no aparecen**: 46-50 ms y 16-40 ms en GitHub, 0,2 s en
  YouTube. El motor de layout no es el problema en webs pesadas.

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
