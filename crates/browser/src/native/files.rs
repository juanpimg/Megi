//! Native `<input type=file>` selection and WHATWG `C:\fakepath\` DOM reflection.
//!
//! Host filesystem paths stay strictly inside [`SelectedFile::host_path`] in the
//! privileged browser process; the DOM receives only `C:\fakepath\<name>`
//! (WHATWG HTML §4.10.5.3.4).

use std::path::{Path, PathBuf};

use megi_webview::core::{Attribute, Document, NodeId};

use super::permissions::{Capability, PermissionBroker, PermissionDecision, PermissionState};
use crate::platform::{FileFilter, NativeDialogOutcome, OpenFileRequest, OsDialogs};

/// Host descriptor for an `<input type=file>` activation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInputSpec {
    pub title: String,
    pub accept: Vec<String>,
    pub multiple: bool,
    pub default_dir: Option<PathBuf>,
}

/// Verified regular file chosen by the user through the native picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedFile {
    pub host_path: PathBuf,
    pub file_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
}

/// Outcome of an `<input type=file>` OS dialog flow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSelectionOutcome {
    Selected(Vec<SelectedFile>),
    Cancelled,
    PermissionDenied,
    Unavailable,
}

/// Parses an HTML `accept` attribute string into native [`FileFilter`] entries
/// (WHATWG HTML §4.10.5.1.18).
pub fn parse_accept_filters(accept: &str) -> Vec<FileFilter> {
    let mut filters = Vec::new();
    for raw in accept.split(',') {
        let token = raw.trim().to_ascii_lowercase();
        if token.is_empty() {
            continue;
        }
        if let Some(ext) = token.strip_prefix('.') {
            if !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                filters.push(FileFilter {
                    label: format!(".{ext}"),
                    extensions: vec![ext.to_owned()],
                });
            }
            continue;
        }
        let exts: Vec<&str> = match token.as_str() {
            "image/*" => vec!["png", "jpg", "jpeg", "gif", "webp", "svg"],
            "audio/*" => vec!["wav", "flac", "ogg", "opus"],
            "video/*" => vec!["webm", "mp4", "ogv"],
            "text/plain" => vec!["txt"],
            "text/html" => vec!["html", "htm"],
            "application/pdf" => vec!["pdf"],
            "application/json" => vec!["json"],
            _ => Vec::new(),
        };
        if !exts.is_empty() {
            filters.push(FileFilter {
                label: token,
                extensions: exts.into_iter().map(str::to_owned).collect(),
            });
        }
    }
    filters
}

/// Checks permission via `broker`, opens the OS file picker, validates selected regular files,
/// and enforces the `multiple` constraint.
pub fn select_files_for_input(
    broker: &mut PermissionBroker,
    origin: &str,
    spec: &FileInputSpec,
    dialogs: &OsDialogs,
    prompt: impl FnOnce() -> PermissionDecision,
) -> FileSelectionOutcome {
    if broker.request(origin, Capability::FilePicker, prompt) != PermissionState::Granted {
        return FileSelectionOutcome::PermissionDenied;
    }

    let filters = if spec.accept.is_empty() {
        Vec::new()
    } else {
        parse_accept_filters(&spec.accept.join(","))
    };

    let req = OpenFileRequest {
        title: if spec.title.trim().is_empty() {
            "Seleccionar archivo".to_owned()
        } else {
            spec.title.clone()
        },
        default_dir: spec.default_dir.clone(),
        multiple: spec.multiple,
        filters,
    };

    let raw_paths = match dialogs.open_file(&req) {
        NativeDialogOutcome::Selected(p) => vec![p],
        NativeDialogOutcome::SelectedMany(ps) => ps,
        NativeDialogOutcome::Cancelled => return FileSelectionOutcome::Cancelled,
        NativeDialogOutcome::Unavailable => return FileSelectionOutcome::Unavailable,
    };

    let mut selected = Vec::new();
    for path in raw_paths {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        selected.push(SelectedFile {
            mime_type: mime_for_path(&path).to_owned(),
            size_bytes: meta.len(),
            file_name: name,
            host_path: path,
        });
        if !spec.multiple {
            break;
        }
    }

    if selected.is_empty() {
        FileSelectionOutcome::Cancelled
    } else {
        FileSelectionOutcome::Selected(selected)
    }
}

/// Reflects chosen files into an `<input type=file>` DOM element without exposing host paths
/// (WHATWG HTML §4.10.5.3.4 `C:\fakepath\<name>`).
pub fn apply_file_selection_to_dom(doc: &mut Document, input_id: NodeId, files: &[SelectedFile]) {
    let Some(el) = doc.node_mut(input_id).as_element_mut() else {
        return;
    };
    if let Some(first) = files.first() {
        el.set_attribute(
            Attribute::new("value", format!(r"C:\fakepath\{}", first.file_name)),
            true,
        );
        el.set_attribute(
            Attribute::new("data-megi-file-count", files.len().to_string()),
            true,
        );
    } else {
        el.remove_attribute("value");
        el.remove_attribute("data-megi-file-count");
    }
}

fn mime_for_path(path: &Path) -> &'static str {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return "application/octet-stream";
    };
    match ext.to_ascii_lowercase().as_str() {
        "txt" | "md" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}
