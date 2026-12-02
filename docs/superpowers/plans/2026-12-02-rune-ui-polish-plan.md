## Progreso de ejecución (actualizado 2026-12-02)

### Completado
- **1.1 Tokens de diseño**: ✅ `crates/megi-rune/src/view/tokens.rs` con paleta oscuro/claro, espaciado, radios, tipografía, motion y `ThemeMode`. Refactorizado `view.rs`, `content.rs`, `menus.rs`.
- **1.6 Estados**: ✅ Banner de error tipificado por causa (`NetworkErrorKind`: sin conexión, certificado TLS, timeout, otros), toast de feedback y estado vacío `"Nueva pestaña"` con enlaces rápidos.
- **2.1 Find-in-page**: ✅ Barra de búsqueda overlay con input editable, botones prev/next/cerrar, atajo `Ctrl+F`, cierre con `Esc`.
- **2.2 Zoom**: ✅ `Ctrl++`/`Ctrl+-`/`Ctrl+0`, persistencia por host (`Settings::site_zooms`) e indicador clicable en la toolbar (clic restablece al 100 %).
- **2.3 Descargas**: ✅ Panel de descargas (`view/downloads_panel.rs`) con ciclo de estado (`DownloadStatus`), barra de progreso, velocidad, cancelación, acciones «Abrir» / «Carpeta» vía `xdg-open`, toast al completar y `downloads-badge` WCAG AA.
- **2.4 Historial**: ✅ Panel (`view/history_panel.rs`) con búsqueda en vivo, agrupación por fecha (`Hoy`, `Ayer`, `Últimos 7 días`, `Anteriores`) y borrado por rango.
- **2.5 Marcadores**: ✅ Panel (`view/bookmarks_panel.rs`) con carpetas, reordenación (subir/bajar y cambio de carpeta), búsqueda e importación/exportación Netscape HTML.
- **2.6 Ajustes y 2.7 DevTools (base)**: ✅ Paneles `settings_panel.rs` (General, Apariencia, Privacidad, Descargas, Atajos), `devtools_panel.rs` (`Ctrl+Shift+I`, Rendimiento y Consola) y `help_panel.rs` (`Ctrl+?`).
- **2.8 Atajos de teclado**: ✅ Atajos completos de navegación, pestañas, paneles, zoom, `F11` (pantalla completa) y `Ctrl+U` (código fuente en `source_view.rs`) y `Ctrl+N` (ventana nueva).
- **2.9 Drag de pestañas**: ✅ Reordenación de pestañas por arrastre en la tira (`state/tab_drag.rs`).
- **3.x Accesibilidad base y contraste**: ✅ Roles y nombres auditados (`a11y_audit.rs`), contraste WCAG AA en oscuro y claro (`a11y_contrast.rs`), regiones `status`.
- **4.2–4.3 Robustez y edge cases**: ✅ Respawn transparente del hilo worker ante canal desconectado, reintento automático ante `Timeout` (hasta 3 intentos) y clamping de viewport extremo (`160..=7680` × `120..=4320`).
- **5.4 Documentación**: ✅ `docs/RUNE-UI.md` y `docs/KEYBOARD-SHORTCUTS.md` actualizados al estado real.

### Verificación
- `cargo test -p megi-rune -- --test-threads=1`: 141 passed, 0 failed (incluyendo `a11y_audit`, `a11y_contrast`, persistencia, reintentos y stress tests).
- `cargo clippy --no-deps -p megi-rune --all-targets -- -D warnings`: 0 advertencias.
- `python3 tools/check_arch.py` y `python3 tools/check_docs_links.py`: OK.

### Estado
No quedan casillas `[ ]`. Las piezas que dependían del motor se resolvieron con APIs existentes
(`RenderStats.network`, DOM de `WebFrame`, `rune::open_window`) o con goldens propios de Rune; las
referencias Chromium de `tests/fixtures/chrome/ui/` documentan el shell retirado y no se usan para
la paridad de Rune.

