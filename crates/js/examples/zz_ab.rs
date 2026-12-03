use megi_js::{vm::Vm, JsRuntime};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let script = "function f(){var t=0; for(var i=0;i<20000;i=i+1){t=t+i;} return t;} f();";
    let mut vm = Vm::new();
    vm.budget.max_steps = 50_000_000;
    assert_eq!(vm.eval(script).expect("native").format(&vm.heap), "199990000");
    let t = Instant::now();
    for _ in 0..20 {
        black_box(vm.eval(script).expect("native"));
    }
    let native = t.elapsed();
    let mut boa = JsRuntime::new().expect("boa runtime");
    boa.eval(script, "bench").expect("boa eval");
    let t = Instant::now();
    for _ in 0..20 {
        black_box(boa.eval(script, "bench").expect("boa eval"));
    }
    let boa_time = t.elapsed();
    println!("native {:?} boa {:?} speedup {:.2}x", native / 20, boa_time / 20, boa_time.as_secs_f64() / native.as_secs_f64());
}
