<p align="center">
  <img src="docs/branding/logo/dragon-final-512.png" width="300" alt="Megi, el dragón">
</p>

<h1 align="center">Megi Web Engine</h1>

<p align="center">
  <strong>Un motor de navegación web open source, escrito desde cero en Rust.</strong><br>
  Sin forks de Blink, WebKit ni Gecko. Conformidad WHATWG/W3C verificada contra WPT.
</p>

<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-Edition%202024%20(MSRV%201.91%2B)-orange.svg?logo=rust" alt="Rust"></a>
  <a href="https://github.com/juanpimg/Megi/actions/workflows/ci.yml"><img src="https://github.com/juanpimg/Megi/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg" alt="License"></a>
  <a href="PROGRESS.md"><img src="docs/status/badge-tests.svg" alt="Tests"></a>
  <a href="PROGRESS.md"><img src="docs/status/badge-conformance.svg" alt="Conformance"></a>
  <a href="PROGRESS.md"><img src="docs/status/badge-crates.svg" alt="Crates"></a>
  <a href="PROGRESS.md"><img src="docs/status/badge-unsafe.svg" alt="unsafe"></a>
  <a href="https://github.com/juanpimg/Megi/actions/workflows/fuzz-nightly.yml"><img src="https://github.com/juanpimg/Megi/actions/workflows/fuzz-nightly.yml/badge.svg" alt="Fuzz nightly"></a>
</p>

<p align="center">
  <a href="PROGRESS.md"><strong>Estado vivo</strong></a> ·
  <a href="docs/GETTING-STARTED.md"><strong>Empezar</strong></a> ·
  <a href="docs/ARCHITECTURE.md"><strong>Arquitectura</strong></a> ·
  <a href="docs/AGENT-INDEX.md"><strong>Hoja de ruta</strong></a> ·
  <a href="https://juanpimg.github.io/Megi-web/"><strong>Web del proyecto</strong></a>
</p>

> **Pre-Alpha `v0.1.0`** · **18 crates** (18/18 con `#![forbid(unsafe_code)]`) · gate de conformidad **PASS** (4 suites).
> La estrategia vigente es **M0–M12**; las cifras antiguas (Q1–Q4, «anti-objetivos», «12 meses», topes de subtests) no son válidas. Todo número publicado es **conseguido** y verificable en [`PROGRESS.md`](PROGRESS.md).

## ¿Qué es Megi?

Megi es un motor de navegación web moderno, open source e independiente, construido desde cero en **Rust (Edición 2024)**. No es un fork: implementa el pipeline completo —HTML, CSS, layout, paint, raster, red, JavaScript y shell de escritorio— con las especificaciones **WHATWG/W3C** como contrato y **WPT / `html5lib-tests`** como verificación continua.

- **Motor completo**: del tokenizador HTML al rasterizado, sin motores ajenos.
- **Conformidad medible**: HTML5 100 % (4 suites), CSS Syntax WPT 30/30, gate PASS.
- **Base sólida**: 18 crates, cero `unsafe`, DAG acíclico y pruebas deterministas.

## Estado del proyecto

![Mapa de progreso M0–M12 (criterios verificados)](docs/status/progress.svg)

El estado vivo —tests, hitos cerrados y pendientes— está en **[`PROGRESS.md`](PROGRESS.md)**. La cobertura de capacidades es un informe aparte ([`coverage.html`](docs/status/coverage.html)); el aspecto real en webs se publica en **[`real-sites.html`](docs/status/real-sites.html)**. Historial de versiones: **[`CHANGELOG.md`](CHANGELOG.md)**.

> **Hoja de ruta vigente:** [estrategia y barra de producción](docs/superpowers/specs/2026-11-24-megi-ambition-design.md) · [master plan M0–M12](docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md) · [índice operativo](docs/AGENT-INDEX.md) · [tablero de work packages](docs/work-packages/BOARD.md).

## Empieza en 60 segundos

Requisitos: **Rust Edición 2024** (MSRV 1.91+; lo exige `boa_engine` 0.22). Para la ventana gráfica, X11 o Wayland.

```bash
# Shell Rune (UI por defecto): abre la ventana y usa la barra de direcciones
cargo run --release -p megi-rune

# Captura headless (sin servidor gráfico)
cargo run --release -p megi-native -- https://example.com --screenshot out.png --width 1024 --height 768

# Tests y gate de conformidad
cargo test --workspace
cargo run --release -p megi-test-harness -- --summary
```

