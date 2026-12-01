# Plan de implementación — Framework de UI propio (`megi-ui`)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Construir `megi-ui`, un crate propio de UI que reutiliza el motor de layout/paint del navegador, y migrar el shell (`crates/browser`) de primitivas manuales a `UiTree`. Sin dependencias externas de UI.

**Architecture:** `megi-ui` es una librería de descripción y renderizado de árboles de UI. Cada `UiNode` se traduce a `LayoutBox`+`ComputedStyle` (reutilizando `megi-css`), se mide/posiciona con `megi-layout` y se pinta con `megi-paint`/`megi-display`. El event loop sigue en `megi-browser`. Theming via tokens CSS `--ui-*`. Accesibilidad via `accesskit`.

**Tech Stack:** Rust 1.91, 17+ crates existentes, `megi-layout`, `megi-paint`, `megi-display`, `megi-css`, `megi-fonts`, `megi-core`, `megi-svg`. Sin deps nuevas.

**Spec:** `docs/superpowers/specs/2026-12-01-ui-framework-design.md`

**Barra de producción (spec §2):** M5 (plataforma nativa) y M9 (producción) — accesibilidad auditada, impresión/descargas E2E, 100/100 sitios.

---

## Global Constraints

- `#![forbid(unsafe_code)]` en `megi-ui`.
- Máximo 10 WPs `in_progress`; el motor de WPs regenera la cola.
- Cada tarea termina con commit y gate verde; nunca se fusiona con CI roja.
- Los números publicados son **conseguidos**, nunca planeados.
- Un edge nuevo en el DAG requiere PR de arquitectura + actualización de `docs/architecture-deps.toml` y `AGENTS.md` §3.

---

## Task 0 — PR de arquitectura: añadir `ui` al DAG

**Files:**
- Modify: `docs/architecture-deps.toml`
- Modify: `AGENTS.md` (§3 DAG)
- Modify: `docs/AGENT-INDEX.md` (lista de crates)

- [ ] **Step 1: Añadir edge `ui` y actualizar `browser`**

En `docs/architecture-deps.toml`:

```
# ui may import the crates listed below.
edges.ui = ['core', 'css', 'display', 'fonts', 'layout', 'paint']
```

Y cambiar:

```
edges.browser = ['sandbox', 'ui', 'webview']
```

- [ ] **Step 2: Actualizar `AGENTS.md` §3**

Añadir `ui` al DAG en prosa:

```
core → html, css, net, js, image, fonts
css + fonts → layout → paint → raster → render → webview → browser; browser → sandbox (hoja), ui
image + fonts → svg → render
display (core + fonts) es el contrato de paint y raster.
ui (core + css + display + fonts + layout + paint) es el framework de UI del shell.
```

Y en prohibiciones:

```
- `ui` NUNCA importa `render`, `webview`, `js`, `net` ni `browser` (es consumido por browser).
- `browser` importa `ui`, `webview` y `sandbox` (UI y webview son dependencias de primer nivel).
```

- [ ] **Step 3: Verificar**

```bash
python3 tools/check_arch.py
```

Esperado: exit 0.

- [ ] **Step 4: Commit**

```bash
git commit -s -m "arch: add megi-ui crate to the DAG (browser -> ui)"
```

---

## Task 1 — Scaffolding del crate `megi-ui`

**Files:**
- Create: `crates/ui/Cargo.toml`
- Create: `crates/ui/src/lib.rs`
- Create: `crates/ui/src/node.rs`
- Create: `crates/ui/src/style.rs`
- Create: `crates/ui/src/tree.rs`
- Modify: `Cargo.toml` (workspace)

- [ ] **Step 1: Crear `Cargo.toml`**

