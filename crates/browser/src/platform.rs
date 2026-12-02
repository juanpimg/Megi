//! Native OS platform integration for clipboard and file/message dialogs (M5#5).
//!
//! Leaf module relying exclusively on `std`: delegates to installed OS utilities when a
//! graphical session is present (`wl-copy`/`wl-paste`/`xclip`/`xsel`/`zenity`/`kdialog` on
//! Linux, `pbcopy`/`pbpaste`/`osascript` on macOS, `clip`/`powershell` on Windows) and
//! always provides deterministic in-process fallbacks for headless environments and CI.

mod clipboard;
mod dialogs;

pub use clipboard::{
    ClipboardBackendKind, ClipboardWriteOutcome, MAX_CLIPBOARD_BYTES, OsClipboard,
};
pub(crate) use clipboard::{find_executable, has_env};
pub use dialogs::{
    DialogBackendKind, FileFilter, MessageDialogRequest, NativeConfirmOutcome, NativeDialogOutcome,
    OpenFileRequest, OsDialogs, SaveFileRequest,
};
