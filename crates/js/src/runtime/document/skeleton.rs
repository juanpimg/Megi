//! Document element materialisation (WHATWG HTML §13.2.3, DOM §4.4).
//!
//! A browser document is never rootless: `about:blank`, a document created by
//! `document.implementation`, and every document the engine hands to a realm
//! already has `<html>`, `<head>` and `<body>`. Megi hands realms documents that
//! can still be empty (a runtime built before the tree is moved in), and the
//! `documentElement` accessor used to answer `null` for them — which turns a
//! library feature probe such as `'ontouchstart' in document.documentElement`
//! into `TypeError: right-hand side of 'in' should be an object, got \`object\``
//! and aborts the whole bundle (Wikipedia's ReferenceTooltips does exactly that,
//! and MediaWiki's `addScript` then dies on a null `document.head`).
//!
//! The tree builder reuses an existing `<html>` element, so materialising the
//! skeleton early is also what keeps a later `document.write` from producing a
//! second root.

use megi_core::{Document, Namespace, NodeId};

/// Returns the document's `<html>` element, creating the skeleton when absent.
pub(crate) fn ensure_document_element(document: &mut Document) -> NodeId {
    if let Some(root) = document.document_element() {
        return root;
    }
    let html = document.create_element(Namespace::Html, "html".to_owned(), Vec::new());
    let root = document.root();
    document.append_child(root, html);
    for name in ["head", "body"] {
        let child = document.create_element(Namespace::Html, name.to_owned(), Vec::new());
        document.append_child(html, child);
    }
    html
}