> `megi-rune` es el shell interactivo. `megi-native` es el CLI headless (capturas, PDF, WebDriver e IPC); `megi-browser` queda como librería de servicios.

Guía completa: [`docs/GETTING-STARTED.md`](docs/GETTING-STARTED.md).

## Visual

![Render determinista de una página de prueba](docs/images/showcase.png)

Render determinista de una página compleja: CSS externo con `@import` y media queries, tablas, posicionamiento y PNG decodificado. Más capturas en [`docs/SHOWCASE.md`](docs/SHOWCASE.md).

## Arquitectura

El workspace es un **DAG acíclico de 18 crates** especializados. Cada capa tiene un contrato estrecho y se verifica de forma independiente.

```mermaid
graph TD
    render["crates/render (Pipeline Orquestador)"]
    render --> html["crates/html (Parser WHATWG)"]
    render --> css["crates/css (Syntax, Cascade & Layers)"]
    render --> layout["crates/layout (BFC, IFC, Grid & Tables)"]
    render --> display["crates/display (Contrato de Display List)"]
    render --> raster["crates/raster (Rasterizador & PNG)"]
    render --> paint["crates/paint (Construcción de Display List)"]
    render --> net["crates/net (HTTP/2, TLS & Cache)"]
    render --> js["crates/js (Boa Runtime & DOM Bindings)"]
    render --> fonts["crates/fonts (Tipografía & WOFF2)"]
    render --> image["crates/image (PNG, JPEG, GIF, WebP)"]
    render --> svg["crates/svg (Parser & Rasterizer)"]

    webview["crates/webview (API embebible)"] --> render
    browser["crates/browser (UI & Ventana)"] --> webview & sandbox["crates/sandbox (Aislamiento del renderer)"]
    html --> dom["crates/core (Arena de Nodos)"]
    layout --> dom
    paint --> image
```

<details>
<summary><strong>Ver los 18 crates y sus responsabilidades</strong></summary>

| Crate | Responsabilidad | Concurrencia / Seguridad |
|---|---|:---:|
| [`crates/core`](crates/core) | Arena de nodos DOM contigua con `NodeId` generacional libre de ciclos. | `#![forbid(unsafe_code)]` |
| [`crates/html`](crates/html) | Tokenizador y árbol WHATWG HTML5 con conformidad 100 %. | `#![forbid(unsafe_code)]` |
| [`crates/css`](crates/css) | Parser CSS Syntax L3, Cascade Layers, Selectors L4 y Bloom pruning. | `#![forbid(unsafe_code)]` |
| [`crates/layout`](crates/layout) | Árbol de cajas, BFC, IFC, CSS Grid, Flexbox y Container Queries. | `#![forbid(unsafe_code)]` |
| [`crates/display`](crates/display) | Contrato puro de DisplayList compartido por paint y raster. | `#![forbid(unsafe_code)]` |
| [`crates/paint`](crates/paint) | Construcción de DisplayList y orden de pintado CSS 2.2. | `#![forbid(unsafe_code)]` |
| [`crates/raster`](crates/raster) | Rasterizado 2D AA y codificación PNG determinista. | `#![forbid(unsafe_code)]` |
| [`crates/webview`](crates/webview) | API embebible sin ventana: load/frame/eventos/hit-test. | `#![forbid(unsafe_code)]` |
| [`crates/image`](crates/image) | Decodificadores y codificador PNG, JPEG, GIF y WebP deterministas. | `#![forbid(unsafe_code)]` |
| [`crates/fonts`](crates/fonts) | Shaping de texto, fuentes del sistema y WOFF2. | `#![forbid(unsafe_code)]` |
| [`crates/svg`](crates/svg) | Parser XML de SVG y rasterizador vectorial analítico scanline. | `#![forbid(unsafe_code)]` |
| [`crates/net`](crates/net) | URL WHATWG, HTTP/1.1, HTTP/2 multiplexado y TLS puro. | `#![forbid(unsafe_code)]` |
| [`crates/js`](crates/js) | Motor ECMAScript con Boa, bindings DOM y Web Workers. | `#![forbid(unsafe_code)]` |
| [`crates/render`](crates/render) | Orquestador del pipeline completo de renderizado. | `#![forbid(unsafe_code)]` |
| [`crates/browser`](crates/browser) | Aplicación de escritorio con pestañas, address bar y hotkeys. | `#![forbid(unsafe_code)]` |
| [`crates/sandbox`](crates/sandbox) | Aislamiento del renderer (Landlock), hoja del DAG. | `#![forbid(unsafe_code)]` |
| [`crates/bench`](crates/bench) | Benchmarks reproducibles del pipeline. | `#![forbid(unsafe_code)]` |
| [`crates/test_harness`](crates/test_harness) | Runner de conformidad frente a WPT. | `#![forbid(unsafe_code)]` |

