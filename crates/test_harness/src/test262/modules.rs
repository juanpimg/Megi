//! Module resolution hooks for Test262 `flags: [module]` cases.
//!
//! Test262 imports are relative (`./dep.js`) and live next to the test file
//! (INTERPRETING.md, "Modules"). The resolver turns a specifier into a
//! `file://` URL against the test directory and the loader reads that file, so
//! `_FIXTURE.js` helpers and nested imports work without network access.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use megi_js::{JsError, JsRuntime};

/// Install a file-based resolver/loader rooted at the case directory.
pub(super) fn install_module_hooks(runtime: &mut JsRuntime, dir: &Path) {
    let directory = dir.to_path_buf();
    runtime.set_module_resolver(Arc::new(move |specifier: &str, base: &str| {
        Ok(resolve_specifier(specifier, base, &directory))
    }));
    runtime.set_module_loader(Arc::new(|url: &str| {
        let path = url.strip_prefix("file://").unwrap_or(url);
        std::fs::read_to_string(path)
            .map_err(|error| JsError::ModuleNotFound(format!("{path}: {error}")))
    }));
}

/// Resolve a relative module specifier against a `file://` base URL.
///
/// The base may be a directory URL (`.../dir/`) or the URL of the importing
/// module itself (`.../dir/file.js`); in the second case the file name is
/// dropped first. Non-relative specifiers return `None` so the host resolver
/// keeps handling them.
fn resolve_specifier(specifier: &str, base: &str, fallback: &Path) -> Option<String> {
    if !(specifier.starts_with("./") || specifier.starts_with("../")) {
        return None;
    }
    let (mut directory, is_url) = match base.strip_prefix("file://") {
        Some(path) => (PathBuf::from(path), true),
        None => (fallback.to_path_buf(), false),
    };
    if is_url && !base.ends_with('/') {
        directory.pop();
    }
    Some(format!(
        "file://{}",
        normalize(&directory.join(specifier)).display()
    ))
}

/// Lexically remove `.`/`..` components without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_removes_parent_components() {
        assert_eq!(
            normalize(Path::new("/a/b/../c/./d.js")),
            PathBuf::from("/a/c/d.js")
        );
    }

    #[test]
    fn directory_base_joins_the_specifier() {
        assert_eq!(
            resolve_specifier("./dep.js", "file:///a/b/", Path::new("/fallback")).as_deref(),
            Some("file:///a/b/dep.js")
        );
    }

    #[test]
    fn file_base_resolves_next_to_the_importer() {
        assert_eq!(
            resolve_specifier("./dep.js", "file:///a/b/main.js", Path::new("/fallback")).as_deref(),
            Some("file:///a/b/dep.js")
        );
        assert_eq!(
            resolve_specifier("../up.js", "file:///a/b/main.js", Path::new("/fallback")).as_deref(),
            Some("file:///a/up.js")
        );
    }

    #[test]
    fn non_relative_specifier_is_left_to_the_host() {
        assert_eq!(
            resolve_specifier("fs", "file:///a/", Path::new("/fallback")),
            None
        );
    }

    #[test]
    fn non_url_base_uses_the_case_directory() {
        assert_eq!(
            resolve_specifier("./x.js", "inline-script", Path::new("/cases")).as_deref(),
            Some("file:///cases/x.js")
        );
    }
}
