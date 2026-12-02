use std::collections::HashMap;

use megi_js::runtime::Budget;

use super::{Modules, runtime_with};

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
