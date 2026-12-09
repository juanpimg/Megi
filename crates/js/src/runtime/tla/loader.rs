use super::*;
/// Boa 0.22's module parser reports `abrupt end` when a module ends with an
/// `export{...}` / `import{...}` list without a trailing semicolon — a valid ASI
/// form used by minified bundles (e.g. Stencil on european-union.europa.eu).
/// Appending an empty statement `;` is harmless for every other module (#1919).
pub(crate) fn ensure_trailing_semicolon(source: &str) -> String {
    if source.trim_end().ends_with(';') {
        return source.to_owned();
    }
    let mut owned = String::with_capacity(source.len() + 2);
    owned.push_str(source);
    if !source.ends_with(['\n', '\r']) {
        owned.push('\n');
    }
    owned.push(';');
    owned
}

/// Preprocesses a module source: Boa 0.22 leading-comma normalization (#2246) on top of
/// the trailing-semicolon guard.
fn module_source(source: &str) -> String {
    crate::source_preprocess::normalize_script(&ensure_trailing_semicolon(source)).into_owned()
}

// ---------------------------------------------------------------------------
// Native Boa modules for real top-level await + live bindings (round 32)
// ---------------------------------------------------------------------------

pub(crate) struct MegiModuleLoader {
    pub(crate) base_url: String,
    /// Resolved URL → Module record.
    ///
    /// ECMA-262 §16.2.1.6: the module map is keyed by the *resolved* URL, not by
    /// (referrer, specifier). Two importers of the same file must receive the same Module
    /// record, otherwise the file is evaluated once per importer and its module-level
    /// singletons (React's `ReactSharedInternals`, webpack chunk caches) split in two.
    pub(crate) cache: RefCell<HashMap<String, Module>>,
    pub(crate) max_cache_entries: usize,
}

impl ModuleLoader for MegiModuleLoader {
    async fn load_imported_module(
        // ARCH-EXCEPTION(#1853): Boa 0.22 ModuleLoader requires Rc<Self> for the loader; plan de reducción en #1853.
        self: Rc<Self>,
        referrer: Referrer,
        request: boa_engine::module::ModuleRequest,
        context: &RefCell<&mut Context>,
    ) -> JsResult<Module> {
        let specifier = request.specifier().to_std_string_escaped();
        // The referrer path is only usable as a URL base when it *is* one. Scripts
        // evaluated from source text carry a display name (`inline-script-1`,
        // `eval`, ...) which Boa reports as the path; resolving a relative
        // specifier against it produced `module not found: ./piece.js (base
        // inline-script-1)` instead of using the document URL.
        let base = referrer
            .path()
            .map(|path| path.to_string_lossy().to_string())
            .filter(|path| path.contains("://"))
            .unwrap_or_else(|| self.base_url.clone());
        // Resolve the host from the context Boa hands us. There is no separate
        // loader-side host slot (and no thread-local): every realm resolves its
        // own provider/import-map state from the Context it is loading into.
        // Clone the providers out before invoking them: a resolver or loader may
        // re-enter JavaScript and must not observe a live host borrow.
        let (resolver, loader, import_map_result) = {
            let ctx_ref = context.borrow();
            let host =
                crate::host::host_ref(&ctx_ref).map_err(|error| js_error(error.to_string()))?;
            (
                host.module_resolver.clone(),
                host.module_loader.clone(),
                // Consult the import map first (like resolve_module does).
                host.import_map
                    .as_ref()
                    .and_then(|map| map.resolve_with_base(&specifier, Some(&base))),
            )
        };
        let url = if let Some(result) = import_map_result {
            let mut target = match result {
                Some(target) => target,
                None => {
                    return Err(js_error(format!(
                        "import map blocked: {specifier} (base {base})"
                    )));
                }
            };
            if !target.contains("://")
                && !target.starts_with("data:")
                && let Some(resolver) = &resolver
                && let Some(abs) =
                    resolver(&target, &base).map_err(|error| js_error(error.to_string()))?
            {
                target = abs;
            }
            target
        } else {
            let resolved = if let Some(resolver) = &resolver {
                resolver(&specifier, &base).map_err(|error| js_error(error.to_string()))?
            } else {
                None
            };
            resolved
                .ok_or_else(|| js_error(format!("module not found: {specifier} (base {base})")))?
        };
        if let Some(module) = self.cache.borrow().get(&url).cloned() {
            return Ok(module);
        }
        let source = if let Some(loader) = &loader {
            loader(&url).map_err(|error| js_error(error.to_string()))?
        } else {
            return Err(js_error(format!("module not found: {url}")));
        };
        let module = Module::parse(
            Source::from_bytes(&module_source(&source)).with_path(Path::new(&url)),
            None,
            &mut context.borrow_mut(),
        )?;
        {
            let mut cache = self.cache.borrow_mut();
            // Never clear: dropping records would split module identity for URLs that were
            // already handed to Boa. Past the cap new URLs simply evaluate uncached.
            if cache.len() < self.max_cache_entries {
                cache.insert(url, module.clone());
            }
        }
        Ok(module)
    }

