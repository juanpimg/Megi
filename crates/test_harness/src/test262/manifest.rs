//! Read the pinned Test262 tree manifest (`tests/test262/MANIFEST.json`).
//!
//! Schema v2 describes a real `tc39/test262` checkout or the vendored subset:
//! the upstream revision, the default bounded directories, and a SHA-256 over
//! every vendored file. Per-file pins are folded into one tree digest so the
//! manifest stays small while any fixture edit is still detected by
//! `tools/test262_pin.py --check` and `tools/test262_report.py`.

use std::path::{Path, PathBuf};

/// Schema accepted by this module.
pub const SCHEMA: &str = "megi-test262-manifest/2";

/// One pinned Test262 tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Upstream commit the vendored subset came from.
    pub revision: String,
    /// Where the tree came from.
    pub repository: String,
    /// Human-readable scope; reproduced in every published report.
    pub scope: String,
    /// Directories (relative to `test/`) run by default.
    pub default_paths: Vec<String>,
    /// SHA-256 over sorted `path\0sha256\n` lines of every vendored file.
    pub tree_sha256: String,
    /// Number of vendored files the digest covers.
    pub files: usize,
}

/// Root of the pinned fixtures.
pub fn test262_root(root: &Path) -> PathBuf {
    root.join("tests").join("test262")
}

/// Root of the vendored upstream-style tree (`test/` + `harness/`).
pub fn vendored_tree(root: &Path) -> PathBuf {
    test262_root(root).join("tree")
}

/// Load and validate the manifest. A malformed manifest is a harness error.
pub fn load(root: &Path) -> Result<Manifest, String> {
    let path = test262_root(root).join("MANIFEST.json");
    let bytes =
        std::fs::read(&path).map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid manifest {}: {error}", path.display()))?;
    from_value(&value).map_err(|error| format!("{}: {error}", path.display()))
}

fn from_value(value: &serde_json::Value) -> Result<Manifest, String> {
    if value.get("schema").and_then(serde_json::Value::as_str) != Some(SCHEMA) {
        return Err(format!("unsupported manifest schema (expected {SCHEMA})"));
    }
    let text = |name: &str| {
        value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("missing string {name}"))
    };
    let revision = text("revision")?;
    if revision.len() < 7 {
        return Err(format!("revision {revision:?} is too short to be a commit"));
    }
    let default_paths: Vec<String> = value
        .get("default_paths")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "missing default_paths array".to_owned())?
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "default_paths entries must be strings".to_owned())
        })
        .collect::<Result<_, _>>()?;
    if default_paths.is_empty() {
        return Err("default_paths is empty".to_owned());
    }
    let files = value
        .get("files")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| "missing integer files".to_owned())?;
    Ok(Manifest {
        revision,
        repository: text("repository")?,
        scope: text("scope")?,
        default_paths,
        tree_sha256: text("tree_sha256")?,
        files: usize::try_from(files).map_err(|_| "files is too large".to_owned())?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> serde_json::Value {
        serde_json::json!({
            "schema": SCHEMA,
            "revision": "b0f0d09",
            "repository": "https://github.com/tc39/test262",
            "scope": "upstream Test262",
            "default_paths": ["language/expressions/addition"],
            "tree_sha256": "a".repeat(64),
            "files": 1
        })
    }

    #[test]
    fn reads_schema_v2() {
        let manifest = from_value(&valid()).expect("valid manifest");
        assert_eq!(manifest.revision, "b0f0d09");
        assert_eq!(manifest.default_paths, ["language/expressions/addition"]);
        assert_eq!(manifest.files, 1);
    }

    #[test]
    fn rejects_the_locally_authored_schema() {
        let mut value = valid();
        value["schema"] = serde_json::json!("megi-test262-manifest/1");
        assert!(from_value(&value).unwrap_err().contains("unsupported"));
    }

    #[test]
    fn rejects_empty_default_paths() {
        let mut value = valid();
        value["default_paths"] = serde_json::json!([]);
        assert!(from_value(&value).unwrap_err().contains("empty"));
    }
}
