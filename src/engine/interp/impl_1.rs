use super::*;

impl Interpreter {
    pub fn eval(
        &mut self,
        expr: &Expr,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        match expr {
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::Float(value) => Ok(Value::Float(*value)),
            Expr::Neg(inner) => match self.eval(inner, local)? {
                Value::Int(value) => checked_int(value.checked_neg()),
                Value::Bool(value) => Ok(Value::Int(-i64::from(value))),
                Value::Float(value) => Ok(Value::Float(-value)),
                other => Err(format!(
                    "bad operand type for unary -: '{}'",
                    other.type_name()
                )),
            },
            Expr::String(value) => Ok(Value::Str(value.clone())),
            Expr::Tuple(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::Tuple(values))
            }
            Expr::Set(items) => {
                let mut values = Vec::new();
                for item in items {
                    set_insert(&mut values, self.eval(item, local)?);
                }
                Ok(Value::Set(values))
            }
            Expr::SetComp { element, clauses } => {
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    set_insert(&mut values, self.eval(element, &mut scope)?);
                }
                Ok(Value::Set(values))
            }
            Expr::Dict(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    values.push((self.eval(key, local)?, self.eval(value, local)?));
                }
                Ok(Value::Dict(values))
            }
            Expr::Lambda {
                parameters,
                defaults,
                body,
            } => {
                let evaluated = self.evaluate_defaults(defaults, local)?;
                let function = Function {
                    name: "<lambda>".to_string(),
                    parameters: parameters.clone(),
                    defaults: defaults.clone(),
                    keyword_only: Vec::new(),
                    vararg: None,
                    kwarg: None,
                    string_parameters: Vec::new(),
                    list_parameters: Vec::new(),
                    instance_parameters: Vec::new(),
                    body: vec![Stmt::Return((**body).clone())],
                };
                Ok(Value::Callable {
                    function: std::rc::Rc::new(function),
                    defaults: std::rc::Rc::new(evaluated),
                    closure: Some(std::rc::Rc::new(std::cell::RefCell::new(local.clone()))),
                })
            }
            Expr::GenExpr { element, clauses } => {
                // Eager: it behaves like a list where it is consumed.
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    values.push(self.eval(element, &mut scope)?);
                }
                Ok(Value::List(values))
            }
            Expr::ListComp { element, clauses } => {
                let mut values = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    values.push(self.eval(element, &mut scope)?);
                }
                Ok(Value::List(values))
            }
            Expr::DictComp {
                key,
                value,
                clauses,
            } => {
                let mut entries: Vec<(Value, Value)> = Vec::new();
                for mut scope in self.comprehension_scopes(clauses, local)? {
                    let entry_key = self.eval(key, &mut scope)?;
                    let entry_value = self.eval(value, &mut scope)?;
                    match entries
                        .iter_mut()
                        .find(|(candidate, _)| values_equal(candidate, &entry_key))
                    {
                        Some(entry) => entry.1 = entry_value,
                        None => entries.push((entry_key, entry_value)),
                    }
                }
                Ok(Value::Dict(entries))
            }
            Expr::Name(name) => {
                if let Some(value) = local.get(name) {
                    return Ok(value.clone());
                }
                if let Some(shared) = &self.module_scope {
                    if let Some(value) = shared.borrow().get(name) {
                        return Ok(value.clone());
                    }
                }
                match name.as_str() {
                    "True" => Ok(Value::Bool(true)),
                    "False" => Ok(Value::Bool(false)),
                    "None" => Ok(Value::None),
                    "int" => Ok(Value::Type("int")),
                    "float" => Ok(Value::Type("float")),
                    "bool" => Ok(Value::Type("bool")),
                    "str" => Ok(Value::Type("str")),
                    "list" => Ok(Value::Type("list")),
                    "tuple" => Ok(Value::Type("tuple")),
                    "dict" => Ok(Value::Type("dict")),
                    "range" => Ok(Value::Type("range")),
                    "object" => Ok(Value::Type("object")),
                    _ if builtin_name(name).is_some() => {
                        Ok(Value::Builtin(builtin_name(name).expect("checked")))
                    }
                    _ if self.classes.contains_key(name) => Ok(Value::Class(name.to_string())),
                    _ => match self.functions.get(name) {
                        Some(function) => Ok(Value::Callable {
                            function: std::rc::Rc::new(function.clone()),
                            defaults: std::rc::Rc::new(
                                self.defaults.get(name).cloned().unwrap_or_default(),
                            ),
                            closure: None,
                        }),
                        None => Err(format!("NameError: name '{name}' is not defined")),
                    },
                }
            }
            Expr::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::List(values))
            }
            Expr::Binary { op, left, right } => self.binary(*op, left, right, local),
            Expr::And { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    self.eval(right, local)
                } else {
                    Ok(left)
                }
            }
            Expr::Or { left, right } => {
                let left = self.eval(left, local)?;
                if left.truthy() {
                    Ok(left)
                } else {
                    self.eval(right, local)
                }
            }
            Expr::Not(value) => Ok(Value::Bool(!self.eval(value, local)?.truthy())),
            Expr::Subscript { value, index } => {
                let value = self.eval(value, local)?;
                if let Expr::Slice { start, stop, step } = &**index {
                    let start = match start {
                        Some(start) => Some(self.eval(start, local)?.as_int()?),
                        None => None,
                    };
                    let stop = match stop {
                        Some(stop) => Some(self.eval(stop, local)?.as_int()?),
                        None => None,
                    };
                    let step = match step {
                        Some(step) => Some(self.eval(step, local)?.as_int()?),
                        None => None,
                    };
                    return slice(&value, start, stop, step);
                }
                let index = self.eval(index, local)?;
                subscript(&value, &index)
            }
            Expr::Slice { .. } => Err("a slice needs a subscripted value".to_string()),
            Expr::Call { name, args } => self.call(name, args, local),
            Expr::Element(nodes) => Ok(Value::Element(self.eval_template(nodes, local)?)),
            Expr::FString(parts) => {
                let mut value = String::new();
                for part in parts {
                    match part {
                        crate::core::syntax::ast::FStringPart::Text(text) => value.push_str(text),
                        crate::core::syntax::ast::FStringPart::Value {
                            expression,
                            conversion,
                            spec,
                        } => {
                            let mut evaluated = self.eval(expression, local)?;
                            if conversion == &Some('r') {
                                evaluated = Value::Str(evaluated.repr());
                            } else if conversion == &Some('s') {
                                evaluated = Value::Str(evaluated.display());
                            }
                            match spec {
                                Some(spec) => {
                                    let spec = self.resolve_spec(spec, local)?;
                                    value.push_str(&format_value(&evaluated, &spec)?);
                                }
                                None => value.push_str(&evaluated.display()),
                            }
                        }
                    }
                }
                Ok(Value::Str(value))
            }
            Expr::MethodCall { object, name, args } => self.method_call(object, name, args, local),
            Expr::Attribute { value, name } => {
                let value = self.eval(value, local)?;
                match value {
                    Value::Instance(instance) => instance
                        .fields
                        .get(name)
                        .cloned()
                        .or_else(|| self.class_attribute(&instance.class, name))
                        .ok_or_else(|| format!("{}.{name} is not a field", instance.class)),
                    Value::Class(class) => self
                        .class_attribute(&class, name)
                        .ok_or_else(|| format!("{class} has no attribute {name}")),
                    Value::Module(module) => self
                        .modules
                        .get(&module)
                        .and_then(|scope| scope.get(name))
                        .cloned()
                        .ok_or_else(|| {
                            format!("AttributeError: module '{module}' has no attribute '{name}'")
                        }),
                    other => match field_attribute(&other, name) {
                        Ok(value) => Ok(value),
                        Err(_) => Err(format!(
                            "cannot read attribute {name} of {}",
                            other.display()
                        )),
                    },
                }
            }
            Expr::Named { target, value } => {
                let value = self.eval(value, local)?;
                local.insert(target.clone(), value.clone());
                Ok(value)
            }
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                if self.eval(condition, local)?.truthy() {
                    self.eval(then_value, local)
                } else {
                    self.eval(else_value, local)
                }
            }
        }
    }

    pub fn eval_template(
        &mut self,
        nodes: &[Node],
        local: &mut HashMap<String, Value>,
    ) -> Result<Vec<Node>, String> {
        let mut rendered = Vec::new();
        for node in nodes {
            self.eval_node(node, local, &mut rendered)?;
        }
        Ok(rendered)
    }

    pub fn eval_node(
        &mut self,
        node: &Node,
        local: &mut HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        match node {
            Node::Text { .. } => rendered.push(node.clone()),
            Node::Element {
                tag,
                attributes,
                children,
                position,
            } => {
                let attributes = self.eval_attributes(attributes, local)?;
                let children = self.eval_template(children, local)?;
                rendered.push(Node::Element {
                    tag: tag.clone(),
                    attributes,
                    children,
                    position: *position,
                });
            }
            Node::Component {
                name,
                props,
                children,
                ..
            } => {
                self.render_component(name, props, children, local, rendered)?;
            }
            Node::Expression { source, position } => {
                let expression = crate::core::syntax::parser::parse_expression(source)?;
                let value = self.eval(&expression, local)?;
                rendered.push(Node::Text {
                    value: value.display(),
                    position: *position,
                });
            }
            Node::Condition {
                condition,
                then_body,
                else_body,
                ..
            } => {
                let expression = crate::core::syntax::parser::parse_expression(condition)?;
                let branch = if self.eval(&expression, local)?.truthy() {
                    then_body
                } else {
                    else_body
                };
                rendered.extend(self.eval_template(branch, local)?);
            }
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => {
                let expression = crate::core::syntax::parser::parse_expression(iterable)?;
                let items = self.eval(&expression, local)?.items()?;
                for item in items {
                    let mut scope = local.clone();
                    bind(&mut scope, target, item)?;
                    rendered.extend(self.eval_template(body, &mut scope)?);
                }
            }
        }
        Ok(())
    }

    pub fn render_component(
        &mut self,
        name: &str,
        props: &[Attribute],
        children: &[Node],
        local: &mut HashMap<String, Value>,
        rendered: &mut Vec<Node>,
    ) -> Result<(), String> {
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined component: {name}"))?;
        let mut scope = HashMap::new();
        for prop in props {
            if !function.parameters.contains(&prop.name) {
                return Err(format!("component {name} has no prop {}", prop.name));
            }
            let value = self.attribute_value(&prop.value, local)?;
            scope.insert(prop.name.clone(), value);
        }
        if !children.is_empty() {
            if !function.parameters.contains(&"children".to_string()) {
                return Err(format!("component {name} has no children parameter"));
            }
            let rendered_children = self.eval_template(children, local)?;
            scope.insert(
                "children".to_string(),
                Value::Str(TextRenderer.render(&rendered_children)),
            );
        }
        match self.exec_block(&function.body, &mut scope)? {
            Flow::Return(Value::Element(nodes)) => rendered.extend(nodes),
            Flow::Return(_) => return Err(format!("component {name} must return an element")),
            Flow::Normal => {}
            Flow::Break | Flow::Continue => {
                return Err(format!("'{name}' used outside a loop"));
            }
        }
        Ok(())
    }

    pub fn attribute_value(
        &mut self,
        attribute: &Option<AttributeValue>,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        match attribute {
            None => Ok(Value::Int(1)),
            Some(AttributeValue::Text(text)) => Ok(Value::Str(text.clone())),
            Some(AttributeValue::Expression(source)) => {
                let expression = crate::core::syntax::parser::parse_expression(source)?;
                self.eval(&expression, local)
            }
        }
    }

    pub fn eval_attributes(
        &mut self,
        attributes: &[Attribute],
        local: &mut HashMap<String, Value>,
    ) -> Result<Vec<Attribute>, String> {
        let mut evaluated = Vec::with_capacity(attributes.len());
        for attribute in attributes {
            let value = match &attribute.value {
                None => None,
                Some(AttributeValue::Text(text)) => Some(AttributeValue::Text(text.clone())),
                Some(AttributeValue::Expression(source)) => {
                    let expression = crate::core::syntax::parser::parse_expression(source)?;
                    let value = self.eval(&expression, local)?;
                    Some(AttributeValue::Text(value.display()))
                }
            };
            evaluated.push(Attribute {
                name: attribute.name.clone(),
                value,
            });
        }
        Ok(evaluated)
    }

    pub fn method_call(
        &mut self,
        object: &Expr,
        name: &str,
        args: &[crate::core::syntax::ast::Argument],
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let target = self.eval(object, local)?;
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if let Value::Super { class, instance } = &target {
            let (defining_class, method) = self
                .method_from_base(class, name)
                .ok_or_else(|| format!("super has no method {name}"))?;
            let defaults = self
                .method_defaults
                .get(&(defining_class.clone(), name.to_string()))
                .cloned()
                .unwrap_or_default();
            let mut scope = bind_arguments(
                name,
                &method.parameters[1..],
                &method.keyword_only,
                defaults.get(1..).unwrap_or(&[]),
                method.vararg.as_deref(),
                method.kwarg.as_deref(),
                positional,
                keywords,
            )?;
            scope.insert(
                method.parameters[0].clone(),
                Value::Instance((**instance).clone()),
            );
            self.method_context
                .push((defining_class.clone(), (**instance).clone()));
            let flow = self.exec_block(&method.body, &mut scope);
            self.method_context.pop();
            let flow = flow?;
            // super() binds self implicitly: write the mutated instance back
            // to the caller's self parameter.
            if let Some(parameter) = method.parameters.first() {
                if local.contains_key(parameter) {
                    if let Some(value) = scope.get(parameter).cloned() {
                        local.insert(parameter.clone(), value);
                    }
                }
            }
            return match flow {
                Flow::Return(result) => Ok(result),
                Flow::Normal => Ok(Value::None),
                Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
            };
        }
        if let Value::Class(class_name) = &target {
            // An unbound method call such as `Animal.__init__(self, name)`.
            let (defining_class, method) = self
                .class_method(class_name, name)
                .ok_or_else(|| format!("{class_name} has no method {name}"))?;
            let defaults = self
                .method_defaults
                .get(&(defining_class, name.to_string()))
                .cloned()
                .unwrap_or_default();
            let mut scope = bind_arguments(
                name,
                &method.parameters,
                &method.keyword_only,
                &defaults,
                method.vararg.as_deref(),
                method.kwarg.as_deref(),
                positional,
                keywords,
            )?;
            let flow = self.exec_block(&method.body, &mut scope)?;
            // The mutated self goes back to the variable it came from.
            if let (Some(parameter), Some(Expr::Name(binding))) = (
                method.parameters.first(),
                args.first().map(|arg| &arg.value),
            ) {
                if let Some(value) = scope.get(parameter).cloned() {
                    local.insert(binding.clone(), value);
                }
            }
            return match flow {
                Flow::Return(result) => Ok(result),
                Flow::Normal => Ok(Value::None),
                Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
            };
        }
        if let Value::Module(module) = &target {
            let attribute = self
                .modules
                .get(module)
                .and_then(|scope| scope.get(name))
                .cloned()
                .ok_or_else(|| {
                    format!("AttributeError: module '{module}' has no attribute '{name}'")
                })?;
            return self.call_value(attribute, positional, keywords);
        }
        if !matches!(target, Value::Instance(_)) {
            if !keywords.is_empty() && name != "format" {
                return Err(format!("{}() got an unexpected keyword argument", name));
            }
            return builtin_method(object, local, &target, name, &positional, &keywords);
        }
        let Value::Instance(instance) = target else {
            unreachable!("checked above");
        };
        if !self.classes.contains_key(&instance.class) {
            return Err(format!("undefined class: {}", instance.class));
        }
        let (defining_class, method) = self
            .class_method(&instance.class, name)
            .ok_or_else(|| format!("{} has no method {name}", instance.class))?;
        let defaults = self
            .method_defaults
            .get(&(defining_class.clone(), name.to_string()))
            .cloned()
            .unwrap_or_default();
        let defaults = defaults.get(1..).unwrap_or(&[]);
        let mut scope = bind_arguments(
            name,
            &method.parameters[1..],
            &method.keyword_only,
            defaults,
            method.vararg.as_deref(),
            method.kwarg.as_deref(),
            positional,
            keywords,
        )?;
        let self_name = method.parameters[0].clone();
        self.method_context.push((defining_class, instance.clone()));
        scope.insert(self_name.clone(), Value::Instance(instance));
        let flow = self.exec_block(&method.body, &mut scope)?;
        self.method_context.pop();
        // The mutated self goes back to the variable it came from.
        if let Expr::Name(binding) = object {
            if let Some(value) = scope.get(&self_name).cloned() {
                local.insert(binding.clone(), value);
            }
        }
        match flow {
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    pub fn construct(&mut self, class: &Class, values: Vec<Value>) -> Result<Value, String> {
        let instance = Instance {
            class: class.name.clone(),
            fields: HashMap::new(),
        };
        let Some((_, init)) = self.class_method(&class.name, "__init__") else {
            if !values.is_empty() {
                return Err(format!("{} takes no arguments", class.name));
            }
            return Ok(Value::Instance(instance));
        };
        let Some(self_name) = init.parameters.first().cloned() else {
            return Err(format!("__init__ of {} needs self", class.name));
        };
        if init.parameters.len() != values.len() + 1 {
            return Err(format!(
                "{} expects {} arguments, got {}",
                class.name,
                init.parameters.len() - 1,
                values.len()
            ));
        }
        let mut scope: HashMap<String, Value> = init
            .parameters
            .iter()
            .skip(1)
            .cloned()
            .zip(values)
            .collect();
        self.method_context
            .push((class.name.clone(), instance.clone()));
        scope.insert(self_name.clone(), Value::Instance(instance));
        let flow = self.exec_block(&init.body, &mut scope);
        self.method_context.pop();
        match flow? {
            Flow::Return(_) => return Err(format!("'return' in __init__ of {}", class.name)),
            Flow::Break | Flow::Continue => {
                return Err("'break' outside loop".to_string());
            }
            Flow::Normal => {}
        }
        match scope.remove(&self_name) {
            Some(Value::Instance(instance)) => Ok(Value::Instance(instance)),
            _ => Err(format!("__init__ of {} lost self", class.name)),
        }
    }

    pub fn binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let left = self.eval(left, local)?;
        let right = self.eval(right, local)?;
        binary_values(op, &left, &right)
    }

    pub fn call(
        &mut self,
        name: &str,
        args: &[crate::core::syntax::ast::Argument],
        local: &mut HashMap<String, Value>,
    ) -> Result<Value, String> {
        let mut positional = Vec::with_capacity(args.len());
        let mut keywords = Vec::new();
        for arg in args {
            let value = self.eval(&arg.value, local)?;
            match &arg.name {
                Some(name) => keywords.push((name.clone(), value)),
                None => positional.push(value),
            }
        }
        if let Some(callable) = local.get(name).cloned() {
            self.global_source.push(local.clone());
            let result = self.call_value(callable, positional, keywords);
            let updated = self.global_source.pop().expect("pushed above");
            for (name, value) in updated {
                local.insert(name, value);
            }
            return result;
        }
        if name == "super" && positional.is_empty() && keywords.is_empty() {
            let Some((class, instance)) = self.method_context.last().cloned() else {
                return Err("RuntimeError: super(): no arguments".to_string());
            };
            return Ok(Value::Super {
                class,
                instance: Box::new(instance),
            });
        }
        if is_exception_name(name) {
            let message = positional
                .iter()
                .map(Value::display)
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(Value::Exception {
                kind: name.to_string(),
                message,
            });
        }
        if let Some(value) = self.builtin(name, &positional, &keywords)? {
            return Ok(value);
        }
        if let Some(class) = self.classes.get(name).cloned() {
            return self.construct(&class, positional);
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
        let defaults = self.defaults.get(name).cloned().unwrap_or_default();
        let mut scope = bind_arguments(
            name,
            &function.parameters,
            &function.keyword_only,
            &defaults,
            function.vararg.as_deref(),
            function.kwarg.as_deref(),
            positional,
            keywords,
        )?;
        self.global_source.push(local.clone());
        self.control_names.push((Vec::new(), Vec::new()));
        let flow = self.exec_block(&function.body, &mut scope);
        let (globals, _) = self.control_names.pop().expect("pushed above");
        for name in globals {
            if let Some(value) = scope.get(&name).cloned() {
                if let Some(source) = self.global_source.last_mut() {
                    source.insert(name, value);
                }
            }
        }
        let updated = self.global_source.pop().expect("pushed above");
        for (name, value) in updated {
            local.insert(name, value);
        }
        match flow? {
            Flow::Return(result) => Ok(result),
            Flow::Normal => Ok(Value::None),
            Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
        }
    }

    /// Calls a callable value with already evaluated arguments.
    pub fn call_value(
        &mut self,
        callable: Value,
        positional: Vec<Value>,
        keywords: Vec<(String, Value)>,
    ) -> Result<Value, String> {
        match callable {
            Value::Callable {
                function,
                defaults,
                closure,
            } => {
                let mut scope = bind_arguments(
                    &function.name,
                    &function.parameters,
                    &function.keyword_only,
                    &defaults,
                    function.vararg.as_deref(),
                    function.kwarg.as_deref(),
                    positional,
                    keywords,
                )?;
                if let Some(closure) = &closure {
                    for (name, value) in closure.borrow().iter() {
                        scope.entry(name.clone()).or_insert_with(|| value.clone());
                    }
                }
                scope
                    .entry(function.name.clone())
                    .or_insert(Value::Callable {
                        function: function.clone(),
                        defaults: defaults.clone(),
                        closure: closure.clone(),
                    });
                self.control_names.push((Vec::new(), Vec::new()));
                let flow = self.exec_block(&function.body, &mut scope);
                let (globals, nonlocals) = self.control_names.pop().expect("pushed above");
                for name in globals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                for name in nonlocals {
                    if let Some(value) = scope.get(&name).cloned() {
                        if let Some(closure) = &closure {
                            closure.borrow_mut().insert(name.clone(), value.clone());
                        }
                        if let Some(source) = self.global_source.last_mut() {
                            source.insert(name, value);
                        }
                    }
                }
                match flow? {
                    Flow::Return(result) => Ok(result),
                    Flow::Normal => Ok(Value::None),
                    Flow::Break | Flow::Continue => Err("loop control outside a loop".to_string()),
                }
            }
            Value::Builtin(name) | Value::Type(name) => self
                .builtin(name, &positional, &keywords)?
                .ok_or_else(|| format!("'{name}' is not callable")),
            Value::Class(name) => {
                let class = self
                    .classes
                    .get(&name)
                    .cloned()
                    .ok_or_else(|| format!("NameError: name '{name}' is not defined"))?;
                self.construct(&class, positional)
            }
            other => Err(format!("'{}' object is not callable", other.type_name())),
        }
    }
}
