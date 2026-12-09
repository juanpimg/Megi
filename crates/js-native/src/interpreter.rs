//! Owned, `Send + Sync` ECMAScript subset interpreter (ECMA-262 §14).

use std::collections::{HashMap, HashSet, VecDeque};

use crate::parser::{BinaryOp, Expr, Program, Stmt, UnaryOp, parse_program};
use crate::value::{FunctionSlot, ObjectSlot, Value};

/// Host callbacks injected by the embedder (DOM, timers, navigation).
///
/// IDs >= 100 are reserved for the host. The interface is object-safe, owned and
/// `Send + Sync`, so a runtime can cross threads without `Rc`/`RefCell`.
pub trait Host: Send + Sync {
    fn call(&self, id: u32, this: &Value, args: &[Value]) -> Option<Value>;

    /// Like [`Host::call`], but a host callback may throw a JS value.
    ///
    /// ECMA-262 §9.2.2 / §13.5: a thrown value unwinds to the nearest JS
    /// `catch`, so the embedder returns `Err(value)` instead of `None`.
    fn call_result(&self, id: u32, this: &Value, args: &[Value]) -> Result<Option<Value>, Value> {
        Ok(self.call(id, this, args))
    }

    fn take_callbacks(&self) -> Vec<(Value, Vec<Value>)> {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub loop_iterations: u64,
    pub max_steps: u64,
    pub recursion_limit: u32,
    pub max_heap_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            loop_iterations: 5_000_000,
            max_steps: 50_000_000,
            recursion_limit: 512,
            max_heap_bytes: 64 << 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum JsError {
    Syntax { message: String, offset: usize },
    Runtime(String),
    Thrown(Value),
    Budget(&'static str),
    Internal(String),
}

impl JsError {
    /// Prefixes a runtime error with the property that was called, keeping the
    /// original message as a suffix (`querySelectorAll: undefined is not a
    /// function`), so a failure names the missing method.
    pub(crate) fn at_property(self, property: &str) -> Self {
        match self {
            Self::Runtime(message) => Self::Runtime(format!("{property}: {message}")),
            other => other,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct EnvSlot {
    parent: Option<u32>,
    // Environments are tiny (usually 1-5 bindings). A Vec avoids hashing a
    // String on every hot-path identifier read.
    bindings: Vec<(String, Value)>,
}

enum Flow {
    Normal,
    Value(Value),
    Return(Value),
    Throw(Value),
    Break,
    Continue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromiseState {
    Pending,
    Fulfilled,
    Rejected,
}

#[derive(Clone)]
pub(super) struct Reaction {
    pub(super) on_fulfilled: Value,
    pub(super) on_rejected: Value,
    pub(super) promise: u32,
}

#[derive(Clone)]
pub(super) struct PromiseSlot {
    pub(super) state: PromiseState,
    pub(super) value: Value,
    pub(super) reactions: Vec<Reaction>,
}

#[derive(Clone)]
pub(super) struct Microtask {
    pub(super) callback: Value,
    pub(super) argument: Value,
    pub(super) promise: u32,
    pub(super) reject: bool,
}

/// No `Rc`, no `RefCell`, no lifetimes: the whole machine crosses threads.
pub struct Interpreter {
    objects: Vec<ObjectSlot>,
    functions: Vec<FunctionSlot>,
    envs: Vec<EnvSlot>,
    globals: u32,
    budget: Budget,
    steps: u64,
    heap_bytes: usize,
    /// Captured console entries as `(level, message)` pairs (CSSOM View §6).
    console: Vec<(String, String)>,
    current_this: Value,
    promises: Vec<PromiseSlot>,
    microtasks: VecDeque<Microtask>,
    modules: HashMap<String, String>,
    loading: HashSet<String>,
    host: Option<Box<dyn Host>>,
    /// ECMA-262 §20: native constructors (String, Array, ...) expose a real
    /// `prototype` object on which WebIDL preludes install methods.
    native_prototypes: HashMap<u32, u32>,
    /// Properties installed on native constructors by the WebIDL preludes
    /// (e.g. `Array.from = function ...`). Keyed by native id.
    native_properties: HashMap<u32, HashMap<String, Value>>,
    /// `Array.prototype` handle: array objects inherit the methods installed
    /// there (ECMA-262 §23.1.3), including the ones from the JS bootstrap.
    array_prototype: Option<u32>,
    /// Warnings emitted by host callbacks, drained by the embedder after eval.
    pub(crate) host_console: Vec<String>,
}

impl Interpreter {
    pub fn new(budget: Budget) -> Self {
        let mut machine = Self {
            objects: Vec::new(),
            functions: Vec::new(),
            envs: Vec::new(),
            globals: 0,
            budget,
            steps: 0,
            heap_bytes: 0,
            console: Vec::new(),
            current_this: Value::Undefined,
            promises: Vec::new(),
            microtasks: VecDeque::new(),
            modules: HashMap::new(),
            loading: HashSet::new(),
            host: None,
            native_prototypes: HashMap::new(),
            native_properties: HashMap::new(),
            array_prototype: None,
            host_console: Vec::new(),
        };
        machine.globals = machine.new_env(None);
        for name in ["undefined", "NaN", "Infinity"] {
            let value = match name {
                "NaN" => Value::Number(f64::NAN),
                "Infinity" => Value::Number(f64::INFINITY),
                _ => Value::Undefined,
            };
            machine.declare(machine.globals, name.into(), value);
        }
        // ECMA-262 §21.4.1.1: the clock behind `Date.now()`, provided by the
        // interpreter (the JS bootstrap has no host access).
        machine.declare(machine.globals, "__megi_now".into(), Value::Native(99));
        for (name, id) in [
            ("console", 0u32),
            ("Math", 1),
            ("parseInt", 2),
            ("Number", 3),
            ("String", 4),
            ("Boolean", 5),
            ("Object", 6),
            ("Array", 7),
            ("JSON", 8),
            ("Error", 9),
            ("TypeError", 76),
            ("RangeError", 77),
            ("SyntaxError", 78),
            ("ReferenceError", 79),
            ("Promise", 80),
            ("Function", native::FUNCTION_CONSTRUCTOR),
        ] {
            machine.declare(machine.globals, name.into(), Value::Native(id));
        }
        let global = machine.new_object(None);
        machine.declare(machine.globals, "globalThis".into(), Value::Object(global));
        machine.declare(machine.globals, "window".into(), Value::Object(global));
        // ECMA-262 §20.4: the well-known symbols live on the `Symbol` function
        // object. Only `Symbol.iterator` is exposed; handle 0 is reserved for it.
        let symbol_object = machine.new_object(None);
        machine
            .set_property(symbol_object, "iterator", Value::Symbol(0))
            .expect("Symbol.iterator");
        machine.declare(
            machine.globals,
            "Symbol".into(),
            Value::Object(symbol_object),
        );
        // ECMA-262 §20: every native constructor has an own `prototype` object.
        // WebIDL preludes install methods there (e.g. String.prototype.substr).
        for (id, _name) in [
            (3u32, "Number"),
            (4, "String"),
            (5, "Boolean"),
            (6, "Object"),
            (7, "Array"),
            (9, "Error"),
            (76, "TypeError"),
            (77, "RangeError"),
            (78, "SyntaxError"),
            (79, "ReferenceError"),
        ] {
            let proto = machine.new_object(None);
            machine.objects[proto as usize].set("constructor".into(), Value::Native(id));
            // ECMA-262 §20–§23: prototypes expose the generic methods so
            // `Array.prototype.map.call(arrayLike, fn)` and
            // `Object.prototype.hasOwnProperty.call(object, key)` work.
            let methods: &[(&str, u32)] = match id {
                3 => &[("toString", 24), ("toFixed", 25)],
                4 => &[("padStart", 37), ("substr", 38), ("codePointAt", 39)],
                5 => &[("toString", 26)],
                6 => &[("hasOwnProperty", 47), ("toString", 48)],
                7 => &[
                    ("join", 50),
                    ("push", 51),
                    ("pop", 52),
                    ("indexOf", 53),
                    ("forEach", 54),
                    ("map", 55),
                    ("filter", 56),
                    ("some", 57),
                    ("every", 58),
                    ("reduce", 59),
                    ("splice", 33),
                    ("concat", 34),
                    ("shift", 35),
                    ("unshift", 36),
                ],
                _ => &[],
            };
            for (method, builtin) in methods {
                machine.objects[proto as usize].set((*method).into(), Value::Native(*builtin));
            }
            machine.native_prototypes.insert(id, proto);
        }
        machine.array_prototype = machine.native_prototypes.get(&7).copied();
        machine.install_stdlib();
        machine
    }

    /// Install the embedder's host callback table (DOM access, timers, navigation).
    pub fn set_host(&mut self, host: Box<dyn Host>) {
        self.host = Some(host);
    }

    /// Queue a warning emitted by a host callback for the embedder to drain.
    pub fn host_warning(&mut self, message: String) {
        self.host_console.push(message);
    }

    /// Drain host warnings since the last evaluation.
    pub fn drain_host_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.host_console)
    }

    /// Create an owned object handle for host-provided DOM wrappers.
    pub fn create_object(&mut self) -> u32 {
        self.new_object(None)
    }

    /// Create an object that inherits methods and accessors from `prototype`.
    ///
    /// Host wrappers share one prototype per interface instead of copying every
    /// method and getter onto each object, keeping realm setup cheap.
    pub fn create_object_with_prototype(&mut self, prototype: u32) -> u32 {
        let _ = self.alloc(64);
        self.objects.push(ObjectSlot {
            properties: Vec::new(),
            array: None,
            prototype: Some(prototype),
            setters: std::collections::HashMap::new(),
            getters: std::collections::HashMap::new(),
        });
        (self.objects.len() - 1) as u32
    }

    pub fn create_array(&mut self, values: Vec<Value>) -> u32 {
        self.new_object(Some(values))
    }

    /// Set a property on an object handle created by [`Self::create_object`].
    pub fn set_property(&mut self, object: u32, key: &str, value: Value) -> Result<(), JsError> {
        self.set_member(Value::Object(object), key, value)
    }

    /// Replace the execution budget before evaluating a new script.
    pub fn reset_budget(&mut self, budget: Budget) {
        self.budget = budget;
        self.steps = 0;
    }

    /// Bind a value to a global name (used by embedders installing DOM globals).
    pub fn define_global_value(&mut self, name: &str, value: Value) {
        self.declare(self.globals, name.to_owned(), value.clone());
        // ECMA-262 §18.1: global bindings are properties of the global object,
        // so `window.setTimeout` and bare `setTimeout` are the same binding.
        if let Some(Value::Object(global)) = self.lookup(self.globals, "globalThis") {
            let _ = self.set_member(Value::Object(global), name, value);
        }
    }

    /// Reads a binding from the global environment (embedder helpers need the
    /// `window`/`document` objects installed by an earlier script).
    pub fn global_value(&mut self, name: &str) -> Value {
        self.lookup(self.globals, name).unwrap_or(Value::Undefined)
    }

    /// Bind a host function id to a global name. Ids must be >= 100.
    pub fn define_native(&mut self, name: &str, id: u32) {
        assert!(id >= 100, "ids below 100 are reserved for built-ins");
        self.define_global_value(name, Value::Native(id));
    }

    /// Install a host setter for one property of an object handle.
    pub fn define_setter(&mut self, object: u32, key: &str, id: u32) -> Result<(), JsError> {
        assert!(id >= 100, "ids below 100 are reserved for built-ins");
        let slot = self
            .objects
            .get_mut(object as usize)
            .ok_or_else(|| JsError::Internal("bad object handle".into()))?;
        slot.setters.insert(key.to_owned(), id);
        Ok(())
    }

    /// Install a host getter for one property of an object handle.
    pub fn define_getter(&mut self, object: u32, key: &str, id: u32) -> Result<(), JsError> {
        assert!(id >= 100, "ids below 100 are reserved for built-ins");
        let slot = self
            .objects
            .get_mut(object as usize)
            .ok_or_else(|| JsError::Internal("bad object handle".into()))?;
        slot.getters.insert(key.to_owned(), id);
        Ok(())
    }

    pub fn console_output(&self) -> Vec<String> {
        self.console
            .iter()
            .map(|(_, message)| message.clone())
            .collect()
    }

    /// Captured console entries with their level (`log`, `warn`, `error`, ...).
    pub fn console_entries(&self) -> Vec<(String, String)> {
        self.console.clone()
    }

    /// Drains the captured console entries, avoiding duplicates on later evals.
    pub fn take_console_entries(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.console)
    }
    pub fn steps(&self) -> u64 {
        self.steps
    }
    pub fn heap_bytes(&self) -> usize {
        self.heap_bytes
    }

    /// Human-readable message for an error raised by [`Self::eval`].
    ///
    /// Thrown objects are unwrapped to their `message` property so hosts can
    /// report `throw new Error("boom")` as "boom", not "[object Object]".
    pub fn error_message(&self, error: &JsError) -> String {
        match error {
            JsError::Thrown(Value::Object(id)) => self
                .objects
                .get(*id as usize)
                .and_then(|slot| slot.get("message"))
                .map(|value| value.to_js_string())
                .filter(|message| !message.is_empty())
                .unwrap_or_else(|| "uncaught exception".to_owned()),
            JsError::Thrown(value) => value.to_js_string(),
            JsError::Syntax { message, .. }
            | JsError::Runtime(message)
            | JsError::Internal(message) => message.clone(),
            JsError::Budget(what) => format!("script budget exceeded: {what}"),
        }
    }

    pub fn eval(&mut self, source: &str, _source_name: &str) -> Result<Value, JsError> {
        let program = parse_program(source).map_err(|e| JsError::Syntax {
            message: e.message,
            offset: e.offset,
        })?;
        self.execute_program(&program)
    }

    pub fn thrown_message(&mut self, value: &Value) -> String {
        if let Value::Object(handle) = value {
            let name = self
                .member(value.clone(), "name")
                .unwrap_or(Value::Undefined)
                .to_js_string();
            let message = self
                .member(value.clone(), "message")
                .unwrap_or(Value::Undefined)
                .to_js_string();
            if !name.is_empty() && name != "[object Object]" {
                let name = if name == "Error" || name.ends_with("Error") {
                    name
                } else {
                    format!("Error: {name}")
                };
                return if message.is_empty() {
                    name
                } else {
                    format!("{name}: {message}")
                };
            }
            if !message.is_empty() && message != "[object Object]" {
                return message;
            }
            let _ = handle;
        }
        value.to_js_string()
    }

    /// Runs a previously parsed program. Callers that repeat a script should
    /// parse it once with `megi_js_native::parse_program` and reuse the AST.
    pub fn eval_ast(&mut self, program: &Program) -> Result<Value, JsError> {
        self.execute_program(program)
    }

    pub fn execute_program(&mut self, program: &Program) -> Result<Value, JsError> {
        // Top-level `var` and function declarations belong to the global
        // environment so globals survive across successive `eval` calls.
        let env = self.globals;
        let result = match self.execute_block(&program.body, env)? {
            Flow::Return(value) | Flow::Value(value) => value,
            Flow::Throw(value) => return Err(JsError::Thrown(value)),
            Flow::Normal | Flow::Break | Flow::Continue => Value::Undefined,
        };
        let host_callbacks = self
            .host
            .as_ref()
            .map(|host| host.take_callbacks())
            .unwrap_or_default();
        for (callback, args) in host_callbacks {
            let this = args.first().cloned().unwrap_or(Value::Undefined);
            self.call(callback, this, &args)?;
        }
        self.drain_microtasks()?;
        Ok(result)
    }

    fn charge(&mut self) -> Result<(), JsError> {
        self.steps += 1;
        if self.steps > self.budget.max_steps {
            return Err(JsError::Budget("steps"));
        }
        Ok(())
    }

    fn alloc(&mut self, bytes: usize) -> Result<(), JsError> {
        self.heap_bytes += bytes;
        if self.heap_bytes > self.budget.max_heap_bytes {
            return Err(JsError::Budget("heap_bytes"));
        }
        Ok(())
    }

    fn new_env(&mut self, parent: Option<u32>) -> u32 {
        self.envs.push(EnvSlot {
            parent,
            bindings: Vec::new(),
        });
        (self.envs.len() - 1) as u32
    }

    fn declare(&mut self, env: u32, name: String, value: Value) {
        let bindings = &mut self.envs[env as usize].bindings;
        if let Some(slot) = bindings.iter_mut().find(|(existing, _)| existing == &name) {
            slot.1 = value;
        } else {
            bindings.push((name, value));
        }
    }

    fn lookup(&mut self, mut env: u32, name: &str) -> Option<Value> {
        loop {
            if let Some(slot) = self.envs[env as usize]
                .bindings
                .iter()
                .find(|(existing, _)| existing == name)
            {
                return Some(slot.1.clone());
            }
            // ECMA-262 §16 / HTML: `window` is the global object, so a property
            // installed on it (`window.URL = ...`) is a bare global variable.
            if env == self.globals {
                let global = self.envs[env as usize]
                    .bindings
                    .iter()
                    .find(|(existing, _)| existing == "globalThis")
                    .and_then(|slot| match &slot.1 {
                        Value::Object(id) => Some(*id),
                        _ => None,
                    });
                if let Some(global) = global {
                    // Global accessors (`innerWidth`) are evaluated on read too.
                    if let Some(getter) = self.objects[global as usize].getters.get(name).copied() {
                        return self.call_native(getter, Value::Object(global), &[]).ok();
                    }
                    if let Some(value) = self.objects[global as usize].get(name) {
                        return Some(value);
                    }
                }
            }
            env = self.envs[env as usize].parent?;
        }
    }

    /// Whether `object` is the object bound to `globalThis` in the global environment.
    fn is_global_object(&self, object: u32) -> bool {
        self.envs[self.globals as usize]
            .bindings
            .iter()
            .find(|(existing, _)| existing == "globalThis")
            .is_some_and(|(_, value)| matches!(value, Value::Object(handle) if *handle == object))
    }

    fn assign(&mut self, mut env: u32, name: &str, value: Value) -> bool {
        loop {
            if let Some(slot) = self.envs[env as usize]
                .bindings
                .iter_mut()
                .find(|(existing, _)| existing == name)
            {
                slot.1 = value;
                return true;
            }
            let Some(parent) = self.envs[env as usize].parent else {
                return false;
            };
            env = parent;
        }
    }

    fn new_object(&mut self, array: Option<Vec<Value>>) -> u32 {
        self.alloc(64).ok();
        let prototype = if array.is_some() {
            self.array_prototype
        } else {
            None
        };
        self.objects.push(ObjectSlot {
            properties: Vec::new(),
            array,
            prototype,
            setters: std::collections::HashMap::new(),
            getters: std::collections::HashMap::new(),
        });
        (self.objects.len() - 1) as u32
    }

    fn execute_block(&mut self, body: &[Stmt], env: u32) -> Result<Flow, JsError> {
        let mut last = Value::Undefined;
        for stmt in body {
            match self.execute(stmt, env)? {
                Flow::Normal => {}
                Flow::Value(value) => last = value,
                flow => return Ok(flow),
            }
        }
        Ok(Flow::Normal.with_value(last))
    }

    fn execute(&mut self, stmt: &Stmt, env: u32) -> Result<Flow, JsError> {
        self.charge()?;
        match stmt {
            Stmt::Empty => Ok(Flow::Normal),
            Stmt::Block(body) => self.execute_block(body, env),
            Stmt::Expr(expr) => {
                let value = self.evaluate(expr, env)?;
                Ok(Flow::Value(value))
            }
            Stmt::Var(items) => {
                for (name, init) in items {
                    let value = match init {
                        Some(expr) => self.evaluate(expr, env)?,
                        None => Value::Undefined,
                    };
                    // ECMA-262 §10.2.11 / §14.3.2: `var` is function-scoped. It
                    // declares in the current variable environment and shadows
                    // an outer binding of the same name instead of assigning to
                    // it (a global `d` must survive `function () { var d; }`).
                    self.declare(env, name.clone(), value);
                }
                Ok(Flow::Normal)
            }
            Stmt::Let(items) => {
                for (name, init) in items {
                    let value = match init {
                        Some(expr) => self.evaluate(expr, env)?,
                        None => Value::Undefined,
                    };
                    self.declare(env, name.clone(), value);
                }
                Ok(Flow::Normal)
            }
            Stmt::Const(items) => {
                for (name, init) in items {
                    let value = self.evaluate(init, env)?;
                    self.declare(env, name.clone(), value);
                }
                Ok(Flow::Normal)
            }
            Stmt::Function(name, params, body, is_async) => {
                let function = self.make_function(
                    Some(name.clone()),
                    params.clone(),
                    body.clone(),
                    env,
                    *is_async,
                )?;
                self.declare(env, name.clone(), function);
                Ok(Flow::Normal)
            }
            Stmt::If(test, consequent, alternate) => {
                if self.evaluate(test, env)?.is_truthy() {
                    self.execute(consequent, env)
                } else if let Some(alt) = alternate {
                    self.execute(alt, env)
                } else {
                    Ok(Flow::Normal)
                }
            }
            Stmt::While(test, body) => {
                loop {
                    self.charge_loop()?;
                    if !self.evaluate(test, env)?.is_truthy() {
                        break;
                    }
                    match self.execute(body, env)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::For(init, test, update, body) => {
                if let Some(init) = init {
                    self.execute(init, env)?;
                }
                loop {
                    self.charge_loop()?;
                    if let Some(test) = test
                        && !self.evaluate(test, env)?.is_truthy()
                    {
                        break;
                    }
                    match self.execute(body, env)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                    if let Some(update) = update {
                        self.evaluate(update, env)?;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Return(value) => {
                let value = match value {
                    Some(expr) => self.evaluate(expr, env)?,
                    None => Value::Undefined,
                };
                Ok(Flow::Return(value))
            }
            Stmt::ForIn(name, iterable, body) => {
                let value = self.evaluate(iterable, env)?;
                let keys: Vec<String> = match value {
                    Value::Object(id) => {
                        let object = &self.objects[id as usize];
                        let mut keys: Vec<String> = object
                            .properties
                            .iter()
                            .map(|(key, _)| key.clone())
                            .collect();
                        if let Some(array) = &object.array {
                            keys.extend((0..array.len()).map(|index| index.to_string()));
                        }
                        keys
                    }
                    _ => Vec::new(),
                };
                for key in keys {
                    self.charge_loop()?;
                    self.assign_or_declare(env, name, Value::String(key));
                    match self.execute(body, env)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::ForOf(name, iterable, body) => {
                let value = self.evaluate(iterable, env)?;
                // ECMA-262 §7.4.7: `for...of` over a non-iterable is a TypeError.
                if !self.is_iterable(&value) {
                    return Err(JsError::Thrown(self.type_error("object is not iterable")));
                }
                let values = self.iterable_values(&value);
                for item in values {
                    self.charge_loop()?;
                    self.assign_or_declare(env, name, item);
                    match self.execute(body, env)? {
                        Flow::Break => break,
                        Flow::Return(value) => return Ok(Flow::Return(value)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Throw(value) => {
                let value = self.evaluate(value, env)?;
                Ok(Flow::Throw(value))
            }
            Stmt::Try(try_body, catch, finally) => {
                let result = self.execute_block(try_body, env);
                let mut flow = match (result, catch) {
                    (Err(JsError::Thrown(value)), Some((name, body)))
                    | (Ok(Flow::Throw(value)), Some((name, body))) => {
                        let catch_env = self.new_env(Some(env));
                        self.declare(catch_env, name.clone(), value);
                        self.execute_block(body, catch_env)
                    }
                    (result, _) => result,
                };
                if let Some(finally_body) = finally {
                    let finally_flow = self.execute_block(finally_body, env)?;
                    if matches!(finally_flow, Flow::Throw(_) | Flow::Return(_)) {
                        flow = Ok(finally_flow);
                    }
                }
                flow
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Class(name, superclass, items) => {
                let value = self.eval_class(superclass, items, env)?;
                self.declare(env, name.clone(), value);
                Ok(Flow::Normal)
            }
            stmt => self.execute_module_stmt(stmt, env),
        }
    }

    fn charge_loop(&mut self) -> Result<(), JsError> {
        self.steps += 1;
        if self.steps > self.budget.max_steps {
            return Err(JsError::Budget("steps"));
        }
        if self.budget.loop_iterations == 0 {
            return Err(JsError::Budget("loop_iterations"));
        }
        self.budget.loop_iterations -= 1;
        Ok(())
    }

    fn assign_or_declare(&mut self, env: u32, name: &str, value: Value) {
        if !self.assign(env, name, value.clone()) {
            // ECMA-262 §9.1.1.4.2: an unresolvable sloppy-mode assignment
            // writes to the global object when the property already exists.
            let global = self.lookup(self.globals, "globalThis");
            if let Some(Value::Object(global)) = global
                && self.objects[global as usize].get(name).is_some()
            {
                let _ = self.set_member(Value::Object(global), name, value);
            } else {
                self.declare(env, name.to_owned(), value);
            }
        }
    }

    fn make_function(
        &mut self,
        name: Option<String>,
        params: Vec<String>,
        body: Vec<Stmt>,
        env: u32,
        is_async: bool,
    ) -> Result<Value, JsError> {
        self.alloc(params.len() * 32 + 128)?;
        let function_id = self.functions.len() as u32;
        // ECMA-262 §10.2.4: an ordinary function gets an own `prototype` object
        // whose `constructor` points back to the function. WebIDL preludes
        // install methods on it (`Foo.prototype.bar = ...`).
        let prototype = self.new_object(None);
        self.objects[prototype as usize]
            .set("constructor".into(), Value::Function(function_id, env));
        let mut properties = HashMap::new();
        properties.insert("prototype".into(), Value::Object(prototype));
        self.functions.push(FunctionSlot {
            name,
            params,
            body,
            env,
            is_async,
            properties,
        });
        Ok(Value::Function(function_id, env))
    }
}

mod builtins;
mod classes;
mod eval;
mod module;
mod native;
mod promise;
mod prototypes;
mod stdlib;