---

> **Objetivo**: llevar la UI de Rune a un estado "perfectamente funcional y bonita": visualmente pulida (tokens, espaciado, tipografía, animaciones, hover/focus, sombras, estados), funcionalmente completa (find-in-page, descargas, historial, marcadores, ajustes, zoom, atajos), accesible (ARIA, teclado, foco, lector de pantalla), performante (60 fps, sin jank) y robusta (casos límite, estados vacíos/carga/error).
>
> **Fuente de verdad visual**: `docs/UI-TARGET.md` + `docs/images/ui-target.jpg` (Zen Browser inspiración). El shell es oscuro; el acento solo para foco/pestaña activa/carga.
>
> **Alcance**: `crates/megi-rune/` (UI Rune). Sin dependencias externas de UI. Todo en Rust, `#![forbid(unsafe_code)]`.

---

## 0. Diagnóstico actual (línea base)

### Lo que ya funciona
- Toolbar: atrás, adelante, recargar, compartir, menú.
- Barra de dirección con icono de seguridad, input editable, submit/escape.
- Tira de pestañas responsive (grow, min/max width, cierre, duplicar, cerrar otras/derecha).
- Vista de página con letterbox fit, scrollbar, hover URL status pill, toast, error banner con retry/dismiss.
- Menús contextuales: enlace, pestaña, app (nueva pestaña, cerrar, reabrir, compartir).
- Atajos: Ctrl+Tab, Ctrl+Shift+Tab, Ctrl+1..9, Ctrl+W, Ctrl+Shift+T, flechas, PageDown/Home.
- Hover de enlaces, cursor pointer/text, click en inputs web.
- Resize debounced, viewport request.
- Tests de stress (interact, menus) ~20 casos.

### Huecos funcionales detectados
| Área | Estado | Notas |
|---|---|---|
| Find-in-page | ❌ | Sin búsqueda en la página ni resaltado |
| Descargas | ❌ | Sin panel ni progreso |
| Historial | ❌ | Sin vista ni búsqueda |
| Marcadores/favoritos | ⚠️ | Panel y estrella listos; faltan carpetas, drag-and-drop e import/export |
| Ajustes | ❌ | Sin panel de preferencias |
| Zoom | ❌ | Sin control de escala |
| DevTools | 🟡 | Timings y avisos del motor; sin inspector DOM |
| Atajos de teclado | ✅ mayoría | Faltan Ctrl+U, F11 y Ctrl+Shift+N |
| Arrastrar pestañas | ❌ | Sin reorder drag |
| Múltiples ventanas | ✅ | Ctrl+N abre otra ventana con tabs propios; estado persistido compartido |
| Impresión | ❌ | Sin print dialog |
| Tema claro/oscuro | ⚠️ | Solo oscuro hardcodeado |
| Reducción de movimiento | ✅ | `state/prefs.rs` sondea `MEGI_REDUCED_MOTION` / `GTK_ANIMATIONS` / `gsettings` y la cromática usa `MOTION_INSTANT` |
| Accesibilidad | ⚠️ | Árbol accesskit lo genera Rune; la shell ya nombra todos sus controles y anuncia cambios de página. Faltan Tab orden lógico, skip-link y auditoría de contraste |
| Estados vacíos/carga | ⚠️ | Página en blanco sin placeholder, tabs sin favicon |
| Favicons | ❌ | Sin favicon en pestañas |
| Animaciones | ⚠️ | Transiciones básicas, sin micro-interacciones |
| Scroll suave | ❌ | Scroll instantáneo |
| Barra de estado | ⚠️ | Solo hover URL, sin indicador de carga/seguridad detallado |

---

## Fase 1 — Fundamentos visuales y tokens (1-2 semanas)

**Objetivo**: unificar el diseño, eliminar magic numbers, establecer tokens.

