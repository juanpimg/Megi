//! Platform host bridge: winit surface types, wake-up events, DOM event builders and
//! the keyboard focus model shared by the event loop, input and accessibility.

use super::*;

/// Builds `blur` / `focus` [`megi_webview::render::HostDomEvent`] sequence when shell focus moves (#1504).
pub(super) fn host_focus_events(
    prev_focus: Option<u32>,
    next_focus: Option<u32>,
) -> Vec<megi_webview::render::HostDomEvent> {
    if prev_focus == next_focus {
        return Vec::new();
    }
    let mut events = Vec::new();
    if let Some(prev) = prev_focus {
        events.push(megi_webview::render::HostDomEvent {
            event_type: "blur".to_owned(),
            target: megi_webview::render::HostEventTarget::FormControl(prev),
            bubbles: false,
            cancelable: false,
            kind: megi_webview::render::HostUiEventKind::Focus,
        });
    }
    if let Some(next) = next_focus {
        events.push(megi_webview::render::HostDomEvent {
            event_type: "focus".to_owned(),
            target: megi_webview::render::HostEventTarget::FormControl(next),
            bubbles: false,
            cancelable: false,
            kind: megi_webview::render::HostUiEventKind::Focus,
        });
    }
    events
}

/// Modifier state carried into a synthetic `keydown` event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct KeyModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Builds a bubbling, cancelable `keydown` [`megi_webview::render::HostDomEvent`] from a `winit` key (#1504).
pub(super) fn host_keydown_event(
    target: megi_webview::render::HostEventTarget,
    key: &Key,
    modifiers: KeyModifiers,
    repeat: bool,
) -> Option<megi_webview::render::HostDomEvent> {
    let (dom_key, code) = dom_key_and_code(key)?;
    Some(megi_webview::render::HostDomEvent {
        event_type: "keydown".to_owned(),
        target,
        bubbles: true,
        cancelable: true,
        kind: megi_webview::render::HostUiEventKind::Keyboard {
            key: dom_key,
            code,
            ctrl_key: modifiers.ctrl,
            shift_key: modifiers.shift,
            alt_key: modifiers.alt,
            meta_key: modifiers.meta,
            repeat,
        },
    })
}

/// Maps a `winit` logical [`Key`] to DOM `(KeyboardEvent.key, KeyboardEvent.code)`.
fn dom_key_and_code(key: &Key) -> Option<(String, String)> {
    match key {
        Key::Named(NamedKey::Enter) => Some(("Enter".to_owned(), "Enter".to_owned())),
        Key::Named(NamedKey::Backspace) => Some(("Backspace".to_owned(), "Backspace".to_owned())),
        Key::Named(NamedKey::Tab) => Some(("Tab".to_owned(), "Tab".to_owned())),
        Key::Named(NamedKey::Escape) => Some(("Escape".to_owned(), "Escape".to_owned())),
        Key::Named(NamedKey::Space) => Some((" ".to_owned(), "Space".to_owned())),
        Key::Named(NamedKey::ArrowLeft) => Some(("ArrowLeft".to_owned(), "ArrowLeft".to_owned())),
        Key::Named(NamedKey::ArrowRight) => {
            Some(("ArrowRight".to_owned(), "ArrowRight".to_owned()))
        }
        Key::Named(NamedKey::ArrowUp) => Some(("ArrowUp".to_owned(), "ArrowUp".to_owned())),
        Key::Named(NamedKey::ArrowDown) => Some(("ArrowDown".to_owned(), "ArrowDown".to_owned())),
        Key::Character(text) => {
            let s = text.as_str();
            if s.is_empty() {
                return None;
            }
            let code = match s.chars().next() {
                Some(' ') if s.len() == 1 => "Space".to_owned(),
                Some(ch) if ch.is_ascii_alphabetic() && s.len() == 1 => {
                    format!("Key{}", ch.to_ascii_uppercase())
                }
                Some(ch) if ch.is_ascii_digit() && s.len() == 1 => format!("Digit{ch}"),
                _ => String::new(),
            };
            Some((s.to_owned(), code))
        }
        _ => None,
    }
}

pub(super) type ShellContext = softbuffer::Context<Arc<Window>>;
pub(super) type ShellSurface = softbuffer::Surface<Arc<Window>, Arc<Window>>;

/// Wake-up event sent by the render worker when it has a message.
#[derive(Debug)]
pub(super) enum UserEvent {
    /// A worker message (frame or error) is ready on the channel.
    WorkerReady,
    /// A platform accessibility request forwarded by `accesskit_winit` (ADR-002).
    #[cfg(feature = "a11y")]
    Accessibility(accesskit_winit::Event),
}

#[cfg(feature = "a11y")]
impl From<accesskit_winit::Event> for UserEvent {
    fn from(event: accesskit_winit::Event) -> Self {
        UserEvent::Accessibility(event)
    }
}
/// One keyboard-focusable element, in document order (#1517).
///
/// Tab/Shift+Tab walk [`WindowApp::focus_targets`] instead of the form-control list alone,
/// so `<a href>` anchors are reachable without a pointer; `Enter` (and `Space`) activates a
/// focused link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FocusTarget {
    /// Form control identified by its stable `data-megi-form-id`.
    Control(u32),
    /// Anchor node (`<a href>`), resolved through [`LinkRegion::node`].
    Link(megi_webview::core::NodeId),
}

/// Builds the keyboard focus list for a DOM snapshot in document order (#1517).
/// Maps each focusable node to a form control or link; pure and window-free.
pub(super) fn build_focus_targets(
    document: &megi_webview::core::Document,
    forms: &[FormControl],
    links: &[LinkRegion],
) -> Vec<FocusTarget> {
    // #2196: O(1) node indexes, not O(F*(A+L)) linear scans per frame.
    let form_by_node: std::collections::HashMap<_, _> = forms
        .iter()
        .map(|control| (control.node_id, control.form_id))
        .collect();
    let link_nodes: std::collections::HashSet<_> =
        links.iter().filter_map(|region| region.node).collect();
    a11y::focus_order(document, document.root())
        .into_iter()
        .map(|node| {
            form_by_node
                .get(&node)
                .map(|form_id| FocusTarget::Control(*form_id))
                .unwrap_or(FocusTarget::Link(node))
        })
        .filter(|target| match target {
            FocusTarget::Control(_) => true,
            FocusTarget::Link(node) => link_nodes.contains(node),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keydown_event_carries_meta_key_and_repeat() {
        let event = host_keydown_event(
            megi_webview::render::HostEventTarget::Window,
            &Key::Character("a".into()),
            KeyModifiers {
                meta: true,
                ..KeyModifiers::default()
            },
            true,
        )
        .expect("keydown event");
        match event.kind {
            megi_webview::render::HostUiEventKind::Keyboard {
                meta_key, repeat, ..
            } => {
                assert!(meta_key, "Super/Cmd must reach KeyboardEvent.metaKey");
                assert!(repeat, "auto-repeat must reach KeyboardEvent.repeat");
            }
            _ => panic!("expected a keyboard event"),
        }
    }
}
