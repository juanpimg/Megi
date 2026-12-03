//! Core compiler infrastructure and statement lowering into register bytecode.

use std::collections::{HashMap, HashSet};

use super::ast::{FunctionAst, FunctionBody, Program, Stmt};
use super::bytecode::{Chunk, Op};
use super::heap::{FuncBody, Heap, JsFunction};
use super::token::VmError;
use super::value::{ChunkId, FuncId, StrId, Value};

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
    let mut compiler = Compiler::new(heap, source_id, true);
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
pub fn compile_function(
    heap: &mut Heap,
    source_id: u32,
    params: &[StrId],
    stmts: &[Stmt],
) -> Result<(ChunkId, CompileSummary), VmError> {
    let mut compiler = Compiler::new(heap, source_id, false);
    for (idx, &param) in params.iter().enumerate() {
        compiler.locals.insert(param, idx as u16);
    }
    compiler.local_count = params.len() as u16;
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
    compiler.next_temp = compiler.local_count;
    compiler.max_regs = compiler.local_count;

    compiler.hoist_functions(stmts)?;
    for stmt in stmts {
        compiler.compile_stmt(stmt)?;
    }
    let undef = compiler.alloc_temp();
    compiler.chunk.emit(Op::LoadUndef(undef));
    compiler.chunk.emit(Op::Return(undef));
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
}

pub(super) struct Compiler<'a> {
    pub(super) heap: &'a mut Heap,
    pub(super) chunk: Chunk,
    pub(super) source_id: u32,
    pub(super) top_level: bool,
    pub(super) locals: HashMap<StrId, u16>,
    pub(super) local_count: u16,
    pub(super) next_temp: u16,
    pub(super) max_regs: u16,
    pub(super) loops: Vec<LoopCtx>,
    pub(super) lazy_skipped: u64,
}

impl<'a> Compiler<'a> {
    pub(super) fn new(heap: &'a mut Heap, source_id: u32, top_level: bool) -> Self {
        Self {
            heap,
            chunk: Chunk::default(),
            source_id,
            top_level,
            locals: HashMap::new(),
            local_count: 0,
            next_temp: 0,
            max_regs: 0,
            loops: Vec::new(),
            lazy_skipped: 0,
        }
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
                let cidx = self.chunk.add_const(Value::Func(func_id));
                self.chunk.emit(Op::LoadConst {
                    dst: tmp,
                    idx: cidx,
                });
                if let Some(name) = &func.name {
                    self.store_ident(name, tmp);
                }
                self.next_temp = tmp;
            }
        }
        Ok(())
    }

    pub(super) fn store_ident(&mut self, name: &str, src: u16) {
        let sid = self.heap.intern(name);
        if !self.top_level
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
        if self.top_level {
            return None;
        }
        let sid = self.heap.intern(name);
        self.locals.get(&sid).copied()
    }

    pub(super) fn load_ident_into(&mut self, name: &str, dst: u16) {
        let sid = self.heap.intern(name);
        if !self.top_level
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
                    compile_function(self.heap, self.source_id, &params, stmts)?;
                self.lazy_skipped += nested.lazy_skipped;
                FuncBody::Compiled(chunk_id)
            }
        };
        Ok(self.heap.alloc_function(JsFunction { name, params, body }))
    }
}

fn collect_local_names(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        match stmt {
            Stmt::VarDecl { name, .. } => {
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
            Stmt::While { body, .. } => {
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
