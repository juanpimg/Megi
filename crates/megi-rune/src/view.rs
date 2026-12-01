//! The simplified shell view: toolbar + tabs + content pane (no sidebar).
//! The centre pane paints Megi's rendered page through `rune::Pixels`.

use rune::tok::{self, motion, type_};
use rune::{Color, Cx, El, Key, Shape, col, el, oklch, oklcha, row, text, text_input};

use crate::state::{CONTEXT_MENU_H, CONTEXT_MENU_W, State};

// Palette authored in OKLCH to match the dark, rounded reference chrome.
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
fn accent() -> Color {
    oklch(0.62, 0.16, 275.0)
}

/// Truncates to at most `max` characters, appending an ellipsis when cut.
/// Char-aware so a Unicode title like "Historia de España" cannot be split
/// inside a multi-byte sequence.
fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// A small vector icon drawn from an SVG path inside a `size×size` element.
fn icon(path: &'static str, size: f32, color: Color, stroke: bool) -> El {
    let shape = if stroke {
        Shape::new()
            .stroke_svg(path, 2.0, rune::LineCap::Round, color)
            .view_box(24.0, 24.0)
    } else {
        Shape::new().fill_svg(path, color).view_box(24.0, 24.0)
    };
    el().size(size, size).shape(shape)
}

fn back_icon() -> El {
    icon("M15 5 L8 12 L15 19", 18.0, muted(), true)
}
fn forward_icon() -> El {
    icon("M9 5 L16 12 L9 19", 18.0, muted(), true)
}
fn reload_icon() -> El {
    icon("M20 12 A8 8 0 1 1 17 6 M20 4 V10 H14", 17.0, muted(), true)
}
fn lock_icon() -> El {
    icon(
        "M7 11 V8 A5 5 0 0 1 17 8 V11 M5 11 H19 V20 H5 Z",
        13.0,
        muted(),
        true,
    )
}
fn plus_icon() -> El {
    icon("M12 5 V19 M5 12 H19", 18.0, muted(), true)
}
fn share_icon() -> El {
    icon(
        "M12 16 V4 M8 8 L12 4 L16 8 M5 14 V20 H19 V14",
        17.0,
        muted(),
        true,
    )
}
fn menu_icon() -> El {
    icon("M4 7 H20 M4 12 H20 M4 17 H20", 18.0, muted(), true)
}

/// macOS-style traffic lights.
fn traffic_lights() -> El {
    row()
        .gap(8.0)
        .items_center()
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(oklch(0.72, 0.19, 25.0)),
        )
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(oklch(0.78, 0.17, 85.0)),
        )
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(oklch(0.66, 0.17, 150.0)),
        )
}

/// A toolbar button with hover feedback. Handlers receive `Tx` so actions can
/// timestamp toasts with Rune's frame clock.
fn tool_button(key: &'static str, glyph: El, action: fn(&mut State, f64)) -> El {
    el().key(key)
        .role("button")
        .size(30.0, 30.0)
        .radius(8.0)
        .center()
        .fill(Color::TRANSPARENT)
        .hover_fill(hover())
        .motion(motion::SNAPPY)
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
    // Copy the active tab's URL to the clipboard surrogate so the action is
    // observable in headless tests; a real clipboard write is a TODO.
    let url = s.tab().loaded_url.clone();
    s.last_copied_url = Some(url);
    s.show_toast("Compartir: enlace copiado", now, 2.5);
}
fn action_menu(s: &mut State, now: f64) {
    if s.app_menu.is_some() {
        s.close_app_menu();
        return;
    }
    // Anchor the app menu under the top-right menu button.
    let x = if s.viewport_w > 0.0 {
        s.viewport_w - CONTEXT_MENU_W - 20.0
    } else {
        1000.0
    };
    s.open_app_menu(x, 42.0);
    let _ = now;
}

/// Central capsule address bar.
fn address_bar(s: &State) -> El {
    row()
        .key("address-bar")
        .h(32.0)
        .grow(1.0)
        .max_w(560.0)
        .radius(10.0)
        .fill(chrome_dark())
        .border(1.0, oklcha(1.0, 0.0, 0.0, 0.06))
        .items_center()
        .px(12.0)
        .gap(8.0)
        .child(lock_icon())
        .child(
            text_input(&s.tab().url_edit, type_::BODY)
                .key("url-input")
                .grow(1.0)
                .color(muted())
                .on_input_key(|st: &mut State, ev: &rune::KeyEvent, _tx| {
                    if ev.key == Key::Enter {
                        st.commit_url_bar();
                        return true;
                    }
                    false
                }),
        )
}

