//! Element-replacement restyle equivalence (split from `restyle_tests`
//! for the per-file size cap).

use super::*;

#[test]
fn element_replacement_matches_a_cold_pass() {
    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", vec![]);
    let body = doc.create_element(Namespace::Html, "body", vec![]);
    let old = doc.create_element(
        Namespace::Html,
        "span",
        vec![
            Attribute::new("data-role", "icon"),
            Attribute::new("class", "icon"),
        ],
    );
    let sibling = doc.create_element(Namespace::Html, "p", vec![Attribute::new("class", "sib")]);
    doc.append_child(doc.root(), html);
    doc.append_child(html, body);
    doc.append_child(body, old);
    doc.append_child(body, sibling);

    // Tag, sibling-combinator and attribute-dependent effects all change when the
    // span becomes an img without the data-role attribute.
    let collection = collection_with(
        "span { color: rgb(255, 0, 0); } img { color: rgb(0, 0, 255); } \
         span + p { margin-left: 10px; } img + p { margin-left: 20px; } \
         [data-role] + p { padding-left: 5px; }",
    );
    let (mut styles, mut pseudos) = cold(&doc, &collection);

    let image = doc.create_element(
        Namespace::Html,
        "img",
        vec![Attribute::new("src", "data:image/svg+xml;base64,AA==")],
    );
    doc.insert_before(old, image);
    doc.remove_subtree(old);
    let mut damage = RestyleDamage::default();
    damage.element_replaced(
        &collection,
        image,
        "span",
        "img",
        &["data-role".to_owned(), "class".to_owned(), "src".to_owned()],
    );
    let stats = restyle_document(&doc, &collection, &mut styles, &mut pseudos, &damage);
    assert!(
        stats.dirty_roots >= 1,
        "the replacement must mark the new element and affected siblings: {stats:?}"
    );
    // The replaced span's subtree entries are detached and must not leak into the
    // comparison (the pipeline purges them before finalize).
    styles.retain(|node, _| doc.try_node(*node).is_some());
    pseudos.retain(|(node, _), _| doc.try_node(*node).is_some());

    let (cold_styles, cold_pseudos) = cold(&doc, &collection);
    assert_eq!(
        styles, cold_styles,
        "incremental replacement must match a cold pass"
    );
    assert_eq!(pseudos, cold_pseudos);
}
