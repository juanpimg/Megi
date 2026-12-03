# Spec: Abandono de Boa y motor JavaScript propio (`megi-js`)

**Fecha:** 2026-12-03  
**Estado:** Aprobado — listo para ejecución inmediata  
**Ámbito:** `crates/js`, `Cargo.toml` (workspace)

---

## 1. Decisión

Megi **abandona `boa_engine`** como runtime JavaScript y migra a una **implementación propia 100 % Rust desde cero** dentro de `crates/js`.

Ninguna nueva funcionalidad de rendimiento o arquitectura debe acoplarse a internos de Boa; todo el trabajo en `crates/js` se orienta a aislar Boa primero y sustituirlo progresivamente hasta eliminarlo de `Cargo.toml`.

---

## 2. Motivación (datos medidos en `--release`, commit `5dee9d66`)

En el benchmark en vivo de YouTube Watch (`https://www.youtube.com/watch?v=jNQXAC9IVRw --profile performance --cookies`):

| Métrica | Valor medido | Observación |
| :--- | ---: | :--- |
| `total` | `41.89 s` | Dominado por JS |
| `scripting` | **`32.87 s` (78.5 %)** | `kevlar_base_module` (`10.97 MB`) = `23.12 s`; `player_ias/base.js` (`3.12 MB`) = `4.93 s` |
| `event_loop` | `5.85 s` | `1,957` spins |
| `styles` | `808.8 ms` | `styles_pre_script: 232.0 ms` |
| `layout + paint + raster` | **`5.08 ms`** | Motor propio ya es ~6,000x más rápido que el scripting |
| `peak_rss` | `1,352 MiB` | Fuerte presión de heap/AST/objetos en Boa |

Boa carece de *lazy parsing* real para bundles gigantes y su modelo de ejecución/GC en heap impide controlar la memoria y la latencia fría en SPAs modernas.

---

## 3. Restricciones obligatorias (`AGENTS.md`)

1. **`#![forbid(unsafe_code)]`**: cero `unsafe` en `crates/js`. El motor propio será una **VM de bytecode** en Rust seguro (no JIT con `mmap` ejecutable ni *NaN-boxing* con punteros crudos).
2. **Cero `Rc<`, `Rc<RefCell<`, `Weak<` en código nuevo**: objetos JS, scopes, shapes/hidden classes y heap gestionados mediante **arenas indexadas** (`u32` / `Handle`) y GC propio.
3. **DAG intacto**: `js` NUNCA importa `net`, `layout`, `paint` ni `render`; sigue comunicándose mediante providers/traits.
4. **Tamaño de archivos**: `.rs` nuevos ≤ 400 líneas (tope duro 500 líneas).
5. **TDD**: cada pieza (lexer, parser, bytecode, VM, builtins, DOM bridge) entra con tests observables.

---

## 4. Arquitectura objetivo del motor propio

1. **Lexer + Parser con *Lazy Parsing***:
   - Parseo rápido de nivel superior; los cuerpos de funciones no invocadas durante la carga inicial se validan sintácticamente de forma ligera y se compilan a bytecode **solo bajo demanda** al ejecutarse.
2. **VM de bytecode por registros**:
   - Instrucciones compactas sobre registros virtuales + **Inline Caching (IC)** por *hidden class / shape* para acceso a propiedades y llamadas a métodos.
3. **GC en arenas**:
   - Heap por arenas con recolección *mark-and-sweep* / generacional sin `Rc`/`RefCell`, reduciendo drásticamente el RSS frente a Boa.
4. **Builtins ES + Bridge DOM/Web**:
   - Builtins estándar (`Object`, `Array`, `Function`, `String`, `Number`, `Boolean`, `Promise` + cola de microtasks, `Map`, `Set`, `RegExp`, `TypedArray`/`ArrayBuffer`, `JSON`, `Math`, `Date`, `Error`).
   - Bridge directo contra las arenas de `megi-html` / host providers sin round-trips innecesarios.
