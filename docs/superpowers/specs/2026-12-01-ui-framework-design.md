# Diseño — Framework de UI propio para el shell de Megi (`megi-ui`)

> **Estado**: propuesta aprobada por el dueño del proyecto (decisión autónoma del agente, 2026-12-01).
> **Fuente**: frustración documentada con el shell actual (`crates/browser/src/chrome*`) y el plan `2026-11-26-ui-quality-unblock-plan.md`.
> **Objetivo**: un framework de UI sólido, propio, determinista y embebible, reutilizando el motor de layout/paint ya existente, sin dependencias externas de UI.

---

## 1. Intención y problema

El shell de Megi (`crates/browser`: chrome, rail, tab strip, address bar, menús, status bar) se dibuja hoy con primitivas manuales sobre `winit`+`softbuffer`: coordenadas absolutas, texto medido a mano, iconos SVG hardcodeados, focus pintado a mano. Consecuencias:

- Cada cambio de layout es frágil y no escala (el rail, los favoritos y el historial son bloques de píxeles fijos).
- No hay flexbox/grid en la UI: centrar, envolver y alinear se hace a mano.
- No hay theming real: colores hardcodeados en `tokens.rs`.
- La accesibilidad (`accesskit`) se cablea a mano por componente.
- La paridad visual contra `docs/UI-TARGET.md` (`docs/images/ui-target.jpg`) se mide con MAE pero no se puede iterar rápido.

La vocación del proyecto es **100 % Rust desde cero y embebible**. Adoptar `gpui`/`iced`/`egui` violaría §2 (dependencias) y §3 (DAG) de `AGENTS.md`. La decisión autónoma es: **construir un crate propio `megi-ui` que reutilice el motor de layout y pintado del navegador**, porque el motor ya resuelve flexbox, grid, texto, bordes, sombras, focus y animaciones respetando `prefers-reduced-motion`.

---

## 2. Decisión de arquitectura (autónoma)

### 2.1 Nuevo crate `megi-ui`

- Ubicación: `crates/ui/` (nombre de crate `megi-ui`, siguiendo la convención `megi-*`).
- **No** es un framework con event loop propio. El event loop sigue en `megi-browser`. `megi-ui` es una **librería de descripción y renderizado** de árboles de UI.
- Reutiliza `megi-layout`, `megi-paint`, `megi-display`, `megi-css`, `megi-fonts`, `megi-core`. No reimplementa layout ni paint.

### 2.2 Dependencias (DAG)

Nuevo edge en `docs/architecture-deps.toml`:

```
ui = ['core', 'css', 'display', 'fonts', 'layout', 'paint']
```

Y `browser` pasa de `['sandbox', 'webview']` a `['sandbox', 'ui', 'webview']`.

Justificación: `ui` necesita layout/paint/display/fonts/css para renderizar, y `core` para el DOM/árbol. No necesita `render` (renderiza documentos web, no UI), ni `js` (la UI se controla desde Rust), ni `net` (la UI no hace red). `browser` consume `ui` para construir el chrome.

`bench` y `test_harness` añaden `ui` opcionalmente (solo para goldens de UI).

### 2.3 Restricciones heredadas

- `#![forbid(unsafe_code)]` en `megi-ui`.
- Archivo `.rs` ≤ 400 líneas (objetivo) / 500 (tope), crate ≤ 12.000 líneas.
- TDD obligatorio, goldens con md5, gate completo.
- Sin dependencias externas nuevas salvo iconos SVG (ya en `megi-svg`/`display`).

---

## 3. Modelo de datos

### 3.1 `UiNode`

```rust
pub enum UiNode {
    Box { style: UiStyle, children: Vec<UiNode> },
    Text { text: String, style: UiStyle },
    Icon { name: IconName, size: f32, style: UiStyle },
    Image { src: ImageSource, style: UiStyle },
    // Hojas interactivas:
    Button { on_click: UiAction, child: Box<UiNode>, style: UiStyle },
    Input { value: String, on_change: UiAction, style: UiStyle },
    Checkbox { checked: bool, on_toggle: UiAction, style: UiStyle },
}
```

Cada `UiNode` se traduce a un `LayoutBox` con `ComputedStyle` (reutilizando `megi-css`), de modo que el pipeline de `megi-layout` lo mide y posiciona igual que un elemento HTML.

