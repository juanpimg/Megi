# Megi Rune — guía de la interfaz

`megi-rune` es el shell interactivo de Megi: una ventana nativa construida con el framework
Rune sobre el motor propio (`megi-webview`). Es el único shell gráfico que se distribuye; el
antiguo `megi-browser` queda como biblioteca headless y `megi-native` como CLI sin ventana.

![La ventana de Rune mostrando la página de inicio](images/rune-shell.png)

## Arrancar

```sh
cargo run -p megi-rune                     # ventana normal
cargo run -p megi-rune -- --snap out.png   # captura headless
cargo run -p megi-rune -- --tree           # árbol de elementos
cargo run -p megi-rune -- --scene inline-page
```

La primera pestaña abre la página de inicio local (una página de ejemplo renderizada por el
motor, sin red). `Ctrl+T` abre una pestaña nueva con enlaces rápidos. A partir de ahí se navega
con la barra de direcciones: si el texto tiene un esquema conocido o parece un host, navega; si
no, busca con el motor configurado.

## Distribución de la ventana

| Zona | Contenido |
|---|---|
| Toolbar (48 pt) | atrás, adelante, recargar, dirección, zoom, marcador, descargas, compartir, menú |
| Barra de carga (2 pt) | barrido indeterminado mientras el worker pinta |
| Tira de pestañas (36 pt) | pestañas arrastrables, cierre, duplicar, cerrar otras/derecha |
| Página (8 pt de margen) | frame RGBA del motor, con borde y sombra sutiles |
| Overlay inferior | URL bajo el cursor, anuncios de accesibilidad y toasts |

Los paneles flotantes (historial, marcadores, descargas, ajustes, DevTools, ayuda) se abren
desde la toolbar, el menú de la app o un atajo, y se cierran con `Esc`, su botón o pulsando
fuera cuando el menú lo permite. Solo hay un panel abierto a la vez.

## Funciones

- **Navegación**: atrás/adelante, recarga, historial por pestaña y apertura de enlaces en
  pestaña nueva con `Ctrl`/botón central.
- **Pestañas**: hasta 12, cierre, reapertura de la última cerrada, duplicado, menú contextual
  y reordenación arrastrando dentro de la tira. `Ctrl+N` abre otra ventana con sus propias pestañas.
- **Historial**: buscador por URL/título, agrupación por fecha y borrado por rango.
- **Marcadores**: guardar/quitar con `Ctrl+D`, carpetas, reordenación (subir/bajar y cambio de
  carpeta), búsqueda, salto directo e importación/exportación HTML Netscape.
- **Descargas**: descarga la página o un recurso enlazado, carpeta configurable, lista
  persistente con barra de progreso, velocidad actual, botón «Cancelar» en transferencias
  activas, acciones «Abrir» y «Carpeta», toast al completar y badge con alto contraste en
  la toolbar.
- **Buscar en página**: `Ctrl+F`, barra flotante con anterior/siguiente y recuento.
- **Zoom**: `Ctrl++`, `Ctrl+-`, `Ctrl+0`, persistencia por host en ajustes (`site_zooms`) e
  indicador clicable en la toolbar cuando no es 100 % (clic restablece al 100 %).
- **Pantalla completa y código fuente**: `F11` oculta la chrome (toolbar, barra de carga y
  tira de pestañas); `Ctrl+U` serializa/escapa la página actual y la abre en una pestaña
  local.
- **Ajustes**: General, Apariencia (tema oscuro/claro), Privacidad, Descargas y Atajos; cada
  cambio se guarda al instante en `$XDG_CONFIG_HOME/megi/settings.tsv`.
- **DevTools**: pestañas DOM (árbol real con highlight al hover), Rendimiento (timings del
  pipeline), Red (peticiones del loader), App (documento, CSS, scripts, rutas) y Consola
  (errores/avisos/logs); se abre con `Ctrl+Shift+I`.
- **Robustez y errores de red**: clasificación de errores (sin conexión, certificado TLS,
  timeout, otros) con banner contextual, reintento automático ante timeout (hasta 3 intentos),
  respawn transparente del hilo worker si el canal se desconecta, clamping de viewport y página
  inicial `"Nueva pestaña"` con enlaces rápidos.
- **Accesibilidad**: todos los controles tienen rol y nombre, anillo de foco visible, anuncios
  de página y toasts como regiones `status`, y contraste WCAG AA en ambos temas.

## Atajos

La tabla completa está en [`KEYBOARD-SHORTCUTS.md`](KEYBOARD-SHORTCUTS.md). Dentro de la app,
`Ctrl+?` abre la misma referencia.

## Tema y tokens

`crates/megi-rune/src/view/tokens.rs` es la única fuente de color, espaciado, radios,
tipografía, movimiento y tamaños de componente. La paleta es estado de proceso (una ventana
tiene un tema a la vez) y el `view` la fija una vez por frame. Los tests de contraste
(`a11y_contrast.rs`) recorren cada par texto/superficie en oscuro y claro.

El movimiento se hereda del nodo raíz con `state::prefs::motion()`, que devuelve
`Spring::INSTANT` cuando el sistema pide movimiento reducido. Las animaciones nuevas deben
usar ese spring o `LoopSpec` (que también se aquieta con movimiento reducido).

## Estructura

```
crates/megi-rune/src/
  state/        # pestañas, navegación, paneles, persistencia, worker de render
  view/         # toolbar, pestañas, página, paneles, menús, tokens
  stress/       # tests de UI sobre Runtime<State> (clicks, teclado, arrastre, extremos)
  a11y_*.rs     # auditorías de nombres accesibles y contraste
```

El render ocurre en un hilo worker (`state/worker.rs`); la UI nunca bloquea el hilo de eventos.
Cada pestaña tiene su propio `WebView` y solo la pestaña activa recibe renders nuevos.

## Límites conocidos

- Varias ventanas: `Ctrl+N` abre una nueva, pero no hay arrastre de pestañas entre ventanas ni sincronización en vivo del estado (solo archivos compartidos).
- DevTools no edita el DOM, no dibuja un waterfall temporal ni ofrece una consola JS interactiva; sí muestra el árbol, las peticiones y los niveles de consola.
- Las páginas con mucho JavaScript (YouTube) aún pueden tardar o quedarse en su skeleton: usa el build `--release` y ten en cuenta que el motor JS es más lento que un navegador de escritorio. Una carga de más de 20 s muestra un aviso con reintento (`state/watchdog.rs`).
- Sin reanudación automática de descargas tras cerrar la app (Range requests).
- Sin golden screenshots de la ventana completa en CI (requiere GPU/display).
- Sin diálogo de impresión ni DRM.

## Verificación visual y de rendimiento

- Captura de referencia: `docs/images/rune-shell.png` (ventana completa, render real).
- Frame timing: los tests `stress::perf` exigen p95 < 16,67 ms en scroll y chrome animado, y 2000 frames de scroll no hacen crecer el RSS.
- Perfilado en vivo: `MEGI_PROFILE=1 cargo run -p megi-rune` imprime p50/p95/max/fps cada 120 frames.
- El plan [`docs/superpowers/plans/2026-12-02-rune-ui-polish-plan.md`](superpowers/plans/2026-12-02-rune-ui-polish-plan.md)
  no tiene casillas abiertas; las referencias Chromium de `tests/fixtures/chrome/ui/`
  corresponden al shell retirado y no se usan para Rune.