fn toolbar(s: &State) -> El {
    row()
        .key("toolbar")
        .h(52.0)
        .w_full()
        .fill(chrome())
        .items_center()
        .px(16.0)
        .gap(14.0)
        .child(traffic_lights())
        .child(tool_button("back", back_icon(), action_back))
        .child(tool_button("forward", forward_icon(), action_forward))
        .child(tool_button("reload", reload_icon(), action_reload))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_center()
                .child(address_bar(s)),
        )
        .child(tool_button("share", share_icon(), action_share))
        .child(tool_button("new-tab", plus_icon(), action_new_tab))
        .child(tool_button("menu", menu_icon(), action_menu))
}

/// A row of browser tabs between the toolbar and the content. Each tab shows a
/// short title, is clickable to switch instantly, and has a small close button.
fn tab_strip(s: &State) -> El {
    let mut strip = row()
        .key("tab-strip")
        .w_full()
        .h(38.0)
        .fill(chrome_dark())
        .items_center()
        .px(12.0)
        .gap(6.0);

    for (i, tab) in s.tabs.iter().enumerate() {
        let active = i == s.active_tab;
        let id = tab.id;
        let title = if tab.loading {
            format!("⟳ {}", truncate_chars(&tab.title, 18))
        } else {
            truncate_chars(&tab.title, 20)
        };
        // A single keyed element per tab: pressing it selects the tab (instant
        // cached-pixel swap). The close "×" is a separate element inside with
        // its own handler and key so tests and users can target either.
        strip = strip.child(
            el().key(format!("tab-{id}"))
                .role("button")
                .h(28.0)
                .min_w(110.0)
                .max_w(180.0)
                .radius(8.0)
                .center()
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
                    row()
                        .items_center()
                        .gap(8.0)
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
                        .absolute(8.0, 26.0)
                        .w(60.0)
                        .h(2.0)
                        .radius(1.0)
                        .fill(accent())
                } else {
                    el().key(format!("tab-accent-{id}"))
                }),
        );
    }

    // "+" button to add a tab.
    strip = strip.child(tool_button("tab-new", plus_icon(), action_new_tab));
    strip
}

