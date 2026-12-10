//! Synchronous/deterministic ES module graph evaluator for `native-vm`.

use std::collections::{HashMap, HashSet};

use crate::ModuleOutcome;
use crate::error::JsError;
use crate::host::{ModuleLoader, ModuleResolver};
use crate::import_map::ImportMap;
use crate::vm::DomRuntime;
use crate::vm::Value;

const MAX_MODULE_DEPTH: usize = 64;
const MAX_MODULES: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitState {
    Visiting,
    Done,
}

struct ParsedModule {
    url: String,
    body_js: String,
    exports: Vec<(String, String)>,
    deps: Vec<String>,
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
            let hex = &source[index + 2..index + 6];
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

fn rewrite_module(
    source: &str,
    url: &str,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
) -> Result<ParsedModule, JsError> {
    // Statement-aware rewrite (ported from the Boa preprocessor): bundlers
    // emit several statements per line and template literals spanning lines,
    // so import/export declarations must be lifted by top-level statement
    // boundaries, never by physical lines. `import.meta.url` keeps the
    // textual replacement the previous rewriter used.
    let flattened = super::module_scan::join_line_breaks_before_commas(source);
    let mut body = String::with_capacity(source.len() + 128);
    let mut exports: Vec<(String, String)> = Vec::new();
    let mut deps: Vec<String> = Vec::new();
    let mut seen_deps = HashSet::new();
    let mut reexport_seq = 0_usize;

    for statement in super::module_scan::statements(&flattened) {
        let trimmed = statement.trim();
        if let Some(rest) = import_rest(trimmed) {
            let rest = rest.trim().trim_end_matches(';').trim();
            if rest.starts_with('"') || rest.starts_with('\'') {
                let spec = rest.trim_matches(['"', '\'']);
                let dep_url = resolve_specifier(spec, url, import_map, resolver)?;
                if seen_deps.insert(dep_url.clone()) {
                    deps.push(dep_url);
                }
                continue;
            }
            let (head, spec) = import_specifier(rest).ok_or_else(|| {
                JsError::ModuleSyntax(format!("unsupported import syntax: `{trimmed}`"))
            })?;
            let dep_url = resolve_specifier(&spec, url, import_map, resolver)?;
            if seen_deps.insert(dep_url.clone()) {
                deps.push(dep_url.clone());
            }
            body.push_str(&import_binding_code(&head, &dep_url));
            body.push('\n');
            continue;
        }
        if let Some(rest) = export_rest(trimmed) {
            let rest = rest.trim();
            // `export default <expr>` (spaced or minifier-glued).
            if let Some(expr) = rest.strip_prefix("default").filter(|after| {
                after.starts_with(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '$')
            }) {
                let expr = expr.trim().trim_end_matches(';').trim();
                exports.push(("default".to_owned(), "__megi_default".to_owned()));
                body.push_str(&format!("let __megi_default = ({expr});\n"));
                continue;
            }
            if rest.starts_with('{') {
                let (inner, tail) = split_named_list(rest);
                let pairs = parse_named_list(inner);
                let tail = tail.trim().trim_end_matches(';').trim();
                if let Some(spec) = tail
                    .strip_prefix("from")
                    .map(|s| s.trim().trim_matches(['"', '\'']))
                    .filter(|s| !s.is_empty())
                {
                    // Re-export: `export { a as b } from "./dep.js"`.
                    let dep_url = resolve_specifier(spec, url, import_map, resolver)?;
                    if seen_deps.insert(dep_url.clone()) {
                        deps.push(dep_url.clone());
                    }
                    let temp = format!("__megi_reexport_{reexport_seq}");
                    reexport_seq += 1;
                    body.push_str(&format!(
                        "let {temp} = __megi_mods[{}];\n",
                        quote_js(&dep_url)
                    ));
                    for (local, exported) in pairs {
                        exports.push((exported, format!("{temp}[{}]", quote_js(&local))));
                    }
                } else {
                    for (local, exported) in pairs {
                        exports.push((exported, local));
                    }
                }
                continue;
            }
            if rest.starts_with('*') {
                return Err(JsError::ModuleSyntax(format!(
                    "unsupported export syntax: `{trimmed}`"
                )));
            }
            let names = export_declared_names(rest);
            if names.is_empty() {
                return Err(JsError::ModuleSyntax(format!(
                    "unsupported export syntax: `{trimmed}`"
                )));
            }
            for name in names {
                exports.push((name.clone(), name));
            }
            body.push_str(rest);
            body.push('\n');
            continue;
        }
        body.push_str(statement);
        body.push('\n');
    }

    let mut body = body.replace("import.meta.url", &quote_js(url));
    rewrite_dynamic_imports(&mut body, url)?;
    Ok(ParsedModule {
        url: url.to_owned(),
        body_js: body,
        exports,
        deps,
    })
}

/// The text after `import` when it opens an import declaration, including
/// minifier-glued forms (`import{...}`, `import"spec"`, `import*as ns`).
fn import_rest(trimmed: &str) -> Option<&str> {
    if let Some(rest) = trimmed.strip_prefix("import ") {
        Some(rest)
    } else if let Some(rest) = trimmed.strip_prefix("import") {
        let next = rest.chars().next();
        if matches!(next, Some('{' | '"' | '\'' | '*')) {
            Some(rest)
        } else {
            None
        }
    } else {
        None
    }
}

/// The text after `export` when it opens an export declaration.
fn export_rest(trimmed: &str) -> Option<&str> {
    if let Some(rest) = trimmed.strip_prefix("export ") {
        Some(rest)
    } else if let Some(rest) = trimmed.strip_prefix("export") {
        let next = rest.chars().next();
        if matches!(next, Some('{' | '*' | '"' | '\''))
            || next.is_some_and(|c| c.is_ascii_alphabetic())
        {
            Some(rest)
        } else {
            None
        }
    } else {
        None
    }
}

/// Splits an import declaration head from its specifier. Minifiers drop the
/// spaces around `from` (`import{x}from"spec"`), so a glued `from"` counts too.
fn import_specifier(rest: &str) -> Option<(String, String)> {
    let rest = rest.trim().trim_end_matches(';').trim();
    let split = rest.rsplit_once(" from ").or_else(|| {
        let bytes = rest.as_bytes();
        let mut found = None;
        for i in 0..bytes.len().saturating_sub(4) {
            if &bytes[i..i + 4] == b"from" && matches!(bytes.get(i + 4), Some(b'"' | b'\'')) {
                found = Some((&rest[..i], &rest[i + 4..]));
            }
        }
        found
    });
    if let Some((head, tail)) = split {
        let head = if head.starts_with('{') {
            head
        } else {
            head.trim_end()
        };
        let specifier = tail.trim().trim_matches(['"', '\'']);
        if specifier.is_empty() {
            return None;
        }
        let head = head.trim().trim_end_matches(',').trim();
        Some((head.to_string(), specifier.to_string()))
    } else {
        let specifier = rest.trim_matches(['"', '\'']);
        (!specifier.is_empty()).then(|| (String::new(), specifier.to_string()))
    }
}

/// Parses `{ a, b as c }` into (first, second) pairs in written order.
fn parse_named_list(raw: &str) -> Vec<(String, String)> {
    let raw = raw.trim().trim_start_matches('{').trim_end_matches('}');
    raw.split(',')
        .filter_map(|item| {
            let item = item.trim();
            if item.is_empty() {
                return None;
            }
            if let Some((local, exported)) = item.split_once(" as ") {
                Some((local.trim().to_string(), exported.trim().to_string()))
            } else {
                Some((item.to_string(), item.to_string()))
            }
        })
        .collect()
}

/// Splits `{ ... }` from any trailing `from "spec"` clause.
fn split_named_list(rest: &str) -> (&str, &str) {
    match rest.find('}') {
        Some(end) => (&rest[..=end], &rest[end + 1..]),
        None => (rest, ""),
    }
}

/// Snapshot binding code for one import declaration against the registry.
fn import_binding_code(head: &str, dep_url: &str) -> String {
    let mod_ref = format!("__megi_mods[{}]", quote_js(dep_url));
    let head = head.trim();
    if head.is_empty() {
        return String::new();
    }
    if let Some(ns) = head
        .strip_prefix("* as ")
        .or_else(|| head.strip_prefix("*as "))
    {
        return format!("let {} = {mod_ref};", ns.trim());
    }
    if head.starts_with('{') {
        let mut out = String::new();
        // Pairs are (exported, local) for imports.
        for (exported, local) in parse_named_list(head)
            .iter()
            .map(|(a, b)| (a.clone(), b.clone()))
            .collect::<Vec<_>>()
        {
            // parse_named_list yields (written-first, written-second); for an
            // import item `orig as alias` the exported name is the first.
            out.push_str(&format!(
                "let {} = {mod_ref}[{}]; ",
                local,
                quote_js(&exported)
            ));
        }
        return out;
    }
    if let Some((default_name, named)) = head.split_once(',') {
        let mut out = format!("let {} = {mod_ref}[\"default\"]; ", default_name.trim());
        out.push_str(&import_binding_code(named.trim(), dep_url));
        return out;
    }
    format!("let {head} = {mod_ref}[\"default\"];")
}

/// Exported names of a declaration (`const`/`let`/`var` declarator list,
/// `function`, `async function`, `class`), splitting declarators only on
/// top-level commas so literals cannot produce bogus names.
fn export_declared_names(decl: &str) -> Vec<String> {
    let decl = decl.trim();
    if let Some(rest) = decl
        .strip_prefix("function ")
        .or_else(|| decl.strip_prefix("async function "))
        .or_else(|| decl.strip_prefix("class "))
    {
        return rest
            .split(|ch: char| ch == '(' || ch == '{' || ch.is_whitespace())
            .next()
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .into_iter()
            .collect();
    }
    let rest = decl
        .strip_prefix("const ")
        .or_else(|| decl.strip_prefix("let "))
        .or_else(|| decl.strip_prefix("var "))
        .unwrap_or(decl);
    let declarators = split_top_level_commas(rest);
    declarators
        .iter()
        .map(String::as_str)
        .filter_map(|declarator| {
            let name = declarator
                .split('=')
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches(['{', '[', '('])
                .trim();
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect()
}

/// Splits on commas at bracket depth 0, ignoring quoted strings.
fn split_top_level_commas(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0_usize;
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            current.push(ch);
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' | '`' => {
                quote = Some(ch);
                current.push(ch);
            }
            '(' | '[' | '{' => {
                depth += 1;
                current.push(ch);
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut current));
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}

fn resolve_specifier(
    specifier: &str,
    importer: &str,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
) -> Result<String, JsError> {
    if let Some(map) = import_map
        && let Some(mapped) = map.resolve_with_base(specifier, Some(importer))
    {
        return mapped.ok_or_else(|| {
            JsError::ImportMapBlocked(format!(
                "import specifier `{specifier}` blocked by import map"
            ))
        });
    }
    if let Some(res_fn) = resolver {
        return res_fn(specifier, importer)?.ok_or_else(|| {
            JsError::ModuleNotFound(format!("could not resolve `{specifier}` from `{importer}`"))
        });
    }
    if specifier.contains("://") {
        return Ok(specifier.to_owned());
    }
    if let Some(rel) = specifier.strip_prefix("./")
        && let Some((dir, _)) = importer.rsplit_once('/')
    {
        return Ok(format!("{dir}/{rel}"));
    }
    Err(JsError::ModuleNotFound(format!(
        "could not resolve `{specifier}` from `{importer}`"
    )))
}

fn registry_contains(rt: &DomRuntime, url: &str) -> bool {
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

fn ensure_mod_registry(rt: &mut DomRuntime) {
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

fn quote_js(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Rewrites `import(<expr>)` calls (literal or runtime-computed) into
/// `__megiDynamicImport(<expr>, "<module url>")` calls, resolved at the
/// microtask checkpoint by [`drain_dynamic_imports`]. Searches a masked copy
/// so occurrences inside strings/comments are left alone.
fn rewrite_dynamic_imports(body: &mut String, url: &str) -> Result<(), JsError> {
    let masked = super::module_scan::mask_js_literals(body);
    let mut output = String::with_capacity(body.len());
    let mut cursor = 0_usize;
    while let Some(relative) = masked[cursor..].find("import") {
        let index = cursor + relative;
        let after = &body[index + "import".len()..];
        let trimmed = after.trim_start();
        if !trimmed.starts_with('(') || !is_import_call_boundary(&body, index) {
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
    let error = crate::vm::exec_collections::error_builtin(
        91,
        crate::vm::Value::Undefined,
        &[message],
        &mut vm.heap,
    );
    error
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
