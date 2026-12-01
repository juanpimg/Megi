//! #2246: the module preprocessor must apply automatic semicolon insertion before
//! splitting top-level statements, so a line break inside one declaration (for example
//! one followed by a license comment and a continuation token) does not split it.

use std::collections::HashMap;

use megi_js::runtime::Budget;

use super::{Modules, runtime_with};

/// #2246: a minified bundle may interleave a license comment between two declarators
/// of one `const`. The line break before the comment is not an ASI point because the
/// next token is `,`; splitting there produced a statement that starts with `,`.
#[test]
fn newline_before_a_continuation_token_does_not_split_a_declaration() {
    let modules = Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    };
    let mut runtime = runtime_with(&modules);
    let outcome = runtime
        .eval_module(
            "const a=1,b={x:2}\n/** lic */,{x:c}=b;\nexport const out=c;",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("declaration continued across a comment must parse (#2246)");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "out" && value == "2"),
        "{:?}",
        outcome.exports
    );
}
