//! Orchestrates script evaluation in the JS realm and returns the mutated document.

use megi_core::Document;
use megi_net::Url;

#[cfg(feature = "js")]
use std::sync::Arc;

#[cfg(feature = "js")]
use super::module_path::needs_native_module_path;
use super::types::{LoadedScript, ScriptExecution, ScriptingHostContext, ScriptingLimits};
#[cfg(feature = "js")]
use super::{VIRTUAL_EPOCH_MS, dynamic, event_loop, lifecycle, modules, network, providers};

/// Executes `scripts` against `document` and returns the mutated document.
///
/// When the `js` feature is enabled this creates a [`megi_js::JsRuntime`] bound to the document,
/// evaluates every script with the configured budgets, drains promise microtasks and a
/// bounded number of timer callbacks, captures `console` output, and hands the document
/// back. Without the feature it is a no-op that reports the scripts as skipped.
#[cfg(feature = "js")]
pub fn execute_scripts(
    document: Document,
    document_url: &Url,
    scripts: Vec<LoadedScript>,
    limits: ScriptingLimits,
    host: &ScriptingHostContext,
    warnings: &mut Vec<String>,
) -> ScriptExecution {
    let mut execution = ScriptExecution {
        document,
        canvas_surfaces: std::collections::HashMap::new(),
        media_positions: std::collections::HashMap::new(),
        mse_media: megi_js::MseMediaStore::default(),
        frame_documents: Vec::new(),
        executed: 0,
        scripts_parsed: 0,
        scripts_reused: 0,
        failed: 0,
        console: Vec::new(),
        tasks_ran: 0,
        limited: false,
        loop_iterations: 0,
        virtual_time_ms: 0,
        timers_pending: 0,
        events_dispatched: 0,
        event_loop: std::time::Duration::ZERO,
        location_actions: Vec::new(),
        history_actions: Vec::new(),
        notifications: Vec::new(),
        print_requested: false,
    };
    // YouTube chooses VP9/AV1 + Opus/AAC only when the host can decode them. The
    // process-isolated ffmpeg backend is optional, so publish its availability to the
    // JS capability tables (`canPlayType`, `MediaSource.isTypeSupported`).
    megi_js::set_external_media_codecs(megi_image::media::external::available());

    if scripts.is_empty() {
        return execution;
    }
    // The native engine wins on script-heavy documents (measured live A/B: tokio
    // 24.7 s vs Boa 27.5 s) and loses on light ones (its realm setup is not
    // free), so the payload size decides. 128 KiB covers Next.js-scale bundles
    // while a trivial page stays on Boa.
    const NATIVE_ENGINE_MIN_SCRIPT_BYTES: usize = 128 * 1024;
    let script_bytes: usize = scripts.iter().map(|script| script.bytes).sum();
    let prefer_native =
        cfg!(feature = "engine-native") && script_bytes >= NATIVE_ENGINE_MIN_SCRIPT_BYTES;

    // Import maps are installed before any module is evaluated (R187). Only the first
    // `<script type="importmap">` is used; duplicates/invalid JSON are non-fatal warnings.
    let import_map_json =
        modules::import_map_source(&execution.document, limits.max_script_bytes, warnings);

    let trace_phases = std::env::var_os("MEGI_TRACE_PHASES").is_some();
    let setup_started = std::time::Instant::now();
    // Keep the original document so a runtime-construction failure is not fatal.
    let document_url_string = document_url.as_str().to_owned();
    let runtime_result = match host.script_source_cache.as_ref() {
        Some(cache) => megi_js::JsRuntime::with_document_and_source_cache(
            execution.document.clone(),
            document_url_string,
            Arc::clone(cache),
        ),
        None => megi_js::JsRuntime::with_document(execution.document.clone(), document_url_string),
    };
    let mut runtime = match runtime_result {
        Ok(runtime) => runtime,
        Err(error) => {
            warnings.push(format!("cannot start the JavaScript runtime: {error}"));
            return execution;
        }
    };

    if prefer_native {
        runtime.set_native_engine(true);
    }
    providers::install_frame_providers(&mut runtime, document_url, host);
    let import_map_integrity = providers::install_import_map(
        &mut runtime,
        import_map_json.as_deref(),
        document_url,
        host.csp.as_ref(),
        warnings,
    );
    providers::install_style_providers(&mut runtime, host);
    network::install_network_providers(&mut runtime, document_url, host, limits);
    providers::install_layout_provider(&mut runtime, host);
    let (location_actions, history_actions) = providers::install_navigation_providers(&mut runtime);
    providers::install_storage_providers(&mut runtime, document_url, host);
    modules::install_module_providers(
        &mut runtime,
        document_url,
        host,
        limits,
        import_map_integrity,
        &scripts,
    );
    runtime.set_media_decode_provider(crate::media_mse::build_mse_decode_provider());
    if let Some(sizes) = &host.image_sizes {
        runtime.set_image_sizes(Arc::clone(sizes));
    }
    for (node, meta) in &host.media_metadata {
        runtime.seed_media_metadata(*node, meta.clone());
    }
    if host.performance_profile {
        runtime.set_performance_profile(true);
    }
    if !host.permission_grants.is_empty() {
        let grants = host
            .permission_grants
            .iter()
            .map(|(name, state)| megi_js::host::PermissionGrant {
                name: name.clone(),
                state: state.clone(),
            })
            .collect();
        runtime.set_permission_grants(grants);
    }

    runtime.set_ready_state("loading");

    // The native realm does not share globals with Boa, so one document runs
    // entirely on one engine. Opt into the native engine only when every script
    // is native-safe; modules always need Boa's loader (#1189).
    let native_safe = scripts.iter().all(|script| {
        !script.is_module && megi_js::script_runs_natively(&script.text, &script.source_name)
    });
    runtime.set_allow_native_engine(native_safe);

    // Deterministic virtual clock: pin `now` to a fixed epoch before any script runs (the
    // host clock never goes backwards, so `run_until(0)` would keep the real startup
    // elapsed time and make timer/rAF due times machine-speed dependent).
    let _ = runtime.run_until(VIRTUAL_EPOCH_MS);

    let mut remaining_loops = limits.total_loop_iterations;

    // Timers pumped while driving top-level `await` count against the page timer budget.
    let setup_time = setup_started.elapsed();
    let scripting_started = std::time::Instant::now();
    let mut module_tasks = 0usize;
    let mut module_virtual_ms = 0u64;
    for script in scripts {
        if limits.max_scripting_wall_ms > 0
            && (scripting_started.elapsed().as_millis() as u64) >= limits.max_scripting_wall_ms
        {
            if !execution.limited {
                execution.limited = true;
                warnings.push(format!(
                    "scripting wall-clock budget exhausted ({} ms); skipping remaining scripts",
                    limits.max_scripting_wall_ms
                ));
            }
            break;
        }
        let grant = limits.budget.loop_iterations.min(remaining_loops);
        if grant == 0 {
            execution.limited = true;
            warnings.push(
                "total JavaScript loop-iteration budget exhausted; skipping remaining scripts"
                    .to_owned(),
            );
            break;
        }
        remaining_loops -= grant;
        let budget = megi_js::Budget {
            loop_iterations: grant,
            recursion_limit: limits.budget.recursion_limit,
            stack_size_limit: limits.budget.stack_size_limit,
        };
        runtime.set_budget(budget);
        // `MEGI_TRACE_SCRIPTS=1` reports what each script costs, which is the only way to tell a
        // slow engine from one pathological bundle.
        let trace_started = std::time::Instant::now();
        // `MEGI_DUMP_SCRIPTS=1` prints every evaluated source with its name, so a failing
        // third-party bundle can be recovered and inspected offline.
        if std::env::var_os("MEGI_DUMP_SCRIPTS").is_some() {
            eprintln!(
                "SCRIPT-DUMP {} {}\n{}\nSCRIPT-DUMP-END",
                if script.is_module {
                    "module"
                } else {
                    "classic"
                },
                script.source_name,
                script.text
            );
        }
        // `document.currentScript` is only non-null while this script is evaluating (#1887).
        runtime.set_current_script(Some(script.element));
        let result = if script.is_module {
            let base = script
                .module_url
                .clone()
                .unwrap_or_else(|| document_url.as_str());
            // The scanner is a heuristic; a miss only costs one synchronous evaluation, since
            // `eval_module` below reports `TopLevelAwait`/`DynamicImport` and is retried async.
            if needs_native_module_path(&script.text) {
                // Real top-level await and native dynamic `import(expr)`: native Boa modules
                // (live bindings included). The deterministic host loop drives microtasks/timers
                // to completion within the page budget.
                let module_budget = megi_js::ModuleAsyncBudget {
                    timer_tasks: limits.max_tasks.saturating_sub(module_tasks),
                    virtual_time_ms: limits.max_virtual_time_ms.saturating_sub(module_virtual_ms),
                };
                runtime
                    .eval_module_async_with_budget(
                        &script.text,
                        &script.source_name,
                        &base,
                        &budget,
                        module_budget,
                    )
                    .map(Some)
            } else {
                match runtime.eval_module(&script.text, &script.source_name, &base, &budget) {
                    Ok(_) => Ok(None),
                    Err(
                        megi_js::JsError::DynamicImport(_) | megi_js::JsError::TopLevelAwait(_),
                    ) => {
                        let module_budget = megi_js::ModuleAsyncBudget {
                            timer_tasks: limits.max_tasks.saturating_sub(module_tasks),
                            virtual_time_ms: limits
                                .max_virtual_time_ms
                                .saturating_sub(module_virtual_ms),
                        };
                        runtime
                            .eval_module_async_with_budget(
                                &script.text,
                                &script.source_name,
                                &base,
                                &budget,
                                module_budget,
                            )
                            .map(Some)
                    }
                    Err(error) => Err(error),
                }
            }
        } else {
            runtime
                .eval(&script.text, &script.source_name)
                .map(|_| None)
        };
        runtime.set_current_script(None);
        match result {
            Ok(Some(evaluated)) => {
                execution.executed += 1;
                module_tasks = module_tasks.saturating_add(evaluated.timer_tasks);
                module_virtual_ms = module_virtual_ms.saturating_add(evaluated.virtual_time_ms);
                if evaluated.limited {
                    execution.limited = true;
                    warnings.push(
                        "top-level await timer budget exhausted; module may be incomplete"
                            .to_owned(),
                    );
                }
            }
            Ok(None) => execution.executed += 1,
            Err(error) => {
                execution.failed += 1;
                if matches!(error, megi_js::JsError::Budget(_)) {
                    execution.limited = true;
                }
                let kind = if script.is_module { "module" } else { "script" };
                warnings.push(format!("{kind} {} failed: {error}", script.source_name));
            }
        }
        // Promise jobs scheduled by the script (microtask checkpoint).
        event_loop::drain_microtasks(&mut runtime, warnings);
        if std::env::var_os("MEGI_TRACE_SCRIPTS").is_some() {
            eprintln!(
                "trace: {:>8} B {:>8} ms {} {}",
                script.text.len(),
                trace_started.elapsed().as_millis(),
                if script.is_module {
                    "module"
                } else {
                    "classic"
                },
                script.source_name
            );
        }
    }

    let eval_time = scripting_started.elapsed();
    // WHATWG HTML §4.12.1: scripts the page inserted while parsing or during a microtask
    // checkpoint were queued by the realm; run them before the lifecycle events so their
    // own listeners see `DOMContentLoaded`.
    let dynamic_started = std::time::Instant::now();
    dynamic::run_pending_scripts(
        &mut runtime,
        document_url,
        host,
        limits,
        scripting_started,
        &mut remaining_loops,
        &mut execution,
        warnings,
    );
    let dynamic_time = dynamic_started.elapsed();
    let lifecycle_started = std::time::Instant::now();
    lifecycle::run_lifecycle_events(
        &mut runtime,
        &limits,
        host,
        module_tasks,
        module_virtual_ms,
        &mut execution,
        &location_actions,
        &history_actions,
        warnings,
    );
    // Timers and lifecycle listeners can insert more scripts (a deferred bundle, a
    // consent manager); drain them once the event loop has delivered its tasks.
    //
    // The lifecycle capture above took the document out of the realm, so the realm
    // currently holds an empty placeholder: a script drained from here would see
    // `document.body`/`document.head` as null (and every handle it kept from the
    // first pass as stale). Install the document for the drain and take it back
    // afterwards, which also collects whatever the late scripts mutated.
    let lifecycle_time = lifecycle_started.elapsed();
    let late_started = std::time::Instant::now();
    runtime.install_document(std::mem::take(&mut execution.document));
    dynamic::run_pending_scripts(
        &mut runtime,
        document_url,
        host,
        limits,
        scripting_started,
        &mut remaining_loops,
        &mut execution,
        warnings,
    );
    let late_dynamic_time = late_started.elapsed();
    let teardown_started = std::time::Instant::now();
    runtime.collect_garbage();
    if trace_phases {
        eprintln!(
            "scripting: setup={setup_time:?} eval={eval_time:?} dynamic={dynamic_time:?} \
             lifecycle={lifecycle_time:?} late_dynamic={late_dynamic_time:?} \
             teardown={:?}",
            teardown_started.elapsed()
        );
    }
    if trace_phases {
        let usage = runtime.host_usage();
        eprintln!(
            "phase: realm nodes={} document_nodes={} listeners={} observers={} records={} scripts={} console={}",
            usage.nodes,
            usage.document_nodes,
            usage.listeners,
            usage.observers,
            usage.observer_records,
            usage.pending_scripts,
            usage.console
        );
    }
    execution.scripts_parsed = usize::try_from(runtime.script_parses()).unwrap_or(usize::MAX);
    execution.scripts_reused = usize::try_from(runtime.script_cache_hits()).unwrap_or(usize::MAX);
    execution.document = runtime.take_document();
    execution
}

/// No-op execution used when the crate is built without the `js` feature.
#[cfg(not(feature = "js"))]
pub fn execute_scripts(
    document: Document,
    _document_url: &Url,
    scripts: Vec<LoadedScript>,
    _limits: ScriptingLimits,
    _host: &ScriptingHostContext,
    warnings: &mut Vec<String>,
) -> ScriptExecution {
    if !scripts.is_empty() {
        warnings.push(format!(
            "skipping {} script(s): the engine was built without the `js` feature",
            scripts.len()
        ));
    }
    ScriptExecution {
        document,
        executed: 0,
        scripts_parsed: 0,
        scripts_reused: 0,
        failed: 0,
        console: Vec::new(),
        tasks_ran: 0,
        limited: false,
        loop_iterations: 0,
        virtual_time_ms: 0,
        timers_pending: 0,
        location_actions: Vec::new(),
        history_actions: Vec::new(),
        notifications: Vec::new(),
        print_requested: false,
        events_dispatched: 0,
        event_loop: std::time::Duration::ZERO,
    }
}
