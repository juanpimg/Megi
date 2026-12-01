use super::*;

/// Lifts the `import`/`export` declarations of a module into the generated wrapper and
/// returns the remaining source as the script body of `eval_module`.
///
/// The source is lexed, never split by lines: bundlers emit one multi-megabyte line and the
/// template literals inside it span several lines, so a statement boundary is a `;` or a line
/// terminator at bracket depth 0 outside every literal (ECMA-262 §12.6, §12.8.6). Statement
/// detection covers `import`/`export` only when they are followed by the tokens the grammar
/// allows without whitespace (`import{...}from"..."`, `export{...}`, ECMA-262 §16.2.1.5 and
/// §16.2.3), and `import.meta` is rewritten by `module_scan` (ECMA-262 §13.3.12).
pub(crate) fn transform_module(source: &str, url: &str) -> Result<ParsedModule, JsError> {
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut body_lines: Vec<String> = Vec::new();
    // #1879: bundled modules often put several statements on one line
    // (`export const a=1;export const b=2;`). Process each top-level statement.
    let rewritten = module_scan::rewrite_import_meta(source);
    // #2246: Boa rejects a line terminator before `,` inside a `const`/`let`
    // declaration, so flatten those breaks before splitting the statements.
    let flattened = module_scan::join_line_breaks_before_commas(&rewritten);
    for statement in module_scan::statements(&flattened) {
        let trimmed = statement.trim();
        // CSS-style minifiers drop the space after the keyword: `import{...}`,
        // `import"spec"`, `export{...}`. ES grammar allows no whitespace here,
        // but only when the next token is not an identifier (#1920/#1936).
        let import_rest = if let Some(rest) = trimmed.strip_prefix("import ") {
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
        };
        if let Some(import_rest) = import_rest {
            let rest = import_rest.trim().trim_end_matches(';').trim();
            if rest.starts_with('"') || rest.starts_with('\'') {
                let specifier = rest.trim_matches(['"', '\'']).to_string();
                imports.push(ImportSpec {
                    specifier,
                    binding: ImportBinding::SideEffect,
                });
                continue;
            }
            let Some((head, specifier)) = import_specifier(rest) else {
                return Err(JsError::ModuleSyntax(format!(
                    "unsupported import statement in {url}: {trimmed}"
                )));
            };
            let binding = if head.is_empty() {
                ImportBinding::SideEffect
            } else if head.starts_with("* as ") || head.starts_with("*as ") {
                ImportBinding::Namespace(
                    head.strip_prefix("* as ")
                        .or_else(|| head.strip_prefix("*as "))
                        .map(str::trim)
                        .unwrap_or_else(|| head.trim())
                        .to_string(),
                )
            } else if head.starts_with('{') {
                ImportBinding::Named(parse_import_named_list(&head))
            } else if let Some((default_name, named)) = head.split_once(',') {
                let mut bindings = vec![(default_name.trim().to_string(), "default".to_string())];
                bindings.extend(parse_import_named_list(named));
                ImportBinding::Named(bindings)
            } else {
                ImportBinding::Default(head.to_string())
            };
            imports.push(ImportSpec { specifier, binding });
            continue;
        }
        let export_rest = if let Some(rest) = trimmed.strip_prefix("export ") {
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
        };
        if let Some(rest) = export_rest {
            let rest = rest.trim();
            if let Some(default) = rest.strip_prefix("default ") {
                let default = default.trim().trim_end_matches(';').trim();
                body_lines.push(format!("const __megi_default = ({default});"));
                exports.push(("default".to_string(), "__megi_default".to_string()));
                continue;
            }
            if rest.starts_with('{') {
                let mapping = parse_named_list(rest.trim_end_matches(';'));
                for (local, exported) in mapping {
                    exports.push((exported, local));
                }
                continue;
            }
            let names = export_declared_names(rest);
            if names.is_empty() {
                return Err(JsError::ModuleSyntax(format!(
                    "unsupported export statement in {url}: {trimmed}"
                )));
            }
            for name in names {
                exports.push((name.clone(), name));
            }
            body_lines.push(rest.to_string());
            continue;
        }
        body_lines.push(statement.to_string());
    }
    let mut body = body_lines.join("\n");
    let dynamic_imports = rewrite_dynamic_imports(&mut body, url)?;
    Ok(ParsedModule {
        imports,
        body,
        exports,
        dynamic_imports,
    })
}