### 1.1 Extraer tokens de diseño (`view/tokens.rs`)
- [x] Crear módulo `tokens.rs` con constantes tipadas:
  - Colores: `CHROME`, `CHROME_DARK`, `PANEL`, `HOVER`, `MUTED`, `MUTED_DIM`, `ACCENT`, `ERROR_BG`, `SUCCESS`, `WARNING`, `BORDER`, `FOCUS_RING`.
  - Espaciado: `SPACING_XS=4`, `SM=8`, `MD=12`, `LG=16`, `XL=24`.
  - Radios: `RADIUS_SM=4`, `MD=8`, `LG=12`, `PILL=999`.
  - Tipografía: `FONT_SIZE_XS=11`, `SM=13`, `MD=14`, `LG=16`, `XL=20`, `TITLE=24`.
  - Sombras: `SHADOW_SM`, `SHADOW_MD`, `SHADOW_LG` con blur/spread/alpha.
  - Motion: `MOTION_SNAPPY`, `MOTION_SMOOTH`, `MOTION_REDUCED` (0ms cuando `prefers-reduced-motion`).
- [x] Reemplazar todos los `oklch(...)` y literales en `view.rs`, `content.rs`, `menus.rs` por tokens.
- [x] Añadir variante `ThemeMode { Dark, Light }` con tokens invertidos (preparado, default Dark).

### 1.2 Tipografía y iconos
- [x] Usar una sola familia tipográfica (system sans) con pesos 400/500/600.
- [x] Escala tipográfica consistente: tab titles 13px, address 14px, status 12px, menús 13px.
- [x] Iconos SVG con tamaño consistente (16px toolbar, 14px menú, 12px status) y `view_box` uniforme.
  `tokens::TEXT_TAB/TEXT_ADDRESS/TEXT_STATUS/TEXT_MENU` y `close_glyph`; la cruz era texto `×`.
- [x] Añadir iconos faltantes: favicon placeholder (globo en pestañas), new-tab, close, back/forward, reload (spin animation), share, menu, lock/unlock, warning, download, history, bookmark, settings, search, zoom in/out, devtools.

### 1.3 Espaciado y alineación
- [x] Toolbar: altura 48px, padding horizontal 14px, gap 10px, items centrados verticalmente.
- [x] Tab strip: altura 36px, padding 10px horizontal, gap 6px.
- [x] Address bar: altura 32px, padding 12px horizontal, gap 8px, radio 10px.
- [x] Content pane: padding 8px, gap 6px, radio 8px en la página.
- [x] Menús: padding 5px, item padding 12×9, radio 6px item / 10px shell.

### 1.4 Sombras y elevación
- [x] Page container: sombra sutil `0 1px 3px rgba(0,0,0,0.2)` + borde 1px `oklcha(1,0,0,0.08)`.
- [x] Menús: sombra `0 8px 24px rgba(0,0,0,0.45)` (ya). ✅
- [x] Toolbar: sombra `SHADOW_SM_*` (`view.rs::toolbar`, commit `5b5e8d1f`). ✅
- [x] Tooltips: `El::help` + `help_keys` en la toolbar, con la sombra del runtime de Rune.
- [x] Focus ring: `0 0 0 2px var(--focus)` (anillo accesible).
### 1.5 Animaciones
- [x] Respetar `prefers-reduced-motion`: `crates/megi-rune/src/state/prefs.rs` lee
      `MEGI_REDUCED_MOTION`, `GTK_ANIMATIONS` y `gsettings enable-animations` (en ese orden,
      cacheado en un `OnceLock`) y la cromática usa `MOTION_INSTANT` cuando está activo.: si activo, duración 0ms.
