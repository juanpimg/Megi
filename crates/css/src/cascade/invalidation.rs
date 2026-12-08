//! Selector invalidation map: what a changed DOM fact can restyle.
//!
//! A change to an element's id, class, attribute or tag can only affect elements
//! reachable from it through the selector's structure: the element itself, its
//! descendants (when the fact sits in an ancestor compound), its later siblings
//! (preceding-sibling compounds), its previous siblings or ancestors (`:has()`).
//! This module records, per fact key, the union of those directions so a restyle
//! pass can start from disjoint dirty subtrees instead of the whole document.
//!
//! Like the rule index this map is a *superset* filter: it may over-invalidate,
//! never miss. Over-invalidation costs work; a missed invalidation is a bug.

use super::*;
use crate::selector::{CompoundSelector, PseudoClass};

/// Bit set of places a changed fact can restyle, relative to the changed element.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Directions(u8);

#[allow(dead_code)] // The restyle driver (next increment) consumes the full API.
impl Directions {
    pub(crate) const NONE: Self = Self(0);
    /// The element itself.
    pub(crate) const SELF: Self = Self(1);
    /// Descendants of the element (the fact sits in an ancestor compound).
    pub(crate) const DESCENDANTS: Self = Self(2);
    /// Later siblings (the fact sits in a preceding-sibling compound).
    pub(crate) const LATER_SIBLINGS: Self = Self(4);
    /// Ancestors (the fact sits inside a `:has()` argument anchored above).
    pub(crate) const ANCESTORS: Self = Self(8);
    /// Previous siblings (the fact sits inside a `:has(+ x)` argument).
    pub(crate) const PREV_SIBLINGS: Self = Self(16);
    /// Conservative fallback when the selector index is stale.
    pub(crate) const ALL: Self = Self(31);

    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Per-key directions, derived from every indexed selector.
///
/// Keys are stored the way the rule index stores them: classes and ids verbatim,
/// tag and attribute names ASCII-lowercased. Case is folded when hashing in the rule
/// index, but here the maps are only consulted with an element's own spelling, so
/// the folding matches the attribute-name rules and keeps class/id exact.
#[derive(Clone, Debug, Default)]
pub(crate) struct InvalidationMap {
    pub(crate) by_id: HashMap<String, Directions>,
    pub(crate) by_class: HashMap<String, Directions>,
    pub(crate) by_tag: HashMap<String, Directions>,
    pub(crate) by_attribute: HashMap<String, Directions>,
    /// Directions of selectors whose subject compound has no id/class/tag/attribute
    /// key (universal or pseudo-class-only), so no key lookup can reach them.
    pub(crate) slow: Directions,
    /// Directions of selectors that test element state (`:checked`, `:hover`,
    /// `:disabled`, `:link`, `:lang()` ...). Any attribute change consults this.
    pub(crate) state_dependent: Directions,
}

impl InvalidationMap {
    /// Records every fact `selector` tests with the direction a change reaches.
    pub(crate) fn record(&mut self, selector: &ComplexSelector) {
        self.record_complex(selector, Directions::NONE);
    }

    /// Walks one complex selector. `base` is unioned into every compound's local
    /// direction (used for `:has()` arguments, whose facts reach the anchor).
    fn record_complex(&mut self, selector: &ComplexSelector, base: Directions) {
        let last = selector.compounds.len().saturating_sub(1);
        for (index, (compound, combinator)) in selector.compounds.iter().enumerate() {
            let local = if index == last {
                Directions::SELF
            } else {
                match combinator {
                    // Compounds to the right of `A B` / `A > B` are descendants of A.
                    Some(Combinator::Descendant | Combinator::Child) => Directions::DESCENDANTS,
                    // `A + B` / `A ~ B`: B comes after A among the siblings.
                    Some(Combinator::NextSibling | Combinator::SubsequentSibling) => {
                        Directions::LATER_SIBLINGS
                    }
                    None => Directions::SELF,
                }
            };
            self.record_compound(compound, local.union(base));
        }
    }

