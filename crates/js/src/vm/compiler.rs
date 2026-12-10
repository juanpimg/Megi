//! Core compiler infrastructure and statement lowering into register bytecode.

use std::collections::{HashMap, HashSet};

use super::ast::{Expr, FunctionAst, FunctionBody, Program, Stmt, UnaryOp};
use super::bytecode::{Chunk, Op};
use super::compiler_es6::stmts_have_nested_func;
use super::heap::{FuncBody, Heap, JsFunction};
use super::token::VmError;
use super::value::{ChunkId, FuncId, StrId};

/// Metadata returned when compiling a chunk or program.
#[derive(Clone, Copy, Debug, Default)]
pub struct CompileSummary {
    pub lazy_skipped: u64,
}

/// Compiles a top-level program into a register [`Chunk`] registered in `heap`.
pub fn compile_program(
    heap: &mut Heap,
    source_id: u32,
    program: &Program,
) -> Result<(ChunkId, CompileSummary), VmError> {
    let mut compiler = Compiler::new(heap, source_id, true, false);
    let result_reg = compiler.alloc_temp();
    compiler.chunk.emit(Op::LoadUndef(result_reg));
    compiler.hoist_functions(&program.stmts)?;
    for stmt in &program.stmts {
        if let Stmt::Expr(expr) = stmt {
            compiler.compile_expr_into(expr, result_reg)?;
        } else {
            compiler.compile_stmt(stmt)?;
        }
    }
    compiler.chunk.emit(Op::Return(result_reg));
    compiler.chunk.num_regs = compiler.max_regs.max(compiler.next_temp);
    let summary = CompileSummary {
        lazy_skipped: compiler.lazy_skipped,
    };
    let id = compiler.heap.alloc_chunk(compiler.chunk);
    Ok((id, summary))
}

/// Compiles a function body (either eager or lazily parsed on first call).
///
/// `is_async` wraps the body in the ES2017 async machinery: a pending promise
/// is created up front, `return` fulfils it and throws reject it (§25.7.5).
pub fn compile_function(
    heap: &mut Heap,
    source_id: u32,
    params: &[StrId],
    stmts: &[Stmt],
    is_async: bool,
) -> Result<(ChunkId, CompileSummary), VmError> {
    let uses_env = stmts_have_nested_func(stmts);
    let mut compiler = Compiler::new(heap, source_id, false, uses_env);
    // A user-declared `var arguments` (or a parameter of that name) rebinds
    // the implicit arguments object: in env mode the binding lives in the
    // environment, seeded with the implicit object so reads before the
    // initializer still observe it.
    {
        let mut declared = HashSet::new();
        collect_local_names(stmts, &mut declared);
        let param_named = params
            .iter()
            .any(|param| compiler.heap.get_str(*param).split('\u{0}').next() == Some("arguments"));
        compiler.arguments_rebound = param_named || declared.contains("arguments");
    }
    let mut defaults: Vec<(u16, f64)> = Vec::new();
    for (idx, &param) in params.iter().enumerate() {
        let name = compiler.heap.get_str(param).to_owned();
        if let Some((plain, default)) = name.split_once('\u{0}') {
            let plain_id = compiler.heap.intern(plain);
            compiler.locals.insert(plain_id, idx as u16);
            if let Ok(value) = default.trim_start_matches('=').parse::<f64>() {
                defaults.push((idx as u16, value));
            }
        } else {
            compiler.locals.insert(param, idx as u16);
        }
    }
    compiler.next_temp = params.len() as u16 + 1;
    compiler.max_regs = compiler.next_temp;
    for (register, value) in defaults {
        let undef = compiler.alloc_temp();
        let cond = compiler.alloc_temp();
        compiler.chunk.emit(Op::LoadUndef(undef));
        compiler.chunk.emit(Op::Eq {
            dst: cond,
            lhs: register,
            rhs: undef,
        });
        let skip = compiler.chunk.emit(Op::JumpIfFalse { cond, target: 0 });
        let idx = compiler
            .chunk
            .add_const(super::value::Value::from_f64(value));
        compiler.chunk.emit(Op::LoadConst { dst: register, idx });
        let end = compiler.chunk.code.len() as u32;
        compiler.chunk.patch_jump(skip, end);
    }
    compiler.local_count = params.len() as u16;
    let arguments_key = compiler.heap.intern("arguments");
    let arguments_reg = compiler.local_count;
    compiler.local_count += 1;
    compiler.locals.insert(arguments_key, arguments_reg);
    if uses_env {
        compiler.chunk.emit(Op::PushEnv);
        compiler
            .chunk
            .emit(Op::LoadFrameArguments { dst: arguments_reg });
        if compiler.arguments_rebound {
            compiler.chunk.emit(Op::DefLex {
                name: arguments_key,
                src: arguments_reg,
            });
        }
    } else {
        let mut seen = HashSet::new();
        collect_local_names(stmts, &mut seen);
        for name in seen {
            let sid = compiler.heap.intern(&name);
            compiler.locals.entry(sid).or_insert_with(|| {
                let r = compiler.local_count;
                compiler.local_count += 1;
                r
            });
        }
    }
    compiler
        .chunk
        .emit(Op::LoadFrameArguments { dst: arguments_reg });
    compiler.next_temp = compiler.next_temp.max(compiler.local_count);
    compiler.max_regs = compiler.max_regs.max(compiler.local_count);

    if is_async {
        compiler.async_promise = Some(compiler.alloc_temp());
        compiler.compile_async_body(stmts)?;
    } else {
        compiler.hoist_functions(stmts)?;
        for stmt in stmts {
            compiler.compile_stmt(stmt)?;
        }
        let undef = compiler.alloc_temp();
        compiler.chunk.emit(Op::LoadUndef(undef));
        compiler.chunk.emit(Op::Return(undef));
    }
    compiler.chunk.num_regs = compiler.max_regs.max(compiler.next_temp);
    let summary = CompileSummary {
        lazy_skipped: compiler.lazy_skipped,
    };
    let id = compiler.heap.alloc_chunk(compiler.chunk);
    Ok((id, summary))
}

