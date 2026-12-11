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

mod ancestor;

#[allow(unused_imports)]
pub(crate) use ancestor::{
    ancestor_element_mask, ancestor_element_mask_cached, ancestor_required_mask, class_hash_bit,
    id_hash_bit, tag_hash_bit,
};

/// Fast non-cryptographic hasher for short CSS property names in the per-element cascade map.
#[derive(Default)]
pub(crate) struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        let mut hash = self.0;
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
        self.0 = hash;
    }
}

#[derive(Default, Clone, Copy)]
pub(crate) struct FastBuildHasher;

impl std::hash::BuildHasher for FastBuildHasher {
    type Hasher = FastHasher;
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0xcbf2_9ce4_8422_2325)
    }
}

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
    /// Structural inputs the selector reads beyond the subject's own state,
    /// precomputed when the index is built.
    pub(crate) risk: SharingRisk,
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
                risk: selector.sharing_risk(),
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
    /// Selects the element candidates that may match `node_id`, reusing the
    /// pass-wide ancestor mask cache.
    pub(crate) fn collect_candidates_cached(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
        ancestor_masks: &mut HashMap<NodeId, u64, FastBuildHasher>,
    ) {
        self.element
            .collect_cached(doc, node_id, out, ancestor_masks);
    }

    /// Selects the pseudo-element candidates that may apply to `node_id` into `out`.
    ///
    /// One list serves both `::before` and `::after`: `matches_for_pseudo` compares the
    /// pseudo-element before anything else, so the extra pseudo-elements are a cheap rejection
    /// and the cascade is keyed by (specificity, source order), not by candidate position.
    /// Selects the pseudo-element candidates, with the pass-wide ancestor mask cache.
    pub(crate) fn collect_pseudo_candidates_cached(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
        ancestor_masks: &mut HashMap<NodeId, u64, FastBuildHasher>,
    ) {
        self.pseudo
            .collect_cached(doc, node_id, out, ancestor_masks);
    }
}

impl Buckets {
    /// Collects and sorts the candidate selectors that may match `node_id`.
    pub(crate) fn collect_cached(
        &self,
        doc: &Document,
        node_id: NodeId,
        out: &mut Vec<Candidate>,
        ancestor_masks: &mut HashMap<NodeId, u64, FastBuildHasher>,
    ) {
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
        let ancestor_mask = ancestor_element_mask_cached(doc, node_id, ancestor_masks);

        if let Some(id) = element.get_attribute("id")
            && let Some(rules) = self.by_id.get(&id)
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
