//! F2 built-in basics: object/array/string/number/math prototypes.
//!
//! Each assertion cites the ECMA-262 clause implemented by the method.

use megi_js_native::{Budget, Interpreter};

fn eval(source: &str) -> String {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(source, "prototype-builtins")
        .unwrap_or_else(|error| panic!("{source} must evaluate: {error:?}"))
        .to_js_string()
}

#[test]
fn object_prototype_has_own_property() {
    // ECMA-262 §20.1.3.2: HasOwnProperty(O, P) over an ordinary object.
    assert_eq!(
        eval("Object.prototype.hasOwnProperty.call({a:1}, 'a')"),
        "true"
    );
    assert_eq!(
        eval("Object.prototype.hasOwnProperty.call({a:1}, 'b')"),
        "false"
    );
    // Array indices and `length` are own properties of an array object.
    assert_eq!(
        eval("Object.prototype.hasOwnProperty.call([7,8], 1)"),
        "true"
    );
    assert_eq!(
        eval("Object.prototype.hasOwnProperty.call([7,8], 'length')"),
        "true"
    );
    // Inherited properties are not own properties.
    assert_eq!(
        eval("var p={a:1}; var o=Object.create(p); Object.prototype.hasOwnProperty.call(o, 'a')"),
        "false"
    );
}

#[test]
fn object_prototype_to_string_uses_the_builtin_tag() {
    // ECMA-262 §20.1.3.6: Object.prototype.toString.
    for (expression, expected) in [
        ("Object.prototype.toString.call([])", "[object Array]"),
        ("Object.prototype.toString.call({})", "[object Object]"),
        ("Object.prototype.toString.call('x')", "[object String]"),
        ("Object.prototype.toString.call(1)", "[object Number]"),
        ("Object.prototype.toString.call(true)", "[object Boolean]"),
        (
            "Object.prototype.toString.call(function(){})",
            "[object Function]",
        ),
        ("Object.prototype.toString.call(null)", "[object Null]"),
        (
            "Object.prototype.toString.call(undefined)",
            "[object Undefined]",
        ),
        ("Object.prototype.toString.call(/a/)", "[object RegExp]"),
    ] {
        assert_eq!(eval(expression), expected, "{expression}");
    }
}

#[test]
fn number_prototype_to_string_and_to_fixed() {
    // ECMA-262 §21.1.3.6: Number.prototype.toString(radix).
    assert_eq!(eval("(255).toString(16)"), "ff");
    assert_eq!(eval("(10).toString(2)"), "1010");
    assert_eq!(eval("(42).toString()"), "42");
    assert_eq!(eval("(-255).toString(16)"), "-ff");
    // ECMA-262 §21.1.3.3: Number.prototype.toFixed(digits).
    assert_eq!(eval("(1.005).toFixed(2)"), "1.00");
    assert_eq!(eval("(1.5).toFixed(0)"), "2");
    assert_eq!(eval("(-2.5).toFixed(0)"), "-3");
    assert_eq!(eval("(3).toFixed(2)"), "3.00");
}

#[test]
fn number_and_string_static_helpers() {
    // ECMA-262 §21.1.2.4 / §21.1.2.2: Number.isNaN / Number.isFinite.
    assert_eq!(eval("Number.isNaN(NaN) && !Number.isNaN('NaN')"), "true");
    assert_eq!(
        eval("Number.isFinite(1) && !Number.isFinite(Infinity) && !Number.isFinite('1')"),
        "true"
    );
    // ECMA-262 §22.1.2.1: String.fromCharCode builds a string from UTF-16 code units.
    assert_eq!(eval("String.fromCharCode(65, 66, 67)"), "ABC");
    assert_eq!(eval("String.fromCharCode(0x20ac)"), "€");
}

#[test]
fn math_basics() {
    // ECMA-262 §21.3.2: abs / trunc / pow / sqrt.
    assert_eq!(eval("Math.abs(-3)"), "3");
    assert_eq!(eval("Math.trunc(-4.7)"), "-4");
    assert_eq!(eval("Math.trunc(4.7)"), "4");
    assert_eq!(eval("Math.pow(2, 10)"), "1024");
    assert_eq!(eval("Math.sqrt(9)"), "3");
    assert_eq!(eval("Math.sqrt(-1)"), "NaN");
}

#[test]
fn array_mutators_and_concat() {
    // ECMA-262 §23.1.3.28: Array.prototype.splice.
    assert_eq!(
        eval("var a=[1,2,3]; var r=a.splice(1,1,'x'); a.join('-')+'|'+r.join('-')"),
        "1-x-3|2"
    );
    assert_eq!(eval("var a=[1,2,3]; a.splice(-1); a.join(',')"), "1,2");
    // ECMA-262 §23.1.3.4: Array.prototype.concat flattens array arguments one level.
    assert_eq!(eval("[1,2].concat([3,4],5).join(',')"), "1,2,3,4,5");
    // ECMA-262 §23.1.3.29: Array.prototype.shift returns and removes the first element.
    assert_eq!(eval("var a=[1,2,3]; a.shift()+':'+a.join(',')"), "1:2,3");
    // ECMA-262 §23.1.3.32: Array.prototype.unshift prepends and returns the new length.
    assert_eq!(
        eval("var a=[2,3]; a.unshift(0,1)+':'+a.join(',')"),
        "4:0,1,2,3"
    );
}

#[test]
fn string_padding_substring_and_code_points() {
    // ECMA-262 §22.1.3.17: String.prototype.padStart.
    assert_eq!(eval("'ab'.padStart(5, 'xy')"), "xyxab");
    assert_eq!(eval("'ab'.padStart(1)"), "ab");
    // Annex B §B.2.2.1: String.prototype.substr(start, length).
    assert_eq!(eval("'abcdef'.substr(1, 3)"), "bcd");
    assert_eq!(eval("'abcdef'.substr(-2)"), "ef");
    // ECMA-262 §22.1.3.4: String.prototype.codePointAt.
    assert_eq!(eval("'A'.codePointAt(0)"), "65");
    assert_eq!(eval("'😀'.codePointAt(0)"), "128512");
}

#[test]
fn array_from_object_from_entries_has_own_and_freeze() {
    // ECMA-262 §23.1.2.1: Array.from over an iterable or array-like, with mapFn.
    assert_eq!(eval("Array.from('abc').join('-')"), "a-b-c");
    assert_eq!(
        eval("Array.from([1,2], function(n){return n*2}).join(',')"),
        "2,4"
    );
    assert_eq!(
        eval("Array.from({length:2, 0:'x', 1:'y'}).join(',')"),
        "x,y"
    );
    // ECMA-262 §20.1.2.7: Object.fromEntries consumes an iterable of pairs.
    assert_eq!(
        eval("var o=Object.fromEntries([['a',1],['b',2]]); o.a+o.b"),
        "3"
    );
    // ECMA-262 §20.1.2.13: Object.hasOwn.
    assert_eq!(
        eval("Object.hasOwn({a:1}, 'a') && !Object.hasOwn({a:1}, 'b')"),
        "true"
    );
    assert_eq!(eval("Object.hasOwn([], 'length')"), "true");
    // ECMA-262 §20.1.2.5: Object.freeze returns the same object.
    assert_eq!(eval("var o={a:1}; Object.freeze(o) === o"), "true");
}
