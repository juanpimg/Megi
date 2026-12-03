//! Minimal A/B benchmark: same hot script under Boa and the native engine.
//!
//! Run with `cargo run --release -p megi-js --example engine_ab`.

use std::time::Instant;

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn hot_script(rounds: usize) -> String {
    format!(
        r#"var acc = 0;
           for (var r = 0; r < {rounds}; r++) {{
               acc = acc + r * 2;
           }}
           acc"#
    )
}

fn main() {
    let rounds = 20_000;
    let iterations = 50;
    let script = hot_script(rounds);

    let mut boa = megi_js::JsRuntime::new().expect("Boa runtime");
    let boa_result = boa.eval(&script, "engine_ab_boa.js").expect("Boa eval");
    let mut boa_samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        let _ = boa.eval(&script, "engine_ab_boa.js").expect("Boa eval");
        boa_samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }

    let mut native = megi_js_native::Interpreter::new(megi_js_native::Budget::default());
    let native_result = native
        .eval(&script, "engine_ab_native.js")
        .expect("native eval");
    let program = megi_js_native::parse_program(&script).expect("native parse");
    let mut native_samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        let _ = native.eval_ast(&program).expect("native eval_ast");
        native_samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }

    let bytecode = megi_js_native::compile_number_program(&script).expect("bytecode compile");
    let bytecode_result = megi_js_native::run_number_program(&bytecode);
    let mut bytecode_samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        let _ = megi_js_native::run_number_program(&bytecode);
        bytecode_samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }

    let boa_ms = median(boa_samples);
    let native_ms = median(native_samples);
    let bytecode_ms = median(bytecode_samples);
    println!("boa_result={boa_result}");
    println!("native_result={}", native_result.to_js_string());
    println!("bytecode_result={bytecode_result}");
    println!("boa_p50_ms={boa_ms:.3}");
    println!("native_p50_ms={native_ms:.3}");
    println!("bytecode_p50_ms={bytecode_ms:.3}");
    println!("native_speedup={:.2}x", boa_ms / native_ms);
    println!("bytecode_speedup={:.2}x", boa_ms / bytecode_ms);
}
