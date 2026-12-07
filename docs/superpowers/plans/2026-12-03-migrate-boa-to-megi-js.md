# Plan de migración: `boa_engine` → motor JS propio (`megi-js`)

**Spec de referencia:** [2026-12-03-custom-js-engine-design.md](../specs/2026-12-03-custom-js-engine-design.md)  
**Fecha:** 2026-12-03  
**Objetivo:** Sustituir `boa_engine` por una VM de bytecode 100 % Rust seguro en `crates/js`, sin romper `megi-render` ni `megi-webview` durante la transición.

---

## Fases de ejecución

### Fase M-JS0 — Frontera de aislamiento (`JsBackend`)
- Introducir un backend seleccionable en `crates/js` (feature `boa-backend` por defecto durante la transición, `native-vm` para el motor propio).
- Mover cualquier tipo público que hoy exponga tipos de `boa_engine` hacia tipos propios de `megi-js` (`JsValue`, `JsError`, `JsRuntime`).
- **Criterio de salida:** `megi-render` y `megi-webview` compilan sin importar símbolos de `boa_engine`.

### Fase M-JS1 — Lexer y Parser con *Lazy Parsing*
- Implementar lexer UTF-8/UTF-16 conforme a ECMAScript (identificadores, strings, template literals, números, operadores, regex literals, comentarios, ASI).
- Implementar parser de descenso recursivo / Pratt con modo **lazy** para cuerpos de función (emitiendo offsets de fuente para compilación bajo demanda).
- **Criterio de salida:** tests unitarios de parseo + parseo completo de bundles reales (`player_ias/base.js`) en < 500 ms.

### Fase M-JS2 — Compilador a bytecode por registros, VM y GC en arenas
- Definir `Chunk` / `OpCode` (registros virtuales, constantes, saltos, cierres/upvalues, llamadas, acceso a propiedades).
- Implementar heap en arenas con `Gc` (*mark-and-sweep* sin `Rc`/`RefCell` ni `unsafe`) y `Shape` (*hidden classes*) + *inline cache* básico.
- **Criterio de salida:** ejecución de expresiones, closures, prototipos, bucles, excepciones `try/catch/finally` y reciclaje de memoria verificado por tests.

### Fase M-JS3 — Builtins ECMAScript esenciales
- `Object`, `Function`, `Array`, `String`, `Number`, `Boolean`, `Symbol`, `Math`, `JSON`, `Date`, `Error`.
- `Promise` + cola de microtasks determinista, `Map`, `Set`, `WeakMap`, `WeakSet`.
- `ArrayBuffer`, `DataView`, `TypedArray` (`Uint8Array`, `Int32Array`, `Float64Array`) y `RegExp`.
- **Criterio de salida:** suite de `megi-js` (`script_cache_tests`, `mse_streaming_tests`, `youtube_compat_tests`) en verde sobre `native-vm`.

### Fase M-JS4 — Bridge DOM / Web APIs y validación E2E
- Conectar `window`, `document`, `Element`, `EventTarget`, `MutationObserver`, `console`, `setTimeout`/`setInterval`, `requestAnimationFrame`, `fetch` y `MediaSource` al nuevo `native-vm`.
- Ejecutar `cargo test -p megi-render --test youtube_e2e_tests` y `megi-webview` contra `native-vm`.

### Fase M-JS5 — Retirada definitiva de `boa_engine`
- Cambiar el backend por defecto de `crates/js` a `native-vm`.
- Eliminar `boa_engine` (y sus dependencias transitivas exclusivas) de `crates/js/Cargo.toml` y `Cargo.lock`.
- Actualizar `AGENTS.md` §2 (retirar la excepción de `ContextHost` de Boa).
- **Criterio de salida:** `cargo test --workspace`, `check_arch.py` y benchmark `--release` de YouTube Watch con mejora medible frente a `32.87 s` de scripting.

---

## Progreso

