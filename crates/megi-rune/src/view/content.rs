//! Page viewport, scrollbar indicator, status pill, error banner, and toast.

use megi_webview::CursorKind;
use rune::tok::type_;
use rune::{Color, El, LoopSpec, col, el, row, text, text_input};

use super::{
    devtools_panel, downloads_panel, help_panel, settings_panel, tokens::*, truncate_chars,
};
use crate::state::{NetworkErrorKind, State, classify_network_error, error_banner_copy};

fn error_banner(message: &str) -> El {
    let kind = classify_network_error(message);
    let icon_glyph = match kind {
        NetworkErrorKind::Offline | NetworkErrorKind::Timeout => "⚡",
        NetworkErrorKind::InvalidCertificate => "🔒",
        NetworkErrorKind::Other => "⚠",
    };
    let (title, detail) = error_banner_copy(kind, message);
    let display_msg = format!("{title}: {}", truncate_chars(&detail, 90));
    row()
        .key("error-banner")
        .role("alert")
        .w_full()
        .radius(RADIUS_MD)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .fill(error_bg())
        .child(text(icon_glyph).font(type_::LABEL).color(Color::WHITE))
        .child(
            text(display_msg)
                .font(type_::LABEL)
                .color(Color::WHITE)
                .grow(1.0),
        )
        .child(
            el().key("error-retry")
                .role("button")
                .focusable(true)
                .press_on_return()
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .fill(hover())
                .on_press(|st: &mut State| st.reload())
                .child(text("Reintentar").font(type_::LABEL).color(Color::WHITE)),
        )
        .child(
            el().key("error-dismiss")
                .role("button")
                .focusable(true)
                .press_on_return()
                .size(24.0, 24.0)
                .radius(6.0)
                .center()
                .hover_fill(hover())
                .on_press(|st: &mut State| st.dismiss_error())
                .label("Cerrar")
                .child(super::close_glyph(12.0, Color::WHITE)),
        )
}

