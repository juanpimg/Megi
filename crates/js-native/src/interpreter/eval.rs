//! Expression evaluation and runtime operations.
use super::native::{compare, loose_equal, strict_equal};

use super::*;

impl Interpreter {
    pub(super) fn evaluate(&mut self, expr: &Expr, env: u32) -> Result<Value, JsError> {
        // Budget is charged per loop iteration in `charge_loop`, not per AST
        // node. Charging every node made the hot path ~7x slower than Boa.
        match expr {
            Expr::Spread(_) => Ok(Value::Undefined),
            Expr::Literal(value) => Ok(value.clone()),
            Expr::Ident(name) => {
                if name == "super" {
                    return Ok(self.super_object());
                }
                Ok(self.lookup(env, name).unwrap_or(Value::Undefined))
            }
            Expr::Assign(target, value) => {
                let value = self.evaluate(value, env)?;
                // ECMA-262 §13.15.5: `[a, b] = iterable` destructures by index.
                if let Expr::Array(items) = target.as_ref() {
                    let values = self.iterable_values(&value);
                    for (index, item) in items.iter().enumerate() {
                        let assigned = values.get(index).cloned().unwrap_or(Value::Undefined);
                        self.assign_target(item, assigned, env)?;
                    }
                } else {
                    self.assign_target(target, value.clone(), env)?;
                }
                Ok(value)
            }
            Expr::Await(expr) => {
                let value = self.evaluate(expr, env)?;
                match value {
                    Value::Promise(handle) => {
                        let slot = &self.promises[handle as usize];
                        match slot.state {
                            PromiseState::Fulfilled => Ok(slot.value.clone()),
                            PromiseState::Rejected => {
                                Err(JsError::Runtime(slot.value.to_js_string()))
                            }
                            PromiseState::Pending => Ok(Value::Undefined),
                        }
                    }
                    value => Ok(value),
                }
            }
            Expr::This => Ok(self.current_this.clone()),
            Expr::Regex(source, flags) => Ok(Value::Regex(source.clone(), flags.clone())),
            Expr::Class(superclass, items) => self.eval_class(superclass, items, env),
            Expr::New(callee, args) => {
                let constructor_name = match callee.as_ref() {
                    Expr::Ident(name) => name.clone(),
                    Expr::Member(_, property) => property.clone(),
                    _ => String::new(),
                };
                let callee = self.evaluate(callee, env)?;
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    values.push(self.evaluate(arg, env)?);
                }
                let native_constructor = match callee {
                    Value::Native(id) => Some(id),
                    _ => None,
                };
                let prototype = match callee {
                    Value::Function(id, _) => {
                        match self.functions[id as usize].properties.get("prototype") {
                            Some(Value::Object(id)) => Some(*id),
                            _ => None,
                        }
                    }
                    // ECMA-262 §10.2.2: `new Error()` inherits from
                    // `Error.prototype` like any other constructor.
                    Value::Native(id) => self.native_prototypes.get(&id).copied(),
                    _ => None,
                };
                let object = self.new_prototype_object(prototype);
                let saved = std::mem::replace(&mut self.current_this, Value::Object(object));
                let result = self.call(callee, Value::Object(object), &values);
                self.current_this = saved;
                let result = result.map_err(|error| {
                    if constructor_name.is_empty() {
                        error
                    } else {
                        error.at_property(&constructor_name)
                    }
                })?;
                let handle = match result {
                    Value::Promise(handle) => return Ok(Value::Promise(handle)),
                    Value::Object(handle) => handle,
                    _ => object,
                };
                if let Some(id) = native_constructor {
                    match id {
                        400 => {
                            self.set_property(handle, "observe", Value::Native(401))?;
                            self.set_property(handle, "disconnect", Value::Native(402))?;
                            self.set_property(handle, "takeRecords", Value::Native(403))?;
                        }
                        420 => {
                            self.set_property(handle, "postMessage", Value::Native(421))?;
                        }
                        _ => {}
                    }
                }
                Ok(Value::Object(handle))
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
            // ECMA-262 §13.16: every item runs, the last value is the result.
            Expr::Sequence(items) => {
                let mut last = Value::Undefined;
                for item in items {
                    last = self.evaluate(item, env)?;
                }
                Ok(last)
            }
            Expr::Array(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    if let Expr::Spread(inner) = item {
                        let value = self.evaluate(inner, env)?;
                        // ECMA-262 §7.4.7: spreading a non-iterable is a TypeError.
                        if !self.is_iterable(&value) {
                            return Err(JsError::Thrown(self.type_error("object is not iterable")));
                        }
                        values.extend(self.iterable_values(&value));
                    } else {
                        values.push(self.evaluate(item, env)?);
                    }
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
            Expr::Function(name, params, body, is_async) => {
                self.make_function(name.clone(), params.clone(), body.clone(), env, *is_async)
            }
            Expr::Member(object, property) => {
                let object = self.evaluate(object, env)?;
                self.member(object, property)
            }
            Expr::Index(object, property) => {
                let object = self.evaluate(object, env)?;
                let property = self.evaluate(property, env)?;
                self.member_value(object, property)
            }
            Expr::Call(callee, args) => {
                let mut values = Vec::with_capacity(args.len());
                for arg in args {
                    // ECMA-262 §13.3.8: spread arguments expand in place.
                    if let Expr::Spread(inner) = arg {
                        let value = self.evaluate(inner, env)?;
                        values.extend(self.iterable_values(&value));
                    } else {
                        values.push(self.evaluate(arg, env)?);
                    }
                }
                match callee.as_ref() {
                    Expr::Member(object, property) => {
                        let is_super =
                            matches!(object.as_ref(), Expr::Ident(name) if name == "super");
                        let this_value = self.evaluate(object, env)?;
                        let function = self.member(this_value.clone(), property)?;
                        let receiver = if is_super {
                            self.current_this.clone()
                        } else {
                            this_value
                        };
                        self.call(function, receiver, &values)
                            .map_err(|error| error.at_property(property))
                    }
                    Expr::Index(object, property) => {
                        let this_value = self.evaluate(object, env)?;
                        let property = self.evaluate(property, env)?;
                        let name = property.to_js_string();
                        let function = self.member_value(this_value.clone(), property)?;
                        self.call(function, this_value, &values)
                            .map_err(|error| error.at_property(&name))
                    }
                    Expr::Ident(name) if name == "super" => {
                        // ECMA-262 §15.7.1: `super(...)` runs the parent
                        // constructor with the instance being built as `this`.
                        // `super_object()` is `X.prototype`, so the parent
                        // constructor is its prototype's `constructor`.
                        let prototype = self.super_object();
                        let parent = match prototype {
                            Value::Object(handle) => self.objects[handle as usize]
                                .prototype
                                .map_or(Value::Undefined, Value::Object),
                            other => other,
                        };
                        let constructor = self.member(parent, "constructor")?;
                        let this_value = self.current_this.clone();
                        self.call(constructor, this_value, &values)
                    }
                    _ => {
                        let name = match callee.as_ref() {
                            Expr::Ident(name) => name.clone(),
                            _ => String::new(),
                        };
                        let function = self.evaluate(callee, env)?;
                        self.call(function, Value::Undefined, &values)
                            .map_err(|error| {
                                if name.is_empty() {
                                    error
                                } else {
                                    error.at_property(&name)
                                }
                            })
                    }
                }
            }
        }
    }

    pub(super) fn member_value(
        &mut self,
        object: Value,
        property: Value,
    ) -> Result<Value, JsError> {
        match property {
            Value::Symbol(0) => self.symbol_iterator(object),
            other => self.member(object, &other.to_js_string()),
        }
    }

    /// Implements lookups of `Symbol.iterator` for the array-like platform
    /// objects exposed by the DOM bridge. Arrays and objects that carry a
    /// `length` property plus indexed getters are iterable; the well-known
    /// symbol itself maps to a native iterator factory (id 690).
    fn symbol_iterator(&mut self, object: Value) -> Result<Value, JsError> {
        match &object {
            Value::Object(_) => {
                let iterable = self.iterable_values(&object);
                if !iterable.is_empty() || self.has_length(&object) {
                    return Ok(Value::Native(690));
                }
                Ok(Value::Undefined)
            }
            Value::String(_) => Ok(Value::Native(690)),
            _ => Ok(Value::Undefined),
        }
    }

    fn has_length(&self, object: &Value) -> bool {
        let Value::Object(id) = object else {
            return false;
        };
        self.objects
            .get(*id as usize)
            .is_some_and(|slot| slot.get("length").is_some() || slot.getters.contains_key("length"))
    }

    pub(super) fn member(&mut self, object: Value, property: &str) -> Result<Value, JsError> {
        // ECMA-262 §20: native constructors expose an own prototype object.
        if let Value::Native(id) = &object {
            // ECMA-262 §19.2.3: every callable exposes Function.prototype
            // `call`, `apply` and `bind`, including host-provided natives.
            if matches!(property, "call" | "apply" | "bind") {
                return Ok(Value::Native(match property {
                    "call" => 96,
                    "apply" => 97,
                    _ => 98,
                }));
            }
            if property == "prototype"
                && let Some(proto) = self.native_prototypes.get(id).copied()
            {
                return Ok(Value::Object(proto));
            }
            // WebIDL preludes install/replace properties on native constructors
            // (e.g. `Array.from = function ...`).
            if let Some(value) = self
                .native_properties
                .get(id)
                .and_then(|props| props.get(property))
                .cloned()
            {
                return Ok(value);
            }
        }
        match object {
            Value::Object(id) => {
                // Annex B §B.2.2.1: the `__proto__` accessor exposes the
                // [[Prototype]] (null when the object has none).
                if property == "__proto__" {
                    return Ok(match self.objects[id as usize].prototype {
                        Some(prototype) => Value::Object(prototype),
                        None => Value::Null,
                    });
                }
                let getter = self
                    .objects
                    .get(id as usize)
                    .and_then(|slot| slot.getters.get(property).copied());
                if let Some(getter) = getter {
                    return self.call_native(getter, Value::Object(id), &[]);
                }
                if property == "innerHTML" && self.host.is_some() {
                    return self.call_native(303, Value::Object(id), &[]);
                }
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
                        "slice" => Some(230),
                        "includes" => Some(231),
                        "find" => Some(232),
                        "findIndex" => Some(233),
                        "sort" => Some(234),
                        "concat" => Some(235),
                        "reverse" => Some(236),
                        "shift" => Some(237),
                        "unshift" => Some(238),
                        "toString" => Some(50),
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(value) = builtin.map(Value::Native).or_else(|| slot.get(property)) {
                    return Ok(value);
                }
                let mut proto = slot.prototype;
                while let Some(proto_id) = proto {
                    // Accessors inherit too, and ECMA-262 §10.4.2.1 requires the
                    // original object as `this`, not the prototype holding them.
                    if let Some(getter) = self.objects[proto_id as usize]
                        .getters
                        .get(property)
                        .copied()
                    {
                        return self.call_native(getter, Value::Object(id), &[]);
                    }
                    let parent = self.objects[proto_id as usize].clone();
                    if let Some(value) = parent.get(property) {
                        return Ok(value);
                    }
                    proto = parent.prototype;
                }
                // The global object mirrors the global environment record:
                // top-level `let`/`const`/`class` bindings are readable as
                // `window.name`, symmetric with the bare-variable lookup that
                // already consults global object properties.
                if self.is_global_object(id)
                    && let Some(value) = self.lookup(self.globals, property)
                {
                    return Ok(value);
                }
                Ok(Value::Undefined)
            }
            Value::String(text) => {
                // ECMA-262 §10.4.3: a canonical numeric index reads one character.
                if let Some(index) = canonical_index(property) {
                    return Ok(text
                        .chars()
                        .nth(index)
                        .map(|c| Value::String(c.to_string()))
                        .unwrap_or(Value::Undefined));
                }
                Ok(match property {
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
                    "repeat" => Value::Native(91),
                    "substr" => Value::Native(220),
                    "match" => Value::Native(221),
                    "search" => Value::Native(222),
                    _ => prototype_lookup(
                        &self.objects,
                        self.native_prototypes.get(&4).copied(),
                        property,
                    )
                    .unwrap_or(Value::Undefined),
                })
            }
            // ECMA-262 §20.1.2: static String methods.
            Value::Native(4) => Ok(match property {
                "fromCharCode" => Value::Native(240),
                _ => Value::Undefined,
            }),
            // ECMA-262 §21.1.3 / §20.4.3: primitive wrappers expose their
            // prototype methods directly (the subset has no boxed objects).
            Value::Number(_) => Ok(match property {
                "toString" => Value::Native(24),
                "toFixed" => Value::Native(25),
                _ => Value::Undefined,
            }),
            Value::Bool(_) => Ok(match property {
                "toString" => Value::Native(26),
                _ => Value::Undefined,
            }),
            Value::Native(0) => Ok(match property {
                "log" => Value::Native(20),
                "info" => Value::Native(21),
                "warn" => Value::Native(22),
                "error" => Value::Native(23),
                "debug" => Value::Native(132),
                "assert" => Value::Native(131),
                "table" => Value::Native(133),
                "dir" | "trace" | "group" | "groupCollapsed" | "groupEnd" => Value::Native(29),
                // Unknown console members are no-ops rather than `undefined`:
                // logging must never break a script (#1189).
                _ => Value::Native(29),
            }),
            Value::Native(1) => Ok(match property {
                "floor" => Value::Native(10),
                "ceil" => Value::Native(11),
                "round" => Value::Native(12),
                "max" => Value::Native(13),
                "min" => Value::Native(14),
                "abs" => Value::Native(15),
                "trunc" => Value::Native(16),
                "pow" => Value::Native(17),
                "sqrt" => Value::Native(18),
                "PI" => Value::Number(std::f64::consts::PI),
                _ => Value::Undefined,
            }),
            // ECMA-262 §21.1.2: Number constructor statics.
            Value::Native(3) => Ok(match property {
                "isNaN" => Value::Native(29),
                "isFinite" => Value::Native(31),
                _ => Value::Undefined,
            }),
            Value::Native(6) => Ok(match property {
                "keys" => Value::Native(40),
                "assign" => Value::Native(41),
                "defineProperty" => Value::Native(42),
                "getOwnPropertyNames" => Value::Native(43),
                // ECMA-262 §20.1: prototype / descriptor helpers used by WebIDL.
                "create" => Value::Native(92),
                "setPrototypeOf" => Value::Native(93),
                "getPrototypeOf" => Value::Native(94),
                "getOwnPropertyDescriptor" => Value::Native(95),
                "hasOwn" => Value::Native(49),
                "fromEntries" => Value::Native(27),
                "freeze" => Value::Native(32),
                _ => Value::Undefined,
            }),
            Value::Native(7) => Ok(match property {
                "isArray" => Value::Native(44),
                "from" => Value::Native(19),
                _ => Value::Undefined,
            }),
            Value::Native(8) => Ok(match property {
                "stringify" => Value::Native(45),
                "parse" => Value::Native(46),
                _ => Value::Undefined,
            }),
            Value::Bound(_, _, _) | Value::Native(_) => Ok(match property {
                "resolve" => Value::Native(81),
                "reject" => Value::Native(82),
                "all" => Value::Native(83),
                "race" => Value::Native(84),
                _ => Value::Undefined,
            }),
            Value::Function(handle, _) => {
                if let Some(value) = self.functions[handle as usize].properties.get(property) {
                    return Ok(value.clone());
                }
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
            Value::Function(id, _) => {
                self.functions[id as usize]
                    .properties
                    .insert(property.to_owned(), value);
                Ok(())
            }
            Value::Native(id) => {
                self.native_properties
                    .entry(id)
                    .or_default()
                    .insert(property.to_owned(), value);
                Ok(())
            }
            Value::Object(id) => {
                let setter = self
                    .objects
                    .get(id as usize)
                    .ok_or_else(|| JsError::Internal("bad object handle".into()))?
                    .setters
                    .get(property)
                    .copied();
                if let Some(setter) = setter {
                    self.call_native(
                        setter,
                        Value::Object(id),
                        &[Value::String(property.into()), value],
                    )?;
                    return Ok(());
                }
                // Inherited setters also run with the receiving object as `this`.
                let mut proto = self.objects[id as usize].prototype;
                while let Some(proto_id) = proto {
                    let inherited = self.objects[proto_id as usize]
                        .setters
                        .get(property)
                        .copied();
                    if let Some(setter) = inherited {
                        self.call_native(
                            setter,
                            Value::Object(id),
                            &[Value::String(property.into()), value],
                        )?;
                        return Ok(());
                    }
                    proto = self.objects[proto_id as usize].prototype;
                }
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
                (Value::String(a), _) => {
                    Value::String(format!("{a}{}", self.coerce_to_string(&right)?))
                }
                (_, Value::String(b)) => {
                    Value::String(format!("{}{b}", self.coerce_to_string(&left)?))
                }
                _ => Value::Number(self.coerce_to_number(&left)? + self.coerce_to_number(&right)?),
            },
            BinaryOp::Sub => {
                Value::Number(self.coerce_to_number(&left)? - self.coerce_to_number(&right)?)
            }
            BinaryOp::Mul => {
                Value::Number(self.coerce_to_number(&left)? * self.coerce_to_number(&right)?)
            }
            BinaryOp::Div => {
                Value::Number(self.coerce_to_number(&left)? / self.coerce_to_number(&right)?)
            }
            BinaryOp::Rem => {
                Value::Number(self.coerce_to_number(&left)? % self.coerce_to_number(&right)?)
            }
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
            BinaryOp::Instanceof => Value::Bool(self.is_instance_of(&left, &right)),
            BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
        })
    }

    pub(super) fn call(
        &mut self,
        callee: Value,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        self.charge()?;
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
                // ECMA-262 §10.2.11: every non-arrow function gets an
                // `arguments` array-like (parameters may still shadow it).
                let arguments = self.new_object(Some(args.to_vec()));
                self.declare(env, "arguments".into(), Value::Object(arguments));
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
                let value = match result? {
                    Flow::Return(value) => value,
                    Flow::Throw(value) => return Err(JsError::Thrown(value)),
                    _ => Value::Undefined,
                };
                if function.is_async {
                    return Ok(Value::Promise(
                        self.new_promise(PromiseState::Fulfilled, value),
                    ));
                }
                Ok(value)
            }
            Value::Native(id) => self.call_native(id, this, args),
            _ => {
                // `MEGI_TRACE_EVAL=1`: report the non-callable value and its
                // arguments, which locates the failing expression in a bundle.
                if std::env::var_os("MEGI_TRACE_EVAL").is_some() {
                    eprintln!(
                        "trace: not callable: {callee:?} args={args:?} this={this:?}"
                    );
                }
                Err(JsError::Runtime(format!(
                    "{} is not a function",
                    callee.type_of()
                )))
            }
        }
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

impl Interpreter {
    /// ECMA-262 §7.4.7 `GetIterator`: strings and objects with an indexed
    /// getter (an array, an array-like with `length`, or a `Symbol.iterator`
    /// member) are iterable. Everything else must raise a `TypeError`.
    pub(super) fn is_iterable(&self, value: &Value) -> bool {
        match value {
            Value::String(_) => true,
            Value::Object(id) => {
                let slot = &self.objects[*id as usize];
                // WebIDL §3.7.9: an indexed getter makes the platform object
                // iterable even when `length` is supplied by a host getter.
                slot.array.is_some()
                    || slot.get("length").is_some()
                    || slot.getters.contains_key("length")
                    || slot
                        .getters
                        .keys()
                        .any(|key| !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()))
                    || slot.get("__iterator__").is_some()
            }
            _ => false,
        }
    }

