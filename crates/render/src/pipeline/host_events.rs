//! Structured host DOM/UI events (#1504).
//!
//! Extracted verbatim from `options.rs` (which had reached the 500-line audit cap) so the
//! configuration type and the event payloads it carries stay in separate modules. Nothing
//! is re-exported from here directly: `options` re-exports these types, so
//! `megi_render::HostDomEvent` and every other existing path keep working.

/// Target selector for a structured host-dispatched DOM/UI event (#1504).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEventTarget {
    Window,

    Document,

    FormControl(u32),

    OwningForm(u32),

    Focused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostUiEventKind {
    /// Standard DOM `Event` (`change`, `submit`, etc.).
    Simple,

    Keyboard {
        key: String,

        code: String,

        ctrl_key: bool,

        shift_key: bool,

        alt_key: bool,

        meta_key: bool,

        repeat: bool,
    },

    Input {
        data: Option<String>,

        input_type: String,
    },

    Focus,

    Composition {
        data: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDomEvent {
    /// DOM event type name (e.g. `"keydown"`, `"input"`, `"focus"`, `"blur"`, `"change"`).
    pub event_type: String,

    pub target: HostEventTarget,

    pub bubbles: bool,

    pub cancelable: bool,

    pub kind: HostUiEventKind,
}
