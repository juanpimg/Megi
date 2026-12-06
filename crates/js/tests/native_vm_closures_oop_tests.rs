//! Tests for lexical closures, constructors (`new`), prototypes, `instanceof`, `in`, and `delete`
//! in Megi's native safe-Rust JS VM (`megi_js::vm`). Works with `--no-default-features`.

use megi_js::vm::{Value, Vm};

#[test]
fn closures_capture_and_mutate_outer_variables() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function makeCounter(start) {
                let count = start;
                return function() {
                    count += 1;
                    return count;
                };
            }
            let a = makeCounter(10);
            let b = makeCounter(100);
            a() + a() * 10 + b();
            "#,
        )
        .expect("counters");
    // a() => 11, a() => 12, b() => 101 => 11 + 120 + 101 = 232
    assert_eq!(res, Value::Int(232));
}

#[test]
fn nested_multi_level_closures_with_lazy_parsing() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function unused(x) { return () => x * 2; }
            const add3 = a => b => c => a + b + c;
            add3(10)(20)(12);
            "#,
        )
        .expect("nested");
    assert_eq!(res, Value::Int(42));
    assert!(
        vm.stats.lazy_functions_skipped >= 1,
        "unused outer function should remain skipped: {:?}",
        vm.stats
    );
}

#[test]
fn closures_work_inside_array_map_and_promise_then() {
    let mut vm = Vm::new();
    let mapped = vm
        .eval(
            r#"
            function scale(factor) {
                let xs = [1, 2, 3];
                return xs.map(x => x * factor).join(",");
            }
            scale(4);
            "#,
        )
        .expect("map closure");
    assert_eq!(mapped.format(&vm.heap), "4,8,12");

    let promised = vm
        .eval(
            r#"
            let out = 0;
            function attach(bias) {
                Promise.resolve(10).then(v => { out = v + bias; });
            }
            attach(32);
            "#,
        )
        .expect("promise setup");
    let _ = promised;
    vm.run_timers();
    assert_eq!(vm.eval("out").expect("out"), Value::Int(42));
}

#[test]
fn closures_survive_arena_gc_and_reclaim_when_dead() {
    let mut vm = Vm::new();
    vm.eval(
        r#"
        function holder(val) {
            let obj = { v: val };
            return () => obj.v;
        }
        let live = holder(77);
        let temp = holder(99);
        temp = null;
        for (let i = 0; i < 30; i++) {
            let dead = { n: i };
        }
        "#,
    )
    .expect("setup");

    let reclaimed = vm.collect_garbage();
    assert!(reclaimed >= 30, "expected >= 30 reclaimed, got {reclaimed}");
    assert_eq!(vm.eval("live()").expect("live survives GC"), Value::Int(77));
}

#[test]
fn new_constructor_prototypes_and_instanceof() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function Point(x, y) {
                this.x = x;
                this.y = y;
            }
            Point.prototype.sum = function() {
                return this.x + this.y;
            };
            function Other() {}
            let p = new Point(3, 4);
            let ok = p.sum() === 7 && (p instanceof Point) && !(p instanceof Other);

            function Override() {
                this.ignored = 1;
                return { custom: 99 };
            }
            let o = new Override();
            ok && o.custom === 99 && o.ignored === undefined;
            "#,
        )
        .expect("oop");
    assert_eq!(res, Value::Bool(true));
}

#[test]
fn in_and_delete_operators() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let obj = { a: 1, b: 2 };
            let before = ("a" in obj) && !("z" in obj);
            let deleted = delete obj.a;
            let after = !("a" in obj) && ("b" in obj);
            let arr = [10, 20, 30];
            delete arr[1];
            before && deleted && after && arr[1] === undefined && arr.length === 3;
            "#,
        )
        .expect("in and delete");
    assert_eq!(res, Value::Bool(true));
}
