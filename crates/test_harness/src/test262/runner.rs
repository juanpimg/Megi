//! Execute Test262 cases against the Boa-backed [`JsRuntime`].
//!
//! Semantics follow INTERPRETING.md: fresh realm per case, harness includes in
//! order, strict-mode double execution unless a flag says otherwise, `async`
//! tests complete through `$DONE`, and `negative` tests must throw the declared
//! constructor in the declared phase. Nothing is inferred from source text: a
//! case passes only when every variant really evaluated without error.

use megi_core::Document;
use megi_js::{Budget, JsError, JsRuntime};

use super::frontmatter::Metadata;
use super::harness::{HOST_PRELUDE, Harness};
use super::tree::Tree;

pub use super::result::{CaseResult, Outcome};

/// Test262 features the Boa-backed host cannot provide, with the reason.
const UNSUPPORTED_FEATURES: &[(&str, &str)] = &[
    ("cross-realm", "the host has no $262.createRealm"),
    ("host-gc-required", "the host exposes no GC hook to Test262"),
    ("WeakRef", "the host exposes no GC hook to Test262"),
    (
        "FinalizationRegistry",
        "the host exposes no GC hook to Test262",
    ),
    (
        "Atomics",
        "the host runs a single agent without shared memory",
    ),
    (
        "SharedArrayBuffer",
        "the host runs a single agent without shared memory",
    ),
    ("agent", "the host runs a single agent"),
    (
        "Temporal",
        "the Boa-backed runtime has no Temporal implementation",
    ),
    (
        "tail-call-optimization",
        "the runtime does not implement proper tail calls",
    ),
    ("IsHTMLDDA", "the host has no [[IsHTMLDDA]] object"),
    (
        "source-phase-imports",
        "module source imports are not supported",
    ),
    (
        "source-phase-imports-module-source",
        "module source imports are not supported",
    ),
    ("import-defer", "import defer is not supported"),
    ("decorators", "decorators are not supported"),
    (
        "explicit-resource-management",
        "using declarations are not implemented",
    ),
];

/// Host-defined `$262` members that are documented as unsupported.
const UNSUPPORTED_HOST_APIS: &[&str] = &[
    "$262.createRealm",
    "$262.gc",
    "$262.detachArrayBuffer",
    "$262.agent",
    "$262.IsHTMLDDA",
    "$262.AbstractModuleSource",
];

/// Why this case must not run, if any.
pub fn skip_reason(metadata: &Metadata, source: &str) -> Option<String> {
    if metadata.has_flag("CanBlockIsTrue") {
        return Some("flags: [CanBlockIsTrue] needs a blocking agent".to_owned());
    }
    if let Some(feature) = metadata.features.iter().find(|feature| {
        UNSUPPORTED_FEATURES
            .iter()
            .any(|(name, _)| *name == feature.as_str())
    }) {
        let reason = UNSUPPORTED_FEATURES
            .iter()
            .find(|(name, _)| name == feature)
            .map(|(_, reason)| *reason)
            .unwrap_or("unsupported");
        return Some(format!("unsupported feature {feature}: {reason}"));
    }
    for api in UNSUPPORTED_HOST_APIS {
        if source.contains(api) {
            return Some(format!("{api} is not provided by this host"));
        }
    }
    None
}

/// Strictness variants a case must pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    Sloppy,
    Strict,
    /// One run: `raw`, `module`, `noStrict` via [Variant::Sloppy] or `onlyStrict`.
    Default,
}

impl Variant {
    fn label(self) -> &'static str {
        match self {
            Self::Sloppy => "sloppy",
            Self::Strict => "strict",
            Self::Default => "default",
        }
    }
}

fn variants(metadata: &Metadata) -> Vec<Variant> {
    if metadata.has_flag("raw")
        || metadata.has_flag("module")
        || metadata.has_flag("noStrict")
        || metadata.has_flag("onlyStrict")
    {
        if metadata.has_flag("onlyStrict") {
            return vec![Variant::Strict];
        }
        if metadata.has_flag("noStrict") {
            return vec![Variant::Sloppy];
        }
        return vec![Variant::Default];
    }
    vec![Variant::Sloppy, Variant::Strict]
}

/// Run every case below `paths` (relative to `test/`), optionally filtered by
/// a substring of the path.
pub fn run_paths(
    tree: &Tree,
    paths: &[String],
    filter: Option<&str>,
) -> Result<Vec<CaseResult>, String> {
    let harness = Harness::new(tree.harness_dir());
    let mut results = Vec::new();
    for case in tree.collect(paths)? {
        if let Some(filter) = filter
            && !case.contains(filter)
        {
            continue;
        }
        results.push(run_case(tree, &harness, &case));
    }
    Ok(results)
}

fn run_case(tree: &Tree, harness: &Harness, case: &str) -> CaseResult {
    let path = tree.test_dir().join(case);
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            return CaseResult {
                case: case.to_owned(),
                outcome: Outcome::Error(format!("cannot read {}: {error}", path.display())),
            };
        }
    };
    let metadata = Metadata::parse(&source);
    if let Some(reason) = skip_reason(&metadata, &source) {
        return CaseResult {
            case: case.to_owned(),
            outcome: Outcome::Skip(reason),
        };
    }
    let outcomes: Vec<(Variant, Outcome)> = variants(&metadata)
        .into_iter()
        .map(|variant| {
            let outcome = run_variant(tree, harness, case, &source, &metadata, variant);
            (variant, outcome)
        })
        .collect();
    let outcome = fold_variants(outcomes);
    CaseResult {
        case: case.to_owned(),
        outcome,
    }
}

