//! Minimal browser shell view: toolbar + responsive tabs + rendered page + overlays.

mod menus;

use rune::tok::{self, motion, type_};
use rune::{Color, Cx, El, Key, Shape, col, el, oklch, oklcha, row, text, text_input};

use crate::state::{CONTEXT_MENU_W, MAX_TABS, State, UrlSecurity, url_security};

fn chrome() -> Color {
    oklch(0.24, 0.006, 265.0)
}
fn chrome_dark() -> Color {
    oklch(0.20, 0.006, 265.0)
}
fn panel() -> Color {
    oklch(0.22, 0.006, 265.0)
}
fn hover() -> Color {
    oklcha(1.0, 0.0, 0.0, 0.07)
}
fn muted() -> Color {
    oklch(0.68, 0.008, 265.0)
}
fn muted_dim() -> Color {
    oklcha(0.68, 0.008, 265.0, 0.35)
}
fn accent() -> Color {
    oklch(0.62, 0.16, 275.0)
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

fn icon(path: &'static str, size: f32, color: Color) -> El {
    let shape = Shape::new()
        .stroke_svg(path, 2.0, rune::LineCap::Round, color)
        .view_box(24.0, 24.0);
    el().size(size, size).shape(shape)
}

fn security_icon(kind: UrlSecurity) -> El {
    match kind {
        UrlSecurity::Secure => icon(
            "M7 11 V8 A5 5 0 0 1 17 8 V11 M5 11 H19 V20 H5 Z",
            13.0,
            oklch(0.72, 0.14, 155.0),
        ),
        UrlSecurity::Insecure => icon(
            "M12 4 L21 19 H3 Z M12 10 V14 M12 17 V17.5",
            13.0,
            oklch(0.78, 0.16, 75.0),
        ),
        UrlSecurity::Local => icon("M7 4 H14 L18 8 V20 H7 Z M14 4 V8 H18", 13.0, muted()),
    }
}

fn tool_button(key: &'static str, glyph: El, enabled: bool, action: fn(&mut State, f64)) -> El {
    let base = el()
        .key(key)
        .role("button")
        .size(30.0, 30.0)
        .radius(8.0)
        .center()
        .fill(Color::TRANSPARENT)
        .motion(motion::SNAPPY);
    if !enabled {
        return base.child(glyph);
    }
    base.hover_fill(hover())
        .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| action(s, tx.clock()))
        .child(glyph)
}

fn action_back(s: &mut State, _now: f64) {
    s.back();
}
fn action_forward(s: &mut State, _now: f64) {
    s.forward();
}
fn action_reload(s: &mut State, _now: f64) {
    s.reload();
}
fn action_new_tab(s: &mut State, _now: f64) {
    s.new_tab();
}
fn action_share(s: &mut State, now: f64) {
    let url = s.tab().loaded_url.clone();
    s.copy_to_clipboard(&url, now, "Compartir: enlace copiado");
}
fn action_menu(s: &mut State, _now: f64) {
    if s.app_menu.is_some() {
        s.close_app_menu();
        return;
    }
    let x = if s.viewport_w > 0.0 {
        s.viewport_w - CONTEXT_MENU_W - 20.0
    } else {
        1000.0
    };
    s.open_app_menu(x, 42.0);
}

fn address_bar(s: &State) -> El {
    let sec = url_security(&s.tab().loaded_url);
    row()
        .key("address-bar")
        .h(32.0)
        .grow(1.0)
        .max_w(640.0)
        .radius(10.0)
        .fill(chrome_dark())
        .border(1.0, oklcha(1.0, 0.0, 0.0, 0.07))
        .items_center()
        .px(12.0)
        .gap(8.0)
        .child(security_icon(sec))
        .child(
            text_input(&s.tab().url_edit, type_::BODY)
                .key("url-input")
                .grow(1.0)
                .color(muted())
                .on_input_key(|st: &mut State, ev: &rune::KeyEvent, _tx| match ev.key {
                    Key::Enter => {
                        st.commit_url_bar();
                        true
                    }
                    Key::Escape => {
                        st.restore_url_bar();
                        true
                    }
                    _ => false,
                }),
        )
}

