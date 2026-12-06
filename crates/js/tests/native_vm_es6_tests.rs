//! Tests for ES6 classes (`class`, `extends`, `super`, `static`), function own properties,
//! and template literals in `megi_js::vm`. Works with `--no-default-features`.

use megi_js::vm::{Value, Vm};

#[test]
fn template_literals_interpolate_expressions_and_escapes() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let name = "Megi";
            let ver = 2;
            let plain = `hello world`;
            let interp = `${ver * 10}px:${name}:line1\nline2`;
            let nested = `outer(${`inner-${ver + 1}`})`;
            plain + "|" + interp + "|" + nested;
            "#,
        )
        .expect("template literals");
    assert_eq!(
        res.format(&vm.heap),
        "hello world|20px:Megi:line1\nline2|outer(inner-3)"
    );
}

#[test]
fn es6_class_constructor_methods_and_static_methods() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            class Counter {
                constructor(start) {
                    this.value = start;
                }
                inc(step) {
                    this.value += step;
                    return this.value;
                }
                unusedMethod(x) {
                    return x * 999;
                }
                static zero() {
                    return new Counter(0);
                }
            }
            let c = Counter.zero();
            c.inc(5);
            c.inc(37);
            "#,
        )
        .expect("class");
    assert_eq!(res, Value::Int(42));
    assert!(
        vm.stats.lazy_functions_skipped >= 1,
        "unusedMethod should stay lazy: {:?}",
        vm.stats
    );
}

#[test]
fn es6_class_extends_super_constructor_and_super_method() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            class Animal {
                constructor(name) {
                    this.name = name;
                }
                speak() {
                    return this.name + " makes a sound";
                }
                static kingdom() {
                    return "Animalia";
                }
            }
            class Dog extends Animal {
                constructor(name, breed) {
                    super(name);
                    this.breed = breed;
                }
                speak() {
                    return super.speak() + " (" + this.breed + ")";
                }
            }
            let d = new Dog("Rex", "Lab");
            let msg = d.speak();
            let check = (d instanceof Dog) && (d instanceof Animal) && Dog.kingdom() === "Animalia";
            check + ":" + msg;
            "#,
        )
        .expect("extends");
    assert_eq!(res.format(&vm.heap), "true:Rex makes a sound (Lab)");
}

#[test]
fn es6_subclass_default_constructor_and_function_own_properties() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            class Base {
                constructor(x, y) {
                    this.sum = x + y;
                }
            }
            class Derived extends Base {}
            let obj = new Derived(15, 27);

            function fn() { return 1; }
            fn.tag = "helper";
            obj.sum + ":" + fn.tag;
            "#,
        )
        .expect("default super ctor + fn props");
    assert_eq!(res.format(&vm.heap), "42:helper");
}
