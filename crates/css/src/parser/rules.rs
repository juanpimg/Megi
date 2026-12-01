//! Qualified rules and block contents (CSS Syntax 3 §5.5.3–§5.5.5).
//!
//! The two entry points are mutually recursive; keeping them in one module avoids
//! a knowledge cycle in the deslop tangle audit (#2303).

#[allow(unused_imports)]
use super::*;

/// Consumes block contents (declarations and child rules) (§5.5.5).
pub fn consume_block_contents(stream: &mut TokenStream) -> (Vec<Declaration>, Vec<Rule>) {
    consume_block_contents_at(stream, 0)
}

pub(crate) fn consume_block_contents_at(
    stream: &mut TokenStream,
    depth: usize,
) -> (Vec<Declaration>, Vec<Rule>) {
    let mut decls = Vec::new();
    let mut rules = Vec::new();

    loop {
        stream.discard_whitespace();
        match stream.peek() {
            CssToken::RightBrace | CssToken::Eof => break,
            CssToken::Semicolon => {
                stream.consume();
            }
            CssToken::AtKeyword(_) => {
                if let Some(at) = consume_at_rule(stream, true) {
                    rules.push(Rule::At(at));
                }
            }
            _ => {
                stream.mark();
                if let Some(decl) = consume_declaration(stream) {
                    decls.push(decl);
                    stream.discard_mark();
                    if stream.peek() == &CssToken::Semicolon {
                        stream.consume();
                    }
                } else {
                    stream.restore_mark();
                    if let Some(rule) =
                        consume_qualified_rule_at(stream, Some(&CssToken::Semicolon), true, depth)
                    {
                        rules.push(rule);
                    } else {
                        // CSS Syntax §5.5.1 error recovery: drop the malformed
                        // declaration/qualified-rule prelude up to the next `;` or the
                        // block's closing `}`. Never consume the `}` here — the enclosing
                        // loop needs it to close this block. Consuming it makes every
                        // following top-level rule parse as a nested child of this rule
                        // (legacy IE `*hack` declarations such as `*zoom:1`).
                        while !matches!(
                            stream.peek(),
                            CssToken::Semicolon | CssToken::RightBrace | CssToken::Eof
                        ) {
                            stream.consume();
                        }
                        if stream.peek() == &CssToken::Semicolon {
                            stream.consume();
                        }
                    }
                }
            }
        }
    }

    (decls, rules)
}

/// Consumes a qualified rule from the stream (§5.5.3).
pub fn consume_qualified_rule(
    stream: &mut TokenStream,
    stop_token: Option<&CssToken>,
    nested: bool,
) -> Option<Rule> {
    consume_qualified_rule_at(stream, stop_token, nested, 0)
}

pub(crate) fn consume_qualified_rule_at(
    stream: &mut TokenStream,
    stop_token: Option<&CssToken>,
    nested: bool,
    depth: usize,
) -> Option<Rule> {
    let mut prelude = Vec::new();
    loop {
        let next = stream.peek();
        if next.is_eof() || stop_token == Some(next) {
            return None;
        }
        if next == &CssToken::RightBrace && nested {
            return None;
        }
        if next == &CssToken::LeftBrace {
            stream.consume(); // '{'
            let (declarations, child_rules) = if depth + 1 >= MAX_RULE_NESTING {
                // #1412: past the cap, drop the deep block iteratively instead of recursing.
                // `stream` is just after '{'; skip_to_matching consumes through the matching '}'.
                // The rule at the cap is still emitted (empty), so at most MAX_RULE_NESTING
                // rule levels are retained.
                skip_to_matching(stream, b'}');
                (Vec::new(), Vec::new())
            } else {
                consume_block_contents_at(stream, depth + 1)
            };
            if stream.peek() == &CssToken::RightBrace {
                stream.consume(); // '}'
            }
            return Some(Rule::Style(StyleRule {
                prelude,
                declarations,
                child_rules,
            }));
        }
        prelude.push(consume_component_value(stream));
    }
}
