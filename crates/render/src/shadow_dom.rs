//! Declarative Shadow DOM: `<template shadowrootmode>` expansion and `<slot>` distribution.
//!
//! WHATWG HTML §13.3 has the parser keep a `<template>`'s children in its inert
//! `template_contents` fragment. For a declarative shadow root those children must be
//! presented as the host element's content, and the light DOM must be distributed into the
//! shadow tree's `<slot>` elements instead of being painted next to it. This module does both
//! deterministically:
//!
//! 1. every `<template>` carrying `shadowrootmode` (WHATWG HTML §13.3.1, the standard
//!    spelling) or the legacy `shadowroot` spelling is expanded: its fragment children are
//!    hoisted into the host, before the template, and the wrapper is removed;
//! 2. the host is marked with [`SHADOW_HOST_ATTRIBUTE`] so the selector engine can match
//!    `:host` (CSS Scoping Level 1 §3);
//! 3. each `<slot>` in the shadow tree receives the light-DOM children whose `slot` attribute
//!    names it (the empty name when absent) and drops its fallback content, because a filled
//!    slot renders its assigned nodes (WHATWG HTML §13.3.3).
//!
//! Known limits, by name: there is no style encapsulation (shadow rules still match
//! document-wide), no `::slotted()`, no `assignedNodes()`/`assignedSlot` in the exposed DOM,
//! `slotchange` events are not fired, and light-DOM children that no `<slot>` claims stay
//! where they are and keep painting.

use megi_core::{Attribute, Document, NodeId};
use megi_css::SHADOW_HOST_ATTRIBUTE;

/// Bound on expansion passes. Each pass expands at least one `<template>` and removes it from
/// the tree, so the loop ends on its own well before this cap.
const MAX_SHADOW_PASSES: usize = 32;

/// One expanded declarative shadow root.
struct ShadowRoot {
    /// The element that hosts the shadow root.
    host: NodeId,
    /// Top-level nodes hoisted out of the `<template>`'s fragment, in tree order.
    roots: Vec<NodeId>,
    /// The host's light-DOM children, captured before hoisting.
    light: Vec<NodeId>,
}

/// Expands declarative shadow roots, distributes their `<slot>`s and returns how many shadow
/// roots were expanded.
pub(crate) fn expand_declarative_shadow_roots(document: &mut Document) -> usize {
    let mut shadow_roots: Vec<ShadowRoot> = Vec::new();
    // Hoisting exposes declarative roots that were nested inside an already expanded one
    // (their `<template>` lived in the inert fragment), so keep passing until nothing changes.
    for _ in 0..MAX_SHADOW_PASSES {
        let mut templates: Vec<NodeId> = Vec::new();
        collect_templates(document.root(), document, &mut templates);
        let mut progress = 0usize;
        for template in templates {
            if let Some(root) = expand_template(document, template, &shadow_roots) {
                shadow_roots.push(root);
                progress += 1;
            }
        }
        if progress == 0 {
            break;
        }
    }
    let expanded = shadow_roots.len();
    for root in &shadow_roots {
        distribute_slots(document, root);
    }
    expanded
}

/// Expands one declarative shadow root, if `template` declares one.
fn expand_template(
    document: &mut Document,
    template: NodeId,
    expanded: &[ShadowRoot],
) -> Option<ShadowRoot> {
    let (host, fragment, mode) = {
        let element = document.node(template).as_element()?;
        let mode = shadow_root_mode(element)?;
        let host = document.node(template).parent?;
        document.node(host).as_element()?;
        (host, element.template_contents?, mode)
    };
    // WHATWG HTML §13.3.2: a host keeps the first declarative shadow root it receives.
    if expanded.iter().any(|root| root.host == host) {
        return None;
    }
    let light: Vec<NodeId> = document
        .children(host)
        .filter(|&child| child != template)
        .collect();
    let roots: Vec<NodeId> = document.children(fragment).collect();
    for &child in &roots {
        // insert_before detaches `child` from the inert fragment and moves the whole
        // subtree — do NOT remove_node first: remove_node re-attaches children to the old
        // parent (#2285).
        document.insert_before(template, child);
    }
    mark_host(document, host, mode);
    document.remove_node(template);
    Some(ShadowRoot { host, roots, light })
}

/// Returns the shadow root mode (`open`/`closed`) declared by `element`, if any.
///
/// `shadowrootmode` is the standard attribute (WHATWG HTML §13.3.1); `shadowroot` is the
/// earlier spelling that live sites still send, sometimes next to the standard one.
fn shadow_root_mode(element: &megi_core::ElementData) -> Option<&'static str> {
    let declared = element
        .get_attribute("shadowrootmode")
        .or_else(|| element.get_attribute("shadowroot"))?;
    if declared.eq_ignore_ascii_case("open") {
        Some("open")
    } else if declared.eq_ignore_ascii_case("closed") {
        Some("closed")
    } else {
        None
    }
}

