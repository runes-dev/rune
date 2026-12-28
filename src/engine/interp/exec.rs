use super::*;

impl Interpreter {
    pub fn run(&mut self, items: &[Item]) -> Result<Vec<String>, String> {
        self.module_scope = Some(std::rc::Rc::new(std::cell::RefCell::new(HashMap::new())));
        let mut scope = HashMap::new();
        self.execute(items, &mut scope)?;
        if !self.pending.is_empty() {
            self.output.push(std::mem::take(&mut self.pending));
        }
        Ok(self.output.clone())
    }

    /// Runs items in a scope, registering functions and classes.
    pub(super) fn execute(
        &mut self,
        items: &[Item],
        scope: &mut HashMap<String, Value>,
    ) -> Result<(), String> {
        for item in items {
            match item {
                Item::Function(function) => {
                    let defaults = self.evaluate_defaults(&function.defaults, scope)?;
                    self.defaults
                        .insert(function.name.clone(), defaults.clone());
                    self.functions
                        .insert(function.name.clone(), function.clone());
                    scope.insert(
                        function.name.clone(),
                        Value::Callable {
                            function: std::rc::Rc::new(function.clone()),
                            defaults: std::rc::Rc::new(defaults),
                            // The module namespace of the function.
                            closure: Some(std::rc::Rc::new(std::cell::RefCell::new(scope.clone()))),
                        },
                    );
                }
                Item::Class(class) => {
                    let mut evaluated = Vec::new();
                    for (name, expression) in &class.attributes {
                        evaluated.push((name.clone(), self.eval(expression, scope)?));
                    }
                    self.class_attributes.insert(class.name.clone(), evaluated);
                    for method in &class.methods {
                        let defaults = self.evaluate_defaults(&method.defaults, scope)?;
                        self.method_defaults
                            .insert((class.name.clone(), method.name.clone()), defaults);
                    }
                    self.classes.insert(class.name.clone(), class.clone());
                    scope.insert(class.name.clone(), Value::Class(class.name.clone()));
                }
                Item::Stmt(statement) => {
                    match self.exec(statement, scope)? {
                        Flow::Normal => {}
                        Flow::Break | Flow::Continue => {
                            return Err("'break' outside loop".to_string());
                        }
                        Flow::Return(_) => return Err("'return' outside function".to_string()),
                    }
                    if let Some(shared) = &self.module_scope {
                        *shared.borrow_mut() = scope.clone();
                    }
                }
            }
        }
        Ok(())
    }

    /// Resolves a relative module reference against the package of the
    /// module being loaded.
    pub(super) fn absolute_module(&self, module: &str, level: usize) -> Result<String, String> {
        if level == 0 {
            return Ok(module.to_string());
        }
        let Some(package) = self.packages.last() else {
            return Err(
                "ImportError: attempted relative import with no known parent package".to_string(),
            );
        };
        let mut package = package.clone();
        for _ in 1..level {
            package = package
                .rsplit_once('.')
                .map(|(parent, _)| parent.to_string())
                .unwrap_or_default();
        }
        if module.is_empty() {
            Ok(package)
        } else if package.is_empty() {
            Ok(module.to_string())
        } else {
            Ok(format!("{package}.{module}"))
        }
    }

