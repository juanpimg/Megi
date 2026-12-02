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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RuleKey {
    Id(String),

    Class(String),
    /// `tag` — stored ASCII-lowercased; element lookups try the exact name first and the
    /// folded name second, keeping foreign (SVG/MathML) case-sensitive matching a superset.
    Tag(String),
    /// `[attr]` — stored ASCII-lowercased: attribute names match case-insensitively
    /// (Selectors 4 §6.1), so both sides of the comparison fold the same way.
    Attribute(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Candidate {
    pub(crate) rule: u32,
    pub(crate) selector: u32,

    pub(crate) ancestor_mask: u64,
}

/// One bit of the ancestor-class Bloom filter for `class`.
///
/// The hash deliberately folds ASCII case even though class matching is case-sensitive
/// (#682): both sides of the comparison fold the same way, so the mask can only produce a
/// false positive, never prune a selector that would have matched.
pub(crate) fn class_hash_bit(class: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in class.bytes() {
        hash ^= u64::from(byte.to_ascii_lowercase());
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    1u64 << (hash & 63)
}

pub(crate) fn ancestor_class_mask(selector: &ComplexSelector) -> u64 {
    let mut mask = 0u64;
    for (compound, combinator) in &selector.compounds {
        if matches!(combinator, Some(Combinator::Descendant | Combinator::Child)) {
            for class in &compound.classes {
                mask |= class_hash_bit(class);
            }
        }
    }
    mask
}

pub(crate) fn ancestor_classes_mask(doc: &Document, node_id: NodeId) -> u64 {
    let mut mask = 0u64;
    let mut current = doc.node(node_id).parent;
    while let Some(ancestor) = current {
        if let Some(element) = doc.node(ancestor).as_element()
            && let Some(classes) = element.get_attribute("class")
        {
            for class in classes.split_ascii_whitespace() {
                mask |= class_hash_bit(class);
            }
        }
        current = doc.node(ancestor).parent;
    }
    mask
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Buckets {
    pub(crate) by_id: HashMap<String, Vec<Candidate>>,
    pub(crate) by_class: HashMap<String, Vec<Candidate>>,
    pub(crate) by_tag: HashMap<String, Vec<Candidate>>,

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

    pub(crate) indexed_rules: usize,
}

impl RuleIndex {
    pub(crate) fn insert(&mut self, rule: u32, selectors: &SelectorList) {
        for (selector_index, selector) in selectors.selectors.iter().enumerate() {
            let candidate = Candidate {
                rule,
                selector: selector_index as u32,
                ancestor_mask: ancestor_class_mask(selector),
            };
            let buckets = if selector.pseudo_element().is_some() {
                &mut self.pseudo
            } else {
                &mut self.element
            };
            match selector_key(selector) {
                Some(RuleKey::Id(id)) => buckets.by_id.entry(id).or_default().push(candidate),
                Some(RuleKey::Class(class)) => {
                    buckets.by_class.entry(class).or_default().push(candidate);
                }
                Some(RuleKey::Tag(tag)) => buckets.by_tag.entry(tag).or_default().push(candidate),
                Some(RuleKey::Attribute(name)) => buckets
                    .by_attribute
                    .entry(name)
                    .or_default()
                    .push(candidate),

                None => buckets.slow.push(candidate),
            }
        }
        self.indexed_rules += 1;
    }

    pub(crate) fn collect_candidates(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
    ) {
        self.element.collect(doc, node_id, out);
    }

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
    pub(crate) fn collect(&self, doc: &Document, node_id: NodeId, out: &mut Vec<Candidate>) {
        out.clear();
        out.extend_from_slice(&self.slow);
        let Some(element) = doc.node(node_id).as_element() else {
            out.sort_unstable();
            return;
        };
        let ancestor_mask = ancestor_classes_mask(doc, node_id);

        if let Some(id) = element.get_attribute("id")
            && let Some(rules) = self.by_id.get(id)
        {
            out.extend_from_slice(rules);
        }

        if let Some(class_attribute) = element.get_attribute("class") {
            for class in class_attribute.split_ascii_whitespace() {
                if let Some(rules) = self.by_class.get(class) {
                    out.extend_from_slice(rules);
                }
            }
        }

        self.extend_element_name(element, out);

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
                    out.extend_from_slice(rules);
                }
            }
        }

        if ancestor_mask != 0 {
            out.retain(|candidate| candidate.ancestor_mask & !ancestor_mask == 0);
        }
        out.sort_unstable();
        out.dedup();
    }

    fn extend_element_name(&self, element: &megi_core::ElementData, out: &mut Vec<Candidate>) {
        // `by_tag` keys are ASCII-lowercased (see `selector_key`). An element name that is
        // already lowercase hits the bucket directly; otherwise fold it (allocating only
        // for the rarer uppercase-element case) so `<DIV>` still finds a `div` rule.
        let local_name = element.local_name.as_str();
        let folded = local_name.to_ascii_lowercase();
        if let Some(rules) = self.by_tag.get(&folded) {
            out.extend_from_slice(rules);
        }
    }
}

pub(crate) fn selector_key(selector: &ComplexSelector) -> Option<RuleKey> {
    let (compound, _) = selector.compounds.last()?;
    if let Some(id) = &compound.id {
        return Some(RuleKey::Id(id.clone()));
    }

    if let Some(class) = compound.classes.last() {
        return Some(RuleKey::Class(class.clone()));
    }
    if let Some(tag) = &compound.tag_name
        && tag != "*"
    {
        return Some(RuleKey::Tag(tag.to_ascii_lowercase()));
    }

    if let Some(attribute) = compound.attributes.last() {
        return Some(RuleKey::Attribute(attribute.name.to_ascii_lowercase()));
    }
    None
}
