//! ECMA-262 §16.2.1.6 (module map): a realm has exactly one Module Record per resolved
//! URL, so a dependency imported by two top-level module scripts is evaluated once and its
//! module-level state is shared.
//!
//! Why it matters: React 19 keeps its hook dispatcher in `ReactSharedInternals`, a
//! module-level singleton of the `react` package. When the renderer (`react-dom-client`)
//! and the components (`react-core`) end up holding *different* evaluations of that module,
//! `ReactSharedInternals.H` reads `null` mid-render, the throw becomes
//! `react.dev/errors/423` and the whole root is client-rendered (observed on
//! `https://github.com/` as a blank page).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::collections::HashMap;
use std::sync::Arc;

use megi_js::JsError;
use megi_js::runtime::{Budget, JsRuntime, ModuleAsyncBudget};

fn runtime_with(sources: &[(&str, &str)]) -> JsRuntime {
    let sources: HashMap<String, String> = sources
        .iter()
        .map(|(url, source)| ((*url).to_string(), (*source).to_string()))
        .collect();
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_module_resolver(Arc::new(|specifier: &str, _base: &str| {
        Ok(specifier
            .strip_prefix("./")
            .map(|name| format!("mem://{name}")))
    }));
    let lookup = sources.clone();
    runtime.set_module_loader(Arc::new(move |url: &str| {
        lookup
            .get(url)
            .cloned()
            .ok_or_else(|| JsError::ModuleNotFound(url.to_string()))
    }));
    runtime
}

#[test]
fn shared_dependency_is_evaluated_once_across_top_level_modules() {
    let mut runtime = runtime_with(&[
        (
            "mem://shared.js",
            "globalThis.__evals = (globalThis.__evals || 0) + 1;\n\
             export const internals = { dispatcher: null };\n",
        ),
        (
            "mem://a.js",
            "import { internals } from './shared.js';\n\
             internals.dispatcher = 'dom';\n",
        ),
        (
            "mem://b.js",
            "import { internals } from './shared.js';\n\
             globalThis.__seen = String(internals.dispatcher);\n",
        ),
    ]);
    let a = "import { internals } from './shared.js';\ninternals.dispatcher = 'dom';\n";
    let b = "import { internals } from './shared.js';\n\
             globalThis.__seen = String(internals.dispatcher);\n";
    runtime
        .eval_module(a, "a", "mem://a.js", &Budget::default())
        .expect("first module");
    runtime
        .eval_module(b, "b", "mem://b.js", &Budget::default())
        .expect("second module");
    assert_eq!(
        runtime.eval("globalThis.__evals", "probe").unwrap(),
        "1",
        "the shared module was evaluated more than once"
    );
    assert_eq!(
        runtime.eval("globalThis.__seen", "probe").unwrap(),
        "dom",
        "the second importer saw a different module instance"
    );
}

#[test]
fn repeated_dynamic_import_of_one_url_evaluates_it_once() {
    let mut runtime = runtime_with(&[(
        "mem://shared.js",
        "globalThis.__evals = (globalThis.__evals || 0) + 1;\n\
         export const internals = { dispatcher: null };\n",
    )]);
    runtime
        .eval(
            "import('./shared.js').then(function (ns) {\n\
               globalThis.__first = String(ns.internals.dispatcher);\n\
               ns.internals.dispatcher = 'dom';\n\
             });",
            "dynamic-1",
        )
        .expect("first dynamic import");
    runtime.run_microtasks().expect("microtasks");
    runtime
        .eval(
            "import('./shared.js').then(function (ns) {\n\
               globalThis.__second = String(ns.internals.dispatcher);\n\
             });",
            "dynamic-2",
        )
        .expect("second dynamic import");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("globalThis.__evals", "probe").unwrap(),
        "1",
        "the module was evaluated once per dynamic import()"
    );
    assert_eq!(
        runtime.eval("globalThis.__second", "probe").unwrap(),
        "dom",
        "the second dynamic import() received a different module instance"
    );
}

#[test]
fn native_module_path_shares_one_record_per_resolved_url() {
    // Real top-level `await` selects Boa's native module path, whose loader used to cache
    // parsed records per (referrer, specifier). Two importers in different files then parsed
    // the same URL twice and the dependency ran twice - on `https://github.com/` that split
    // React's internals across four extra copies of the `react` package.
    let mut runtime = runtime_with(&[
        (
            "mem://shared.js",
            "globalThis.__evals = (globalThis.__evals || 0) + 1;\n\
             export const internals = { dispatcher: null };\n",
        ),
        (
            "mem://a.js",
            "await Promise.resolve();\n\
             import { internals } from './shared.js';\n\
             internals.dispatcher = 'dom';\n",
        ),
        (
            "mem://b.js",
            "await Promise.resolve();\n\
             import { internals } from './shared.js';\n\
             globalThis.__seen = String(internals.dispatcher);\n",
        ),
    ]);
    let budget = Budget::default();
    let timers = ModuleAsyncBudget::default();
    runtime
        .eval_module_async_with_budget(
            "await Promise.resolve();\n\
             import { internals } from './shared.js';\n\
             internals.dispatcher = 'dom';\n",
            "a",
            "mem://a.js",
            &budget,
            timers,
        )
        .expect("first native module");
    runtime
        .eval_module_async_with_budget(
            "await Promise.resolve();\n\
             import { internals } from './shared.js';\n\
             globalThis.__seen = String(internals.dispatcher);\n",
            "b",
            "mem://b.js",
            &budget,
            timers,
        )
        .expect("second native module");
    assert_eq!(
        runtime.eval("globalThis.__evals", "probe").unwrap(),
        "1",
        "the native loader parsed and evaluated the shared URL once per referrer"
    );
    assert_eq!(
        runtime.eval("globalThis.__seen", "probe").unwrap(),
        "dom",
        "the second native importer observed a different module instance"
    );
}
