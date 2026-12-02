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

pub type PseudoStyles = HashMap<(NodeId, PseudoElement), crate::properties::ComputedStyle>;

pub const UNLAYERED_LAYER: u32 = u32::MAX;

/// Origin of a CSS declaration per W3C Cascading and Inheritance Level 4 §6.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    UserAgent,

    User,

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

#[derive(Clone, Debug, PartialEq)]
pub struct MatchedDeclaration<'a> {
    pub declaration: &'a Declaration,
    pub origin_importance: CascadeOriginImportance,

    pub layer_rank: u32,
    pub specificity: Specificity,
    pub source_order: u32,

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

    pub layer_rank: u32,
}

#[derive(Clone, Debug)]
pub struct ContainerRule {
    pub query: crate::container::ContainerQuery,
    pub rule: CompiledRule,
}

#[derive(Clone, Debug, Default)]
pub struct StyleCollection {
    pub rules: Vec<CompiledRule>,
    pub next_source_order: u32,

    pub media: MediaContext,

    pub container_rules: Vec<ContainerRule>,

    pub keyframes: Vec<crate::rule::KeyframesRule>,

    pub layers: Vec<Vec<String>>,

    pub(crate) layer_index: HashMap<Vec<String>, u32>,

    pub backdrop_rules: Vec<CompiledRule>,

    pub(crate) index: RuleIndex,

    pub(crate) has_revert_layer: bool,

    pub(crate) has_pseudo_rules: bool,

    pub(crate) has_animations: bool,

    pub(crate) has_transitions: bool,
}

mod presentational;
#[allow(unused_imports)]
pub(crate) use presentational::apply_presentational_hints;
#[allow(unused_imports)]
pub(crate) use presentational::presentational_declarations;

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
                    .and_then(crate::properties::Color::parse)
            {
                return Some(colour);
            }
            if visited
                && let Some(colour) = element
                    .get_attribute("vlink")
                    .and_then(crate::properties::Color::parse)
            {
                return Some(colour);
            }
            return element
                .get_attribute("link")
                .and_then(crate::properties::Color::parse);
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
                    .and_then(presentational_valign)
                {
                    return Some(valign);
                }
            }

            "table" => return None,
            _ => {}
        }
    }
    None
}