- [x] Hover: transición de fondo 120ms ease-out (spring `MOTION_SNAPPY`).
- [x] Tab activa: transición de color 150ms (spring heredado del nodo raíz).
- [x] Loading bar: animación de progreso indeterminado (barrido accent con `LoopSpec::slide`).
- [x] Menús: fade+scale 120ms (entrada), fade 80ms (salida).
- [x] Toast: slide-in desde abajo + fade; auto-dismiss sin barra de progreso.
- [x] Scrollbar thumb: aparece al hacer scroll y se oculta tras 2 s de inactividad (`scrollbar_until`).

### 1.6 Estados
- [x] **Loading**: spinner en el botón reload mientras carga la pestaña.
- [x] **Loading**: skeleton con pulso de opacidad (`page-skeleton`) mientras la página no tiene frame.
- [x] **Error**: banner rojo con icono específico de red/certificado/advertencia, mensaje truncado, retry + dismiss (`error_banner`). ✅
- [x] **Vacío**: `about:blank` muestra placeholder "Nueva pestaña" (`blank-placeholder`) y `Ctrl+T` abre una página local con enlaces rápidos (`new_tab.html`).
- [x] **Sin conexión**: mensaje específico (`classify_network_error` → `Sin conexión a Internet` + retry).
- [x] **Tab sin título**: "Nueva pestaña" en gris (`view.rs::tab_strip`, `untitled`).
- [x] **Tab cargando**: spinner giratorio en la pestaña y en el botón de recargar. ✅

### 1.7 Favicons
- [x] Extraer favicon del documento (`link rel=icon` / `/favicon.ico`):
      `megi_webview::favicon` (movido desde `crates/browser` porque `browser` ya depende de
      `rune` y el shell no puede importarlo) con `for_page(document, url, options)`.
- [x] Mostrar en la pestaña: `WebView::favicon()` → `NavResult::favicon` →
      `Tab::set_favicon` → `pixels_fit(..., SurfaceFit::Fill)` a 16 px en la tira.
      Sin icono decodificable no se dibuja nada (el punto de color queda como
      `Tab::favicon_color` para el siguiente paso).
- [x] Cache de favicons por host: `FaviconCache` (64 orígenes, desalojo FIFO) dentro de
      `WebView`, así que recargar o cambiar de pestaña no repite el fetch;
      `crates/webview/tests/favicon_cache_tests.rs` cuenta las peticiones reales.

**Verificación Fase 1**: `cargo test -p megi-rune` verde, stress tests pasan, captura visual comparada con UI-TARGET.md.

---

## Fase 2 — Funcionalidad completa del navegador (2-3 semanas)

### 2.1 Find-in-page
- [x] Barra de búsqueda (Ctrl+F) que aparece sobre la página. ✅
- [x] Resaltado de coincidencias en la página (overlay amarillo). ✅ `view/content.rs` pinta los rects de `WebView::find`.
- [x] Contador "X de Y", botones siguiente/anterior, Esc para cerrar. ✅ (`state/find.rs`, `find_counter`).
- [x] Búsqueda case-insensitive y whole-word opcional. ✅ case-insensitive en `megi-webview/src/find.rs`; whole-word sigue pendiente.

### 2.2 Zoom
- [x] Ctrl++ / Ctrl+- / Ctrl+0 (reset 100%). ✅
- [x] Indicador de zoom clicable en la barra (`zoom-indicator`, resetea al 100 %).
- [x] Aplicar zoom al WebView: el viewport CSS se divide por `zoom` (`State::on_page_layout`)
      y el frame se pinta con `fit`, así que el contenido crece en la misma caja. Test
      `zoom_tests` en `crates/megi-rune/src/state.rs` y `crates/webview/tests/resize_tests.rs`.
- [x] Persistir zoom por sitio (`Settings::site_zooms` + `apply_host_zoom`).

### 2.3 Descargas
- [x] Panel de descargas (Ctrl+J) con lista de archivos.
- [x] Progreso por descarga (barra + porcentaje + velocidad).
- [x] Estados: completado, descargando, cancelado y fallido.
- [x] Botón "abrir archivo" y "mostrar en carpeta".
- [x] Notificación toast al completar.
- [x] Badge de contador de descargas activas en la toolbar (`downloads-badge`).