pub(super) fn content_pane(s: &State) -> El {
    let tab = s.tab();
    let cursor = match s.hover_cursor {
        CursorKind::Pointer => rune::Cursor::Pointer,
        CursorKind::Text => rune::Cursor::Text,
        CursorKind::Default => {
            if s.hover_link {
                rune::Cursor::Pointer
            } else {
                rune::Cursor::Default
            }
        }
    };
    let mut page = el()
        .key("page")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .radius(8.0)
        .border(1.0, border())
        .shadow(SHADOW_SM_BLUR, SHADOW_SM_SPREAD, panel_shadow())
        .pixels_fit(&tab.page, rune::SurfaceFit::Fit)
        .cursor(cursor)
        .min_h(0.0)
        .on_layout(|st: &mut State, r: [f32; 4]| st.on_page_layout(r))
        .on_wheel(|st: &mut State, w: rune::WheelEvent, _tx| st.scroll_by(-w.dy))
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
                if btn == rune::PointerButton::Secondary || st.has_any_menu_open() {
                    return;
                }
                // `on_any_press` is a window-wide observer: presses on the chrome reach
                // this handler with page-local coordinates outside the page. Ignore them
                // so clicking the URL bar keeps its focus (#ui-functional).
                let (w, h) = (st.tab().page_w as f32, st.tab().page_h as f32);
                if p.x < 0.0 || p.y < 0.0 || p.x >= w || p.y >= h {
                    return;
                }
                tx.focus("page", false);
                let new_tab = btn == rune::PointerButton::Middle
                    || (btn == rune::PointerButton::Primary && tx.mods().primary());
                st.click_page_local(p.x, p.y, new_tab, tx.clock());
            },
        );

    // History panel (plan 2.4): grouped by date bucket + search + range clearing.
    if s.history_open {
        let search_input = text_input(&s.history_edit, type_::BODY)
            .selection_color(accent().alpha(0.3))
            .key("history-input")
            .label("Buscar en el historial")
            .single_line()
            .w_full()
            .color(foreground())
            .on_edit(|st: &mut State| &mut st.history_edit);
        page = page.child(super::history_panel::panel(s, search_input));
    }

    // Bookmarks panel (plan 2.5): folders, ordering, and HTML import/export.
    if s.bookmarks_open {
        page = page.child(super::bookmarks_panel::panel(s));
    }

    // Downloads panel (plan 2.3): the files the shell has written, newest first.
    if s.downloads_open {
        page = page.child(downloads_panel::panel(s));
    }

    // Settings panel (plan 2.6): every switch saves as it flips.
    if s.settings_open {
        page = page.child(settings_panel::panel(s));
    }

    // Devtools panel (plan 2.7): the timings and warnings of the frame on screen.
    if s.devtools_open {
        page = page.child(devtools_panel::panel(s));
    }

    // Shortcut reference (plan 2.8): the keyboard map, on Ctrl+? or from the app menu.
    if s.help_open {
        page = page.child(help_panel::panel(s));
    }

    // Loading indicator (plan 1.6): a 2px bar across the top of the page while the
    // worker renders. Pulses opacity to signal ongoing work (static under reduced motion).
    if s.tab().loading && s.settings.show_loading_bar {
        let opacity = if crate::state::prefs::reduced_motion() {
            1.0
        } else {
            let phase = s.loading_phase as f32;
            0.35 + 0.65 * (0.5 + 0.5 * (phase * std::f32::consts::TAU).sin())
        };
        page = page.child(
            el().key("page-loading-bar")
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .h(LOADING_BAR_H)
                .fill(accent().alpha(opacity)),
        );
    }

    // Loading placeholder (plan 1.6): centered "Cargando..." text plus a simple
    // skeleton of shimmer bars while the page renders, so an empty viewport never
    // looks like a broken page. Bars pulse opacity from loading_phase.
    if s.tab().loading {
        let phase = s.loading_phase as f32;
        let pulse = 0.25 + 0.35 * (0.5 + 0.5 * (phase * std::f32::consts::TAU).sin());
        let bar_color = muted_dim().alpha(pulse);
        let mut placeholder = col()
            .key("loading-placeholder")
            .w_full()
            .h_full()
            .center()
            .gap(12.0)
            .child(text("Cargando…").font(type_::LABEL).color(muted()));
        // Three skeleton bars of varying widths.
        for (i, w) in [280.0f32, 200.0, 240.0].iter().enumerate() {
            placeholder = placeholder.child(
                el().key(format!("skeleton-bar-{i}"))
                    .w(*w)
                    .h(10.0)
                    .radius(5.0)
                    .fill(bar_color),
            );
        }
        page = page.child(placeholder);
    }

    // Find-in-page highlights: pinned over the page at the same scale it is
    // drawn with, so they line up without touching the rendered pixels.
    if s.find_bar_open && !s.find_matches.is_empty() {
        for (index, hit) in s.find_matches.iter().enumerate() {
            let Some(rect) = s.css_rect(*hit) else {
                continue;
            };
            let current = index == s.find_active;
            page = page.child(
                el().key(format!("find-hit-{index}"))
                    .pin(Some(rect[0]), Some(rect[1]), None, None)
                    .size(rect[2], rect[3])
                    .fill(if current {
                        rune::oklcha(0.85, 0.18, 90.0, 0.55)
                    } else {
                        rune::oklcha(0.9, 0.16, 95.0, 0.28)
                    }),
            );
        }
    }

    // DevTools Elements hover: outline the selected DOM node on the page.
    if let Some(id) = s.highlight_node
        && let Some(rect) = s
            .tab()
            .dom
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.rect)
        && let Some(rect) = s.css_rect(rect)
    {
        page = page.child(
            el().key("dom-highlight")
                .pin(Some(rect[0]), Some(rect[1]), None, None)
                .size(rect[2], rect[3])
                .border(2.0, accent()),
        );
    }

    if !s.tab().loading && s.tab().nav_error.is_none() && s.tab().loaded_url == "about:blank" {
        let mut quick = row().gap(8.0).items_center();
        for (idx, (label, url)) in [
            ("YouTube", "https://www.youtube.com"),
            ("Rust", "https://www.rust-lang.org"),
            ("Wikipedia", "https://es.wikipedia.org"),
            ("DuckDuckGo", "https://duckduckgo.com"),
        ]
        .into_iter()
        .enumerate()
        {
            quick = quick.child(
                el().key(format!("blank-quick-{idx}"))
                    .role("button")
                    .label(format!("Abrir {label}"))
                    .focusable(true)
                    .press_on_return()
                    .radius(8.0)
                    .px(12.0)
                    .py(6.0)
                    .fill(panel())
                    .border(1.0, border())
                    .hover_fill(hover())
                    .on_press(move |st: &mut State| st.navigate(url))
                    .child(text(label).font(type_::LABEL).color(foreground())),
            );
        }
        page = page.child(
            col()
                .key("blank-placeholder")
                .pin(Some(48.0), None, None, None)
                .w_full()
                .items_center()
                .gap(12.0)
                .child(text("Nueva pestaña").font(type_::LABEL).color(muted()))
                .child(quick),
        );
    }

    let mut stage = row()
        .key("page-stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(page);
    if !s.tab().loading && !s.tab().page_complete {
        stage = stage.child(
            el().key("page-preparing")
                .pin(None, None, Some(8.0), None)
                .w_full()
                .center()
                .child(
                    text("Preparando el resto de la página…")
                        .font(type_::LABEL)
                        .color(muted_dim())
                        .px(10.0)
                        .py(4.0)
                        .radius(RADIUS_SM)
                        .fill(panel()),
                ),
        );
    }
    if s.tab().scripts_skipped > 0 {
        stage = stage.child(
            el().key("script-skipped-banner")
                .pin(None, None, Some(8.0), Some(8.0))
                .child(
                    text("Parte de esta página no se ejecutó (script demasiado grande)")
                        .font(type_::LABEL)
                        .color(muted_dim())
                        .px(10.0)
                        .py(4.0)
                        .radius(RADIUS_SM)
                        .fill(panel()),
                ),
        );
    }
    if let Some((thumb_y, thumb_h)) = s.scrollbar_metrics().filter(|_| s.scrollbar_until > 0) {
        // Pinned so the bar never takes width away from the page.
        stage = stage.child(
            col()
                .key("scrollbar")
                .pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(6.0)
                .radius(3.0)
                .fill(scrollbar_track())
                .child(el().h(thumb_y))
                .child(
                    el().key("scrollbar-thumb")
                        .w(6.0)
                        .h(thumb_h)
                        .radius(3.0)
                        .fill(scrollbar_thumb()),
                ),
        );
    }

    let mut pane = col()
        .key("content")
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(page_bg())
        .padding(8.0)
        .gap(6.0);

    // Find-in-page bar overlay.
    if s.find_bar_open {
        pane = pane.child(
            row()
                .key("find-bar")
                .w_full()
                .h(36.0)
                .radius(8.0)
                .fill(panel())
                .border(1.0, border())
                .items_center()
                .px(10.0)
                .gap(8.0)
                .child(text("Buscar:").font(type_::LABEL).color(muted()))
                .child(
                    text_input(&s.find_edit, type_::BODY)
                        .selection_color(accent().alpha(0.3))
                        .key("find-input")
                        .single_line()
                        .grow(1.0)
                        .color(foreground())
                        .on_edit(|st: &mut State| &mut st.find_edit),
                )
                .child(
                    text(find_counter(s))
                        .key("find-counter")
                        .font(type_::LABEL)
                        .color(muted()),
                )
                .child(
                    el().key("find-whole-word")
                        .role("button")
                        .label("Solo palabras completas")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.toggle_find_whole_word())
                        .child(text("Aa").font(type_::LABEL).color(if s.find_whole_word {
                            accent()
                        } else {
                            muted()
                        })),
                )
                .child(
                    el().key("find-prev")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.step_find(-1))
                        .child(text("↑").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key("find-next")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.step_find(1))
                        .child(text("↓").font(type_::LABEL).color(muted())),
                )
                .child(
                    el().key("find-close")
                        .role("button")
                        .focusable(true)
                        .press_on_return()
                        .size(24.0, 24.0)
                        .radius(4.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_find_bar())
                        .label("Cerrar")
                        .child(super::close_glyph(12.0, muted())),
                ),
        );
    }

    pane = pane.child(stage);

    if s.tab().loading && s.tab().page_w == 0 {
        pane = pane.child(skeleton(s.tab().content_w.max(320) as f32));
    }

    if let Some(err) = &s.tab().nav_error {
        pane = pane.child(error_banner(err));
    }

    pane = super::overlay::attach(pane, s);
    pane
}

/// Placeholder bars shown while the first frame of a page is still being built. A blank pane
/// reads as "nothing happened"; a skeleton reads as "in progress", which is what the load is.
fn skeleton(width_hint: f32) -> El {
    let mut bars = col().w_full().padding(24.0).gap(14.0);
    let usable = (width_hint - 48.0).max(120.0);
    for (share, height) in [
        (0.62, 22.0),
        (0.94, 12.0),
        (0.88, 12.0),
        (0.72, 12.0),
        (0.45, 12.0),
    ] {
        bars = bars.child(el().w(usable * share).h(height).radius(6.0).fill(border()));
    }
    el().key("page-skeleton")
        .w_full()
        .h_full()
        .motion_intent(rune::MotionIntent::PULSE)
        .looping(LoopSpec::opacity(1.3, 0.0, 0.35, 0.9))
        .child(bars)
}

/// "n de m" for the find bar, or an empty label when nothing matched.
fn find_counter(s: &State) -> String {
    if s.find_query.trim().is_empty() {
        return String::new();
    }
    if s.find_matches.is_empty() {
        return "sin resultados".to_owned();
    }
    format!("{} de {}", s.find_active + 1, s.find_matches.len())
}
