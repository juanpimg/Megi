//! Expression evaluation and runtime operations.

use super::*;

impl Interpreter {
    pub(super) fn evaluate(&mut self, expr: &Expr, env: u32) -> Result<Value, JsError> {
        self.charge()?;
        match expr {
            Expr::Literal(value) => Ok(value.clone()),
            Expr::Ident(name) => Ok(self.lookup(env, name).unwrap_or(Value::Undefined)),
            Expr::Assign(target, value) => {
                let value = self.evaluate(value, env)?;
                match target.as_ref() {
                    Expr::Ident(name) => self.assign_or_declare(self.globals, name, value.clone()),
                    Expr::Member(object, property) => {
                        let object = self.evaluate(object, env)?;
                        self.set_member(object, property, value.clone())?;
                    }
                    Expr::Index(object, property) => {
                        let object = self.evaluate(object, env)?;
                        let property = self.evaluate(property, env)?.to_js_string();
                        self.set_member(object, &property, value.clone())?;
                    }
                    _ => return Err(JsError::Runtime("invalid assignment target".into())),
                }
                Ok(value)
            }
            Expr::This => Ok(self.current_this.clone()),
            Expr::Regex(source, flags) => Ok(Value::Regex(source.clone(), flags.clone())),
            Expr::New(callee, args) => {
                let callee = self.evaluate(callee, env)?;
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    values.push(self.evaluate(arg, env)?);
                }
                let object = self.new_object(None);
                let saved = std::mem::replace(&mut self.current_this, Value::Object(object));
                let result = self.call(callee, Value::Object(object), &values);
                self.current_this = saved;
                match result? {
                    Value::Promise(handle) => Ok(Value::Promise(handle)),
                    _ => Ok(Value::Object(object)),
                }
            }
            Expr::Unary(op, operand) => {
                let value = self.evaluate(operand, env)?;
                Ok(match op {
                    UnaryOp::Neg => Value::Number(-value.to_number()),
                    UnaryOp::Not => Value::Bool(!value.is_truthy()),
                    UnaryOp::Typeof => Value::String(value.type_of().into()),
                    UnaryOp::Void => Value::Undefined,
                    UnaryOp::Delete => Value::Bool(true),
                })
            }
            Expr::Binary(left, op, right) => self.binary(left, *op, right, env),
            Expr::Conditional(test, consequent, alternate) => {
                if self.evaluate(test, env)?.is_truthy() {
                    self.evaluate(consequent, env)
                } else {
                    self.evaluate(alternate, env)
                }
            }
            Expr::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.evaluate(item, env)?);
                }
                Ok(Value::Object(self.new_object(Some(values))))
            }
            Expr::Object(items) => {
                let object = self.new_object(None);
                for (key, value) in items {
                    let value = self.evaluate(value, env)?;
                    self.objects[object as usize].set(key.clone(), value);
                }
                Ok(Value::Object(object))
            }
            Expr::Function(name, params, body) => {
                self.make_function(name.clone(), params.clone(), body.clone(), env)
            }
            Expr::Member(object, property) => {
                let object = self.evaluate(object, env)?;
                self.member(object, property)
            }
            Expr::Index(object, property) => {
                let object = self.evaluate(object, env)?;
                let property = self.evaluate(property, env)?.to_js_string();
                self.member(object, &property)
            }
            Expr::Call(callee, args) => {
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    values.push(self.evaluate(arg, env)?);
                }
                match callee.as_ref() {
                    Expr::Member(object, property) => {
                        let this_value = self.evaluate(object, env)?;
                        let function = self.member(this_value.clone(), property)?;
                        self.call(function, this_value, &values)
                    }
                    Expr::Index(object, property) => {
                        let this_value = self.evaluate(object, env)?;
                        let property = self.evaluate(property, env)?.to_js_string();
                        let function = self.member(this_value.clone(), &property)?;
                        self.call(function, this_value, &values)
                    }
                    _ => {
                        let function = self.evaluate(callee, env)?;
                        self.call(function, Value::Undefined, &values)
                    }
                }
            }
        }
    }

    pub(super) fn member(&mut self, object: Value, property: &str) -> Result<Value, JsError> {
        match object {
            Value::Object(id) => {
                let slot = &self.objects[id as usize];
                let builtin = if slot.array.is_some() {
                    match property {
                        "join" => Some(50),
                        "push" => Some(51),
                        "pop" => Some(52),
                        "indexOf" => Some(53),
                        "forEach" => Some(54),
                        "map" => Some(55),
                        "filter" => Some(56),
                        "some" => Some(57),
                        "every" => Some(58),
                        "reduce" => Some(59),
                        _ => None,
                    }
                } else {
                    None
                };
                Ok(builtin
                    .map(Value::Native)
                    .or_else(|| slot.get(property))
                    .unwrap_or(Value::Undefined))
            }
            Value::String(text) => Ok(match property {
                "length" => Value::Number(text.chars().count() as f64),
                "charAt" => Value::Native(60),
                "charCodeAt" => Value::Native(61),
                "indexOf" => Value::Native(62),
                "slice" => Value::Native(63),
                "split" => Value::Native(64),
                "substring" => Value::Native(65),
                "toLowerCase" => Value::Native(66),
                "toUpperCase" => Value::Native(67),
                "trim" => Value::Native(68),
                "startsWith" => Value::Native(69),
                "endsWith" => Value::Native(70),
                "includes" => Value::Native(71),
                "replace" => Value::Native(72),
                _ => Value::Undefined,
            }),
            Value::Native(0) => Ok(match property {
                "log" => Value::Native(20),
                "info" => Value::Native(21),
                "warn" => Value::Native(22),
                "error" => Value::Native(23),
                _ => Value::Undefined,
            }),
            Value::Native(1) => Ok(match property {
                "floor" => Value::Native(10),
                "ceil" => Value::Native(11),
                "round" => Value::Native(12),
                "max" => Value::Native(13),
                "min" => Value::Native(14),
                "PI" => Value::Number(std::f64::consts::PI),
                _ => Value::Undefined,
            }),
            Value::Native(6) => Ok(match property {
                "keys" => Value::Native(40),
                "assign" => Value::Native(41),
                "defineProperty" => Value::Native(42),
                "getOwnPropertyNames" => Value::Native(43),
                _ => Value::Undefined,
            }),
            Value::Native(7) => Ok(match property {
                "isArray" => Value::Native(44),
                _ => Value::Undefined,
            }),
            Value::Native(8) => Ok(match property {
                "stringify" => Value::Native(45),
                "parse" => Value::Native(46),
                _ => Value::Undefined,
            }),
            Value::Native(80) => Ok(match property {
                "resolve" => Value::Native(81),
                "reject" => Value::Native(82),
                "all" => Value::Native(83),
                "race" => Value::Native(84),
                _ => Value::Undefined,
            }),
            Value::Function(_, _) | Value::Bound(_, _, _) | Value::Native(_) => {
                Ok(match property {
                    "call" => Value::Native(73),
                    "apply" => Value::Native(74),
                    "bind" => Value::Native(75),
                    _ => Value::Undefined,
                })
            }
            Value::Promise(_) => Ok(match property {
                "then" => Value::Native(85),
                "catch" => Value::Native(86),
                "finally" => Value::Native(87),
                _ => Value::Undefined,
            }),
            Value::Regex(_, _) if property == "test" => Ok(Value::Native(30)),
            _ => Ok(Value::Undefined),
        }
    }

    pub(super) fn set_member(
        &mut self,
        object: Value,
        property: &str,
        value: Value,
    ) -> Result<(), JsError> {
        match object {
            Value::Object(id) => {
                let object = self
                    .objects
                    .get_mut(id as usize)
                    .ok_or_else(|| JsError::Internal("bad object handle".into()))?;
                object.set(property.to_owned(), value);
                Ok(())
            }
            _ => Err(JsError::Runtime(format!(
                "cannot set property {property} of {}",
                object.type_of()
            ))),
        }
    }

    pub(super) fn binary(
        &mut self,
        left: &Expr,
        op: BinaryOp,
        right: &Expr,
        env: u32,
    ) -> Result<Value, JsError> {
        if op == BinaryOp::And {
            let left = self.evaluate(left, env)?;
            return if left.is_truthy() {
                self.evaluate(right, env)
            } else {
                Ok(left)
            };
        }
        if op == BinaryOp::Or {
            let left = self.evaluate(left, env)?;
            return if left.is_truthy() {
                Ok(left)
            } else {
                self.evaluate(right, env)
            };
        }
        let left = self.evaluate(left, env)?;
        let right = self.evaluate(right, env)?;
        Ok(match op {
            BinaryOp::Add => match (&left, &right) {
                (Value::String(a), _) => Value::String(format!("{a}{}", right.to_js_string())),
                (_, Value::String(b)) => Value::String(format!("{}{b}", left.to_js_string())),
                _ => Value::Number(left.to_number() + right.to_number()),
            },
            BinaryOp::Sub => Value::Number(left.to_number() - right.to_number()),
            BinaryOp::Mul => Value::Number(left.to_number() * right.to_number()),
            BinaryOp::Div => Value::Number(left.to_number() / right.to_number()),
            BinaryOp::Rem => Value::Number(left.to_number() % right.to_number()),
            BinaryOp::StrictEq => Value::Bool(strict_equal(&left, &right)),
            BinaryOp::NotEq => Value::Bool(!loose_equal(&left, &right)),
            BinaryOp::StrictNotEq => Value::Bool(!strict_equal(&left, &right)),
            BinaryOp::Eq => Value::Bool(loose_equal(&left, &right)),
            BinaryOp::Lt => Value::Bool(compare(&left, &right, |a, b| a < b, |a, b| a < b)),
            BinaryOp::Le => Value::Bool(compare(&left, &right, |a, b| a <= b, |a, b| a <= b)),
            BinaryOp::Gt => Value::Bool(compare(&left, &right, |a, b| a > b, |a, b| a > b)),
            BinaryOp::Ge => Value::Bool(compare(&left, &right, |a, b| a >= b, |a, b| a >= b)),
            BinaryOp::BitOr => {
                Value::Number((left.to_number() as i64 | right.to_number() as i64) as f64)
            }
            BinaryOp::BitXor => {
                Value::Number((left.to_number() as i64 ^ right.to_number() as i64) as f64)
            }
            BinaryOp::BitAnd => {
                Value::Number((left.to_number() as i64 & right.to_number() as i64) as f64)
            }
            BinaryOp::Shl => {
                Value::Number(((left.to_number() as i64) << (right.to_number() as u32 & 63)) as f64)
            }
            BinaryOp::Shr => {
                Value::Number(((left.to_number() as i64) >> (right.to_number() as u32 & 63)) as f64)
            }
            BinaryOp::In => Value::Bool(false),
            BinaryOp::Instanceof => Value::Bool(false),
            BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
        })
    }

    pub(super) fn call(
        &mut self,
        callee: Value,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        match callee {
            Value::Bound(target, bound_this, bound_args) => {
                let mut all = bound_args;
                all.extend_from_slice(args);
                self.call(*target, *bound_this, &all)
            }
            Value::Function(index, captured) => {
                if self.budget.recursion_limit == 0 {
                    return Err(JsError::Budget("recursion_limit"));
                }
                self.budget.recursion_limit -= 1;
                let function = self
                    .functions
                    .get(index as usize)
                    .cloned()
                    .ok_or_else(|| JsError::Internal("bad function handle".into()))?;
                let env = self.new_env(Some(captured));
                for (position, param) in function.params.iter().enumerate() {
                    self.declare(
                        env,
                        param.clone(),
                        args.get(position).cloned().unwrap_or(Value::Undefined),
                    );
                }
                let saved_this = std::mem::replace(&mut self.current_this, this);
                let result = self.execute_block(&function.body, env);
                self.current_this = saved_this;
                self.budget.recursion_limit += 1;
                Ok(match result? {
                    Flow::Return(value) => value,
                    Flow::Throw(value) => return Err(JsError::Runtime(value.to_js_string())),
                    _ => Value::Undefined,
                })
            }
            Value::Native(id) => self.call_native(id, this, args),
            _ => Err(JsError::Runtime(format!(
                "{} is not a function",
                callee.type_of()
            ))),
        }
    }

    pub(super) fn call_native(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        if (80..=90).contains(&id) {
            return self.promise_builtin(id, this, args);
        }
        if (40..=75).contains(&id) || matches!(id, 9 | 76..=79) {
            return self.builtin(id, this, args);
        }
        Ok(match id {
            30 => {
                let (source, flags) = match this {
                    Value::Regex(source, flags) => (source, flags),
                    _ => (String::new(), String::new()),
                };
                Value::Bool(crate::value::regex_test(
                    &source,
                    &flags,
                    &arg(0).to_js_string(),
                ))
            }
            0 | 20 | 21 | 22 | 23 => {
                self.console.push(
                    args.iter()
                        .map(Value::to_js_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
                Value::Undefined
            }
            10 => Value::Number(arg(0).to_number().floor()),
            11 => Value::Number(arg(0).to_number().ceil()),
            12 => Value::Number(arg(0).to_number().round()),
            13 => Value::Number(
                args.iter()
                    .map(Value::to_number)
                    .fold(f64::NEG_INFINITY, f64::max),
            ),
            14 => Value::Number(
                args.iter()
                    .map(Value::to_number)
                    .fold(f64::INFINITY, f64::min),
            ),
            2 => {
                let text = arg(0).to_js_string();
                let radix = arg(1).to_number() as u32;
                let digits = if radix == 0 || radix == 10 {
                    text.trim().parse::<f64>().unwrap_or(f64::NAN)
                } else {
                    i64::from_str_radix(text.trim(), radix)
                        .map(|v| v as f64)
                        .unwrap_or(f64::NAN)
                };
                Value::Number(digits)
            }
            3 => Value::Number(arg(0).to_number()),
            4 => Value::String(arg(0).to_js_string()),
            5 => Value::Bool(arg(0).is_truthy()),
            _ => Value::Undefined,
        })
    }
}

impl Flow {
    pub(super) fn with_value(self, value: Value) -> Self {
        match self {
            Flow::Normal => Flow::Value(value),
            other => other,
        }
    }
}

fn strict_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Undefined, Value::Undefined)
        | (Value::Null, Value::Null)
        | (Value::Undefined, Value::Null)
        | (Value::Null, Value::Undefined) => true,
        _ => false,
    }
}

fn loose_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Undefined, Value::Undefined)
        | (Value::Null, Value::Null)
        | (Value::Undefined, Value::Null)
        | (Value::Null, Value::Undefined) => true,
        (
            Value::Number(_) | Value::String(_) | Value::Bool(_),
            Value::Number(_) | Value::String(_) | Value::Bool(_),
        ) => left.to_number() == right.to_number(),
        _ => strict_equal(left, right),
    }
}

fn compare<F: Fn(f64, f64) -> bool, S: Fn(&str, &str) -> bool>(
    left: &Value,
    right: &Value,
    numbers: F,
    strings: S,
) -> bool {
    match (left, right) {
        (Value::String(a), Value::String(b)) => strings(a, b),
        _ => numbers(left.to_number(), right.to_number()),
    }
}
