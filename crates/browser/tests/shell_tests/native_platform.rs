//! Offline TDD & integration tests for M5#5 native OS clipboard and dialogs.
//!
//! Uses `OsClipboard::memory_only` / `OsClipboard::with_command_pair` and
//! `OsDialogs::with_backend_binary` / `OsDialogs::unavailable` with temporary POSIX
//! script stubs so every OS invocation path (UTF-8 stdin/stdout pipes, Zenity/Kdialog
//! argv construction, cancellation, multi-select, and graceful fallbacks) runs
//! deterministically without touching the user's live desktop session.

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use megi_browser::chrome::AddressBar;
use megi_browser::forms::TextEdit;
use megi_browser::platform::{
    ClipboardBackendKind, ClipboardWriteOutcome, DialogBackendKind, FileFilter,
    MAX_CLIPBOARD_BYTES, MessageDialogRequest, NativeConfirmOutcome, NativeDialogOutcome,
    OpenFileRequest, OsClipboard, OsDialogs, SaveFileRequest,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("megi-{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(unix)]
fn write_exec_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).expect("write stub script");
    let mut perms = fs::metadata(&path).expect("stat script").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");
    path
}

#[test]
fn clipboard_memory_fallback_and_size_cap() {
    let mut clip = OsClipboard::memory_only();
    assert_eq!(clip.backend(), ClipboardBackendKind::MemoryOnly);
    assert_eq!(clip.read_text(), None);

    let outcome = clip.write_text("hola mundo 🚀");
    assert_eq!(outcome, ClipboardWriteOutcome::FallbackMemory);
    assert_eq!(clip.cached_text(), "hola mundo 🚀");
    assert_eq!(clip.read_text().as_deref(), Some("hola mundo 🚀"));

    let huge = "a".repeat(MAX_CLIPBOARD_BYTES + 128);
    let _ = clip.write_text(&huge);
    assert_eq!(clip.cached_text().len(), MAX_CLIPBOARD_BYTES);
    assert_eq!(
        clip.read_text().as_deref().map(str::len),
        Some(MAX_CLIPBOARD_BYTES)
    );
}

#[cfg(unix)]
#[test]
fn clipboard_command_subprocess_roundtrip() {
    let tmp = TempDir::new("clip");
    let store = tmp.path().join("clip.txt");
    let writer = write_exec_script(
        tmp.path(),
        "stub-copy",
        &format!("cat > \"{}\"", store.display()),
    );
    let reader = write_exec_script(
        tmp.path(),
        "stub-paste",
        &format!("cat \"{}\"", store.display()),
    );

    let mut clip = OsClipboard::with_command_pair(
        ClipboardBackendKind::Wayland,
        vec![writer.to_string_lossy().into_owned()],
        vec![reader.to_string_lossy().into_owned()],
    );
    assert_eq!(clip.backend(), ClipboardBackendKind::Wayland);

    let sample = "https://example.org/café?a=1&b=2\nsecond line 🚀";
    assert_eq!(
        clip.write_text(sample),
        ClipboardWriteOutcome::Native(ClipboardBackendKind::Wayland)
    );
    assert_eq!(clip.read_text().as_deref(), Some(sample));

    // Failing write backend degrades to cached memory without panicking.
    let failing = write_exec_script(tmp.path(), "fail-copy", "exit 1");
    let mut degraded = OsClipboard::with_command_pair(
        ClipboardBackendKind::X11Xclip,
        vec![failing.to_string_lossy().into_owned()],
        vec![reader.to_string_lossy().into_owned()],
    );
    assert_eq!(
        degraded.write_text("fallback-value"),
        ClipboardWriteOutcome::FallbackMemory
    );
    assert_eq!(degraded.cached_text(), "fallback-value");
}

#[cfg(unix)]
#[test]
fn dialogs_zenity_and_kdialog_save_open_multiple_cancel_and_confirm() {
    let tmp = TempDir::new("dlg");
    let argv_log = tmp.path().join("argv.log");
    let zenity = write_exec_script(
        tmp.path(),
        "zenity",
        &format!(
            r#"
log="{}"
: > "$log"
for arg in "$@"; do
    printf '%s\n' "$arg" >> "$log"
done
case " $* " in
    *" --save "*) printf '%s\n' "/tmp/out.html" ;;
    *" --multiple "*) printf '%s\n%s\n' "/tmp/a.txt" "/tmp/b.txt" ;;
    *" --question "*) exit 0 ;;
    *" --info "*) exit 0 ;;
    *) exit 1 ;;
