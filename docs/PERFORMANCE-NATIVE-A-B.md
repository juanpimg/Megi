# Native JS engine A/B benchmark

This file records measurable performance claims for the in-house JavaScript
engine. No speedup is claimed without a command and a number.

## Command

```sh
cargo run --release -p megi-js --example engine_ab
```

The example evaluates the same arithmetic loop with the default Boa engine and
with `megi_js_native::Interpreter`. It reports the median of 50 samples after a
warm-up evaluation, plus the speedup ratio `boa_p50_ms / native_p50_ms`.

## Measured result

Date: 2026-12-03 (Europe/Madrid).

```text
boa_result=399980000
native_result=399980000
boa_p50_ms=0.684
native_p50_ms=3.252
speedup=0.21x
```

The current native interpreter is therefore about 4.8x slower than Boa on this
microbenchmark. The target of 100x faster is not met and is not claimed.

## Completed optimizations

- The execution budget is charged per loop iteration and per function call,
  not per AST node.
- Environments use `Vec<(String, Value)>` instead of `HashMap<String, Value>`.
- Reused scripts can be parsed once and executed through `eval_ast`.

## Rejected experiment

An identifier-slot cache keyed by AST node address and environment was tried
and reverted: `native_p50_ms` rose from 3.232 ms to 3.805 ms because the cache
lookup cost more than the linear binding search it replaced.

## Bytecode prototype

`crates/js-native/src/bytecode.rs` lowers a number-only subset (declarations,
identifier loads/stores, `+ - *`, comparisons and `for`) to owned instructions
over `Vec<f64>` slots. It removes AST walking and string comparisons from the
hot loop.

With the straight-line loop `var acc = 0; for (var r = 0; r < 20000; r++) {
acc = acc + r * 2; } acc`, all engines returned `399980000`:

```text
boa_p50_ms=8.285
native_p50_ms=3.360
bytecode_p50_ms=0.566
native_speedup=2.47x
bytecode_speedup=14.63x
```

This is a prototype for a narrow subset, not the full engine: it does not yet
support strings, objects, calls, classes, promises or DOM bindings. The 100x
target remains unmet and unclaimed for the full engine.
