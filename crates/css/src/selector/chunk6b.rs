//! Slotted-selector tests moved from `chunk6` for the per-file size cap.

#[allow(unused_imports)]
use super::*;

#[cfg(test)]
mod slotted_tests {
    use super::*;
    use megi_core::{Attribute, Namespace, ShadowRootMode};

    #[allow(dead_code)]
    struct Fixture {
        doc: Document,
        html: NodeId,
        host: NodeId,
        slot: NodeId,
        span: NodeId,
        bold: NodeId,
    }

    fn fixture(mode: ShadowRootMode) -> Fixture {
        let mut doc = Document::new();
        let html = doc.create_element(Namespace::Html, "html", Vec::new());
        doc.append_child(doc.root(), html);
        let host = doc.create_element(Namespace::Html, "div", Vec::new());
        doc.append_child(html, host);
        let root = doc.attach_shadow(host, mode).unwrap();
        let slot = doc.create_element(
            Namespace::Html,
            "slot",
            vec![Attribute::new("class", "named")],
        );
        doc.append_child(root, slot);
        let span = doc.create_element(Namespace::Html, "span", Vec::new());
        let bold = doc.create_element(Namespace::Html, "b", Vec::new());
        doc.append_child(host, span);
        doc.append_child(host, bold);
        Fixture {
            doc,
            html,
            host,
            slot,
            span,
            bold,
        }
    }

    fn in_shadow(fixture: &Fixture) -> ShadowContextScope {
        ShadowContextScope::enter(ShadowContext {
            host: Some(fixture.host),
            slot: Some(fixture.slot),
        })
    }

    #[test]
    fn host_matches_only_inside_its_shadow_tree() {
        let fixture = fixture(ShadowRootMode::Open);
        {
            let _scope = in_shadow(&fixture);
            assert!(parse_selectors(":host").matches(&fixture.doc, fixture.host));
            assert!(!parse_selectors(":host").matches(&fixture.doc, fixture.span));
            // The host participates as an ancestor in complex selectors.
            assert!(parse_selectors(":host span").matches(&fixture.doc, fixture.span));
        }
        // Outside the shadow tree the host has no marker.
        assert!(!parse_selectors(":host").matches(&fixture.doc, fixture.host));
    }

    #[test]
    fn slotted_matches_inside_closed_shadow_trees() {
        // Style matching inside a closed root still sees the distribution,
        // even though the public assignedSlot getter hides it.
        let fixture = fixture(ShadowRootMode::Closed);
        assert!(fixture.doc.assigned_slot(fixture.span).is_none());
        let _scope = in_shadow(&fixture);
        assert!(parse_selectors("::slotted(span)").matches(&fixture.doc, fixture.span));
    }
}
