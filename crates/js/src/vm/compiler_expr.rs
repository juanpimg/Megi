//! Expression lowering into register bytecode for [`super::compiler::Compiler`].

use super::ast::{BinOp, Expr};
use super::bytecode::Op;
use super::compiler::Compiler;
use super::fused::{WithDstLhs, fused_op, integer_literal};
use super::token::VmError;
use super::value::Value;

impl<'a> Compiler<'a> {
    pub(super) fn compile_expr_into(&mut self, expr: &Expr, dst: u16) -> Result<(), VmError> {
        let root = self.expr_depth == 0;
        self.expr_depth += 1;
        if root {
            self.chain_guard = None;
        }
        let result = self.compile_expr_inner(expr, dst);
        self.expr_depth -= 1;
        result
    }

    fn compile_expr_inner(&mut self, expr: &Expr, dst: u16) -> Result<(), VmError> {
        let saved = self.next_temp;
        match expr {
            Expr::Class {
                name,
                super_class,
                ctor,
                methods,
            } => {
                self.compile_class(
                    name,
                    super_class.as_deref(),
                    ctor.as_ref(),
                    methods,
                    Some(dst),
                )?;
            }
            Expr::ObjectComputed { key, value } => {
                let key_reg = self.alloc_temp();
                self.compile_expr_into(key, key_reg)?;
                let value_reg = self.alloc_temp();
                self.compile_expr_into(value, value_reg)?;
                let object = self.alloc_temp();
                self.chunk.emit(Op::NewObject(object));
                self.chunk.emit(Op::SetComputedProp {
                    obj: object,
                    key: key_reg,
                    val: value_reg,
                });
                self.chunk.emit(Op::Move { dst, src: object });
            }
            Expr::Yield(value) => {
                if let Some(value) = value {
                    let src = self.alloc_temp();
                    self.compile_expr_into(value, src)?;
                    let callee = self.alloc_temp();
                    let idx = self.chunk.add_const(super::value::Value::NativeFunc(531));
                    self.chunk.emit(Op::LoadConst { dst: callee, idx });
                    self.chunk.emit(Op::Call {
                        dst,
                        callee,
                        this_reg: src,
                        arg_start: src,
                        arg_count: 1,
                    });
                } else {
                    self.chunk.emit(Op::LoadUndef(dst));
                }
            }
            Expr::Spread(inner) => self.compile_strict_ref(inner, dst)?,
            Expr::OptionalMember { object, prop } => {
                let obj = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                let guard = Some(self.chain_guard_reg());
                self.chunk.emit(Op::OptionalGetProp {
                    dst,
                    obj,
                    key,
                    ic,
                    guard,
                });
            }
            Expr::OptionalIndex { object, index } => {
                let obj = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                // ES2020 §13.3.2: skip the index expression when the base is nullish.
                let skip = self.chunk.emit(Op::JumpIfNullish {
                    cond: obj,
                    target: 0,
                });
                let idx = self.alloc_temp();
                self.compile_expr_into(index, idx)?;
                let end = self.chunk.code.len() as u32;
                self.chunk.patch_jump(skip, end);
                let guard = Some(self.chain_guard_reg());
                self.chunk.emit(Op::OptionalGetIndex {
                    dst,
                    obj,
                    idx,
                    guard,
                });
            }
            Expr::OptionalCall { callee, args } => {
                self.compile_optional_call(callee, args, dst)?;
            }
            Expr::Null => {
                self.chunk.emit(Op::LoadNull(dst));
            }
            Expr::Undefined => {
                self.chunk.emit(Op::LoadUndef(dst));
            }
            Expr::Bool(val) => {
                self.chunk.emit(Op::LoadBool { dst, val: *val });
            }
            Expr::Number(n) => {
                let val = Value::from_f64(*n);
                if let Value::Int(i) = val {
                    self.chunk.emit(Op::LoadInt { dst, val: i });
                } else {
                    let idx = self.chunk.add_const(val);
                    self.chunk.emit(Op::LoadConst { dst, idx });
                }
            }
            Expr::StrUnits(units) => {
                let sid = self.heap.intern_units(units);
                let idx = self.chunk.add_const(Value::Str(sid));
                self.chunk.emit(Op::LoadConst { dst, idx });
            }
            Expr::Str(s) => {
                let sid = self.heap.intern(s);
                let idx = self.chunk.add_const(Value::Str(sid));
                self.chunk.emit(Op::LoadConst { dst, idx });
            }
            Expr::Ident(name) => self.load_ident_into(name, dst),
            Expr::This => {
                self.chunk.emit(Op::LoadThis(dst));
            }
            Expr::NewTarget => {
                self.chunk.emit(Op::LoadNewTarget(dst));
            }
            Expr::Unary { op, expr } => self.compile_unary(*op, expr, dst)?,
            Expr::Binary { op, lhs, rhs } => self.compile_binary(*op, lhs, rhs, dst)?,
            Expr::Logical { op, lhs, rhs } => self.compile_logical(*op, lhs, rhs, dst)?,
            Expr::Assign { target, op, value } => self.compile_assign(target, *op, value, dst)?,
            Expr::Update {
                target,
                increment,
                prefix,
            } => self.compile_update(target, *increment, *prefix, dst)?,
            Expr::Conditional {
                cond,
                then_expr,
                else_expr,
            } => self.compile_conditional(cond, then_expr, else_expr, dst)?,
            Expr::Call { callee, args } => self.compile_call(callee, args, dst)?,
            Expr::New { callee, args } => self.compile_new(callee, args, dst)?,
            Expr::SuperCall { args } => self.compile_super_call(args, dst)?,
            Expr::SuperMember { prop } => self.compile_super_member(prop, dst)?,
            Expr::Member { object, prop } => {
                let obj_reg = self.alloc_temp();
                self.compile_object_base(object, obj_reg)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                self.chunk.emit(Op::GetProp {
                    dst,
                    obj: obj_reg,
                    key,
                    ic,
                });
            }
            Expr::Index { object, index } => {
                let obj_reg = self.alloc_temp();
                let idx_reg = self.alloc_temp();
                self.compile_object_base(object, obj_reg)?;
                // ES2020 §13.3: an optional chain that short-circuited also
                // skips the index expression of a following plain member.
                let skip = self.begin_chain_guard_skip(object);
                self.compile_expr_into(index, idx_reg)?;
                self.chunk.emit(Op::GetIndex {
                    dst,
                    obj: obj_reg,
                    idx: idx_reg,
                });
                self.end_chain_guard_skip(skip, dst);
            }
            Expr::Await(inner) => self.compile_await(inner, dst)?,
            Expr::Array(items) => {
                // ES2020 §12.2.1: elements are evaluated in source order, with
                // each spread expanded where it appears.
                let mut segment: Vec<&Expr> = Vec::new();
                let mut started = false;
                for item in items {
                    if let Expr::Spread(inner) = item {
                        if !segment.is_empty() {
                            let count = segment.len() as u16;
                            let first = self.alloc_consecutive(count);
                            for (index, element) in segment.drain(..).enumerate() {
                                self.compile_expr_into(element, first + index as u16)?;
                            }
                            if started {
                                let temp = self.alloc_temp();
                                self.chunk.emit(Op::NewArray {
                                    dst: temp,
                                    start: first,
                                    count,
                                });
                                self.chunk.emit(Op::AppendArray { dst, src: temp });
                            } else {
                                self.chunk.emit(Op::NewArray {
                                    dst,
                                    start: first,
                                    count,
                                });
                                started = true;
                            }
                        }
                        let source = self.alloc_temp();
                        self.compile_strict_ref(inner, source)?;
                        if !started {
                            self.chunk.emit(Op::NewArray {
                                dst,
                                start: source,
                                count: 0,
                            });
                            started = true;
                        }
                        self.chunk.emit(Op::SpreadIter { dst, src: source });
                    } else {
                        segment.push(item);
                    }
                }
                if !segment.is_empty() {
                    let count = segment.len() as u16;
                    let first = self.alloc_consecutive(count);
                    for (index, element) in segment.drain(..).enumerate() {
                        self.compile_expr_into(element, first + index as u16)?;
                    }
                    if started {
                        let temp = self.alloc_temp();
                        self.chunk.emit(Op::NewArray {
                            dst: temp,
                            start: first,
                            count,
                        });
                        self.chunk.emit(Op::AppendArray { dst, src: temp });
                    } else {
                        self.chunk.emit(Op::NewArray {
                            dst,
                            start: first,
                            count,
                        });
                        started = true;
                    }
                }
                if !started {
                    self.chunk.emit(Op::NewArray {
                        dst,
                        start: 0,
                        count: 0,
                    });
                }
            }
            Expr::Object(entries) => {
                self.chunk.emit(Op::NewObject(dst));
                let val_reg = self.alloc_temp();
                for (k, v) in entries {
                    if k == "\u{0}computed" {
                        let Expr::ObjectComputed { key, value } = v else {
                            continue;
                        };
                        let key_reg = self.alloc_temp();
                        self.compile_expr_into(key, key_reg)?;
                        let val_reg = self.alloc_temp();
                        self.compile_expr_into(value, val_reg)?;
                        self.chunk.emit(Op::SetComputedProp {
                            obj: dst,
                            key: key_reg,
                            val: val_reg,
                        });
                        continue;
                    }
                    if k == "\u{0}spread" {
                        self.compile_strict_ref(v, val_reg)?;
                        self.chunk.emit(Op::SpreadObject { dst, src: val_reg });
                        continue;
                    } else {
                        self.compile_expr_into(v, val_reg)?;
                    }
                    if let Some(name) = k.strip_prefix("\u{0}get:") {
                        let key = self.heap.intern(name);
                        self.chunk.emit(Op::SetAccessor {
                            obj: dst,
                            key,
                            src: val_reg,
                            is_get: true,
                        });
                        continue;
                    }
                    if let Some(name) = k.strip_prefix("\u{0}set:") {
                        let key = self.heap.intern(name);
                        self.chunk.emit(Op::SetAccessor {
                            obj: dst,
                            key,
                            src: val_reg,
                            is_get: false,
                        });
                        continue;
                    }
                    let key = self.heap.intern(k);
                    let ic = self.chunk.alloc_ic();
                    self.chunk.emit(Op::SetProp {
                        obj: dst,
                        key,
                        val: val_reg,
                        ic,
                    });
                }
            }
            Expr::Func(func) => {
                let func_id = self.compile_function_ast(func)?;
                self.chunk.emit(Op::MakeClosure { dst, func: func_id });
            }
        }
        self.next_temp = saved;
        Ok(())
    }

