# Hallazgos de arquitectura (Fase B)

> Fecha: 2026-12-01 · HEAD `411fbba1` · `check_arch.py` → OK (25 legacy items, 0 violations).

## 1. DAG de crates

- 19 crates; edges declaradas en `docs/architecture-deps.toml`. `check_arch.py` pasa sin violaciones nuevas (25 legacy).
- `net -> js` y `render -> js`/`svg` son edges que el plan §5 marca como "justificar". `net` depende de `js` solo en tests PAC (dev-dep), pero `net/Cargo.toml` lista `js` como dep normal (para PAC opt-in). Verificar si es feature-gated.
- `megi-rune` (UI experimental) no aparece en el manifest de edges → **gap**: su DAG no está auditado por `check_arch`. Añadir a `architecture-deps.toml` o documentar como fuera de la barra.

## 2. Vetos absolutos

| Veto | Estado |
|---|---|
| `#![forbid(unsafe_code)]` en 17 lib.rs | ✅ todos presentes |
| Cero bloques `unsafe {}` / `unsafe fn` / `unsafe impl` | ✅ (solo macros forbid y literales CSP) |
| Cero deps prohibidas (html5ever, cssparser, selectors, taffy) | ✅ solo `boa_engine` (permitido) |
| Cero `Rc`/`RefCell`/`Weak` salvo excepción documentada | ⚠️ 24 legacy (ContextHost/Boa, caches estáticas, IframeState). Todas documentadas con `ARCH-EXCEPTION`. Aceptable pero debe revisarse en Fase D. |

## 3. Tamaño de archivos (regla ≤ 500 LOC)

- `check_arch` reporta 2 legacy oversized: `crates/js/src/runtime/globals/features.rs` (924, era 519) y `crates/layout/src/bidi.rs` (531+). Ambos superan el límite actual → **violación latente no detectada por el gate** porque están en baseline.
- Acción: dividir ambos antes de la auditoría línea por línea de C/D.

## 4. Tamaño de crates (regla ≤ 20 kLOC)

6 crates superan 20 kLOC: js (53 348), browser (45 594), render (36 305), css (35 348), net (35 047), layout (26 206). El plan §3.1 los exige ≤ 20 kLOC. **Hallazgo P2**: plan de división o justificación documentada requerida.

## 5. Comparativa con Ladybird (brecha estructural)

| Capacidad | Ladybird | Megi | Brecha |
|---|---|---|---|
| Procesos separados | Sí (UI/Hub/Renderer/Compositor/Network/Media/Audio/Video/ImageDecoder/DevTools/WebDriver) | Single-process + thread cancelable | Alta (M10/M11) |
| Site isolation por origen | Sí (proceso por sitio) | SiteKey policy, sin proceso separado | Alta |
| Compositor separado + async scroll | Sí | No (render directo a framebuffer) | Media (M9/M10) |
| Sandbox | Helpers por OS | Landlock solo Linux; macOS/Windows `Unsupported` | Alta |
| ImageDecoder sandboxed | Sí | En proceso | Media |

## 6. Conclusiones de la Fase B

- Arquitectura interna (DAG, vetos) está **verificada y limpia** en términos de gates.
- La brecha frente a Ladybird es **estructural** (single-process), no de código: documentada, no corregible en esta fase.
- Pendientes mecánicos: dividir 2 archivos >500 LOC, plan de división para 6 crates >20 kLOC, auditar `megi-rune` en el DAG.

## 7. Entregable

`docs/audit/ARCHITECTURE-FINDINGS.md` (este archivo). Siguiente: Fase C (core platform) y D (JS) en paralelo.
