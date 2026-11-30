//! CSS Cascading 4 §6.4.3–§6.4.4: `@import` `layer()` and `supports()` conditions.

use megi_css::parser::parse_stylesheet;
use megi_css::{Origin, StyleCollection};

#[test]
fn import_parses_layer_and_supports_conditions() {
    let sheet =
        parse_stylesheet("@import url(\"reset.css\") layer(reset) supports(display: grid) screen;");
    let import = sheet.imports.first().expect("import must parse");
    assert_eq!(import.url, "reset.css");
    assert_eq!(import.layer, Some(vec!["reset".to_owned()]));
    assert!(import.supports.is_some(), "supports condition must be kept");
    assert_eq!(
        import.media,
        megi_css::media::parse_media_query_list("screen")
    );
}

#[test]
fn anonymous_layer_keyword_is_represented_as_an_empty_path() {
    let sheet = parse_stylesheet("@import url(\"a.css\") layer;");
    let import = sheet.imports.first().expect("import must parse");
    assert_eq!(import.layer, Some(Vec::new()));
    assert!(import.supports.is_none());
}

#[test]
fn import_with_layer_joins_that_layer_in_the_cascade() {
    let imported = parse_stylesheet("p { color: red; }");
    let sheet = parse_stylesheet("@import url(\"a.css\") layer(reset);");
    let import = &sheet.imports[0];
    let mut collection = StyleCollection::new();
    assert!(collection.add_import_stylesheet(import, &imported, Origin::Author));
    assert_eq!(collection.rules.len(), 1);
    let rank = collection
        .layer_rank(&["reset".to_owned()])
        .expect("layer must be registered");
    assert_eq!(collection.rules[0].layer_rank, rank);
}

#[test]
fn import_supports_condition_gates_the_stylesheet() {
    let imported = parse_stylesheet("p { color: red; }");
    let unsupported = parse_stylesheet("@import url(\"a.css\") supports(width: bananas);");
    let mut collection = StyleCollection::new();
    assert!(!collection.add_import_stylesheet(&unsupported.imports[0], &imported, Origin::Author));
    assert!(collection.rules.is_empty());

    let supported = parse_stylesheet("@import url(\"a.css\") supports(display: grid);");
    assert!(collection.add_import_stylesheet(&supported.imports[0], &imported, Origin::Author));
    assert_eq!(collection.rules.len(), 1);
}
