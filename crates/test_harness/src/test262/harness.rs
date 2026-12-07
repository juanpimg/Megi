//! Host bindings and harness-file resolution for Test262 cases.
//!
//! INTERPRETING.md ("Test262-Defined Bindings", "Host-Defined Functions")
//! requires `assert.js` and `sta.js` before every non-`raw` test, plus
//! `doneprintHandle.js` for `async` tests and the files named by `includes`, in
//! that order. The host also defines `print` and the `$262` object.
//!
//! Documented host gaps: `$262.createRealm`, `$262.detachArrayBuffer`,
//! `$262.gc`, `$262.agent`, `$262.AbstractModuleSource` and `$262.IsHTMLDDA`
//! are not provided (the Boa-backed realm exposes no such hooks), so tests that
//! need them are skipped with a reason instead of being reported as passing.

use std::path::{Path, PathBuf};

use super::frontmatter::Metadata;

/// Host-defined globals evaluated before any harness or test source.
pub const HOST_PRELUDE: &str = r#"(function () {
  var prints = [];
  globalThis.__test262_prints__ = prints;
  function define(name, value) {
    try { globalThis[name] = value; } catch (error) { /* fall through */ }
    if (globalThis[name] !== value) {
      Object.defineProperty(globalThis, name, {
        value: value, writable: true, configurable: true
      });
    }
  }
  function unsupported(name) {
    return function () {
      throw new Error("$262." + name + " is not supported by the Megi Test262 host");
    };
  }
  define("print", function (message) { prints.push(String(message)); });
  define("$262", {
    global: globalThis,
    evalScript: function (source) { return (0, eval)(String(source)); },
    gc: unsupported("gc"),
    createRealm: unsupported("createRealm"),
    detachArrayBuffer: unsupported("detachArrayBuffer")
  });
})();
"#;

/// The `harness/` directory of one Test262 checkout.
#[derive(Debug, Clone)]
pub struct Harness {
    dir: PathBuf,
}

impl Harness {
    /// Wrap a `harness/` directory.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Directory the includes are read from.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Read one harness include by its bare file name.
    ///
    /// Includes come from test metadata, so path separators are rejected: a
    /// test must not be able to read outside `harness/`.
    pub fn include(&self, name: &str) -> Result<String, String> {
        if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
            return Err(format!("invalid harness include name {name:?}"));
        }
        let path = self.dir.join(name);
        std::fs::read_to_string(&path)
            .map_err(|error| format!("cannot read harness include {}: {error}", path.display()))
    }

    /// Harness sources for one test, in evaluation order.
    ///
    /// Returns `(name, source)` pairs. `raw` tests get none, as required by
    /// INTERPRETING.md's `raw` flag.
    pub fn sources(
        &self,
        metadata: &Metadata,
        is_async: bool,
    ) -> Result<Vec<(String, String)>, String> {
        if metadata.has_flag("raw") {
            return Ok(Vec::new());
        }
        let mut names: Vec<&str> = vec!["assert.js", "sta.js"];
        if is_async {
            names.push("doneprintHandle.js");
        }
        names.extend(metadata.includes.iter().map(String::as_str));
        names
            .into_iter()
            .map(|name| Ok((name.to_owned(), self.include(name)?)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_harness() -> (PathBuf, Harness) {
        let dir = std::env::temp_dir().join(format!(
            "megi-test262-harness-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("temp harness dir");
        for name in ["assert.js", "sta.js", "doneprintHandle.js", "extra.js"] {
            std::fs::write(dir.join(name), format!("// {name}\n")).expect("write include");
        }
        (dir.clone(), Harness::new(dir))
    }

    #[test]
    fn default_order_is_assert_then_sta() {
        let (dir, harness) = fake_harness();
        let sources = harness
            .sources(&Metadata::default(), false)
            .expect("includes resolve");
        let names: Vec<&str> = sources.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["assert.js", "sta.js"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn async_and_frontmatter_includes_follow_the_defaults() {
        let (dir, harness) = fake_harness();
        let metadata = Metadata::parse("/*---\nincludes: [extra.js]\n---*/\n");
        let sources = harness.sources(&metadata, true).expect("includes resolve");
        let names: Vec<&str> = sources.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            ["assert.js", "sta.js", "doneprintHandle.js", "extra.js"]
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn raw_tests_get_no_harness_sources() {
        let (dir, harness) = fake_harness();
        let metadata = Metadata::parse("/*---\nflags: [raw]\nincludes: [extra.js]\n---*/\n");
        assert!(harness.sources(&metadata, false).unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn missing_include_names_the_file() {
        let (dir, harness) = fake_harness();
        let metadata = Metadata::parse("/*---\nincludes: [absent.js]\n---*/\n");
        let error = harness.sources(&metadata, false).unwrap_err();
        assert!(error.contains("absent.js"), "{error}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn include_name_cannot_escape_the_harness_dir() {
        let (dir, harness) = fake_harness();
        let error = harness.include("../sta.js").unwrap_err();
        assert!(error.contains("invalid harness include"), "{error}");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn host_prelude_defines_print_and_the_262_object() {
        assert!(HOST_PRELUDE.contains("evalScript"));
        assert!(HOST_PRELUDE.contains("createRealm"));
        assert!(HOST_PRELUDE.contains("detachArrayBuffer"));
        assert!(HOST_PRELUDE.contains("__test262_prints__"));
    }
}