### 3.2 `UiStyle`

Subset tipado de CSS, serializable a `ComputedStyle`:

```rust
pub struct UiStyle {
    pub display: Display,          // Flex, Grid, Block, InlineBlock
    pub flex_direction: FlexDirection,
    pub gap: f32,
    pub padding: EdgeSizes,
    pub margin: EdgeSizes,
    pub width: Length,
    pub height: Length,
    pub background: Color,
    pub border: Border,
    pub border_radius: f32,
    pub box_shadow: Option<Shadow>,
    pub color: Color,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_family: String,
    pub text_align: TextAlign,
    pub opacity: f32,
    pub overflow: Overflow,
    pub cursor: Cursor,
    pub transition: Option<Transition>,
}
```

Decisión: NO inventar un nuevo sistema de estilos. `UiStyle` es una proyección 1:1 de `ComputedStyle` + tokens de tema. Esto garantiza que el layout del shell y el layout de la página usan el mismo motor (consistencia, menos bugs).

### 3.3 `UiTree`

```rust
pub struct UiTree {
    pub root: UiNode,
    pub theme: Theme,
    pub focus: Option<NodeId>,
}
```

`UiTree::layout(&mut self, viewport: Rect, measurer) -> LayoutBox` invoca `layout_document` sobre el árbol traducido. `UiTree::paint(&self, layout: &LayoutBox, painter) -> DisplayList` invoca `paint_document`.

### 3.4 Tema

```rust
pub struct Theme {
    pub mode: ThemeMode, // Dark | Light (sigue prefers-color-scheme)
    pub tokens: ThemeTokens, // --ui-bg, --ui-fg, --ui-accent, --ui-border, --ui-hover, --ui-focus
}
```

Los tokens se inyectan como custom properties (`--ui-*`) en el UA stylesheet del shell, de modo que `UiStyle` puede referenciarlos (`background: var(--ui-bg)`). Esto permite theming sin recompilar.

---

## 4. Componentes (v1)

| Componente | Descripción | Estado inicial |
|---|---|---|
| `Box` | Contenedor genérico con estilo | v1 |
| `Text` | Texto con estilo tipográfico | v1 |
| `Icon` | SVG propio (reutiliza `megi-svg`) | v1 |
| `Button` | Botón con estados hover/active/focus/disabled | v1 |
| `Input` | Campo de texto con cursor y selección | v1 |
| `Checkbox` / `Radio` | Control binario | v1 |
| `FocusRing` | Anillo de foco accesible | v1 |
| `Tooltip` | Tooltip con posicionamiento | v1 |
| `Stack` | Flex row/column (alias de Box con display:flex) | v1 |
| `Grid` | Grid layout | v1 |
| `Scroll` | Contenedor con scroll vertical | v1 |
| `Image` | Imagen con aspect-ratio | v1 |
| `Divider` | Línea separadora | v1 |
| `Badge` | Etiqueta pequeña | v1 |

Menús contextuales, dropdowns y diálogos se construyen componiendo `Box`+`Button`+`Scroll` (no componentes especiales), igual que la web.

---

## 5. Integración con accesibilidad

- `megi-ui` genera un árbol paralelo de `accesskit::Node` (roles, nombres, estados, focus) a partir del `UiTree`.
- `megi-browser` ya tiene `a11y` y `accesskit_winit`; `megi-ui` le entrega el árbol en cada frame.
- Regla: todo componente interactivo (`Button`, `Input`, `Checkbox`) debe tener `role` y `name` accesibles; el test de accesibilidad verifica que no haya nodo interactivo sin nombre.

---

## 6. Integración con el shell

