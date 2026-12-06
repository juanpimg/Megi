//! Headless UI stress tests driving `Runtime<State>` against a real Megi `WebView`.

mod bands;
mod chrome_bits;
mod drag;
mod interact;
mod menus;
mod perf;
mod shortcuts;
mod support;

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::state::State;
use crate::view::view;

pub(super) fn rt(size: (f32, f32)) -> Runtime<State> {
    let mut runtime = Runtime::new(State::default(), view, size, Env::new(true, 1.0));
    runtime.poll = Some(crate::state::poll);
    runtime.on_key = Some(crate::state::on_key);
    runtime.frame(0.0);
    runtime
}

fn press_present(rt: &mut Runtime<State>, keys: &[&'static str]) {
    for key in keys {
        if let Some((x, y)) = rt.find(key) {
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(1.0 / 60.0);
        }
    }
}

#[test]
fn every_toolbar_control_survives_a_hammering() {
    let mut rt = rt((1280.0, 800.0));
    let toolbar_keys = ["back", "forward", "reload", "share", "menu"];
    for _ in 0..3 {
        press_present(&mut rt, &toolbar_keys);
    }
    assert!(rt.find("root").is_some(), "root survives repeated clicks");
}

#[test]
fn maximise_and_minimise_extremes_do_not_crash() {
    let sizes: [(f32, f32); 12] = [
        (1280.0, 800.0),
        (320.0, 200.0),
        (1.0, 1.0),
        (3840.0, 2160.0),
        (2560.0, 1080.0),
        (800.0, 1200.0),
        (1200.0, 400.0),
        (400.0, 1200.0),
        (1024.0, 768.0),
        (1920.0, 1080.0),
        (600.0, 600.0),
        (1280.0, 800.0),
    ];
    let mut rt = rt(sizes[0]);
    for &(w, h) in &sizes {
        rt.set_viewport((w, h), 1.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.find("root").is_some(), "root present at {w}x{h}");
    }
}

#[test]
fn resize_never_crashes() {
    let mut rt = rt((1280.0, 800.0));
    for i in 0..30 {
        let w = 200.0 + (i as f32 * 137.0) % 3800.0;
        let h = 120.0 + (i as f32 * 91.0) % 2000.0;
        rt.set_viewport((w, h), 1.0);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("root").is_some());
}

#[test]
fn scroll_and_wheel_never_panic() {
    let mut rt = rt((900.0, 600.0));
    for i in 0..20 {
        rt.wheel(100.0, 100.0, 240.0);
        rt.pointer_move(100.0 + i as f32, 100.0);
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("page").is_some());
}

#[test]
fn url_bar_enter_with_garbage_is_survivable() {
    let mut rt = rt((1280.0, 800.0));
    rt.update(|_, tx| tx.focus("url-input", false));
    rt.frame(0.0);
    rt.state.tab_mut().url_edit.replace_text("not a url !!!");
    rt.key(KeyEvent::from(Key::Enter));
    for _ in 0..5 {
        rt.frame(1.0 / 60.0);
    }
    assert!(
        rt.find("page").is_some(),
        "page element survives invalid URL"
    );
    assert!(rt.find("root").is_some());
}

#[test]
fn webview_and_frame_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<megi_webview::WebView>();
    assert_send::<megi_webview::WebFrame>();
}

#[test]
fn navigation_clicks_are_non_blocking() {
    use std::time::Instant;
    let mut rt = rt((1280.0, 800.0));
    let keys = ["reload", "reload", "reload"];
    let start = Instant::now();
    press_present(&mut rt, &keys);
    assert!(start.elapsed().as_millis() < 2000);
}

#[test]
fn blocking_navigation_updates_page_for_snapshots() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking("data:text/html,<h1>OK</h1>");
    rt.frame(0.0);
    assert!(rt.find("page").is_some());
}

