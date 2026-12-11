//! Per-lookup sharing checks: subject equality plus context/position proof.

use super::*;
use key::{ancestor_position_key, context_key, position_key};
use revalidate::revalidate;

/// Per-lookup inputs: subject hash plus the lazily computed ancestor-chain key.
pub(super) struct Lookup<'a> {
    pub(super) node: NodeId,
    pub(super) subject: u128,
    pub(super) state: u8,
    pub(super) parent_key: Option<u128>,
    projection: &'a ContextProjection,
    pub(super) context: Option<u128>,
    context_cache: &'a mut HashMap<NodeId, u128, FastBuildHasher>,
    ancestor_position_cache: &'a mut HashMap<NodeId, u128, FastBuildHasher>,
    position_cache: &'a mut HashMap<NodeId, Option<u128>, FastBuildHasher>,
}

impl<'a> Lookup<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        node: NodeId,
        subject: u128,
        state: u8,
        parent_key: Option<u128>,
        projection: &'a ContextProjection,
        context_cache: &'a mut HashMap<NodeId, u128, FastBuildHasher>,
        ancestor_position_cache: &'a mut HashMap<NodeId, u128, FastBuildHasher>,
        position_cache: &'a mut HashMap<NodeId, Option<u128>, FastBuildHasher>,
    ) -> Self {
        Self {
            node,
            subject,
            state,
            parent_key,
            projection,
            context: None,
            context_cache,
            ancestor_position_cache,
            position_cache,
        }
    }
}

impl Lookup<'_> {
    /// Ancestor-chain key of the node being resolved, computed at most once.
    fn context(&mut self, doc: &Document) -> u128 {
        *self
            .context
            .get_or_insert_with(|| context_key(doc, self.node, self.projection, self.context_cache))
    }

    /// Cached ancestor-position key of `node`; computed on first ancestor-positional compare.
    ///
    /// The cache must be the dedicated ancestor-position one: feeding the
    /// context cache here would answer with ancestor-subject context keys,
    /// which are equal for identical rows at different positions, and
    /// cross-parent sharing would then skip revalidating selectors whose
    /// positional pseudo-class sits on an ancestor (e.g. `tr:nth-child(even) td`).
    fn ancestor_positions(&mut self, doc: &Document, node: NodeId) -> u128 {
        if let Some(&key) = self.ancestor_position_cache.get(&node) {
            return key;
        }
        let ancestor_position_cache = &mut self.ancestor_position_cache;
        let position_cache = &mut self.position_cache;
        let key = ancestor_position_key(doc, node, ancestor_position_cache, position_cache);
        self.ancestor_position_cache.insert(node, key);
        key
    }

    /// Cached exact position of `node`; computed on first subject-positional compare.
    fn position(&mut self, doc: &Document, node: NodeId) -> Option<u128> {
        *self
            .position_cache
            .entry(node)
            .or_insert_with(|| position_key(doc, node))
    }
}

/// Whether `node`'s matching/cascade/compute inputs equal `entry`'s.
pub(super) fn can_share(
    doc: &Document,
    collection: &StyleCollection,
    entry: &SharingEntry,
    lookup: &mut Lookup<'_>,
    candidates: &[Candidate],
    context_matches: &mut std::collections::HashSet<(u32, u32, NodeId)>,
) -> bool {
    let trace = crate::cascade::profile::enabled();
    if trace {
        crate::cascade::profile::bump(&crate::cascade::profile::SHARE_PROBES, 1);
    }
    let candidate = entry.node;
    if lookup.node == candidate || entry.subject != lookup.subject || entry.state != lookup.state {
        return false;
    }
    let same_parent = doc.node(lookup.node).parent == doc.node(candidate).parent;
    if !same_parent {
        // Inheritance and ancestor context must agree before a record can cross
        // parents. Equal style keys mean equal computed parent styles (the style
        // cache already relies on that for its own hits). Shadow trees are
        // excluded: their selectors only match with the right origin installed,
        // which revalidation cannot reproduce here.
        if doc.has_shadow_roots() {
            return false;
        }
        let Some(key) = lookup.parent_key else {
            return false;
        };
        if entry.parent_key != Some(key) {
            return false;
        }
        if entry.shadowed
            || candidates.iter().any(|candidate| {
                collection
                    .rules
                    .get(candidate.rule as usize)
                    .is_some_and(|rule| rule.shadow.is_some())
            })
        {
            return false;
        }
    }
    let (Some(element), Some(other)) = (
        doc.node(lookup.node).as_element(),
        doc.node(candidate).as_element(),
    ) else {
        return false;
    };
    // Selectors read the element's name/namespace, its id and every attribute
    // (class, inline style, presentational hints, `data-megi-*` state, ...).
    if element.namespace != other.namespace || element.local_name != other.local_name {
        return false;
    }
    // An id makes the element a unique match target (Servo/Gecko never share ids).
    if element.get_attribute("id").is_some() || other.get_attribute("id").is_some() {
        return false;
    }
    if element.template_contents.is_some() || other.template_contents.is_some() {
        return false;
    }
    if element.attributes != other.attributes {
        return false;
    }
    // Modal dialogs also compute a `::backdrop` colour outside the record.
    if crate::state::is_modal(doc, lookup.node) || crate::state::is_modal(doc, candidate) {
        return false;
    }
    if trace {
        crate::cascade::profile::bump(&crate::cascade::profile::SHARE_STRONG, 1);
    }
    let node_context = if same_parent { 0 } else { lookup.context(doc) };
    let entry_context = if same_parent {
        0
    } else {
        match entry.context_key {
            Some(key) => key,
            None => context_key(doc, candidate, lookup.projection, lookup.context_cache),
        }
    };
    let same_ancestors = !same_parent && entry_context == node_context;
    let needs_ancestor_positions = !same_parent
        && (candidates
            .iter()
            .any(|candidate| candidate.risk == SharingRisk::AncestorPosition)
            || entry
                .context
                .iter()
                .any(|&(_, _, _, risk)| risk == SharingRisk::AncestorPosition));
    let same_ancestor_positions = if same_ancestors && needs_ancestor_positions {
        let node_positions = lookup.ancestor_positions(doc, lookup.node);
        let entry_positions = lookup.ancestor_positions(doc, candidate);
        node_positions == entry_positions
    } else {
        false
    };
    let same_position = if same_ancestors
        && candidates
            .iter()
            .any(|candidate| candidate.risk == SharingRisk::SubjectPosition)
    {
        let node_position = lookup.position(doc, lookup.node);
        let entry_position = lookup.position(doc, candidate);
        matches!(
            (node_position, entry_position),
            (Some(a), Some(b)) if a == b
        )
    } else {
        false
    };
    let reval_started = trace.then(std::time::Instant::now);
    let shared = revalidate(
        doc,
        collection,
        lookup.node,
        entry,
        candidates,
        same_parent,
        node_context,
        entry_context,
        same_position,
        same_ancestor_positions,
        context_matches,
    );
    if let Some(started) = reval_started {
        crate::cascade::profile::add(&crate::cascade::profile::SHARE_REVAL_NS, started.elapsed());
    }
    shared
}