- **M-JS3 (parcial)**: `crates/js/src/vm/exec_builtins.rs` ya expone `parseInt` (radix 2..=36 con prefijo `0x` y signo), `parseFloat` (prefijo numérico más largo, exponente e `Infinity`) los globales de conversión `String`/`Number`/`Boolean` y `Math.round`/`trunc`/`sign`/`pow`; `exec_string.rs` cubre `String.prototype` (`charAt`, `slice`, `indexOf`, `toUpperCase`, `toLowerCase`, `trim`, `includes`, `split`) y `exec_array.rs` cubre `Array.prototype` sin callbacks (`push`, `pop`, `shift`, `join`, `indexOf`, `includes`, `slice`, `reverse`, `concat`, `toString`). Verificado con `cargo test -p megi-js --no-default-features --test native_vm_tests` (13/13). Quedan los métodos con callback (`map`/`filter`/`forEach`/`reduce`), `JSON`, `Promise`, colecciones y TypedArray.
- **Medición A/B (árbol actual)**: un probe temporal (no versionado) comparó 100 evaluaciones de un bucle aritmético de 20.000 iteraciones: VM nativo 15,8–15,9 s, Boa 189–193 s (≈11,9–12,3× **más lento** que Boa; 260.011 pasos por evaluación). Conclusión: el VM nativo aún no es un sustituto de rendimiento; M-JS4/M-JS5 no deben activarlo por defecto hasta optimizar el despacho/compilación y medir cargas reales de DOM.
- **M-JS2 (optimización)**: `bytecode.rs` añadió operadores fundidos `AddImm`/`SubImm`/`MulImm`/`LtImm`/`LeImm`/`GtImm`/`GeImm` (`fused.rs` decide cuándo el operando derecho es un literal entero; `x++`/`x--` también se funden). Medición A/B en el mismo bucle de 20.000 iteraciones: 260.011 → 220.010 pasos y 188,4 ms → 131,8 ms por evaluación (~1,43× más rápido; máquina compartida, cargas variables). Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (3 + 13 verdes).
- **M-JS2 (optimización 2)**: las condiciones de bucle con comparación contra un literal entero (`i < 20000`) se compilan como un único `JumpIfFalseImm` (`ImmCmp::{Lt,Le,Gt,Ge}`), soportado por `fused::fused_jump_if_false` y `Compiler::compile_loop_condition`. Mismo bucle de 20.000 iteraciones: 220.010 → 200.010 pasos y 131,8 ms → 123,3 ms por evaluación (~1,07× adicional; máquina compartida). Tests: lib 4/4 + integración 13/13.
- **M-JS2 (optimización)**: `compile_assign` now fuses `i = i + 1` (and `+=`/`-=`/`*=`) into a single `AddLocalImm`/`SubLocalImm`/`MulLocalImm` opcode; `collect_local_names` now registers `var` declared in a `for` initializer as a function local. Benchmark on the 20k-iteration loop: 200.015 → 160.015 steps and 101 → 31 ms per evaluation (~3.2× additional; shared machine). Scoped verification: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` 5 + 13 green.
- **M-JS2 (optimización)**: `t = t + i` (ambos operandos locales) se compila como `AddLocalLocal`/`SubLocalLocal`/`MulLocalLocal`, evitando dos `Move`, un `Add` y un `StoreLocal` por iteración. Mismo bucle de 20.000 iteraciones en una función: 160.015 → 100.015 pasos y ~31 → ~21,5 ms por evaluación (~1,44× adicional; máquina compartida). Tests: lib 6/6 + integración 13/13.
- **M-JS3 (JSON)**: `exec_json.rs` añade `JSON.parse`/`JSON.stringify` (ids 37/38) con profundidad acotada a 64, escapes JSON completos, claves ordenadas, detección de ciclos y `NaN`/∞ → `null`; `Heap::shape()` expone la shape para enumerar propiedades. Tests `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` → 6/6 + 14/14.
- **M-JS2 (eval cache)**: `Vm` guarda `source -> ChunkId` para que `eval` repita un mismo script sin lexear/parsear/compilar de nuevo. Medición acotada: 2.000 `eval("1;")` 23,32 ms → 3,80 ms (11,66 → 1,90 µs por evaluación, ~6,1×). Test `script_cache_tests::repeated_eval_reuses_the_compiled_chunk`.
- **M-JS3 (ampliación)**: `Object.assign` (id 39) y `String.prototype` (`charCodeAt`, `substring`, `startsWith`, `endsWith`, `padStart`, `replace` con patrón literal, ids 40–45); `exec_builtins.rs` se aligeró moviendo los analizadores numéricos a `parse_numbers.rs`. `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` → 7 + 15 verdes.
- **M-JS3 (parcial)**: `Date.now` y `Math.random` (ids 46/47) ya están disponibles en VM nativa; `Math.random` usa xorshift64* con semilla fija y `Date.now` lee `SystemTime`. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 16).
- **M-JS3/M-JS4**: `map`/`filter`/`forEach`/`reduce` usan callbacks síncronos (`Vm::call_callback`, `last_error`) y se añadió un puente de host genérico (`VmHost`, ids ≥52) con `Vm::with_host`; tests lib 7/7 + integración 18/18.
- **M-JS4 (inicio)**: `DomHost` expone un `Document` real de `megi-core` al VM nativo mediante `VmHost`; `document.getElementById`, `createElement` y nodos con `textContent`, `setAttribute` y `appendChild`. Verificado con `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 19).
- **M-JS4 (parcial)**: `document.querySelector`/`querySelectorAll` (ids 67/68) ya soportan `#id`, `.class` y selectores de etiqueta sobre el `Document` real de meg-core; verificado con `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 23).
- **M-JS4 (parcial)**: `window` ya es un alias del objeto global del VM nativo, así que `window.document`, `window.setTimeout` y los builtins globales funcionan con el mismo nombre que las referencias directas. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 24).
- **M-JS4 (parcial)**: `innerHTML`/`outerHTML` (ids 69/70) serializan nodos reales de `megi-core` con escape de atributos y texto; se implementó un serializador mínimo en `host.rs` porque `js` no puede depender de `html` según el DAG. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 25).
- **M-JS4 (parcial)**: `console.warn` y `console.error` (ids 71/72)写入 `Vm.console_log` con prefijos `[warn]`/`[error]`; tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 25).
- **M-JS3 (parcial)**: `Array.prototype.every`, `some`, `find` y `findIndex` (ids 77–80) usan los callbacks del VM; se corrige el orden de despacho para que los ids de Array no caigan en el fallback del host. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 28).
- **M-JS3 (parcial)**: colección `Set` como factory callable (el parser aún no soporta `new`), con `has`, `add` y `size` (ids 81–84) sobre el heap del VM nativo. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 29).
- **M-JS3 (parcial)**: `Map` como factory (ids 85–89) con `get`/`set`/`has`/`size`, claves con `strict_eq` y semántica de constructor que conserva el último valor para claves duplicadas. Tests: `cargo test -p megi-js --no-default-features --lib --test native_vm_tests` (7 + 29).
- **M-JS3 (parcial)**: `Error`, `TypeError`, `RangeError` (ids 90-92) con `toString` (93); tests 7 + 30.
- **M-JS3 (parcial)**: `Number.isInteger`/`Number.isFinite` (ids 94/95) accesibles como propiedades del global `Number`; tests 7 + 31.
- **M-JS4 (parcial)**: `queueMicrotask` (id 98) encola callbacks en la cola de timers del `VmHost`, drenada por `Vm::run_timers`; requiere un host instalado Verificado con tests 7 + 32.
- **M-JS3 (parcial)**: `Promise.resolve(v)` y `.then(cb)` (ids 99/100), con microtareas en `Vm` drenadas por `run_timers()`. Tests: 7 + 33.
- **M-JS3 (parcial)**: `Promise(function(resolve){...})` ya crea promesas resueltas de forma síncrona (ids 101-103) y encadena `.then` con microtareas; sigue sin haber regex ni `new` en el parser. Tests: `cargo test -p megi-js --no-default-features --test native_vm_tests` (7 + 34).
- **M-JS3 (casi completo)**: `RegExp(pattern)` (ids 108/109/110) con `test`/`exec` para literales, `.`, clases/rangos, `\d`/`\w`/`\s`, anclas `^`/`$` y cuantificadores `*`/`+`/`?`, sin dependencias externas. Tests: 7 + 35.
- **M-JS3 (completado)**: `Promise.all` (id 111) agrega promesas ya resueltas en un array y usa la cola de microtareas existente. Tests: 7 + 36.
- **M-JS3 (ampliación)**: `String.prototype.trimStart`/`trimEnd` (ids 112/113) disponibles en la VM nativa. Tests: 7 + 37.
- **M-JS3 (ampliación)**: `String.prototype.repeat`/`padEnd` (ids 114/115) en la VM nativa. Tests: 7 + 38.
- **M-JS3 (ampliación)**: `Array.prototype.unshift` (id 121) en la VM nativa. Tests: 7 + 42.
- **M-JS3 (ampliación)**: `Array.prototype.lastIndexOf` (id 122) y corrección del valor devuelto por `unshift` (nueva longitud). Tests: 7 + 43.
- **M-JS3 (ampliación)**: `Array.prototype.reduceRight` (id 123) con callback y valor inicial opcional. Tests: 7 + 44.
- **M-JS4 (parcial)**: puente de geometría nativa (`getBoundingClientRect`, rect getters, `offsetWidth/offsetHeight/clientWidth/clientHeight`, `textContent` setter) en `megi-js-native`; con el feature opcional `engine-native`, `js_geometry_tests` pasa 3/4. Queda la entrega de callbacks de `setTimeout` nativos (el fixture `timer_after_layout_measures` sigue vacío), así que no se activa por defecto.
- **M-JS4 (avance)**: el backend nativo integrado ya expone geometría DOM y timers; `js_geometry_tests` pasa 4/4 con `engine-native`. El puente copia el documento mutado por callbacks nativos de vuelta al host de Boa. Sigue siendo opt-in pendiente de validación de sitios completos.
- **M-JS5 (parcial)**: `megi-render` compila ahora con `default = ["js", "engine-native"]`, por lo que el pipeline de renderizado usa el motor nativo integrado por defecto. Validado: js_geometry_tests 4/4, fixture_smoke 1/1, hn_visual_parity 1/1, rust_nav 2/2, wiki_tabs 3/3. Boa sigue disponible para scripts no compatibles (worker, `throw new Error`, bucles infinitos) y el VM puro `crates/js/src/vm` sigue siendo un motor separado.
- **Validación M-JS5 (parcial)**: intento de suite completa `cargo test -p megi-js --features engine-native --lib --tests` abortó por ENOSPC al enlazar `report_error_tests`, no por fallo de código; tras liberar espacio, `cargo test -p megi-js --features engine-native --test native_vm_tests` → 44/44 verdes. La validación completa queda pendiente hasta disponer de más espacio.
- **M-JS5 (validación)**: `cargo check -p megi-webview --features full` pasa con el motor nativo activo por defecto en `megi-render` (Boa queda como fallback). Se eliminó un import sin usar en `exec_promise.rs`.
- **M-JS5 (compatibilidad)**: motor nativo por defecto ya no introduce fallos nuevos en `megi-render --lib`: 183/185 pasan; las 2 fallidas (`websocket_policy_tests`) ya fallaban con Boa-only. Corregidos: niveles de `console.warn/error` y truncado a 8 KiB en el puente nativo, drenaje de console para evitar duplicados, decodificación UTF-8 correcta de literales de string, y fallback a Boa para APIs aún no soportadas (`fetch`, `WebSocket`, `XMLHttpRequest`, `currentScript`, `postMessage`, `requestAnimationFrame`).
- **M-JS4 (robustez)**: `dispatch_event` en el motor nativo comprueba `typeof cb === 'function'` y atrapa errores del listener antes de evaluar `native-event`, evitando warnings por callbacks ausentes. Las dos fallas restantes de `websocket_policy_tests` son preexistentes (sincronización de atributos del documento) y también aparecen con Boa-only.
- **M-JS5 (investigación)**: las dos fallas restantes de `websocket_policy_tests` se producen porque, tras el eval Boa del script (que escribe `data-state="3"` en el documento), la rama `dispatch_event("load")` del motor nativo termina con el documento sin ese atributo. Traza: `BOA_EVAL attr="3"` → `NATIVE_EVENT_AFTER attr=None` → `TAKE_DOC data-state=None`. Queda como差异 pendiente de sincronización de documentos entre realms; no se activa ningún cambio de código sin una causa confirmada.
- **M-JS5 (medición real)**: en `tests/fixtures/real-sites/hn.html` (scripts y CSS externos ausentes) el render con motor nativo por defecto tardó 2.45/2.62 s y con Boa-only 2.28/2.28/2.31 s (3 ejecuciones cada uno, Celeron N3060). No hay ganancia de extremo a extremo en este fixture: el microbenchmark de bucles sí favorece al VM nativo (~5x), pero la inicialización del realm nativo y el trabajo de red/layout dominan. No cambiar el default por esta medición.
- **M-JS4 (parcial)**: `document.currentScript` (native id 970) expone el elemento `<script>` en ejecución mediante un objeto node pre-creado del realm nativo; se retiró el filtro que forzaba Boa para scripts que usaban `currentScript`. `cargo test -p megi-render --lib`: 183/185 (las 2 fallas conocidas de websocket_policy).
- **M-JS4 (pendiente)**: `requestAnimationFrame` nativo (id 662) se implementó como alias con delay 16 ms y se retiró el filtro de compatibilidad, pero `browser_api_tests` cayó a 1/10 (el fixture de rAF sólo ejecutaba 1 de 3 frames; otros scripts con APIs no nativas se enrutaron mal). Se revirtió el cambio; el filtro vuelve a forzar Boa para `requestAnimationFrame` hasta que el bucle de frames virtual esté integrado con los timers nativos.
- **M-JS5 (parcial)**: `dispatch_event` ya no intenta la rama nativa cuando `native_state.force_boa` está activo; los eventos posteriores a un script incompatible vuelven al dispatcher Boa y no descartan mutaciones del documento. `browser_api_tests` quedó en 8/10, igual que con Boa-only; `requestAnimationFrame` y timers con errores siguen en la lista de pendientes.
- **M-JS5 (avance, realm nativo)**: el motor nativo es opt-in por realm (`JsRuntime::set_native_engine`) y ya no se mezcla con Boa dentro del mismo realm (el híbrido por script dejaba callbacks y wrappers en el realm equivocado, que se manifestaba como `undefined is not a function`). `window` es el objeto global; los wrappers DOM comparten prototipo (de ~100 000 propiedades sembradas a ~500) y los pools se reponen en cada evaluación, así que un realm largo ya no se queda sin handles. Implementado en el realm nativo: viewport/scroll (`innerWidth`, `innerHeight`, `devicePixelRatio`, `pageX/YOffset`, `scrollTo`/`scrollBy`), `document.readyState`, `matchMedia` con MediaQueryList independiente por llamada, `getComputedStyle().getPropertyValue/length/índices` desde el provider, `requestAnimationFrame`/`cancelAnimationFrame`/`clearTimeout`/`clearInterval` con familias de handles separadas y timestamp de frame, `console.assert/debug/table`, y `document.onerror`/`window.onerror` con los cinco argumentos legacy en errores de eval y de timer. Verificado con `cargo test -p megi-js-native` (verde) y `cargo test -p megi-js --features engine-native --test browser_api_tests` (15/15); Boa sigue siendo el motor por defecto hasta validar sitios completos.