    /// ECMA-262 §6.2.3: comparison/logical operands are strict references,
    /// but locals must still resolve through their register slot.
    pub(super) fn compile_strict_ref(&mut self, expr: &Expr, dst: u16) -> Result<(), VmError> {
        if let Expr::Ident(name) = expr {
            let sid = self.heap.intern(name);
            let is_arguments = sid == self.heap.intern("arguments");
            if !self.top_level
                && (!self.uses_env || (is_arguments && !self.arguments_rebound))
                && let Some(&register) = self.locals.get(&sid)
            {
                if register != dst {
                    self.chunk.emit(Op::Move { dst, src: register });
                }
                return Ok(());
            }
            self.chunk.emit(Op::GetGlobalStrict { dst, name: sid });
            return Ok(());
        }
        self.compile_expr_into(expr, dst)
    }

    fn compile_binary(
        &mut self,
        op: BinOp,
        lhs: &Expr,
        rhs: &Expr,
        dst: u16,
    ) -> Result<(), VmError> {
        if let Some(val) = integer_literal(rhs)
            && let Some(fused) = fused_op(op, val)
        {
            let l = self.alloc_temp();
            if matches!(op, BinOp::Add) {
                self.compile_strict_ref(lhs, l)?;
            } else {
                self.compile_expr_into(lhs, l)?;
            }
            self.chunk.emit(fused.with_dst_lhs(dst, l));
            return Ok(());
        }
        let l = self.alloc_temp();
        let r = self.alloc_temp();
        if matches!(op, BinOp::StrictEq | BinOp::StrictNe | BinOp::Add) {
            self.compile_strict_ref(lhs, l)?;
            self.compile_strict_ref(rhs, r)?;
        } else {
            self.compile_expr_into(lhs, l)?;
            self.compile_expr_into(rhs, r)?;
        }
        let instr = match op {
            BinOp::Add => Op::Add {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Sub => Op::Sub {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Mul => Op::Mul {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Div => Op::Div {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Mod => Op::Mod {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Pow => Op::Pow {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::BitAnd => Op::BitAnd {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::BitOr => Op::BitOr {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::BitXor => Op::BitXor {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Shl => Op::Shl {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Shr => Op::Shr {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Ushr => Op::Ushr {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Eq => Op::Eq {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::StrictEq => Op::StrictEq {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Ne => Op::Ne {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::StrictNe => Op::StrictNe {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Lt => Op::Lt {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Le => Op::Le {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Gt => Op::Gt {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::Ge => Op::Ge {
                dst,
                lhs: l,
                rhs: r,
            },
            BinOp::In => Op::HasProp {
                dst,
                key: l,
                obj: r,
            },
            BinOp::InstanceOf => Op::InstanceOf {
                dst,
                lhs: l,
                rhs: r,
            },
        };
        self.chunk.emit(instr);
        Ok(())
    }
}
