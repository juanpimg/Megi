//! Owned bytecode prototype for the number-only subset of the native engine.
//!
//! The parser (ECMA-262 §12) produces an owned AST; this module lowers its
//! straight-line `var`/literal/identifier/`+ - *`/assignment fragment to an
//! instruction stream with no references or lifetimes. The VM executes that
//! stream over a `Vec<f64>` slot table.

use crate::{BinaryOp, Expr, Program, Stmt, Value, parse_program};

/// One stack-machine instruction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Push a number literal.
    LoadConst(f64),
    /// Push a slot's current value.
    LoadSlot(u32),
    /// Pop a value and write it to a slot (ECMA-262 §13.15.2).
    StoreSlot(u32),
    /// Pop two values and push their sum.
    Add,
    /// Pop two values and push their difference.
    Sub,
    /// Pop two values and push their product.
    Mul,
    /// Pop two values and push `1.0` when left is less than right, else `0.0`.
    Lt,
    /// Pop two values and push `1.0` when left is less or equal, else `0.0`.
    Le,
    /// Pop two values and push `1.0` when left is greater than right, else `0.0`.
    Gt,
    /// Pop two values and push `1.0` when left is greater or equal, else `0.0`.
    Ge,
    /// Jump to an absolute instruction index (ECMA-262 §13.7.4.3).
    Jump(usize),
    /// Pop a condition and jump to an absolute index when it is falsy.
    JumpIfFalse(usize),
    /// Stop execution; the top of the stack is the result.
    Halt,
}

/// An owned, lifetime-free program ready for execution.
#[derive(Clone, Debug, PartialEq)]
pub struct BytecodeProgram {
    /// Instruction stream, always terminated by [`Op::Halt`].
    pub ops: Vec<Op>,
    /// Number of `f64` slots the VM allocates.
    pub slots: u32,
}

#[derive(Default)]
struct Compiler {
    ops: Vec<Op>,
    names: Vec<String>,
}

impl Compiler {
    /// Return the slot for `name`, allocating a new one on first use.
    fn slot(&mut self, name: &str) -> u32 {
        if let Some(index) = self.names.iter().position(|slot| slot == name) {
            return index as u32;
        }
        let index = self.names.len() as u32;
        self.names.push(name.to_owned());
        index
    }

    /// Return the slot for an identifier that must already be declared.
    fn known_slot(&self, name: &str) -> Result<u32, String> {
        self.names
            .iter()
            .position(|slot| slot == name)
            .map(|index| index as u32)
            .ok_or_else(|| format!("unknown identifier `{name}`"))
    }

    fn statement(&mut self, stmt: &Stmt) -> Result<(), String> {
        match stmt {
            Stmt::Empty => Ok(()),
            Stmt::Block(body) => {
                for stmt in body {
                    self.statement(stmt)?;
                }
                Ok(())
            }
            Stmt::Var(declarations) => {
                for (name, initializer) in declarations {
                    let slot = self.slot(name);
                    if let Some(value) = initializer {
                        self.expression(value)?;
                        self.ops.push(Op::StoreSlot(slot));
                    }
                }
                Ok(())
            }
            Stmt::Expr(expr) => self.expression(expr),
            Stmt::For(init, test, update, body) => {
                if let Some(init) = init {
                    self.statement(init)?;
                }
                let loop_start = self.ops.len();
                let exit_patch = if let Some(test) = test {
                    self.expression(test)?;
                    let index = self.ops.len();
                    self.ops.push(Op::JumpIfFalse(usize::MAX));
                    Some(index)
                } else {
                    None
                };
                self.statement(body)?;
                if let Some(update) = update {
                    self.expression(update)?;
                }
                self.ops.push(Op::Jump(loop_start));
                if let Some(index) = exit_patch {
                    self.ops[index] = Op::JumpIfFalse(self.ops.len());
                }
                Ok(())
            }
            unsupported => Err(format!("unsupported statement {unsupported:?}")),
        }
    }

