# Línea base de la auditoría (Fase A)

> Fecha: 2026-12-01 · Repo `/home/jp/Megi` · Branch `main` · HEAD `411fbba10ebdc8800158df2a6f351e92247c9fc4`.
> Solo gates ejecutados; no se modificó código.

## 1. Gates Python (compile-free)

| Gate | Comando | Resultado |
|---|---|---|
| check_arch.py | `python3 tools/check_arch.py` | PASS (exit 0) |
| check_no_compile_gates.py | `python3 tools/check_no_compile_gates.py` | PASS — 58/58 gates |
| audit_coverage.py --check --strict | `python3 tools/audit_coverage.py --check --strict` | PASS — 3776 files, 3180 covered, 0 pending, 0 drift, 0 unknown |

## 2. Gates Rust

| Gate | Comando | Resultado |
|---|---|---|
| cargo fmt --all -- --check | `cargo fmt --all -- --check` | **FAIL** — `crates/js/src/runtime/globals/features.rs:113` (rustfmt 1.99.1 reflow de tupla) |
| cargo check --workspace --all-targets | `cargo check --workspace --all-targets` | No ejecutado — cancelado tras 16 min sin salida (disco 5,5 G libres; sin target/ previo). Repetir en máquina con más espacio o por crate. |
| cargo clippy --workspace --all-targets -- -D warnings | — | No ejecutado (depende de check). |
| cargo nextest run --workspace | — | No ejecutado. |

## 3. Cobertura del ledger de auditoría previo

`docs/audit/coverage.tsv`: 3776 filas, 3180 covered, 0 pending, 526 492 líneas. Auditoría previa (2026-11-26) completada; este plan audita a nivel de "navegador completo".

## 4. Inventario mecánico

Ver `docs/audit/INVENTORY.md`. Resumen: 19 crates, 1 498 archivos `.rs`, 322 547 LOC, 4 397 tests (`#[test]`), 49 ocurrencias de la palabra `unsafe` (todas en macros forbid o literales CSP, sin bloques `unsafe` reales), 6 151 `unwrap`/`expect`, 225 `todo!`/`unimplemented!`/`panic!`.

## 5. Hallazgos mecánicos de la Fase A (sin lectura de código)

1. **6 crates superan 20 kLOC** (js 53 348, browser 45 594, render 36 305, css 35 348, net 35 047, layout 26 206) → incumplen el límite de crate ≤ 20 kLOC del plan §3.1. Requiere división o justificación documentada.
2. **1 archivo > 500 LOC**: `crates/js/src/runtime/globals/features.rs` (924) → debe dividirse antes de auditar.
3. **`cargo fmt` no está limpio** (1 archivo) → bloquea el gate de formato.
4. **`#![forbid(unsafe_code)]` presente en los 17 `lib.rs`**; cero bloques `unsafe` reales. Cumple el veto.
5. **Dependencias prohibidas (html5ever, cssparser, selectors, taffy) ausentes**; solo `boa_engine` (JS) permitido. Cumple.
6. **Rc/RefCell/Weak** presentes solo en excepciones documentadas (ContextHost/Boa, caches estáticas, IframeState). Verificar justificación en Fase B.

## 6. Próximo paso

Fase B — arquitectura y dependencias (DAG, vetos, tamaño de crates, comparativa con Ladybird).
