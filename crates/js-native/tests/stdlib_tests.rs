//! F2 standard library: `Map`, `Set`, `Date`, Promise combinators and the
//! extra Array methods installed by the interpreter's own bootstrap.
//!
//! Specs: ECMA-262 §24.1 (Map), §24.2 (Set), §21.4 (Date), §27.2.4
//! (Promise.all/race), §23.1.3 (Array.prototype).

use megi_js_native::{Budget, Interpreter};

fn eval(source: &str) -> String {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(source, "stdlib")
        .unwrap_or_else(|error| panic!("{source} must evaluate: {error:?}"))
        .to_js_string()
}

#[test]
fn map_constructor_and_methods() {
    // ECMA-262 §24.1.3: set/get/has/delete/clear, size and forEach.
    assert_eq!(
        eval("var m = new Map([['a',1],['b',2]]); m.get('a') + m.get('b')"),
        "3"
    );
    assert_eq!(eval("var m = new Map(); m.set('x', 7); m.get('x')"), "7");
    assert_eq!(
        eval("var m = new Map(); m.set('x', 1); m.set('x', 2); m.get('x') + ':' + m.size"),
        "2:1"
    );
    assert_eq!(
        eval("var m = new Map([['a',1]]); m.has('a') && !m.has('b')"),
        "true"
    );
    assert_eq!(
        eval("var m = new Map([['a',1]]); m.delete('a'); m.size + ':' + m.has('a')"),
        "0:false"
    );
    assert_eq!(
        eval(
            "var m = new Map([['a',1],['b',2]]); var seen = []; m.forEach(function (value, key) { seen.push(key + '=' + value); }); seen.join(',')"
        ),
        "a=1,b=2"
    );
    assert_eq!(
        eval("var m = new Map([['a',1],['b',2]]); m.clear(); m.size"),
        "0"
    );
    // A Map is an object, not an array.
    assert_eq!(eval("typeof new Map()"), "object");
}

#[test]
fn set_constructor_and_methods() {
    // ECMA-262 §24.2.3: add/has/delete/clear, size and forEach.
    assert_eq!(eval("var s = new Set([1,2,2]); s.size"), "2");
    assert_eq!(
        eval("var s = new Set(); s.add(1); s.add(2); s.add(1); s.size"),
        "2"
    );
    assert_eq!(
        eval("var s = new Set([1,2]); s.has(2) && !s.has(3)"),
        "true"
    );
    assert_eq!(
        eval("var s = new Set([1,2]); s.delete(1); s.size + ':' + s.has(1)"),
        "1:false"
    );
    assert_eq!(
        eval(
            "var s = new Set(['a','b']); var seen = []; s.forEach(function (value) { seen.push(value); }); seen.join(',')"
        ),
        "a,b"
    );
    assert_eq!(eval("var s = new Set([1]); s.clear(); s.size"), "0");
}

#[test]
fn date_basics() {
    // ECMA-262 §21.4: time values are milliseconds since the epoch.
    assert_eq!(eval("new Date(0).getTime()"), "0");
    assert_eq!(eval("new Date(1000).valueOf()"), "1000");
    assert_eq!(eval("typeof Date.now()"), "number");
    assert_eq!(eval("Date.now() > 1000000000000"), "true");
    // 1970-01-02T00:00:00Z is day 2 of January 1970.
    assert_eq!(
        eval(
            "var d = new Date(86400000); d.getUTCFullYear() + '-' + (d.getUTCMonth() + 1) + '-' + d.getUTCDate()"
        ),
        "1970-1-2"
    );
    // 2020-01-02T03:04:05Z = 1577934245000.
    assert_eq!(
        eval(
            "var d = new Date(1577934245000); d.getUTCFullYear() + '-' + (d.getUTCMonth() + 1) + '-' + d.getUTCDate() + ' ' + d.getUTCHours() + ':' + d.getUTCMinutes() + ':' + d.getUTCSeconds()"
        ),
        "2020-1-2 3:4:5"
    );
    // Local-time getters are UTC in the subset (no timezone database).
    assert_eq!(eval("new Date(0).getFullYear()"), "1970");
}

#[test]
fn promise_all_and_race() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(
            "var all = ''; Promise.all([Promise.resolve(1), 2, Promise.resolve(3)]).then(function (values) { all = values.join(','); });",
            "promise-all",
        )
        .expect("Promise.all script");
    assert_eq!(
        interpreter
            .eval("all", "probe")
            .expect("probe")
            .to_js_string(),
        "1,2,3"
    );

    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(
            "var reason = ''; Promise.all([Promise.resolve(1), Promise.reject('no')]).catch(function (error) { reason = error; });",
            "promise-all-reject",
        )
        .expect("Promise.all rejection script");
    assert_eq!(
        interpreter
            .eval("reason", "probe")
            .expect("probe")
            .to_js_string(),
        "no"
    );

    let mut interpreter = Interpreter::new(Budget::default());
    interpreter
        .eval(
            "var winner = ''; Promise.race([Promise.resolve('a'), Promise.resolve('b')]).then(function (value) { winner = value; });",
            "promise-race",
        )
        .expect("Promise.race script");
    assert_eq!(
        interpreter
            .eval("winner", "probe")
            .expect("probe")
            .to_js_string(),
        "a"
    );
}

#[test]
fn array_extra_methods_from_the_bootstrap() {
    // ECMA-262 §23.1.3.25/30: sort (default lexicographic, custom comparator).
    assert_eq!(eval("[3,1,2].sort().join(',')"), "1,2,3");
    assert_eq!(
        eval("[3,1,2].sort(function (a, b) { return a - b; }).join(',')"),
        "1,2,3"
    );
    assert_eq!(eval("['b','a','c'].sort().join('')"), "abc");
    // ECMA-262 §23.1.3.21: reverse mutates and returns the array.
    assert_eq!(eval("[1,2,3].reverse().join(',')"), "3,2,1");
    // ECMA-262 §23.1.3.10/15: find / includes.
    assert_eq!(eval("[1,2,3].find(function (n) { return n > 1; })"), "2");
    assert_eq!(eval("[1,2].includes(2) && ![1,2].includes(3)"), "true");
}