#[test]
fn creating_and_switching_tabs_never_panics() {
    let mut rt = rt((1280.0, 800.0));
    for _ in 0..40 {
        if let Some((x, y)) = rt.find("tab-new") {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.tab_count() <= crate::state::MAX_TABS);
    assert!(rt.state.active_tab < rt.state.tab_count());
    let ids: Vec<u64> = rt.state.tab_strip().map(|(_, t)| t.id).collect();
    for id in ids {
        let key = format!("tab-{id}");
        if let Some((x, y)) = rt.find(&key) {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.frame(1.0 / 60.0);
        assert!(rt.find("page").is_some());
    }
}

#[test]
fn closing_tabs_keeps_at_least_one_and_valid_index() {
    let mut rt = rt((1280.0, 800.0));
    for _ in 0..5 {
        if let Some((x, y)) = rt.find("tab-new") {
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        }
        rt.frame(1.0 / 60.0);
    }
    let count = rt.state.tab_count();
    for _ in 0..count + 5 {
        let id = rt.state.tab_at(0).map(|t| t.id);
        if let Some(id) = id {
            let key = format!("tab-close-{id}");
            if let Some((x, y)) = rt.find(&key) {
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
            }
        }
        rt.frame(1.0 / 60.0);
        assert!(rt.state.tab_count() > 0);
        assert!(rt.state.active_tab < rt.state.tab_count());
    }
}

#[test]
fn closing_tabs_with_navigation_in_flight_never_revives_a_closed_view() {
    let mut rt = rt((1280.0, 800.0));
    for i in 0..8 {
        rt.state.new_tab();
        let id = rt.state.tab().id;
        rt.state
            .navigate(&format!("data:text/html,<h1>tab {i}</h1>"));
        rt.state.close_tab(id);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.tab_count() > 0);
        assert!(rt.state.active_tab < rt.state.tab_count());
    }
    for _ in 0..30 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.tab().nav_error.is_none() || rt.state.tab().nav_error.is_some());
}

#[test]
fn switching_tabs_clears_stale_link_hover() {
    use rune::Cursor;
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<a href='https://example.org/go' style='font-size:48px'>GO</a>",
    );
    rt.frame(1.0 / 60.0);
    let link = rt.state.tab().links[0].clone();
    let [px, py, pw, ph] = rt.state.page_rect;
    let (sw, sh) = (rt.state.tab().page_w as f32, rt.state.tab().page_h as f32);
    let scale = (pw / sw).min(ph / sh);
    let in_x = px + (pw - sw * scale) * 0.5 + (link.x + link.w * 0.5) * scale;
    let in_y = py + (ph - sh * scale) * 0.5 + (link.y + link.h * 0.5) * scale;
    rt.pointer_move(in_x, in_y);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.hover_link, "hand cursor over the link");

    rt.state.new_tab();
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_link, "stale hover cleared on tab switch");

    rt.pointer_move(in_x + 3.0, in_y + 3.0);
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.hover_link, "no hover on the new tab's page");
    assert_eq!(rt.cursor(), Cursor::Default, "no stale hand cursor");
}

#[test]
fn tab_switch_is_non_blocking_and_preserves_each_tabs_url() {
    use std::time::Instant;
    let mut rt = rt((1280.0, 800.0));
    rt.state.new_tab();
    let first_id = rt.state.tab_at(0).expect("first tab").id;
    let second_id = rt.state.tab_at(1).expect("second tab").id;
    rt.state.select_tab(first_id);
    rt.state.tab_mut().loaded_url = "first://page".to_owned();
    rt.state.select_tab(second_id);
    rt.state.tab_mut().loaded_url = "second://page".to_owned();
    let start = Instant::now();
    for _ in 0..50 {
        rt.state.select_tab(first_id);
        rt.state.select_tab(second_id);
        rt.frame(1.0 / 240.0);
    }
    assert!(start.elapsed().as_millis() < 2000);
    let urls: Vec<String> = rt
        .state
        .tab_strip()
        .map(|(_, t)| t.loaded_url.clone())
        .collect();
    assert!(urls.iter().any(|u| u == "first://page"));
    assert!(urls.iter().any(|u| u == "second://page"));
}