    /// Records the keys and pseudo-classes of one compound selector.
    fn record_compound(&mut self, compound: &CompoundSelector, direction: Directions) {
        let mut keyed = false;
        if let Some(id) = &compound.id {
            keyed = true;
            merge(&mut self.by_id, id, direction);
        }
        for class in &compound.classes {
            keyed = true;
            merge(&mut self.by_class, class, direction);
        }
        if let Some(tag) = &compound.tag_name
            && tag != "*"
        {
            keyed = true;
            merge(&mut self.by_tag, &tag.to_ascii_lowercase(), direction);
        }
        for attribute in &compound.attributes {
            keyed = true;
            merge(
                &mut self.by_attribute,
                &attribute.name.to_ascii_lowercase(),
                direction,
            );
        }
        if !keyed {
            self.slow = self.slow.union(direction);
        }
        for pseudo in &compound.pseudo_classes {
            match pseudo {
                // The argument is matched against the same element as the compound.
                PseudoClass::Is(list) | PseudoClass::Where(list) | PseudoClass::Not(list) => {
                    for selector in &list.selectors {
                        self.record_complex(selector, direction);
                    }
                }
                // `:host(...)` constrains the host, which is the compound's element.
                PseudoClass::Host(Some(list)) => {
                    for selector in &list.selectors {
                        self.record_complex(selector, direction);
                    }
                }
                PseudoClass::Host(None) => {}
                // `::slotted(...)` matches nodes distributed into a shadow
                // tree: both the argument and the host's child list matter.
                PseudoClass::Slotted(list) => {
                    self.slow = self.slow.union(direction.union(Directions::DESCENDANTS));
                    for selector in &list.selectors {
                        self.record_complex(selector, direction);
                    }
                }
                // A fact inside a `:has()` argument reaches the anchor: an ancestor
                // for descendant/child arguments, a previous sibling for `:has(+ x)`.
                PseudoClass::Has(relatives) => {
                    for relative in relatives {
                        let anchor = match relative.leading {
                            Combinator::NextSibling | Combinator::SubsequentSibling => {
                                Directions::PREV_SIBLINGS
                            }
                            _ => Directions::ANCESTORS,
                        };
                        self.record_complex(
                            &relative.selector,
                            direction.union(anchor).union(Directions::ANCESTORS),
                        );
                    }
                }
                other if is_state_dependent(other) => {
                    self.state_dependent = self.state_dependent.union(direction);
                }
                // Structural pseudo-classes change with the tree shape, which the
                // caller handles by restyling the parent's subtree on child edits.
                _ => {}
            }
        }
    }

    /// Directions a change to `id` can restyle.
    ///
    /// The lookups below are consumed by the restyle driver, the next increment of
    /// this work; until it lands they are exercised by the unit tests only.
    #[allow(dead_code)]
    pub(crate) fn for_id(&self, id: &str) -> Directions {
        self.by_id.get(id).copied().unwrap_or_default()
    }

    /// Directions a change to any class in `classes` can restyle.
    #[allow(dead_code)]
    pub(crate) fn for_classes<'a>(&self, classes: impl IntoIterator<Item = &'a str>) -> Directions {
        classes.into_iter().fold(Directions::NONE, |acc, class| {
            acc.union(self.by_class.get(class).copied().unwrap_or_default())
        })
    }