```toml
[package]
name = "megi-ui"
version = "0.1.0"
edition = "2021"
rust-version = "1.91"
description = "Megi Engine — UI framework for the browser shell, reusing the layout/paint engine"

[lib]
name = "megi_ui"
path = "src/lib.rs"

[dependencies]
megi-core = { path = "../core" }
megi-css = { path = "../css" }
megi-display = { path = "../display" }
megi-fonts = { path = "../fonts" }
megi-layout = { path = "../layout" }
megi-paint = { path = "../paint" }

[dev-dependencies]
megi-core = { path = "../core" }

[features]
default = []
```

- [ ] **Step 2: Añadir al workspace**

En el `Cargo.toml` raíz, añadir `"crates/ui"` a `members` y `megi-ui = { path = "crates/ui", version = "0.1.0" }` a `[workspace.dependencies]`.

- [ ] **Step 3: `lib.rs` mínimo**

```rust
#![forbid(unsafe_code)]
//! Megi UI framework: describe a UI tree, lay it out with `megi-layout`,
//! paint it with `megi-paint`. No external UI dependencies.

pub mod node;
pub mod style;
pub mod tree;

pub use node::UiNode;
pub use style::UiStyle;
pub use tree::UiTree;
```

- [ ] **Step 4: `node.rs`, `style.rs`, `tree.rs` con tipos del spec §3**

Implementar `UiNode`, `UiStyle`, `UiTree` (vacíos pero compilables). `UiTree::layout` y `UiTree::paint` son `todo!()` por ahora.

- [ ] **Step 5: Verificar**

```bash
cargo check -p megi-ui
```

Esperado: exit 0.

- [ ] **Step 6: Commit**

```bash
git commit -s -m "feat(ui): scaffold megi-ui crate (layout/paint reuse)"
```

---

## Task 2 — Traducción `UiNode` → `LayoutBox` + `ComputedStyle`

**Files:**
- Modify: `crates/ui/src/node.rs`
- Modify: `crates/ui/src/style.rs`
- Create: `crates/ui/src/convert.rs`
- Create: `crates/ui/tests/convert_tests.rs`

- [ ] **Step 1: Test rojo**

```rust
#[test]
fn box_with_width_100_becomes_layout_box_with_width_100() {
    let node = UiNode::Box { style: UiStyle { width: Length::Percent(100.0), ..Default::default() }, children: vec![] };
    let layout = convert::to_layout_box(&node);
    assert_eq!(layout.style.as_ref().unwrap().width, Length::Percent(100.0));
}
```

- [ ] **Step 2: Implementar `convert::to_layout_box`**

Mapeo 1:1 de `UiStyle` a `ComputedStyle` y de `UiNode` a `BoxType`. Usar `BoxType::BlockNode`/`InlineNode` según `display`.

- [ ] **Step 3: Verificar**

```bash
cargo test -p megi-ui --test convert_tests
```

Esperado: exit 0.

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): translate UiNode/UiStyle to LayoutBox/ComputedStyle"
```

---

## Task 3 — `UiTree::layout` y `UiTree::paint`

**Files:**
- Modify: `crates/ui/src/tree.rs`
- Create: `crates/ui/tests/layout_tests.rs`

- [ ] **Step 1: Test rojo**

```rust
#[test]
fn empty_box_layouts_to_viewport_size() {
    let mut tree = UiTree::new(UiNode::Box { style: UiStyle { width: Length::Percent(100.0), height: Length::Px(100.0), ..Default::default() }, children: vec![] }, Theme::dark());
    let layout = tree.layout(Rect::new(0.0, 0.0, 800.0, 600.0), &measurer);
    assert!((layout.dimensions.content.width - 800.0).abs() < 0.001);
    assert!((layout.dimensions.content.height - 100.0).abs() < 0.001);
}
```

- [ ] **Step 2: Implementar**

`layout`: traducir a `LayoutBox`, llamar `layout_document`, devolver el árbol.
`paint`: llamar `paint_document` sobre el árbol, devolver `DisplayList`.

- [ ] **Step 3: Verificar**

```bash
cargo test -p megi-ui
```

Esperado: exit 0.

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): UiTree layout and paint via megi-layout/megi-paint"
```

---

## Task 4 — Tema y tokens

