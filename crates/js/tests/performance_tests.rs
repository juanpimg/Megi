//! User Timing: `performance.mark/measure/getEntries*` (W3C User Timing Level 2).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

#[test]
fn marks_and_measures_are_observable_entries() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "performance.mark('a');
             performance.mark('b');
             performance.measure('span', 'a', 'b');
             var marks = performance.getEntriesByType('mark');
             var measures = performance.getEntriesByName('span');
             String([marks.length, marks[0].name, marks[0].entryType,
                     measures.length, measures[0].entryType,
                     typeof measures[0].duration,
                     performance.getEntries().length,
                     Array.isArray(performance.getEntriesByType('resource'))].join('|'));",
            "performance.js",
        )
        .expect("user timing APIs");
    assert_eq!(out, "2|a|mark|1|measure|number|3|true", "entries: {out}");
}

#[test]
fn empty_entry_lists_are_arrays_not_undefined() {
    // #2245: BBC's bootstrap does
    // window.performance.getEntriesByType('mark').every(...).some(...)
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var marks = performance.getEntriesByType('mark');
             String(Array.isArray(marks) && marks.every(function (entry) { return !!entry; }));",
            "performance-empty.js",
        )
        .expect("getEntriesByType must return an array");
    assert_eq!(out, "true");
}