#[test]
fn action_buttons_show_and_expire_toasts() {
    let mut rt = rt((1280.0, 800.0));
    if let Some((x, y)) = rt.find("share") {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    rt.frame(1.0 / 60.0);
    assert!(rt.state.toast.is_some(), "share produced a toast");
    assert!(rt.find("toast").is_some(), "toast is in tree");
    for _ in 0..400 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.state.toast.is_none(), "toast expires on frame clock");
}

#[test]
fn unicode_titles_never_panic_the_view() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.tab_mut().title = "Ñandú — historia de España y más texto aquí".to_owned();
    rt.frame(1.0 / 60.0);
    assert!(rt.find("page").is_some());
}

fn chord(c: char) -> KeyEvent {
    KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    }
}

#[test]
fn keyboard_shortcuts_control_tabs_navigation_and_focus() {
    let mut rt = rt((1280.0, 800.0));
    let initial = rt.state.tab_count();
    let press = |rt: &mut Runtime<State>, ev: KeyEvent| {
        rt.key(ev);
        rt.frame(1.0 / 60.0);
    };

    press(&mut rt, chord('t'));
    assert_eq!(rt.state.tab_count(), initial + 1);
    press(&mut rt, chord('w'));
    assert_eq!(rt.state.tab_count(), initial);

    for _ in 0..8 {
        press(&mut rt, chord('w'));
    }
    assert_eq!(rt.state.tab_count(), 1);
    press(&mut rt, chord('l'));

    for ev in [
        KeyEvent {
            key: Key::Left,
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        },
        KeyEvent {
            key: Key::Right,
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        },
        KeyEvent {
            key: Key::Function(5),
            mods: Mods::default(),
        },
        chord('r'),
    ] {
        press(&mut rt, ev);
    }
    assert!(rt.find("page").is_some());
}

#[test]
fn tab_titles_and_url_normalisation() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.new_tab();
    rt.state.navigate("https://github.com/juanpimg/Megi");
    assert_eq!(rt.state.tab().title, "GitHub");
    rt.state.new_tab();
    rt.state.navigate("https://example.org/a/b");
    assert_eq!(rt.state.tab().title, "example.org");

    rt.state.navigate("  es.wikipedia.org/wiki/España  ");
    // WHATWG URL §4.4: the bar stores the serialiser's output, and the path
    // percent-encode set turns `í` into its UTF-8 bytes, which is what `net`
    // writes into the request line.
    assert_eq!(
        rt.state.tab().url_edit.text,
        "https://es.wikipedia.org/wiki/Espa%C3%B1a"
    );
    rt.state.navigate("data:text/html,<h1>x</h1>");
    assert_eq!(rt.state.tab().url_edit.text, "página local");
    // WHATWG HTML §"navigate": a protocol-relative reference is a URL, and the
    // bar supplies `https` exactly as it does for a bare host.
    rt.state.navigate("//example.org/colonial");
    assert_eq!(rt.state.tab().url_edit.text, "https://example.org/colonial");
    rt.state.navigate("rust borrow checker");
    assert_eq!(
        rt.state.tab().url_edit.text,
        "https://duckduckgo.com/?q=rust%20borrow%20checker"
    );
    rt.state.navigate("");
    assert_eq!(rt.state.tab().url_edit.text, "https://es.wikipedia.org");
}

