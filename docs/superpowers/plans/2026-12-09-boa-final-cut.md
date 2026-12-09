# Boa Final Cut Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove `boa_engine` from Megi completely, with the safe-Rust VM (`native-vm`) as the only JavaScript engine, without lowering the ADR-002 production bar (Test262 allowlist = 0, conformance harness PASS, all workspace tests and §6 gates green).

**Architecture:** The cut is already made on branch `roadmap/no-boa` (`d57d4bea`): `crates/js` defaults to `native-vm`, `boa_engine` is gone from `Cargo.toml`/`Cargo.lock`, and `render`/`webview`/`test_harness`/`bench` are rewired. That branch compiles (`cargo check --workspace --all-targets` = 0) and `cargo test -p megi-js` = 0 (122 tests), but it is **not publishable**: 162 Test262 failures and 12 failing workspace test binaries remain. The work below closes those gaps in the native VM and its host bridges, then deletes the dead Boa source tree and publishes.

**Tech Stack:** Rust 1.99, `crates/js/src/vm` (bytecode VM, heap, DOM host), `crates/js/src/native_vm_runtime` (drop-in `JsRuntime`), `megi-test-harness` Test262 reporter, `tools/test262_gate.py`, Cargo feature graph.

**Spec:** `docs/JAVASCRIPT-STRATEGY.md` (ADR-002, especially F3/F4 and the "no regression" rule), `docs/superpowers/specs/2026-11-24-megi-ambition-design.md` §2, `docs/superpowers/plans/2026-11-24-megi-ambition-master-plan.md`, `AGENTS.md`.

## Global Constraints

- Start from `roadmap/no-boa` at `d57d4bea`; keep `main` (`80907ee7`) untouched until Task 8.
- `#![forbid(unsafe_code)]` in every library crate; zero `unsafe` in our code.
- No `Rc<`, `Rc<RefCell<`, `Weak<` in new code; `VmHost: Send` stays.
- No dependency that parses HTML/CSS, does layout or painting (`AGENTS.md` §3.1); `js` must not depend on `net`.
- New `.rs` file ≤ 400 lines (hard cap 500); modifying a >500-line file requires an `ARCH-EXCEPTION(#issue)` comment and a reduction plan.
- TDD: write the observable failing test, run it to confirm the expected failure, implement the smallest fix, refactor only in green (`AGENTS.md` §5).
- `tests/test262/allowlist.toml` stays empty; `tools/test262_gate.py` is monotonic and must end with `allowlist = 0`.
- Do not hand-edit generated artifacts (`PROGRESS.md`, `docs/status/*`, `docs/audit/FINDINGS.md`, `docs/work-packages/BOARD.md`). `docs/architecture-baseline.json` may only be refreshed when line numbers shift, never to hide a new forbidden pattern.
- Load `rust-skills` before touching Rust; run `deslop-please --allow .deslop-please.allow` before declaring green.
- Commits atomic, Conventional Commits in English, DCO (`git commit -s`).
- No claim of "green" without pasted command output and exit codes (`AGENTS.md` §6).

## Review Focus

These are the input classes most likely to break a person using this software; each is pinned by a test in the owning task:

1. **BigInt/Symbol operands in `+` and `typeof`** — reasonable expectation: `TypeError`, never `[object Object]` or a parser error. Pinned by Task 2 (`--test262-filter addition`, `typeof`, `symbol`, `bigint`).
2. **Module specifiers with `\u` escapes** — must be a SyntaxError in the parse phase, not "module not found". Pinned by Task 3 (`--test262-filter export`).
3. **Relative `fetch()` URLs** — must resolve against the document base before the provider sees them; a regression here hangs the embedder's HTTP server. Pinned by Task 5 (`document_cookie_tests`).
4. **Virtual-clock timer jumps** — a distant timer must land at its exact due time with no empty spins. Pinned by Task 4 (`distant_timer_jumps_directly_without_empty_spins`).
5. **WebSocket/console caps and byte bounds** — the cap must reject before the provider is called, and console entries must never contain terminal control bytes. Pinned by Task 5/6 (`websocket_provider_installed_when_workers_disabled`, `console_warnings_have_no_terminal_control_bytes`).

---

