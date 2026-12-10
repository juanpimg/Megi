//! Rule registration/indexing helpers for `StyleCollection` (split from
//! `chunk2` for the per-file size cap).

#[allow(unused_imports)]
use super::*;

impl StyleCollection {
    pub(super) fn record_rule_flags(&mut self, compiled: &CompiledRule) {
        for decl in &compiled.declarations {
            if is_revert_layer(decl) {
                self.has_revert_layer = true;
            }
            if decl.name == "animation" || decl.name.starts_with("animation-") {
                self.has_animations = true;
            } else if decl.name == "transition" || decl.name.starts_with("transition-") {
                self.has_transitions = true;
            }
        }
        if compiled
            .selectors
            .selectors
            .iter()
            .any(|s| s.pseudo_element().is_some())
        {
            self.has_pseudo_rules = true;
        }
    }

    /// Compiles the style rules inside an `@container` block (nested `@container`/`@layer`
    /// at-rules are not supported; `@media` inside is evaluated immediately).
    pub(crate) fn add_container_rules(
        &mut self,
        rules: &[Rule],
        origin: Origin,
        query: &crate::container::ContainerQuery,
        layer_rank: u32,
    ) {
        for rule in rules {
            match rule {
                Rule::Style(style_rule) => {
                    if let Some(compiled) = compile_style_rule(style_rule, origin) {
                        // Container rules are evaluated outside the main index; record their
                        // selectors so the invalidation map stays a superset of the cascade.
                        for selector in &compiled.selectors.selectors {
                            self.index.invalidation.record(selector);
                        }
                        let compiled = CompiledRule {
                            source_order: self.next_source_order,
                            layer_rank,
                            ..compiled
                        };
                        self.next_source_order += 1;
                        self.record_rule_flags(&compiled);
                        self.container_rules.push(ContainerRule {
                            query: query.clone(),
                            rule: compiled,
                        });
                        self.index.indexed_container_rules += 1;
                    }
                }
                Rule::At(at_rule) if at_rule.name.eq_ignore_ascii_case("media") => {
                    let prelude = serialize_component_values(&at_rule.prelude);
                    let query_list = crate::media::parse_media_query_list(&prelude);
                    if crate::media::evaluate(&query_list, &self.media)
                        && let Some(block) = &at_rule.block
                    {
                        let nested = crate::parser::parse_stylesheet_from_values(&block.values);
                        self.add_container_rules(&nested.rules, origin, query, layer_rank);
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn add_style_rule(
        &mut self,
        style_rule: &crate::rule::StyleRule,
        origin: Origin,
        layer_rank: u32,
    ) {
        if let Some(compiled) = compile_style_rule(style_rule, origin) {
            self.push_compiled(compiled, layer_rank);
        }
        // CSS Nesting 1 §3: child rules cascade as their own rules, even when the
        // parent has no declarations of its own.
        if !style_rule.child_rules.is_empty() {
            let parent = serialize_component_values(&style_rule.prelude);
            self.add_nested_rules(&style_rule.child_rules, origin, layer_rank, &parent);
        }
    }

    /// Registers a compiled rule (splitting `::backdrop` selectors into their bucket).
    pub(super) fn push_compiled(&mut self, mut compiled: CompiledRule, layer_rank: u32) {
        compiled.source_order = self.next_source_order;
        compiled.layer_rank = layer_rank;
        self.next_source_order += 1;
        if compiled
            .selectors
            .selectors
            .iter()
            .any(ComplexSelector::has_backdrop)
        {
            let mut backdrop_selectors = Vec::new();
            let mut normal_selectors = Vec::new();
            for selector in compiled.selectors.selectors.drain(..) {
                if selector.has_backdrop() {
                    // Backdrop rules are evaluated outside the main index, but a changed
                    // attribute can still flip them: record them in the invalidation map.
                    self.index.invalidation.record(&selector);
                    backdrop_selectors.push(selector);
                } else {
                    normal_selectors.push(selector);
                }
            }
            self.backdrop_rules.push(CompiledRule {
                selectors: SelectorList {
                    selectors: backdrop_selectors,
                },
                declarations: compiled.declarations.clone(),
                origin: compiled.origin,
                source_order: compiled.source_order,
                layer_rank: compiled.layer_rank,
                shadow: compiled.shadow,
            });
            self.index.indexed_backdrop_rules += 1;
            if normal_selectors.is_empty() {
                return;
            }
            compiled.selectors.selectors = normal_selectors;
        }
        let rule_index = self.rules.len() as u32;
        self.index.insert(rule_index, &compiled.selectors);
        self.record_rule_flags(&compiled);
        self.rules.push(compiled);
    }
}