    fn expression(&mut self, expr: &Expr) -> Result<(), String> {
        match expr {
            Expr::Literal(Value::Number(number)) => {
                self.ops.push(Op::LoadConst(*number));
                Ok(())
            }
            Expr::Literal(value) => Err(format!("unsupported literal {value:?}")),
            Expr::Ident(name) => {
                let slot = self.known_slot(name)?;
                self.ops.push(Op::LoadSlot(slot));
                Ok(())
            }
            Expr::Binary(left, operator, right) => {
                let op = match operator {
                    BinaryOp::Add => Op::Add,
                    BinaryOp::Sub => Op::Sub,
                    BinaryOp::Mul => Op::Mul,
                    BinaryOp::Lt => Op::Lt,
                    BinaryOp::Le => Op::Le,
                    BinaryOp::Gt => Op::Gt,
                    BinaryOp::Ge => Op::Ge,
                    unsupported => {
                        return Err(format!("unsupported binary operator {unsupported:?}"));
                    }
                };
                self.expression(left)?;
                self.expression(right)?;
                self.ops.push(op);
                Ok(())
            }
            Expr::Assign(target, value) => {
                let Expr::Ident(name) = target.as_ref() else {
                    return Err(format!("unsupported assignment target {target:?}"));
                };
                let slot = self.slot(name);
                self.expression(value)?;
                self.ops.push(Op::StoreSlot(slot));
                // An assignment expression evaluates to the stored value.
                self.ops.push(Op::LoadSlot(slot));
                Ok(())
            }
            unsupported => Err(format!("unsupported expression {unsupported:?}")),
        }
    }
}

/// Compile a straight-line number program into owned bytecode.
///
/// Supports `var` declarations, number literals, identifiers, `+`, `-`, `*`
/// and assignment to identifiers. Everything else returns an `Err` naming the
/// unsupported construct (or an unknown identifier).
pub fn compile_number_program(source: &str) -> Result<BytecodeProgram, String> {
    let Program { body } = parse_program(source)
        .map_err(|error| format!("{} at offset {}", error.message, error.offset))?;
    let mut compiler = Compiler::default();
    for stmt in &body {
        compiler.statement(stmt)?;
    }
    compiler.ops.push(Op::Halt);
    Ok(BytecodeProgram {
        ops: compiler.ops,
        slots: compiler.names.len() as u32,
    })
}

fn apply_binary(stack: &mut Vec<f64>, operation: impl Fn(f64, f64) -> f64) {
    let right = stack.pop().unwrap_or(0.0);
    let left = stack.pop().unwrap_or(0.0);
    stack.push(operation(left, right));
}

/// Upper bound on executed instructions, so malformed loops always terminate.
const MAX_STEPS: usize = 1_000_000;

/// Execute a compiled program and return the last value it produced.
pub fn run_number_program(program: &BytecodeProgram) -> f64 {
    let mut slots = vec![0.0; program.slots as usize];
    let mut stack: Vec<f64> = Vec::new();
    let mut pc = 0usize;
    let mut steps = 0usize;
    while pc < program.ops.len() && steps < MAX_STEPS {
        steps += 1;
        match program.ops[pc] {
            Op::LoadConst(number) => {
                stack.push(number);
                pc += 1;
            }
            Op::LoadSlot(slot) => {
                if let Some(value) = slots.get(slot as usize) {
                    stack.push(*value);
                }
                pc += 1;
            }
            Op::StoreSlot(slot) => {
                if let Some(value) = stack.pop()
                    && let Some(target) = slots.get_mut(slot as usize)
                {
                    *target = value;
                }
                pc += 1;
            }
            Op::Add => {
                apply_binary(&mut stack, |left, right| left + right);
                pc += 1;
            }
            Op::Sub => {
                apply_binary(&mut stack, |left, right| left - right);
                pc += 1;
            }
            Op::Mul => {
                apply_binary(&mut stack, |left, right| left * right);
                pc += 1;
            }
            Op::Lt => {
                apply_binary(&mut stack, |left, right| f64::from(left < right));
                pc += 1;
            }
            Op::Le => {
                apply_binary(&mut stack, |left, right| f64::from(left <= right));
                pc += 1;
            }
            Op::Gt => {
                apply_binary(&mut stack, |left, right| f64::from(left > right));
                pc += 1;
            }
            Op::Ge => {
                apply_binary(&mut stack, |left, right| f64::from(left >= right));
                pc += 1;
            }
            Op::Jump(target) => pc = target,
            Op::JumpIfFalse(target) => {
                let condition = stack.pop().unwrap_or(0.0);
                pc = if condition == 0.0 || condition.is_nan() {
                    target
                } else {
                    pc + 1
                };
            }
            Op::Halt => break,
        }
    }
    stack.pop().unwrap_or(0.0)
}