/// Rewrites literal `import("specifier")` calls into `__MEGI_DYNAMIC_k__` placeholders and
/// returns the literal specifiers. Non-literal arguments are rewritten to a native
/// `__megiDynamicImport(expr, base_url)` call resolved at runtime (F6).
pub(crate) fn rewrite_dynamic_imports(
    body: &mut String,
    url: &str,
) -> Result<Vec<String>, JsError> {
    let mut specifiers: Vec<String> = Vec::new();
    let mut output = String::with_capacity(body.len());
    // #1850: search a masked copy, where strings/template literals and comments are
    // spaces, so an `import(...)` written inside one of them is not mistaken for a
    // real dynamic import. `module_scan::mask_js_literals` preserves byte length, so every
    // offset found here maps directly onto the original source.
    let masked = module_scan::mask_js_literals(body);
    let mut cursor = 0usize;
    while let Some(relative) = masked[cursor..].find("import") {
        let index = cursor + relative;
        let after = &body[index + "import".len()..];
        if !after.trim_start().starts_with('(') {
            output.push_str(&body[cursor..index + "import".len()]);
            cursor = index + "import".len();
            continue;
        }
        let mut inner = after.trim_start();
        inner = &inner[1..];
        inner = inner.trim_start();
        let Some(quote) = inner.chars().next().filter(|ch| *ch == '\'' || *ch == '"') else {
            // F6-IMPORTMAP-SCOPES: a runtime (non-literal) specifier is resolved when the
            // call executes, through the host module resolver/import map. Rewrite the whole
            // call into a native helper carrying the current module's base URL.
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
            let replacement = format!("__megiDynamicImport({expression}, {})", module_quote(url));
            let consumed = index + "import".len() + (after.len() - inner.len()) + end + 1;
            output.push_str(&body[cursor..index]);
            output.push_str(&replacement);
            cursor = consumed.min(body.len());
            continue;
        };
        let Some(close) = inner[1..].find(quote) else {
            return Err(JsError::DynamicImport(
                "unterminated import() specifier".to_string(),
            ));
        };
        let specifier = inner[1..1 + close].to_string();
        let after_literal = &inner[1 + close + 1..];
        let Some(paren_offset) = after_literal.find(')') else {
            return Err(JsError::DynamicImport(
                "unterminated import() call".to_string(),
            ));
        };
        if !after_literal[..paren_offset].trim().is_empty() {
            return Err(JsError::DynamicImport(
                "only one string-literal argument is supported".to_string(),
            ));
        }
        let position = specifiers
            .iter()
            .position(|existing| *existing == specifier)
            .unwrap_or_else(|| {
                specifiers.push(specifier.clone());
                specifiers.len() - 1
            });
        output.push_str(&format!("__MEGI_DYNAMIC_{position}__"));
        cursor = body.len() - after_literal[paren_offset + 1..].len();
    }
    output.push_str(&body[cursor..]);
    *body = output;
    Ok(specifiers)
}

/// Finds the index of the `)` matching the first `(` in `expression` (which starts just
/// after the opening paren), honouring nested brackets and quoted strings.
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

/// Detects top-level `await` (the synchronous module evaluator cannot suspend).
pub(crate) fn module_has_top_level_await(body: &str) -> bool {
    let masked = module_scan::mask_js_literals(body);
    let mut depth = 0i32;
    for line in masked.lines() {
        let trimmed = line.trim();
        if depth <= 0
            && (trimmed.starts_with("await ")
                || trimmed.starts_with("export default await ")
                || trimmed.contains("= await "))
        {
            return true;
        }
        for ch in line.chars() {
            match ch {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        }
    }
    false
}

pub(crate) fn module_error(error: boa_engine::JsError) -> JsError {
    JsError::classify(&error.to_string())
}

pub(crate) fn resolve_module(
    context: &Context,
    specifier: &str,
    base: &str,
) -> Result<String, JsError> {
    // Clone the Arc provider out of the borrow before invoking it: a resolver may
    // re-enter JavaScript, which must not borrow the host again.
    let (import_target, resolver) = {
        let host = host_ref(context).map_err(|error| JsError::Internal(error.to_string()))?;
        (
            host.import_map
                .as_ref()
                .and_then(|map| map.resolve_with_base(specifier, Some(base))),
            host.module_resolver.clone(),
        )
    };
    if let Some(target) = import_target {
        let Some(target) = target else {
            return Err(JsError::ImportMapBlocked(format!(
                "{specifier} (base {base})"
            )));
        };
        if !target.contains("://")
            && !target.starts_with("data:")
            && let Some(resolver) = &resolver
            && let Some(abs) = resolver(&target, base)?
        {
            return Ok(abs);
        }
        return Ok(target);
    }
    let resolved = match &resolver {
        Some(resolver) => resolver(specifier, base)?,
        None => None,
    };
    resolved.ok_or_else(|| JsError::ModuleNotFound(format!("{specifier} (base {base})")))
}

pub(crate) fn load_module(context: &Context, url: &str) -> Result<String, JsError> {
    let loader = {
        host_ref(context)
            .map_err(|error| JsError::Internal(error.to_string()))?
            .module_loader
            .clone()
    };
    let loaded = match &loader {
        Some(loader) => Some(loader(url)?),
        None => None,
    };
    loaded.ok_or_else(|| JsError::ModuleNotFound(url.to_string()))
}

#[cfg(test)]
mod module_tests {
    use super::*;

    #[test]
    pub(crate) fn await_in_strings_and_comments_is_not_top_level_await() {
        assert!(module_has_top_level_await("await Promise.resolve(1);"));
        assert!(!module_has_top_level_await(
            "var s = 'await Promise.resolve(1)';"
        ));
        assert!(!module_has_top_level_await(
            "// await Promise.resolve(1)\nvar x = 1;"
        ));
        assert!(!module_has_top_level_await(
            "/* = await foo(); */ var x = 1;"
        ));
        assert!(!module_has_top_level_await("var s = `= await foo()`;"));
    }
}
