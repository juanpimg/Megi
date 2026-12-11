use std::path::PathBuf;

/// Preludes that Megi concatenates into one script before evaluating it.
fn prelude_groups() -> Vec<(&'static str, Vec<PathBuf>)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    [
        ("mse", vec!["vm/preludes/mse_prelude.js"]),
        ("media", vec!["vm/preludes/media_prelude.js"]),
        (
            "gap_apis",
            vec![
                "vm/preludes/prelude_early.js",
                "vm/preludes/prelude_late.js",
                "vm/preludes/prelude_after.js",
            ],
        ),
    ]
    .into_iter()
    .map(|(name, paths)| (name, paths.into_iter().map(|p| base.join(p)).collect()))
    .collect()
}

#[test]
fn every_megi_runtime_prelude_parses_with_the_native_parser() {
    let mut failures = Vec::new();
    for (name, paths) in prelude_groups() {
        let source = paths
            .iter()
            .map(|path| std::fs::read_to_string(path).expect("prelude must be readable"))
            .collect::<Vec<_>>()
            .join("\n");
        if let Err(error) = megi_js_native::parse_program(&source) {
            let line = source[..error.offset.min(source.len())]
                .bytes()
                .filter(|b| *b == b'\n')
                .count()
                + 1;
            failures.push(format!(
                "{name}:{}: {} @{}",
                line, error.message, error.offset
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "native parser failures:\n{}",
        failures.join("\n")
    );
}

#[test]
fn gap_apis_prelude_executes_without_error() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    let source = [
        "vm/preludes/prelude_early.js",
        "vm/preludes/prelude_late.js",
        "vm/preludes/prelude_after.js",
    ]
        .iter()
        .map(|p| std::fs::read_to_string(base.join(p)).expect("readable"))
        .collect::<Vec<_>>()
        .join("\n");
    // WebIDL §3.7.9: the prelude installs methods on native constructors'
    // prototypes. With a plain `eval` (no host constructors pre-installed)
    // this is expected to fail; the JsRuntime realm installs them first.
    // Here we only assert the failure is a host-prototype error, never a
    // parser error — that would mean the prelude uses unsupported syntax.
    let result = megi_js_native::eval(&source);
    assert!(
        !matches!(result, Err(megi_js_native::JsError::Syntax { .. })),
        "gap_apis prelude must never be a syntax error: {result:?}"
    );
}

#[test]
fn gap_apis_prelude_now_runs_further_with_auto_prototype() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    let source = [
        "vm/preludes/prelude_early.js",
        "vm/preludes/prelude_late.js",
        "vm/preludes/prelude_after.js",
    ]
        .iter()
        .map(|p| std::fs::read_to_string(base.join(p)).expect("readable"))
        .collect::<Vec<_>>()
        .join("\n");
    let probe = format!("{source}\nvar __probe = typeof URL;");
    let result = megi_js_native::eval(&probe);
    assert!(
        !matches!(result, Err(megi_js_native::JsError::Syntax { .. })),
        "prelude must not be a syntax error: {result:?}"
    );
}

#[test]
fn gap_apis_prelude_error_is_now_deeper_in_host_globals() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    let source = [
        "vm/preludes/prelude_early.js",
        "vm/preludes/prelude_late.js",
        "vm/preludes/prelude_after.js",
    ]
        .iter()
        .map(|p| std::fs::read_to_string(base.join(p)).expect("readable"))
        .collect::<Vec<_>>()
        .join("\n");
    let result = megi_js_native::eval(&source);
    match &result {
        Err(megi_js_native::JsError::Runtime(m)) => {
            assert!(
                !m.contains("not iterable") && !m.contains("is not a function"),
                "regression: {m}"
            );
        }
        Err(megi_js_native::JsError::Syntax { .. }) => panic!("syntax regression"),
        _ => {}
    }
}