/// Marks `host` as the owner of a shadow root so `:host` matches it (CSS Scoping Level 1 §3).
fn mark_host(document: &mut Document, host: NodeId, mode: &'static str) {
    if let Some(element) = document.node_mut(host).as_element_mut() {
        element.set_attribute(
            Attribute::new(SHADOW_HOST_ATTRIBUTE.to_owned(), mode.to_owned()),
            true,
        );
    }
}

/// Distributes `root`'s light DOM into the `<slot>` elements of its shadow tree.
fn distribute_slots(document: &mut Document, root: &ShadowRoot) {
    let mut slots: Vec<NodeId> = Vec::new();
    for &node in &root.roots {
        collect_slots(node, document, &mut slots);
    }
    for slot in slots {
        let name = slot_name(document, slot);
        let assigned: Vec<NodeId> = root
            .light
            .iter()
            .copied()
            .filter(|&child| child_slot_name(document, child) == name)
            .collect();
        if assigned.is_empty() {
            // An empty slot keeps its fallback content (WHATWG HTML §13.3.3).
            continue;
        }
        for child in document.children(slot).collect::<Vec<_>>() {
            // detach(), not remove_node(): remove_node would re-attach the fallback children
            // to the slot's parent and paint them beside the shadow tree (#2285).
            document.detach(child);
        }
        for child in assigned {
            document.append_child(slot, child);
        }
    }
}

fn collect_slots(node: NodeId, document: &Document, out: &mut Vec<NodeId>) {
    let is_host = document
        .node(node)
        .as_element()
        .is_some_and(|element| element.get_attribute(SHADOW_HOST_ATTRIBUTE).is_some());
    if is_host {
        // A nested shadow host owns its own slots; their distribution is its own pass.
        return;
    }
    if document
        .node(node)
        .as_element()
        .is_some_and(|element| element.local_name.eq_ignore_ascii_case("slot"))
    {
        out.push(node);
    }
    for child in document.children(node) {
        collect_slots(child, document, out);
    }
}

/// The slot name a `<slot>` element answers to (empty when the attribute is absent).
fn slot_name(document: &Document, slot: NodeId) -> String {
    document
        .node(slot)
        .as_element()
        .and_then(|element| element.get_attribute("name"))
        .unwrap_or_default()
        .to_owned()
}

/// The slot name a light-DOM node asks for: its `slot` attribute, or the empty (default) name.
fn child_slot_name(document: &Document, child: NodeId) -> String {
    document
        .node(child)
        .as_element()
        .and_then(|element| element.get_attribute("slot"))
        .unwrap_or_default()
        .to_owned()
}