## Task 1: Freeze the baseline and the worktree

**Files:**
- Modify: none (verification only)
- Test: `docs/superpowers/plans/2026-12-09-boa-final-cut.md` (this file is the checklist)

**Interfaces:**
- Consumes: `roadmap/no-boa` @ `d57d4bea`; `main` @ `80907ee7`.
- Produces: a recorded matrix of "pre-existing" failures that must not be confused with cut regressions.

- [ ] **Step 1: Confirm the starting point**

Run: `git -C /home/jp/.cache/megi-worktrees/no-boa status --short && git -C /home/jp/.cache/megi-worktrees/no-boa log --oneline -2`
Expected: clean tree, `d57d4bea` on top of `80907ee7`.

- [ ] **Step 2: Record the current failure matrix**

Run (from the worktree): `cargo test --workspace --no-fail-fast > /tmp/opencode/cut-baseline-tests.log 2>&1; echo $?`
Run: `cargo run -p megi-test-harness -- --test262 --test262-full > /tmp/opencode/cut-baseline-test262.log 2>&1; echo $?`
Expected: 12 failing test binaries; 162 Test262 failures. Save both logs outside the repo.

- [ ] **Step 3: Separate pre-existing failures**

Run on `main` (Boa): `cargo test -q -p megi-image --test decode`, `cargo test -q -p megi-render --lib`
Record: `megi-image --test decode` has 1 pre-existing failure and `megi-render --lib` has 2 pre-existing failures on `main`. These three are out of scope; every other failure in Step 2 is a cut regression to close.

- [ ] **Step 4: Commit (only if files changed)**

No code changes; no commit. Continue on the same branch.

## Task 2: ES expression parity — BigInt, Symbol, `+` coercion, `typeof`

**Files:**
- Modify: `crates/js/src/vm/parser.rs`, `crates/js/src/vm/parser_es6.rs`, `crates/js/src/vm/exec_ops.rs`, `crates/js/src/vm/exec_builtins.rs`
- Test: `cargo run -p megi-test-harness -- --test262 --test262-filter <filter>`

**Interfaces:**
- Consumes: `megi_js::vm::Value`, `Vm::eval` (native VM).
- Produces: correct `TypeError` for BigInt/Symbol coercion and correct `typeof` strings; no parser acceptance of invalid BigInt literal syntax.

- [ ] **Step 1: Write the failing tests**

No new Rust test file: the pinned Test262 cases are the tests. Add a comment in `crates/js/src/vm/exec_ops.rs` listing the four filters (`addition`, `typeof`, `symbol`, `bigint`) and the expected error class.

- [ ] **Step 2: Confirm the failures**

Run: `for f in addition typeof symbol bigint; do cargo run -q -p megi-test-harness -- --test262 --test262-filter "$f" | grep -c FAIL; done`
Expected: non-zero counts (162 total in the unfiltered run).

- [ ] **Step 3: Implement the coercion/error rules**

In `exec_ops.rs` implement ECMA-262 §12.8.3 `ToPrimitive` ordering: Symbol/BigInt operands of `+` throw `TypeError` before string conversion; `typeof` of Symbol returns `"symbol"`, of BigInt `"bigint"`, of callable objects `"function"`. In `parser_es6.rs` reject the invalid BigInt literal forms reported by `S11.6.1_A1`, `bigint-arithmetic`, `bigint-toprimitive`, `bigint-wrapped-values`, `coerce-bigint-to-string`.

- [ ] **Step 4: Verify green**

Run: `cargo run -q -p megi-test-harness -- --test262 --test262-filter addition | grep -c FAIL` → expected `0`; repeat for `typeof`, `symbol`, `bigint`.

- [ ] **Step 5: Commit**

`git add crates/js/src/vm/parser.rs crates/js/src/vm/parser_es6.rs crates/js/src/vm/exec_ops.rs crates/js/src/vm/exec_builtins.rs && git commit -s -m "fix(js-vm): ES BigInt/Symbol coercion and typeof parity"`

## Task 3: Module specifier escapes

**Files:**
- Modify: `crates/js/src/native_vm_runtime/modules.rs`, `crates/js/src/vm/compiler_es6.rs`
- Test: `cargo run -p megi-test-harness -- --test262 --test262-filter export`