    /// ECMA-262 §7.1.17: `ToString` for objects goes through their own
    /// `toString`/`valueOf`, so `'x' + error` prints the error text.
    pub(super) fn coerce_to_string(&mut self, value: &Value) -> Result<String, JsError> {
        if !matches!(value, Value::Object(_)) {
            return Ok(value.to_js_string());
        }
        for name in ["toString", "valueOf"] {
            let method = self.member(value.clone(), name)?;
            if matches!(method, Value::Function(..) | Value::Native(_)) {
                let result = self.call(method, value.clone(), &[])?;
                if !matches!(result, Value::Object(_)) {
                    return Ok(result.to_js_string());
                }
            }
        }
        Ok("[object Object]".to_string())
    }

    /// ECMA-262 §7.1.4: `ToNumber` for objects goes through
    /// `valueOf`/`toString` before falling back to `NaN`.
    pub(super) fn coerce_to_number(&mut self, value: &Value) -> Result<f64, JsError> {
        if !matches!(value, Value::Object(_)) {
            return Ok(value.to_number());
        }
        for name in ["valueOf", "toString"] {
            let method = self.member(value.clone(), name)?;
            if matches!(method, Value::Function(..) | Value::Native(_)) {
                let result = self.call(method, value.clone(), &[])?;
                if !matches!(result, Value::Object(_)) {
                    return Ok(result.to_number());
                }
            }
        }
        Ok(f64::NAN)
    }

