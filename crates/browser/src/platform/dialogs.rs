//! Native OS file-picker and alert/confirm dialogs with headless-safe fallback (M5#5).
//!
//! Pure safe `std` implementation (`#![forbid(unsafe_code)]`) invoking desktop portals/helpers:
//! - Linux desktop (`WAYLAND_DISPLAY` or `DISPLAY`): `zenity` or `kdialog` via pure argv
//! - macOS: `osascript` with `on run argv`
//! - Windows: `powershell` WinForms with `MEGI_DLG_*` environment variables (zero interpolation)

use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::clipboard::{find_executable, has_env};

/// Active OS dialog helper backend detected at startup or injected by tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogBackendKind {
    Zenity,
    Kdialog,
    Osascript,
    PowerShell,
    Unavailable,
}

/// File extension filter passed to native Open/Save dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub label: String,
    pub extensions: Vec<String>,
}

/// Request parameters for a native "Save File" dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveFileRequest {
    pub title: String,
    pub default_dir: Option<PathBuf>,
    pub default_name: String,
    pub filters: Vec<FileFilter>,
}

/// Request parameters for a native "Open File" dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenFileRequest {
    pub title: String,
    pub default_dir: Option<PathBuf>,
    pub multiple: bool,
    pub filters: Vec<FileFilter>,
}

/// Request parameters for a native alert/confirmation dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageDialogRequest {
    pub title: String,
    pub message: String,
}

/// Outcome of a native file dialog invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeDialogOutcome {
    Selected(PathBuf),
    SelectedMany(Vec<PathBuf>),
    Cancelled,
    Unavailable,
}

/// Outcome of a native yes/no confirmation dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeConfirmOutcome {
    Accepted,
    Cancelled,
    Unavailable,
}

/// Native desktop dialog dispatcher.
#[derive(Clone, Debug)]
pub struct OsDialogs {
    backend: DialogBackendKind,
    binary: PathBuf,
}

impl OsDialogs {
    /// Detects an OS dialog backend only when a graphical session is active.
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            if has_env("WAYLAND_DISPLAY") || has_env("DISPLAY") {
                if let Some(bin) = find_executable("zenity") {
                    return Self::with_backend_binary(DialogBackendKind::Zenity, bin);
                }
                if let Some(bin) = find_executable("kdialog") {
                    return Self::with_backend_binary(DialogBackendKind::Kdialog, bin);
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(bin) = find_executable("osascript") {
                return Self::with_backend_binary(DialogBackendKind::Osascript, bin);
            }
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(bin) = find_executable("powershell") {
                return Self::with_backend_binary(DialogBackendKind::PowerShell, bin);
            }
        }
        Self::unavailable()
    }

    /// Returns a non-interactive stub that always yields `Unavailable`.
    pub fn unavailable() -> Self {
        Self {
            backend: DialogBackendKind::Unavailable,
            binary: PathBuf::new(),
        }
    }

    /// Creates a dispatcher targeting a specific binary path (used by offline tests).
    pub fn with_backend_binary(backend: DialogBackendKind, binary: PathBuf) -> Self {
        Self { backend, binary }
    }

    /// Returns the detected or configured backend kind.
    pub const fn backend(&self) -> DialogBackendKind {
        self.backend
    }

    /// Opens a native "Save File" dialog.
    pub fn save_file(&self, req: &SaveFileRequest) -> NativeDialogOutcome {
        let initial = initial_save_path(req.default_dir.as_deref(), &req.default_name);
        match self.backend {
            DialogBackendKind::Unavailable => NativeDialogOutcome::Unavailable,
            DialogBackendKind::Zenity => {
                let mut args = vec![
                    "--file-selection".to_owned(),
                    "--save".to_owned(),
                    "--confirm-overwrite".to_owned(),
                    "--title".to_owned(),
                    sanitize_text(&req.title, 128),
                    "--filename".to_owned(),
                    initial.to_string_lossy().into_owned(),
                ];
                push_zenity_filters(&req.filters, &mut args);
                run_path_dialog(&self.binary, &args, false)
            }
            DialogBackendKind::Kdialog => {
                let mut args = vec![
                    "--getsavefilename".to_owned(),
                    initial.to_string_lossy().into_owned(),
                ];
                if let Some(filter) = kdialog_filter(&req.filters) {
                    args.push(filter);
                }
                args.push("--title".to_owned());
                args.push(sanitize_text(&req.title, 128));
                run_path_dialog(&self.binary, &args, false)
            }
            DialogBackendKind::Osascript => {
                let script = "on run argv\nPOSIX path of (choose file name with prompt (item 1 of argv) default name (item 2 of argv))\nend run";
                let args = vec![
                    "-e".to_owned(),
                    script.to_owned(),
                    sanitize_text(&req.title, 128),
                    sanitize_text(&req.default_name, 128),
                ];
                run_path_dialog(&self.binary, &args, false)
            }
            DialogBackendKind::PowerShell => run_powershell_save(self, req),
        }
    }