**Interfaces:**
- Consumes: `ModuleResolver`/`ModuleLoader` from `crate::providers`.
- Produces: invalid escaped export specifiers fail in the parse phase with `SyntaxError`, before resolution.

- [ ] **Step 1: Write the failing test**

Run: `cargo run -q -p megi-test-harness -- --test262 --test262-filter export`
Expected FAIL for `language/export/escaped-as-export-specifier.js`, `escaped-default.js`, `escaped-from.js` with "module not found" instead of SyntaxError.

- [ ] **Step 2: Implement parse-phase validation**

In `compiler_es6.rs`, reject `\u` escapes in export specifier identifiers during parsing; return the same error class as an invalid identifier. Do not change `ModuleResolver` semantics.

- [ ] **Step 3: Verify green**

Run the Step 1 command → expected `0` FAIL lines for the three cases.

- [ ] **Step 4: Commit**

`git commit -s -m "fix(js-vm): reject escaped export specifiers in parse phase"`

## Task 4: Event loop and virtual-clock timers

**Files:**
- Modify: `crates/js/src/native_vm_runtime/mod.rs` (`advance`, `run_until_with_budget`, timer queue), `crates/render/src/scripts/event_loop.rs`
- Test: `cargo test -p megi-render --lib scripts::event_loop::tests`

**Interfaces:**
- Consumes: `JsRuntime::advance(Duration)`, `run_until_with_budget(deadline_ms, max_timers)`, `take_document`.
- Produces: distant timers fire at their exact due timestamp; self-rearming zero-delay intervals hit the wall-clock guard; frame messages consume the task budget.

- [ ] **Step 1: Write the failing tests**

Use the existing tests in `crates/render/src/scripts/event_loop.rs`:
`distant_timer_jumps_directly_without_empty_spins`, `frame_messages_consume_the_task_budget`, `wall_clock_guard_stops_runaway_interval_before_task_budget`, `budgets::virtual_time_budget_cuts_a_slow_timer_loop`, `budgets::timer_task_budget_caps_a_single_batch`, `budgets::top_level_await_respects_the_timer_budget`.

- [ ] **Step 2: Confirm the failures**

Run: `cargo test -p megi-render --lib scripts::event_loop::tests -- --nocapture`
Expected: `distant_timer_jumps_directly_without_empty_spins` fails with `left: 1000000, right: 1005000` (the cut baseline).

- [ ] **Step 3: Implement deadline jumping**

In `native_vm_runtime::JsRuntime::run_until_with_budget`, advance the virtual clock directly to the earliest due timer instead of stepping by fixed increments; keep the wall-clock guard and the `max_timers` cap. Preserve `std::time::Duration` arithmetic with `saturating_add`.

- [ ] **Step 4: Verify green**

Run the Step 2 command → all six tests pass.

- [ ] **Step 5: Commit**

`git commit -s -m "fix(js-vm): jump virtual clock to the next timer deadline"`

## Task 5: Network parity — fetch, XHR, WebSocket, CORS, PAC

**Files:**
- Modify: `crates/js/src/vm/dom_net_canvas.rs` (`resolve_fetch_url`, `handle_fetch`, XHR/WebSocket host calls), `crates/render/src/scripts/network.rs`, `crates/net/src/pac.rs`
- Test: `cargo test -p megi-render --lib scripts::network`, `cargo test -p megi-net`, `cargo test -p megi-render --test document_cookie_tests`

**Interfaces:**
- Consumes: `FetchProvider`, `WebSocketProvider` (owned closures, `Send + Sync`), `megi_js::host::FetchRequest`.
- Produces: relative URLs resolved against the document base; caps enforced before provider invocation; CORS preflight errors mapped to promise rejection; PAC scripts evaluate with the native VM parser.

- [ ] **Step 1: Write the failing tests**

Use existing tests: `websocket_provider_installed_when_workers_disabled`, `websocket_cap_from_scripting_limits_is_enforced_before_the_provider`, `https_document_blocks_insecure_ws_before_dialing`, `websocket_url_with_surrounding_whitespace_is_rejected`, `loader_failures_reject_instead_of_resolving_404`, `non_simple_cross_origin_fetch_preflights_before_the_real_request`, `xhr_non_simple_cross_origin_request_preflights_too`, `pac::tests::evaluates_find_proxy_for_url_with_standard_helpers`, `document_cookie_shares_jar_with_http_and_hides_http_only`.