esac
"#,
            argv_log.display()
        ),
    );

    let dlg = OsDialogs::with_backend_binary(DialogBackendKind::Zenity, zenity);
    assert_eq!(dlg.backend(), DialogBackendKind::Zenity);

    let saved = dlg.save_file(&SaveFileRequest {
        title: "Guardar página".to_owned(),
        default_dir: Some(PathBuf::from("/tmp")),
        default_name: "page.html".to_owned(),
        filters: vec![FileFilter {
            label: "HTML".to_owned(),
            extensions: vec!["html".to_owned()],
        }],
    });
    assert_eq!(
        saved,
        NativeDialogOutcome::Selected(PathBuf::from("/tmp/out.html"))
    );
    let logged = fs::read_to_string(&argv_log).expect("read zenity log");
    assert!(logged.contains("--file-selection"));
    assert!(logged.contains("--save"));
    assert!(logged.contains("--confirm-overwrite"));

    let opened = dlg.open_file(&OpenFileRequest {
        title: "Abrir".to_owned(),
        default_dir: None,
        multiple: true,
        filters: Vec::new(),
    });
    assert_eq!(
        opened,
        NativeDialogOutcome::SelectedMany(vec![
            PathBuf::from("/tmp/a.txt"),
            PathBuf::from("/tmp/b.txt"),
        ])
    );

    assert_eq!(
        dlg.confirm(&MessageDialogRequest {
            title: "Confirmar".to_owned(),
            message: "¿Continuar?".to_owned(),
        }),
        NativeConfirmOutcome::Accepted
    );
    assert!(dlg.alert(&MessageDialogRequest {
        title: "Aviso".to_owned(),
        message: "Guardado".to_owned(),
    }));

    // Cancellation (`exit 1`) maps to `Cancelled`.
    let cancel_bin = write_exec_script(tmp.path(), "zenity-cancel", "exit 1");
    let cancel_dlg = OsDialogs::with_backend_binary(DialogBackendKind::Zenity, cancel_bin);
    assert_eq!(
        cancel_dlg.save_file(&SaveFileRequest {
            title: "Save".to_owned(),
            default_dir: None,
            default_name: "out.png".to_owned(),
            filters: Vec::new(),
        }),
        NativeDialogOutcome::Cancelled
    );
    assert_eq!(
        cancel_dlg.confirm(&MessageDialogRequest {
            title: "Ask".to_owned(),
            message: "Proceed?".to_owned(),
        }),
        NativeConfirmOutcome::Cancelled
    );

    // Kdialog branch verification.
    let kdialog = write_exec_script(
        tmp.path(),
        "kdialog",
        r#"
case "$1" in
    --getsavefilename) printf '%s\n' "/tmp/k_save.png" ;;
    --getopenfilename) printf '%s\n' "/tmp/k_open.html" ;;
    --yesno) exit 0 ;;
    --msgbox) exit 0 ;;
    *) exit 1 ;;
esac
"#,
    );
    let kd = OsDialogs::with_backend_binary(DialogBackendKind::Kdialog, kdialog);
    assert_eq!(
        kd.save_file(&SaveFileRequest {
            title: "Save".to_owned(),
            default_dir: Some(PathBuf::from("/tmp")),
            default_name: "k.png".to_owned(),
            filters: Vec::new(),
        }),
        NativeDialogOutcome::Selected(PathBuf::from("/tmp/k_save.png"))
    );
    assert_eq!(
        kd.open_file(&OpenFileRequest {
            title: "Open".to_owned(),
            default_dir: Some(PathBuf::from("/tmp")),
            multiple: false,
            filters: Vec::new(),
        }),
        NativeDialogOutcome::Selected(PathBuf::from("/tmp/k_open.html"))
    );
    assert_eq!(
        kd.confirm(&MessageDialogRequest {
            title: "Q".to_owned(),
            message: "Yes?".to_owned(),
        }),
        NativeConfirmOutcome::Accepted
    );
    assert!(kd.alert(&MessageDialogRequest {
        title: "Info".to_owned(),
        message: "OK".to_owned(),
    }));

    let unavailable = OsDialogs::unavailable();
    assert_eq!(unavailable.backend(), DialogBackendKind::Unavailable);
    assert_eq!(
        unavailable.save_file(&SaveFileRequest {
            title: "Save".to_owned(),
            default_dir: None,
            default_name: "a.png".to_owned(),
            filters: Vec::new(),
        }),
        NativeDialogOutcome::Unavailable
    );
    assert_eq!(
        unavailable.confirm(&MessageDialogRequest {
            title: "Q".to_owned(),
            message: "M".to_owned(),
        }),
        NativeConfirmOutcome::Unavailable
    );
    assert!(!unavailable.alert(&MessageDialogRequest {
        title: "A".to_owned(),
        message: "M".to_owned(),
    }));
}

#[test]
fn detect_is_safe_and_non_blocking() {
    let clip = OsClipboard::detect();
    let _ = clip.backend();
    let dlg = OsDialogs::detect();
    let _ = dlg.backend();
}

#[test]
fn address_bar_paste_text_and_text_edit_clear() {
    let mut bar = AddressBar::new();
    assert!(bar.paste_text("https://megi.dev/"));
    assert_eq!(bar.text(), "https://megi.dev/");
    assert_eq!(bar.clipboard(), "https://megi.dev/");

    let mut edit = TextEdit::new("hello");
    assert!(edit.clear());
    assert_eq!(edit.value(), "");
    assert_eq!(edit.caret(), 0);
    assert!(!edit.clear());
}
