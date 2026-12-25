//! Script-inserted `<script>` elements: «prepare the script element» on the host side.
//!
//! WHATWG HTML §4.12.1: the parser runs its own scripts, but a script inserted by script is
//! run by the insertion steps, asynchronously with respect to the inserting turn. The realm
//! records the request (`megi_js::JsRuntime::take_pending_scripts`); this module owns what
//! the realm does not: URL resolution against the document, CSP, the network, the byte
//! budgets and the `load`/`error` events.

use megi_net::{ResourceLoader, Scheme, Url};

use super::types::{ScriptExecution, ScriptingHostContext, ScriptingLimits};
use super::{event_loop, modules};

/// Maximum insertion waves drained for one document.
///
/// A bundle that appends a script per chunk is bounded by the page's own task budget, but
/// the *waves* of "script inserts script" need an explicit cap so a pathological page cannot
/// keep the render alive forever.
pub(crate) const MAX_SCRIPT_WAVES: usize = 16;

/// Runs every `<script>` a script inserted, in insertion order, until the queue drains.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_pending_scripts(
    runtime: &mut megi_js::JsRuntime,
    document_url: &Url,
    host: &ScriptingHostContext,
    limits: ScriptingLimits,
    scripting_started: std::time::Instant,
    remaining_loops: &mut u64,
    execution: &mut ScriptExecution,
    warnings: &mut Vec<String>,
) {
    let mut loader = ResourceLoader::with_options(host.fetch_options.clone())
        .with_allow_file(document_url.is_file());
    loader.set_mixed_content_context(Some(document_url.scheme()));
    let mut total_bytes = 0usize;
    let trace = std::env::var_os("MEGI_TRACE_SCRIPTS").is_some();
    for _wave in 0..MAX_SCRIPT_WAVES {
        if limits.max_scripting_wall_ms > 0
            && (scripting_started.elapsed().as_millis() as u64) >= limits.max_scripting_wall_ms
        {
            if !execution.limited {
                execution.limited = true;
                warnings.push(format!(
                    "scripting wall-clock budget exhausted ({} ms); skipping remaining dynamic scripts",
                    limits.max_scripting_wall_ms
                ));
            }
            return;
        }
        let pending = runtime.take_pending_scripts();
        if pending.is_empty() {
            return;
        }
        if pending.len() > 1 && !host.no_network {
            let batch: Vec<(Url, bool)> = pending
                .iter()
                .filter_map(|script| {
                    let src = script.src.as_deref()?;
                    let url = document_url.join(src).ok()?;
                    let lower = url.as_str().to_ascii_lowercase();
                    if lower.contains("wrappermessaging")
                        || lower.contains("privacy-mgmt")
                        || lower.contains("consent")
                        || lower.contains("tinypass")
                    {
                        return None;
                    }
                    if let Some(policy) = &host.csp
                        && !policy.allows_external(&url, document_url)
                    {
                        return None;
                    }
                    matches!(url.scheme(), Scheme::Http | Scheme::Https)
                        .then_some((url, script.is_module))
                })
                .collect();
            if batch.len() > 1 {
                let refs: Vec<(&Url, bool, bool)> =
                    batch.iter().map(|(u, cors)| (u, *cors, true)).collect();
                let _ = loader.load_many_checked(&refs);
            }
        }
        for script in pending {
            if limits.max_scripting_wall_ms > 0
                && (scripting_started.elapsed().as_millis() as u64) >= limits.max_scripting_wall_ms
            {
                if !execution.limited {
                    execution.limited = true;
                    warnings.push(format!(
                        "scripting wall-clock budget exhausted ({} ms); skipping remaining dynamic scripts",
                        limits.max_scripting_wall_ms
                    ));
                }
                return;
            }
            let source_name = match &script.src {
                Some(src) => match document_url.join(src) {
                    Ok(url) => url.as_str().to_owned(),
                    Err(error) => {
                        execution.failed += 1;
                        warnings.push(format!("inserted script {src} has an invalid URL: {error}"));
                        dispatch(runtime, script.node, "error", warnings);
                        continue;
                    }
                },
                None => document_url.as_str().to_owned(),
            };
            // Skip third-party consent/CMP scripts that recurse beyond budget.
            let lower = source_name.to_ascii_lowercase();
            if lower.contains("wrappermessaging")
                || lower.contains("privacy-mgmt")
                || lower.contains("consent")
                || lower.contains("tinypass")
            {
                execution.failed += 1;
                dispatch(runtime, script.node, "error", warnings);
                continue;
            }
            let text = if let Some(src) = &script.src {
                let Ok(url) = document_url.join(src) else {
                    continue;
                };
                match fetch(
                    host,
                    limits,
                    document_url,
                    &mut loader,
                    &url,
                    script.is_module,
                    &mut total_bytes,
                ) {
                    Ok(text) => text,
                    Err(reason) => {
                        execution.failed += 1;
                        warnings.push(format!("inserted script {url}: {reason}"));
                        dispatch(runtime, script.node, "error", warnings);
                        continue;
                    }
                }
            } else {
                // An inline script is capped like a parsed one (#465): the insert path must
                // not become a way around `max_script_bytes`.
                let text = script.text;
                if text.len() > limits.max_script_bytes {
                    execution.failed += 1;
                    warnings.push(format!(
                        "inserted inline script is {} bytes, larger than the {}-byte cap; skipped",
                        text.len(),
                        limits.max_script_bytes
                    ));
                    dispatch(runtime, script.node, "error", warnings);
                    continue;
                }
                text
            };

            // `MEGI_DUMP_SCRIPTS=1` prints every evaluated source with its name,
            // so a failing third-party bundle can be recovered and inspected.
            if std::env::var_os("MEGI_DUMP_SCRIPTS").is_some() {
                eprintln!("SCRIPT-DUMP dynamic {source_name}\n{text}\nSCRIPT-DUMP-END");
            }
            let grant = limits.budget.loop_iterations.min(*remaining_loops);
            if grant == 0 {
                execution.limited = true;
                warnings.push(
                    "total JavaScript loop-iteration budget exhausted; skipping inserted scripts"
                        .to_owned(),
                );
                return;
            }
            let budget = megi_js::Budget {
                loop_iterations: grant,
                recursion_limit: limits.budget.recursion_limit,
                stack_size_limit: limits.budget.stack_size_limit,
            };
            runtime.set_budget(budget);
            let steps_before = runtime.steps_used();
            let script_started = std::time::Instant::now();
            runtime.set_current_script(Some(script.node));
            let result = if script.is_module {
                let base = source_name.clone();
                match runtime.eval_module(&text, &source_name, &base, &budget) {
                    Ok(_) => Ok(()),
                    Err(
                        megi_js::JsError::DynamicImport(_) | megi_js::JsError::TopLevelAwait(_),
                    ) => {
                        let module_budget = megi_js::ModuleAsyncBudget {
                            timer_tasks: limits.max_tasks,
                            virtual_time_ms: limits.max_virtual_time_ms,
                        };
                        runtime
                            .eval_module_async_with_budget(
                                &text,
                                &source_name,
                                &base,
                                &budget,
                                module_budget,
                            )
                            .map(|_| ())
                    }
                    Err(error) => Err(error),
                }
            } else {
                runtime.eval(&text, &source_name).map(|_| ())
            };
            runtime.set_current_script(None);
            if trace {
                eprintln!(
                    "trace: {:>8} B {:>8} ms dynamic {} {}",
                    text.len(),
                    script_started.elapsed().as_millis(),
                    if script.is_module {
                        "module"
                    } else {
                        "classic"
                    },
                    source_name
                );
            }
            let hit_loop_budget = matches!(&result, Err(megi_js::JsError::Budget(_)));
            match result {
                Ok(()) => {
                    execution.executed += 1;
                    dispatch(runtime, script.node, "load", warnings);
                }
                Err(error) => {
                    execution.failed += 1;
                    if matches!(error, megi_js::JsError::Budget(_)) {
                        execution.limited = true;
                    }
                    let kind = if script.is_module { "module" } else { "script" };
                    warnings.push(format!("inserted {kind} {source_name} failed: {error}"));
                    dispatch(runtime, script.node, "error", warnings);
                }
            }
            event_loop::drain_microtasks(runtime, warnings);
            let consumed_loops = if hit_loop_budget {
                grant
            } else {
                runtime
                    .steps_used()
                    .saturating_sub(steps_before)
                    .div_ceil(16)
                    .min(grant)
            };
            *remaining_loops = (*remaining_loops).saturating_sub(consumed_loops);
        }
    }
    execution.limited = true;
    warnings.push(format!(
        "inserted scripts kept enqueueing more scripts; stopped after {MAX_SCRIPT_WAVES} waves"
    ));
}

