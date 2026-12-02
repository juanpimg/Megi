//! The overlay that floats over the page: hover URL, page announcements and toasts.
//!
//! Extracted from `content.rs` when that module crossed the 500-line cap. The pieces share one
//! pinned row, because as in-flow siblings they would shrink the page on every hover and shift
//! the pointer mapping the shell uses to forward clicks.

use rune::{Color, El, Transition, el, row, text};

use super::tokens::{TEXT_STATUS, accent, border, muted, panel};
use super::truncate_chars;
use crate::state::State;

/// Pins the overlay row to the bottom of `pane` and fills it with whatever is showing.
pub(super) fn attach(pane: El, s: &State) -> El {
    let mut overlay = row()
        .key("page-overlay")
        .pin(Some(0.0), None, Some(0.0), Some(0.0))
        .gap(8.0)
        .items_end()
        .justify_between();
    let mut has_overlay = false;
    if let Some(url) = &s.hover_url {
        has_overlay = true;
        overlay = overlay.child(
            el().key("status-pill")
                .role("status")
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .max_w((s.viewport_w - 40.0).max(80.0))
                .fill(panel())
                .child(
                    text(truncate_chars(url, 80))
                        .font(TEXT_STATUS)
                        .color(muted())
                        .truncate(),
                ),
        );
    }
    if let Some((message, _)) = &s.page_announcement {
        // Announced politely by the accessibility tree and shown only as a quiet line, so the
        // announcement never competes with a toast the user just triggered.
        has_overlay = true;
        overlay = overlay.child(
            el().key("page-announcer")
                .role("status")
                .radius(6.0)
                .px(10.0)
                .py(4.0)
                .max_w((s.viewport_w - 40.0).max(80.0))
                .fill(panel())
                .border(1.0, border())
                .child(
                    text(truncate_chars(message, 80))
                        .font(TEXT_STATUS)
                        .color(muted())
                        .truncate(),
                ),
        );
    }
    if let Some((message, _)) = &s.toast {
        has_overlay = true;
        overlay = overlay.child(
            el().key("toast")
                .role("status")
                .radius(8.0)
                .px(12.0)
                .py(8.0)
                .max_w((s.viewport_w - 40.0).max(80.0))
                .fill(accent())
                .motion(crate::state::prefs::motion())
                .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
                .child(
                    text(message)
                        .font(TEXT_STATUS)
                        .color(Color::BLACK)
                        .truncate(),
                ),
        );
    }
    if has_overlay {
        pane.child(overlay)
    } else {
        pane
    }
}
