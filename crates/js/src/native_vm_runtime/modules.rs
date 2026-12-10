//! Synchronous/deterministic ES module graph evaluator for `native-vm`.

use std::collections::HashMap;

use crate::ModuleOutcome;
use crate::error::JsError;
use crate::host::{ModuleLoader, ModuleResolver};
use crate::import_map::ImportMap;
use crate::vm::DomRuntime;
use crate::vm::Value;

use super::module_rewrite::{ParsedModule, quote_js, resolve_specifier, rewrite_module};

pub(super) use super::module_dynamic::drain_dynamic_imports;

const MAX_MODULE_DEPTH: usize = 64;
const MAX_MODULES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting,
    Done,
}

/// Resolves, detects cycles in, and evaluates an ES module graph in topological order.
///
/// `allow_cycles` (the async entry points) breaks DFS back-edges instead of
/// rejecting the graph, mirroring ECMA-262 §16.2 module evaluation order for
/// cyclic graphs whose bindings are only read after evaluation settles. The
/// synchronous evaluator keeps rejecting cycles by design (its snapshot
/// bindings cannot represent live cyclic bindings safely).
/// `async_bodies` wraps each module in an `async function` and drives
/// microtasks/timers until it settles, giving top-level await real semantics.
#[allow(clippy::too_many_arguments)]
pub(super) fn eval_module_graph(
    rt: &mut DomRuntime,
    source: &str,
    source_name: &str,
    base_url: &str,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
    allow_cycles: bool,
    async_bodies: bool,
    timer_budget: super::ModuleAsyncBudget,
) -> Result<(ModuleOutcome, usize), JsError> {
    // ECMA-262 §16.2: escaped keyword characters are SyntaxErrors in the
    // parse phase, which must win over URL resolution. Only sources carrying
    // such escapes are pre-parsed: valid module syntax is rewritten below and
    // is not accepted by the plain-script parser.
    if contains_escaped_keyword(source) {
        crate::vm::parser::parse_program(source, true).map_err(|error| match error {
            crate::vm::token::VmError::Syntax { message, .. } => JsError::Syntax(message),
            other => JsError::Runtime(other.to_string()),
        })?;
    }
    let entry_url = if base_url.is_empty() || base_url == source_name {
        source_name.to_owned()
    } else {
        resolve_specifier(source_name, base_url, import_map, resolver)?
    };
    let mut states: HashMap<String, VisitState> = HashMap::new();
    let mut order: Vec<ParsedModule> = Vec::new();
    let mut loaded_count = 1_usize;

    visit_module(
        &entry_url,
        Some(source.to_owned()),
        0,
        &mut loaded_count,
        &mut states,
        &mut order,
        import_map,
        resolver,
        loader,
        allow_cycles,
    )?;

    ensure_mod_registry(rt);
    let mut entry_export_names: Vec<String> = Vec::new();
    let last_idx = order.len().saturating_sub(1);
    let mut async_timer_tasks = 0_usize;
    for (idx, module) in order.into_iter().enumerate() {
        let export_pairs = module
            .exports
            .iter()
            .map(|(ext, loc)| format!("{}: {}", quote_js(ext), loc))
            .collect::<Vec<_>>()
            .join(", ");
        if idx == last_idx {
            entry_export_names = module.exports.iter().map(|(e, _)| e.clone()).collect();
        }
        // Realm singleton semantics: a dependency module already evaluated
        // into the registry (by an earlier script in this realm) is not
        // evaluated again; the entry module always runs fresh.
        let is_entry = module.url == entry_url;
        if !is_entry && registry_contains(rt, &module.url) {
            continue;
        }
        let wrapped = if async_bodies {
            format!(
                "let __megi_fn = async function() {{\n{}\nreturn {{ {} }};\n}};\n\
                 __megi_fn().then(function(__v) {{ __megi_mods[{}] = __v; }}, \
                 function(__e) {{ __megi_mods[{}] = {{ __megi_error: String(__e) }}; }});",
                module.body_js,
                export_pairs,
                quote_js(&module.url),
                quote_js(&module.url),
            )
        } else {
            format!(
                "let __megi_fn = function() {{\n{}\nreturn {{ {} }};\n}};\n__megi_mods[{}] = __megi_fn();",
                module.body_js,
                export_pairs,
                quote_js(&module.url),
            )
        };
        rt.eval(&wrapped)
            .map_err(|e| JsError::Runtime(e.to_string()))?;
        if async_bodies {
            async_timer_tasks += drive_module_settlement(
                rt,
                &module.url,
                &timer_budget,
                import_map,
                resolver,
                loader,
            )?;
        }
    }
    let exports = read_exports_from_registry(rt, &entry_url, &entry_export_names);
    Ok((
        ModuleOutcome {
            url: entry_url,
            exports,
        },
        async_timer_tasks,
    ))
}