pub(super) struct LoopCtx {
    pub(super) break_jumps: Vec<u32>,
    pub(super) continue_jumps: Vec<u32>,
    pub(super) is_switch: bool,
}

pub(super) struct Compiler<'a> {
    pub(super) heap: &'a mut Heap,
    pub(super) chunk: Chunk,
    pub(super) source_id: u32,
    pub(super) top_level: bool,
    pub(super) uses_env: bool,
    pub(super) locals: HashMap<StrId, u16>,
    pub(super) local_count: u16,
    pub(super) next_temp: u16,
    pub(super) max_regs: u16,
    pub(super) loops: Vec<LoopCtx>,
    pub(super) lazy_skipped: u64,
    /// Register holding "current optional chain aborted".
    pub(super) chain_guard: Option<u16>,
    pub(super) expr_depth: usize,
    /// Register holding the promise of the async function being compiled.
    pub(super) async_promise: Option<u16>,
    /// True when user code rebinds `arguments` (`var arguments = ...` or a
    /// parameter named `arguments`): reads must then go through the env
    /// binding in env mode instead of the implicit register object.
    pub(super) arguments_rebound: bool,
}

impl<'a> Compiler<'a> {
    pub(super) fn new(heap: &'a mut Heap, source_id: u32, top_level: bool, uses_env: bool) -> Self {
        Self {
            heap,
            chunk: Chunk::default(),
            source_id,
            top_level,
            uses_env,
            locals: HashMap::new(),
            local_count: 0,
            next_temp: 0,
            max_regs: 0,
            loops: Vec::new(),
            lazy_skipped: 0,
            chain_guard: None,
            expr_depth: 0,
            async_promise: None,
            arguments_rebound: false,
        }
    }

    /// Allocates the chain-abort register on first use in a statement.
    pub(super) fn chain_guard_reg(&mut self) -> u16 {
        if let Some(register) = self.chain_guard {
            return register;
        }
        let register = self.alloc_temp();
        self.chunk.emit(Op::LoadBool {
            dst: register,
            val: false,
        });
        self.chain_guard = Some(register);
        register
    }