    /// Build a thrown native `TypeError` value with a `name` and `message`, so
    /// a JS `catch (e)` can observe `e.name === "TypeError"`.
    pub(super) fn type_error(&mut self, message: &str) -> Value {
        let handle = self.new_object(None);
        self.objects[handle as usize].set("name".into(), Value::String("TypeError".into()));
        self.objects[handle as usize].set("message".into(), Value::String(message.into()));
        Value::Object(handle)
    }

    /// Assigns `value` to one assignment target (identifier, member or index).
    fn assign_target(&mut self, target: &Expr, value: Value, env: u32) -> Result<(), JsError> {
        match target {
            Expr::Ident(name) => self.assign_or_declare(env, name, value),
            Expr::Member(object, property) => {
                let object = self.evaluate(object, env)?;
                self.set_member(object, property, value)?;
            }
            Expr::Index(object, property) => {
                let object = self.evaluate(object, env)?;
                let property = self.evaluate(property, env)?.to_js_string();
                self.set_member(object, &property, value)?;
            }
            _ => return Err(JsError::Runtime("invalid assignment target".into())),
        }
        Ok(())
    }

    pub(super) fn iterable_values(&mut self, value: &Value) -> Vec<Value> {
        match value {
            Value::String(text) => text.chars().map(|c| Value::String(c.to_string())).collect(),
            Value::Object(id) => {
                let id = *id;
                if let Some(array) = &self.objects[id as usize].array {
                    return array.clone();
                }
                // ECMA-262 §7.4.7: array-like platform objects expose length
                // and indexed values through native getters (HTMLCollection,
                // NodeList, DOMTokenList, CSSStyleDeclaration...). Read them
                // through `member` so the getters actually run.
                let len = self
                    .member(Value::Object(id), "length")
                    .ok()
                    .map(|value| value.to_number())
                    .unwrap_or(0.0) as usize;
                (0..len)
                    .map(|index| {
                        self.member(Value::Object(id), &index.to_string())
                            .unwrap_or(Value::Undefined)
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }
}

/// Looks a property up along a prototype chain starting at `prototype`.
fn prototype_lookup(
    objects: &[ObjectSlot],
    prototype: Option<u32>,
    property: &str,
) -> Option<Value> {
    let mut current = prototype;
    while let Some(id) = current {
        let slot = &objects[id as usize];
        if let Some(value) = slot.get(property) {
            return Some(value);
        }
        current = slot.prototype;
    }
    None
}

/// ECMA-262 §7.1.21: a canonical numeric index string like `0` or `12`.
fn canonical_index(property: &str) -> Option<usize> {
    if property.is_empty()
        || (property.len() > 1 && property.starts_with('0'))
        || !property.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    property.parse().ok()
}
