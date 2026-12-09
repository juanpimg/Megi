//! Class evaluation and prototype chains (ECMA-262 §15.7).

use super::*;

impl Interpreter {
    pub(super) fn eval_class(
        &mut self,
        superclass: &Option<Box<Expr>>,
        items: &[(String, Expr)],
        env: u32,
    ) -> Result<Value, JsError> {
        let parent_proto = match superclass {
            Some(expr) => {
                let constructor = self.evaluate(expr, env)?;
                let prototype = self.member(constructor, "prototype")?;
                match prototype {
                    Value::Object(id) => Some(id),
                    _ => None,
                }
            }
            None => None,
        };
        let prototype = Value::Object(self.new_prototype_object(parent_proto));
        let constructor =
            self.make_function(Some("class".into()), Vec::new(), Vec::new(), env, false)?;
        self.set_member(constructor.clone(), "prototype", prototype.clone())?;
        // ECMA-262 §15.7.14: `X.prototype.constructor` is the class itself.
        self.set_member(prototype.clone(), "constructor", constructor.clone())?;
        for (name, value) in items {
            let value = self.evaluate(value, env)?;
            if let Some(stripped) = name.strip_prefix("static ") {
                self.set_member(constructor.clone(), stripped, value)?;
            } else if name == "constructor" {
                if let Value::Function(id, _) = constructor
                    && let Value::Function(body_id, _) = value
                {
                    let source = self.functions[body_id as usize].clone();
                    let function = &mut self.functions[id as usize];
                    function.params = source.params;
                    function.body = source.body;
                    function.env = source.env;
                }
            } else {
                self.set_member(prototype.clone(), name, value)?;
            }
        }
        // ECMA-262 §15.7.10: a derived class without a constructor gets
        // `constructor(...args) { super(...args); }`; re-running the parent
        // constructor body on the instance approximates it here.
        if !items.iter().any(|(name, _)| name == "constructor")
            && let Some(parent) = parent_proto
            && let Some(Value::Function(body_id, _)) =
                self.objects[parent as usize].get("constructor")
            && let Value::Function(id, _) = constructor
        {
            let source = self.functions[body_id as usize].clone();
            let function = &mut self.functions[id as usize];
            function.params = source.params;
            function.body = source.body;
        }
        Ok(constructor)
    }

    pub(super) fn is_instance_of(&self, value: &Value, constructor: &Value) -> bool {
        // ECMA-262 §7.3.20: the constructor's `prototype` is compared with the
        // value's prototype chain; native constructors (Error, Array, …) keep
        // theirs in `native_prototypes`.
        let expected = match constructor {
            Value::Function(ctor, _) => match self
                .functions
                .get(*ctor as usize)
                .and_then(|slot| slot.properties.get("prototype"))
            {
                Some(Value::Object(id)) => *id,
                _ => return false,
            },
            Value::Native(id) => match self.native_prototypes.get(id) {
                Some(proto) => *proto,
                None => return false,
            },
            _ => return false,
        };
        let &Value::Object(mut current) = value else {
            return false;
        };
        let mut guard = 0usize;
        while guard < 4096 {
            if current == expected {
                return true;
            }
            let Some(next) = self.objects[current as usize].prototype else {
                return false;
            };
            current = next;
            guard += 1;
        }
        false
    }

    pub(super) fn super_object(&self) -> Value {
        let Value::Object(current) = self.current_this else {
            return Value::Undefined;
        };
        match self.objects[current as usize].prototype {
            Some(id) => Value::Object(id),
            None => Value::Undefined,
        }
    }

    pub(super) fn new_prototype_object(&mut self, prototype: Option<u32>) -> u32 {
        let _ = self.alloc(64);
        self.objects.push(ObjectSlot {
            properties: Vec::new(),
            array: None,
            prototype,
            setters: std::collections::HashMap::new(),
            getters: std::collections::HashMap::new(),
        });
        (self.objects.len() - 1) as u32
    }
}
