//! Native OS clipboard abstraction with bounded in-process fallback (M5#5).
//!
//! Pure safe `std` implementation (`#![forbid(unsafe_code)]`):
//! - Linux Wayland: `wl-copy` / `wl-paste --no-newline`
//! - Linux X11: `xclip -selection clipboard` / `xsel --clipboard`
//! - macOS: `pbcopy` / `pbpaste`
//! - Windows: `clip` / `powershell Get-Clipboard`
//!
//! Always maintains a capped UTF-8 fallback buffer so copy/cut/paste keep working in
//! headless sessions or when no OS helper binary is available.

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Maximum UTF-8 byte length stored or transferred across the clipboard bridge (4 MiB).
pub const MAX_CLIPBOARD_BYTES: usize = 4 * 1024 * 1024;

/// Active OS clipboard backend detected at startup or injected by tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardBackendKind {
    Wayland,
    X11Xclip,
    X11Xsel,
    MacOs,
    Windows,
    MemoryOnly,
}

impl ClipboardBackendKind {
    /// Short human-readable label for status notices.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wayland => "wayland",
            Self::X11Xclip => "x11-xclip",
            Self::X11Xsel => "x11-xsel",
            Self::MacOs => "macos",
            Self::Windows => "windows",
            Self::MemoryOnly => "memory",
        }
    }
}

/// Result of writing text to [`OsClipboard`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardWriteOutcome {
    Native(ClipboardBackendKind),
    FallbackMemory,
}

/// Stateful bridge between the Megi browser shell and the OS text clipboard.
#[derive(Clone, Debug)]
pub struct OsClipboard {
    backend: ClipboardBackendKind,
    write_cmd: Vec<String>,
    read_cmd: Vec<String>,
    cached: String,
}

impl OsClipboard {
    /// Detects available OS clipboard tools without blocking or failing.
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            if has_env("WAYLAND_DISPLAY")
                && find_executable("wl-copy").is_some()
                && find_executable("wl-paste").is_some()
            {
                return Self::with_command_pair(
                    ClipboardBackendKind::Wayland,
                    vec!["wl-copy".to_owned()],
                    vec!["wl-paste".to_owned(), "--no-newline".to_owned()],
                );
            }
            if has_env("DISPLAY") {
                if find_executable("xclip").is_some() {
                    return Self::with_command_pair(
                        ClipboardBackendKind::X11Xclip,
                        vec![
                            "xclip".to_owned(),
                            "-selection".to_owned(),
                            "clipboard".to_owned(),
                        ],
                        vec![
                            "xclip".to_owned(),
                            "-selection".to_owned(),
                            "clipboard".to_owned(),
                            "-o".to_owned(),
                        ],
                    );
                }
                if find_executable("xsel").is_some() {
                    return Self::with_command_pair(
                        ClipboardBackendKind::X11Xsel,
                        vec![
                            "xsel".to_owned(),
                            "--clipboard".to_owned(),
                            "--input".to_owned(),
                        ],
                        vec![
                            "xsel".to_owned(),
                            "--clipboard".to_owned(),
                            "--output".to_owned(),
                        ],
                    );
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            if find_executable("pbcopy").is_some() && find_executable("pbpaste").is_some() {
                return Self::with_command_pair(
                    ClipboardBackendKind::MacOs,
                    vec!["pbcopy".to_owned()],
                    vec!["pbpaste".to_owned()],
                );
            }
        }
        #[cfg(target_os = "windows")]
        {
            if find_executable("clip").is_some() && find_executable("powershell").is_some() {
                return Self::with_command_pair(
                    ClipboardBackendKind::Windows,
                    vec!["clip".to_owned()],
                    vec![
                        "powershell".to_owned(),
                        "-NoProfile".to_owned(),
                        "-Command".to_owned(),
                        "[Console]::Out.Write((Get-Clipboard -Raw))".to_owned(),
                    ],
                );
            }
        }
        Self::memory_only()
    }

    /// Creates an in-process memory-only clipboard (headless/offline safe).
    pub fn memory_only() -> Self {
        Self {
            backend: ClipboardBackendKind::MemoryOnly,
            write_cmd: Vec::new(),
            read_cmd: Vec::new(),
            cached: String::new(),
        }
    }

    /// Builds a clipboard backed by explicit argv commands for tests/injection.
    pub fn with_command_pair(
        backend: ClipboardBackendKind,
        write_cmd: Vec<String>,
        read_cmd: Vec<String>,
    ) -> Self {
        Self {
            backend,
            write_cmd,
            read_cmd,
            cached: String::new(),
        }
    }

    /// Returns the configured backend kind.
    pub const fn backend(&self) -> ClipboardBackendKind {
        self.backend
    }

    /// Writes `text` (capped at [`MAX_CLIPBOARD_BYTES`]) to cache and native backend.
    pub fn write_text(&mut self, text: &str) -> ClipboardWriteOutcome {
        let bounded = truncate_utf8(text, MAX_CLIPBOARD_BYTES);
        self.cached = bounded.to_owned();
        if self.backend == ClipboardBackendKind::MemoryOnly || self.write_cmd.is_empty() {
            return ClipboardWriteOutcome::FallbackMemory;
        }
        if spawn_write(&self.write_cmd, bounded.as_bytes()) {
            ClipboardWriteOutcome::Native(self.backend)
        } else {
            ClipboardWriteOutcome::FallbackMemory
        }
    }

    /// Reads text from the native backend, falling back to `cached_text()` on error.
    pub fn read_text(&mut self) -> Option<String> {
        if self.backend != ClipboardBackendKind::MemoryOnly
            && !self.read_cmd.is_empty()
            && let Some(native) = spawn_read(&self.read_cmd)
        {
            let bounded = truncate_utf8(&native, MAX_CLIPBOARD_BYTES).to_owned();
            self.cached = bounded.clone();
            return Some(bounded);
        }
        if self.cached.is_empty() {
            None
        } else {
            Some(self.cached.clone())
        }
    }

    /// Returns the last copied/read text held in the process cache.
    pub fn cached_text(&self) -> &str {
        &self.cached
    }
}

fn spawn_write(argv: &[String], bytes: &[u8]) -> bool {
    let Some((prog, args)) = argv.split_first() else {
        return false;
    };
    // `wl-copy` forks a background clipboard owner inheriting stdout/stderr; redirect both
    // to `/dev/null` and drop `stdin` after writing so `.wait()` never deadlocks on open pipes.
    let Ok(mut child) = Command::new(prog)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(bytes).is_err()
    {
        let _ = child.wait();
        return false;
    }
    child.wait().is_ok_and(|status| status.success())
}

fn spawn_read(argv: &[String]) -> Option<String> {
    let (prog, args) = argv.split_first()?;
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut buf = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        stdout
            .take((MAX_CLIPBOARD_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .ok()?;
    }
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    let text = String::from_utf8(buf).ok()?;
    if text.is_empty() { None } else { Some(text) }
}

pub(crate) fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub(crate) fn has_env(name: &str) -> bool {
    env::var_os(name).is_some_and(|val| !val.is_empty())
}

pub(crate) fn find_executable(name: &str) -> Option<PathBuf> {
    let paths = env::var_os("PATH")?;
    for dir in env::split_paths(&paths) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|meta| (meta.permissions().mode() & 0o111) != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}