/// The centre pane: the Megi-rendered page painted as a Rune image, on a white
/// card with rounded corners, plus a thin status line for errors.
fn content_pane(s: &State) -> El {
    let page = el()
        .key("page")
        .w_full()
        .grow(1.0)
        .radius(8.0)
        // `Fit` preserves the engine frame's aspect ratio, so resizing the
        // window letterboxes instead of stretching the article sideways.
        .pixels_fit(&s.tab().page, rune::SurfaceFit::Fit)
        // Pointing-hand cursor while hovering a rendered link.
        .cursor(if s.hover_link {
            rune::Cursor::Pointer
        } else {
            rune::Cursor::Default
        })
        .min_h(0.0)
        // Record where the page is laid out so a click can be mapped back into
        // CSS pixels (the Fit letterbox is computed in `State::link_at_local`).
        .on_layout(|st: &mut State, r: [f32; 4]| st.page_rect = r)
        // Track hover over links so the pointer becomes a hand, like a browser.
        .on_pointer_move_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            // Allocation-free hit test: pointer moves happen at high frequency,
            // so avoid resolving the href into a String just to decide a cursor.
            st.hover_link = st.link_hit_local(p.x, p.y);
        })
        .on_hover_change(|st: &mut State, inside: bool, _tx| {
            if !inside {
                st.hover_link = false;
            }
        })
        // Clicking a rendered link navigates, just like a real browser. The
        // hit-test is pure state work — no engine render on the UI thread.
        // Right-click opens our in-app context menu anchored at the pointer.
        .on_secondary_press_local(|st: &mut State, p: rune::PointerEvent, _tx| {
            if let Some(url) = st.link_at_local(p.x, p.y) {
                st.open_context_menu(&url, p.window_x, p.window_y);
            } else {
                st.close_context_menu();
            }
        })
        // Primary click navigates in place; Cmd/Ctrl+click and middle-click
        // open the link in a new tab.
        .on_any_press(
            |st: &mut State, btn, p: rune::PointerEvent, tx: &mut rune::Tx| {
                if btn == rune::PointerButton::Secondary {
                    return; // handled by `on_secondary_press`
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
        .padding(10.0)
        .gap(8.0)
        .child(page);

    if let Some(err) = &s.tab().nav_error {
        pane = pane.child(
            text(format!("No se pudo cargar: {}", err))
                .font(type_::LABEL)
                .color(oklch(0.75, 0.15, 30.0)),
        );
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

/// The in-app link context menu, positioned at the right-click anchor in
/// window points. Out of flow (`absolute`) so it overlays the page without
/// displacing any chrome. Only built while a menu is open.
fn context_menu(s: &State) -> El {
    let Some((_, x, y)) = &s.context_menu else {
        return el().key("context-menu-none");
    };
    fn menu_item<F: Fn(&mut State, f64) + 'static>(
        label: &'static str,
        key: &'static str,
        action: F,
    ) -> El {
        el().key(key)
            .role("menuitem")
            .w(190.0)
            .px(12.0)
            .py(9.0)
            .radius(6.0)
            .hover_fill(hover())
            .motion(motion::SNAPPY)
            .on_press_tx(move |st: &mut State, tx: &mut rune::Tx| action(st, tx.clock()))
            .child(text(label).font(type_::LABEL).color(Color::WHITE))
    }
    col()
        .key("context-menu")
        .role("menu")
        .absolute(*x, *y)
        .w(CONTEXT_MENU_W)
        .padding(5.0)
        .radius(10.0)
        .fill(panel())
        .shadow(8.0, 24.0, oklcha(0.0, 0.0, 0.0, 0.45))
        // `on_any_press` is a passive window-wide observer: `p.x/y` are local
        // to this menu, so a press outside its box dismisses it. Clicks inside
        // are left to the items' own handlers.
        .on_any_press(|st: &mut State, _btn, p: rune::PointerEvent, _tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > CONTEXT_MENU_W || p.y > CONTEXT_MENU_H {
                st.close_context_menu();
            }
        })
        .child(menu_item(
            "Abrir en nueva pestaña",
            "ctx-new-tab",
            action_ctx_new_tab,
        ))
        .child(menu_item("Copiar dirección", "ctx-copy", action_ctx_copy))
}

/// The tab context menu, anchored at the right-click point. Offers duplicate,
/// close, close-others and close-to-the-right actions.
fn tab_context_menu(s: &State) -> El {
    let Some((tab_id, x, y)) = &s.tab_context_menu else {
        return el().key("tab-context-menu-none");
    };
    let tab_id = *tab_id;
    fn menu_item<F: Fn(&mut State, f64) + 'static>(
        label: &'static str,
        key: &'static str,
        action: F,
    ) -> El {
        el().key(key)
            .role("menuitem")
            .w(190.0)
            .px(12.0)
            .py(9.0)
            .radius(6.0)
            .hover_fill(hover())
            .motion(motion::SNAPPY)
            .on_press_tx(move |st: &mut State, tx: &mut rune::Tx| action(st, tx.clock()))
            .child(text(label).font(type_::LABEL).color(Color::WHITE))
    }
    col()
        .key("tab-context-menu")
        .role("menu")
        .absolute(*x, *y)
        .w(CONTEXT_MENU_W)
        .padding(5.0)
        .radius(10.0)
        .fill(panel())
        .shadow(8.0, 24.0, oklcha(0.0, 0.0, 0.0, 0.45))
        .on_any_press(move |st: &mut State, _btn, p: rune::PointerEvent, _tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > CONTEXT_MENU_W || p.y > CONTEXT_MENU_H {
                st.close_tab_context_menu();
            }
        })
        .child(menu_item(
            "Duplicar pestaña",
            "tctx-duplicate",
            move |st, _now| {
                st.duplicate_tab(tab_id);
                st.close_tab_context_menu();
            },
        ))
        .child(menu_item(
            "Cerrar pestaña",
            "tctx-close",
            move |st, _now| {
                st.close_tab(tab_id);
                st.close_tab_context_menu();
            },
        ))
        .child(menu_item(
            "Cerrar otras",
            "tctx-close-others",
            move |st, _now| {
                st.close_other_tabs(tab_id);
                st.close_tab_context_menu();
            },
        ))
        .child(menu_item(
            "Cerrar a la derecha",
            "tctx-close-right",
            move |st, _now| {
                st.close_tabs_to_right(tab_id);
                st.close_tab_context_menu();
            },
        ))
}

