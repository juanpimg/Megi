//! CSS Animations 1 §5: animated inherited properties must flow to descendants that
//! do not have a winning declaration of their own (#2331).

use megi_core::{Document, Namespace};
use megi_css::{
    Color, Origin, StyleCollection, apply_animations_to_styles, resolve_document_styles,
};

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

#[test]
fn animated_inherited_property_is_reinherited_into_descendants() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let parent = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, parent);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(parent, child);

    let css = "@keyframes theme { from { color: rgb(0, 0, 0) } to { color: rgb(255, 0, 0) } }
               div { color: black; animation: theme 1000ms linear; }";
    let mut styles = resolve_document_styles(&doc, Some(css));
    let mut collection = StyleCollection::new();
    collection.add_css(css, Origin::Author);
    apply_animations_to_styles(&doc, &mut styles, &collection, 500.0);

    let parent_color = styles[&parent].color;
    assert_ne!(parent_color, Color::BLACK, "parent must be mid-animation");
    assert_eq!(
        styles[&child].color, parent_color,
        "the child must inherit the animated colour"
    );
}

#[test]
fn a_child_with_its_own_declaration_keeps_it() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let parent = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, parent);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(parent, child);

    let css = "@keyframes theme { from { font-size: 10px } to { font-size: 20px } }
               div { animation: theme 1000ms linear; }
               span { font-size: 13px; }";
    let mut styles = resolve_document_styles(&doc, Some(css));
    let mut collection = StyleCollection::new();
    collection.add_css(css, Origin::Author);
    apply_animations_to_styles(&doc, &mut styles, &collection, 500.0);
    assert_eq!(styles[&child].font_size, 13.0, "own font-size wins");
    assert!(styles[&parent].font_size > 10.0);
}

#[test]
fn inherited_colour_follows_a_chain_of_undecorated_descendants() {
    let mut doc = Document::new();
    let root = doc.root();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    doc.append_child(root, html);
    let grandparent = doc.create_element(Namespace::Html, "div", vec![]);
    doc.append_child(html, grandparent);
    let parent = doc.create_element(Namespace::Html, "section", vec![]);
    doc.append_child(grandparent, parent);
    let child = doc.create_element(Namespace::Html, "span", vec![]);
    doc.append_child(parent, child);

    let css = "@keyframes theme { from { color: rgb(0, 0, 0) } to { color: rgb(0, 0, 255) } }
               #a { color: black; animation: theme 1000ms linear; }";
    let mut styles = resolve_document_styles(&doc, Some(&css.replace("#a", "div")));
    let mut collection = StyleCollection::new();
    collection.add_css(&css.replace("#a", "div"), Origin::Author);
    apply_animations_to_styles(&doc, &mut styles, &collection, 500.0);
    assert_eq!(styles[&parent].color, styles[&grandparent].color);
    assert_eq!(styles[&child].color, styles[&grandparent].color);
    assert!(styles[&grandparent].color.b > 0, "blue is rising at 50%");
}
