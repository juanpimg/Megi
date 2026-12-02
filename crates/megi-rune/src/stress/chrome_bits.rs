//! Chrome bits with their own state: the shortcut reference and the zoom readout.

use rune::{Key, KeyEvent, Mods};

#[test]
fn help_panel_opens_from_the_keyboard_and_closes_with_escape() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.update(|_, tx| tx.focus("page", false));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("help-panel").is_none(), "the card starts hidden");

    rt.key(KeyEvent {
        key: Key::Command('?'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.help_open, "Ctrl+? opens the reference");
    assert!(rt.find("help-panel").is_some(), "the card is on screen");
    assert!(
        rt.find("help-close").is_some(),
        "the card has a close control"
    );

    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.help_open, "Escape closes the reference");
    assert!(rt.find("help-panel").is_none(), "the card leaves the tree");
}

#[test]
fn zoom_indicator_only_shows_off_the_default_zoom() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("zoom-indicator-none").is_some(),
        "100 % has no readout"
    );
    rt.state.zoom_in();
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("zoom-indicator").is_some(),
        "a non-default zoom shows its percentage"
    );
}