</details>

## Qué hay dentro

<details>
<summary><strong>HTML, CSS, red, JavaScript, render y shell</strong></summary>

- **HTML5 100 %**: tokenizador (7.050/7.050), árbol DOM (3.904/3.904) y serializador (230/230) verificados contra `html5lib-tests`.
- **CSS**: CSS Syntax WPT (30/30), Selectors L4 con Bloom pruning, Cascade Layers (`@layer`) y Container Queries (`@container`).
- **Red**: HTTP/1.0/1.1 y HTTP/2 multiplexado, TLS 1.2/1.3 (`rustls` + `webpki-roots`), caché HTTP (RFC 9111), cookies (RFC 6265), CORS, Range y proxies HTTP/HTTPS/SOCKS5. PAC/WPAD es opt-in (`feature = "pac"`).
- **JavaScript**: Boa 0.22, bindings de DOM, eventos, temporizadores y Web Workers cooperativos.
- **Render**: arena DOM con `NodeId` generacional, rasterizado CPU con AA, codificador PNG propio, pipeline determinista y bajo consumo.
- **Shell**: ventana nativa X11/Wayland (`winit`), pestañas, zoom, historial y modo screenshot headless.

</details>

## Documentación

**Empezar**
- [`docs/GETTING-STARTED.md`](docs/GETTING-STARTED.md) — instalación, compilación y primeros pasos.
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — arquitectura, modelo de memoria del DOM y política de dependencias.
- [`docs/SHOWCASE.md`](docs/SHOWCASE.md) — galería de capturas y fixtures visuales.

**Estado y rendimiento**
- [`PROGRESS.md`](PROGRESS.md) — estado vivo, hitos y evidencia.
- [`docs/AGENT-INDEX.md`](docs/AGENT-INDEX.md) — índice operativo M0–M12 y planes.
- [`docs/PERFORMANCE.md`](docs/PERFORMANCE.md) — metodología de benchmarks.
- [`docs/FUZZING.md`](docs/FUZZING.md) — fuzzing continuo y triaje.

**Comunidad**
- [`CONTRIBUTING.md`](CONTRIBUTING.md) — convenciones, DCO, TDD y gates.
- [`docs/AI-QUICKSTART.md`](docs/AI-QUICKSTART.md) — arranque para agentes de IA.
- [`SECURITY.md`](SECURITY.md) — modelo de seguridad y reporte de vulnerabilidades.
- [`CHANGELOG.md`](CHANGELOG.md) — historial de versiones.

## Marca y mascota

La mascota oficial de Megi es un dragón curioso y valiente. La ficha de marca, los archivos y las variantes están en [`docs/branding/README.md`](docs/branding/README.md).

## Contribuir

Megi es pre-alpha y el trabajo se organiza en **work packages (WPs)** atómicos y verificables:

- [`docs/work-packages/BOARD.md`](docs/work-packages/BOARD.md) — cola priorizada por impacto × frecuencia.
- [`docs/work-packages/SCHEMA.md`](docs/work-packages/SCHEMA.md) — campos, criterio de aceptación y comando de verificación.
- [`docs/AGENT-INDEX.md`](docs/AGENT-INDEX.md) — hitos, planes y orden de lectura.

Para elegir trabajo: `python3 tools/wp_plan.py --board --profile light` (o `heavy`). Si la cola está vacía, `python3 tools/wp_generate.py --all` la rellena desde los artefactos. Los agentes preparan PRs, nunca fusionan.

## Seguridad

Para reportar vulnerabilidades, **no abras un issue público**. Usa un aviso de seguridad privado en GitHub o consulta [`SECURITY.md`](SECURITY.md):

- [Abrir aviso privado](https://github.com/juanpimg/Megi/security/advisories/new)
- Política, severidad (CVSS 3.1) y plazos de divulgación en [`SECURITY.md`](SECURITY.md).

## Licencia

Megi se distribuye bajo doble licencia, a tu elección:

- **MIT** — [`LICENSE-MIT`](LICENSE-MIT)
- **Apache 2.0** — [`LICENSE-APACHE`](LICENSE-APACHE)

*(La fuente DejaVu Sans incluida en los recursos de pruebas conserva su propia licencia en `crates/fonts/tests/fixtures/LICENSE-DejaVu.txt`).*