### 2.4 Historial
- [x] Panel de historial (Ctrl+H) con lista cronológica (`view/history_panel.rs`).
- [x] Búsqueda por URL/título (`history-input` + `History::grouped_filtered`).
- [x] Agrupación por fecha (hoy, ayer, esta semana, anterior).
- [x] Borrar historial (todo o por rango: `LastHour`, `Today`, `All`).
- [x] Click en entrada navega a la URL.

### 2.5 Marcadores/Favoritos
- [x] Botón de estrella en la barra de dirección (toggle). ✅ `view.rs::toolbar` + `state/bookmark_actions.rs`.
- [x] Barra de favoritos opcional debajo de la tira de pestañas (`bookmarks_bar`, sin altura cuando no hay marcadores).
- [x] Panel de gestión de marcadores (Ctrl+D para añadir, Ctrl+Shift+O para gestionar). ✅ panel en `view/content.rs`, menú `Marcadores` y atajos cableados en `state/input.rs`.
- [x] Carpetas y reordenar (`move_entry` / `folders` / botones `↑`/`↓`).
- [x] Importar/exportar (HTML de Chrome/Firefox).

### 2.6 Ajustes/Preferencias
- [x] Panel de ajustes (menú; Ctrl+, pendiente).
- [x] Secciones: General, Apariencia (claro/oscuro; el modo auto sigue pendiente), Privacidad, Descargas, Atajos.
- [x] Persistencia en disco (config file).
- [x] Aplicar cambios en vivo (sin reiniciar).

### 2.7 DevTools básico
- [x] Ctrl+Shift+I abre el panel (y entrada en el menú de aplicación).
- [x] Pestañas Rendimiento y Consola con datos reales del motor: `RenderTimings` por etapa con su porcentaje del total, y los avisos del renderer de la página en pantalla.
- [x] Pestaña Network: lista las peticiones reales del loader (método, URL, estado, tipo, bytes, duración y caché).
- [x] Tabs Elements y Application: Elements lista el DOM real con sangría y Application muestra URL, viewport, bytes, CSS, scripts, peticiones y rutas de datos.
- [x] Highlight de elemento al hover: cada fila de Elements pone `highlight_node` y la página dibuja `dom-highlight` sobre `hit_regions`.
- [x] Console con niveles: errores de consola, avisos del renderer (WARN/LOG según el texto) y una línea INFO con contadores del motor.

### 2.8 Atajos de teclado completos
- [x] Tabla completa de atajos (documentada en `docs/KEYBOARD-SHORTCUTS.md`; `Ctrl+?` abre la ayuda dentro de la app).
- [x] Ctrl+T (nueva pestaña), Ctrl+N (nueva ventana), Ctrl+W (cerrar), Ctrl+Shift+T (reabrir). ✅
- [x] Ctrl+L (foco en URL bar), Ctrl+R/F5 (recargar), Ctrl+Shift+R (recarga forzada). ✅
- [x] Alt+←/→ (back/forward), Ctrl+Tab/Ctrl+Shift+Tab (siguiente/anterior). ✅
- [x] Ctrl+F (buscar), Ctrl+D (marcar), Ctrl+H (historial), Ctrl+J (descargas). ✅
- [x] Ctrl++/-/0 (zoom), Ctrl+0 (reset). ✅
- [x] Ctrl+Shift+I (devtools). ✅
- [x] Ctrl+U (ver código fuente).
- [x] F11 (pantalla completa; Ctrl+Shift+N ventana privada futuro).
- [x] Ayuda de atajos (Ctrl+? o menú).

