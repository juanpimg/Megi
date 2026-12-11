//! Regression for #1013: a `width: 100%` wrapper inside an auto-sized flex item.
//!
//! Wikipedia's Vector 2022 tab bar is a `justify-content: space-between` flex row
//! whose two items each wrap their tabs in a `width: 100%` block. That percentage
//! is cyclic — its containing block is the very item whose size comes from its
//! content — so CSS Sizing 3 §5.2.1 makes it behave as `auto` while the intrinsic
//! size is computed. Resolving it against the flex line instead gave every item
//! the whole bar, `space-between` shrank both to half of it, and the tabs drifted
//! to the middle of the page (es.wikipedia.org: `x = 364` instead of `x = 24`).
//!
//! The fixture also covers the cross axis (CSS Flexbox 1 §9.4 step 4) and the
//! `height: 100%` twin (CSS 2.2 §10.5), so a fix cannot trade one axis for the
//! other. Expected numbers are the ones Chromium computes for the same document.

use std::path::PathBuf;

use megi_core::NodeId;
use megi_layout::LayoutBox;
use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

/// Three 60px tabs, so a content-sized item is 180px wide.
const TABS_WIDTH: f32 = 180.0;

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("tests/fixtures/render/flex_percentage_items.html")
}

fn render_fixture() -> RenderOutput {
    let options = RenderOptions {
        viewport: Viewport::new(1024, 768).expect("viewport"),
        ..RenderOptions::default()
    };
    let url = format!("file://{}", fixture_path().display());
    render_url(&url, &options).expect("render flex_percentage_items")
}

fn find_element_by_id(doc: &megi_core::Document, id: &str) -> NodeId {
    doc.descendants(doc.root())
        .find(|node| {
            doc.try_node(*node)
                .and_then(|node| node.as_element())
                .is_some_and(|element| {
                    element
                        .attributes
                        .iter()
                        .any(|attr| attr.local_name == "id" && attr.value_str() == id)
                })
        })
        .unwrap_or_else(|| panic!("element #{id}"))
}

fn find_box(root: &LayoutBox, id: NodeId) -> &LayoutBox {
    fn walk(node: &LayoutBox, id: NodeId) -> Option<&LayoutBox> {
        if node.node_id() == Some(id) && !node.is_pseudo {
            return Some(node);
        }
        node.children.iter().find_map(|child| walk(child, id))
    }
    walk(root, id).unwrap_or_else(|| panic!("layout box for {id:?}"))
}

#[test]
fn percentage_wrapper_does_not_inflate_row_flex_item() {
    let output = render_fixture();
    let left = find_element_by_id(&output.document, "item-left");
    let right = find_element_by_id(&output.document, "item-right");
    let wrapper = find_element_by_id(&output.document, "wrap-left");

    let left_box = find_box(&output.layout, left).dimensions.content;
    let right_box = find_box(&output.layout, right).dimensions.content;
    let wrapper_box = find_box(&output.layout, wrapper).dimensions.content;

    assert!(
        (left_box.width - TABS_WIDTH).abs() < 0.01,
        "left item must be content-sized ({TABS_WIDTH}px), got {left_box:?}"
    );
    assert_eq!(left_box.x, 0.0, "left item must start the line");
    assert!(
        (right_box.x - (800.0 - TABS_WIDTH)).abs() < 0.01,
        "space-between must push the right item to x=620, got {right_box:?}"
    );
    assert!(
        (wrapper_box.width - TABS_WIDTH).abs() < 0.01,
        "the percentage wrapper must match its item ({TABS_WIDTH}px), got {wrapper_box:?}"
    );
}

#[test]
fn percentage_wrapper_does_not_inflate_column_item_cross_size() {
    let output = render_fixture();
    let item = find_element_by_id(&output.document, "item-column");
    let item_box = find_box(&output.layout, item).dimensions.content;
    assert!(
        (item_box.width - TABS_WIDTH).abs() < 0.01,
        "a non-stretched column item must be content-sized on the cross axis, got {item_box:?}"
    );
}

#[test]
fn percentage_height_wrapper_keeps_auto_height_item() {
    let output = render_fixture();
    let item = find_element_by_id(&output.document, "item-cross");
    let wrapper = find_element_by_id(&output.document, "wrap-cross");
    let item_box = find_box(&output.layout, item).dimensions.content;
    let wrapper_box = find_box(&output.layout, wrapper).dimensions.content;
    assert!(
        (item_box.height - 20.0).abs() < 0.01,
        "the auto-height item must keep its 20px content height, got {item_box:?}"
    );
    assert!(
        (wrapper_box.height - 20.0).abs() < 0.01,
        "a cyclic percentage height behaves as auto, got {wrapper_box:?}"
    );
}