    /// Loads a module once into its own namespace.
    pub(super) fn load_module(&mut self, name: &str) -> Result<(), String> {
        if self.modules.contains_key(name) {
            return Ok(());
        }
        if self.loading.iter().any(|loading| loading == name) {
            return Err(format!("ImportError: circular import of '{name}'"));
        }
        let base = name.replace('.', "/");
        let candidates = [format!("{base}.py"), format!("{base}/__init__.py")];
        let local = candidates
            .iter()
            .find(|candidate| std::path::Path::new(candidate).is_file());
        let path = match local {
            Some(path) => path.clone(),
            None => {
                if let Some(contents) = native_module(name) {
                    self.modules.insert(name.to_string(), contents);
                    return Ok(());
                }
                let stdlib = stdlib_directory()
                    .ok_or_else(|| format!("ModuleNotFoundError: No module named '{name}'"))?;
                candidates
                    .iter()
                    .map(|candidate| stdlib.join(candidate))
                    .find(|candidate| candidate.is_file())
                    .ok_or_else(|| format!("ModuleNotFoundError: No module named '{name}'"))?
                    .to_string_lossy()
                    .into_owned()
            }
        };
        let source = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
        let items = crate::core::syntax::parser::parse(&source)?;
        self.loading.push(name.to_string());
        let package = if path.ends_with("__init__.py") {
            name.to_string()
        } else {
            name.rsplit_once('.')
                .map(|(parent, _)| parent.to_string())
                .unwrap_or_default()
        };
        self.packages.push(package);
        let previous = self
            .module_scope
            .replace(std::rc::Rc::new(std::cell::RefCell::new(HashMap::new())));
        let mut scope = HashMap::new();
        let result = self.execute(&items, &mut scope);
        self.module_scope = previous;
        self.loading.pop();
        self.packages.pop();
        result?;
        self.modules.insert(name.to_string(), scope);
        if let Some((parent, child)) = name.rsplit_once('.') {
            self.modules
                .entry(parent.to_string())
                .or_default()
                .insert(child.to_string(), Value::Module(name.to_string()));
        }
        Ok(())
    }

    pub(super) fn evaluate_defaults(
        &mut self,
        defaults: &[Option<Expr>],
        scope: &mut HashMap<String, Value>,
    ) -> Result<Vec<Option<Value>>, String> {
        defaults
            .iter()
            .map(|default| match default {
                Some(expression) => Ok(Some(self.eval(expression, scope)?)),
                None => Ok(None),
            })
            .collect()
    }