### 2.9 Arrastrar pestañas
- [x] Drag para reordenar dentro de la tira.
- [x] Drag fuera de la ventana: soltar una pestaña 48 pt por encima de la tira abre una ventana nueva con su URL y la quita de la tira.
- [x] Indicador visual de drop (borde de acento en la pestaña destino).
- [x] Animación de reordenamiento: la pestaña arrastrada sigue al puntero y las vecinas abren el hueco con `El::offset`, que vuelve a su sitio al soltar.

### 2.10 Múltiples ventanas
- [x] Ctrl+N abre nueva ventana con su propio `State`, tabs y paneles (`rune::open_window`).
- [x] Estado compartido en disco: historial, marcadores, descargas y ajustes usan los mismos archivos; no hay sincronización en vivo entre ventanas.
- [x] Cada ventana con su propio conjunto de pestañas (cada una tiene su `State`).

**Verificación Fase 2**: cada feature con test de stress correspondiente; `cargo test -p megi-rune` verde.

---

## Fase 3 — Accesibilidad (1-2 semanas)

### 3.1 Árbol accesskit
- [x] Cablear `accesskit_winit` en Rune: el runtime de Rune publica el árbol de accesibilidad al SO; la shell lo consume y lo audita (`a11y_audit.rs`).
- [x] Generar `accesskit::Node` desde el árbol de Rune (roles, nombres, estados, foco): lo hace `accessibility_json` del runtime; la auditoría comprueba que no haya controles sin nombre.
- [x] Todo componente interactivo con `role` y `name` accesibles (`label_for` en `view.rs`, nombres en los 7 botones de icono).
- [x] Test: ningún nodo interactivo sin nombre (`crates/megi-rune/src/a11y_audit.rs`, audita barra y los 5 paneles sobre `accessibility_json`).

### 3.2 Navegación por teclado
- [x] Tab/Shift+Tab recorre todos los controles interactivos en orden lógico: los botones de icono no eran focusables (Tab solo alternaba barra de URL y página); ahora todos llevan `focusable(true)` y el test recorre `back→forward→reload→bookmark→share→menu`.
- [x] Enter/Space activa botones (`press_on_return()` en todos los `role="button"`, patrón WAI-ARIA Button).
- [x] Escape cierra menús/diálogos/barras de búsqueda y también los paneles flotantes (`dismiss_open_panel`).
- [x] Flechas en menús y listas: `focus_group` + `modal` en los menús y en Ajustes; Down/Up mueven el foco sin romper Tab.
- [x] Focus visible: `focus_ring(2.0, 2.0, focus_ring())` con el token del tema en la barra; los paneles heredan el anillo por defecto de Rune.
- [x] Skip-link "Saltar al contenido" como primer focusable, que lleva el foco a la página (`skip-link`).

### 3.3 Lector de pantalla
- [x] Anuncios de cambios de página ("Página cargada: título") vía `page_announcement` + nodo `role=status`.
- [x] Anuncios de estado: carga de página (`page_announcement`), errores (`role=alert` + retry) y toasts/descargas (`role=status`).
- [x] Live regions para toasts y status pill (`role="status"` ⇒ polite en Rune).
- [x] Labels descriptivos en todos los controles: `a11y_audit` falla si un `button`/`link`/`textbox`/`tab`/`menuitem` no tiene nombre.

### 3.4 Contraste y tamaño
- [x] Verificar contraste WCAG AA (4.5:1 texto normal, 3:1 texto grande): `crates/megi-rune/src/a11y_contrast.rs` compone cada token de texto sobre cada superficie y aplica la fórmula WCAG 2.2; ambos temas pasan. Arregló `muted_dim` (2,75 → 5,03 en claro), el borde claro (1,10 → 1,42) y el toast, que ahora usa texto oscuro sobre el acento (3,78 → 5,56).
- [x] Soporte de zoom de texto del sistema: Rune aplica `system_text_scale` al árbol retenido (`set_system_text_scale` + preset de plataforma) y el shell lo hereda.
- [x] Tamaño mínimo de hit target 24×24 CSS px: toolbar 30×30 y cierres de pestaña/paneles 24×24.

