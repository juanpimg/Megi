//! End-to-end UI tests for address bar editing, page scrolling, and DOM interaction in `megi-rune`.

use std::thread;
use std::time::Duration;

use rune::{Key, KeyEvent};

use super::rt;

fn wait_for_worker(
    rt: &mut rune::Runtime<crate::state::State>,
    predicate: impl Fn(&crate::state::State) -> bool,
) {
    for i in 0..80 {
        rt.frame(i as f64 * (1.0 / 60.0));
        if predicate(&rt.state) {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
}

#[test]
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
    assert!(rt.find("scrollbar-thumb").is_some());

    let (px, py) = rt.find("page").unwrap();
    rt.wheel_event(rune::WheelEvent::new(0.0, -180.0).at(px, py));
    rt.frame(2.0 / 60.0);
    assert!(
        rt.state.tab().scroll_y > 0.0,
        "wheel down should increase scroll_y, got {}",
        rt.state.tab().scroll_y
    );

    let after_wheel = rt.state.tab().scroll_y;
    rt.key(KeyEvent::from(Key::PageDown));
    rt.frame(3.0 / 60.0);
    assert!(rt.state.tab().scroll_y > after_wheel);

    rt.key(KeyEvent::from(Key::Home));
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.tab().scroll_y, 0.0);
}

#[test]
fn clicking_web_input_focuses_it_and_routes_typing() {
    let mut rt = rt((1280.0, 800.0));
    let url = "data:text/html,<body style='margin:0'><input id='q' type='text' style='display:block;width:300px;height:60px'></body>";
    rt.state.navigate(url);
    wait_for_worker(&mut rt, |s| !s.tab().loading && s.tab().loaded_url == url);
    rt.frame(1.0 / 60.0);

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

#[test]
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
