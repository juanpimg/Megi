//! Deep link (`megi://`, `.html` file association) resolver and `.desktop` generator (M11#3).
//!
//! Strictly validates incoming URLs/paths against control characters, unsafe schemes
//! (`javascript:`, `data:`), and non-HTML local files before passing targets to navigation.

use std::fmt;
use std::path::{Path, PathBuf};

/// Validated navigation target resolved from an OS deep link or file association.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeepLinkTarget {
    Url(String),
    About(String),
    LocalHtml(PathBuf),
}

/// Typed rejection error when resolving an untrusted deep link or CLI path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepLinkError {
    UnsupportedScheme,
    BlockedScheme,
    MissingTarget,
    InvalidFile,
}

impl fmt::Display for DeepLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedScheme => write!(f, "unsupported deep link scheme"),
            Self::BlockedScheme => write!(f, "blocked deep link target scheme"),
            Self::MissingTarget => write!(f, "missing deep link target"),
            Self::InvalidFile => write!(f, "invalid or missing local HTML file"),
        }
    }
}

impl std::error::Error for DeepLinkError {}

/// Resolves a `megi://...` URI, `file://...` URI, or local `.html`/`.htm` path safely.
pub fn parse_deep_link(input: &str) -> Result<DeepLinkTarget, DeepLinkError> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(DeepLinkError::MissingTarget);
    }
    let lower = trimmed.to_ascii_lowercase();

    if let Some(rest) = trimmed
        .strip_prefix("megi://")
        .or_else(|| trimmed.strip_prefix("MEGI://"))
    {
        return parse_megi_scheme(rest);
    }

    if lower.starts_with("javascript:") || lower.starts_with("data:") {
        return Err(DeepLinkError::BlockedScheme);
    }

    if let Some(raw_path) = trimmed.strip_prefix("file://") {
        let decoded = percent_decode(raw_path).map_err(|()| DeepLinkError::InvalidFile)?;
        return canonical_html_file(Path::new(&decoded));
    }

    if trimmed.contains("://") {
        if lower.starts_with("https://") || lower.starts_with("http://") {
            return Ok(DeepLinkTarget::Url(trimmed.to_owned()));
        }
        return Err(DeepLinkError::UnsupportedScheme);
    }

    canonical_html_file(Path::new(trimmed))
}

/// Generates a freedesktop `.desktop` entry registering `.html` + `x-scheme-handler/megi`.
pub fn desktop_entry_contents(exec_path: &str) -> String {
    let clean_exec: String = exec_path.chars().filter(|c| !c.is_control()).collect();
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Megi Browser\n\
         Comment=Motor web 100% Rust\n\
         Exec={clean_exec} %u\n\
         Terminal=false\n\
         Categories=Network;WebBrowser;\n\
         MimeType=text/html;x-scheme-handler/megi;\n"
    )
}

fn parse_megi_scheme(rest: &str) -> Result<DeepLinkTarget, DeepLinkError> {
    let (host, query) = match rest.split_once('?') {
        Some((h, q)) => (h.trim_end_matches('/'), Some(q)),
        None => (rest.trim_end_matches('/'), None),
    };
    match host.to_ascii_lowercase().as_str() {
        "megi" | "history" | "config" | "memory" | "performance" | "crashes" => Ok(
            DeepLinkTarget::About(format!("about:{}", host.to_ascii_lowercase())),
        ),
        "open" => {
            let q = query.ok_or(DeepLinkError::MissingTarget)?;
            let raw_url = q
                .split('&')
                .find_map(|pair| pair.strip_prefix("url="))
                .ok_or(DeepLinkError::MissingTarget)?;
            let decoded = percent_decode(raw_url).map_err(|()| DeepLinkError::BlockedScheme)?;
            let trimmed = decoded.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
                return Err(DeepLinkError::BlockedScheme);
            }
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("https://") || lower.starts_with("http://") {
                Ok(DeepLinkTarget::Url(trimmed.to_owned()))
            } else {
                Err(DeepLinkError::BlockedScheme)
            }
        }
        _ => Err(DeepLinkError::UnsupportedScheme),
    }
}

fn canonical_html_file(path: &Path) -> Result<DeepLinkTarget, DeepLinkError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ext != "html" && ext != "htm" {
        return Err(DeepLinkError::InvalidFile);
    }
    let meta = std::fs::metadata(path).map_err(|_| DeepLinkError::InvalidFile)?;
    if !meta.is_file() {
        return Err(DeepLinkError::InvalidFile);
    }
    let canonical = std::fs::canonicalize(path).map_err(|_| DeepLinkError::InvalidFile)?;
    Ok(DeepLinkTarget::LocalHtml(canonical))
}

fn percent_decode(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(());
            }
            let hi = (bytes[i + 1] as char).to_digit(16).ok_or(())? as u8;
            let lo = (bytes[i + 2] as char).to_digit(16).ok_or(())? as u8;
            out.push((hi << 4) | lo);
            i += 3;
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}
