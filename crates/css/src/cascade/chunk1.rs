//! Sized submodule of the parent facade (verbatim move).

#[allow(unused_imports)]
use super::*;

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

/// Computed styles for generated pseudo-elements (`::before` / `::after`), keyed by
/// `(originating_element, pseudo_element)`.
pub type PseudoStyles = HashMap<(NodeId, PseudoElement), crate::properties::ComputedStyle>;

/// Layer rank for declarations that do not belong to any `@layer`. Normal unlayered
/// declarations outrank every layer; important unlayered declarations are the lowest
/// (the order is inverted for `!important`).
pub const UNLAYERED_LAYER: u32 = u32::MAX;

/// Origin of a CSS declaration per W3C Cascading and Inheritance Level 4 §6.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Browser default User-Agent stylesheet.
    UserAgent,
    /// User personal stylesheet or accessibility overrides.
    User,
    /// Author stylesheet (`<style>`, `<link>`, or `style="..."` attribute).
    Author,
}

/// Cascade precedence rank per W3C Cascading and Inheritance Level 4 §6.2, with the
/// presentational-hint tier inserted between UA normal and user normal (WHATWG HTML §15.2):
///
/// 1. User-Agent normal
/// 2. Presentational hint (`bgcolor`, `width`, ...)
/// 3. User normal
/// 4. Author normal
/// 5. Author `!important`
/// 6. User `!important`
/// 7. User-Agent `!important`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CascadeOriginImportance {
    UserAgentNormal = 0,
    PresentationalHint = 1,
    UserNormal = 2,
    AuthorNormal = 3,
    AuthorImportant = 4,
    UserImportant = 5,
    UserAgentImportant = 6,
}

impl CascadeOriginImportance {
    #[inline]
    pub fn new(origin: Origin, important: bool) -> Self {
        match (origin, important) {
            (Origin::UserAgent, false) => Self::UserAgentNormal,
            (Origin::User, false) => Self::UserNormal,
            (Origin::Author, false) => Self::AuthorNormal,
            (Origin::Author, true) => Self::AuthorImportant,
            (Origin::User, true) => Self::UserImportant,
            (Origin::UserAgent, true) => Self::UserAgentImportant,
        }
    }
}

/// A matched declaration along with its cascade priority metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedDeclaration<'a> {
    pub declaration: &'a Declaration,
    pub origin_importance: CascadeOriginImportance,
    /// Global cascade-layer rank (0 = first declared layer; [`UNLAYERED_LAYER`] = no layer).
    pub layer_rank: u32,
    pub specificity: Specificity,
    pub source_order: u32,
    /// Position of the declaration inside its rule (or inline block). Later declarations win
    /// over earlier ones with the same origin, importance, specificity and source order.
    pub declaration_order: u32,
}

impl<'a> Eq for MatchedDeclaration<'a> {}

impl<'a> PartialOrd for MatchedDeclaration<'a> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<'a> Ord for MatchedDeclaration<'a> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        let important = matches!(
            self.origin_importance,
            CascadeOriginImportance::AuthorImportant
                | CascadeOriginImportance::UserImportant
                | CascadeOriginImportance::UserAgentImportant
        );
        // Normal declarations: later layers win (unlayered is the implicit last layer).
        // Important declarations: the layer order is inverted.
        let layer_order = if important {
            other.layer_rank.cmp(&self.layer_rank)
        } else {
            self.layer_rank.cmp(&other.layer_rank)
        };
        self.origin_importance
            .cmp(&other.origin_importance)
            .then(layer_order)
            .then_with(|| self.specificity.cmp(&other.specificity))
            .then_with(|| self.source_order.cmp(&other.source_order))
            .then_with(|| self.declaration_order.cmp(&other.declaration_order))
    }
}

/// A compiled CSS rule with pre-parsed selectors and declarations for fast matching.
#[derive(Clone, Debug)]
pub struct CompiledRule {
    pub selectors: SelectorList,
    pub declarations: Vec<Declaration>,
    pub origin: Origin,
    pub source_order: u32,
    /// Cascade-layer rank (see [`UNLAYERED_LAYER`]).
    pub layer_rank: u32,
    /// Shadow tree origin when the rule comes from a shadow tree's stylesheet
    /// (CSS Scoping Level 1 §3); installed while matching.
    pub shadow: Option<crate::selector::ShadowContext>,
}

/// One compiled `@container` rule: query + nested style rule (selectors/declarations).
#[derive(Clone, Debug)]
pub struct ContainerRule {
    pub query: crate::container::ContainerQuery,
    pub rule: CompiledRule,
}

