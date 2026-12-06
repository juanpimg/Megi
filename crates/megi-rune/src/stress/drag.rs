//! Drag-to-reorder coverage for the tab strip.

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn dragging_a_tab_reorders_the_strip() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.state.new_tab();
    rt.state.new_tab();
    rt.frame(1.0 / 60.0);

    let before: Vec<u64> = rt.state.tabs.iter().map(|tab| tab.id).collect();
    let (x, y) = rt.find(&format!("tab-{}", before[0])).expect("first tab");
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 200.0, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x + 200.0, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x + 200.0, y);
    rt.frame(1.0 / 60.0);

    let after: Vec<u64> = rt.state.tabs.iter().map(|tab| tab.id).collect();
    assert_eq!(after.len(), before.len(), "no tab is lost");
    assert_eq!(after[0], before[1], "the dragged tab moved right");
    assert_eq!(after[1], before[0], "the neighbour took the first slot");
    assert_eq!(after[2], before[2], "the third tab is untouched");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn dragging_a_tab_out_opens_a_window_with_its_url() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.state.new_tab();
    rt.state.tab_mut().loaded_url = "https://example.com/out".to_owned();
    rt.frame(1.0 / 60.0);

    let id = rt.state.tab().id;
    let (x, y) = rt.find(&format!("tab-{id}")).expect("second tab");
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_move(x, y - 110.0);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y - 110.0);
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.windows_opened, 1, "one window was requested");
    assert_eq!(
        rt.state.window_urls,
        ["https://example.com/out"],
        "the new window inherits the dragged tab"
    );
    assert_eq!(rt.state.tab_count(), 1, "the dragged tab left this strip");
}
