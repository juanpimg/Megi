//! Find-in-page: the shell highlights every occurrence of the query and needs
//! the painted rectangle of each one. WHATWG HTML has no spec for the UI; the
//! contract here is "one entry per occurrence, in reading order".

use megi_webview::{FindMatch, WebView, WebViewOptions};

fn page(markup: &str) -> WebView {
    let mut options = WebViewOptions::new(800, 600).expect("valid viewport");
    options.no_network = true;
    let mut view = WebView::new(options).expect("view");
    view.load(&format!("data:text/html,{markup}"))
        .expect("page");
    view
}

#[test]
fn every_occurrence_gets_a_rectangle_in_reading_order() {
    let view = page("<p>alpha beta</p><p>alpha gamma</p>");
    let matches: Vec<FindMatch> = view.find("alpha");
    assert_eq!(matches.len(), 2, "one entry per occurrence: {matches:?}");
    assert!(
        matches[0].rect.y < matches[1].rect.y,
        "reading order means the first match sits higher: {matches:?}"
    );
}

#[test]
fn the_search_ignores_case_and_reports_nothing_for_an_empty_query() {
    let view = page("<p>Alpha</p>");
    assert_eq!(view.find("alpha").len(), 1, "case-insensitive");
    assert!(view.find("").is_empty(), "an empty query matches nothing");
    assert!(
        view.find("zzz").is_empty(),
        "an absent query matches nothing"
    );
}

#[test]
fn occurrences_inside_one_text_node_each_get_a_rectangle() {
    let view = page("<p>alpha alpha alpha</p>");
    assert_eq!(view.find("alpha").len(), 3);
}

#[test]
fn whole_word_ignores_matches_inside_longer_words() {
    let view = page("<p>concatenate the cat here</p><p>cat.</p>");
    let loose = view.find("cat");
    let strict = view.find_whole_word("cat", true);
    assert!(
        loose.len() > strict.len(),
        "whole-word must drop the occurrence inside 'concatenate', got {} loose and {} strict",
        loose.len(),
        strict.len()
    );
    assert_eq!(strict.len(), 2, "both standalone words must still match");
}