    /// Appends text to stdout, splitting it into lines the way a terminal does.
    pub(super) fn write(&mut self, text: &str) {
        self.pending.push_str(text);
        while let Some(index) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=index).collect();
            self.output.push(line.trim_end_matches('\n').to_string());
        }
    }

    pub(super) fn exec(
        &mut self,
        statement: &Stmt,
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        match statement {
            Stmt::Return(value) => Ok(Flow::Return(self.eval(value, local)?)),
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Pass => Ok(Flow::Normal),
            Stmt::Expr(value) => {
                self.eval(value, local)?;
                Ok(Flow::Normal)
            }
            Stmt::Assign { name, value } => {
                let value = self.eval(value, local)?;
                local.insert(name.clone(), value);
                Ok(Flow::Normal)
            }
            Stmt::AugAssign { name, op, value } => {
                let current = local
                    .get(name)
                    .cloned()
                    .ok_or_else(|| format!("undefined name: {name}"))?;
                let right = self.eval(value, local)?;
                let result = binary_values(*op, &current, &right)?;
                local.insert(name.clone(), result);
                Ok(Flow::Normal)
            }
            Stmt::AugAssignTarget { target, op, value } => {
                let right = self.eval(value, local)?;
                match target {
                    Expr::Subscript {
                        value: object,
                        index,
                    } => {
                        let Expr::Name(binding) = &**object else {
                            return Err("unsupported augmented assignment target".to_string());
                        };
                        let container = local
                            .get(binding)
                            .cloned()
                            .ok_or_else(|| format!("NameError: name '{binding}' is not defined"))?;
                        let index = self.eval(index, local)?;
                        let current = subscript(&container, &index)?;
                        let result = binary_values(*op, &current, &right)?;
                        set_subscript(local, binding, &index, result)?;
                        Ok(Flow::Normal)
                    }
                    Expr::Attribute {
                        value: object,
                        name,
                    } => {
                        let Expr::Name(binding) = &**object else {
                            return Err("unsupported augmented assignment target".to_string());
                        };
                        let Some(Value::Instance(mut instance)) = local.get(binding).cloned()
                        else {
                            return Err(format!("cannot set {binding}.{name}: not an instance"));
                        };
                        let current = instance
                            .fields
                            .get(name)
                            .cloned()
                            .or_else(|| self.class_attribute(&instance.class, name))
                            .ok_or_else(|| format!("{}.{name} is not a field", instance.class))?;
                        let result = binary_values(*op, &current, &right)?;
                        instance.fields.insert(name.clone(), result);
                        local.insert(binding.clone(), Value::Instance(instance));
                        Ok(Flow::Normal)
                    }
                    _ => Err("unsupported augmented assignment target".to_string()),
                }
            }
            Stmt::AssignTargets { targets, value } => {
                let value = self.eval(value, local)?;
                for target in targets {
                    self.assign_target(target, value.clone(), local)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::SetSubscript {
                object,
                index,
                value,
            } => {
                let index = self.eval(index, local)?;
                let value = self.eval(value, local)?;
                set_subscript(local, object, &index, value)?;
                Ok(Flow::Normal)
            }
            Stmt::SetAttribute {
                object,
                name,
                value,
            } => {
                let value = self.eval(value, local)?;
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(Flow::Normal)
                    }
                    _ if self.classes.contains_key(object) => {
                        let attributes = self.class_attributes.entry(object.clone()).or_default();
                        match attributes.iter_mut().find(|(key, _)| key == name) {
                            Some(entry) => entry.1 = value,
                            None => attributes.push((name.clone(), value)),
                        }
                        Ok(Flow::Normal)
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let body = if self.eval(condition, local)?.truthy() {
                    then_body
                } else {
                    else_body
                };
                self.exec_block(body, local)
            }
            Stmt::For {
                target,
                iterable,
                body,
                else_body,
            } => {
                let items = self.eval(iterable, local)?.items()?;
                let mut broke = false;
                for item in items {
                    bind(local, target, item)?;
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => {
                            broke = true;
                            break;
                        }
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                if !broke && !else_body.is_empty() {
                    return self.exec_block(else_body, local);
                }
                Ok(Flow::Normal)
            }
            Stmt::While {
                condition,
                body,
                else_body,
            } => {
                let mut broke = false;
                while self.eval(condition, local)?.truthy() {
                    match self.exec_block(body, local)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => {
                            broke = true;
                            break;
                        }
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                if !broke && !else_body.is_empty() {
                    return self.exec_block(else_body, local);
                }
                Ok(Flow::Normal)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                let mut result = match self.exec_block(body, local) {
                    Ok(flow) if flow == Flow::Normal && !else_body.is_empty() => {
                        self.exec_block(else_body, local)
                    }
                    Ok(flow) => Ok(flow),
                    Err(error) => self.handle_exception(&error, handlers, local),
                };
                if !finally_body.is_empty() {
                    match self.exec_block(finally_body, local) {
                        Ok(Flow::Normal) => {}
                        other => result = other,
                    }
                }
                result
            }
            Stmt::Import { module, alias } => {
                self.load_module(module)?;
                let binding = match alias {
                    Some(alias) => alias.clone(),
                    None => module.split('.').next().unwrap_or(module).to_string(),
                };
                let bound = if alias.is_some() {
                    Value::Module(module.clone())
                } else {
                    Value::Module(module.split('.').next().unwrap_or(module).to_string())
                };
                local.insert(binding, bound);
                Ok(Flow::Normal)
            }
            Stmt::FromImport {
                module,
                level,
                names,
                star,
            } => {
                let module = &self.absolute_module(module, *level)?;
                self.load_module(module)?;
                let exports = self.modules.get(module).cloned().unwrap_or_default();
                if *star {
                    for (name, value) in exports {
                        if !name.starts_with('_') {
                            local.insert(name, value);
                        }
                    }
                } else {
                    for (name, alias) in names {
                        let value = match exports.get(name).cloned() {
                            Some(value) => value,
                            None if *level > 0 => {
                                let submodule = format!("{module}.{name}");
                                self.load_module(&submodule)?;
                                Value::Module(submodule)
                            }
                            None => {
                                return Err(format!(
                                    "ImportError: cannot import name '{name}' from '{module}'"
                                ))
                            }
                        };
                        local.insert(alias.clone().unwrap_or(name.clone()), value);
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Global(names) => {
                if let Some((globals, _)) = self.control_names.last_mut() {
                    globals.extend(names.iter().cloned());
                }
                if let Some(source) = self.global_source.last() {
                    for name in names {
                        if let Some(value) = source.get(name) {
                            local.insert(name.clone(), value.clone());
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Nonlocal(names) => {
                if let Some((_, nonlocals)) = self.control_names.last_mut() {
                    nonlocals.extend(names.iter().cloned());
                }
                // Another closure may have written the shared name since this
                // function was created, so the caller scope wins.
                if let Some(source) = self.global_source.last() {
                    for name in names {
                        if let Some(value) = source.get(name) {
                            local.insert(name.clone(), value.clone());
                        }
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::FunctionDef(function) => {
                let defaults = self.evaluate_defaults(&function.defaults, local)?;
                local.insert(
                    function.name.clone(),
                    Value::Callable {
                        function: std::rc::Rc::new(function.clone()),
                        defaults: std::rc::Rc::new(defaults),
                        closure: Some(std::rc::Rc::new(std::cell::RefCell::new(local.clone()))),
                    },
                );
                Ok(Flow::Normal)
            }
            Stmt::With { items, body } => {
                let mut opened: Vec<(Option<String>, Value)> = Vec::new();
                for (expression, name) in items {
                    let value = self.eval(expression, local)?;
                    if let Some(name) = name {
                        local.insert(name.clone(), value.clone());
                    }
                    opened.push((name.clone(), value));
                }
                let flow = self.exec_block(body, local);
                for (name, value) in opened.into_iter().rev() {
                    // The body may have written through the bound name.
                    let value = match name.and_then(|name| local.get(&name).cloned()) {
                        Some(current) => current,
                        None => value,
                    };
                    close_value(value)?;
                }
                flow
            }
            Stmt::Del(name) => {
                if local.remove(name).is_none() {
                    return Err(format!("NameError: name '{name}' is not defined"));
                }
                Ok(Flow::Normal)
            }
            Stmt::Assert { condition, message } => {
                if self.eval(condition, local)?.truthy() {
                    Ok(Flow::Normal)
                } else {
                    let message = match message {
                        Some(message) => {
                            format!("AssertionError: {}", self.eval(message, local)?.display())
                        }
                        None => "AssertionError: ".to_string(),
                    };
                    Err(message)
                }
            }
            Stmt::Raise(value) => {
                let Some(value) = value else {
                    return Err("RuntimeError: No active exception to reraise".to_string());
                };
                match self.eval(value, local)? {
                    Value::Exception { kind, message } => Err(format!("{kind}: {message}")),
                    other => Err(format!(
                        "TypeError: exceptions must derive from BaseException, got {}",
                        other.type_name()
                    )),
                }
            }
        }
    }

    /// Runs the first handler that matches, or keeps the error.
    pub(super) fn handle_exception(
        &mut self,
        error: &str,
        handlers: &[crate::core::syntax::ast::Handler],
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        let (kind, message) = match error.split_once(": ") {
            Some((kind, message)) => (kind.to_string(), message.to_string()),
            None => ("RuntimeError".to_string(), error.to_string()),
        };
        for handler in handlers {
            let catches = match &handler.exception {
                None => true,
                Some(expression) => exception_kinds(expression)?.iter().any(|wanted| {
                    wanted == &kind
                        || wanted == "Exception"
                        || wanted == "BaseException"
                        || (wanted == "ArithmeticError" && kind == "ZeroDivisionError")
                }),
            };
            if catches {
                if let Some(name) = &handler.name {
                    local.insert(
                        name.clone(),
                        Value::Exception {
                            kind: kind.clone(),
                            message: message.clone(),
                        },
                    );
                }
                return self.exec_block(&handler.body, local);
            }
        }
        Err(error.to_string())
    }

    pub(super) fn exec_block(
        &mut self,
        body: &[Stmt],
        local: &mut HashMap<String, Value>,
    ) -> Result<Flow, String> {
        for statement in body {
            let flow = self.exec(statement, local)?;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    /// A class level attribute of a class or one of its bases.
    pub(super) fn class_attribute(&self, class: &str, name: &str) -> Option<Value> {
        if let Some(attributes) = self.class_attributes.get(class) {
            if let Some((_, value)) = attributes.iter().find(|(key, _)| key == name) {
                return Some(value.clone());
            }
        }
        self.classes.get(class).and_then(|declared| {
            declared
                .bases
                .iter()
                .find_map(|base| self.class_attribute(base, name))
        })
    }

    /// Whether a class is, or inherits from, another class.
    pub(super) fn class_is(&self, class: &str, wanted: &str) -> bool {
        if class == wanted {
            return true;
        }
        self.classes.get(class).is_some_and(|declared| {
            declared
                .bases
                .iter()
                .any(|base| self.class_is(base, wanted))
        })
    }

    /// A method of the bases of a class, for `super()`.
    pub(super) fn method_from_base(&self, class_name: &str, name: &str) -> Option<(String, Function)> {
        let class = self.classes.get(class_name)?;
        for base in &class.bases {
            if let Some(found) = self.class_method(base, name) {
                return Some(found);
            }
        }
        None
    }

    /// A method of a class or of its nearest base, depth first, with the
    /// class that defines it.
    pub(super) fn class_method(&self, class_name: &str, name: &str) -> Option<(String, Function)> {
        let class = self.classes.get(class_name)?;
        if let Some(method) = class.methods.iter().find(|method| method.name == name) {
            return Some((class_name.to_string(), method.clone()));
        }
        for base in &class.bases {
            if let Some(found) = self.class_method(base, name) {
                return Some(found);
            }
        }
        None
    }

    /// Every scope a comprehension body runs in, one per combination of
    /// the clauses.
    pub(super) fn comprehension_scopes(
        &mut self,
        clauses: &[crate::core::syntax::ast::CompClause],
        scope: &mut HashMap<String, Value>,
    ) -> Result<Vec<HashMap<String, Value>>, String> {
        let Some((first, rest)) = clauses.split_first() else {
            return Ok(vec![scope.clone()]);
        };
        let items = self.eval(&first.iterable, scope)?.items()?;
        let mut scopes = Vec::new();
        for item in items {
            let mut inner = scope.clone();
            bind(&mut inner, &first.target, item)?;
            if let Some(condition) = &first.condition {
                if !self.eval(condition, &mut inner)?.truthy() {
                    continue;
                }
            }
            scopes.extend(self.comprehension_scopes(rest, &mut inner)?);
        }
        Ok(scopes)
    }

    /// Replaces the fields of a nested format spec such as `{width}` with
    /// their values.
    pub(super) fn resolve_spec(
        &mut self,
        spec: &str,
        local: &mut HashMap<String, Value>,
    ) -> Result<String, String> {
        let mut output = String::new();
        let mut characters = spec.chars();
        while let Some(character) = characters.next() {
            match character {
                '{' => {
                    let mut source = String::new();
                    for next in characters.by_ref() {
                        if next == '}' {
                            break;
                        }
                        source.push(next);
                    }
                    let expression = crate::core::syntax::parser::parse_expression(&source)?;
                    output.push_str(&self.eval(&expression, local)?.display());
                }
                other => output.push(other),
            }
        }
        Ok(output)
    }

    /// Binds one assignment target, unpacking tuples of names.
    pub(super) fn assign_target(
        &mut self,
        target: &Expr,
        value: Value,
        local: &mut HashMap<String, Value>,
    ) -> Result<(), String> {
        match target {
            Expr::Name(name) => {
                local.insert(name.clone(), value);
                Ok(())
            }
            Expr::Tuple(targets) => {
                let items = match value {
                    Value::List(items) | Value::Tuple(items) => items,
                    other => {
                        return Err(format!("cannot unpack {}", other.type_name()));
                    }
                };
                if items.len() != targets.len() {
                    return Err(format!(
                        "cannot unpack {} values into {} targets",
                        items.len(),
                        targets.len()
                    ));
                }
                for (target, item) in targets.iter().zip(items) {
                    self.assign_target(target, item, local)?;
                }
                Ok(())
            }
            Expr::Attribute {
                value: object,
                name,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                match local.get_mut(object) {
                    Some(Value::Instance(instance)) => {
                        instance.fields.insert(name.clone(), value);
                        Ok(())
                    }
                    _ => Err(format!("cannot set {object}.{name}: not an instance")),
                }
            }
            Expr::Subscript {
                value: object,
                index,
            } => {
                let Expr::Name(object) = &**object else {
                    return Err("unsupported assignment target".to_string());
                };
                let index = self.eval(index, local)?;
                set_subscript(local, object, &index, value)
            }
            _ => Err("unsupported assignment target".to_string()),
        }
    }
}
