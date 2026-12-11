//! Round 25: ES module subset (import/export, resolver/loader, graph order, errors).
#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::collections::HashMap;
use std::sync::Arc;

use megi_js::JsError;
use megi_js::runtime::{Budget, JsRuntime};

struct Modules {
    resolver: HashMap<String, String>,
    sources: HashMap<String, String>,
}

fn runtime_with(modules: &Modules) -> JsRuntime {
    let resolver = modules.resolver.clone();
    let sources = modules.sources.clone();
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_module_resolver(Arc::new(move |specifier, _base| {
        Ok(resolver.get(specifier).cloned())
    }));
    runtime.set_module_loader(Arc::new(move |url| {
        sources
            .get(url)
            .cloned()
            .ok_or_else(|| JsError::ModuleNotFound(url.to_string()))
    }));
    runtime
}

fn fixture_modules() -> Modules {
    Modules {
        resolver: HashMap::from([
            ("./a.js".to_string(), "mem://a".to_string()),
            ("./b.js".to_string(), "mem://b".to_string()),
            ("./c.js".to_string(), "mem://c".to_string()),
            ("./missing.js".to_string(), "mem://missing".to_string()),
        ]),
        sources: HashMap::from([
            ("mem://a".to_string(), "export default 42;\nexport const named = 7;\nexport function fn() { return 'fn'; }\nexport class Klass {}\n".to_string()),
            ("mem://b".to_string(), "import def, { named as alias } from './a.js'; window.__b = def + alias;\n".to_string()),
            ("mem://c".to_string(), "import * as ns from './a.js'; window.__c = ns.named;\n".to_string()),
        ]),
    }
}

