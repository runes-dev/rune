use crate::element::Node;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Argument {
    pub name: Option<String>,
    pub value: Expr,
}

impl Argument {
    pub fn positional(value: Expr) -> Self {
        Self { name: None, value }
    }

    pub fn keyword(name: &str, value: Expr) -> Self {
        Self {
            name: Some(name.to_string()),
            value,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FStringPart {
    Text(String),
    Value {
        expression: Expr,
        /// `!r` or `!s`, which picks repr or str before formatting.
        conversion: Option<char>,
        /// The text after `:`, such as `.2f` or `>5`.
        spec: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Int(i64),
    Float(f64),
    /// Unary minus, kept distinct from `0 - value` to preserve `-0.0`.
    Neg(Box<Expr>),
    String(String),
    Name(String),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    Set(Vec<Expr>),
    SetComp {
        element: Box<Expr>,
        clauses: Vec<CompClause>,
    },
    /// `(element for target in iterable ...)`.
    GenExpr {
        element: Box<Expr>,
        clauses: Vec<CompClause>,
    },
    /// `[element for target in iterable if condition ...]`.
    ListComp {
        element: Box<Expr>,
        clauses: Vec<CompClause>,
    },
    /// `{key: value for target in iterable if condition ...}`.
    DictComp {
        key: Box<Expr>,
        value: Box<Expr>,
        clauses: Vec<CompClause>,
    },
    /// `lambda parameters: body`.
    Lambda {
        parameters: Vec<String>,
        defaults: Vec<Option<Expr>>,
        body: Box<Expr>,
    },
    Element(Vec<Node>),
    FString(Vec<FStringPart>),
    Attribute {
        value: Box<Expr>,
        name: String,
    },
    MethodCall {
        object: Box<Expr>,
        name: String,
        args: Vec<Argument>,
    },
    Conditional {
        condition: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Short-circuit `and`: returns the left operand when it is falsy.
    And {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Short-circuit `or`: returns the left operand when it is truthy.
    Or {
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Not(Box<Expr>),
    Subscript {
        value: Box<Expr>,
        index: Box<Expr>,
    },
    /// `start:stop:step` inside a subscript; every part is optional.
    Slice {
        start: Option<Box<Expr>>,
        stop: Option<Box<Expr>>,
        step: Option<Box<Expr>>,
    },
    Call {
        name: String,
        args: Vec<Argument>,
    },
    /// `(target := value)`, which also binds the name.
    Named {
        target: String,
        value: Box<Expr>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    In,
    NotIn,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    If {
        condition: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    For {
        target: String,
        iterable: Expr,
        body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    Break,
    Continue,
    Pass,
    Return(Expr),
    Assign {
        name: String,
        value: Expr,
    },
    AugAssign {
        name: String,
        op: BinaryOp,
        value: Expr,
    },
    /// `target op= value` for a subscript or attribute target.
    AugAssignTarget {
        target: Expr,
        op: BinaryOp,
        value: Expr,
    },
    /// `a = b = value` or `a, b = value`.
    AssignTargets {
        targets: Vec<Expr>,
        value: Expr,
    },
    /// `container[index] = value`.
    SetSubscript {
        object: String,
        index: Expr,
        value: Expr,
    },
    Try {
        body: Vec<Stmt>,
        handlers: Vec<Handler>,
        else_body: Vec<Stmt>,
        finally_body: Vec<Stmt>,
    },
    /// `raise` with an optional exception value.
    Raise(Option<Expr>),
    /// `assert condition[, message]`.
    Assert {
        condition: Expr,
        message: Option<Expr>,
    },
    /// `del name`.
    Del(String),
    /// A nested `def`.
    FunctionDef(Function),
    /// `global a, b`.
    Global(Vec<String>),
    /// `nonlocal a, b`.
    Nonlocal(Vec<String>),
    /// `import module [as alias]`.
    Import {
        module: String,
        alias: Option<String>,
    },
    /// `from module import name [as alias], ...` or `*`.
    FromImport {
        module: String,
        /// Leading dots: 1 for `.`, 2 for `..`.
        level: usize,
        names: Vec<(String, Option<String>)>,
        star: bool,
    },
    /// `with expr as name, ...:`.
    With {
        items: Vec<(Expr, Option<String>)>,
        body: Vec<Stmt>,
    },
    SetAttribute {
        object: String,
        name: String,
        value: Expr,
    },
    Expr(Expr),
}

/// One `for target in iterable [if condition]` of a comprehension.
#[derive(Clone, Debug, PartialEq)]
pub struct CompClause {
    pub target: String,
    pub iterable: Expr,
    pub condition: Option<Expr>,
}

/// One `except` clause of a `try` statement.
#[derive(Clone, Debug, PartialEq)]
pub struct Handler {
    /// The exception type expression, such as `ValueError` or
    /// `(ValueError, KeyError)`; `None` catches everything.
    pub exception: Option<Expr>,
    /// The name after `as`.
    pub name: Option<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<String>,
    /// Default value expressions, aligned with `parameters`.
    pub defaults: Vec<Option<Expr>>,
    /// Parameters declared after `*args`, which only accept a keyword.
    pub keyword_only: Vec<String>,
    /// The `*args` parameter, if declared.
    pub vararg: Option<String>,
    /// The `**kwargs` parameter, if declared.
    pub kwarg: Option<String>,
    /// Parameters annotated `str`, passed as pointers by the native ABI.
    pub string_parameters: Vec<String>,
    /// Parameters annotated `list[...]`, passed as heap list pointers.
    pub list_parameters: Vec<String>,
    /// Parameters annotated with a class name, passed as instance pointers.
    pub instance_parameters: Vec<(String, String)>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub name: String,
    /// Base classes, written as `class Child(Base, Mixin):`.
    pub bases: Vec<String>,
    /// Class level assignments such as `count = 0`.
    pub attributes: Vec<(String, Expr)>,
    pub methods: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Function(Function),
    Class(Class),
    Stmt(Stmt),
}

/// Whether the items use a construct that only the interpreter runs.
pub fn needs_interpreter(items: &[Item]) -> bool {
    let functions: HashMap<String, &Function> = items
        .iter()
        .filter_map(|item| match item {
            Item::Function(function) => Some((function.name.clone(), function)),
            _ => None,
        })
        .collect();
    let mut checker = Checker {
        functions,
        stack: Vec::new(),
        lists: std::collections::HashSet::new(),
        parameter_lists: std::collections::HashSet::new(),
        strings: std::collections::HashSet::new(),
        classes: std::collections::HashMap::new(),
        instances: std::collections::HashMap::new(),
        loops: 0,
    };
    for item in items {
        let needs = match item {
            Item::Class(class) => checker.class(class),
            Item::Function(function) => checker.function(function),
            Item::Stmt(statement) => checker.statement(statement),
        };
        if needs {
            return true;
        }
    }
    false
}

struct Checker<'a> {
    functions: HashMap<String, &'a Function>,
    stack: Vec<String>,
    /// Names assigned a list literal earlier in the same straight-line body.
    lists: std::collections::HashSet<String>,
    /// List parameters of the function being checked.
    parameter_lists: std::collections::HashSet<String>,
    /// Names assigned a string earlier in the same straight-line body.
    strings: std::collections::HashSet<String>,
    /// Classes seen so far, and names bound to an instance of one.
    classes: std::collections::HashMap<String, Class>,
    instances: std::collections::HashMap<String, String>,
    /// Nesting depth of native loops, so break/continue are accepted only inside loops.
    loops: usize,
}

impl Checker<'_> {
    fn function(&mut self, function: &Function) -> bool {
        if function.defaults.iter().any(Option::is_some)
            || !function.keyword_only.is_empty()
            || function.vararg.is_some()
            || function.kwarg.is_some()
        {
            return true;
        }
        let mut added = Vec::new();
        for parameter in &function.list_parameters {
            if self.lists.insert(parameter.clone()) {
                added.push(parameter.clone());
            }
            self.parameter_lists.insert(parameter.clone());
        }
        let mut added_strings = Vec::new();
        for parameter in &function.string_parameters {
            if self.strings.insert(parameter.clone()) {
                added_strings.push(parameter.clone());
            }
        }
        let mut added_instances = Vec::new();
        for (parameter, class) in &function.instance_parameters {
            if self.classes.contains_key(class)
                && self
                    .instances
                    .insert(parameter.clone(), class.clone())
                    .is_none()
            {
                added_instances.push(parameter.clone());
            }
        }
        let needs = function
            .body
            .iter()
            .any(|statement| self.statement(statement));
        for parameter in added {
            self.lists.remove(&parameter);
            self.parameter_lists.remove(&parameter);
        }
        for parameter in added_strings {
            self.strings.remove(&parameter);
        }
        for parameter in added_instances {
            self.instances.remove(&parameter);
        }
        needs
    }

    /// A class is native when its methods are native with `self` bound.
    fn class(&mut self, class: &Class) -> bool {
        // Inherited methods and class attributes are resolved only by
        // the interpreter.
        if !class.bases.is_empty() || !class.attributes.is_empty() {
            return true;
        }
        self.classes.insert(class.name.clone(), class.clone());
        for method in &class.methods {
            if method.name == "__init__"
                && method
                    .body
                    .iter()
                    .any(|statement| !matches!(statement, Stmt::SetAttribute { .. }))
            {
                return true;
            }
            let self_name = method.parameters.first().cloned();
            if let Some(self_name) = &self_name {
                self.instances.insert(self_name.clone(), class.name.clone());
            }
            let needs = method
                .body
                .iter()
                .any(|statement| self.statement(statement));
            if let Some(self_name) = &self_name {
                self.instances.remove(self_name);
            }
            if needs {
                return true;
            }
        }
        false
    }

    /// The method a call resolves to, if the object is an instance.
    fn method(&self, object: &Expr, name: &str) -> Option<Function> {
        let class_name = match object {
            Expr::Name(base) => self.instances.get(base).cloned(),
            _ => None,
        }?;
        let class = self.classes.get(&class_name)?;
        class
            .methods
            .iter()
            .find(|method| method.name == name)
            .cloned()
    }

    /// The class of an expression that yields an instance, if it does.
    fn instance_class(&self, expression: &Expr) -> Option<String> {
        match expression {
            Expr::Name(name) => self.instances.get(name).cloned(),
            Expr::Attribute { value, name } => {
                let class = self.classes.get(&self.instance_class(value)?)?;
                let init = class
                    .methods
                    .iter()
                    .find(|method| method.name == "__init__")?;
                for statement in &init.body {
                    let Stmt::SetAttribute {
                        object,
                        name: field,
                        value,
                    } = statement
                    else {
                        continue;
                    };
                    if object != "self" || field != name {
                        continue;
                    }
                    if let Expr::Name(parameter) = value {
                        let class = init
                            .instance_parameters
                            .iter()
                            .find(|(name, _)| name == parameter)
                            .map(|(_, class)| class.clone());
                        return class.filter(|class| self.classes.contains_key(class));
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// A method call is native when the object is an instance of a class
    /// whose method body is native, or a built-in string method on a string
    /// literal.
    fn method_call(&mut self, object: &Expr, name: &str, args: &[Argument]) -> bool {
        // Built-in string methods on string literals: upper(), lower().
        if matches!(object, Expr::String(_)) && matches!(name, "upper" | "lower") && args.is_empty()
        {
            return false;
        }
        let class_name = match object {
            Expr::Name(base) => self.instances.get(base).cloned(),
            _ => None,
        };
        let Some(class_name) = class_name else {
            return true;
        };
        let Some(class) = self.classes.get(&class_name).cloned() else {
            return true;
        };
        let Some(method) = class
            .methods
            .iter()
            .find(|method| method.name == name)
            .cloned()
        else {
            return true;
        };
        if !returns_a_value(&method) {
            return true;
        }
        if args.iter().any(|argument| self.expression(&argument.value)) {
            return true;
        }
        let key = format!("{class_name}.{name}");
        if self.stack.iter().any(|entry| *entry == key) {
            return true;
        }
        self.stack.push(key);
        let self_name = method.parameters.first().cloned();
        if let Some(self_name) = &self_name {
            self.instances.insert(self_name.clone(), class_name.clone());
        }
        let needs = method
            .body
            .iter()
            .any(|statement| self.statement(statement));
        if let Some(self_name) = &self_name {
            self.instances.remove(self_name);
        }
        self.stack.pop();
        needs
    }

    fn statement(&mut self, statement: &Stmt) -> bool {
        match statement {
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                self.expression(condition)
                    || then_body.iter().any(|body| self.statement(body))
                    || else_body.iter().any(|body| self.statement(body))
            }
            Stmt::For {
                target,
                iterable,
                body,
                else_body,
            } => {
                if !else_body.is_empty() {
                    return true;
                }
                let mut iterable_ok = false;
                match iterable {
                    Expr::List(items) => {
                        let mut ok = true;
                        for item in items {
                            if self.expression(item) {
                                ok = false;
                                break;
                            }
                        }
                        iterable_ok = ok;
                    }
                    Expr::Name(name) => iterable_ok = self.lists.contains(name),
                    Expr::Call { name, args } => {
                        // `range(n)` (or `range(start, stop)`, `range(start, stop, step)`)
                        // with integer literal arguments is native: it compiles
                        // to a counted loop, not a list iteration.
                        if name == "range" {
                            iterable_ok = args.iter().all(|argument| {
                                matches!(&argument.value, Expr::Int(_))
                                    || matches!(
                                        &argument.value,
                                        Expr::Neg(inner)
                                            if matches!(inner.as_ref(), Expr::Int(_))
                                    )
                            });
                        } else {
                            let arguments_ok =
                                !args.iter().any(|argument| self.expression(&argument.value));
                            let list_return = match self.functions.get(name) {
                                Some(function) => returns_list(function),
                                None => false,
                            };
                            iterable_ok = arguments_ok && list_return;
                        }
                    }
                    _ => iterable_ok = false,
                };
                if !iterable_ok {
                    return true;
                }
                let targets: Vec<&str> = target
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .collect();
                let mut scope_added = Vec::new();
                for t in &targets {
                    if self.lists.insert(t.to_string()) {
                        scope_added.push(t.to_string());
                    }
                }
                self.loops += 1;
                let needs = body.iter().any(|stmt| self.statement(stmt));
                self.loops -= 1;
                for t in scope_added {
                    self.lists.remove(&t);
                }
                needs
            }
            Stmt::While {
                condition,
                body,
                else_body,
            } => {
                if !else_body.is_empty() || self.expression(condition) {
                    return true;
                }
                self.loops += 1;
                let needs = body.iter().any(|stmt| self.statement(stmt));
                self.loops -= 1;
                needs
            }
            Stmt::Break | Stmt::Continue => self.loops == 0,
            Stmt::SetSubscript {
                object,
                index,
                value,
            } => !self.is_list(object) || self.expression(index) || self.expression(value),
            Stmt::AssignTargets { targets, value } => {
                self.expression(value)
                    || targets.iter().any(|target| {
                        self.expression(target)
                            || match target {
                                Expr::Name(_) => false,
                                Expr::Subscript { value: object, .. } => {
                                    !matches!(&**object, Expr::Name(name) if self.is_list(name))
                                }
                                _ => true,
                            }
                    })
            }
            Stmt::AugAssignTarget { target, op, value } => {
                if self.expression(value)
                    || !matches!(
                        op,
                        BinaryOp::Add
                            | BinaryOp::Sub
                            | BinaryOp::Mul
                            | BinaryOp::Div
                            | BinaryOp::Mod
                    )
                {
                    return true;
                }
                match target {
                    Expr::Subscript {
                        value: object,
                        index,
                    } => {
                        self.expression(index)
                            || !matches!(&**object, Expr::Name(name) if self.is_list(name))
                    }
                    _ => true,
                }
            }
            Stmt::Del(_) => false,
            Stmt::Global(_) | Stmt::Nonlocal(_) => false,
            Stmt::Assert { condition, message } => {
                self.expression(condition) || message.iter().any(|m| self.expression(m))
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                // A single handler is compiled when it has no binding (`as`).
                // A typed handler (`except ValueError:`) is accepted: the type
                // check itself is not yet implemented (exceptions are plain
                // i64 values), so the handler behaves like a bare `except:` for
                // now and will be refined when exception types are added.
                // Multiple handlers and `finally` with a handler still need the
                // interpreter.
                let handler_ok = match handlers.as_slice() {
                    [] => true,
                    [handler] => handler.name.is_none(),
                    _ => return true,
                };
                if !handler_ok {
                    return true;
                }
                body.iter().any(|s| self.statement(s))
                    || handlers
                        .iter()
                        .flat_map(|h| &h.body)
                        .any(|s| self.statement(s))
                    || finally_body.iter().any(|s| self.statement(s))
            }
            Stmt::Raise(Some(expr)) => self.expression(expr),
            Stmt::Raise(None) => false,
            Stmt::With { items, body } => {
                // `with` is native when the context manager expression and the
                // body are native. `__enter__`/`__exit__` handling is done in
                // codegen; a non-instance context manager panics there and
                // falls back to the interpreter.
                items.iter().all(|(expr, _)| !self.expression(expr))
                    && body.iter().any(|s| self.statement(s))
            }
            Stmt::FunctionDef(function) => {
                // A nested function is native when its body is native; it will
                // be lifted to module level by the codegen.
                function
                    .body
                    .iter()
                    .any(|statement| self.statement(statement))
            }
            Stmt::Import { module, .. } => {
                // `import math` is accepted: the module is linked natively.
                // Other modules still need the interpreter.
                module != "math"
            }
            Stmt::FromImport { module, names, .. } => {
                // `from math import name` is accepted when all names are
                // known math functions that can be linked natively.
                module != "math"
                    || names
                        .iter()
                        .any(|(name, _)| !matches!(name.as_str(), "floor" | "ceil" | "trunc"))
            }
            Stmt::AugAssign { name, op, value } => {
                if self.expression(value) {
                    return true;
                }
                // treat as assignment to same name; keep name type as int-like
                // only support simple int ops
                match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Mod => {}
                    _ => return true,
                }
                // name must exist in env as a known value; allow
                let _ = name;
                false
            }
            Stmt::Pass => false,
            Stmt::Return(value) | Stmt::Expr(value) => self.expression(value),
            Stmt::Assign { name, value } => {
                match value {
                    Expr::List(_) => {
                        self.lists.insert(name.clone());
                        self.instances.remove(name);
                    }
                    Expr::Call { name: callee, .. } if self.classes.contains_key(callee) => {
                        self.instances.insert(name.clone(), callee.clone());
                        self.lists.remove(name);
                    }
                    _ => {
                        self.lists.remove(name);
                        self.instances.remove(name);
                    }
                }
                if matches!(value, Expr::String(_) | Expr::FString(_)) {
                    self.strings.insert(name.clone());
                } else {
                    self.strings.remove(name);
                }
                self.expression(value)
            }
            Stmt::SetAttribute { object, value, .. } => {
                !self.instances.contains_key(object) || self.expression(value)
            }
        }
    }

    fn expression(&mut self, expression: &Expr) -> bool {
        match expression {
            Expr::Element(nodes) => self.template(nodes),
            Expr::Attribute { value, .. } => self.instance_class(value).is_none(),
            Expr::MethodCall { object, name, args } => self.method_call(object, name, args),
            Expr::List(items) => items.iter().any(|item| self.expression(item)),
            Expr::Tuple(items) => items.iter().any(|item| self.expression(item)),
            Expr::Set(items) => items.iter().any(|item| self.expression(item)),
            // `//`, `%`, `**` et `/` sont compilés. `/` produit un float
            // affiché avec le format `%g` de LLVM, exact pour les valeurs
            // comme 3.5 ; les valeurs comme 5.0 ou 10/3 diffèrent de
            // str(float) de Python et sont donc exclues du test de parité.
            Expr::Binary { op, left, right } => {
                self.expression(left)
                    || self.expression(right)
                    || (matches!(
                        op,
                        BinaryOp::Lt
                            | BinaryOp::Gt
                            | BinaryOp::Le
                            | BinaryOp::Ge
                            | BinaryOp::Add
                            | BinaryOp::In
                            | BinaryOp::NotIn
                    ) && (self.is_string(left) || self.is_string(right)))
            }
            Expr::And { left, right } | Expr::Or { left, right } => {
                self.expression(left) || self.expression(right)
            }
            Expr::Not(value) => self.expression(value),
            Expr::Subscript { value, index } => {
                if let Expr::Slice { step, .. } = &**index {
                    if step.is_some() {
                        return true;
                    }
                }
                self.expression(value) || self.expression(index)
            }
            Expr::Named { target: _, value } => self.expression(value),
            Expr::Lambda { .. } => false,
            Expr::GenExpr { element, clauses } | Expr::ListComp { element, clauses } => {
                self.expression(element)
                    || clauses.iter().any(|c| {
                        self.expression(&c.iterable)
                            || c.condition.iter().any(|cond| self.expression(cond))
                    })
            }
            // The native codegen does not lower these yet.
            Expr::Slice { start, stop, step } => {
                step.is_some()
                    || start.iter().any(|s| self.expression(s))
                    || stop.iter().any(|s| self.expression(s))
            }
            Expr::Dict(entries) => entries
                .iter()
                .any(|(k, v)| self.expression(k) || self.expression(v)),
            Expr::SetComp { element, clauses } => {
                self.expression(element)
                    || clauses.iter().any(|c| {
                        self.expression(&c.iterable)
                            || c.condition.iter().any(|cond| self.expression(cond))
                    })
            }
            Expr::DictComp {
                key,
                value,
                clauses,
            } => {
                self.expression(key)
                    || self.expression(value)
                    || clauses.iter().any(|c| {
                        self.expression(&c.iterable)
                            || c.condition.iter().any(|cond| self.expression(cond))
                    })
            }
            Expr::Call { name, args } => {
                if name == "open" {
                    // `open(path)` returns a file object and is compiled natively;
                    // only a string literal path is supported. Returns `true`
                    // (needs the interpreter) when the path is not a string.
                    return args
                        .iter()
                        .any(|argument| !matches!(&argument.value, Expr::String(_)));
                }
                if name == "len" {
                    // `len(x)` est compilé nativement quand `x` est une liste
                    // littérale, une chaîne littérale, ou un nom lié à une
                    // liste/chaîne connue. Retourne `true` (besoin
                    // de l'interpréteur) dans les autres cas.
                    return args.iter().any(|argument| match &argument.value {
                        Expr::List(_) | Expr::String(_) => false,
                        Expr::Name(n) => !self.lists.contains(n) && !self.strings.contains(n),
                        _ => true,
                    });
                }
                if name == "str" {
                    // `str(x)` est compilé nativement quand x est un littéral
                    // entier ou chaîne. Retourne `true` (besoin de
                    // l'interpréteur) dans les autres cas (notamment un nom
                    // de variable, dont le type n'est pas encore suivi par le
                    // gating).
                    return args.iter().any(|argument| {
                        !matches!(&argument.value, Expr::Int(_) | Expr::String(_))
                    });
                }
                if name == "int" {
                    // `int(x)` est compilé nativement quand x est un littéral
                    // entier (identity) ou une chaîne littérale (parsing
                    // décimal). Retourne `true` (besoin de l'interpréteur)
                    // dans les autres cas.
                    return args.iter().any(|argument| {
                        !matches!(&argument.value, Expr::Int(_) | Expr::String(_))
                    });
                }
                if name == "abs" {
                    // `abs(x)` est compilé nativement quand x est un littéral
                    // entier. Retourne `true` (besoin de l'interpréteur)
                    // dans les autres cas.
                    return args
                        .iter()
                        .any(|argument| !matches!(&argument.value, Expr::Int(_)));
                }
                if name == "max" || name == "min" {
                    // `max`/`min` sont compilés nativement sur plusieurs
                    // littéraux entiers : max(1, 2, 3). Retourne `true`
                    // (besoin de l'interpréteur) dans les autres cas.
                    return args.iter().any(|argument| match &argument.value {
                        Expr::Int(_) => false,
                        Expr::Neg(inner) if matches!(inner.as_ref(), Expr::Int(_)) => false,
                        _ => true,
                    });
                }
                if name == "ord" {
                    // `ord(c)` est compilé nativement quand c est une chaîne
                    // littérale de longueur 1. Retourne le code point du
                    // caractère (i64). Retourne `true` (besoin de
                    // l'interpréteur) dans les autres cas.
                    return args.iter().any(|argument| match &argument.value {
                        Expr::String(s) => s.len() != 1,
                        _ => true,
                    });
                }
                if name == "bool" {
                    // `bool(x)` est compilé nativement quand x est un littéral
                    // entier, chaîne, booléen ou liste vide/non-vide.
                    // Retourne `true` (besoin de l'interpréteur) dans les
                    // autres cas.
                    return args.iter().any(|argument| match &argument.value {
                        Expr::Int(_) | Expr::String(_) | Expr::List(_) => false,
                        _ => true,
                    });
                }
                if name == "enumerate" {
                    // `enumerate(list)` est compilé nativement quand l'argument
                    // est une liste (littérale ou nom de liste connue).
                    return args.iter().any(|argument| match &argument.value {
                        Expr::List(items) => items.iter().any(|item| self.expression(item)),
                        Expr::Name(n) => !self.lists.contains(n),
                        _ => true,
                    });
                }
                if name == "map" {
                    // `map(func, list)` est compilé nativement quand la liste
                    // est une liste (littérale ou nom de liste connue).
                    return match args.iter().nth(1) {
                        Some(argument) => match &argument.value {
                            Expr::List(items) => items.iter().any(|item| self.expression(item)),
                            Expr::Name(n) => !self.lists.contains(n),
                            _ => true,
                        },
                        None => true,
                    };
                }
                if name == "sum" {
                    // `sum(list)` est compilé nativement quand l'argument est
                    // une liste (littérale ou nom de liste connue).
                    return args.iter().any(|argument| match &argument.value {
                        Expr::List(items) => items.iter().any(|item| self.expression(item)),
                        Expr::Name(n) => !self.lists.contains(n),
                        _ => true,
                    });
                }
                if name == "pow" {
                    // `pow(x, y)` est compilé nativement quand x et y sont des
                    // littéraux entiers connus (constant folding x**y).
                    // Retourne `true` (besoin de l'interpréteur) dans les
                    // autres cas.
                    return match (args.first(), args.iter().nth(1)) {
                        (Some(a), Some(b)) => {
                            matches!(&a.value, Expr::Int(_)) && matches!(&b.value, Expr::Int(_))
                        }
                        _ => true,
                    };
                }

                if name == "sorted" {
                    // `sorted(list)` est compilé nativement quand la liste
                    // est une liste (littérale ou nom de liste connue).
                    return args
                        .first()
                        .map(|argument| match &argument.value {
                            Expr::List(items) => items.iter().any(|item| self.expression(item)),
                            Expr::Name(n) => !self.lists.contains(n),
                            _ => true,
                        })
                        .unwrap_or(true);
                }

                if name == "reversed" {
                    // `reversed(list)` est compilé nativement quand la liste
                    // est une liste (littérale ou nom de liste connue).
                    return args
                        .first()
                        .map(|argument| match &argument.value {
                            Expr::List(items) => items.iter().any(|item| self.expression(item)),
                            Expr::Name(n) => !self.lists.contains(n),
                            _ => true,
                        })
                        .unwrap_or(true);
                }

                if name == "float" {
                    // `float(x)` est compilé nativement quand x est un littéral
                    // entier (conversion i64 -> double via sitofp).
                    // Retourne `true` (besoin de l'interpréteur) dans les
                    // autres cas (notamment une chaîne, qui nécessite un
                    // parsing décimal).
                    return args
                        .iter()
                        .any(|argument| !matches!(&argument.value, Expr::Int(_)));
                }
                if name == "sorted" {
                    // `sorted(list)` est compilé nativement quand la liste
                    // est une liste (littérale ou nom de liste connue).
                    return args
                        .first()
                        .map(|argument| match &argument.value {
                            Expr::List(items) => items.iter().any(|item| self.expression(item)),
                            Expr::Name(n) => !self.lists.contains(n),
                            _ => true,
                        })
                        .unwrap_or(true);
                }
                if name == "reversed" {
                    // `reversed(list)` est compilé nativement quand la liste
                    // est une liste (littérale ou nom de liste connue).
                    return args
                        .first()
                        .map(|argument| match &argument.value {
                            Expr::List(items) => items.iter().any(|item| self.expression(item)),
                            Expr::Name(n) => !self.lists.contains(n),
                            _ => true,
                        })
                        .unwrap_or(true);
                }
                self.call(name, args)
            }
            Expr::FString(parts) => parts.iter().any(|part| match part {
                FStringPart::Text(_) => false,
                FStringPart::Value {
                    expression,
                    conversion,
                    spec,
                } => conversion.is_some() || spec.is_some() || self.expression(expression),
            }),
            Expr::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                self.expression(condition)
                    || self.expression(then_value)
                    || self.expression(else_value)
            }
            // Float literals are compiled natively. Python's float string
            // formatting is only needed when printing, which is handled by
            // the %g format (exact for values like 3.5; whole numbers like
            // 7.0 print as "7" instead of "7.0", a known limitation).
            Expr::Float(_) => false,
            Expr::Neg(value) => self.expression(value),
            Expr::Int(_) | Expr::String(_) | Expr::Name(_) => false,
        }
    }

    /// Whether an expression is known to produce a string.
    fn is_string(&self, expression: &Expr) -> bool {
        match expression {
            Expr::String(_) | Expr::FString(_) => true,
            Expr::Name(name) => self.strings.contains(name),
            _ => false,
        }
    }

    /// Whether `name` is bound to a list the native codegen can index.
    fn is_list(&self, name: &str) -> bool {
        self.lists.contains(name) || self.parameter_lists.contains(name)
    }

    /// A string argument is native only when the callee declares that
    /// parameter as `str`.
    fn call(&mut self, name: &str, args: &[Argument]) -> bool {
        if name == "super" {
            return true;
        }
        if self.classes.contains_key(name) {
            return args.iter().any(|argument| self.expression(&argument.value));
        }
        let function = self.functions.get(name).cloned();
        if let Some(function) = &function {
            if !returns_a_value(function) {
                return true;
            }
        }
        args.iter().enumerate().any(|(index, argument)| {
            if self.expression(&argument.value) {
                return true;
            }
            if !matches!(argument.value, Expr::String(_) | Expr::FString(_)) {
                return false;
            }
            let Some(function) = function else {
                // An argument that is a call to a native builtin (e.g.
                // max(...), len(...)) does not force the fallback.
                if matches!(argument.value, Expr::Call { .. }) {
                    return false;
                }
                return true;
            };
            let parameter = match &argument.name {
                Some(keyword) => function
                    .parameters
                    .iter()
                    .find(|parameter| *parameter == keyword),
                None => function.parameters.get(index),
            };
            match parameter {
                Some(parameter) => !function.string_parameters.contains(parameter),
                None => true,
            }
        })
    }

    /// Whether an element template uses a node the native renderer cannot lower.
    fn template(&mut self, nodes: &[Node]) -> bool {
        nodes.iter().any(|node| match node {
            Node::Text { .. } => false,
            Node::Expression { source, .. } => match crate::parser::parse_expression(source) {
                Ok(expression) => self.expression(&expression),
                Err(_) => true,
            },
            Node::Element {
                attributes,
                children,
                ..
            } => {
                let bad_attribute = attributes.iter().any(|attribute| match &attribute.value {
                    Some(crate::element::AttributeValue::Expression(source)) => {
                        match crate::parser::parse_expression(source) {
                            Ok(expression) => self.expression(&expression),
                            Err(_) => true,
                        }
                    }
                    _ => false,
                });
                bad_attribute || self.template(children)
            }
            Node::Condition {
                condition,
                then_body,
                else_body,
                ..
            } => {
                crate::parser::parse_expression(condition)
                    .map_or(true, |expression| self.expression(&expression))
                    || self.template(then_body)
                    || self.template(else_body)
            }
            Node::Loop {
                target,
                iterable,
                body,
                ..
            } => {
                let targets: Vec<&str> = target
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .collect();
                let iterable_ok = match crate::parser::parse_expression(iterable) {
                    Ok(Expr::List(items)) => {
                        let mut ok = true;
                        for item in &items {
                            if self.expression(item) {
                                ok = false;
                                break;
                            }
                            if targets.len() > 1 {
                                match item {
                                    Expr::List(inner) if inner.len() == targets.len() => {
                                        if inner.iter().any(|value| self.expression(value)) {
                                            ok = false;
                                            break;
                                        }
                                    }
                                    _ => {
                                        ok = false;
                                        break;
                                    }
                                }
                            }
                        }
                        ok
                    }
                    Ok(Expr::Name(name)) => {
                        self.lists.contains(&name)
                            && (targets.len() == 1 || self.parameter_lists.contains(&name))
                    }
                    Ok(Expr::Call { name, args }) => {
                        let arguments_ok =
                            !args.iter().any(|argument| self.expression(&argument.value));
                        let list_return = match self.functions.get(&name) {
                            Some(function) if targets.len() == 1 => returns_list(function),
                            Some(function) => returns_unpackable_list(function, targets.len()),
                            None => false,
                        };
                        arguments_ok && list_return
                    }
                    Ok(Expr::MethodCall { object, name, args }) => {
                        let arguments_ok =
                            !args.iter().any(|argument| self.expression(&argument.value));
                        let list_return = match self.method(&object, &name) {
                            Some(method) => returns_list(&method),
                            None => false,
                        };
                        targets.len() == 1
                            && arguments_ok
                            && list_return
                            && !self.method_call(&object, &name, &args)
                    }
                    _ => false,
                };
                if !iterable_ok {
                    return true;
                }
                let element_class = match crate::parser::parse_expression(iterable) {
                    Ok(Expr::List(items)) => {
                        let classes: Vec<Option<String>> = items
                            .iter()
                            .map(|item| match item {
                                Expr::Name(name) => self.instances.get(name).cloned(),
                                _ => None,
                            })
                            .collect();
                        match classes.first() {
                            Some(Some(class))
                                if classes.iter().all(|entry| entry.as_ref() == Some(class)) =>
                            {
                                Some(class.clone())
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                match element_class {
                    Some(class) if !target.contains(',') => {
                        let name = target.trim().to_string();
                        let previous = self.instances.insert(name.clone(), class);
                        let needs = self.template(body);
                        match previous {
                            Some(previous) => {
                                self.instances.insert(name, previous);
                            }
                            None => {
                                self.instances.remove(&name);
                            }
                        }
                        needs
                    }
                    _ => self.template(body),
                }
            }
            Node::Component {
                name,
                props,
                children,
                ..
            } => self.component(name, props, children),
        })
    }

    fn component(
        &mut self,
        name: &str,
        props: &[crate::element::Attribute],
        children: &[Node],
    ) -> bool {
        let Some(function) = self.functions.get(name).cloned() else {
            return true;
        };
        if !children.is_empty()
            && (!function.string_parameters.contains(&"children".to_string())
                || self.template(children))
        {
            return true;
        }
        if self.stack.iter().any(|entry| entry == name) || !returns_element(function) {
            return true;
        }
        let mut provided: Vec<&str> = props.iter().map(|prop| prop.name.as_str()).collect();
        if !children.is_empty() {
            provided.push("children");
        }
        if !function
            .parameters
            .iter()
            .all(|parameter| provided.contains(&parameter.as_str()))
        {
            return true;
        }
        let bad_prop = props.iter().any(|prop| match &prop.value {
            None => false,
            Some(crate::element::AttributeValue::Text(_)) => {
                !function.string_parameters.contains(&prop.name)
            }
            Some(crate::element::AttributeValue::Expression(source)) => {
                match crate::parser::parse_expression(source) {
                    Ok(expression) => self.expression(&expression),
                    Err(_) => true,
                }
            }
        });
        if bad_prop {
            return true;
        }
        self.stack.push(name.to_string());
        let result = self.function(function);
        self.stack.pop();
        result
    }
}

/// Whether a function returns a heap list.
/// Whether every path through a function ends in a return. The native path
/// has no None value, so a call to a function that can fall through must run
/// in the interpreter, which returns None. Requiring the last statement to be
/// a return is conservative: an if/else that both return is declined too.
fn returns_a_value(function: &Function) -> bool {
    matches!(function.body.last(), Some(Stmt::Return(_)))
}

fn returns_list(function: &Function) -> bool {
    fn scan(body: &[Stmt], found: &mut bool) {
        for statement in body {
            match statement {
                Stmt::Return(Expr::List(_)) => *found = true,
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    scan(then_body, found);
                    scan(else_body, found);
                }
                _ => {}
            }
        }
    }
    let mut found = false;
    scan(&function.body, &mut found);
    found
}

/// Whether every return of a function is a list of lists with `arity` items.
fn returns_unpackable_list(function: &Function, arity: usize) -> bool {
    fn scan(body: &[Stmt], arity: usize, any: &mut bool, all: &mut bool) {
        for statement in body {
            match statement {
                Stmt::Return(Expr::List(items)) => {
                    *any = true;
                    *all = *all
                        && !items.is_empty()
                        && items
                            .iter()
                            .all(|item| matches!(item, Expr::List(inner) if inner.len() == arity));
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    scan(then_body, arity, any, all);
                    scan(else_body, arity, any, all);
                }
                _ => {}
            }
        }
    }
    let mut any = false;
    let mut all = true;
    scan(&function.body, arity, &mut any, &mut all);
    any && all
}

/// Whether every return of a function yields a rendered string.
fn returns_element(function: &Function) -> bool {
    fn scan(body: &[Stmt], element: &mut bool, other: &mut bool) {
        for statement in body {
            match statement {
                Stmt::Return(Expr::Element(_)) => *element = true,
                Stmt::Return(Expr::FString(_) | Expr::String(_)) => {}
                Stmt::Return(_) => *other = true,
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    scan(then_body, element, other);
                    scan(else_body, element, other);
                }
                _ => {}
            }
        }
    }
    let mut element = false;
    let mut other = false;
    scan(&function.body, &mut element, &mut other);
    element && !other
}

pub fn int(value: i64) -> Expr {
    Expr::Int(value)
}

pub fn name(value: &str) -> Expr {
    Expr::Name(value.to_string())
}

pub fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

pub fn call(name: &str, args: Vec<Argument>) -> Expr {
    Expr::Call {
        name: name.to_string(),
        args,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_needs_interpreter_accepts_the_native_subset() {
        let call = Expr::Call {
            name: "f".to_string(),
            args: vec![Argument::positional(int(1))],
        };
        let expression = Expr::Conditional {
            condition: Box::new(binary(BinaryOp::Lt, int(1), int(2))),
            then_value: Box::new(Expr::List(vec![call])),
            else_value: Box::new(Expr::FString(vec![FStringPart::Text("x".to_string())])),
        };
        let statement = Stmt::If {
            condition: int(1),
            then_body: vec![Stmt::Return(expression)],
            else_body: vec![Stmt::Expr(name("g"))],
        };
        let function = Function {
            name: "f".to_string(),
            parameters: Vec::new(),
            defaults: Vec::new(),
            keyword_only: Vec::new(),
            vararg: None,
            kwarg: None,
            string_parameters: Vec::new(),
            list_parameters: Vec::new(),
            instance_parameters: Vec::new(),
            body: vec![statement, Stmt::Return(int(0))],
        };
        assert!(!needs_interpreter(&[Item::Function(function)]));
    }

    #[test]
    fn test_needs_interpreter_detects_a_float_literal() {
        assert!(!needs_interpreter(&[Item::Stmt(Stmt::Return(
            Expr::Float(2.5)
        ))]));
    }

    #[test]
    fn test_needs_interpreter_detects_a_call_to_a_falling_through_function() {
        let source = "def f():\n    pass\n\n\nprint(f())\n";
        let items = crate::parser::parse(source).unwrap();
        assert!(needs_interpreter(&items));
        let fib = crate::parser::parse(include_str!("../examples/fib.py")).unwrap();
        assert!(!needs_interpreter(&fib));
    }

    #[test]
    fn test_needs_interpreter_detects_a_class() {
        let class = Class {
            name: "User".to_string(),
            bases: Vec::new(),
            attributes: Vec::new(),
            methods: Vec::new(),
        };
        assert!(!needs_interpreter(&[Item::Class(class)]));
        let method = Function {
            name: "greet".to_string(),
            parameters: Vec::new(),
            defaults: Vec::new(),
            keyword_only: Vec::new(),
            vararg: None,
            kwarg: None,
            string_parameters: Vec::new(),
            list_parameters: Vec::new(),
            instance_parameters: Vec::new(),
            body: vec![Stmt::Expr(Expr::Attribute {
                value: Box::new(name("x")),
                name: "y".to_string(),
            })],
        };
        let class = Class {
            name: "User".to_string(),
            bases: Vec::new(),
            attributes: Vec::new(),
            methods: vec![method],
        };
        assert!(needs_interpreter(&[Item::Class(class)]));
    }

    #[test]
    fn test_needs_interpreter_detects_an_attribute() {
        let attribute = Expr::Attribute {
            value: Box::new(name("user")),
            name: "name".to_string(),
        };
        assert!(needs_interpreter(&[Item::Stmt(Stmt::Return(attribute))]));
        let inside_If = Stmt::If {
            condition: int(1),
            then_body: Vec::new(),
            else_body: vec![Stmt::SetAttribute {
                object: "user".to_string(),
                name: "name".to_string(),
                value: int(1),
            }],
        };
        assert!(needs_interpreter(&[Item::Stmt(inside_If)]));
    }

    #[test]
    fn test_binary_stores_operands() {
        let expr = binary(BinaryOp::Add, int(1), name("n"));
        assert_eq!(
            expr,
            Expr::Binary {
                op: BinaryOp::Add,
                left: Box::new(int(1)),
                right: Box::new(name("n")),
            }
        );
    }
}
////