fn toolbar(s: &State) -> El {
    let tab = s.tab();
    row()
        .key("toolbar")
        .h(48.0)
        .w_full()
        .fill(chrome())
        .items_center()
        .px(14.0)
        .gap(10.0)
        .child(tool_button(
            "back",
            icon(
                "M15 5 L8 12 L15 19",
                18.0,
                if tab.can_back { muted() } else { muted_dim() },
            ),
            tab.can_back,
            action_back,
        ))
        .child(tool_button(
            "forward",
            icon(
                "M9 5 L16 12 L9 19",
                18.0,
                if tab.can_forward {
                    muted()
                } else {
                    muted_dim()
                },
            ),
            tab.can_forward,
            action_forward,
        ))
        .child(tool_button(
            "reload",
            icon("M20 12 A8 8 0 1 1 17 6 M20 4 V10 H14", 17.0, muted()),
            true,
            action_reload,
        ))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_center()
                .child(address_bar(s)),
        )
        .child(tool_button(
            "share",
            icon(
                "M12 16 V4 M8 8 L12 4 L16 8 M5 14 V20 H19 V14",
                17.0,
                muted(),
            ),
            true,
            action_share,
        ))
        .child(tool_button(
            "menu",
            icon("M4 7 H20 M4 12 H20 M4 17 H20", 18.0, muted()),
            true,
            action_menu,
        ))
}

fn tab_strip(s: &State) -> El {
    let mut strip = row()
        .key("tab-strip")
        .w_full()
        .h(36.0)
        .fill(chrome_dark())
        .items_center()
        .px(10.0)
        .gap(6.0);

    for (i, tab) in s.tabs.iter().enumerate() {
        let active = i == s.active_tab;
        let id = tab.id;
        let title = if tab.loading {
            format!("⟳ {}", truncate_chars(&tab.title, 18))
        } else {
            truncate_chars(&tab.title, 20)
        };
        strip = strip.child(
            el().key(format!("tab-{id}"))
                .role("button")
                .h(28.0)
                .grow(1.0)
                .min_w(48.0)
                .max_w(190.0)
                .radius(8.0)
                .fill(if active { panel() } else { Color::TRANSPARENT })
                .hover_fill(hover())
                .motion(motion::SNAPPY)
                .on_press(move |st: &mut State| st.select_tab(id))
                .on_secondary_press_local(move |st: &mut State, p: rune::PointerEvent, _tx| {
                    st.open_tab_context_menu(id, p.window_x, p.window_y);
                })
                .on_any_press(
                    move |st: &mut State, btn: rune::PointerButton, _p: rune::PointerEvent, _tx| {
                        if btn == rune::PointerButton::Middle {
                            st.close_tab(id);
                        }
                    },
                )
                .child(
                    col()
                        .w_full()
                        .h_full()
                        .child(
                            row()
                                .grow(1.0)
                                .min_w(0.0)
                                .items_center()
                                .justify_between()
                                .gap(6.0)
                                .px(10.0)
                                .child(
                                    text(title)
                                        .font(type_::LABEL)
                                        .color(if active {
                                            tok::theme(true).text
                                        } else {
                                            muted()
                                        })
                                        .truncate(),
                                )
                                .child(
                                    el().key(format!("tab-close-{id}"))
                                        .role("button")
                                        .size(16.0, 16.0)
                                        .radius(8.0)
                                        .center()
                                        .hover_fill(hover())
                                        .on_press(move |st: &mut State| st.close_tab(id))
                                        .child(text("×").font(type_::LABEL).color(muted())),
                                ),
                        )
                        .child(if active {
                            el().key(format!("tab-accent-{id}"))
                                .w_full()
                                .h(2.0)
                                .radius(1.0)
                                .fill(accent())
                        } else {
                            el().key(format!("tab-accent-{id}"))
                        }),
                ),
        );
    }

    let can_add_tab = s.tabs.len() < MAX_TABS;
    strip.child(tool_button(
        "tab-new",
        icon(
            "M12 5 V19 M5 12 H19",
            18.0,
            if can_add_tab { muted() } else { muted_dim() },
        ),
        can_add_tab,
        action_new_tab,
    ))
}