- [ ] **Step 2: Confirm the failures**

Run: `cargo test -p megi-render --lib scripts::network -- --nocapture`, `cargo test -p megi-net --lib`, `cargo test -p megi-render --test document_cookie_tests`
Expected: caps report `0` provider calls where `1` is expected; PAC fails with `SyntaxError: unexpected token Slash`; the cookie test passes (already fixed on this branch — keep it green).

- [ ] **Step 3: Implement the bridges**

`resolve_fetch_url` already handles absolute paths; extend it for `../`, `./` and query-only references using the document URL string (no `net` dependency in `js`). In `render/src/scripts/network.rs`, resolve `request.url` before CORS/loader checks. In `vm/dom_net_canvas.rs`, map provider `Err` to a rejected promise/`error` event rather than `undefined`. In `net/src/pac.rs`, preprocess the PAC helper regex literal that the native parser rejects before handing the script to the VM.

- [ ] **Step 4: Verify green**

Run the three Step 2 commands → all exit `0`.

- [ ] **Step 5: Commit**

`git commit -s -m "fix(js-vm): fetch/XHR/WebSocket/CORS and PAC parity"`

## Task 6: DOM/CSSOM, animations and WebDriver realm parity

**Files:**
- Modify: `crates/js/src/vm/dom_web_apis.rs`, `crates/js/src/native_vm_runtime/mod.rs`, `crates/render/src/devtools.rs`, `crates/browser/src/webdriver.rs`
- Test: `cargo test -p megi-render --test animations`, `cargo test -p megi-render --test browser_api_tests`, `cargo test -p megi-browser --test webdriver_classic_commands`, `cargo test -p megi-browser --test webdriver_bidi`, `cargo test -p megi-browser --test webdriver_dom_events`

**Interfaces:**
- Consumes: `DocumentRealm` (now `#[derive(Default)]`, methods `bind_document_with_url`, `is_bound`, `sync_document`, `eval`, `run_until`, `dispatch_event`), `ComputedStyleProvider`.
- Produces: computed style values are exposed (not `undefined`); `transitionrun`/`transitionstart`/`transitionend` fire in spec order; persistent realm globals survive WebDriver `execute` calls.

- [ ] **Step 1: Write the failing tests**

Use existing tests: `computed_style_exposes_the_flex_container_properties`, `console_errors_are_warnings_and_counted`, `script_driven_css_transitions_interpolate_and_fire_events`, `two_frame_host_transition_and_animation_events_end_to_end`, and the three WebDriver test binaries from Task 1's failure matrix.

- [ ] **Step 2: Confirm the failures**

Run the four Step-header commands.
Expected: `computed_style_exposes_the_flex_container_properties` returns `undefined`; animations return only `end:` events; WebDriver suites fail.

- [ ] **Step 3: Implement the DOM host bridges**

In `dom_web_apis.rs` expose computed-style getters through the shared `ComputedStyleProvider`; in `native_vm_runtime/mod.rs` dispatch animation lifecycle events in order (`run` → `start` → each `iteration` → `end`); in `devtools.rs`, make `sync_document` preserve realm globals while replacing only the document arena.

- [ ] **Step 4: Verify green**

Run the four Step-header commands → all exit `0`, except the three pre-existing failures recorded in Task 1 Step 3.

- [ ] **Step 5: Commit**

`git commit -s -m "fix(js-vm): computed style, animation events and WebDriver realm"`

## Task 7: Gate hygiene — clippy, fmt, architecture ledger, docs

**Files:**
- Modify: `docs/JAVASCRIPT-STRATEGY.md`, `docs/ARCHITECTURE.md`, `docs/architecture-baseline.json`, `docs/audit/coverage.tsv`, `deny.toml`, Cargo manifests touched by the cut.
- Test: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `python3 tools/check_arch.py`, `python3 tools/audit_coverage.py --check --strict`, `python3 tools/check_docs_links.py`

