//! Tests for do-while, switch, for-in, for-of, Function.prototype.{call,apply,bind},
//! and Object.{create,getPrototypeOf,setPrototypeOf} in `megi_js::vm`.

use megi_js::vm::{Value, Vm};

#[test]
fn do_while_runs_at_least_once_and_respects_break_continue() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let once = 0;
            do { once = 7; } while (false);

            let i = 0;
            let sum = 0;
            do {
                i++;
                if (i === 2) continue;
                if (i === 5) break;
                sum += i;
            } while (i < 10);
            once * 100 + sum;
            "#,
        )
        .expect("do-while");
    // sum = 1 + 3 + 4 = 8; 700 + 8 = 708
    assert_eq!(res, Value::Int(708));
}

#[test]
fn switch_case_default_fallthrough_and_continue_in_enclosing_loop() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let out = 0;
            for (let i = 0; i < 4; i++) {
                switch (i) {
                    case 0:
                        out += 1;
                    case 1:
                        out += 10;
                        break;
                    case 2:
                        continue;
                    default:
                        out += 100;
                }
                out += 1000;
            }
            out;
            "#,
        )
        .expect("switch");
    // i=0 falls through 0->1 (+1+10+1000=1011), i=1 (+10+1000=1010), i=2 skips, i=3 (+100+1000=1100) => 3121
    assert_eq!(res, Value::Int(3121));
}

#[test]
fn for_in_enumerates_own_and_inherited_keys() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let base = { z: 9 };
            let obj = Object.create(base);
            obj.a = 1;
            obj.b = 2;
            let keys = [];
            for (let k in obj) {
                keys.push(k);
            }
            keys.join(",");
            "#,
        )
        .expect("for-in");
    assert_eq!(res.format(&vm.heap), "a,b,z");
}

#[test]
fn for_of_iterates_arrays_and_strings() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let sum = 0;
            for (let x of [10, 20, 30]) {
                sum += x;
            }
            let word = "";
            for (let ch of "abc") {
                word += ch + "-";
            }
            word + sum;
            "#,
        )
        .expect("for-of");
    assert_eq!(res.format(&vm.heap), "a-b-c-60");
}

#[test]
fn function_call_apply_and_bind_preserve_this_and_partial_args() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function combine(a, b, c) {
                return this.base + a + b + c;
            }
            let obj = { base: 100 };
            let r1 = combine.call(obj, 1, 2, 3);
            let r2 = combine.apply(obj, [4, 5, 6]);
            let bound = combine.bind(obj, 10);
            let r3 = bound(20, 30);
            r1 + r2 + r3;
            "#,
        )
        .expect("call/apply/bind");
    // r1 = 106, r2 = 115, r3 = 160 => 381
    assert_eq!(res, Value::Int(381));
}

#[test]
fn object_create_get_and_set_prototype_of() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let proto = { greet: function() { return "hi:" + this.name; } };
            let child = Object.create(proto);
            child.name = "megi";
            let same = Object.getPrototypeOf(child) === proto;
            let alt = { extra: 42 };
            Object.setPrototypeOf(child, alt);
            same && child.extra === 42 && Object.getPrototypeOf(child) === alt;
            "#,
        )
        .expect("Object proto");
    assert_eq!(res, Value::Bool(true));
}
