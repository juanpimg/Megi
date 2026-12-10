//! ES module entry points on [`JsRuntime`] (sync and top-level-await).

use crate::ModuleOutcome;
use crate::error::JsError;

use super::JsRuntime;
use super::modules;
use super::types::{Budget, ModuleAsyncBudget, ModuleAsyncOutcome};

impl JsRuntime {
    pub fn eval_module(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
    ) -> Result<ModuleOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        // Synchronous evaluator: cycles are rejected by design (snapshot
        // bindings), top-level await belongs to the async entry points.
        let (outcome, _) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            false,
            false,
            ModuleAsyncBudget::default(),
        )?;
        Ok(outcome)
    }

    pub fn eval_module_async(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
    ) -> Result<ModuleOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        let (outcome, _) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            true,
            true,
            ModuleAsyncBudget::default(),
        )?;
        Ok(outcome)
    }

    pub fn eval_module_async_with_budget(
        &mut self,
        source: &str,
        source_name: &str,
        base_url: &str,
        budget: &Budget,
        timer_budget: ModuleAsyncBudget,
    ) -> Result<ModuleAsyncOutcome, JsError> {
        self.set_budget(*budget);
        self.inner.vm.budget.max_steps = self.budget.loop_iterations.saturating_mul(16);
        let (outcome, timer_tasks) = modules::eval_module_graph(
            &mut self.inner,
            source,
            source_name,
            base_url,
            self.import_map.as_ref(),
            self.module_resolver.as_ref(),
            self.module_loader.as_ref(),
            true,
            true,
            timer_budget,
        )?;
        Ok(ModuleAsyncOutcome {
            outcome,
            timer_tasks,
            virtual_time_ms: 0,
            limited: false,
        })
    }
}