    fn init_import_meta(
        // ARCH-EXCEPTION(#1853): Boa 0.22 ModuleLoader requires Rc<Self> for the loader; plan de reducción en #1853.
        self: Rc<Self>,
        import_meta: &JsObject,
        module: &Module,
        context: &mut Context,
    ) {
        if let Some(path) = module.path() {
            let _ = import_meta.set(
                js_string!("url"),
                JsValue::from(js_string!(path.to_string_lossy().to_string())),
                false,
                context,
            );
        }
    }
}

impl JsRuntime {
    /// Evaluates an ES module with the **native Boa module system**, giving real
    /// top-level `await` (continuations driven by host microtasks/timers) and real
    /// **live bindings** (imports observe later `let`/`var` mutations; `const` stays
    /// immutable). Dependency order follows the module graph; errors reject with typed
    /// errors. Import maps are not consulted here (use [`Self::eval_module`] for the
    /// preprocessed subset).
    pub fn eval_module_async(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
    ) -> Result<ModuleOutcome, JsError> {
        self.eval_module_async_with_budget(
            source,
            source_name,
            base_url,
            budget,
            ModuleAsyncBudget::default(),
        )
        .map(|evaluated| evaluated.outcome)
    }

    /// [`Self::eval_module_async`] with an explicit timer/time budget.
    ///
    /// The deterministic loop that drives top-level `await` pumps timers; the render event
    /// loop passes its remaining `max_tasks`/virtual-time budget here so module evaluation
    /// cannot overshoot the page budget.
    pub fn eval_module_async_with_budget(
        &mut self,
        source: &str,
        _source_name: &str,
        base_url: &str,
        budget: &Budget,
        timer_budget: ModuleAsyncBudget,
    ) -> Result<ModuleAsyncOutcome, JsError> {
        // Modules live in the Boa realm: the native engine has no module loader.
        if let Some(state) = &self.native_state {
            state.lock().expect("native state lock").force_boa = true;
        }
        apply_budget(&mut self.context, budget);
        let module = Module::parse(
            Source::from_bytes(&module_source(source)).with_path(Path::new(base_url)),
            None,
            &mut self.context,
        )
        .map_err(module_error)?;
        let promise = module.load_link_evaluate(&mut self.context);
        let mut timer_tasks = 0usize;
        let mut virtual_time_ms = 0u64;
        let mut limited = false;
        for _ in 0..10_000 {
            if self.context.run_jobs().is_err() {
                break;
            }
            if !matches!(promise.state(), PromiseState::Pending) {
                break;
            }
            if timer_tasks >= timer_budget.timer_tasks
                || virtual_time_ms >= timer_budget.virtual_time_ms
            {
                limited = true;
                break;
            }
            let pump = (timer_budget.timer_tasks - timer_tasks).min(64);
            if let Ok((_, pumped)) = crate::events::advance_clock_pumping(
                &mut self.context,
                std::time::Duration::from_millis(1),
                pump,
            ) {
                timer_tasks += pumped;
            }
            virtual_time_ms += 1;
            let now = crate::events::now_ms();
            let remaining = timer_budget.timer_tasks - timer_tasks;
            if let Ok(pumped) =
                crate::events::run_due_timers(&mut self.context, now, remaining.min(64))
            {
                timer_tasks += pumped;
            }
        }
        match promise.state() {
            PromiseState::Fulfilled(_) => {}
            PromiseState::Rejected(error) => {
                return Err(JsError::Runtime(
                    error.to_string(&mut self.context).map_or_else(
                        |_| "module evaluation rejected".to_string(),
                        |value| value.to_std_string_escaped(),
                    ),
                ));
            }
            PromiseState::Pending => {
                return Err(JsError::Runtime(
                    "top-level await did not settle within the deterministic budget".to_string(),
                ));
            }
        }
        let namespace = module.namespace(&mut self.context);
        let mut values = Vec::new();
        for key in namespace
            .own_property_keys(&mut self.context)
            .map_err(module_error)?
        {
            let key_text = key.to_string();
            if let Ok(value) = namespace.get(js_string!(key_text.clone()), &mut self.context) {
                let text = value
                    .to_string(&mut self.context)
                    .map(|text| text.to_std_string_escaped())
                    .unwrap_or_else(|_| "<unprintable>".to_string());
                values.push((key_text, text));
            }
        }
        values.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(ModuleAsyncOutcome {
            outcome: ModuleOutcome {
                url: base_url.to_string(),
                exports: values,
            },
            timer_tasks,
            virtual_time_ms,
            limited,
        })
    }
}