    pub(super) fn alloc_temp(&mut self) -> u16 {
        let reg = self.next_temp;
        self.next_temp += 1;
        self.max_regs = self.max_regs.max(self.next_temp);
        reg
    }

    pub(super) fn alloc_consecutive(&mut self, count: u16) -> u16 {
        let start = self.next_temp;
        self.next_temp += count;
        self.max_regs = self.max_regs.max(self.next_temp);
        start
    }

    pub(super) fn hoist_functions(&mut self, stmts: &[Stmt]) -> Result<(), VmError> {
        for stmt in stmts {
            if let Stmt::FuncDecl(func) = stmt {
                let tmp = self.alloc_temp();
                let func_id = self.compile_function_ast(func)?;
                self.chunk.emit(Op::MakeClosure {
                    dst: tmp,
                    func: func_id,
                });
                if let Some(name) = &func.name {
                    self.def_ident(name, tmp);
                }
                self.next_temp = tmp;
            }
        }
        Ok(())
    }

    pub(super) fn def_ident(&mut self, name: &str, src: u16) {
        if name == "arguments" {
            self.arguments_rebound = true;
        }
        if self.uses_env {
            let sid = self.heap.intern(name);
            self.chunk.emit(Op::DefLex { name: sid, src });
        } else {
            self.store_ident(name, src);
        }
    }

    pub(super) fn store_ident(&mut self, name: &str, src: u16) {
        let sid = self.heap.intern(name);
        let is_arguments = sid == self.heap.intern("arguments");
        if !self.top_level
            && (!self.uses_env || (is_arguments && !self.arguments_rebound))
            && let Some(&reg) = self.locals.get(&sid)
        {
            if reg != src {
                self.chunk.emit(Op::Move { dst: reg, src });
            }
            return;
        }
        self.chunk.emit(Op::SetGlobal { name: sid, src });
    }

    /// Register holding a known local, if `name` is not a global lookup.
    pub(super) fn local_slot(&mut self, name: &str) -> Option<u16> {
        if self.top_level || self.uses_env {
            // `arguments` is register-resident even in env mode (see
            // compile_function); every other local lives in the env chain.
            if self.top_level || name != "arguments" || self.arguments_rebound {
                return None;
            }
        }
        let sid = self.heap.intern(name);
        self.locals.get(&sid).copied()
    }

    pub(super) fn load_ident_into(&mut self, name: &str, dst: u16) {
        let sid = self.heap.intern(name);
        let is_arguments = sid == self.heap.intern("arguments");
        if !self.top_level
            && (!self.uses_env || (is_arguments && !self.arguments_rebound))
            && let Some(&reg) = self.locals.get(&sid)
        {
            if reg != dst {
                self.chunk.emit(Op::Move { dst, src: reg });
            }
            return;
        }
        self.chunk.emit(Op::GetGlobal { dst, name: sid });
    }

    pub(super) fn compile_function_ast(&mut self, func: &FunctionAst) -> Result<FuncId, VmError> {
        let name = func.name.as_deref().map(|n| self.heap.intern(n));
        let params: Vec<StrId> = func.params.iter().map(|p| self.heap.intern(p)).collect();
        let body = match &func.body {
            FunctionBody::Lazy(span) => {
                self.lazy_skipped += 1;
                FuncBody::Lazy {
                    source_id: self.source_id,
                    span: *span,
                }
            }
            FunctionBody::Eager(stmts) => {
                let (chunk_id, nested) =
                    compile_function(self.heap, self.source_id, &params, stmts, func.is_async)?;
                self.lazy_skipped += nested.lazy_skipped;
                FuncBody::Compiled(chunk_id)
            }
        };
        Ok(self.heap.alloc_function(JsFunction {
            name,
            params,
            body,
            captured_env: None,
            prototype: None,
            bound_this: None,
            bound_args: Vec::new(),
            super_ctor: None,
            props: None,
        }))
    }

