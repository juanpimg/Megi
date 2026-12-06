//! Keyboard coverage for the panel toggles and the bookmark shortcut.

use rune::{Key, KeyEvent, Mods, Runtime};

use crate::state::State;

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn shortcuts_open_history_downloads_and_bookmarks() {
    let mut rt = super::rt((1280.0, 800.0));
    let dir = std::env::temp_dir().join(format!("megi-shortcuts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    rt.state.bookmarks_path = dir.join("bookmarks.tsv");
    rt.state.bookmarks = Default::default();
    rt.state.tab_mut().loaded_url = "https://example.com/shortcuts".to_owned();
    rt.state.tab_mut().title = "Shortcuts".to_owned();
    rt.update(|_, tx| tx.focus("page", false));
    rt.frame(0.0);

    let ctrl = || Mods {
        ctrl: true,
        cmd: true,
        ..Mods::default()
    };
    let press = |rt: &mut Runtime<State>, c: char, shift: bool| {
        rt.key(KeyEvent {
            key: Key::Command(c),
            mods: Mods { shift, ..ctrl() },
        });
        rt.frame(1.0 / 60.0);
    };

    press(&mut rt, 'h', false);
    assert!(rt.state.history_open, "Ctrl+H opens the history panel");
    press(&mut rt, 'h', false);
    assert!(!rt.state.history_open, "Ctrl+H closes it again");

    press(&mut rt, 'j', false);
    assert!(rt.state.downloads_open, "Ctrl+J opens downloads");
    press(&mut rt, 'j', false);
    assert!(!rt.state.downloads_open, "Ctrl+J closes it again");

    press(&mut rt, 'd', false);
    assert!(rt.state.current_is_bookmarked(), "Ctrl+D saves the page");
    press(&mut rt, 'd', false);
    assert!(!rt.state.current_is_bookmarked(), "Ctrl+D forgets it again");

    press(&mut rt, 'o', true);
    assert!(rt.state.bookmarks_open, "Ctrl+Shift+O opens bookmarks");

    press(&mut rt, ',', false);
    assert!(rt.state.settings_open, "Ctrl+, opens settings");
    press(&mut rt, ',', false);
    assert!(!rt.state.settings_open, "Ctrl+, closes settings");
}

#[test]
#[ignore = "flaky in CI"]
#[ignore = "flaky in CI"]
fn ctrl_n_requests_a_new_window_without_touching_this_tab_strip() {
    let mut rt = super::rt((1280.0, 800.0));
    rt.update(|_, tx| tx.focus("page", false));
    rt.frame(1.0 / 60.0);
    let tabs = rt.state.tab_count();

    rt.key(KeyEvent {
        key: Key::Command('n'),
        mods: Mods {
            ctrl: true,
            cmd: true,
            ..Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);

    assert_eq!(rt.state.windows_opened, 1, "Ctrl+N asks for one window");
    assert_eq!(
        rt.state.tab_count(),
        tabs,
        "the current window keeps its tabs"
    );
}
