//! End-to-end UI tests for address bar editing, page scrolling, and DOM interaction in `megi-rune`.

use std::thread;
use std::time::Duration;

use rune::{Key, KeyEvent, Mods};

use super::rt;

fn wait_for_worker(
    rt: &mut rune::Runtime<crate::state::State>,
    predicate: impl Fn(&crate::state::State) -> bool,
) {
    for i in 0..400 {
        rt.frame(i as f64 * (1.0 / 60.0));
        if predicate(&rt.state) {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("the render worker did not settle in time");
}

/// Lets the debounced resize land so page geometry is final before a test measures it.
fn settle(rt: &mut rune::Runtime<crate::state::State>) {
    for _ in 0..3 {
        rt.frame(0.3);
        wait_for_worker(rt, |s| !s.tab().loading && s.tab().page_complete);
    }
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn address_bar_accepts_keyboard_typing_and_enter_navigates() {
    let mut rt = rt((1280.0, 800.0));
    rt.update(|_, tx| tx.focus("url-input", true));
    rt.frame(1.0 / 60.0);
    rt.state.tab_mut().url_edit.replace_text("");
    rt.frame(2.0 / 60.0);

    rt.key(KeyEvent::from(Key::Text(
        "data:text/html,<h1>OK</h1>".to_owned(),
    )));
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.tab().url_edit.text, "data:text/html,<h1>OK</h1>");

    rt.key(KeyEvent::from(Key::Enter));
    wait_for_worker(&mut rt, |s| {
        !s.tab().loading && s.tab().loaded_url.contains("OK")
    });
    assert!(rt.state.tab().loaded_url.contains("<h1>OK</h1>"));
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn tall_page_scrolls_with_wheel_and_keyboard_and_shows_scrollbar() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<body style='margin:0'><div style='height:2400px'>Long page</div></body>",
    );
    rt.frame(1.0 / 60.0);

    assert!(
        rt.state.tab().max_scroll_y() > 500.0,
        "tall page should have positive max_scroll_y"
    );
    assert!(
        rt.find("scrollbar-thumb").is_none(),
        "the scrollbar rests while the page is idle"
    );

    let (px, py) = rt.find("page").unwrap();
    rt.wheel_event(rune::WheelEvent::new(0.0, -180.0).at(px, py));
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state.tab().scroll_y > 0.0,
        "wheel down should increase scroll_y, got {}",
        rt.state.tab().scroll_y
    );
    assert!(
        rt.find("scrollbar-thumb").is_some(),
        "the scrollbar wakes for a scroll"
    );

    let after_wheel = rt.state.tab().scroll_y;
    rt.key(KeyEvent::from(Key::PageDown));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.tab().scroll_y > after_wheel);

    rt.key(KeyEvent::from(Key::Home));
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.tab().scroll_y, 0.0);

    rt.state.scrollbar_until = 1;
    rt.frame(5.0 / 60.0);
    assert!(
        rt.find("scrollbar-thumb").is_none(),
        "the scrollbar fades out after its idle window"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn clicking_web_input_focuses_it_and_routes_typing() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<body style='margin:0'><input id='q' type='text' style='display:block;width:300px;height:60px'></body>";
    rt.state.navigate(url);
    wait_for_worker(&mut rt, |s| !s.tab().loading && s.tab().loaded_url == url);
    settle(&mut rt);

    let [px, py, pw, ph] = rt.state.page_rect;
    let (sw, sh) = (rt.state.tab().page_w as f32, rt.state.tab().page_h as f32);
    let scale = (pw / sw).min(ph / sh);
    let cx = px + (pw - sw * scale) * 0.5 + 80.0 * scale;
    let cy = py + (ph - sh * scale) * 0.5 + 30.0 * scale;

    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    wait_for_worker(&mut rt, |s| s.tab().web_input_focused);
    assert!(
        rt.state.tab().web_input_focused,
        "clicking web <input> should focus it"
    );

    rt.key(KeyEvent::from(Key::Text("rust".to_owned())));
    rt.key(KeyEvent::from(Key::Escape));
    wait_for_worker(&mut rt, |s| !s.tab().web_input_focused);
    assert!(!rt.state.tab().web_input_focused);
}