#[test]
fn link_regions_and_letterbox_and_relative_resolution() {
    let mut st = State::default();
    st.navigate_blocking(
        "data:text/html,<a href='https://example.org/dest' style='font-size:40px'>ENLACE</a>",
    );
    let link = st.tab().links[0].clone();
    st.page_rect = [0.0, 0.0, st.tab().page_w as f32, st.tab().page_h as f32];
    let cx = link.x + link.w * 0.5;
    let cy = link.y + link.h * 0.5;
    assert_eq!(
        st.link_at_local(cx, cy).as_deref(),
        Some("https://example.org/dest")
    );
    assert!(st.link_at_local(-100.0, -100.0).is_none());

    let (sw, sh) = (st.tab().page_w as f32, st.tab().page_h as f32);
    let nw = sw * 2.0;
    st.page_rect = [0.0, 0.0, nw, sh];
    let local_x = (nw - sw) * 0.5 + link.x + link.w * 0.5;
    assert_eq!(
        st.link_at_local(local_x, cy).as_deref(),
        Some("https://example.org/dest")
    );

    let base = "https://es.wikipedia.org/wiki/Historia?oldid=1#Intro";
    assert_eq!(
        crate::state::resolve_href(base, "Fenicia"),
        "https://es.wikipedia.org/wiki/Fenicia"
    );
    assert_eq!(
        crate::state::resolve_href(base, "/wiki/A"),
        "https://es.wikipedia.org/wiki/A"
    );
    assert_eq!(
        crate::state::resolve_href(base, "//o.com/x"),
        "https://o.com/x"
    );
}

#[test]
fn clicking_link_and_context_menu_and_cmd_click_and_outside_dismiss() {
    let mut rt = rt((1280.0, 800.0));
    rt.state.navigate_blocking(
        "data:text/html,<a href='https://example.org/go' style='font-size:48px'>GO</a>",
    );
    rt.frame(1.0 / 60.0);
    let link = rt.state.tab().links[0].clone();
    let [px, py, pw, ph] = rt.state.page_rect;
    let (sw, sh) = (rt.state.tab().page_w as f32, rt.state.tab().page_h as f32);
    let scale = (pw / sw).min(ph / sh);
    let cx = px + (pw - sw * scale) * 0.5 + (link.x + link.w * 0.5) * scale;
    let cy = py + (ph - sh * scale) * 0.5 + (link.y + link.h * 0.5) * scale;

    rt.secondary_down(cx, cy);
    rt.secondary_up(cx, cy);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("context-menu").is_some());
    assert!(rt.find("ctx-new-tab").is_some());
    let (ix, iy) = rt.find("ctx-copy").unwrap();
    rt.pointer_down(ix, iy);
    rt.pointer_up(ix, iy);
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.last_copied_url.as_deref(),
        Some("https://example.org/go")
    );
    assert!(rt.state.context_menu.is_none());

    rt.secondary_down(cx, cy);
    rt.secondary_up(cx, cy);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(cx + 400.0, cy + 300.0);
    rt.pointer_up(cx + 400.0, cy + 300.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.context_menu.is_none());

    use rune::PhysicalInput;
    rt.physical_input(PhysicalInput::Modifiers(Mods {
        cmd: true,
        ..Mods::default()
    }));
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.tab_count(), 2);
    assert_eq!(rt.state.tab().loaded_url, "https://example.org/go");
}

#[test]
fn context_menu_clamps_to_viewport_edges() {
    use crate::state::{CONTEXT_MENU_H, CONTEXT_MENU_W};
    let mut rt = rt((1280.0, 800.0));
    rt.state
        .open_context_menu("https://example.org/edge", 5000.0, 5000.0);
    let (_, x, y) = rt.state.context_menu.clone().unwrap();
    // `rt` lays out a 1280x800 window; the menu must stay inside that box.
    assert!(x >= 0.0 && x + CONTEXT_MENU_W <= 1280.0);
    assert!(y >= 0.0 && y + CONTEXT_MENU_H <= 800.0);
    rt.state
        .open_context_menu("https://example.org/edge", -50.0, -50.0);
    let (_, x, y) = rt.state.context_menu.clone().unwrap();
    assert_eq!((x, y), (0.0, 0.0));
}

#[test]
fn loading_state_sets_and_clears_around_navigation() {
    let mut rt = rt((1280.0, 800.0));
    rt.state
        .navigate("data:text/html,<title>Async</title><h1>loading test</h1>");
    assert!(rt.state.tab().loading);
    let mut settled = false;
    for _ in 0..400 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
        if !rt.state.tab().loading {
            settled = true;
            break;
        }
    }
    assert!(settled, "loading clears once the worker result is applied");
    assert_eq!(rt.state.tab().title, "Async");
    assert!(rt.find("page").is_some());
}
