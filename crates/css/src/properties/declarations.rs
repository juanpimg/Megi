//! The cascaded declarations of one element, indexed by property name.
//!
//! `ComputedStyle::compute` resolves every longhand, shorthand and mask property of an
//! element by name (CSS Cascading and Inheritance 4 §3). Each element only carries a
//! handful of declarations but asks for them ~100 times, so the slice of cascaded entries
//! is indexed once and every lookup is a hash probe instead of a scan.

use std::collections::HashMap;

use crate::hash::FastBuildHasher;
use crate::rule::Declaration;

/// Cascaded declarations of one element, indexed by property name.
pub(crate) struct Declarations<'a> {
    by_name: HashMap<&'a str, &'a Declaration, FastBuildHasher>,
}

impl<'a> Declarations<'a> {
    /// Indexes `entries`.
    ///
    /// The cascaded map already holds one declaration per property. A repeated name keeps the
    /// first declaration, matching the linear `find` this index replaced.
    pub(crate) fn new(entries: impl IntoIterator<Item = (&'a str, &'a Declaration)>) -> Self {
        let entries = entries.into_iter();
        let mut by_name = HashMap::with_capacity_and_hasher(entries.size_hint().0, FastBuildHasher);
        for (name, declaration) in entries {
            by_name.entry(name).or_insert(declaration);
        }
        Self { by_name }
    }

    /// The declaration that won `name`, if the element cascades one.
    pub(crate) fn get(&self, name: &str) -> Option<&'a Declaration> {
        self.by_name.get(name).copied()
    }

    /// Iterates the declarations in unspecified order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'a str, &'a Declaration)> + '_ {
        self.by_name
            .iter()
            .map(|(name, declaration)| (*name, *declaration))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declaration(name: &str, raw_value: &str) -> Declaration {
        Declaration {
            name: name.to_owned(),
            value: Vec::new(),
            important: false,
            raw_value: raw_value.to_owned(),
        }
    }

    #[test]
    fn lookup_by_name_finds_the_cascaded_declaration() {
        // CSS Cascading and Inheritance 4 §3: the cascaded value is the one the element asked for.
        let color = declaration("color", "red");
        let margin = declaration("margin-top", "4px");
        let entries = Declarations::new([("color", &color), ("margin-top", &margin)]);
        assert_eq!(
            entries.get("color").map(|d| d.raw_value.as_str()),
            Some("red")
        );
        assert_eq!(
            entries.get("margin-top").map(|d| d.raw_value.as_str()),
            Some("4px")
        );
        assert!(entries.get("border-top-width").is_none());
    }

    #[test]
    fn repeated_name_keeps_the_first_declaration() {
        let first = declaration("color", "red");
        let second = declaration("color", "blue");
        let entries = Declarations::new([("color", &first), ("color", &second)]);
        assert_eq!(
            entries.get("color").map(|d| d.raw_value.as_str()),
            Some("red")
        );
    }

    #[test]
    fn empty_index_has_no_declarations() {
        let entries = Declarations::new(std::iter::empty());
        assert!(entries.get("color").is_none());
        assert_eq!(entries.iter().count(), 0);
    }
}
