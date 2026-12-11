//! ES6 class (`class`/`extends`/`super`) bytecode lowering and nested-function scan.

use super::ast::{ClassMethod, Expr, FunctionAst, FunctionBody, Stmt};
use super::bytecode::Op;
use super::compiler::Compiler;
use super::token::VmError;

impl<'a> Compiler<'a> {
    pub(super) fn compile_class(
        &mut self,
        name: &str,
        super_class: Option<&Expr>,
        ctor: Option<&FunctionAst>,
        methods: &[ClassMethod],
        target: Option<u16>,
    ) -> Result<(), VmError> {
        let ctor_ast = if let Some(c) = ctor {
            c.clone()
        } else if super_class.is_some() {
            let params: Vec<String> = (0..4).map(|i| format!("__s{i}")).collect();
            let args: Vec<Expr> = params.iter().cloned().map(Expr::Ident).collect();
            FunctionAst {
                name: Some(name.to_owned()),
                params,
                body: FunctionBody::Eager(vec![Stmt::Expr(Expr::SuperCall { args })]),
                is_async: false,
            }
        } else {
            FunctionAst {
                name: Some(name.to_owned()),
                params: Vec::new(),
                body: FunctionBody::Eager(Vec::new()),
                is_async: false,
            }
        };

        let ctor_reg = self.alloc_temp();
        let ctor_id = self.compile_function_ast(&ctor_ast)?;
        self.chunk.emit(Op::MakeClosure {
            dst: ctor_reg,
            func: ctor_id,
        });
        if let Some(dst) = target {
            self.chunk.emit(Op::Move { dst, src: ctor_reg });
        } else {
            self.def_ident(name, ctor_reg);
        }

        if let Some(super_expr) = super_class {
            let super_reg = self.alloc_temp();
            self.compile_expr_into(super_expr, super_reg)?;
            self.chunk.emit(Op::SetClassSuper {
                ctor: ctor_reg,
                super_ctor: super_reg,
            });
            self.next_temp = super_reg;
        }

        let proto_reg = self.alloc_temp();
        let proto_key = self.heap.intern("prototype");
        let proto_ic = self.chunk.alloc_ic();
        self.chunk.emit(Op::GetProp {
            dst: proto_reg,
            obj: ctor_reg,
            key: proto_key,
            ic: proto_ic,
        });

        let m_reg = self.alloc_temp();
        for method in methods {
            let m_id = self.compile_function_ast(&method.func)?;
            self.chunk.emit(Op::MakeClosure {
                dst: m_reg,
                func: m_id,
            });
            let key = self.heap.intern(&method.name);
            let ic = self.chunk.alloc_ic();
            let target_obj = if method.is_static {
                ctor_reg
            } else {
                proto_reg
            };
            match method.kind {
                super::ast::ClassMethodKind::Method => {
                    self.chunk.emit(Op::SetProp {
                        obj: target_obj,
                        key,
                        val: m_reg,
                        ic,
                    });
                }
                super::ast::ClassMethodKind::Getter => {
                    self.chunk.emit(Op::SetAccessor {
                        obj: target_obj,
                        key,
                        src: m_reg,
                        is_get: true,
                    });
                }
                super::ast::ClassMethodKind::Setter => {
                    self.chunk.emit(Op::SetAccessor {
                        obj: target_obj,
                        key,
                        src: m_reg,
                        is_get: false,
                    });
                }
            }
        }
        self.next_temp = ctor_reg;
        Ok(())
    }

    pub(super) fn compile_super_call(&mut self, args: &[Expr], dst: u16) -> Result<(), VmError> {
        let arg_count = args.len() as u16;
        let arg_start = self.alloc_consecutive(arg_count);
        for (i, arg) in args.iter().enumerate() {
            self.compile_expr_into(arg, arg_start + i as u16)?;
        }
        self.chunk.emit(Op::SuperCall {
            dst,
            arg_start,
            arg_count: arg_count as u8,
        });
        Ok(())
    }

    pub(super) fn compile_super_member(&mut self, prop: &str, dst: u16) -> Result<(), VmError> {
        let key = self.heap.intern(prop);
        self.chunk.emit(Op::SuperGet { dst, key });
        Ok(())
    }
}