**Files:**
- Create: `crates/ui/src/theme.rs`
- Create: `crates/ui/tests/theme_tests.rs`

- [ ] **Step 1: Test rojo**

```rust
#[test]
fn dark_theme_sets_ui_bg_token() {
    let theme = Theme::dark();
    assert_eq!(theme.tokens.ui_bg, Color::from_hex("#25272b"));
}
```

- [ ] **Step 2: Implementar `Theme` + `ThemeTokens`** con los tokens del spec §7 y `Theme::from_system()` leyendo `prefers-color-scheme`.

- [ ] **Step 3: Verificar**

```bash
cargo test -p megi-ui
```

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): theme tokens and prefers-color-scheme support"
```

---

## Task 5 — Componentes v1 (Box, Text, Icon, Button)

**Files:**
- Create: `crates/ui/src/components/box_.rs`
- Create: `crates/ui/src/components/text.rs`
- Create: `crates/ui/src/components/icon.rs`
- Create: `crates/ui/src/components/button.rs`
- Create: `crates/ui/src/components/mod.rs`
- Create: `crates/ui/tests/components_tests.rs`

- [ ] **Step 1: Test rojo por componente**

```rust
#[test]
fn button_renders_label_text() {
    let btn = Button::new("Click me").build();
    assert!(matches!(btn, UiNode::Button { .. }));
}
```

- [ ] **Step 2: Implementar constructores** con builder pattern, estados (hover/active/focus/disabled) y estilos por defecto del tema.

- [ ] **Step 3: Verificar**

```bash
cargo test -p megi-ui
```

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): Box, Text, Icon, Button components"
```

---

## Task 6 — Accesibilidad

**Files:**
- Create: `crates/ui/src/a11y.rs`
- Create: `crates/ui/tests/a11y_tests.rs`

- [ ] **Step 1: Test rojo**

```rust
#[test]
fn button_without_label_fails_a11y() {
    let btn = Button::new("").build();
    assert!(a11y::validate(&btn).is_err());
}
```

- [ ] **Step 2: Implementar `a11y::to_accesskit` y `a11y::validate`** que genera el árbol `accesskit::Node` y verifica nombres obligatorios.

- [ ] **Step 3: Verificar**

```bash
cargo test -p megi-ui
```

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): accesskit tree generation and validation"
```

---

## Task 7 — Migración del rail (`crates/browser/src/chrome/rail.rs`)

**Files:**
- Modify: `crates/browser/src/chrome/rail.rs`
- Modify: `crates/browser/Cargo.toml` (añadir `megi-ui`)
- Create: `crates/browser/tests/rail_ui_tests.rs`

- [ ] **Step 1: Reescribir `rail.rs`** para construir un `UiTree` con `Stack`+`Button`+`Icon` en vez de coordenadas absolutas.

- [ ] **Step 2: Test de paridad visual**

Capturar con `tools/capture_window_ui.sh` y verificar MAE ≤ 18 (HN), 14 (Rust), 22 (Wikipedia) contra `tests/fixtures/chrome/ui/`.

- [ ] **Step 3: Verificar gate**

```bash
cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings
```

- [ ] **Step 4: Commit**

```bash
git commit -s -m "refactor(browser): rail built with megi-ui (no absolute coords)"
```

---

## Task 8 — Migración de address bar y tab strip

**Files:**
- Modify: `crates/browser/src/chrome/address_bar.rs`
- Modify: `crates/browser/src/chrome/tab_strip.rs`

- [ ] **Step 1: Reescribir** ambas usando `UiTree` (Input, Button, Icon, Stack).

- [ ] **Step 2: Test de goldens md5** (md5 antiguo/nuevo en commit).

- [ ] **Step 3: Verificar gate completo.**

- [ ] **Step 4: Commit**

```bash
git commit -s -m "refactor(browser): address bar and tab strip via megi-ui"
```

---

## Task 9 — Migración de menús y dropdowns

**Files:**
- Modify: `crates/browser/src/chrome/menus.rs`
- Modify: `crates/browser/src/chrome/dropdown.rs`

- [ ] **Step 1: Reescribir** usando `Box`+`Button`+`Scroll`.

- [ ] **Step 2: Verificar accesibilidad (nombres obligatorios).**

- [ ] **Step 3: Verificar gate.**

- [ ] **Step 4: Commit**

```bash
git commit -s -m "refactor(browser): menus and dropdowns via megi-ui"
```

---

## Task 10 — Theming y modo oscuro/claro

**Files:**
- Modify: `crates/ui/src/theme.rs`
- Modify: `crates/browser/src/chrome/shell.rs`

- [ ] **Step 1: Implementar `Theme::from_system()`** leyendo `prefers-color-scheme`.

- [ ] **Step 2: Verificar** que el shell cambia de tema sin reiniciar.

- [ ] **Step 3: Verificar gate.**

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): theming with prefers-color-scheme"
```