    pub(super) fn compile_new(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        dst: u16,
    ) -> Result<(), VmError> {
        let callee_reg = self.alloc_temp();
        self.compile_expr_into(callee, callee_reg)?;
        let arg_count = args.len() as u16;
        let arg_start = self.alloc_consecutive(arg_count);
        for (i, arg) in args.iter().enumerate() {
            self.compile_expr_into(arg, arg_start + i as u16)?;
        }
        self.chunk.emit(Op::Construct {
            dst,
            callee: callee_reg,
            arg_start,
            arg_count: arg_count as u8,
        });
        Ok(())
    }

    pub(super) fn compile_unary(
        &mut self,
        op: UnaryOp,
        expr: &Expr,
        dst: u16,
    ) -> Result<(), VmError> {
        if op == UnaryOp::Delete {
            return match expr {
                Expr::Member { object, prop } => {
                    let obj_reg = self.alloc_temp();
                    self.compile_expr_into(object, obj_reg)?;
                    let key = self.heap.intern(prop);
                    self.chunk.emit(Op::DeleteProp {
                        dst,
                        obj: obj_reg,
                        key,
                    });
                    Ok(())
                }
                Expr::Index { object, index } => {
                    let obj_reg = self.alloc_temp();
                    let idx_reg = self.alloc_temp();
                    self.compile_expr_into(object, obj_reg)?;
                    self.compile_expr_into(index, idx_reg)?;
                    self.chunk.emit(Op::DeleteIndex {
                        dst,
                        obj: obj_reg,
                        idx: idx_reg,
                    });
                    Ok(())
                }
                _ => {
                    let tmp = self.alloc_temp();
                    self.compile_expr_into(expr, tmp)?;
                    self.chunk.emit(Op::LoadBool { dst, val: true });
                    Ok(())
                }
            };
        }
        let src = self.alloc_temp();
        self.compile_expr_into(expr, src)?;
        let instr = match op {
            UnaryOp::Neg => Op::Neg { dst, src },
            UnaryOp::Pos => Op::Pos { dst, src },
            UnaryOp::Not => Op::Not { dst, src },
            UnaryOp::BitNot => Op::BitNot { dst, src },
            UnaryOp::TypeOf => Op::TypeOf { dst, src },
            UnaryOp::Void => Op::LoadUndef(dst),
            UnaryOp::Delete => unreachable!(),
        };
        self.chunk.emit(instr);
        Ok(())
    }
}

fn collect_local_names(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::VarDecl { name, .. } | Stmt::ClassDecl { name, .. } => {
                out.insert(name.clone());
            }
            Stmt::FuncDecl(f) => {
                if let Some(name) = &f.name {
                    out.insert(name.clone());
                }
            }
            Stmt::Block(inner) => collect_local_names(inner, out),
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_local_names(std::slice::from_ref(then_branch), out);
                if let Some(eb) = else_branch {
                    collect_local_names(std::slice::from_ref(eb), out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                collect_local_names(std::slice::from_ref(body), out);
            }
            Stmt::Switch { cases, .. } => {
                for c in cases {
                    collect_local_names(&c.body, out);
                }
            }
            Stmt::ForIn {
                var_name,
                is_decl,
                body,
                ..
            }
            | Stmt::ForOf {
                var_name,
                is_decl,
                body,
                ..
            } => {
                if *is_decl {
                    out.insert(var_name.clone());
                }
                collect_local_names(std::slice::from_ref(body), out);
            }
            Stmt::For { init, body, .. } => {
                if let Some(Stmt::VarDecl { name, .. }) = init.as_deref() {
                    out.insert(name.clone());
                }
                collect_local_names(std::slice::from_ref(body), out);
            }
            Stmt::Try {
                body,
                catch_param,
                catch_body,
                finally_body,
            } => {
                collect_local_names(body, out);
                if let Some(p) = catch_param {
                    out.insert(p.clone());
                }
                if let Some(cb) = catch_body {
                    collect_local_names(cb, out);
                }
                if let Some(fb) = finally_body {
                    collect_local_names(fb, out);
                }
            }
            Stmt::Empty
            | Stmt::Return(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::Throw(_)
            | Stmt::Expr(_) => {}
        }
    }
}
