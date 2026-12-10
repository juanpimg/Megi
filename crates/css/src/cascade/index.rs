//! Size-keyed selector index that prunes the per-element candidate set.
//!
//! Every compiled selector is filed under a key taken from its rightmost compound (the
//! compound that must match the target element): `#id` > `.class` > `tag` > `[attr]`. Compounds
//! with none of those (universal `*`, standalone functional pseudo-classes such as `:is(...)`)
//! go to [`RuleIndex::slow`] and are evaluated for every element.
//!
//! The index is a *superset* filter — matching and cascade order are decided elsewhere — so a
//! key may only ever produce false positives, never drop a selector that would have matched.
//! That is why class keys keep their exact spelling (#682) while attribute keys are folded to
//! ASCII lowercase (attribute names match case-insensitively) and element names are looked up
//! both verbatim and folded.

#[allow(unused_imports)]
use super::*;

/// Bucket key derived from the rightmost compound of a complex selector.
///
/// The rightmost compound is the one that must match the target element, so the key is a
/// safe candidate filter: any element matched by the selector is found through this bucket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuleKey {
    /// `#id` — the most selective key (ids are unique in a document).
    Id(String),
    /// `.class` — stored verbatim: class matching is case-sensitive (#682).
    Class(String),
    /// `tag` — stored ASCII-lowercased; element lookups try the exact name first and the
    /// folded name second, keeping foreign (SVG/MathML) case-sensitive matching a superset.
    Tag(String),
    /// `[attr]` — stored ASCII-lowercased: attribute names match case-insensitively
    /// (Selectors 4 §6.1), so both sides of the comparison fold the same way.
    Attribute(String),
}

/// One indexed candidate: a specific selector inside a rule.
///
/// The index stores selectors rather than rules so grouped rules such as the UA
/// `html, body, div, p, ... { display: block }` only evaluate the selector whose key matched
/// (a rule-level index would test every alternative in the list for every candidate).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Candidate {
    pub(crate) rule: u32,
    pub(crate) selector: u32,
    /// Bloom mask of the ids, classes and tag names the selector requires on *ancestor*
    /// compounds (only descendant/child combinators). A candidate whose mask is not covered
    /// by the target element's ancestor mask cannot match, so it is dropped before the
    /// (expensive) full selector match.
    pub(crate) ancestor_mask: u64,
}

