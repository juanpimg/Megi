//! Promise constructor, `then`/`catch`/`finally` and the microtask queue.

use super::*;

impl Interpreter {
    pub(super) fn new_promise(&mut self, state: PromiseState, value: Value) -> u32 {
        self.promises.push(PromiseSlot {
            state,
            value,
            reactions: Vec::new(),
        });
        (self.promises.len() - 1) as u32
    }

    pub(super) fn promise_builtin(
        &mut self,
        id: u32,
        this: Value,
        args: &[Value],
    ) -> Result<Value, JsError> {
        let arg = |index: usize| args.get(index).cloned().unwrap_or(Value::Undefined);
        match id {
            80 => {
                let handle = self.new_promise(PromiseState::Pending, Value::Undefined);
                let promise = Value::Promise(handle);
                let resolve = Value::Bound(
                    Box::new(Value::Native(88)),
                    Box::new(Value::Undefined),
                    vec![promise.clone()],
                );
                let reject = Value::Bound(
                    Box::new(Value::Native(89)),
                    Box::new(Value::Undefined),
                    vec![promise.clone()],
                );
                self.call(arg(0), this, &[resolve, reject])?;
                Ok(promise)
            }
            81 => match arg(0) {
                Value::Promise(handle) => Ok(Value::Promise(handle)),
                value => Ok(Value::Promise(
                    self.new_promise(PromiseState::Fulfilled, value),
                )),
            },
            82 => Ok(Value::Promise(
                self.new_promise(PromiseState::Rejected, arg(0)),
            )),
            // ECMA-262 §27.2.4.1 / §27.2.4.5: Promise.all / Promise.race.
            83 | 84 => {
                let items = self.iterable_values(&arg(0));
                let aggregate = self.new_promise(PromiseState::Pending, Value::Undefined);
                if id == 84 {
                    // Race: the first settled input in iteration order wins.
                    for item in items {
                        let (state, value) = self.promise_state(item);
                        if state != PromiseState::Pending {
                            self.settle(aggregate, state, value);
                            break;
                        }
                    }
                    return Ok(Value::Promise(aggregate));
                }
                // All: reject on the first rejection, otherwise collect values.
                // A still-pending input contributes `undefined` instead of
                // suspending the aggregate (the subset has no job suspension).
                let mut values = Vec::new();
                let mut rejection = None;
                for item in items {
                    let (state, value) = self.promise_state(item);
                    match state {
                        PromiseState::Rejected => {
                            rejection = Some(value);
                            break;
                        }
                        PromiseState::Pending => values.push(Value::Undefined),
                        PromiseState::Fulfilled => values.push(value),
                    }
                }
                match rejection {
                    Some(reason) => self.settle(aggregate, PromiseState::Rejected, reason),
                    None => {
                        let array = Value::Object(self.new_object(Some(values)));
                        self.settle(aggregate, PromiseState::Fulfilled, array);
                    }
                }
                Ok(Value::Promise(aggregate))
            }
            85..=87 => {
                let Value::Promise(handle) = this else {
                    return Err(JsError::Runtime("then requires a promise".into()));
                };
                let next = self.new_promise(PromiseState::Pending, Value::Undefined);
                let (on_fulfilled, on_rejected) = match id {
                    85 => (arg(0), arg(1)),
                    86 => (Value::Undefined, arg(0)),
                    _ => {
                        let callback = arg(0);
                        let pass = Value::Bound(
                            Box::new(Value::Native(90)),
                            Box::new(Value::Undefined),
                            vec![callback.clone()],
                        );
                        (pass.clone(), pass)
                    }
                };
                let reaction = Reaction {
                    on_fulfilled,
                    on_rejected,
                    promise: next,
                };
                let (state, value) = {
                    let slot = &mut self.promises[handle as usize];
                    if slot.state == PromiseState::Pending {
                        slot.reactions.push(reaction);
                        return Ok(Value::Promise(next));
                    }
                    (slot.state, slot.value.clone())
                };
                let callback = if state == PromiseState::Fulfilled {
                    reaction.on_fulfilled
                } else {
                    reaction.on_rejected
                };
                self.microtasks.push_back(Microtask {
                    callback,
                    argument: value,
                    promise: next,
                    reject: state == PromiseState::Rejected,
                });
                Ok(Value::Promise(next))
            }
            88 | 89 => {
                let Value::Promise(handle) = arg(0) else {
                    return Err(JsError::Runtime("resolve requires a promise".into()));
                };
                self.settle(
                    handle,
                    if id == 88 {
                        PromiseState::Fulfilled
                    } else {
                        PromiseState::Rejected
                    },
                    arg(1),
                );
                Ok(Value::Undefined)
            }
            90 => {
                let callback = arg(0);
                self.call(callback, Value::Undefined, &[arg(1).clone()])?;
                Ok(arg(1))
            }
            _ => Err(JsError::Internal(format!("unknown promise builtin {id}"))),
        }
    }

    /// ECMA-262 §27.2.1.2: reads a promise's state, treating non-promises as
    /// already-fulfilled values.
    fn promise_state(&self, value: Value) -> (PromiseState, Value) {
        match value {
            Value::Promise(handle) => {
                let slot = &self.promises[handle as usize];
                (slot.state, slot.value.clone())
            }
            value => (PromiseState::Fulfilled, value),
        }
    }

    fn settle(&mut self, handle: u32, state: PromiseState, value: Value) {
        let (settled, reactions) = {
            let slot = &mut self.promises[handle as usize];
            if slot.state != PromiseState::Pending {
                return;
            }
            slot.state = state;
            slot.value = value.clone();
            (state, std::mem::take(&mut slot.reactions))
        };
        for reaction in reactions {
            let callback = if settled == PromiseState::Fulfilled {
                reaction.on_fulfilled
            } else {
                reaction.on_rejected
            };
            self.microtasks.push_back(Microtask {
                callback,
                argument: value.clone(),
                promise: reaction.promise,
                reject: settled == PromiseState::Rejected,
            });
        }
    }

    pub(super) fn drain_microtasks(&mut self) -> Result<(), JsError> {
        let mut processed = 0u64;
        while let Some(task) = self.microtasks.pop_front() {
            self.charge()?;
            processed += 1;
            if processed > self.budget.loop_iterations {
                return Err(JsError::Budget("loop_iterations"));
            }
            if matches!(task.callback, Value::Undefined) {
                self.settle(
                    task.promise,
                    if task.reject {
                        PromiseState::Rejected
                    } else {
                        PromiseState::Fulfilled
                    },
                    task.argument,
                );
                continue;
            }
            match self.call(task.callback.clone(), Value::Undefined, &[task.argument]) {
                Ok(Value::Promise(inner)) => {
                    let (state, value) = {
                        let slot = &self.promises[inner as usize];
                        (slot.state, slot.value.clone())
                    };
                    self.settle(
                        task.promise,
                        if state == PromiseState::Rejected {
                            PromiseState::Rejected
                        } else {
                            PromiseState::Fulfilled
                        },
                        value,
                    );
                }
                Ok(value) => self.settle(
                    task.promise,
                    if task.reject {
                        PromiseState::Rejected
                    } else {
                        PromiseState::Fulfilled
                    },
                    value,
                ),
                Err(error) => self.settle(
                    task.promise,
                    PromiseState::Rejected,
                    Value::String(format!("{error:?}")),
                ),
            }
        }
        Ok(())
    }
}