#[test]
fn default_and_named_imports_work() {
    let modules = fixture_modules();
    let mut runtime = runtime_with(&modules);
    let outcome = runtime
        .eval_module(
            "import def, { named } from './a.js';\nexport const sum = def + named;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("module");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "sum" && value == "49"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn named_alias_and_namespace_imports() {
    let modules = fixture_modules();
    let mut runtime = runtime_with(&modules);
    runtime
        .eval_module(
            "import { named as alias } from './a.js';\nexport const v = alias;\n",
            "m",
            "mem://m",
            &Budget::default(),
        )
        .expect("named");
    assert_eq!(runtime.eval("window.__unused", "t").unwrap(), "undefined");
    let modules2 = fixture_modules();
    let mut runtime2 = runtime_with(&modules2);
    runtime2
        .eval_module(
            "import * as ns from './a.js';\nexport const v = ns.named;\n",
            "m",
            "mem://m",
            &Budget::default(),
        )
        .expect("namespace");
    let outcome = runtime2
        .eval_module(
            "import * as ns from './a.js';\nexport const v = ns.named;\n",
            "m",
            "mem://m",
            &Budget::default(),
        )
        .expect("namespace exports");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "v" && value == "7"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn three_module_graph_runs_in_dependency_order() {
    let modules = Modules {
        resolver: HashMap::from([
            ("./a.js".to_string(), "mem://a".to_string()),
            ("./b.js".to_string(), "mem://b".to_string()),
            ("./c.js".to_string(), "mem://c".to_string()),
        ]),
        sources: HashMap::from([
            (
                "mem://a".to_string(),
                "window.__order.push('a');\nexport const a = 1;\n".to_string(),
            ),
            (
                "mem://b".to_string(),
                "import { a } from './a.js';\nwindow.__order.push('b');\nexport const b = a + 1;\n"
                    .to_string(),
            ),
            (
                "mem://c".to_string(),
                "import { b } from './b.js';\nwindow.__order.push('c');\nexport const c = b + 1;\n"
                    .to_string(),
            ),
        ]),
    };
    let mut runtime2 = runtime_with(&modules);
    runtime2.eval("window.__order = []", "t").unwrap();
    let outcome = runtime2
        .eval_module(
            "import { c } from './c.js';\nwindow.__order.push('main');\nexport const total = c;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("graph");
    assert_eq!(
        outcome
            .exports
            .iter()
            .find(|(n, _)| n == "total")
            .map(|(_, v)| v.as_str()),
        Some("3")
    );
    assert_eq!(
        runtime2.eval("window.__order.join(',')", "t").unwrap(),
        "a,b,c,main"
    );
}

#[test]
fn module_mutates_the_dom() {
    let modules = Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    };
    let mut runtime = runtime_with(&modules);
    runtime
        .eval_module(
            "const p = document.createElement('p');\np.textContent = 'from module';\ndocument.body.appendChild(p);\nexport const ok = document.body.children.length;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("dom module");
    assert_eq!(
        runtime.eval("document.body.children.length", "t").unwrap(),
        "1"
    );
}

#[test]
fn import_meta_url_is_available() {
    let modules = Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    };
    let mut runtime = runtime_with(&modules);
    let outcome = runtime
        .eval_module(
            "export const url = import.meta.url;\n",
            "main",
            "mem://dir/main.js",
            &Budget::default(),
        )
        .expect("meta");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "url" && value == "mem://dir/main.js"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn missing_module_is_typed_error() {
    let modules = fixture_modules();
    let mut runtime = runtime_with(&modules);
    let error = runtime
        .eval_module(
            "import './nope.js';\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect_err("missing");
    assert!(matches!(error, JsError::ModuleNotFound(_)), "{error:?}");
}

#[test]
fn missing_export_is_typed_error() {
    let modules = fixture_modules();
    let mut runtime = runtime_with(&modules);
    let error = runtime
        .eval_module(
            "import { doesNotExist } from './a.js';\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect_err("missing export");
    assert!(matches!(error, JsError::ModuleExport(_)), "{error:?}");
}

#[test]
fn sync_evaluator_rejects_cycles_by_design() {
    let modules = Modules {
        resolver: HashMap::from([
            ("./a.js".to_string(), "mem://a".to_string()),
            ("./b.js".to_string(), "mem://b".to_string()),
        ]),
        sources: HashMap::from([
            (
                "mem://a".to_string(),
                "import { b } from './b.js';\nexport const a = 1;\n".to_string(),
            ),
            (
                "mem://b".to_string(),
                "import { a } from './a.js';\nexport const b = 2;\n".to_string(),
            ),
        ]),
    };
    let mut runtime = runtime_with(&modules);
    let error = runtime
        .eval_module(
            "import { a } from './a.js';\nexport const x = a;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect_err("cycle");
    assert!(matches!(error, JsError::ModuleCycle(_)), "{error:?}");
}

#[test]
fn malformed_import_is_typed_syntax_error() {
    let modules = Modules {
        resolver: HashMap::from([("./a.js".to_string(), "mem://a".to_string())]),
        sources: HashMap::from([("mem://a".to_string(), "export const ok = 1;\n".to_string())]),
    };
    let mut runtime = runtime_with(&modules);
    let error = runtime
        .eval_module(
            "import './a.js';\nconst = ;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect_err("syntax");
    assert!(
        matches!(error, JsError::ModuleSyntax(_) | JsError::Syntax(_)),
        "{error:?}"
    );
}

#[test]
fn evaluation_is_deterministic() {
    let modules = fixture_modules();
    let source = "import def from './a.js';\nexport const value = def;\n";
    let first = {
        let mut runtime = runtime_with(&modules);
        runtime
            .eval_module(source, "main", "mem://main", &Budget::default())
            .expect("first")
    };
    let second = {
        let mut runtime = runtime_with(&modules);
        runtime
            .eval_module(source, "main", "mem://main", &Budget::default())
            .expect("second")
    };
    assert_eq!(first, second);
}

#[test]
fn budget_is_applied() {
    let modules = Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    };
    let mut runtime = runtime_with(&modules);
    let strict = Budget {
        loop_iterations: 10,
        recursion_limit: 8,
        stack_size_limit: 1024,
    };
    let error = runtime
        .eval_module(
            "let i = 0; while (i < 1000) { i += 1; }\nexport const v = i;\n",
            "main",
            "mem://main",
            &strict,
        )
        .expect_err("budget");
    assert!(matches!(error, JsError::Budget(_)), "{error:?}");
}

#[test]
fn side_effect_import_executes_dependency() {
    let modules = Modules {
        resolver: HashMap::from([("./side.js".to_string(), "mem://side".to_string())]),
        sources: HashMap::from([(
            "mem://side".to_string(),
            "window.__side = (window.__side || 0) + 1;\n".to_string(),
        )]),
    };
    let mut runtime = runtime_with(&modules);
    runtime.eval("window.__side = 0", "t").unwrap();
    runtime
        .eval_module(
            "import './side.js';\nexport const done = true;\n",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("side effect");
    assert_eq!(runtime.eval("window.__side", "t").unwrap(), "1");
}

#[test]
fn module_graph_depth_is_bounded() {
    // A loader can serve an arbitrary chain of static imports; each level is one Rust stack
    // frame, so the graph depth must be capped instead of overflowing the native stack.
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_module_resolver(Arc::new(|_specifier: &str, base: &str| {
        let next = base
            .strip_prefix("m")
            .and_then(|digits| digits.parse::<usize>().ok())
            .unwrap_or(0)
            + 1;
        Ok(Some(format!("m{next}")))
    }));
    runtime.set_module_loader(Arc::new(|_url: &str| {
        Ok::<String, JsError>("import './dep'; export const marker = 1;".to_string())
    }));
    let error = runtime
        .eval_module(
            "import './dep';",
            "m0",
            "http://example.test/",
            &Budget::default(),
        )
        .expect_err("the module graph depth is capped");
    assert!(matches!(error, JsError::ModuleDepth(_)), "{error:?}");
}

#[test]
fn async_evaluator_accepts_the_cycle_rejected_above() {
    let modules = Modules {
        resolver: HashMap::from([
            ("./a.js".to_string(), "mem://a".to_string()),
            ("./b.js".to_string(), "mem://b".to_string()),
        ]),
        sources: HashMap::from([
            (
                "mem://a".to_string(),
                "import { b } from './b.js'; export const a = 1; export function sum() { return a + b; }".to_string(),
            ),
            (
                "mem://b".to_string(),
                "import { a } from './a.js'; export const b = 2;".to_string(),
            ),
        ]),
    };
    let mut runtime = runtime_with(&modules);
    let outcome = runtime
        .eval_module_async(
            "import { a, sum } from './a.js'; export const total = a + sum();",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("native modules support cycles");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "total" && value == "4"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn multiple_export_declarations_on_one_line() {
    // #1879: rspack/webpack bundles emit `export const a=1;export const b=2;`.
    let mut runtime = runtime_with(&Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    });
    let outcome = runtime
        .eval_module(
            "export const a=1;export const b=2;",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("module");
    let values: HashMap<_, _> = outcome.exports.into_iter().collect();
    assert_eq!(values.get("a").map(String::as_str), Some("1"));
    assert_eq!(values.get("b").map(String::as_str), Some("2"));
}

/// Minifiers emit `import{...}` / `export{...}` without a space. transform_module
/// must recognize those forms (#1920 export, #1936 import).
#[test]
fn import_export_without_space_after_keyword() {
    let modules = Modules {
        resolver: HashMap::from([("./a.js".to_string(), "mem://a".to_string())]),
        sources: HashMap::from([("mem://a".to_string(), "export const x = 41;".to_string())]),
    };
    let mut rt = runtime_with(&modules);
    let outcome = rt
        .eval_module(
            "import{x}from'./a.js'; export const y = x + 1; export{z as Z}; const z = y;",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("import/export without space must parse (#1920/#1936)");
    assert!(
        outcome.exports.iter().any(|(n, v)| n == "Z" && v == "42"),
        "{:?}",
        outcome.exports
    );
}

/// Trailing commas in export lists and object literals are valid ES syntax;
/// minified bundles (MDN's rspack) rely on it (#1911).
#[test]
fn trailing_comma_export_list_parses() {
    let modules = Modules {
        resolver: HashMap::new(),
        sources: HashMap::new(),
    };
    let mut rt = runtime_with(&modules);
    let outcome = rt
        .eval_module(
            "const a = 1; export const b = { x: a, }; export{ a as A, b as B, };",
            "main",
            "mem://main",
            &Budget::default(),
        )
        .expect("trailing comma in export list must parse (#1911)");
    assert!(
        outcome.exports.iter().any(|(n, v)| n == "A" && v == "1"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn non_literal_dynamic_import_resolves_at_runtime() {
    // F6-IMPORTMAP-SCOPES: `import(specifier)` with a runtime string must work, not just
    // a string literal known at preprocessing time.
    let modules = fixture_modules();
    let mut runtime = runtime_with(&modules);
    runtime
        .eval_module(
            "var spec = './a.js'; import(spec).then(function (ns) { window.__dyn = ns.named; });",
            "dyn.js",
            "mem://main",
            &Budget::default(),
        )
        .expect("module with runtime import()");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("window.__dyn", "t").expect("dyn"), "7");
}
#[path = "es_modules/newline_asi.rs"]
mod newline_asi;