/// One bit of the ancestor Bloom filter for a namespaced key.
///
/// `kind` separates ids, classes, tags and attribute names so `#a` and `.a` land on
/// different bits. The hash deliberately folds ASCII case even though class and id
/// matching are case-sensitive (#682): both sides of the comparison fold the same way, so
/// the mask can only produce a false positive, never prune a selector that would have
/// matched. That superset property is what makes the filter safe.
fn key_hash_bit(kind: u8, name: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ u64::from(kind).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for byte in name.bytes() {
        hash ^= u64::from(byte.to_ascii_lowercase());
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    1u64 << (hash & 63)
}

/// One bit of the ancestor Bloom filter for `class`.
pub(crate) fn class_hash_bit(class: &str) -> u64 {
    key_hash_bit(1, class)
}

/// One bit of the ancestor Bloom filter for `#id`.
pub(crate) fn id_hash_bit(id: &str) -> u64 {
    key_hash_bit(2, id)
}

/// One bit of the ancestor Bloom filter for a tag name.
pub(crate) fn tag_hash_bit(tag: &str) -> u64 {
    key_hash_bit(3, tag)
}

/// Keys that `selector` requires on ancestors of the target element.
///
/// Only compounds followed by a descendant or child combinator are guaranteed to be on the
/// ancestor chain; compounds followed by a sibling combinator are not, so their keys are
/// left out (the mask must never reject a selector that could match). `*` requires nothing.
pub(crate) fn ancestor_required_mask(selector: &ComplexSelector) -> u64 {
    let mut mask = 0u64;
    for (compound, combinator) in &selector.compounds {
        if !matches!(combinator, Some(Combinator::Descendant | Combinator::Child)) {
            continue;
        }
        if let Some(id) = &compound.id {
            mask |= id_hash_bit(id);
        }
        for class in &compound.classes {
            mask |= class_hash_bit(class);
        }
        if let Some(tag) = &compound.tag_name
            && tag != "*"
        {
            mask |= tag_hash_bit(tag);
        }
    }
    mask
}

/// Bloom mask of every id, class and tag name on the ancestor chain of `node_id`.
pub(crate) fn ancestor_element_mask(doc: &Document, node_id: NodeId) -> u64 {
    let mut mask = 0u64;
    let mut current = doc.node(node_id).parent;
    while let Some(ancestor) = current {
        if let Some(element) = doc.node(ancestor).as_element() {
            if let Some(id) = element.get_attribute("id") {
                mask |= id_hash_bit(id);
            }
            if let Some(classes) = element.get_attribute("class") {
                for class in classes.split_ascii_whitespace() {
                    mask |= class_hash_bit(class);
                }
            }
            mask |= tag_hash_bit(&element.local_name);
        }
        current = doc.node(ancestor).parent;
    }
    mask
}

/// One set of selector buckets keyed by the rightmost compound.
///
/// Selectors whose rightmost compound has no id/class/tag/attribute key (universal `*`,
/// standalone functional pseudo-classes such as `:is(...)`/`:not(...)`/`:has(...)`, or any
/// compound whose only simple selectors are pseudo-classes) are kept in [`Buckets::slow`] and
/// evaluated for every element: the buckets can only prune selectors, never change matching.
#[derive(Clone, Debug, Default)]
pub(crate) struct Buckets {
    pub(crate) by_id: HashMap<String, Vec<Candidate>>,
    pub(crate) by_class: HashMap<String, Vec<Candidate>>,
    pub(crate) by_tag: HashMap<String, Vec<Candidate>>,
    /// Attribute-name buckets. Real-site sheets are full of `[hidden]`, `[data-*]` and
    /// `[aria-*]` selectors; keying them by the attribute they require keeps them out of the
    /// always-evaluated `slow` bucket (they used to be 45 % of all candidate matches on
    /// github.com).
    pub(crate) by_attribute: HashMap<String, Vec<Candidate>>,
    pub(crate) slow: Vec<Candidate>,
}

/// Index of selectors by the key of their rightmost compound, split into the element cascade
/// and the pseudo-element cascade.
///
/// The split is exact, not an approximation: `CompoundSelector::matches` rejects any selector
/// whose rightmost compound names a pseudo-element (Selectors 4 §3.1 — a pseudo-element is not
/// an element), while `matches_for_pseudo` requires it. So pseudo-element selectors can never
/// contribute to the element candidates and element selectors can never style a pseudo-element;
/// keeping two bucket sets stops each pass from scanning the other's selectors.
#[derive(Clone, Debug, Default)]
pub(crate) struct RuleIndex {
    pub(crate) element: Buckets,
    pub(crate) pseudo: Buckets,
    /// Number of rules covered by the index; compared against `rules.len()` so a collection
    /// whose public `rules` vector was mutated directly falls back to the brute-force path.
    pub(crate) indexed_rules: usize,
    /// Number of `@container` rules whose selectors were recorded in `invalidation`.
    pub(crate) indexed_container_rules: usize,
    /// Number of `::backdrop` rule groups whose selectors were recorded in `invalidation`.
    pub(crate) indexed_backdrop_rules: usize,
    /// What a changed id/class/tag/attribute can restyle, recorded from every selector.
    pub(crate) invalidation: InvalidationMap,
}

impl RuleIndex {
    /// Adds the selectors of `rule` to the buckets for their rightmost-compound key.
    pub(crate) fn insert(&mut self, rule: u32, selectors: &SelectorList) {
        for (selector_index, selector) in selectors.selectors.iter().enumerate() {
            self.invalidation.record(selector);
            let candidate = Candidate {
                rule,
                selector: selector_index as u32,
                ancestor_mask: ancestor_required_mask(selector),
            };
            let buckets = if selector.pseudo_element().is_some() {
                &mut self.pseudo
            } else {
                &mut self.element
            };
            match selector_key(selector) {
                Some(RuleKey::Id(id)) => {
                    crate::cascade::profile::count_indexed_rule(
                        crate::cascade::profile::BucketSource::Id,
                    );
                    buckets.by_id.entry(id).or_default().push(candidate);
                }
                Some(RuleKey::Class(class)) => {
                    crate::cascade::profile::count_indexed_rule(
                        crate::cascade::profile::BucketSource::Class,
                    );
                    buckets.by_class.entry(class).or_default().push(candidate);
                }
                Some(RuleKey::Tag(tag)) => {
                    crate::cascade::profile::count_indexed_rule(
                        crate::cascade::profile::BucketSource::Tag,
                    );
                    buckets.by_tag.entry(tag).or_default().push(candidate);
                }
                Some(RuleKey::Attribute(name)) => {
                    crate::cascade::profile::count_indexed_rule(
                        crate::cascade::profile::BucketSource::Attribute,
                    );
                    buckets
                        .by_attribute
                        .entry(name)
                        .or_default()
                        .push(candidate);
                }
                // No usable key (universal or pseudo-class-only rightmost compound): the
                // selector is evaluated for every element.
                None => {
                    crate::cascade::profile::count_indexed_rule(
                        crate::cascade::profile::BucketSource::Slow,
                    );
                    buckets.slow.push(candidate);
                }
            }
        }
        self.indexed_rules += 1;
    }

    /// Selects the element candidates into `out`.
    pub(crate) fn collect_candidates(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
    ) {
        self.element.collect(doc, node_id, out);
    }

    /// Selects the pseudo-element candidates that may apply to `node_id` into `out`.
    ///
    /// One list serves both `::before` and `::after`: `matches_for_pseudo` compares the
    /// pseudo-element before anything else, so the extra pseudo-elements are a cheap rejection
    /// and the cascade is keyed by (specificity, source order), not by candidate position.
    pub(crate) fn collect_pseudo_candidates(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
    ) {
        self.pseudo.collect(doc, node_id, out);
    }
}

impl Buckets {
    /// Collects and sorts the candidate selectors that may match `node_id`.
    pub(crate) fn collect(&self, doc: &Document, node_id: NodeId, out: &mut Vec<Candidate>) {
        out.clear();
        out.extend_from_slice(&self.slow);
        let trace = crate::cascade::profile::enabled();
        if trace {
            crate::cascade::profile::count_bucket(
                crate::cascade::profile::BucketSource::Slow,
                self.slow.len(),
            );
        }
        let Some(element) = doc.node(node_id).as_element() else {
            out.sort_unstable();
            return;
        };
        let ancestor_mask = ancestor_element_mask(doc, node_id);

        if let Some(id) = element.get_attribute("id")
            && let Some(rules) = self.by_id.get(id)
        {
            if trace {
                crate::cascade::profile::count_bucket(
                    crate::cascade::profile::BucketSource::Id,
                    rules.len(),
                );
            }
            out.extend_from_slice(rules);
        }

        if let Some(class_attribute) = element.get_attribute("class") {
            // Bucket keys keep the selector's own spelling, so the lookup is exact: folding
            // here would route `.Foo` to elements whose class is `foo` (#682).
            for class in class_attribute.split_ascii_whitespace() {
                if let Some(rules) = self.by_class.get(class) {
                    if trace {
                        crate::cascade::profile::count_bucket(
                            crate::cascade::profile::BucketSource::Class,
                            rules.len(),
                        );
                    }
                    out.extend_from_slice(rules);
                }
            }
        }

        self.extend_element_name(element, out, trace);

        if !self.by_attribute.is_empty() {
            // Attribute buckets are keyed by the ASCII-lowercased name the selector requires;
            // an element only carries so many attributes, so this stays a handful of lookups.
            for attribute in &element.attributes {
                let name = attribute.local_name.as_str();
                let folded;
                let key = if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    folded = name.to_ascii_lowercase();
                    folded.as_str()
                } else {
                    name
                };
                if let Some(rules) = self.by_attribute.get(key) {
                    if trace {
                        crate::cascade::profile::count_bucket(
                            crate::cascade::profile::BucketSource::Attribute,
                            rules.len(),
                        );
                    }
                    out.extend_from_slice(rules);
                }
            }
        }

        // Prune descendant-selector candidates whose required ancestor keys are not on
        // this element's ancestor chain (a cheap Bloom test before the full match).
        if ancestor_mask != 0 {
            out.retain(|candidate| candidate.ancestor_mask & !ancestor_mask == 0);
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Extends `out` with the tag bucket for `element`, trying the verbatim name first.
    fn extend_element_name(
        &self,
        element: &megi_core::ElementData,
        out: &mut Vec<Candidate>,
        trace: bool,
    ) {
        // `by_tag` keys are ASCII-lowercased (see `selector_key`). An element name that is
        // already lowercase hits the bucket directly; otherwise fold it (allocating only
        // for the rarer uppercase-element case) so `<DIV>` still finds a `div` rule.
        let local_name = element.local_name.as_str();
        let folded = local_name.to_ascii_lowercase();
        if let Some(rules) = self.by_tag.get(&folded) {
            if trace {
                crate::cascade::profile::count_bucket(
                    crate::cascade::profile::BucketSource::Tag,
                    rules.len(),
                );
            }
            out.extend_from_slice(rules);
        }
    }
}

/// Returns the candidate key of the rightmost compound, or `None` when the compound has no
/// id/class/tag/attribute (universal or pseudo-class-only rightmost compound).
///
/// Complex selectors (descendant/child/sibling combinators) are keyed by their rightmost
/// compound only: the index never needs to understand the rest of the chain, because any
/// element the selector matches must match that compound.
pub(crate) fn selector_key(selector: &ComplexSelector) -> Option<RuleKey> {
    let (compound, _) = selector.compounds.last()?;
    if let Some(id) = &compound.id {
        return Some(RuleKey::Id(id.clone()));
    }
    // Any required class is a safe key; use the last one (typically the modifier class and
    // the most selective in author stylesheets).
    if let Some(class) = compound.classes.last() {
        return Some(RuleKey::Class(class.clone()));
    }
    if let Some(tag) = &compound.tag_name
        && tag != "*"
    {
        return Some(RuleKey::Tag(tag.to_ascii_lowercase()));
    }
    // `[attr]`, `[attr=value]`, `[attr^=...]` all require the attribute to be present.
    if let Some(attribute) = compound.attributes.last() {
        return Some(RuleKey::Attribute(attribute.name.to_ascii_lowercase()));
    }
    None
}

#[cfg(test)]
mod ancestor_mask_tests {
    use super::*;
    use crate::selector::parse_selectors;
    use megi_core::{Attribute, Namespace};

    /// `html > body > div#outer.card > section > p.target`, plus a sibling
    /// `aside#aside` under body that is NOT an ancestor of the target.
    fn document() -> (Document, NodeId) {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", vec![]);
        let body = doc.create_element(Namespace::Html, "body", vec![]);
        let outer = doc.create_element(
            Namespace::Html,
            "div",
            vec![
                Attribute::new("id", "outer"),
                Attribute::new("class", "card"),
            ],
        );
        let section = doc.create_element(Namespace::Html, "section", vec![]);
        let target = doc.create_element(
            Namespace::Html,
            "p",
            vec![Attribute::new("class", "target")],
        );
        let aside = doc.create_element(
            Namespace::Html,
            "aside",
            vec![Attribute::new("id", "aside")],
        );
        doc.append_child(doc.root(), html);
        doc.append_child(html, body);
        doc.append_child(body, outer);
        doc.append_child(body, aside);
        doc.append_child(outer, section);
        doc.append_child(section, target);
        (doc, target)
    }

    fn first_selector(selector: &str) -> ComplexSelector {
        parse_selectors(selector)
            .selectors
            .first()
            .cloned()
            .expect("selector parses")
    }

    /// The candidate survives the Bloom prune when the document has the ancestor key.
    fn survives(selector: &str, doc: &Document, target: NodeId) -> bool {
        let required = ancestor_required_mask(&first_selector(selector));
        let present = ancestor_element_mask(doc, target);
        required & !present == 0
    }

    #[test]
    fn id_class_and_tag_ancestors_all_count() {
        let (doc, target) = document();
        assert!(survives("#outer p", &doc, target), "id ancestor");
        assert!(survives(".card p", &doc, target), "class ancestor");
        assert!(survives("section p", &doc, target), "tag ancestor");
        assert!(
            survives("body > div > section > p", &doc, target),
            "child chain"
        );
    }

    #[test]
    fn an_absent_ancestor_key_prunes() {
        let (doc, target) = document();
        assert!(
            !survives("#aside p", &doc, target),
            "sibling is not an ancestor"
        );
        assert!(!survives(".missing p", &doc, target));
        assert!(!survives("table p", &doc, target));
    }

    #[test]
    fn sibling_combinators_require_nothing_of_the_ancestors() {
        let selector = first_selector("h1 + p");
        assert_eq!(ancestor_required_mask(&selector), 0);
        let selector = first_selector("p ~ div");
        assert_eq!(ancestor_required_mask(&selector), 0);
    }

    #[test]
    fn universal_and_subject_only_selectors_require_nothing() {
        for selector in ["*", "p", ".target", "#nope"] {
            // The subject compound is the element itself, never an ancestor.
            assert_eq!(
                ancestor_required_mask(&first_selector(selector)),
                0,
                "{selector}"
            );
        }
    }

    #[test]
    fn the_mask_is_a_superset_even_when_case_differs() {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", vec![]);
        let upper = doc.create_element(Namespace::Html, "DIV", vec![]);
        let target = doc.create_element(Namespace::Html, "p", vec![]);
        doc.append_child(doc.root(), html);
        doc.append_child(html, upper);
        doc.append_child(upper, target);
        // `DIV p` folds case on both sides: the uppercase element is still found.
        assert!(survives("DIV p", &doc, target));
        // A mismatch on the id side is still caught.
        assert!(!survives("#other p", &doc, target));
    }
}