fn fold_variants(outcomes: Vec<(Variant, Outcome)>) -> Outcome {
    let failures: Vec<String> = outcomes
        .iter()
        .filter_map(|(variant, outcome)| match outcome {
            Outcome::Pass => None,
            other => Some(format!("{}: {}", variant.label(), other.message())),
        })
        .collect();
    if failures.is_empty() {
        return Outcome::Pass;
    }
    if let Some((_, Outcome::Error(message))) = outcomes
        .iter()
        .find(|(_, outcome)| matches!(outcome, Outcome::Error(_)))
    {
        return Outcome::Error(message.clone());
    }
    if let Some((_, Outcome::Timeout(message))) = outcomes
        .iter()
        .find(|(_, outcome)| matches!(outcome, Outcome::Timeout(_)))
    {
        return Outcome::Timeout(message.clone());
    }
    Outcome::Fail(failures.join("; "))
}

fn run_variant(
    tree: &Tree,
    harness: &Harness,
    case: &str,
    source: &str,
    metadata: &Metadata,
    variant: Variant,
) -> Outcome {
    let path = tree.test_dir().join(case);
    let Some(dir) = path.parent() else {
        return Outcome::Error("test path has no parent directory".to_owned());
    };
    let url = format!("file://{}/", dir.display());
    let mut runtime = match JsRuntime::with_document(Document::new(), url.clone()) {
        Ok(runtime) => runtime,
        Err(error) => return Outcome::Error(error.to_string()),
    };
    runtime.set_budget(Budget::default());
    super::modules::install_module_hooks(&mut runtime, dir);
    if let Err(error) = runtime.eval(HOST_PRELUDE, "<test262-host>") {
        return Outcome::Error(format!("host prelude: {error}"));
    }
    let is_async = metadata.has_flag("async");
    let includes = match harness.sources(metadata, is_async) {
        Ok(includes) => includes,
        Err(error) => return Outcome::Error(error),
    };
    for (name, include) in &includes {
        if let Err(error) = runtime.eval(include, &format!("<harness:{name}>")) {
            return Outcome::Error(format!("harness include {name}: {error}"));
        }
    }
    let raw = metadata.has_flag("raw");
    let module = metadata.has_flag("module");
    let mut body = String::with_capacity(source.len() + 64);
    if variant == Variant::Strict {
        body.push_str("\"use strict\";\n");
    }
    if metadata.negative.is_some() && !raw {
        // If this assignment ran, the test reached evaluation; otherwise the
        // error came from parsing. `raw` sources are never modified.
        body.push_str("globalThis.__test262_started__ = true;\n");
    }
    body.push_str(source);

    let result = if module {
        runtime
            .eval_module(&body, case, &url, &Budget::default())
            .map(|_| String::new())
    } else {
        runtime.eval(&body, case)
    };
    if let Some(negative) = &metadata.negative {
        return super::negative::check_negative(&mut runtime, result, negative, !raw);
    }
    match result {
        Err(JsError::Budget(message)) => Outcome::Timeout(message),
        Err(error) => Outcome::Fail(error.to_string()),
        Ok(_) if is_async => super::async_run::finish_async(&mut runtime),
        Ok(_) => match runtime.run_microtasks() {
            Ok(()) => Outcome::Pass,
            Err(error) => Outcome::Fail(format!("microtasks: {error}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metadata(frontmatter: &str) -> Metadata {
        Metadata::parse(&format!("/*---\n{frontmatter}\n---*/\n"))
    }

    #[test]
    fn default_runs_sloppy_and_strict() {
        assert_eq!(
            variants(&Metadata::default()),
            [Variant::Sloppy, Variant::Strict]
        );
    }

    #[test]
    fn flags_select_a_single_variant() {
        assert_eq!(
            variants(&metadata("flags: [onlyStrict]")),
            [Variant::Strict]
        );
        assert_eq!(variants(&metadata("flags: [noStrict]")), [Variant::Sloppy]);
        assert_eq!(variants(&metadata("flags: [module]")), [Variant::Default]);
        assert_eq!(variants(&metadata("flags: [raw]")), [Variant::Default]);
    }

    #[test]
    fn unsupported_features_and_host_apis_are_skipped_with_a_reason() {
        let reason = skip_reason(&metadata("features: [cross-realm]"), "").unwrap();
        assert!(reason.contains("createRealm"), "{reason}");
        let reason = skip_reason(&Metadata::default(), "var r = $262.createRealm();").unwrap();
        assert!(reason.contains("$262.createRealm"), "{reason}");
        let reason = skip_reason(&Metadata::default(), "$262.gc();").unwrap();
        assert!(reason.contains("$262.gc"), "{reason}");
        assert!(skip_reason(&Metadata::default(), "1 + 1;").is_none());
    }

    #[test]
    fn variants_fold_to_one_case_status() {
        let outcome = fold_variants(vec![
            (Variant::Sloppy, Outcome::Pass),
            (Variant::Strict, Outcome::Fail("boom".to_owned())),
        ]);
        assert_eq!(outcome, Outcome::Fail("strict: boom".to_owned()));
        assert_eq!(
            fold_variants(vec![(Variant::Sloppy, Outcome::Pass)]),
            Outcome::Pass
        );
    }
}