    /// Opens a native "Open File" dialog (single or multi-select).
    pub fn open_file(&self, req: &OpenFileRequest) -> NativeDialogOutcome {
        match self.backend {
            DialogBackendKind::Unavailable => NativeDialogOutcome::Unavailable,
            DialogBackendKind::Zenity => {
                let mut args = vec![
                    "--file-selection".to_owned(),
                    "--title".to_owned(),
                    sanitize_text(&req.title, 128),
                ];
                if req.multiple {
                    args.push("--multiple".to_owned());
                    args.push("--separator=\n".to_owned());
                }
                if let Some(dir) = &req.default_dir {
                    args.push("--filename".to_owned());
                    args.push(dir.to_string_lossy().into_owned());
                }
                push_zenity_filters(&req.filters, &mut args);
                run_path_dialog(&self.binary, &args, req.multiple)
            }
            DialogBackendKind::Kdialog => {
                let start = req
                    .default_dir
                    .as_deref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| ".".to_owned());
                let mut args = vec!["--getopenfilename".to_owned(), start];
                if let Some(filter) = kdialog_filter(&req.filters) {
                    args.push(filter);
                }
                if req.multiple {
                    args.push("--multiple".to_owned());
                    args.push("--separate-output".to_owned());
                }
                args.push("--title".to_owned());
                args.push(sanitize_text(&req.title, 128));
                run_path_dialog(&self.binary, &args, req.multiple)
            }
            DialogBackendKind::Osascript => {
                let script = if req.multiple {
                    "on run argv\nset out to \"\"\nrepeat with f in (choose file with prompt (item 1 of argv) with multiple selections allowed)\nset out to out & (POSIX path of f) & linefeed\nend repeat\nout\nend run"
                } else {
                    "on run argv\nPOSIX path of (choose file with prompt (item 1 of argv))\nend run"
                };
                let args = vec![
                    "-e".to_owned(),
                    script.to_owned(),
                    sanitize_text(&req.title, 128),
                ];
                run_path_dialog(&self.binary, &args, req.multiple)
            }
            DialogBackendKind::PowerShell => run_powershell_open(self, req),
        }
    }

    /// Opens a native yes/no confirmation prompt.
    pub fn confirm(&self, req: &MessageDialogRequest) -> NativeConfirmOutcome {
        let title = sanitize_text(&req.title, 128);
        let msg = sanitize_text(&req.message, 512);
        let args = match self.backend {
            DialogBackendKind::Unavailable => return NativeConfirmOutcome::Unavailable,
            DialogBackendKind::Zenity => {
                vec!["--question".to_owned(), "--title".to_owned(), title, "--text".to_owned(), msg]
            }
            DialogBackendKind::Kdialog => {
                vec!["--yesno".to_owned(), msg, "--title".to_owned(), title]
            }
            DialogBackendKind::Osascript => vec![
                "-e".to_owned(),
                "on run argv\ndisplay dialog (item 2 of argv) with title (item 1 of argv) buttons {\"Cancel\", \"OK\"} default button \"OK\"\nend run".to_owned(),
                title,
                msg,
            ],
            DialogBackendKind::PowerShell => {
                let out = Command::new(&self.binary)
                    .args([
                        "-NoProfile",
                        "-Command",
                        "Add-Type -AssemblyName System.Windows.Forms; $r=[System.Windows.Forms.MessageBox]::Show($env:MEGI_DLG_MSG,$env:MEGI_DLG_TITLE,'YesNo'); if($r -eq 'Yes'){exit 0}else{exit 1}",
                    ])
                    .env("MEGI_DLG_TITLE", &title)
                    .env("MEGI_DLG_MSG", &msg)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                return match out {
                    Ok(s) if s.success() => NativeConfirmOutcome::Accepted,
                    Ok(_) => NativeConfirmOutcome::Cancelled,
                    Err(_) => NativeConfirmOutcome::Unavailable,
                };
            }
        };
        match Command::new(&self.binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(s) if s.success() => NativeConfirmOutcome::Accepted,
            Ok(_) => NativeConfirmOutcome::Cancelled,
            Err(_) => NativeConfirmOutcome::Unavailable,
        }
    }

    /// Opens a native informational alert; returns `true` if acknowledged by user.
    pub fn alert(&self, req: &MessageDialogRequest) -> bool {
        let title = sanitize_text(&req.title, 128);
        let msg = sanitize_text(&req.message, 512);
        let args = match self.backend {
            DialogBackendKind::Unavailable => return false,
            DialogBackendKind::Zenity => {
                vec![
                    "--info".to_owned(),
                    "--title".to_owned(),
                    title,
                    "--text".to_owned(),
                    msg,
                ]
            }
            DialogBackendKind::Kdialog => {
                vec!["--msgbox".to_owned(), msg, "--title".to_owned(), title]
            }
            DialogBackendKind::Osascript => vec![
                "-e".to_owned(),
                "on run argv\ndisplay alert (item 1 of argv) message (item 2 of argv)\nend run"
                    .to_owned(),
                title,
                msg,
            ],
            DialogBackendKind::PowerShell => {
                return Command::new(&self.binary)
                    .args([
                        "-NoProfile",
                        "-Command",
                        "Add-Type -AssemblyName System.Windows.Forms; [void][System.Windows.Forms.MessageBox]::Show($env:MEGI_DLG_MSG,$env:MEGI_DLG_TITLE,'OK')",
                    ])
                    .env("MEGI_DLG_TITLE", &title)
                    .env("MEGI_DLG_MSG", &msg)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
            }
        };
        Command::new(&self.binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
}

fn run_path_dialog(
    binary: &std::path::Path,
    args: &[String],
    multiple: bool,
) -> NativeDialogOutcome {
    let Ok(output) = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return NativeDialogOutcome::Unavailable;
    };
    if !output.status.success() {
        return NativeDialogOutcome::Cancelled;
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let paths: Vec<PathBuf> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        NativeDialogOutcome::Cancelled
    } else if multiple {
        NativeDialogOutcome::SelectedMany(paths)
    } else {
        NativeDialogOutcome::Selected(paths.into_iter().next().unwrap_or_default())
    }
}