/// Whether a `\uHHHH` escape decodes to a letter used by a module keyword.
fn contains_escaped_keyword(source: &str) -> bool {
    let bytes = source.as_bytes();
    for index in 0..bytes.len().saturating_sub(5) {
        if bytes[index] == b'\\' && bytes.get(index + 1) == Some(&b'u') {
            let Some(hex) = source.get(index + 2..index + 6) else {
                continue;
            };
            if let Ok(value) = u32::from_str_radix(hex, 16)
                && let Some(ch) = char::from_u32(value)
                && matches!(
                    ch,
                    'a' | 's'
                        | 'f'
                        | 'r'
                        | 'o'
                        | 'm'
                        | 'd'
                        | 'e'
                        | 'l'
                        | 't'
                        | 'i'
                        | 'p'
                        | 'x'
                        | 'u'
                )
            {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn visit_module(
    url: &str,
    inline_source: Option<String>,
    depth: usize,
    loaded_count: &mut usize,
    states: &mut HashMap<String, VisitState>,
    order: &mut Vec<ParsedModule>,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
    allow_cycles: bool,
) -> Result<(), JsError> {
    if depth > MAX_MODULE_DEPTH {
        return Err(JsError::ModuleDepth(format!(
            "module depth exceeded {MAX_MODULE_DEPTH} at `{url}`"
        )));
    }
    match states.get(url).copied() {
        Some(VisitState::Visiting) => {
            // Async entry points evaluate cyclic graphs in DFS post-order,
            // breaking the back-edge: the ancestor module finishes after
            // this one, so bindings read at call time (after settlement)
            // observe initialized values through the registry snapshots
            // taken at each module's own completion.
            if allow_cycles {
                return Ok(());
            }
            return Err(JsError::ModuleCycle(format!(
                "circular dependency involving `{url}`"
            )));
        }
        Some(VisitState::Done) => return Ok(()),
        None => {}
    }
    states.insert(url.to_owned(), VisitState::Visiting);

    let source = match inline_source {
        Some(s) => s,
        None => {
            let load_fn = loader.ok_or_else(|| {
                JsError::ModuleNotFound(format!("no module loader installed for `{url}`"))
            })?;
            load_fn(url)?
        }
    };

    let parsed = rewrite_module(&source, url, import_map, resolver)?;
    for dep in &parsed.deps {
        if !states.contains_key(dep) {
            *loaded_count += 1;
            if *loaded_count > MAX_MODULES {
                return Err(JsError::ModuleBudget(format!(
                    "module graph exceeded {MAX_MODULES} modules"
                )));
            }
        }
        visit_module(
            dep,
            None,
            depth + 1,
            loaded_count,
            states,
            order,
            import_map,
            resolver,
            loader,
            allow_cycles,
        )?;
    }

    states.insert(url.to_owned(), VisitState::Done);
    order.push(parsed);
    Ok(())
}

pub(super) fn registry_contains(rt: &DomRuntime, url: &str) -> bool {
    let Some(Value::Obj(mods)) =
        crate::vm::prop_by_name(rt.vm.global_obj, "__megi_mods", &rt.vm.heap)
    else {
        return false;
    };
    crate::vm::prop_by_name(mods, url, &rt.vm.heap).is_some()
}

/// Drives microtasks (and due timers, advancing the virtual clock to the
/// next due time within budget) until the async module wrapper settles its
/// result into the registry. Returns the number of timer callbacks fired.
fn drive_module_settlement(
    rt: &mut DomRuntime,
    url: &str,
    budget: &super::ModuleAsyncBudget,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
) -> Result<usize, JsError> {
    let host_state = rt.host_state();
    let fired_before = host_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .timer_callbacks_fired;
    let start_now = host_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .now_ms;
    let mut spins = 0_usize;
    loop {
        if registry_contains(rt, url) {
            break;
        }
        rt.run_microtasks();
        // Dynamic imports issued by the awaiting body settle here too.
        drain_dynamic_imports(rt, import_map, resolver, loader);
        if registry_contains(rt, url) {
            break;
        }
        // Advance the virtual clock to the next pending timer when nothing
        // is due yet; the budget bounds both tasks and virtual time.
        let next_due = {
            let st = host_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.timers.iter().map(|(_, due, _, _)| *due).min()
        };
        if let Some(due) = next_due {
            let mut st = host_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if due > st.now_ms {
                if due - start_now > budget.virtual_time_ms {
                    return Err(JsError::Runtime(format!(
                        "module `{url}` top-level await exceeded the virtual-time budget"
                    )));
                }
                st.now_ms = due;
            }
        }
        rt.run_timers();
        spins += 1;
        let fired = host_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .timer_callbacks_fired
            .saturating_sub(fired_before);
        if fired > budget.timer_tasks || spins > budget.timer_tasks.saturating_add(64) {
            return Err(JsError::Runtime(format!(
                "module `{url}` top-level await exceeded the timer-task budget"
            )));
        }
        if spins > 10_000 {
            return Err(JsError::Runtime(format!(
                "module `{url}` top-level await did not settle"
            )));
        }
    }
    // Surface a rejected module body as a typed runtime error.
    if let Some(Value::Obj(mods)) =
        crate::vm::prop_by_name(rt.vm.global_obj, "__megi_mods", &rt.vm.heap)
        && let Some(Value::Obj(mobj)) = crate::vm::prop_by_name(mods, url, &rt.vm.heap)
        && let Some(error) = crate::vm::prop_by_name(mobj, "__megi_error", &rt.vm.heap)
    {
        let message = error.format(&rt.vm.heap);
        // Clear the sentinel so a kept registry entry never masquerades as
        // successfully evaluated exports on a later import.
        let err_key = rt.vm.heap.intern("__megi_error");
        rt.vm.heap.delete_prop(mobj, err_key);
        let url_key = rt.vm.heap.intern(url);
        let _ = rt.vm.heap.delete_prop(mods, url_key);
        return Err(JsError::Runtime(message));
    }
    Ok(host_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .timer_callbacks_fired
        .saturating_sub(fired_before))
}

pub(super) fn ensure_mod_registry(rt: &mut DomRuntime) {
    let key = rt.vm.heap.intern("__megi_mods");
    if rt.vm.heap.get_prop(rt.vm.global_obj, key).is_none() {
        let obj = rt.vm.heap.alloc_object(None);
        rt.vm.heap.set_prop(rt.vm.global_obj, key, Value::Obj(obj));
    }
}

fn read_exports_from_registry(
    rt: &DomRuntime,
    url: &str,
    names: &[String],
) -> Vec<(String, String)> {
    let Some(Value::Obj(mods)) =
        crate::vm::prop_by_name(rt.vm.global_obj, "__megi_mods", &rt.vm.heap)
    else {
        return Vec::new();
    };
    let Some(Value::Obj(mobj)) = crate::vm::prop_by_name(mods, url, &rt.vm.heap) else {
        return Vec::new();
    };
    names
        .iter()
        .filter_map(|name| {
            let val = crate::vm::prop_by_name(mobj, name, &rt.vm.heap)?;
            Some((name.clone(), val.format(&rt.vm.heap)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::contains_escaped_keyword;

    #[test]
    fn escaped_keyword_scan_tolerates_non_ascii_after_unicode_escape() {
        // Regression: slicing source[index+2..index+6] panicked when the
        // hex window landed inside a multibyte character.
        assert!(!contains_escaped_keyword("var s = '\\u€€';"));
        assert!(!contains_escaped_keyword("\\u00e9clair"));
        assert!(contains_escaped_keyword("var \\u0069mport = 1;"));
    }
}
