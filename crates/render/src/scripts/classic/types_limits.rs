//! `ScriptingLimits` constructors and defaults (split from `types`
//! for the per-file size cap).

use super::*;

impl ScriptingLimits {
    /// Budgets for real-world sites (#1881): 10x the conservative defaults, bounded by hard caps.
    pub fn for_real_sites() -> Self {
        Self {
            max_fetch_calls: 256,
            max_fetch_bytes: 128 * 1024 * 1024,
            max_script_bytes: REAL_SITE_MAX_SCRIPT_BYTES,
            total_loop_iterations: REAL_SITE_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: REAL_SITE_MAX_TASKS,
            max_virtual_time_ms: REAL_SITE_MAX_VIRTUAL_TIME_MS,
            websocket_settle_ms: REAL_SITE_WEBSOCKET_SETTLE_MS,
            max_event_loop_wall_ms: 4_000,
            max_scripting_wall_ms: 10_000,
            budget: ScriptBudget {
                loop_iterations: 100_000,
                recursion_limit: 1024,
                stack_size_limit: 20_480,
            },
            ..Self::default()
        }
    }

    /// Extended budgets for 60 fps media/WebGPU workloads (YouTube MSE 30s+ playback, M10).
    pub fn for_performance() -> Self {
        Self {
            max_fetch_calls: 512,
            max_fetch_bytes: 256 * 1024 * 1024,
            max_total_bytes: 64 * 1024 * 1024,
            total_loop_iterations: HARD_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: 100_000,
            max_virtual_time_ms: 35_000,
            max_event_loop_wall_ms: 15_000,
            max_scripting_wall_ms: 20_000,
            ..Self::for_real_sites()
        }
    }

    /// Clamps any caller-supplied limits to the hard anti-DoS ceilings (#1881).
    pub fn clamped(mut self) -> Self {
        self.total_loop_iterations = self
            .total_loop_iterations
            .min(HARD_MAX_TOTAL_LOOP_ITERATIONS);
        self.max_tasks = self.max_tasks.min(HARD_MAX_TASKS);
        self.max_virtual_time_ms = self.max_virtual_time_ms.min(HARD_MAX_VIRTUAL_TIME_MS);
        self.max_websockets = self.max_websockets.min(HARD_MAX_WEBSOCKETS);
        self.websocket_settle_ms = self.websocket_settle_ms.min(HARD_MAX_WEBSOCKET_SETTLE_MS);
        self.max_event_loop_wall_ms = self.max_event_loop_wall_ms.min(HARD_MAX_EVENT_LOOP_WALL_MS);
        self.max_scripting_wall_ms = self.max_scripting_wall_ms.min(HARD_MAX_SCRIPTING_WALL_MS);
        self
    }
}

impl Default for ScriptingLimits {
    fn default() -> Self {
        Self {
            max_scripts: DEFAULT_MAX_SCRIPTS,
            max_script_attempts: DEFAULT_MAX_SCRIPT_ATTEMPTS,
            max_module_fetches: DEFAULT_MAX_MODULE_FETCHES,
            max_fetch_calls: DEFAULT_MAX_FETCH_CALLS,
            max_fetch_bytes: DEFAULT_MAX_FETCH_BYTES,
            max_websockets: DEFAULT_MAX_WEBSOCKETS,
            max_script_bytes: DEFAULT_MAX_SCRIPT_BYTES,
            max_total_bytes: DEFAULT_MAX_TOTAL_SCRIPT_BYTES,
            budget: ScriptBudget::default(),
            total_loop_iterations: DEFAULT_MAX_TOTAL_LOOP_ITERATIONS,
            max_tasks: DEFAULT_MAX_TASKS,
            max_virtual_time_ms: DEFAULT_MAX_VIRTUAL_TIME_MS,
            websocket_settle_ms: 0,
            max_event_loop_wall_ms: 0,
            max_scripting_wall_ms: 0,
        }
    }
}