fn error_banner(err: &str) -> El {
    row()
        .key("error-banner")
        .w_full()
        .radius(8.0)
        .px(12.0)
        .py(8.0)
        .fill(oklcha(0.32, 0.08, 25.0, 0.9))
        .items_center()
        .justify_between()
        .gap(10.0)
        .child(
            text(format!("No se pudo cargar: {err}"))
                .font(type_::LABEL)
                .color(oklch(0.90, 0.08, 30.0))
                .truncate(),
        )
        .child(
            row()
                .gap(6.0)
                .items_center()
                .child(
                    el().key("error-retry")
                        .role("button")
                        .px(8.0)
                        .py(4.0)
                        .radius(6.0)
                        .fill(hover())
                        .on_press(|st: &mut State| st.reload())
                        .child(text("Reintentar").font(type_::LABEL).color(Color::WHITE)),
                )
                .child(
                    el().key("error-dismiss")
                        .role("button")
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.dismiss_error())
                        .child(text("×").font(type_::LABEL).color(Color::WHITE)),
                ),
        )
}

fn content_pane(s: &State) -> El {
    let page = el()
        .key("page")
        .w_full()
        .grow(1.0)
        .radius(8.0)
        .pixels_fit(&s.tab().page, rune::SurfaceFit::Fit)
        .cursor(if s.hover_link {
            rune::Cursor::Pointer
        } else {
            rune::Cursor::Default
        })
        .min_h(0.0)
        .on_layout(|st: &mut State, r: [f32; 4]| st.on_page_layout(r))
        .on_pointer_move_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            st.update_hover_local(p.x, p.y);
        })
        .on_hover_change(|st: &mut State, inside: bool, _tx| {
            if !inside {
                st.clear_hover();
            }
        })
        .on_secondary_press_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            if let Some(url) = st.link_at_local(p.x, p.y) {
                st.open_context_menu(&url, p.window_x, p.window_y);
            } else {
                st.close_context_menu();
            }
        })
        .on_any_press(
            |st: &mut State, btn, p: rune::PointerEvent, tx: &mut rune::Tx| {
                if btn == rune::PointerButton::Secondary {
                    return;
                }
                let new_tab = btn == rune::PointerButton::Middle
                    || (btn == rune::PointerButton::Primary && tx.mods().primary());
                if let Some(url) = st.link_at_local(p.x, p.y) {
                    st.close_context_menu();
                    if new_tab {
                        st.new_tab_with_url(&url);
                    } else {
                        st.navigate(&url);
                    }
                }
            },
        );

    let mut pane = col()
        .key("content")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(oklch(0.30, 0.005, 265.0))
        .padding(8.0)
        .gap(6.0)
        .child(page);

    if let Some(url) = &s.hover_url {
        pane = pane.child(
            el().key("status-pill")
                .role("status")
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .fill(panel())
                .child(
                    text(truncate_chars(url, 80))
                        .font(type_::LABEL)
                        .color(muted()),
                ),
        );
    }
    if let Some(err) = &s.tab().nav_error {
        pane = pane.child(error_banner(err));
    }
    if let Some((message, _)) = &s.toast {
        pane = pane.child(
            el().key("toast")
                .role("status")
                .radius(8.0)
                .px(12.0)
                .py(8.0)
                .fill(accent())
                .child(text(message).font(type_::LABEL).color(Color::WHITE)),
        );
    }
    pane
}

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let p = panel();
    let h = hover();
    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(chrome_dark())
        .on_layout(|st: &mut State, r| {
            st.viewport_w = r[2];
            st.viewport_h = r[3];
        })
        .child(toolbar(s))
        .child(if s.tab().loading {
            el().key("loading-bar").h(2.0).w_full().fill(accent())
        } else {
            el().key("loading-bar-idle").h(2.0).w_full()
        })
        .child(tab_strip(s))
        .child(
            row()
                .key("body")
                .grow(1.0)
                .min_h(0.0)
                .child(content_pane(s)),
        )
        .child(menus::context_menu(s, p, h))
        .child(menus::tab_context_menu(s, p, h))
        .child(menus::app_menu(s, p, h))
}
