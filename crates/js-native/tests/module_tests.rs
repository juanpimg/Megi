use megi_js_native::{Budget, Interpreter, Value};

fn run(source: &str) -> Result<Value, megi_js_native::JsError> {
    Interpreter::new(Budget::default()).eval(source, "test.js")
}

#[test]
fn named_imports_read_exported_bindings() {
    let mut runtime = Interpreter::new(Budget::default());
    runtime.register_module(
        "math",
        "export const x = 2; export function f() { return x + 1; }",
    );
    let value = runtime
        .eval("import { x, f as g } from 'math'; g() + x", "main.js")
        .unwrap();
    assert_eq!(value, Value::Number(5.0));
}

#[test]
fn namespace_import_exports_the_module_object() {
    let mut runtime = Interpreter::new(Budget::default());
    runtime.register_module("math", "export const x = 7;");
    let value = runtime
        .eval("import * as m from 'math'; m.x", "main.js")
        .unwrap();
    assert_eq!(value, Value::Number(7.0));
}

#[test]
fn default_export_is_available() {
    let mut runtime = Interpreter::new(Budget::default());
    runtime.register_module("answer", "export default 42;");
    let value = runtime
        .eval("import a from 'answer'; a", "main.js")
        .unwrap();
    assert_eq!(value, Value::Number(42.0));
}

#[test]
fn missing_module_reports_runtime_error() {
    let error = run("import { x } from 'missing'; x").unwrap_err();
    assert!(format!("{error:?}").contains("module not found"));
}