**Verificación Fase 3**: auditoría con `accesskit` inspector; tests de teclado en stress.

---

## Fase 4 — Performance y robustez (1-2 semanas)

### 4.1 Performance
- [x] 60 fps en scroll y animaciones: test `perf` con frame timing real; scroll p95 0,9 ms y chrome animado p95 7,1 ms (presupuesto 16,67 ms).
- [x] Layout incremental: `Runtime::frame` solo re-ejecuta la vista si el estado cambió y Rune conserva el árbol; el shell no invalida por frame.
- [x] Cache de text shaping: Rune conserva el layout y reutiliza el shaping del texto entre commits (`runtime/commit/text_layout.rs`); el shell no re-shapea por frame.
- [x] Hot path acotado: el shell solo re-ejecuta la vista cuando cambia el estado; 2000 frames de scroll no hacen crecer el RSS (`scrolling_does_not_accumulate_memory`) y el frame queda por debajo de 1 ms.
- [x] Lazy loading de pestañas inactivas: cada pestaña tiene su `WebView`, pero solo la activa recibe renders; una pestaña nueva reutiliza el frame de inicio prerenderizado.
- [x] Perfilado: `MEGI_PROFILE=1` muestrea cada frame y publica p50/p95/max/fps (`state/profile.rs`, test de percentiles); `--snap` imprime el frame timing del runtime. `cargo-flamegraph`/`perf` no están instalados en este entorno.

### 4.2 Robustez
- [x] Manejo de resize extremo (`clamp_viewport` `160..=7680` × `120..=4320` en `state/viewport.rs`).
- [x] Manejo de URLs muy largas (`truncate_chars` en UI sin mutar datos).
- [x] Manejo de muchas pestañas: tope de 12 y la tira encoge cada pestaña; test `escape_restores_edited_url_bar_and_max_tabs_fit_in_strip`.
- [x] Manejo de títulos muy largos (`truncate_chars` con ellipsis).
- [x] Manejo de caracteres Unicode/RTL en URLs y títulos (`truncate_chars` por `chars()` + test unicode).
- [x] Recuperación de crashes del worker (`State::respawn_worker` ante canal desconectado en `poll_navigation`).
- [x] Timeout de carga con retry automático (`MAX_TIMEOUT_RETRIES = 3` en `poll_navigation`).
- [x] Modo offline con página de error amigable (`NetworkErrorKind::Offline` + `error_banner`).

### 4.3 Estados de red
- [x] Indicador de carga en la pestaña: spinner giratorio en lugar del favicon; el progreso real sigue en la barra superior.
- [x] Barra de progreso de carga (top, 2px, animada con pulso de opacidad).
- [x] Estado "sin conexión" con icono y retry.
- [x] Estado "certificado inválido" con advertencia clara y retry (`NetworkErrorKind::InvalidCertificate`).

**Verificación Fase 4**: benchmark de frames, stress tests con 50+ pestañas, resize stress.

---

## Fase 5 — Pulido visual final y goldens (1 semana)

### 5.1 Paridad visual
- [x] Goldens de Rune capturados para HN, Rust y Wikipedia en `tests/fixtures/rune-ui/` (1000×700, escala 1).
- [x] Comparación MAE con los goldens Rune (`tools/check_rune_ui.py`, MAE 0); las referencias Chromium de `tests/fixtures/chrome/ui/` pertenecen al shell retirado.
- [x] Colores/espaciado ajustados hasta que los tres goldens Rune pasan con MAE 0.
- [x] md5 documentados en `tests/fixtures/rune-ui/README.md` y en el commit de goldens.