**Interfaces:**
- Consumes: the green suite state from Tasks 2–6.
- Produces: a documented ADR-002 F4 completion and an architecture ledger with no *new* forbidden pattern or oversized file.

- [ ] **Step 1: Write/refresh the documentation first**

Update `docs/JAVASCRIPT-STRATEGY.md` ADR-002 status to "F4 complete: Boa removed, native-vm default", including the final Test262/harness numbers and the A/B result. Delete the Boa row from `docs/ARCHITECTURE.md` §3.1 and `deny.toml`. Regenerate `docs/architecture-baseline.json` line numbers only for shifted legacy patterns; never for new ones. Run `python3 tools/audit_coverage.py --generate` and mark rows covered only after reading them.

- [ ] **Step 2: Confirm the gates fail before the fix**

Run the five Step-header commands.
Expected: `clippy` reports the last warnings from the cut (Task 6 code); `check_arch` reports only the 7 pre-existing oversized-file violations; docs links fail until the Boa references are removed.

- [ ] **Step 3: Fix warnings and ledger**

Apply `cargo fmt --all`; fix each clippy finding from its principle (deep modules, narrow interfaces), not with `#[allow]`. Keep `check_arch` at ≤7 pre-existing violations and record them as legacy in the report.

- [ ] **Step 4: Verify all gates**

Run the five Step-header commands → `fmt=0`, `clippy=0`, `check_arch` exit `1` only for the 7 recorded legacy oversized files, `audit_coverage --check --strict=0`, `check_docs_links=0`.

- [ ] **Step 5: Commit**

`git commit -s -m "docs(js): record ADR-002 F4 completion and clean the cut gates"`

## Task 8: Delete the dead Boa tree and publish

**Files:**
- Delete: all remaining `#[cfg(feature = "js")]`-gated Boa modules under `crates/js/src` (the 61 files carrying `boa_engine` references before the cut), plus the no-op `js`/`engine-native` compatibility features from `crates/js/Cargo.toml` and `crates/render/Cargo.toml`.
- Modify: `Cargo.toml`, `crates/js/Cargo.toml`, `crates/render/Cargo.toml`, `crates/webview/Cargo.toml`, `crates/test_harness/Cargo.toml`, `crates/bench/Cargo.toml`, `crates/browser/Cargo.toml`.
- Test: `AGENTS.md` §6 full gate.

**Interfaces:**
- Consumes: Task 7 green state.
- Produces: a workspace where `grep -r boa_engine --include=*.rs --include=Cargo.toml .` returns nothing, and `cargo tree -e normal --workspace` contains no Boa crate.

- [ ] **Step 1: Write the deletion test (negative check)**

Run: `grep -r boa_engine --include='*.rs' --include='Cargo.toml' crates/ Cargo.toml | wc -l`
Expected before deletion: `0` from manifests but `>0` from dead source; after deletion: `0` everywhere.

- [ ] **Step 2: Delete the dead modules and no-op features**

Remove each file only after confirming it is behind a disabled cfg and has no non-Boa callers (`grep -rn <module_path> crates/js/src`). Rename the remaining `js` feature in `render` to `native-vm` across manifests and cfgs in one atomic change.

- [ ] **Step 3: Run the full §6 gate**

