//! Layout differences that only quirks-mode (`BackCompat`) documents depend on.
//!
//! When a page is parsed in quirks mode (no doctype, HTML 3.2, or an HTML 4.01
//! Transitional doctype without a system identifier), Chrome — like the table-based
//! browsers the mode emulates — ignores the top margin that the first in-flow block of
//! the body would collapse out of the page. In standards mode the same document is
//! shifted down by that margin.
//!
//! Measured against Chrome 157 on `tests/fixtures/real-sites/68k_news.html`
//! (`<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 3.2 Final//EN">`): Chrome paints
//! `body`/`center`/`h1` at y = 0 even though `getComputedStyle(h1).marginTop` is
//! `21.44px`; the same markup with `<!doctype html>` puts all three at 21.4375px.
//! A body margin is kept (a quirks page with `body{margin:20px 0}` paints its `h1` at
//! 20), and an author-declared margin on a non-first block still applies, so only the
//! collapsed-out descendant margin disappears.
//!
//! The rule is applied by zeroing the top margin of the boxes in the body's
//! first-child collapse chain. The body's own margin is part of the page margin and
//! stays; every later layout equation is unchanged, and standards-mode documents are
//! not touched at all.

use std::sync::Arc;

use megi_core::{Document, QuirksMode};
use megi_css::Length;

use crate::block::{collapses_with_first_child, is_block_level_replaced, is_in_flow};
use crate::box_tree::LayoutBox;

/// Drops the collapsed-out top margin of quirks-mode documents.
///
/// `root` is the box of the root element (`<html>`); its body child anchors the
/// first-child collapse chain. Documents in standards or limited-quirks mode are
/// untouched.
pub(crate) fn drop_first_block_top_margin(root: &mut LayoutBox, doc: &Document) {
    if doc.quirks_mode != QuirksMode::Quirks {
        return;
    }
    let Some(body) = root
        .children
        .iter()
        .position(|child| is_element_named(child, doc, "body"))
    else {
        return;
    };

    // Collect the child indices from the body down to the last box that still
    // collapses with its first in-flow block child.
    let mut chain = vec![body];
    loop {
        let current = box_at(&root.children, &chain);
        if !collapses_with_first_child(current) {
            break;
        }
        let Some(position) = current.children.iter().position(|child| {
            (child.is_block() || is_block_level_replaced(child)) && is_in_flow(child)
        }) else {
            break;
        };
        chain.push(position);
    }

    if chain.len() > 1 {
        drop_top_margin(&mut root.children[body].children, &chain[1..]);
    }
}

/// Zeroes the top margin of the box reached by `path` below `children`.
fn drop_top_margin(children: &mut [LayoutBox], path: &[usize]) {
    let Some(child) = children.get_mut(path[0]) else {
        return;
    };
    if path.len() > 1 {
        drop_top_margin(&mut child.children, &path[1..]);
        return;
    }
    if let Some(style) = child.style.as_mut() {
        let style = Arc::make_mut(style);
        style.margin.top = Length::Px(0.0);
        style.calc_lengths.margin_top = None;
    }
}

fn is_element_named(layout_box: &LayoutBox, doc: &Document, name: &str) -> bool {
    layout_box.node_id().is_some_and(|node_id| {
        doc.try_node(node_id)
            .and_then(|node| node.as_element())
            .is_some_and(|element| element.local_name == name)
    })
}

fn box_at<'a>(children: &'a [LayoutBox], path: &[usize]) -> &'a LayoutBox {
    let mut node = &children[path[0]];
    for index in &path[1..] {
        node = &node.children[*index];
    }
    node
}