fn action_ctx_new_tab(s: &mut State, _now: f64) {
    s.context_open_in_new_tab();
}
fn action_ctx_copy(s: &mut State, now: f64) {
    s.context_copy_url(now);
}

/// The app (top-right) menu with quick actions.
fn app_menu(s: &State) -> El {
    let Some((x, y)) = &s.app_menu else {
        return el().key("app-menu-none");
    };
    let x = *x;
    let y = *y;
    col()
        .key("app-menu")
        .role("menu")
        .absolute(x, y)
        .w(CONTEXT_MENU_W)
        .padding(5.0)
        .radius(10.0)
        .fill(panel())
        .shadow(8.0, 24.0, oklcha(0.0, 0.0, 0.0, 0.45))
        .on_any_press(|st: &mut State, _btn, p: rune::PointerEvent, _tx| {
            if p.x < 0.0 || p.y < 0.0 || p.x > CONTEXT_MENU_W || p.y > CONTEXT_MENU_H {
                st.close_app_menu();
            }
        })
        .child(
            el().key("am-new-tab")
                .role("menuitem")
                .w(190.0)
                .px(12.0)
                .py(9.0)
                .radius(6.0)
                .hover_fill(hover())
                .motion(motion::SNAPPY)
                .on_press(|st: &mut State| {
                    st.new_tab();
                    st.close_app_menu();
                })
                .child(text("Nueva pestaña").font(type_::LABEL).color(Color::WHITE)),
        )
        .child(
            el().key("am-close-tab")
                .role("menuitem")
                .w(190.0)
                .px(12.0)
                .py(9.0)
                .radius(6.0)
                .hover_fill(hover())
                .motion(motion::SNAPPY)
                .on_press(|st: &mut State| {
                    let id = st.tab().id;
                    st.close_tab(id);
                    st.close_app_menu();
                })
                .child(
                    text("Cerrar pestaña")
                        .font(type_::LABEL)
                        .color(Color::WHITE),
                ),
        )
        .child(
            el().key("am-reopen")
                .role("menuitem")
                .w(190.0)
                .px(12.0)
                .py(9.0)
                .radius(6.0)
                .hover_fill(hover())
                .motion(motion::SNAPPY)
                .on_press(|st: &mut State| {
                    st.reopen_last_closed();
                    st.close_app_menu();
                })
                .child(
                    text("Reabrir cerrada")
                        .font(type_::LABEL)
                        .color(Color::WHITE),
                ),
        )
        .child(
            el().key("am-share")
                .role("menuitem")
                .w(190.0)
                .px(12.0)
                .py(9.0)
                .radius(6.0)
                .hover_fill(hover())
                .motion(motion::SNAPPY)
                .on_press_tx(|st: &mut State, tx: &mut rune::Tx| {
                    let url = st.tab().loaded_url.clone();
                    st.last_copied_url = Some(url);
                    st.show_toast("Compartir: enlace copiado", tx.clock(), 2.5);
                    st.close_app_menu();
                })
                .child(text("Compartir URL").font(type_::LABEL).color(Color::WHITE)),
        )
}

pub fn view(s: &State, _cx: &mut Cx<State>) -> El {
    col()
        .key("root")
        .w_full()
        .h_full()
        .fill(chrome_dark())
        // Report the real window size back into state for responsive decisions.
        .on_layout(|st: &mut State, r| {
            st.viewport_w = r[2];
            st.viewport_h = r[3];
        })
        .child(toolbar(s))
        // A 2px accent line under the tabs shows a load in progress. It only
        // exists while loading, so it costs nothing in the steady state.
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
        .child(context_menu(s))
        .child(tab_context_menu(s))
        .child(app_menu(s))
}
