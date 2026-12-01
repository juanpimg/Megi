//! WHATWG HTML §6.2.3 (`document.open()`, `document.close()`, `document.write(...text)`,
//! `document.writeln(...text)`):
//!
//! > The `write(...text)` method must act as follows: […] Let *s* be the concatenation of
//! > all the arguments.
//!
//! Both methods are variadic, and every argument contributes to the written markup — an
//! implementation that reads only `args[0]` silently drops the rest of the call.
//! `writeln` is the same algorithm with a U+000A LINE FEED appended after its arguments.

#![cfg(feature = "js")]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "document_write.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// HTML §6.2.3: `write` concatenates every argument and `writeln` concatenates them and then
/// appends the newline.
#[test]
fn document_write_concatenates_every_argument() {
    let mut runtime = JsRuntime::new().expect("runtime");
    eval(
        &mut runtime,
        "document.write('a', 'b', 'c');
         document.writeln('<i>x</i>', 'y');",
    );
    assert_eq!(
        eval(&mut runtime, "document.body.textContent"),
        "abcxy\n",
        "HTML §6.2.3: write/writeln concatenate all their arguments"
    );
}
