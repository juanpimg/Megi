//! Structured host DOM/UI events (#1504).
//!
//! Extracted verbatim from `options.rs` (which had reached the 500-line audit cap) so the
//! configuration type and the event payloads it carries stay in separate modules. Nothing
//! is re-exported from here directly: `options` re-exports these types, so
//! `megi_render::HostDomEvent` and every other existing path keep working.

/// Target selector for a structured host-dispatched DOM/UI event (#1504).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEventTarget {
    /// Dispatch on `window`.
    Window,
    /// Dispatch on `document`.
    Document,
    /// Dispatch on the element with matching `data-megi-form-id`.
    FormControl(u32),
    /// Dispatch on the `<form>` owning the control with `data-megi-form-id`.
    OwningForm(u32),
    /// Dispatch on the focused element (`[data-megi-focused]`), falling back to `document`.
    Focused,
}

/// Typed payload for a structured host-dispatched UI event (#1504).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostUiEventKind {
    /// Standard DOM `Event` (`change`, `submit`, etc.).
    Simple,
    /// `KeyboardEvent` (`keydown`, `keyup`).
    Keyboard {
        /// Key value (`KeyboardEvent.key`).
        key: String,
        /// Physical/logical key code (`KeyboardEvent.code`).
        code: String,
        /// Control modifier state.
        ctrl_key: bool,
        /// Shift modifier state.
        shift_key: bool,
        /// Alt modifier state.
        alt_key: bool,
        /// Meta/Super modifier state.
        meta_key: bool,
        /// Auto-repeat flag.
        repeat: bool,
    },
    /// `InputEvent` (`input`).
    Input {
        /// Inserted text data (`None` for deletions).
        data: Option<String>,
        /// Insertion/removal operation type (`"insertText"`, `"deleteContentBackward"`, ...).
        input_type: String,
    },
    /// `FocusEvent` (`focus`, `blur`).
    Focus,
    /// `CompositionEvent` (`compositionstart`, `compositionupdate`, `compositionend`) (#1519).
    Composition {
        /// Composition text (`CompositionEvent.data`).
        data: String,
    },
}

/// Structured host UI event queued in [`RenderOptions::host_dom_events`] (#1504).
///
/// [`RenderOptions::host_dom_events`]: super::options::RenderOptions::host_dom_events
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDomEvent {
    /// DOM event type name (e.g. `"keydown"`, `"input"`, `"focus"`, `"blur"`, `"change"`).
    pub event_type: String,
    /// Target element or global object inside the rendered document.
    pub target: HostEventTarget,
    /// Whether the event bubbles (`focus`/`blur` are `false`; `keydown`/`input`/`change`/`submit` are `true`).
    pub bubbles: bool,
    /// Whether the event is cancelable.
    pub cancelable: bool,
    /// Typed event constructor/payload kind.
    pub kind: HostUiEventKind,
}
