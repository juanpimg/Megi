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
pub(super) fn eval_module_graph(
    rt: &mut DomRuntime,
    source: &str,
    source_name: &str,
    base_url: &str,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
    loader: Option<&ModuleLoader>,
) -> Result<ModuleOutcome, JsError> {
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
    )?;

    ensure_mod_registry(rt);
    let mut entry_export_names: Vec<String> = Vec::new();
    let last_idx = order.len().saturating_sub(1);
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
        let wrapped = format!(
            "let __megi_fn = function() {{\n{}\nreturn {{ {} }};\n}};\n__megi_mods[{}] = __megi_fn();",
            module.body_js,
            export_pairs,
            quote_js(&module.url),
        );
        rt.eval(&wrapped)
            .map_err(|e| JsError::Runtime(e.to_string()))?;
    }

    let exports = read_exports_from_registry(rt, &entry_url, &entry_export_names);
    Ok(ModuleOutcome {
        url: entry_url,
        exports,
    })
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
) -> Result<(), JsError> {
    if depth > MAX_MODULE_DEPTH {
        return Err(JsError::ModuleDepth(format!(
            "module depth exceeded {MAX_MODULE_DEPTH} at `{url}`"
        )));
    }
    match states.get(url).copied() {
        Some(VisitState::Visiting) => {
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
    let mut body = String::with_capacity(source.len() + 128);
    let mut exports = Vec::new();
    let mut deps = Vec::new();
    let mut seen_deps = HashSet::new();
    let meta_url = quote_js(url);

    for raw_line in source.lines() {
        let line = raw_line.trim();
        if line.starts_with("import ")
            || line.starts_with("import\"")
            || line.starts_with("import'")
        {
            let (dep_url, rewritten) = rewrite_import(line, url, import_map, resolver)?;
            if seen_deps.insert(dep_url.clone()) {
                deps.push(dep_url);
            }
            body.push_str(&rewritten);
            body.push('\n');
            continue;
        }
        if let Some(rest) = line.strip_prefix("export ") {
            let rewritten = rewrite_export(rest.trim(), &mut exports)?;
            body.push_str(&rewritten.replace("import.meta.url", &meta_url));
            body.push('\n');
            continue;
        }
        body.push_str(&raw_line.replace("import.meta.url", &meta_url));
        body.push('\n');
    }

    Ok(ParsedModule {
        url: url.to_owned(),
        body_js: body,
        exports,
        deps,
    })
}

fn rewrite_import(
    line: &str,
    importer: &str,
    import_map: Option<&ImportMap>,
    resolver: Option<&ModuleResolver>,
) -> Result<(String, String), JsError> {
    let stripped = line.trim_end_matches(';').trim();
    if let Some((clause, spec_part)) = stripped
        .strip_prefix("import ")
        .and_then(|s| s.rsplit_once(" from "))
    {
        let spec = unquote(spec_part.trim())
            .ok_or_else(|| JsError::ModuleSyntax(format!("invalid import specifier: `{line}`")))?;
        let dep_url = resolve_specifier(spec, importer, import_map, resolver)?;
        let mod_ref = format!("__megi_mods[{}]", quote_js(&dep_url));
        let mut out = String::new();
        let clause = clause.trim();
        if let Some(ns) = clause.strip_prefix("* as ") {
            out.push_str(&format!("let {} = {mod_ref};", ns.trim()));
        } else if let Some(inner) = clause.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            emit_named_imports(inner, &mod_ref, &mut out);
        } else if let Some((def_name, named)) = clause.split_once(',') {
            out.push_str(&format!(
                "let {} = {mod_ref}[\"default\"]; ",
                def_name.trim()
            ));
            if let Some(inner) = named
                .trim()
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
            {
                emit_named_imports(inner, &mod_ref, &mut out);
            }
        } else {
            out.push_str(&format!("let {clause} = {mod_ref}[\"default\"];"));
        }
        return Ok((dep_url, out));
    }
    if let Some(spec) = stripped
        .strip_prefix("import")
        .and_then(|s| unquote(s.trim()))
    {
        let dep_url = resolve_specifier(spec, importer, import_map, resolver)?;
        return Ok((dep_url, String::new()));
    }
    Err(JsError::ModuleSyntax(format!(
        "unsupported import syntax: `{line}`"
    )))
}

fn emit_named_imports(inner: &str, mod_ref: &str, out: &mut String) {
    for part in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((orig, alias)) = part.split_once(" as ") {
            out.push_str(&format!(
                "let {} = {mod_ref}[{}]; ",
                alias.trim(),
                quote_js(orig.trim())
            ));
        } else {
            out.push_str(&format!("let {part} = {mod_ref}[{}]; ", quote_js(part)));
        }
    }
}

fn rewrite_export(rest: &str, exports: &mut Vec<(String, String)>) -> Result<String, JsError> {
    if let Some(expr) = rest.strip_prefix("default ") {
        exports.push(("default".to_owned(), "__megi_default".to_owned()));
        return Ok(format!("let __megi_default = {expr}"));
    }
    for kw in ["const ", "let ", "var "] {
        if let Some(after) = rest.strip_prefix(kw) {
            let ident = after
                .split(['=', ';', ' '])
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| JsError::ModuleSyntax(format!("invalid export `{rest}`")))?;
            exports.push((ident.to_owned(), ident.to_owned()));
            return Ok(rest.to_owned());
        }
    }
    for kw in ["function ", "class "] {
        if let Some(after) = rest.strip_prefix(kw) {
            let ident = after
                .split(['(', '{', ' '])
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| JsError::ModuleSyntax(format!("invalid export `{rest}`")))?;
            exports.push((ident.to_owned(), ident.to_owned()));
            return Ok(rest.to_owned());
        }
    }
    if let Some(inner) = rest
        .trim_end_matches(';')
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
    {
        for item in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((local, exported)) = item.split_once(" as ") {
                exports.push((exported.trim().to_owned(), local.trim().to_owned()));
            } else {
                exports.push((item.to_owned(), item.to_owned()));
            }
        }
        return Ok(String::new());
    }
    Err(JsError::ModuleSyntax(format!(
        "unsupported export syntax: `export {rest}`"
    )))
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

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .or_else(|| s.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
}

fn quote_js(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
