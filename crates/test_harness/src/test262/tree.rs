//! Locate and walk a Test262 checkout (`test/` + `harness/`).
//!
//! The full upstream tree is not vendored: point `MEGI_TEST262_ROOT` at a
//! checkout (`git clone https://github.com/tc39/test262.git`) to run it. The
//! bounded subset pinned in `tests/test262/tree` is used when the variable is
//! unset, so the default run works offline.

use std::path::{Path, PathBuf};

use super::manifest;

/// Environment variable naming a full Test262 checkout.
pub const ROOT_ENV: &str = "MEGI_TEST262_ROOT";

/// One usable Test262 checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    root: PathBuf,
}

impl Tree {
    /// Open a checkout root that contains `test/` and `harness/`.
    pub fn open(root: PathBuf) -> Result<Self, String> {
        let tree = Self { root };
        if !tree.test_dir().is_dir() {
            return Err(format!(
                "{} is not a Test262 checkout: missing test/ (clone it with \
                 `git clone https://github.com/tc39/test262.git <dir>` and set {ROOT_ENV})",
                tree.root.display()
            ));
        }
        if !tree.harness_dir().is_dir() {
            return Err(format!(
                "{} is not a Test262 checkout: missing harness/",
                tree.root.display()
            ));
        }
        Ok(tree)
    }

    /// Resolve the checkout: explicit path, then `MEGI_TEST262_ROOT`, then the
    /// vendored subset under `tests/test262/tree`.
    pub fn discover(workspace: &Path, explicit: Option<&Path>) -> Result<Self, String> {
        let from_env = std::env::var_os(ROOT_ENV).map(PathBuf::from);
        let vendored = manifest::vendored_tree(workspace);
        let root = pick_root(explicit, from_env, vendored);
        Self::open(root)
    }

    /// Checkout root.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Directory holding the test files (`<root>/test`).
    pub fn test_dir(&self) -> PathBuf {
        self.root.join("test")
    }

    /// Directory holding the harness includes (`<root>/harness`).
    pub fn harness_dir(&self) -> PathBuf {
        self.root.join("harness")
    }

    /// Every standalone test below the given directories, sorted.
    ///
    /// `relative` entries are paths below `test/` (files or directories).
    /// `_FIXTURE` files are helpers, not tests (INTERPRETING.md, "Modules"),
    /// so they are never returned.
    pub fn collect(&self, relative: &[String]) -> Result<Vec<String>, String> {
        let base = self.test_dir();
        let mut tests = Vec::new();
        for entry in relative {
            if entry.split(['/', '\\']).any(|part| part == "..") {
                return Err(format!("invalid test path {entry:?}"));
            }
            let path = base.join(entry);
            if path.is_dir() {
                walk(&path, &base, &mut tests)?;
            } else if path.is_file() {
                push_test(&path, &base, &mut tests)?;
            } else {
                return Err(format!("no such Test262 path: {}", path.display()));
            }
        }
        tests.sort();
        tests.dedup();
        Ok(tests)
    }

    /// Every standalone test in the checkout, sorted.
    pub fn collect_all(&self) -> Result<Vec<String>, String> {
        let base = self.test_dir();
        let mut tests = Vec::new();
        walk(&base, &base, &mut tests)?;
        tests.sort();
        Ok(tests)
    }
}

fn pick_root(explicit: Option<&Path>, from_env: Option<PathBuf>, vendored: PathBuf) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .or(from_env)
        .unwrap_or(vendored)
}

fn walk(dir: &Path, base: &Path, tests: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk(&path, base, tests)?;
        } else {
            push_test(&path, base, tests)?;
        }
    }
    Ok(())
}

fn push_test(path: &Path, base: &Path, tests: &mut Vec<String>) -> Result<(), String> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("js") {
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name.contains("_FIXTURE") {
        return Ok(());
    }
    let relative = path
        .strip_prefix(base)
        .map_err(|_| format!("{} is outside {}", path.display(), base.display()))?;
    tests.push(relative.to_string_lossy().replace('\\', "/"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_tree() -> (PathBuf, Tree) {
        let root = std::env::temp_dir().join(format!(
            "megi-test262-tree-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(root.join("harness")).expect("harness dir");
        std::fs::create_dir_all(root.join("test/language/a")).expect("test dir");
        std::fs::create_dir_all(root.join("test/language/b")).expect("test dir");
        std::fs::write(root.join("test/language/a/1.js"), "1;").expect("fixture");
        std::fs::write(root.join("test/language/a/_FIXTURE.js"), "1;").expect("fixture");
        std::fs::write(root.join("test/language/a/notes.txt"), "x").expect("fixture");
        std::fs::write(root.join("test/language/b/2.js"), "2;").expect("fixture");
        let tree = Tree::open(root.clone()).expect("fake tree opens");
        (root, tree)
    }

    #[test]
    fn collect_all_skips_fixtures_and_non_js() {
        let (root, tree) = fake_tree();
        let all = tree.collect_all().expect("walk");
        assert_eq!(all, ["language/a/1.js", "language/b/2.js"]);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn collect_accepts_files_and_directories() {
        let (root, tree) = fake_tree();
        assert_eq!(
            tree.collect(&["language/a".to_owned()]).expect("walk"),
            ["language/a/1.js"]
        );
        assert_eq!(
            tree.collect(&["language/b/2.js".to_owned()]).expect("walk"),
            ["language/b/2.js"]
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn missing_path_is_an_error() {
        let (root, tree) = fake_tree();
        let error = tree.collect(&["language/nope".to_owned()]).unwrap_err();
        assert!(error.contains("no such Test262 path"), "{error}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn discovery_prefers_explicit_then_env_then_vendored() {
        let vendored = PathBuf::from("/repo/tests/test262/tree");
        let explicit = PathBuf::from("/explicit");
        let env = PathBuf::from("/from-env");
        assert_eq!(
            pick_root(Some(&explicit), Some(env.clone()), vendored.clone()),
            explicit
        );
        assert_eq!(
            pick_root(None, Some(env), vendored.clone()),
            PathBuf::from("/from-env")
        );
        assert_eq!(
            pick_root(None, None, vendored),
            PathBuf::from("/repo/tests/test262/tree")
        );
    }

    #[test]
    fn opening_a_non_checkout_names_the_clone_command() {
        let error = Tree::open(PathBuf::from("/definitely/not/test262")).unwrap_err();
        assert!(error.contains("git clone"), "{error}");
    }
}