/// A collection of compiled stylesheets ready for cascade resolution.
#[derive(Clone, Debug, Default)]
pub struct StyleCollection {
    /// Compiled rules in source order. Mutate only through `add_stylesheet`/`add_css`; a direct
    /// mutation makes `index` stale, in which case resolution falls back to evaluating every
    /// rule (correct, just slower).
    pub rules: Vec<CompiledRule>,
    pub next_source_order: u32,
    /// Media environment used when compiling `@media` rules; set it before adding stylesheets.
    pub media: MediaContext,
    /// Compiled `@container` rules (added in source order; evaluated per node during the
    /// cascade against the nearest ancestor query container).
    pub container_rules: Vec<ContainerRule>,
    /// `@keyframes` rules in source order (the animation engine resolves them by name;
    /// later definitions win, as in the cascade).
    pub keyframes: Vec<crate::rule::KeyframesRule>,
    /// Declared cascade layers in first-appearance order (each path is relative: `["a","b"]`
    /// for `@layer a.b`). Anonymous layers get a unique `"<anonymous N>"` path segment.
    pub layers: Vec<Vec<String>>,
    /// Map from layer path to its global rank; used by `@layer` registration.
    pub(crate) layer_index: HashMap<Vec<String>, u32>,
    /// `::backdrop` rules compiled from stylesheets (applied to top-layer modal elements).
    pub backdrop_rules: Vec<CompiledRule>,
    /// Rule index by rightmost-compound key. Maintained by the `add_*` methods; if the public
    /// `rules` vector is mutated directly, resolution falls back to evaluating every rule.
    pub(crate) index: RuleIndex,
    /// Whether any compiled declaration uses the `revert-layer` value. When false (the
    /// common case) the per-element revert-layer scan is skipped entirely.
    pub(crate) has_revert_layer: bool,
    /// Whether any compiled selector targets a pseudo-element (`::before`/`::after`).
    pub(crate) has_pseudo_rules: bool,
    /// Whether any compiled rule declares an `animation*` property.
    pub(crate) has_animations: bool,
    /// Whether any compiled rule declares a `transition*` property.
    pub(crate) has_transitions: bool,
}

mod presentational;
mod presentational_direction;
mod presentational_values;
#[allow(unused_imports)]
pub(crate) use presentational::apply_presentational_hints;
#[allow(unused_imports)]
pub(crate) use presentational::presentational_declarations;

/// Resolves the colour of `node_id`'s nearest ancestor `<body>` legacy link hint.
///
/// `link` is the default for unvisited links, `vlink` applies to visited links and
/// `alink` while the link is active. Megi has no live browsing history, so the host
/// models those states with `data-megi-visited` / `data-megi-active` (the same
/// model used for `:visited` and `:active`); without them `link` applies.
pub(crate) fn body_link_color(doc: &Document, node_id: NodeId) -> Option<crate::properties::Color> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html {
            continue;
        }
        if element.local_name == "body" {
            let visited = crate::state::is_visited(doc, node_id);
            let active = crate::state::is_active(doc, node_id);
            if active
                && let Some(colour) = element
                    .get_attribute("alink")
                    .and_then(|v| crate::properties::Color::parse(&v))
            {
                return Some(colour);
            }
            if visited
                && let Some(colour) = element
                    .get_attribute("vlink")
                    .and_then(|v| crate::properties::Color::parse(&v))
            {
                return Some(colour);
            }
            return element
                .get_attribute("link")
                .and_then(|v| crate::properties::Color::parse(&v));
        }
    }
    None
}

/// Maps the legacy `valign` attribute of table parts to its `vertical-align` keyword.
///
/// WHATWG HTML §15.3.3 defines only `baseline`, `top`, `middle` and `bottom`
/// (ASCII case-insensitive); missing/unknown values produce no declaration, so the
/// UA default applies. The value is validated before being echoed into CSS text.
pub(crate) fn presentational_valign(value: &str) -> Option<&'static str> {
    let value = value.trim();
    if value.len() > 8 {
        return None;
    }
    match value.to_ascii_lowercase().as_str() {
        "baseline" => Some("baseline"),
        "top" => Some("top"),
        "middle" => Some("middle"),
        "bottom" => Some("bottom"),
        _ => None,
    }
}

/// Returns the `vertical-align` keyword of the nearest ancestor row or row group
/// carrying a valid `valign` attribute.
///
/// Mirrors [`cell_align_from_ancestor_row`]: the hint belongs to the carrying
/// element, and a cell resolves the ancestor hint explicitly because Megi resolves
/// hints per node. The walk stops at the enclosing `<table>`.
pub(crate) fn cell_valign_from_ancestor_row(
    doc: &Document,
    node_id: NodeId,
) -> Option<&'static str> {
    for ancestor in doc.ancestors(node_id) {
        let Some(node) = doc.try_node(ancestor) else {
            continue;
        };
        let Some(element) = node.as_element() else {
            continue;
        };
        if element.namespace != megi_core::Namespace::Html {
            continue;
        }
        match element.local_name.as_str() {
            "tr" | "thead" | "tbody" | "tfoot" => {
                if let Some(valign) = element
                    .get_attribute("valign")
                    .and_then(|v| presentational_valign(&v))
                {
                    return Some(valign);
                }
            }
            // Cells only inherit the hint from the table they belong to.
            "table" => return None,
            _ => {}
        }
    }
    None
}