fn run_powershell_save(dlg: &OsDialogs, req: &SaveFileRequest) -> NativeDialogOutcome {
    let Ok(output) = Command::new(&dlg.binary)
        .args([
            "-NoProfile",
            "-Command",
            "Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.SaveFileDialog; $d.Title=$env:MEGI_DLG_TITLE; $d.FileName=$env:MEGI_DLG_NAME; if($d.ShowDialog() -eq 'OK'){Write-Output $d.FileName}else{exit 1}",
        ])
        .env("MEGI_DLG_TITLE", sanitize_text(&req.title, 128))
        .env("MEGI_DLG_NAME", sanitize_text(&req.default_name, 128))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return NativeDialogOutcome::Unavailable;
    };
    if !output.status.success() {
        return NativeDialogOutcome::Cancelled;
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if path.is_empty() {
        NativeDialogOutcome::Cancelled
    } else {
        NativeDialogOutcome::Selected(PathBuf::from(path))
    }
}

fn run_powershell_open(dlg: &OsDialogs, req: &OpenFileRequest) -> NativeDialogOutcome {
    let script = if req.multiple {
        "Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Title=$env:MEGI_DLG_TITLE; $d.Multiselect=$true; if($d.ShowDialog() -eq 'OK'){$d.FileNames | ForEach-Object {Write-Output $_}}else{exit 1}"
    } else {
        "Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.OpenFileDialog; $d.Title=$env:MEGI_DLG_TITLE; if($d.ShowDialog() -eq 'OK'){Write-Output $d.FileName}else{exit 1}"
    };
    let Ok(output) = Command::new(&dlg.binary)
        .args(["-NoProfile", "-Command", script])
        .env("MEGI_DLG_TITLE", sanitize_text(&req.title, 128))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return NativeDialogOutcome::Unavailable;
    };
    if !output.status.success() {
        return NativeDialogOutcome::Cancelled;
    }
    let paths: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    if paths.is_empty() {
        NativeDialogOutcome::Cancelled
    } else if req.multiple {
        NativeDialogOutcome::SelectedMany(paths)
    } else {
        NativeDialogOutcome::Selected(paths.into_iter().next().unwrap_or_default())
    }
}

fn initial_save_path(default_dir: Option<&std::path::Path>, default_name: &str) -> PathBuf {
    let clean = sanitize_text(default_name, 128);
    match default_dir {
        Some(dir) => dir.join(clean),
        None => PathBuf::from(clean),
    }
}

fn push_zenity_filters(filters: &[FileFilter], args: &mut Vec<String>) {
    for filter in filters {
        if filter.extensions.is_empty() {
            continue;
        }
        let globs: Vec<String> = filter
            .extensions
            .iter()
            .map(|ext| format!("*.{}", sanitize_text(ext, 16)))
            .collect();
        args.push(format!(
            "--file-filter={} | {}",
            sanitize_text(&filter.label, 64),
            globs.join(" ")
        ));
    }
}

fn kdialog_filter(filters: &[FileFilter]) -> Option<String> {
    let mut parts = Vec::new();
    for filter in filters {
        for ext in &filter.extensions {
            parts.push(format!("*.{}", sanitize_text(ext, 16)));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

fn sanitize_text(input: &str, max_chars: usize) -> String {
    input
        .chars()
        .filter(|&ch| ch != '\0' && (!ch.is_control() || ch == '\n'))
        .take(max_chars)
        .collect()
}