---

## Task 11 — Animaciones y reduced-motion

**Files:**
- Modify: `crates/ui/src/style.rs` (Transition)
- Modify: `crates/ui/src/tree.rs`

- [ ] **Step 1: Implementar `Transition`** respetando `prefers-reduced-motion` (ya arreglado en #2328).

- [ ] **Step 2: Test rojo→verde** (animación desactivada con reduced-motion).

- [ ] **Step 3: Verificar gate.**

- [ ] **Step 4: Commit**

```bash
git commit -s -m "feat(ui): transitions respecting prefers-reduced-motion"
```

---

## Task 12 — Verificación final y documentación

**Files:**
- Modify: `docs/AGENT-INDEX.md`
- Modify: `docs/VISUAL-PARITY.md` (si aplica)

- [ ] **Step 1: Gate completo**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-targets
cargo check --workspace --no-default-features
cargo test --workspace
cargo test -p megi-webview --no-default-features
cargo run --release -p megi-test-harness -- --summary
python3 tools/check_arch.py
python3 tools/check_docs_links.py
python3 tools/update_progress.py --check
python3 tools/update_coverage.py --check
python3 tools/audit_coverage.py --check --strict
python3 tools/check_no_compile_gates.py
```

- [ ] **Step 2: Actualizar `docs/AGENT-INDEX.md`** con el nuevo crate `ui` y el plan.

- [ ] **Step 3: Commit final**

```bash
git commit -s -m "docs(ui): finalize megi-ui framework documentation"
```

---

## Autorevisión

- **Cobertura del spec**: §3 (modelo de datos) → Tasks 2-3; §4 (componentes) → Task 5; §5 (a11y) → Task 6; §6 (integración) → Tasks 7-9; §7 (theming) → Task 10; §8 (migración) → Tasks 7-9; §9 (riesgos) → mitigaciones en cada task; §10 (criterio de éxito) → Task 12. Cubierto.
- **Sin calendarización**: no hay fechas; solo dependencias lógicas y hitos. Correcto.
- **Sin topes funcionales**: la lista de componentes es v1, extensible. Correcto.
- **Consistencia**: los mismos nombres de tipos (UiNode, UiStyle, UiTree, Theme) se usan en spec y plan. Correcto.
- **Proporción**: el plan es un índice ejecutable; los detalles están en el spec. Correcto.

## Dependencias entre tasks

```
Task 0 (arch) ──► Task 1 (scaffold) ──► Task 2 (convert) ──► Task 3 (layout/paint)
                                                          │
                                                          ├──► Task 4 (theme) ──► Task 5 (components) ──► Task 6 (a11y)
                                                          │                                              │
                                                          │                                              └──► Task 7 (rail) ──► Task 8 (address/tab) ──► Task 9 (menus) ──► Task 10 (theming) ──► Task 11 (animations) ──► Task 12 (verify)
```

Tasks 4 y 5 pueden avanzar en paralelo con Task 3. Tasks 7-9 son secuenciales (migración del shell). Task 12 cierra.