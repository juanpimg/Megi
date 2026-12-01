//! Serialization contract for `serialize_component_values` (CSS Syntax Level 3 §9 and §3.3).
//!
//! The function backs `Declaration::raw_value` and every compiled selector prelude, so it sits
//! on the stylesheet hot path; these tests pin its observable text so the allocation work can be
//! reduced without changing a single byte of output.

use megi_css::component_value::{FunctionCall, SimpleBlock};
use megi_css::rule::serialize_component_values;
use megi_css::{ComponentValue, CssToken};

fn ident(name: &str) -> ComponentValue {
    ComponentValue::PreservedToken(CssToken::Ident(name.to_string()))
}

fn ws() -> ComponentValue {
    ComponentValue::PreservedToken(CssToken::Whitespace)
}

/// CSS Syntax Level 3 §3.3: whitespace is U+0009, U+000A, U+000C, U+000D and U+0020.
/// A no-break space (U+00A0) is *content*, not whitespace, so serialization must keep it.
#[test]
fn serialization_trims_only_css_whitespace() {
    let values = [ws(), ident("a\u{a0}"), ws()];
    assert_eq!(serialize_component_values(&values), "a\u{a0}");

    let surrounding = [ws(), ws(), ident("b"), ws()];
    assert_eq!(serialize_component_values(&surrounding), "b");

    let only_whitespace = [ws(), ws()];
    assert_eq!(serialize_component_values(&only_whitespace), "");
}

/// Nested blocks and functions serialize into the same buffer; the text must stay
/// identical to the previous recursive implementation.
#[test]
fn serialization_keeps_nested_structure() {
    let nested = ComponentValue::Function(FunctionCall {
        name: "calc".into(),
        values: vec![
            ComponentValue::PreservedToken(CssToken::Dimension {
                value: 1.0,
                type_flag: megi_css::NumberType::Integer,
                sign: None,
                unit: "px".into(),
            }),
            ws(),
            ComponentValue::PreservedToken(CssToken::Delim('+')),
            ws(),
            ComponentValue::PreservedToken(CssToken::Dimension {
                value: 2.0,
                type_flag: megi_css::NumberType::Integer,
                sign: None,
                unit: "px".into(),
            }),
        ],
    });
    assert_eq!(serialize_component_values(&[nested]), "calc(1px + 2px)");

    let block = ComponentValue::Block(SimpleBlock {
        associated_token: CssToken::LeftBracket,
        values: vec![ident("hidden")],
    });
    assert_eq!(serialize_component_values(&[block]), "[hidden]");
}

/// Plain identifiers take the escaping fast path but must escape exactly like before.
#[test]
fn serialization_fast_path_matches_escaping_rules() {
    for (input, expected) in [
        ("red", "red"),
        ("--custom", "--custom"),
        ("-webkit-box", "-webkit-box"),
        ("md:flex", r"md\:flex"),
        ("-", r"\2D"),
    ] {
        assert_eq!(
            serialize_component_values(&[ident(input)]),
            expected,
            "{input}"
        );
    }
}
