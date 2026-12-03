//! ES module linking (ECMA-262 §16.2) with a host-registered source table.

use super::*;

impl Interpreter {
    /// Register a module source under a specifier used by `import ... from`.
    pub fn register_module(&mut self, specifier: &str, source: &str) {
        self.modules.insert(specifier.to_owned(), source.to_owned());
    }

    /// Evaluate a registered module and return an object with its exports.
    pub fn eval_module(&mut self, specifier: &str) -> Result<Value, JsError> {
        if !self.loading.insert(specifier.to_owned()) {
            return Err(JsError::Runtime(format!(
                "circular module import: {specifier}"
            )));
        }
        let result = self.eval_module_inner(specifier);
        self.loading.remove(specifier);
        result
    }

    fn eval_module_inner(&mut self, specifier: &str) -> Result<Value, JsError> {
        let source = self
            .modules
            .get(specifier)
            .cloned()
            .ok_or_else(|| JsError::Runtime(format!("module not found: {specifier}")))?;
        let program = crate::parser::parse_program(&source).map_err(|error| JsError::Syntax {
            message: error.message,
            offset: error.offset,
        })?;
        let env = self.new_env(Some(self.globals));
        self.execute_block(&program.body, env)?;
        self.drain_microtasks()?;
        let exports = self.new_object(None);
        let mut names = Vec::new();
        for stmt in &program.body {
            collect_exports(stmt, &mut names);
        }
        for (local, exported) in names {
            let value = self.lookup(env, &local).unwrap_or(Value::Undefined);
            self.set_member(Value::Object(exports), &exported, value)?;
        }
        Ok(Value::Object(exports))
    }

    pub(super) fn execute_module_stmt(&mut self, stmt: &Stmt, env: u32) -> Result<Flow, JsError> {
        match stmt {
            Stmt::Import(named, namespace, source) => {
                let module = self.eval_module(source)?;
                for (exported, local) in named {
                    let value = self.member(module.clone(), exported)?;
                    self.declare(env, local.clone(), value);
                }
                if let Some(name) = namespace {
                    self.declare(env, name.clone(), module);
                }
                Ok(Flow::Normal)
            }
            Stmt::ExportNamed(named) => {
                for (local, exported) in named {
                    let value = self.lookup(env, local).unwrap_or(Value::Undefined);
                    self.announce_export(local, exported, value);
                }
                Ok(Flow::Normal)
            }
            Stmt::ExportDecl(inner) => self.execute(inner, env),
            Stmt::ExportDefault(value) => {
                let value = self.evaluate(value, env)?;
                self.declare(env, "default".into(), value.clone());
                self.announce_export("default", "default", value);
                Ok(Flow::Normal)
            }
            _ => Err(JsError::Internal("not a module statement".into())),
        }
    }

    fn announce_export(&mut self, _local: &str, exported: &str, value: Value) {
        // Export declarations are also discovered from the AST after evaluation;
        // this hook keeps the door open for live bindings without duplicating work.
        let _ = (exported, value);
    }
}

fn collect_exports(stmt: &Stmt, names: &mut Vec<(String, String)>) {
    match stmt {
        Stmt::ExportNamed(named) => names.extend(named.iter().cloned()),
        Stmt::ExportDecl(inner) => match inner.as_ref() {
            Stmt::Var(items) | Stmt::Let(items) => {
                for (name, _) in items {
                    names.push((name.clone(), name.clone()));
                }
            }
            Stmt::Const(items) => {
                for (name, _) in items {
                    names.push((name.clone(), name.clone()));
                }
            }
            Stmt::Function(name, _, _, _) => names.push((name.clone(), name.clone())),
            _ => {}
        },
        Stmt::ExportDefault(_) => names.push(("default".into(), "default".into())),
        _ => {}
    }
}