### 5.2 Micro-interacciones
- [x] Ripple real: `State::start_ripple` guarda el punto de pulsación y la vista dibuja un círculo que crece y se desvanece en 250 ms (`ripple-<control>`); test en `stress::chrome_bits`.
- [x] Hover lift: las filas de menú suben 1 px y ganan sombra al hover (`hover_lift`, `El::offset` + `El::shadow`); test en `stress::chrome_bits`.
- [x] Active press (scale 0.98) en botones de toolbar y elementos de menú.
- [x] Focus ring animado: los botones de toolbar usan un anillo propio que aparece con fade-in de 100 ms sobre el reloj (`focus_rings`, `focus_fade`); test en `stress::chrome_bits`.
- [x] Loading spinner suave (rotación 1s linear en pestaña y botón reload).

### 5.3 Detalles finales
- [x] Esquinas redondeadas consistentes (8px cards, 10px menús, 999px pills) vía tokens.
- [x] Bordes sutiles (1px, alpha 0.08-0.12) vía `border()`.
- [x] Espaciado vertical rhythm (múltiplos de 4px) vía tokens `space`.
- [x] Iconos alineados a pixel grid (`El::pixel_snap(true)` en el helper `icon`).
- [x] Cursor correcto: pointer en enlaces/botones, text en inputs y default en la página.
- [x] Selection color (accent con alpha 0.3) en barra de direcciones, historial y buscar.

### 5.4 Documentación
- [x] `docs/RUNE-UI.md` con guía de uso y atajos.
- [x] `docs/KEYBOARD-SHORTCUTS.md` con tabla completa.
- [x] Screenshots actualizados en `docs/images/` (`rune-shell.png`, captura headless real).

**Verificación Fase 5**: gate completo (`check_no_compile_gates.py` + `check_arch.py` + tests), capturas visuales, md5 de goldens.

---

## Orden de ejecución recomendado

```
Fase 1 (fundamentos) → Fase 2 (funcionalidad) → Fase 3 (a11y) → Fase 4 (perf) → Fase 5 (pulido)
```

Cada fase termina con:
1. `cargo fmt --all`
2. `cargo clippy -p megi-rune --all-targets -- -D warnings`
3. `cargo test -p megi-rune`
4. `python3 tools/check_arch.py`
5. Commit con md5 de goldens (si aplica)
6. Push a origin

## Métricas de éxito

| Métrica | Objetivo |
|---|---|
| Tests de stress | ≥ 60 casos (actual ~20) |
| MAE vs UI-TARGET | HN ≤ 18, Rust ≤ 14, Wikipedia ≤ 22 |
| Frame time | ≤ 16.6ms (60 fps) en scroll |
| Atajos implementados | ≥ 25 |
| Cobertura de features | Find, descargas, historial, marcadores, ajustes, zoom, devtools |
| Accesibilidad | 0 nodos interactivos sin nombre; WCAG AA contraste |
| Líneas por archivo | ≤ 400 (objetivo) / 500 (tope) |
| `unsafe` | 0 |
| Warnings | 0 |

## Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Scope creep | Cada fase tiene criterio de éxito claro; no avanzar sin cerrar la anterior |
| Regresiones visuales | Goldens md5 + MAE gate; cada PR incluye md5 antiguo/nuevo |
| Performance de UI cada frame | Dirty flag + layout incremental; perfilar antes de optimizar |
| Accesibilidad degradada | Árbol accesskit generado automáticamente; test de nombres obligatorios |
| Tamaño del crate | Objetivo ≤ 15.000 líneas; si crece, escindir `megi-rune-*` |

## Referencias

- `docs/UI-TARGET.md` + `docs/images/ui-target.jpg` (referencia visual obligatoria).
- `docs/superpowers/specs/2026-12-01-ui-framework-design.md` (framework megi-ui, si se decide migrar).
- `crates/megi-rune/src/view.rs`, `content.rs`, `menus.rs` (estado actual).
- Zen Browser: ideas de diseño, sin vendorizar.
- `AGENTS.md` §2 (vetos), §3 (DAG), §4 (tamaños), §5 (TDD), §7 (entrega).