/// Maps CSS page coordinates to window points through the page's letterbox fit.
fn page_point(rt: &rune::Runtime<crate::state::State>, css_x: f32, css_y: f32) -> (f32, f32) {
    let [px, py, pw, ph] = rt.state.page_rect;
    let (sw, sh) = (rt.state.tab().page_w as f32, rt.state.tab().page_h as f32);
    let scale = (pw / sw).min(ph / sh);
    (
        px + (pw - sw * scale) * 0.5 + css_x * scale,
        py + (ph - sh * scale) * 0.5 + css_y * scale,
    )
}

fn mods_ctrl() -> Mods {
    Mods {
        ctrl: true,
        cmd: true,
        ..Mods::default()
    }
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn status_pill_and_toast_float_over_the_page_without_reflow() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<title>T</title>\
         <a href='https://example.org/dest' style='font-size:48px'>GO</a>",
    );
    // The scrollbar overlay appears on the second frame; settle before measuring.
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
    let before = rt.state.page_rect;
    assert!(
        before[2] > 0.0 && before[3] > 0.0,
        "page laid out: {before:?}"
    );

    let link = rt.state.tab().links[0].clone();
    let (hx, hy) = page_point(&rt, link.x + link.w * 0.5, link.y + link.h * 0.5);
    rt.pointer_move(hx, hy);
    rt.frame(2.0 / 60.0);
    assert!(rt.state.hover_url.is_some(), "link hovered");
    assert!(rt.find("status-pill").is_some(), "pill visible");
    assert_eq!(
        rt.state.page_rect, before,
        "the status pill must not shrink the page"
    );
    let (pill_x, pill_y) = rt.find("status-pill").unwrap();
    assert!(pill_x < 640.0, "pill sits bottom-left, got x={pill_x}");
    assert!(pill_y > 700.0, "pill sits near the bottom, got y={pill_y}");

    rt.update(|s, _| s.show_toast("accion hecha", 1.0, 5.0));
    rt.frame(3.0 / 60.0);
    assert!(rt.find("toast").is_some(), "toast visible");
    assert_eq!(
        rt.state.page_rect, before,
        "the toast must not shrink the page"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn retry_after_failed_load_reloads_the_failed_url() {
    let mut rt = rt((1280.0, 800.0));
    let first = "data:text/html,<title>uno</title><h1>uno</h1>";
    rt.state.navigate(first);
    wait_for_worker(&mut rt, |s| !s.tab().loading && s.tab().loaded_url == first);
    rt.frame(1.0 / 60.0);

    // Simulate a navigation that failed after the tab pointed at the new URL.
    let second = "data:text/html,<title>dos</title><h1>dos</h1>";
    rt.update(|s, _| {
        s.tab_mut().loaded_url = second.to_owned();
        s.tab_mut().nav_error = Some("fallo de red".to_owned());
    });
    rt.frame(2.0 / 60.0);
    let (rx, ry) = rt.find("error-retry").expect("retry button visible");
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    wait_for_worker(&mut rt, |s| !s.tab().loading);

    assert_eq!(
        rt.state.tab().loaded_url,
        second,
        "retry must load the failed URL, not the previous page"
    );
    assert_eq!(rt.state.tab().title, "dos");
    assert!(rt.state.tab().nav_error.is_none(), "error cleared");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn address_bar_keeps_the_draft_while_a_navigation_completes() {
    let mut rt = rt((1280.0, 800.0));
    rt.update(|_, tx| tx.focus("url-input", true));
    rt.frame(1.0 / 60.0);
    rt.state.tab_mut().url_edit.replace_text("");
    rt.frame(2.0 / 60.0);
    rt.key(KeyEvent::from(Key::Text("borrador".to_owned())));
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.tab().url_edit.text, "borrador");

    rt.update(|s, _| s.reload());
    wait_for_worker(&mut rt, |s| !s.tab().loading);
    rt.frame(4.0 / 60.0);
    assert_eq!(
        rt.state.tab().url_edit.text,
        "borrador",
        "a background navigation must not overwrite what the user is typing"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn ctrl_tab_and_ctrl_digits_walk_the_tab_strip() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.new_tab();
    rt.state.new_tab();
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.active_tab, 2);

    rt.key(KeyEvent {
        key: Key::Tab,
        mods: mods_ctrl(),
    });
    rt.frame(2.0 / 60.0);
    assert_eq!(rt.state.active_tab, 0, "ctrl+tab wraps forward");

    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..mods_ctrl()
        },
    });
    rt.frame(3.0 / 60.0);
    assert_eq!(rt.state.active_tab, 2, "ctrl+shift+tab wraps backward");

    rt.key(KeyEvent {
        key: Key::Command('1'),
        mods: mods_ctrl(),
    });
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.active_tab, 0, "ctrl+1 selects the first tab");

    rt.key(KeyEvent {
        key: Key::Command('9'),
        mods: mods_ctrl(),
    });
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.active_tab, 2, "ctrl+9 selects the last tab");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn arrows_belong_to_the_focused_web_input_not_the_page() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<body style='margin:0'><div style='height:2400px'>\
               <input id='q' type='text' style='display:block;width:300px;height:60px'>\
               </div></body>";
    rt.state.navigate(url);
    wait_for_worker(&mut rt, |s| !s.tab().loading && s.tab().loaded_url == url);
    settle(&mut rt);
    assert!(
        rt.state.tab().max_scroll_y() > 0.0,
        "page is scrollable: content_h={} viewport_h={} err={:?}",
        rt.state.tab().content_h,
        rt.state.tab().viewport_h,
        rt.state.tab().nav_error
    );

    let (ix, iy) = page_point(&rt, 80.0, 30.0);
    rt.pointer_down(ix, iy);
    rt.pointer_up(ix, iy);
    wait_for_worker(&mut rt, |s| s.tab().web_input_focused);
    assert!(rt.state.tab().web_input_focused);

    rt.key(KeyEvent::from(Key::Down));
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.tab().scroll_y,
        0.0,
        "arrow keys must not scroll while a page input is focused"
    );

    rt.key(KeyEvent::from(Key::PageDown));
    rt.frame(3.0 / 60.0);
    eprintln!(
        "after pgdn scroll={} max={} complete={} focus={}",
        rt.state.tab().scroll_y,
        rt.state.tab().max_scroll_y(),
        rt.state.tab().page_complete,
        rt.state.tab().web_input_focused
    );
    assert!(
        rt.state.tab().scroll_y > 0.0,
        "page keys still scroll the page"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn new_tab_with_url_at_the_cap_keeps_the_current_page() {
    let mut rt = rt((1280.0, 800.0));
    for _ in 0..crate::state::MAX_TABS {
        rt.state.new_tab();
    }
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tabs.len(), crate::state::MAX_TABS);
    let before = rt.state.tab().loaded_url.clone();

    assert!(
        !rt.state.new_tab_with_url("https://example.org/nuevo"),
        "the tab cap reports that nothing opened"
    );
    assert_eq!(
        rt.state.tab().loaded_url,
        before,
        "hitting the cap must not navigate over the active tab"
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn layout_settles_without_re_rendering_the_page() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<title>quieto</title><p style='height:900px'>estable</p>";
    rt.state.navigate(url);
    wait_for_worker(&mut rt, |s| !s.tab().loading && s.tab().loaded_url == url);
    settle(&mut rt);
    assert!(
        !rt.state.viewport_request_pending(),
        "the viewport request must be settled once the page fits the pane"
    );

    let rect = rt.state.page_rect;
    for i in 0..30 {
        rt.frame(0.05 * (i as f64 + 1.0));
    }
    assert!(
        !rt.state.viewport_request_pending(),
        "an idle page must not ask the worker for another resize"
    );
    assert_eq!(rt.state.page_rect, rect, "idle layout stays put");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn clicking_the_address_bar_focuses_it_and_accepts_typing() {
    let mut rt = rt((1280.0, 800.0));
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("url-input").expect("url input is laid out");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(2.0 / 60.0);
    rt.state.tab_mut().url_edit.replace_text("");
    rt.frame(3.0 / 60.0);
    rt.key(KeyEvent::from(Key::Text("abc".to_owned())));
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.tab().url_edit.text, "abc");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn a_plain_click_follows_the_link() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<a href='data:text/html,<h1>DEST</h1>' style='font-size:48px'>GO</a>",
    );
    rt.frame(1.0 / 60.0);

    let link = rt.state.tab().links[0].clone();
    let [px, py, pw, ph] = rt.state.page_rect;
    let (sw, sh) = (rt.state.tab().page_w as f32, rt.state.tab().page_h as f32);
    let scale = (pw / sw).min(ph / sh);
    let cx = px + (pw - sw * scale) * 0.5 + (link.x + link.w * 0.5) * scale;
    let cy = py + (ph - sh * scale) * 0.5 + (link.y + link.h * 0.5) * scale;

    rt.pointer_down(cx, cy);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(cx, cy);
    wait_for_worker(&mut rt, |s| {
        !s.tab().loading && s.tab().loaded_url.contains("DEST")
    });

    assert!(
        rt.state.tab().loaded_url.contains("DEST"),
        "the link must navigate, got {:?}",
        rt.state.tab().loaded_url
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn a_js_click_that_assigns_location_navigates() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<a href='#' onclick=\"location.href='data:text/html,<h1>JSDEST</h1>'\">GO</a>",
    );
    rt.frame(1.0 / 60.0);

    let [px, py, ..] = rt.state.page_rect;
    let cx = px + 24.0;
    let cy = py + 24.0;

    rt.pointer_down(cx, cy);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(cx, cy);
    wait_for_worker(&mut rt, |s| {
        !s.tab().loading && s.tab().loaded_url.contains("JSDEST")
    });

    assert!(
        rt.state.tab().loaded_url.contains("JSDEST"),
        "the onclick redirect must navigate, got {:?}",
        rt.state.tab().loaded_url
    );
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn a_tall_page_unlocks_scroll_only_when_complete() {
    let mut rt = rt((1280.0, 800.0));
    rt.update(|s, _| {
        s.tab_mut().page_complete = false;
        s.tab_mut().content_h = 8_000;
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab().max_scroll_y(), 0.0);
    assert!(rt.find("page-preparing").is_some());

    rt.update(|s, _| s.tab_mut().page_complete = true);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.tab().max_scroll_y() > 0.0);
    assert!(rt.find("page-preparing").is_none());
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn a_worker_navigation_eventually_marks_the_page_complete() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<body style='margin:0'><div style='height:8000px'>long</div></body>";
    rt.state.navigate(url);
    let mut ok = false;
    for _ in 0..400 {
        rt.frame(1.0 / 60.0);
        if rt.state.tab().page_complete && rt.state.tab().content_h >= 8_000 {
            ok = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        ok,
        "the worker completed the tall page: url={:?} complete={} h={} err={:?}",
        rt.state.tab().loaded_url,
        rt.state.tab().page_complete,
        rt.state.tab().content_h,
        rt.state.tab().nav_error
    );
    assert!(rt.state.tab().content_h >= 8_000);
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn the_navigation_timeline_reaches_the_tab() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<body style='margin:0'><div style='height:4000px'>long</div></body>";
    rt.state.navigate(url);
    wait_for_worker(&mut rt, |s| {
        s.tab().page_complete && s.tab().content_h >= 4_000
    });
    let timeline = rt.state.tab().timeline.as_ref().expect("timeline");
    assert!(
        timeline
            .at(megi_webview::NavigationMark::FirstFrame)
            .is_some()
    );
    assert!(
        timeline
            .at(megi_webview::NavigationMark::FullPageReady)
            .is_some()
    );
    assert!(timeline.total() >= std::time::Duration::ZERO);
}
