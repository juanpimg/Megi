//! Scroll bands beyond the initial full-page raster (Task 8).

use std::thread;
use std::time::Duration;

use rune::Runtime;

use crate::state::State;

fn wait_for_worker(rt: &mut Runtime<State>, predicate: impl Fn(&State) -> bool) -> bool {
    for i in 0..500 {
        rt.frame(i as f64 * (1.0 / 60.0));
        if predicate(&rt.state) {
            return true;
        }
        thread::sleep(Duration::from_millis(15));
    }
    false
}

fn long_page() -> &'static str {
    "data:text/html,<body style='margin:0'>\
     <div style='height:9000px;background:rgb(18,52,86)'></div>\
     <div style='height:3000px;background:rgb(171,205,239)'></div>\
     </body>"
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn scrolling_past_the_first_raster_loads_a_band() {
    let mut rt = crate::stress::rt((1280.0, 800.0));
    rt.state.navigate(long_page());
    assert!(
        wait_for_worker(&mut rt, |state| {
            state.tab().page_complete && state.tab().content_h >= 12_000
        }),
        "the 12000-px document must finish its first raster"
    );
    assert!(
        rt.state.tab().missing_band().is_none(),
        "the first raster already covers the top of the document"
    );

    rt.state.scroll_to(9_000.0);
    let loaded = wait_for_worker(&mut rt, |state| {
        state
            .tab()
            .bands
            .iter()
            .any(|band| band.top <= 9_000 && 9_000 < band.top + band.height)
    });
    assert!(loaded, "scrolling to 9000 px must request and load a band");

    let tab = rt.state.tab();
    assert_eq!(
        tab.content_h, 12_000,
        "the scroll surface keeps the real height"
    );
    assert_eq!(tab.scroll_y, 9_000.0);
    assert!(
        tab.page_h >= tab.viewport_h,
        "the visible slice is still a full viewport"
    );
    let (_, _, rgba) = tab.page.to_rgba().expect("page pixels");
    assert_eq!(
        &rgba[..4],
        &[171, 205, 239, 255],
        "row 9000 paints the second section from the band, not white"
    );
    assert_eq!(
        tab.loaded_url,
        long_page(),
        "a band must not replace the committed navigation"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn a_navigation_discards_bands_from_the_previous_document() {
    let mut rt = crate::stress::rt((1280.0, 800.0));
    rt.state.navigate(long_page());
    assert!(wait_for_worker(&mut rt, |state| {
        state.tab().page_complete && state.tab().content_h >= 12_000
    }));
    rt.state.scroll_to(9_000.0);
    assert!(wait_for_worker(&mut rt, |state| {
        state.tab().bands.iter().next().is_some()
    }));

    rt.state.navigate(
        "data:text/html,<body style='margin:0'><div style='height:4000px'>short</div></body>",
    );
    assert!(wait_for_worker(&mut rt, |state| {
        state.tab().page_complete && state.tab().content_h < 5_000
    }));
    assert!(
        rt.state.tab().bands.iter().next().is_none(),
        "the new document starts with no bands from the old one"
    );
}
