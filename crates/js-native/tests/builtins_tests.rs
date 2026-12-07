use megi_js_native::{Budget, Interpreter};

fn eval(source: &str) -> String {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(source, "builtins")
        .expect("builtins test must evaluate")
        .to_js_string()
}

#[test]
fn json_stringify_handles_objects_and_arrays() {
    assert_eq!(
        eval("JSON.stringify({a:1,b:'x',c:[true,null,2]})"),
        "{\"a\":1,\"b\":\"x\",\"c\":[true,null,2]}"
    );
}

#[test]
fn json_parse_round_trips_a_flat_object() {
    assert_eq!(eval("JSON.parse('{\"ok\":true,\"n\":7}').n"), "7");
}

#[test]
fn object_keys_and_array_is_array_work() {
    assert_eq!(eval("Object.keys({x:1,y:2}).join(',')"), "x,y");
    assert_eq!(eval("Array.isArray([1]) && !Array.isArray({})"), "true");
}

#[test]
fn string_prototype_methods_work() {
    assert_eq!(eval("'AbC'.toLowerCase()"), "abc");
    assert_eq!(eval("'abc'.toUpperCase()"), "ABC");
    assert_eq!(eval("'abcdef'.slice(1,3)"), "bc");
    assert_eq!(eval("'a,b,c'.split(',').join('-')"), "a-b-c");
    assert_eq!(eval("'  hi  '.trim()"), "hi");
    assert_eq!(eval("'abc'.indexOf('b')"), "1");
    assert_eq!(eval("'abc'.charAt(1)"), "b");
    assert_eq!(
        eval("'abc'.includes('bc') && 'abc'.startsWith('a')"),
        "true"
    );
    assert_eq!(eval("'a-b'.replace('-', '+')"), "a+b");
}

#[test]
fn array_iteration_and_transformation_methods_work() {
    assert_eq!(
        eval("[1,2,3].map(function(n){return n*2}).join(',')"),
        "2,4,6"
    );
    assert_eq!(
        eval("[1,2,3].filter(function(n){return n>1}).join(',')"),
        "2,3"
    );
    assert_eq!(eval("[1,2,3].some(function(n){return n===2})"), "true");
    assert_eq!(eval("[1,2,3].reduce(function(a,b){return a+b},0)"), "6");
    assert_eq!(eval("[1,2].indexOf(2)"), "1");
}

#[test]
fn function_call_apply_and_bind_work() {
    assert_eq!(
        eval("function add(a,b){return a+b}; add.call(null,2,3)"),
        "5"
    );
    assert_eq!(
        eval("function add(a,b){return a+b}; add.apply(null,[2,3])"),
        "5"
    );
    assert_eq!(
        eval("function add(a,b){return a+b}; var f=add.bind(null,2); f(3)"),
        "5"
    );
}

#[test]
fn error_constructor_keeps_the_message() {
    assert_eq!(eval("new Error('boom').message"), "boom");
}

#[test]
fn typed_error_constructor_keeps_the_name() {
    assert_eq!(eval("new TypeError('bad').name"), "TypeError");
}

#[test]
fn object_helpers_work() {
    assert_eq!(
        eval("var o={}; Object.assign(o,{a:1}); Object.defineProperty(o,'b',{value:2}); o.a+o.b"),
        "3"
    );
    assert_eq!(eval("Object.keys({a:1,b:2}).length"), "2");
}

#[test]
fn native_constructors_expose_a_prototype_object() {
    // ECMA-262 §20: String/Array/Object/Number/etc. are constructors with an
    // own `prototype` object. WebIDL preludes install methods on them
    // (`Object.defineProperty(String.prototype, 'substr', ...)`).
    for expr in [
        "typeof String.prototype",
        "typeof Array.prototype",
        "typeof Object.prototype",
        "typeof Number.prototype",
    ] {
        assert_eq!(eval(expr), "object", "{expr}");
    }
}

#[test]
fn define_property_accepts_function_targets() {
    // ECMA-262 20.1.2.3: functions are objects; WebIDL preludes rename
    // generated constructors with Object.defineProperty(C, 'name', ...).
    let out = eval(
        "(function(){ function C(){}; Object.defineProperty(C,'name',{value:'Renamed'}); return C.name; })()",
    );
    assert_eq!(out, "Renamed");
}

#[test]
fn regexp_literals_use_the_backtracking_matcher() {
    // ECMA-262 §22.2.6.8: `test` runs the pattern against the input.
    assert_eq!(eval("/^a+$/.test('aaa')"), "true");
    assert_eq!(eval("/^(cat|dog)+$/.test('catdogcat')"), "true");
    assert_eq!(
        eval("/^[a-z0-9._%+-]+@[a-z0-9.-]+$/.test('user.name@example.test')"),
        "true"
    );
    assert_eq!(eval("/^([A-Za-z][A-Za-z0-9+.-]*:)/.test('https:')"), "true");
    assert_eq!(eval("/x/.test('abc')"), "false");
    assert_eq!(eval("/abc/i.test('xAbCx')"), "true");
}
