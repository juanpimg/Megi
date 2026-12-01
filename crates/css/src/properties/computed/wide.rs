//! CSS-wide keywords (`initial`, `inherit`, `unset`, `revert`) and their effect on
//! computed values (CSS Cascading and Inheritance 4 §7.3, #2323).

use super::*;

/// A CSS-wide keyword declaration value.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum WideKeyword {
    Initial,
    Inherit,
    Unset,
    /// `revert` / `revert-layer`: approximated by dropping the declaration.
    Revert,
}

/// Parses a declaration value that is a CSS-wide keyword (case-insensitive).
pub(crate) fn keyword(value: &str) -> Option<WideKeyword> {
    let value = value.trim();
    // Every CSS-wide keyword starts with `i`, `u` or `r`: reject the other 99.9% of
    // declaration values with a single byte test instead of lowercasing into a new `String`
    // on the hot per-declaration path.
    let keyword = match value.as_bytes().first()? | 0x20 {
        b'i' if value.eq_ignore_ascii_case("initial") => WideKeyword::Initial,
        b'i' if value.eq_ignore_ascii_case("inherit") => WideKeyword::Inherit,
        b'u' if value.eq_ignore_ascii_case("unset") => WideKeyword::Unset,
        b'r' if value.eq_ignore_ascii_case("revert")
            || value.eq_ignore_ascii_case("revert-layer") =>
        {
            WideKeyword::Revert
        }
        _ => return None,
    };
    Some(keyword)
}

/// Properties this engine computes by inheriting the parent's value.
///
/// `unset` and `inherit` on these need no explicit copy: dropping the declaration
/// already produces inheritance, and `initial` is the only keyword that must be
/// forced back to the initial value.
fn is_inherited(property: &str) -> bool {
    matches!(
        property,
        "color"
            | "font-family"
            | "font-size"
            | "font-style"
            | "font-weight"
            | "line-height"
            | "text-align"
            | "text-overflow"
            | "text-transform"
            | "white-space"
            | "word-spacing"
            | "letter-spacing"
            | "visibility"
            | "list-style-type"
            | "list-style-image"
            | "writing-mode"
            | "direction"
            | "unicode-bidi"
            | "text-shadow"
            | "column-count"
            | "border-collapse"
            | "border-spacing"
            | "caption-side"
            | "empty-cells"
    )
}

/// Per-property overrides that must run after the regular computation.
#[derive(Default)]
pub(crate) struct WideOverrides {
    initial: Vec<String>,
    inherit: Vec<String>,
}

/// Removes CSS-wide keyword declarations from `entries` and records the ones that
/// must be applied after the rest of the style is computed.
pub(crate) fn filter<'a>(
    entries: Vec<(&'a str, &'a Declaration)>,
    overrides: &mut WideOverrides,
) -> Vec<(&'a str, &'a Declaration)> {
    entries
        .into_iter()
        .filter(|(name, declaration)| {
            let Some(keyword) = keyword(&declaration.raw_value) else {
                return true;
            };
            match keyword {
                // `unset` is exactly the default computation: inherited properties
                // inherit and everything else starts from its initial value.
                WideKeyword::Unset => false,
                // Approximated by falling back to the lower cascade / initial value.
                WideKeyword::Revert => false,
                WideKeyword::Initial => {
                    if is_inherited(name) {
                        overrides.initial.push((*name).to_owned());
                    }
                    false
                }
                WideKeyword::Inherit => {
                    if !is_inherited(name) {
                        overrides.inherit.push((*name).to_owned());
                    }
                    false
                }
            }
        })
        .collect()
}

/// Target of the post-computation CSS-wide keyword overrides.
///
/// The trait lives here and is implemented next to `ComputedStyle` so the type's
/// module never points at this module (keeps the type out of a module cycle).
pub(crate) trait WideKeywordTarget {
    /// Reset `property` to its initial value.
    fn apply_initial(&mut self, property: &str);
    /// Copy `property` from `parent` (explicit `inherit`).
    fn apply_inherit(&mut self, parent: &Self, property: &str);
}

/// Applies the recorded overrides to a freshly computed style.
pub(crate) fn apply<T: WideKeywordTarget>(style: &mut T, parent: &T, overrides: &WideOverrides) {
    if overrides.initial.is_empty() && overrides.inherit.is_empty() {
        return;
    }
    for property in &overrides.initial {
        style.apply_initial(property);
    }
    for property in &overrides.inherit {
        style.apply_inherit(parent, property);
    }
}

/// Computes the `overflow` axes (CSS Overflow 3 §3). `overflow` mirrors the inline axis.
pub(crate) fn overflow_axes(entries: &Declarations<'_>) -> (Overflow, Overflow, Overflow) {
    let find = |name: &str| entries.get(name);
    let overflow_x = find("overflow-x")
        .and_then(|declaration| Overflow::parse(declaration.raw_value.trim()))
        .unwrap_or(Overflow::Visible);
    let overflow_y = find("overflow-y")
        .and_then(|declaration| Overflow::parse(declaration.raw_value.trim()))
        .unwrap_or(Overflow::Visible);
    (overflow_x, overflow_y, overflow_x)
}
