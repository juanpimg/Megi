//! Parsing of the CSS `font` shorthand for `FontFaceSet.check()`/`FontFaceSet.load()`.
//!
//! CSS Font Loading §3 "find the matching font faces" starts by parsing the argument with
//! the value syntax of the CSS `font` property: "if a syntax error occurs, return a syntax
//! error. If the parsed value is a CSS-wide keyword, return a syntax error". Both cases
//! land in the same bucket here because the cascade parser drops an invalid shorthand and
//! an unmodelled CSS-wide keyword instead of expanding it (`megi_css::expand_declarations`),
//! so an empty expansion *is* the syntax error signal.

use megi_css::{expand_declarations, parse_list_of_declarations};

/// Parses the `font` value supplied to `check()`/`load()` into its family list.
///
/// Returns `None` for a syntax error (§3 step 1). Only the family list survives: Megi's
/// font matching is family-based (§3 step 6 → CSS Fonts 4 §5 style/weight/width matching is
/// not modelled), and the value still has to *parse* for the call to be accepted.
pub(crate) fn parse_font_families(font: &str) -> Option<Vec<String>> {
    let source = format!("font: {}", font.trim());
    // A `;` (or any token that starts another declaration) makes the value invalid: the
    // IDL argument is a single `font` value, so exactly one declaration must come back.
    let declarations = parse_list_of_declarations(&source);
    if declarations.len() != 1 || declarations[0].name != "font" {
        return None;
    }
    let expanded = expand_declarations(&declarations);
    let family = expanded
        .iter()
        .find(|declaration| declaration.name == "font-family")?;
    let families = split_family_list(&family.raw_value);
    if families.is_empty() {
        return None;
    }
    Some(families)
}

/// Splits a `font-family` policy list on the commas that are not inside a quoted name.
///
/// CSS Fonts 4 §2.2: a family name is either an identifier sequence or a quoted string; the
/// quotes are not part of the name.
fn split_family_list(value: &str) -> Vec<String> {
    let mut families = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for character in value.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => current.push(character),
            None if character == '"' || character == '\'' => quote = Some(character),
            None if character == ',' => {
                push_family(&mut families, &current);
                current.clear();
            }
            None => current.push(character),
        }
    }
    push_family(&mut families, &current);
    families
}

/// Appends `name` with surrounding whitespace removed unless it is empty.
fn push_family(families: &mut Vec<String>, name: &str) {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        families.push(trimmed.to_string());
    }
}