/// Fetches one inserted script, applying the same policy as the parser: `--no-network`,
/// CSP `script-src`, the per-script and total byte caps, and the local-file jail.
fn fetch(
    host: &ScriptingHostContext,
    limits: ScriptingLimits,
    document_url: &Url,
    loader: &mut ResourceLoader,
    url: &Url,
    is_module: bool,
    total_bytes: &mut usize,
) -> Result<String, String> {
    if let Some(policy) = &host.csp
        && !policy.allows_external(url, document_url)
    {
        return Err("Content-Security-Policy blocks this script".to_owned());
    }
    if host.no_network && matches!(url.scheme(), Scheme::Http | Scheme::Https) {
        return Err("--no-network prevents loading it".to_owned());
    }
    if url.scheme() == Scheme::File && !modules::file_fetch_allowed(document_url, url) {
        return Err("local file access is blocked for this document".to_owned());
    }
    // WHATWG Fetch §4.1: `<script>` defaults to `no-cors`, so a classic script served by a
    // third-party CDN (consent managers, analytics, ad loaders) is readable without an
    // `Access-Control-Allow-Origin` header. Modules are always CORS (WHATWG HTML
    // §8.1.3.1), which is why the two paths differ — applying CORS to a classic script
    // rejects scripts every browser runs.
    let resource = if is_module {
        loader.load_checked(url, true)
    } else {
        loader.load_no_cors_checked(url, true)
    }
    .map_err(|error| format!("cannot load: {error}"))?;
    if resource.bytes.len() > limits.max_script_bytes {
        return Err(format!(
            "{} bytes exceeds max_script_bytes={}",
            resource.bytes.len(),
            limits.max_script_bytes
        ));
    }
    *total_bytes = total_bytes.saturating_add(resource.bytes.len());
    if *total_bytes > limits.max_total_bytes {
        return Err(format!(
            "document scripts exceed max_total_bytes={}",
            limits.max_total_bytes
        ));
    }
    let bytes: Vec<u8> = resource.bytes.to_vec();
    String::from_utf8(bytes).map_err(|error| format!("not valid UTF-8: {error}"))
}

/// Fires `load`/`error` on the element (WHATWG HTML §4.12.1 steps 7/10), so a loader that
/// chains on `s.onload` continues.
fn dispatch(
    runtime: &mut megi_js::JsRuntime,
    node: megi_core::NodeId,
    event_type: &str,
    warnings: &mut Vec<String>,
) {
    if let Err(error) = runtime.dispatch_event(
        megi_js::events::JsEventTarget::Node(node),
        event_type,
        false,
    ) {
        warnings.push(format!(
            "cannot dispatch {event_type} on an inserted script: {error}"
        ));
    }
}