pub(super) fn stmts_have_nested_func(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::FuncDecl(_) | Stmt::ClassDecl { .. } => true,
        Stmt::VarDecl { init: Some(e), .. } | Stmt::Expr(e) | Stmt::Throw(e) => {
            expr_has_nested_func(e)
        }
        Stmt::Return(Some(e)) => expr_has_nested_func(e),
        Stmt::Block(inner) => stmts_have_nested_func(inner),
        Stmt::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_has_nested_func(cond)
                || stmts_have_nested_func(std::slice::from_ref(then_branch))
                || else_branch
                    .as_deref()
                    .is_some_and(|e| stmts_have_nested_func(std::slice::from_ref(e)))
        }
        Stmt::While { cond, body } | Stmt::DoWhile { body, cond } => {
            expr_has_nested_func(cond) || stmts_have_nested_func(std::slice::from_ref(body))
        }
        Stmt::Switch { disc, cases } => {
            expr_has_nested_func(disc)
                || cases.iter().any(|c| {
                    c.test.as_ref().is_some_and(expr_has_nested_func)
                        || stmts_have_nested_func(&c.body)
                })
        }
        Stmt::For {
            init,
            cond,
            update,
            body,
        } => {
            init.as_deref()
                .is_some_and(|i| stmts_have_nested_func(std::slice::from_ref(i)))
                || cond.as_ref().is_some_and(expr_has_nested_func)
                || update.as_ref().is_some_and(expr_has_nested_func)
                || stmts_have_nested_func(std::slice::from_ref(body))
        }
        Stmt::ForIn {
            object: expr, body, ..
        }
        | Stmt::ForOf {
            iterable: expr,
            body,
            ..
        } => expr_has_nested_func(expr) || stmts_have_nested_func(std::slice::from_ref(body)),
        Stmt::Try {
            body,
            catch_body,
            finally_body,
            ..
        } => {
            stmts_have_nested_func(body)
                || catch_body.as_deref().is_some_and(stmts_have_nested_func)
                || finally_body.as_deref().is_some_and(stmts_have_nested_func)
        }
        Stmt::VarDecl { init: None, .. }
        | Stmt::Return(None)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::Empty => false,
    })
}

fn expr_has_nested_func(expr: &Expr) -> bool {
    match expr {
        Expr::Func(_) | Expr::Class { .. } => true,
        Expr::Spread(inner) => expr_has_nested_func(inner),
        Expr::Yield(value) => value.as_deref().is_some_and(expr_has_nested_func),
        Expr::ObjectComputed { key, value } => {
            expr_has_nested_func(key) || expr_has_nested_func(value)
        }
        Expr::OptionalMember { object, .. } | Expr::OptionalIndex { object, .. } => {
            expr_has_nested_func(object)
        }
        Expr::OptionalCall { callee, args } => {
            expr_has_nested_func(callee) || args.iter().any(expr_has_nested_func)
        }
        Expr::Unary { expr, .. } | Expr::Await(expr) => expr_has_nested_func(expr),
        Expr::Binary { lhs, rhs, .. } | Expr::Logical { lhs, rhs, .. } => {
            expr_has_nested_func(lhs) || expr_has_nested_func(rhs)
        }
        Expr::Assign { value, .. } => expr_has_nested_func(value),
        Expr::Conditional {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_has_nested_func(cond)
                || expr_has_nested_func(then_expr)
                || expr_has_nested_func(else_expr)
        }
        Expr::Call { callee, args } | Expr::New { callee, args } => {
            expr_has_nested_func(callee) || args.iter().any(expr_has_nested_func)
        }
        Expr::SuperCall { args } => args.iter().any(expr_has_nested_func),
        Expr::Member { object, .. } => expr_has_nested_func(object),
        Expr::Index { object, index } => {
            expr_has_nested_func(object) || expr_has_nested_func(index)
        }
        Expr::Array(items) => items.iter().any(expr_has_nested_func),
        Expr::Object(entries) => entries.iter().any(|(_, v)| expr_has_nested_func(v)),
        Expr::Null
        | Expr::Undefined
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Str(_)
        | Expr::StrUnits(_)
        | Expr::Ident(_)
        | Expr::This
        | Expr::NewTarget
        | Expr::SuperMember { .. }
        | Expr::Update { .. } => false,
    }
}
