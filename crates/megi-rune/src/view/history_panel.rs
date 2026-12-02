//! History panel: search, date buckets (`Hoy`, `Ayer`, `Esta semana`, `Anterior`) and range clear.

use rune::tok::type_;
use rune::{Color, El, col, el, row, text};

use super::tokens::{
    RADIUS_MD, SHADOW_MD_BLUR, SHADOW_MD_SPREAD, border, hover, muted, muted_dim,
    panel as panel_fill,
};
use super::truncate_chars;
use crate::state::{ClearRange, State, unix_now_secs};

const MAX_DISPLAY_ITEMS: usize = 12;

fn range_button(key: &'static str, label: &'static str, range: ClearRange) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .radius(6.0)
        .px(7.0)
        .py(3.0)
        .hover_fill(hover())
        .on_press(move |st: &mut State| st.clear_history_range(range))
        .child(text(label).font(type_::LABEL).color(muted()))
}

/// Renders the floating history panel when `s.history_open` is true.
pub(super) fn panel(s: &State, search_input: El) -> El {
    let groups = s.history_groups(unix_now_secs());
    let mut list = col()
        .key("history-panel")
        .pin(None, Some(8.0), Some(8.0), None)
        .w(372.0)
        .radius(RADIUS_MD)
        .padding(8.0)
        .gap(4.0)
        .fill(panel_fill())
        .border(1.0, border())
        .shadow(
            SHADOW_MD_BLUR,
            SHADOW_MD_SPREAD,
            rune::oklcha(0.0, 0.0, 0.0, 0.45),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(4.0)
                .child(
                    text("Historial")
                        .font(type_::LABEL)
                        .color(muted())
                        .grow(1.0),
                )
                .child(range_button(
                    "history-clear-hour",
                    "1h",
                    ClearRange::LastHour,
                ))
                .child(range_button(
                    "history-clear-today",
                    "Hoy",
                    ClearRange::Today,
                ))
                .child(range_button("history-clear", "Todo", ClearRange::All))
                .child(
                    el().key("history-close")
                        .role("button")
                        .label("Cerrar historial")
                        .focusable(true)
                        .press_on_return()
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .hover_fill(hover())
                        .on_press(|st: &mut State| st.close_history_panel())
                        .child(super::close_glyph(12.0, muted())),
                ),
        )
        .child(search_input);

    if groups.is_empty() {
        list = list.child(
            text("Sin visitas que coincidan.")
                .font(type_::LABEL)
                .color(muted_dim()),
        );
        return list;
    }

    let mut shown = 0usize;
    for (group, visits) in groups {
        if shown >= MAX_DISPLAY_ITEMS {
            break;
        }
        list = list.child(
            el().px(4.0)
                .pt(4.0)
                .child(text(group.label()).font(type_::LABEL).color(muted())),
        );
        for visit in visits {
            if shown >= MAX_DISPLAY_ITEMS {
                break;
            }
            let nav_url = visit.url.clone();
            let title = truncate_chars(&visit.title, 42);
            let url = truncate_chars(&visit.url, 50);
            let accessible = format!("Abrir {title}");
            list = list.child(
                col()
                    .key(format!("history-{shown}"))
                    .role("button")
                    .label(accessible)
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .gap(1.0)
                    .radius(6.0)
                    .px(6.0)
                    .py(4.0)
                    .hover_fill(hover())
                    .on_press(move |st: &mut State| st.open_history_url(&nav_url))
                    .child(text(title).font(type_::LABEL).color(Color::WHITE))
                    .child(text(url).font(type_::LABEL).color(muted_dim())),
            );
            shown += 1;
        }
    }
    list
}
