//! Statement-aware ES module source rewriting (import/export lifting,
//! specifier resolution) for the native module evaluator.

use std::collections::HashSet;

use crate::error::JsError;
use crate::host::ModuleResolver;
use crate::import_map::ImportMap;

use super::module_dynamic::rewrite_dynamic_imports;

pub(super) struct ParsedModule {
    pub(super) url: String,
    pub(super) body_js: String,
    pub(super) exports: Vec<(String, String)>,
    pub(super) deps: Vec<String>,
}

pub(super) fn rewrite_module(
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

pub(super) fn resolve_specifier(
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

pub(super) fn quote_js(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