- `crates/browser/src/chrome.rs` y `rail.rs` se reescriben para construir un `UiTree` en vez de dibujar primitivas.
- El event loop de `browser` llama a `ui_tree.layout()` + `ui_tree.paint()` cada frame, y presenta el `DisplayList` resultante con el mismo rasterizador que la página.
- Los eventos de input (mouse, teclado) se traducen a `UiAction` y se despachan al nodo bajo el cursor (hit-testing reutiliza `megi-layout`'s hit-test).

---

## 7. Theming y modo oscuro

- `Theme::from_system()` lee `prefers-color-scheme` (ya soportado por el motor de media queries, incluyendo el fix de `prefers-reduced-motion`).
- Tokens por defecto (oscuro, inspirado en Zen Browser per `docs/UI-TARGET.md`):
  - `--ui-bg: #25272b`
  - `--ui-bg-elevated: #35373b`
  - `--ui-fg: #e8e8e8`
  - `--ui-fg-muted: #9a9a9a`
  - `--ui-accent: #ff6600`
  - `--ui-border: #3a3a3c`
  - `--ui-focus: #4a9eff`
  - `--ui-hover: rgba(255,255,255,0.06)`
- Modo claro: tokens invertidos automáticamente (no un tema separado).

---

## 8. Plan de migración (no big-bang)

1. **Hito A** (en curso, `ui-quality-unblock`): iconos SVG, estados/foco, favicons, gate visual. Ya en marcha.
2. **Hito B**: `megi-ui` crate con `Box`/`Text`/`Icon`/`Button` + traducción a `LayoutBox`. Reescribir `rail.rs` como `UiTree`. Goldens md5.
3. **Hito C**: `Input`, `Checkbox`, `Tooltip`, `Scroll`. Reescribir `address_bar` y `tab_strip`.
4. **Hito D**: menús (`menus.rs`), dropdowns, diálogos. Reescribir `shell.rs`.
5. **Hito E**: theming completo, animaciones, accesibilidad auditada.

Cada hito cierra con: tests de layout (md5), paridad visual MAE ≤ umbral, gate completo, PR revisado por humano.

---

## 9. Riesgos y mitigaciones

| Riesgo | Mitigación |
|---|---|
| Duplicar lógica de layout en UI y página | Reutilizar `megi-layout`/`megi-paint` sin fork; `UiStyle` es proyección de `ComputedStyle` |
| Regresiones visuales del shell | Goldens md5 + `check_window_ui.py` MAE; cada PR incluye md5 antiguo/nuevo |
| Accesibilidad degradada | Árbol `accesskit` generado automáticamente; test de nombres obligatorios |
| Rendimiento (UI cada frame) | Layout incremental: solo re-layout si el árbol cambió (dirty flag) |
| Tamaño del crate | Objetivo ≤ 12.000 líneas; si crece, escindir `megi-ui-icons` |

---

## 10. Criterio de éxito

- `crates/browser/src/chrome.rs` y `rail.rs` ya no contienen coordenadas absolutas de píxeles para layout (solo para el contenedor raíz).
- `cargo test -p megi-ui` con ≥ 40 tests de componentes.
- Paridad visual MAE ≤ umbrales de `docs/UI-TARGET.md` (HN 18, Rust 14, Wikipedia 22) con capturas reales.
- `check_arch.py` verde con el nuevo edge `ui`.
- 0 `unsafe`, 0 warnings, gate completo.

---

## 11. Decisiones tomadas (autónomas)

1. **Nombre**: `megi-ui` (convención `megi-*`).
2. **Dependencias**: solo crates del motor (`core`, `css`, `display`, `fonts`, `layout`, `paint`). Sin crates externos de UI.
3. **Estilos**: reutilizar `megi-css`/`ComputedStyle` (no un DSL nuevo). `UiStyle` es proyección.
4. **Iconos**: SVG propio via `megi-svg`/`display` (ya planificado).
5. **Theming**: tokens CSS `--ui-*` + `prefers-color-scheme`.
6. **Accesibilidad**: `accesskit` (ya en browser).
7. **Animaciones**: respetar `prefers-reduced-motion` (fix #2328).
8. **No big-bang**: 5 hitos, cada uno con goldens y PR revisado por humano.

---

## 12. Referencias

- `AGENTS.md` §2 (vetos), §3 (DAG), §4 (tamaños), §5 (TDD), §7 (entrega).
- `docs/UI-TARGET.md` + `docs/images/ui-target.jpg` (referencia visual obligatoria).
- `docs/superpowers/plans/2026-11-26-ui-quality-unblock-plan.md` (Hito A).
- `docs/architecture-deps.toml` (DAG autoritativo).
- Zen Browser: ideas de diseño, sin vendorizar (`docs/UI-TARGET.md` §"Referencia de código").
- `crates/browser/src/chrome/` (estado actual).