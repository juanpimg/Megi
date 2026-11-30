//! CSS Nesting Module Level 1 §3: nested rules entering the cascade.
//!
//! Kept in a sized submodule of `chunk2` so the parent facade stays under the
//! architecture file-size cap.

use super::supports;
use super::*;

/// Composes a nested rule's selector list with its parent's (CSS Nesting 1 §3).
///
/// `&` is replaced by `:is(<parent>)` so compound compositions (`&.active`,
/// `&:hover`) keep the parent's specificity; a selector without `&` is a
/// descendant of the parent.
fn nest_selector_text(parent: &str, child: &str) -> Option<String> {
    let parents = crate::properties::split_top_level_commas(parent);
    let children = crate::properties::split_top_level_commas(child);
    let mut out = Vec::new();
    for parent in &parents {
        let parent = parent.trim();
        if parent.is_empty() {
            continue;
        }
        for child in &children {
            let child = child.trim();
            if child.is_empty() {
                continue;
            }
            if child.contains('&') {
                out.push(child.replace('&', &format!(":is({parent})")));
            } else {
                out.push(format!("{parent} {child}"));
            }
        }
    }
    (!out.is_empty()).then(|| out.join(", "))
}

/// Compiles a style rule nested inside `parent` (CSS Nesting 1 §3).
fn compile_nested_style_rule(
    style_rule: &crate::rule::StyleRule,
    origin: Origin,
    parent: &str,
) -> Option<CompiledRule> {
    let child = serialize_component_values(&style_rule.prelude);
    let combined = nest_selector_text(parent, &child)?;
    compile_rule_from_text(&combined, &style_rule.declarations, origin)
}

impl StyleCollection {
    /// Adds the contents of a nested conditional group rule. Declarations inside a
    /// nested `@media`/`@supports` apply to the parent itself, so they are wrapped in
    /// the parent selector and parsed as a stylesheet (CSS Nesting 1 §3).
    fn add_scoped_block(
        &mut self,
        values: &[crate::ComponentValue],
        origin: Origin,
        layer_rank: u32,
        parent: &str,
    ) {
        let body = serialize_component_values(values);
        let wrapped = format!("{parent} {{ {body} }}");
        let nested = crate::parser::parse_stylesheet(&wrapped);
        self.add_rules(&nested.rules, origin, &[], layer_rank);
    }

    /// Adds the rules nested inside a style rule, with `parent` as their nesting
    /// selector. Nested conditional group rules keep the same parent (CSS Nesting 1
    /// §3, CSS Conditional Rules 4 §3). Nested `@container` is not scoped here yet.
    pub(super) fn add_nested_rules(
        &mut self,
        rules: &[Rule],
        origin: Origin,
        layer_rank: u32,
        parent: &str,
    ) {
        for rule in rules {
            match rule {
                Rule::Style(style_rule) => {
                    if let Some(compiled) = compile_nested_style_rule(style_rule, origin, parent) {
                        self.push_compiled(compiled, layer_rank);
                    }
                    if !style_rule.child_rules.is_empty() {
                        let child = serialize_component_values(&style_rule.prelude);
                        if let Some(combined) = nest_selector_text(parent, &child) {
                            self.add_nested_rules(
                                &style_rule.child_rules,
                                origin,
                                layer_rank,
                                &combined,
                            );
                        }
                    }
                }
                Rule::At(at_rule) if at_rule.name.eq_ignore_ascii_case("media") => {
                    let prelude = serialize_component_values(&at_rule.prelude);
                    let query_list = crate::media::parse_media_query_list(&prelude);
                    if crate::media::evaluate(&query_list, &self.media)
                        && let Some(block) = &at_rule.block
                    {
                        self.add_scoped_block(&block.values, origin, layer_rank, parent);
                    }
                }
                Rule::At(at_rule) if at_rule.name.eq_ignore_ascii_case("supports") => {
                    if supports::condition(&at_rule.prelude)
                        && let Some(block) = &at_rule.block
                    {
                        self.add_scoped_block(&block.values, origin, layer_rank, parent);
                    }
                }
                Rule::At(at_rule) if at_rule.name.eq_ignore_ascii_case("layer") => {
                    if let Some(block) = &at_rule.block {
                        let prelude = serialize_component_values(&at_rule.prelude);
                        let name = if prelude.trim().is_empty() {
                            format!("<anonymous-{}>", self.layers.len())
                        } else {
                            prelude.trim().to_owned()
                        };
                        let path = Self::compose_layer_path(&[], &name);
                        let rank = self.register_layer(path);
                        self.add_scoped_block(&block.values, origin, rank, parent);
                    }
                }
                Rule::At(_) => {}
            }
        }
    }
}