Run: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo check --workspace --all-targets`, `cargo check --workspace --no-default-features`, `cargo test --workspace`, `cargo test -p megi-js --no-default-features`, `cargo run --release -p megi-test-harness -- --summary`, `python3 tools/check_arch.py`, `python3 tools/check_docs_links.py`, `python3 tools/update_progress.py --check`, `python3 tools/update_coverage.py --check`, `python3 tools/audit_coverage.py --check --strict`, `python3 tools/check_conformance_freshness.py`, `python3 tools/check_no_compile_gates.py`, `deslop-please --allow .deslop-please.allow`.
Expected: every command exit `0` except the documented pre-existing `check_arch` legacy violations; no new warnings; harness says PASS with empty allowlist.

- [ ] **Step 4: A/B and freshness**

Run the recorded A/B from `docs/PERF-INVESTIGATION-2026-12-09.md` against the pre-cut baseline; refresh `[gate].verified_commit` through the official updater (never by hand) and re-run `tools/check_conformance_freshness.py`.

- [ ] **Step 5: Commit, rebase, push**

`git commit -s -m "feat(js): remove Boa engine and finish ADR-002 F4"`; then `git fetch origin && git rebase origin/main && git push origin HEAD:main`; finally `git -C /home/jp/Escritorio/Proyectos/Megi fetch origin && git -C /home/jp/Escritorio/Proyectos/Megi pull --ff-only origin main`.
Expected: local `main`, worktree and `origin/main` at the same hash; push output shows `main -> main`.

---

## Completion Definition

The migration is finished only when **all** of these are true and pasted as evidence:

1. `grep -r boa_engine` → 0 hits in `Cargo.toml` and `crates/**/*.rs`; `Cargo.lock` has 0 `boa_engine` entries.
2. `cargo check --workspace --all-targets` → exit 0; `cargo test --workspace` → exit 0 (excluding the three failures recorded as pre-existing in Task 1 Step 3, which must be fixed in separate issues if they still fail).
3. `cargo run --release -p megi-test-harness -- --summary` → PASS with `tests/test262/allowlist.toml` empty and `tools/test262_gate.py` exit 0.
4. ADR-002 in `docs/JAVASCRIPT-STRATEGY.md` records F4 complete with the measured numbers; `docs/ARCHITECTURE.md`, `deny.toml` and the coverage ledger contain no Boa references.
5. `origin/main`, local `main` and the worktree are at the pushed commit hash.

Until all five hold, the correct status to report is "Boa removed from the dependency graph, parity work in progress on `roadmap/no-boa`" — never "migration complete".

---

## Progreso registrado (rama `roadmap/no-boa`, hasta 2026-12-10)

Estado: el corte sin Boa está implementado y publicado en `origin/roadmap/no-boa`,
pero **no mergeado** a `main`. `origin/main` sigue en `5b8e5dc6` con
`boa_engine`. Gate §6 sobre la rama: `workspace=101`, `harness=1`, `arch=1`
(`fmt=0`, `clippy=0`). Test262: **98 fallos**, allowlist ≠ 0.

Commits verificados sobre la rama (cada uno con `cargo test -p megi-js` y clippy
en verde; recuentos de Test262 medidos con `--test262 --test262-full`):

- `d23ee04` Math namespace (typeof 4/16 → 5/16).
- `0d1f411` object literal methods + `defineProperties` (5/16 → 6/16).
- `6de8cda` built-in constructors callable/constructible (6/16 → 8/16).
- `7cf0bb7` typed error objects (strict-equals 2/30 → 22/30).
- `932cb1d` parse module source before resolving URL (export 0/3 → 3/3).
- `f4a1015` virtual-clock timers, `setInterval`, `postMessage` (event-loop 4/4).
- `7c15797` fetch/XHR/WebSocket/CORS parity (network 2/4 → 4/4).
- `bd238c0` + `9edee14` CSSOM, WebDriver timers/events/navigation (webdriver_* verdes).
- `d7483e2` error descriptions; `feb6214` array spread; `cc673cd`
  `arguments` (array 0/52 → 5/52); `e143fff` object spread (→ 7/52);
  `46b03d0` elisions (→ 8/52).
- `11452cf` + `f5b66ba` optional-chain template/tag rules (→ 16/38).
- `3fcfe1e` `ToPrimitive` con TypeError tipado (122 → 120).
- `dfee936` `Symbol.toPrimitive` (120 → 119).
- `aa1d045` `Array.prototype` identity (119 → 111, array → 16/52).
- `62eee29` `Symbol.iterator` en spread (111 → 105).
- `1c91fc3` constantes de `Number` (105 → 99).
- `ff09576` `in` sin paréntesis en cabeceras de `for` (99 → 98).

Bloqueos conocidos para la Tarea 2/8: los 98 fallos restantes exigen semántica
ES no implementada en el VM (`async`/`await` con promesas reales, `super`/
`new.target`, `for-of` con optional chains, `ReferenceError` en operandos y
coerción avanzada). Se probaron y revirtieron prototipos parciales de
`ToPrimitive`, operandos estrictos, `async` y `for-of` porque no reducían el
total o lo empeoraban. No se ha rebajado la barra ni modificado `allowlist`.
