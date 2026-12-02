# AGENTS.md — Reglas de arquitectura de Megi

Eres un agente que trabaja en un motor web 100 % Rust, desde cero, con
vocación de ser embebible. **Este archivo es la ÚNICA fuente de reglas para
agentes**: si otra guía lo contradice, manda este archivo. Reglas obligatorias.
Si no puedes cumplirlas, para y pregunta. Mantén este archivo por debajo de 200 líneas.

## 0. Estrategia vigente

La estrategia vigente es la hoja de ruta aprobada (PR #2290, mergeado) hacia un
navegador 100 % utilizable en producción. **Lee antes de trabajar**:
`docs/superpowers/specs/2026-11-24-megi-ambition-design.md` (spec v2) y
`docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md` (master plan).
El índice operativo es `docs/AGENT-INDEX.md`.

- La barra de producción es la del **spec §2** (WPT con allowlist = 0, 100/100
  sitios, estabilidad, seguridad, distribución, etc.); ningún plan puede
  rebajarla. Los números publicados son **conseguidos**, nunca planeados.
- Los hitos **M0–M12** son **dependencias lógicas, sin fechas**. Un hito se
  cierra cuando su barra de aceptación está verde; otro puede empezar antes
  solo si no comparte archivos y su barra no depende del anterior.
- El trabajo se organiza en **work packages (WPs)**: esquema en
  `docs/work-packages/SCHEMA.md`, cola en `docs/work-packages/BOARD.md`
  (máx. 10 `in_progress`; se regenera sola; cada WP cerrado mueve una métrica).
- Los planes ejecutables están en `docs/superpowers/plans/`; el master plan
  hace de índice (sección «Mapa de planes»).
- **NINGUNA afirmación de la versión anterior es válida**: Q1–Q4,
  «anti-objetivos», «12 meses», topes como 25.000 subtests. Las carreras antes
  diferidas son hitos con condición de entrada (M5–M12), no renuncias.
- **Si un plan y el código discrepian, los planes/aprobación del dueño mandan
  sobre docs históricos; si el código y un doc histórico discrepian, el código
  manda.** Ante un plan vigente se actualiza el código; ante un doc histórico,
  el código + sus tests son la verdad y se abre issue para el doc.

## 1. Orientación antes de tocar nada
1. Lee la sección 0, `README.md`, `docs/ARCHITECTURE.md` (DAG y §3.1) y este archivo.
2. `git status --short`; NO pises cambios ajenos sin commitear. Trabaja en worktree.
3. Verifica el código, no solo la documentación: `docs/GAPS.md` y `docs/ROADMAP.md`
   son resúmenes; la verdad es el código y sus tests. Abre issue si están desactualizados.
4. No edites artefactos generados: `PROGRESS.md`, `docs/status/*`,
   `docs/audit/FINDINGS.md`, `docs/work-packages/BOARD.md` (regenerado por el motor).

## 2. Vetos absolutos
- `#![forbid(unsafe_code)]` en los 17 crates de biblioteca (18 en el workspace; `megi-bench` es binario). Cero `unsafe`.
- Cero `Rc<`, `Rc<RefCell<`, `Weak<` en código nuevo. Usa `NodeId` + arena,
  `Arc<T>` solo para payload inmutable `Send + Sync`, o `mpsc` para mutación.
  Excepción documentada: el `ContextHost` (`Rc<RefCell<Host>>`) guardado en el
  `HostDefined` de Boa es el único dueño del estado JS; no es estado TLS ni global.
- Cero lifetimes propios ('a) en tipos públicos que crucen crates. Préstamos
  cortos dentro de un módulo están bien.
- Cero dependencias que implementen parseo HTML/CSS, layout o pintado
  (html5ever, cssparser, selectores, stylo, taffy, blitz…). Consulta §3.1.
  Excepción temporal: `megi-rune` usa `rune` (UI framework con taffy + wgpu)
  como shell por defecto hasta que exista `megi-ui` (plan 2026-12-01-ui-framework).
  La excepción está documentada en `docs/architecture-deps.toml` y en `deny.toml`;
  la migración a UI nativa es un hito pendiente (M9).
- Cero dependencias circulares entre crates. Un edge nuevo requiere PR de
  arquitectura + actualización del DAG.

## 3. DAG: quién puede importar a quién
    core → html, css, net, js, image, fonts
    css + fonts → layout → paint → raster → render → webview → browser; browser → sandbox (hoja), ui (ver docs/architecture-deps.toml), rune (shell temporal)
    image + fonts → svg → render
    display (core + fonts) es el contrato de paint y raster.
    ui (core + css + display + fonts + layout + paint) es el framework de UI del shell (crates/ui, aún no creado).
    rune (core → webview → rune) es el shell por defecto temporal; excepción documentada al veto de §2.
Prohibiciones clave:
- `net` NUNCA importa `js` (PAC usa el trait `PacEvaluator`).
- `js` NUNCA importa `net`, `layout`, `paint` ni `render` (usa providers).
- `layout` NUNCA importa `paint`, `display` ni `render`.
- `paint` NUNCA importa `render`, `webview` ni UI; `raster` es su dependencia de
  rasterización de bajo nivel (spec §2.3: `paint` extrae su rasterizador) y NUNCA importa `layout`.
- `webview` NUNCA importa winit/softbuffer/UI; `browser` importa `webview`, `sandbox`
  y `ui` (UI del shell construida sobre el motor propio, no sobre un framework externo).
- `ui` NUNCA importa `render`, `webview`, `js`, `net` ni `browser` (es consumido
  por `browser`; reutiliza layout/paint/display del motor).
- `test_harness`/`bench` son herramientas: nadie del motor depende de ellos.

## 4. Tamaño y forma de archivos
- Archivo `.rs` nuevo: **≤ 400 líneas** (objetivo) / **500 líneas** (tope duro).
- Modificar un archivo > 500 líneas: divide primero la sección que tocas en un
  submódulo, salvo excepción documentada con
  `// ARCH-EXCEPTION(#issue): motivo; plan de reducción en <issue>`.
- Crate: objetivo ≤ 12.000 líneas de `src/`; > 20.000 requiere plan de escisión.
- Un módulo público expone uno o pocos tipos relacionados; `lib.rs` solo
  re-exporta (sin `impl` de más de 20 líneas).
- Contratos entre crates: enums/structs owned, `Copy` cuando sea posible, sin
  `Rc`/`RefCell`/`&'a`. Traits se definen en el consumidor.

## 5. TDD — ley de hierro
1. Un test mínimo que compruebe comportamiento observable (no un mock).
2. `cargo test -p <crate> <nombre>` y confirmar que FALLA por la razón esperada.
3. Implementar el arreglo más pequeño; refactorizar solo en verde.
4. Citar la norma: `// WHATWG HTML §13.2.6.4.7` / `// RFC 6455 §5.2`.
5. Cambios visuales: golden PNG byte-idéntico salvo decisión explícita con
   md5 antiguo y nuevo en el commit.

## 6. Verificación antes de reportar éxito (pega la salida)
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo check --workspace --all-targets
    cargo check --workspace --no-default-features
    cargo test --workspace
    cargo test -p megi-webview --no-default-features
    cargo run --release -p megi-test-harness -- --summary   # debe decir PASS
    python3 tools/check_arch.py                             # DAG + tamaños
    python3 tools/check_docs_links.py
    python3 tools/update_progress.py --check
    python3 tools/update_coverage.py --check
    python3 tools/audit_coverage.py --check --strict
Cero advertencias. Reporta cada comando con su código de salida. Nunca digas
"verde" sin salida pegada.

Si el disco impide ejecutar el harness de conformidad, no actualices
`[gate].verified_commit` a mano: `python3 tools/check_conformance_freshness.py`
informa (sin compilar) si el sello está obsoleto frente a cambios en
`crates/{html,css,render,test_harness}` o `tests/{html5lib-tests,wpt}`.
`update_coverage.py --check` seguirá fallando hasta que el gate se vuelva a medir.

## 7. Dependencias, métricas y entrega
- Diseño de specs vivas (WHATWG/W3C/RFC); prohíbido inventar algoritmos.
- Dependencias Python de herramientas (ninguna compila Rust): `python3-pil` para
  `tools/visual_parity*.py` y `python3-lxml` sólo para los subcomandos HTML de
  `tools/whatwg_spec.py` (`toc`, `section`, `errors`); `fetch` y `entities` y
  `--help` funcionan sin lxml. El caché de specs se valida por tamaño **y**
  SHA-256 (`<archivo>.sha256`).
- Nueva dependencia externa: solo transporte/cripto/ventana/tipografía de bajo
  nivel, previa lectura de `docs/ARCHITECTURE.md` §3.1 y aprobación.
- Si cambia el inventario de archivos: `tools/audit_coverage.py --generate` y
  marcar filas como covered SOLO tras leerlas. Ledger en 0 pendientes.
- Commits atómicos, Conventional Commits en inglés, DCO (`git commit -s`).
- Entrega: (a) qué cambió y por qué, (b) comandos + códigos de salida,
  (c) salida del gate, (d) limitaciones conocidas por nombre.

## 8. Auditoría arquitectónica con deslop-please
- Antes de reportar verde, ejecuta `deslop-please --allow .deslop-please.allow`
  (workspace completo, configuración por defecto). Cero hallazgos nuevos.
- `.deslop-please.allow` congela la deuda preexistente; **no** es una lista de
  problemas resueltos. Nunca lo uses para esconder código nuevo.
- Los hallazgos se corrigen desde los principios (módulos profundos,
  interfaces estrechas), no con movimientos mecánicos: `field-leak` ⇒
  métodos del tipo; `shallow-module` ⇒ contraer la interfaz; ciclos ⇒
  reordenar capas de abstracción. Detalle y procedimiento en
  [`docs/DESLOP-AUDIT.md`](docs/DESLOP-AUDIT.md).
- Si el arreglo cruza crates, requiere PR de arquitectura y actualización del
  DAG (§3); no lo agrupes con otros cambios.
- Con el disco justo, `python3 tools/check_no_compile_gates.py` ejecuta todos
  los gates puros Python (arquitectura, docs, ledger, paridad y tests), sin
  invocar `cargo`.

## 9. Skills obligatorias de Rust (todos los agentes)

El repo incluye la skill `rust-skills` (leonardomso, 268 reglas / 26 categorías) en
`.opencode/skills/rust-skills`, `.claude/skills/rust-skills`, `.agents/skills/rust-skills`
y `.dsh/skills/rust-skills`, para que **cualquier agente** (OpenCode, Claude Code,
Codex, Cursor, Copilot, DeepSeek Harness/dsh, Goose, …) la cargue antes de tocar
Rust.

- **Obligatorio**: antes de escribir o modificar código Rust (`.rs`, `Cargo.toml`),
  invoca la skill `rust-skills` y aplica las reglas relevantes (ownership, errores,
  unsafe, async, testing, estructura, linting). No se considera completo un cambio
  Rust sin haberla consultado.
- Las reglas son la referencia de estilo por encima de cualquier otra guía externa;
  si una regla contradice un patrón del repo, prevalece `AGENTS.md` y se abre issue.
- Cita la regla aplicada en el commit cuando sea pertinente (p. ej. `own-borrow-over-clone`).
- No edites ni borres los directorios de la skill; actualízalos con `git submodule`/clone
  solo en un PR dedicado.

## 10. Build rápido local (nextest + lld)

- `cargo test-fast` (= `cargo nextest run`, perfil
  `.config/nextest.toml`) es el runner rápido para el loop local: tests en
  paralelo, sin doctests. El gate §6 sigue usando `cargo test --workspace`
  (doctests incluidos) y `cargo test --doc --workspace`.
- `.cargo/config.toml` enlaza con `ld.lld` (`-fuse-ld=lld`) en Linux x86_64.
  Si tu linker no tiene lld, borra ese bloque `[target...]` o exporta
  `RUSTFLAGS=""` para ese comando.
- No apiles sccache/kache/mbx sobre `huacnlee/cargo`: su caché compartida
  (`~/.cargo/targets`) ya cubre local + worktrees.
