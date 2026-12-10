//! Dynamic `import()` rewriting and checkpoint settlement for the native
//! module evaluator.

use crate::error::JsError;
use crate::host::{ModuleLoader, ModuleResolver};
use crate::import_map::ImportMap;
use crate::vm::DomRuntime;
use crate::vm::Value;

use super::module_rewrite::{quote_js, resolve_specifier};
use super::modules::{ensure_mod_registry, eval_module_graph, registry_contains};

/// Rewrites `import(<expr>)` calls (literal or runtime-computed) into
/// `__megiDynamicImport(<expr>, "<module url>")` calls, resolved at the
/// microtask checkpoint by [`drain_dynamic_imports`]. Searches a masked copy
/// so occurrences inside strings/comments are left alone.
pub(super) fn rewrite_dynamic_imports(body: &mut String, url: &str) -> Result<(), JsError> {
    let masked = super::module_scan::mask_js_literals(body);
    let mut output = String::with_capacity(body.len());
    let mut cursor = 0_usize;
    while let Some(relative) = masked[cursor..].find("import") {
        let index = cursor + relative;
        let after = &body[index + "import".len()..];
        let trimmed = after.trim_start();
        if !trimmed.starts_with('(') || !is_import_call_boundary(body, index) {
            output.push_str(&body[cursor..index + "import".len()]);
            cursor = index + "import".len();
            continue;
        }
        let inner = trimmed[1..].trim_start();
        let Some(end) = matching_paren(inner) else {
            return Err(JsError::DynamicImport(
                "unterminated import() call".to_string(),
            ));
        };
        let expression = inner[..end].trim();
        if expression.is_empty() {
            return Err(JsError::DynamicImport(
                "empty import() specifier".to_string(),
            ));
        }
        let consumed = index + "import".len() + (after.len() - inner.len()) + end + 1;
        output.push_str(&body[cursor..index]);
        output.push_str(&format!(
            "__megiDynamicImport({expression}, {})",
            quote_js(url)
        ));
        cursor = consumed.min(body.len());
    }
    output.push_str(&body[cursor..]);
    *body = output;
    Ok(())
}

fn is_import_call_boundary(body: &str, index: usize) -> bool {
    match body[..index].chars().last() {
        None => true,
        Some(ch) => !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' || ch == '.'),
    }
}

/// Index of the `)` matching the first `(` of `expression` (which starts
/// just after the opening paren), honouring nesting and quoted strings.
fn matching_paren(expression: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    for (offset, ch) in expression.char_indices() {
        if let Some(active) = quote {
            if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => quote = Some(ch),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(offset);
                }
            }
            _ => {}
        }
    }
    None
}

/// Settles deferred dynamic imports: resolves each specifier (import map,
/// host resolver, relative to the importing module), loads and evaluates
/// the module graph in this realm, and fulfills with the exports namespace
/// object. Returns how many imports were processed.
pub(super) fn drain_dynamic_imports(
    rt: &mut DomRuntime,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
) -> usize {
    let jobs = {
        let state = rt.host_state();
        let mut st = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut st.pending_dynamic_imports)
    };
    if jobs.is_empty() {
        return 0;
    }
    let count = jobs.len();
    for job in jobs {
        let outcome = settle_dynamic_import(rt, &job, import_map, resolver, loader);
        match outcome {
            Ok(namespace) => rt.vm.settle_promise(job.promise, namespace, false),
            Err(message) => {
                let msg_val = Value::Str(rt.vm.heap.intern(&message));
                let err_value = make_error_value(&mut rt.vm, msg_val);
                rt.vm.settle_promise(job.promise, err_value, true);
            }
        }
    }
    count
}

fn make_error_value(vm: &mut crate::vm::Vm, message: Value) -> Value {
    crate::vm::exec_collections::error_builtin(
        91,
        crate::vm::Value::Undefined,
        &[message],
        &mut vm.heap,
    )
}

fn settle_dynamic_import(
    rt: &mut DomRuntime,
    job: &crate::vm::dom_host_state::PendingDynamicImport,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
) -> Result<Value, String> {
    let url = resolve_specifier(&job.specifier, &job.base_url, import_map, resolver)
        .map_err(|e| e.to_string())?;
    ensure_mod_registry(rt);
    if registry_contains(rt, &url) {
        let mods = crate::vm::prop_by_name(rt.vm.global_obj, "__megi_mods", &rt.vm.heap)
            .and_then(|v| match v {
                Value::Obj(m) => Some(m),
                _ => None,
            })
            .ok_or_else(|| "module registry missing".to_owned())?;
        return crate::vm::prop_by_name(mods, &url, &rt.vm.heap)
            .ok_or_else(|| format!("module `{url}` not in registry"));
    }
    let load_fn =
        loader.ok_or_else(|| format!("no module loader installed for dynamic import `{url}`"))?;
    let source = load_fn(&url).map_err(|e| e.to_string())?;
    eval_module_graph(
        rt,
        &source,
        &url,
        &url,
        import_map,
        resolver,
        loader,
        true,
        false,
        super::ModuleAsyncBudget::default(),
    )
    .map_err(|e| e.to_string())?;
    let mods = crate::vm::prop_by_name(rt.vm.global_obj, "__megi_mods", &rt.vm.heap)
        .and_then(|v| match v {
            Value::Obj(m) => Some(m),
            _ => None,
        })
        .ok_or_else(|| "module registry missing".to_owned())?;
    crate::vm::prop_by_name(mods, &url, &rt.vm.heap)
        .ok_or_else(|| format!("module `{url}` not in registry"))
}