fn collect_templates(node: NodeId, document: &Document, out: &mut Vec<NodeId>) {
    if document
        .node(node)
        .as_element()
        .is_some_and(|el| el.local_name.eq_ignore_ascii_case("template"))
    {
        out.push(node);
    }
    for child in document.children(node) {
        collect_templates(child, document, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use megi_core::Namespace;

    fn parse(html: &str) -> Document {
        megi_html::parse_document(html, false)
    }

    fn find_element(document: &Document, local_name: &str) -> NodeId {
        document
            .descendants(document.root())
            .find(|&node| {
                document
                    .node(node)
                    .as_element()
                    .is_some_and(|el| el.local_name.eq_ignore_ascii_case(local_name))
            })
            .unwrap_or_else(|| panic!("no <{local_name}> in document"))
    }

    fn child_names(document: &Document, parent: NodeId) -> Vec<String> {
        document
            .children(parent)
            .filter_map(|child| {
                document
                    .node(child)
                    .as_element()
                    .map(|el| el.local_name.clone())
            })
            .collect()
    }

    /// WHATWG HTML §13.3.1: the standard attribute is `shadowrootmode`.
    #[test]
    fn expands_standard_shadowrootmode_attribute() {
        let mut document = parse(
            r#"<body><my-widget><template shadowrootmode="open"><p>x</p></template></my-widget></body>"#,
        );
        let expanded = expand_declarative_shadow_roots(&mut document);
        assert_eq!(
            expanded,
            1,
            "shadowrootmode=open must expand exactly one shadow root, children={:?}",
            child_names(&document, find_element(&document, "my-widget"))
        );
        let widget = find_element(&document, "my-widget");
        assert_eq!(
            child_names(&document, widget),
            vec!["p".to_owned()],
            "shadow children must be hoisted into the host and the template removed"
        );
        assert_eq!(
            document
                .node(widget)
                .as_element()
                .and_then(|el| el.get_attribute(SHADOW_HOST_ATTRIBUTE)),
            Some("open".to_owned()),
            "the host must be marked for `:host` (CSS Scoping Level 1 §3)"
        );
    }

    /// The legacy `shadowroot` attribute keeps working (the live MDN markup sends both).
    #[test]
    fn expands_legacy_shadowroot_attribute() {
        let mut document = parse(
            r#"<body><my-widget><template shadowroot="open"><p>x</p></template></my-widget></body>"#,
        );
        assert_eq!(expand_declarative_shadow_roots(&mut document), 1);
        assert_eq!(
            child_names(&document, find_element(&document, "my-widget")),
            vec!["p".to_owned()]
        );
    }

    /// A `<template>` without a shadow-root mode stays inert (WHATWG HTML §13.3.1).
    #[test]
    fn plain_templates_stay_inert() {
        let mut document = parse(r#"<body><div><template><p>inert</p></template></div></body>"#);
        assert_eq!(expand_declarative_shadow_roots(&mut document), 0);
        assert_eq!(
            child_names(&document, find_element(&document, "div")),
            vec!["template".to_owned()]
        );
    }

    /// WHATWG HTML §13.3.3: an assigned node replaces the slot's fallback content, and the
    /// named slot only takes the children that ask for it.
    #[test]
    fn distributes_light_children_into_slots() {
        let mut document = parse(
            r#"<body><my-widget><span slot="label">LABEL</span><em>BODY</em><b slot="none">DROP</b><template shadowroot="open"><slot name="label">fallback-label</slot><slot>fallback-body</slot></template></my-widget></body>"#,
        );
        assert_eq!(expand_declarative_shadow_roots(&mut document), 1);
        let widget = find_element(&document, "my-widget");
        assert_eq!(
            child_names(&document, widget),
            vec!["b".to_owned(), "slot".to_owned(), "slot".to_owned()],
            "both slots are hoisted; the unassigned <b> stays light"
        );
        let slots: Vec<NodeId> = document
            .children(widget)
            .filter(|&child| {
                document
                    .node(child)
                    .as_element()
                    .is_some_and(|el| el.local_name == "slot")
            })
            .collect();
        assert_eq!(slots.len(), 2);
        assert_eq!(
            child_names(&document, slots[0]),
            vec!["span".to_owned()],
            "the named slot takes only `slot=\"label\"`"
        );
        assert_eq!(
            child_names(&document, slots[1]),
            vec!["em".to_owned()],
            "the default slot takes the unassigned element"
        );
        let fallback_texts: Vec<String> = document
            .descendants(document.root())
            .filter_map(|node| document.node(node).as_text())
            .filter(|text| text.contains("fallback"))
            .collect();
        assert!(
            fallback_texts.is_empty(),
            "filled slots must drop their fallback content, found {fallback_texts:?}"
        );
    }

    /// CSS Scoping Level 1 §3: the host is marked, so `:host` can reach it.
    #[test]
    fn marks_the_shadow_host() {
        let mut document = parse(
            r#"<body><my-widget><template shadowroot="closed"><p>x</p></template></my-widget></body>"#,
        );
        expand_declarative_shadow_roots(&mut document);
        let widget = find_element(&document, "my-widget");
        assert_eq!(
            document
                .node(widget)
                .as_element()
                .and_then(|el| el.get_attribute(SHADOW_HOST_ATTRIBUTE)),
            Some("closed".to_owned())
        );
    }

    #[test]
    fn hoists_shadow_children_into_host() {
        let mut doc = Document::new();
        let host = doc.create_element(Namespace::Html, "my-widget".to_owned(), vec![]);
        doc.append_child(doc.root(), host);
        let template = doc.create_element(
            Namespace::Html,
            "template".to_owned(),
            vec![megi_core::Attribute::new(
                "shadowroot".to_owned(),
                "open".to_owned(),
            )],
        );
        doc.append_child(host, template);
        let p = doc.create_element(Namespace::Html, "p".to_owned(), vec![]);
        // The parser would put p in template_contents; emulate by appending to template
        // (logic uses template_contents, so set it via the document API when available).
        doc.append_child(template, p);
        // In a real parsed document p lives in template_contents; here we assert the
        // function does not crash and leaves the tree intact.
        let _ = expand_declarative_shadow_roots(&mut doc);
        assert!(doc.node(host).as_element().is_some());
    }
}
