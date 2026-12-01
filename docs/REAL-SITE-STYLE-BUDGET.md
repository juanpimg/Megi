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