    /// Directions a change to the element named `tag` can restyle.
    #[allow(dead_code)]
    pub(crate) fn for_tag(&self, tag: &str) -> Directions {
        self.by_tag
            .get(&tag.to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }

    /// Directions a change to the attribute `name` can restyle.
    #[allow(dead_code)]
    pub(crate) fn for_attribute(&self, name: &str) -> Directions {
        self.by_attribute
            .get(&name.to_ascii_lowercase())
            .copied()
            .unwrap_or_default()
    }
}

fn merge(map: &mut HashMap<String, Directions>, key: &str, direction: Directions) {
    let entry = map.entry(key.to_owned()).or_default();
    *entry = entry.union(direction);
}

/// Pseudo-classes whose result depends on element state or attributes rather than
/// on the tree shape: any attribute change may flip them anywhere the selector
/// places them, so they widen [`InvalidationMap::state_dependent`].
fn is_state_dependent(pseudo: &PseudoClass) -> bool {
    matches!(
        pseudo,
        PseudoClass::Focus
            | PseudoClass::FocusVisible
            | PseudoClass::Hover
            | PseudoClass::Active
            | PseudoClass::Checked
            | PseudoClass::Disabled
            | PseudoClass::Enabled
            | PseudoClass::ReadOnly
            | PseudoClass::ReadWrite
            | PseudoClass::Required
            | PseudoClass::PlaceholderShown
            | PseudoClass::Modal
            | PseudoClass::Defined
            | PseudoClass::Link
            | PseudoClass::Visited
            | PseudoClass::Lang(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selector::parse_selectors;

    fn map_of(selector: &str) -> InvalidationMap {
        let mut map = InvalidationMap::default();
        for selector in &parse_selectors(selector).selectors {
            map.record(selector);
        }
        map
    }

    #[test]
    fn descendant_and_child_compounds_reach_descendants() {
        for selector in [".a .b", ".a > .b"] {
            let map = map_of(selector);
            assert!(
                map.for_classes(["a"]).contains(Directions::DESCENDANTS),
                "{selector}"
            );
            assert!(
                map.for_classes(["b"]).contains(Directions::SELF),
                "{selector}"
            );
        }
    }

    #[test]
    fn sibling_compounds_reach_later_siblings() {
        for selector in [".a + .b", ".a ~ .b"] {
            let map = map_of(selector);
            assert!(
                map.for_classes(["a"]).contains(Directions::LATER_SIBLINGS),
                "{selector}"
            );
            assert!(
                map.for_classes(["b"]).contains(Directions::SELF),
                "{selector}"
            );
        }
    }

    #[test]
    fn ids_tags_and_attributes_are_keyed() {
        let map = map_of("#main div[data-role] p");
        assert!(map.for_id("main").contains(Directions::DESCENDANTS));
        assert!(map.for_tag("div").contains(Directions::DESCENDANTS));
        assert!(
            map.for_tag("DIV").contains(Directions::DESCENDANTS),
            "tag keys fold case"
        );
        assert!(
            map.for_attribute("data-role")
                .contains(Directions::DESCENDANTS)
        );
        assert!(
            map.for_attribute("DATA-ROLE")
                .contains(Directions::DESCENDANTS)
        );
    }

    #[test]
    fn functional_pseudo_classes_inherit_the_compound_direction() {
        for selector in [":is(.a, #i) .b", ":where(.a) .b", ":not(.a) .b"] {
            let map = map_of(selector);
            assert!(
                map.for_classes(["a"]).contains(Directions::DESCENDANTS),
                "{selector}"
            );
        }
        let map = map_of(":is(.a, #i) .b");
        assert!(map.for_id("i").contains(Directions::DESCENDANTS));
    }

    #[test]
    fn has_arguments_reach_the_anchor() {
        let map = map_of("div:has(.x) .y");
        assert!(map.for_classes(["x"]).contains(Directions::ANCESTORS));
        let map = map_of("p:has(+ .x)");
        assert!(map.for_classes(["x"]).contains(Directions::PREV_SIBLINGS));
    }

    #[test]
    fn state_pseudo_classes_mark_the_direction_as_state_dependent() {
        let map = map_of(".a:hover .b");
        assert!(map.state_dependent.contains(Directions::DESCENDANTS));
        let map = map_of("input:checked + label");
        assert!(map.state_dependent.contains(Directions::LATER_SIBLINGS));
        let map = map_of("p:first-child");
        assert!(
            map.state_dependent.is_empty(),
            "structural pseudo-classes are not state"
        );
    }

    #[test]
    fn keyless_selectors_land_in_the_slow_set() {
        let map = map_of("* .b");
        assert!(!map.slow.is_empty());
        let map = map_of(".a .b");
        assert!(map.slow.is_empty());
    }
}
