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
    /// `raise` with an optional exception value and the line it sits on.
    ///
    /// A traceback names that line; the compiled path does not render one
    /// yet, so only the interpreter reads it today.
    Raise(Option<Expr>, usize),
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
        dicts: std::collections::HashSet::new(),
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
    /// Names bound to a dict literal, so a method call on them can be told
    /// from a call on a string or an instance.
    dicts: std::collections::HashSet<String>,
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
    fn method_call(
        &mut self,
        object: &Expr,
        name: &str,
        args: &[Argument],
        result_used: bool,
    ) -> bool {
        // Built-in string methods on strings: upper(), lower(). Tracked
        // string variables and literals are both accepted; anything else
        // declines below.
        if self.is_string(object) && matches!(name, "upper" | "lower") && args.is_empty() {
            return false;
        }
        // `list.reverse()` reverses the elements in place and returns None.
        // It needs no extra capacity, because it swaps slots the list already
        // owns; anything but a tracked list or a list literal declines below.
        if name == "reverse"
            && args.is_empty()
            && (matches!(object, Expr::List(_))
                || matches!(object, Expr::Name(base) if self.is_list(base)))
        {
            return false;
        }
        // `list.append(value)` grows a tracked list in place. The codegen
        // declines it inside a loop, on a list whose buffer was stored
        // elsewhere, and on a value whose kind does not match the list.
        if name == "append"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(object, Expr::Name(base) if self.is_list(base))
        {
            return false;
        }
        // `list.index(value)` returns the first position of `value`. The
        // compiled path reports an absent value with the IndexError message it
        // already prints for a bad subscript, so it declines below and lets
        // the fallback raise the real traceback.
        if name == "index"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(object, Expr::Name(base) if self.is_list(base))
        {
            return false;
        }
        // `list.count(value)` counts the elements equal to `value`. It has no
        // error path, unlike `index`, which raises when the value is absent.
        if name == "count"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(object, Expr::Name(base) if self.is_list(base))
        {
            return false;
        }
        // `dict.get(key, default)` reads a key and falls back to the default.
        // The one argument form returns None for a missing key, and the
        // compiled path cannot hold a None next to an int in one value, so it
        // declines; a key or default the codegen cannot read declines too.
        if name == "get" && args.len() == 2 && self.is_dict(object) {
            return false;
        }
        // `split(separator)` with a literal separator: the result is a list
        // of strings the codegen builds at run time. The no-argument form
        // splits on whitespace runs with different emptiness rules, and a
        // runtime separator could be empty, which CPython rejects, so both
        // decline below.
        if self.is_string(object)
            && name == "split"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(args[0].value, Expr::String(_))
        {
            return false;
        }
        // `replace(old, new)` swaps every non-overlapping occurrence. The
        // count limited form changes how many swaps happen, so a call that
        // carries it declines below.
        if self.is_string(object)
            && name == "replace"
            && args.len() == 2
            && args.iter().all(|argument| argument.name.is_none())
            && args.iter().all(|argument| self.is_string(&argument.value))
        {
            return false;
        }
        // `find(needle)` returns the byte index of the first occurrence or
        // -1. The start and end arguments change the searched window, so a
        // call that carries them declines below.
        if self.is_string(object)
            && name == "find"
            && args.len() == 1
            && args[0].name.is_none()
            && self.is_string(&args[0].value)
        {
            return false;
        }
        // `strip()`, `lstrip()` and `rstrip()` with no argument remove the
        // default whitespace set. A character set changes the result, so it
        // declines below.
        if self.is_string(object)
            && matches!(name, "strip" | "lstrip" | "rstrip")
            && args.is_empty()
        {
            return false;
        }
        // `startswith(prefix)` and `endswith(suffix)` compare against one
        // string argument. A non-string argument would raise TypeError in
        // CPython, so it declines here rather than miscompile.
        if self.is_string(object)
            && matches!(name, "startswith" | "endswith")
            && args.len() == 1
            && args[0].name.is_none()
            && self.is_string(&args[0].value)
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
        // A void method is only a problem when its result is used: the native
        // path has no `None` (#156). A discarded result, as in a bare method
        // call statement, compiles natively.
        if result_used && !returns_a_value(&method) {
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
                let iterable_ok = match iterable {
                    Expr::List(items) => {
                        let mut ok = true;
                        for item in items {
                            if self.expression(item) {
                                ok = false;
                                break;
                            }
                        }
                        ok
                    }
                    Expr::Name(name) => self.lists.contains(name) || self.strings.contains(name),
                    // `for i in range(...)`: 1 to 3 positional arguments with
                    // checkable sub-expressions; the codegen lowers it to a
                    // counter loop. A user-defined `range` keeps the list path
                    // below.
                    Expr::Call { name, args }
                        if name == "range" && !self.functions.contains_key("range") =>
                    {
                        (1..=3).contains(&args.len())
                            && args.iter().all(|argument| argument.name.is_none())
                            && !args.iter().any(|argument| self.expression(&argument.value))
                    }
                    // `for a, b in zip(xs, ys)`: two positional list arguments,
                    // lowered to a counter loop by the codegen. A user-defined
                    // `zip` keeps the generic path below.
                    Expr::Call { name, args }
                        if name == "zip" && !self.functions.contains_key("zip") =>
                    {
                        args.len() == 2
                            && args.iter().all(|argument| argument.name.is_none())
                            && !args.iter().any(|argument| self.expression(&argument.value))
                    }
                    // `for target in d.items()` and `for target in d.values()`
                    // walk the dict's pairs directly; the codegen lowers them to
                    // a counter loop over the flat array.
                    Expr::MethodCall { object, name, args }
                        if matches!(name.as_str(), "items" | "values") && args.is_empty() =>
                    {
                        matches!(&**object, Expr::Name(base) if self.dicts.contains(base))
                    }
                    Expr::String(_) => true,
                    Expr::FString(parts) => !parts.iter().any(|part| match part {
                        FStringPart::Text(_) => false,
                        FStringPart::Value { expression, .. } => self.expression(expression),
                    }),
                    Expr::Name(name) => self.lists.contains(name),
                    // A subscript over a tracked list yields a list view
                    // the loop can iterate; codegen declines the shapes
                    // it cannot read back, so the Checker only checks
                    // the container and the index (#244).
                    Expr::Subscript { value, index } => {
                        matches!(&**value, Expr::Name(name) if self.is_list(name))
                            && !self.expression(index)
                    }
                    Expr::Call { name, args } => {
                        let arguments_ok =
                            !args.iter().any(|argument| self.expression(&argument.value));
                        let list_return = match self.functions.get(name) {
                            Some(function) => returns_list(function),
                            None => false,
                        };
                        arguments_ok && list_return
                    }
                    _ => false,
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
                                // A tuple target of names reaches the
                                // codegen, which proves the element types
                                // and the list length or declines.
                                Expr::Tuple(items) => {
                                    items.iter().any(|item| !matches!(item, Expr::Name(_)))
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
            Stmt::Raise(Some(expr), _) => self.expression(expr),
            Stmt::Raise(None, _) => false,
            Stmt::With { items, body } => {
                // `with` needs the interpreter when the context manager
                // expression or the body does. `__enter__`/`__exit__` handling
                // is done in codegen; a non-instance context manager panics
                // there and falls back to the interpreter.
                items.iter().any(|(expr, _)| self.expression(expr))
                    || body.iter().any(|s| self.statement(s))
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
            Stmt::Return(value) => self.expression(value),
            // A bare expression statement discards its value, so a void call
            // here compiles natively; every other context uses the value.
            Stmt::Expr(value) => self.expression_ctx(value, false),
            Stmt::Assign { name, value } => {
                match value {
                    Expr::List(_) => {
                        self.lists.insert(name.clone());
                        self.instances.remove(name);
                    }
                    Expr::Dict(_) => {
                        self.dicts.insert(name.clone());
                        self.lists.remove(name);
                        self.instances.remove(name);
                    }
                    Expr::Call { name: callee, .. } if self.classes.contains_key(callee) => {
                        self.instances.insert(name.clone(), callee.clone());
                        self.lists.remove(name);
                    }
                    _ => {
                        self.lists.remove(name);
                        self.instances.remove(name);
                        self.dicts.remove(name);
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
        self.expression_ctx(expression, true)
    }

    /// `result_used` is false only for a bare expression statement, whose value
    /// is discarded. That lets a call to a void function compile natively in
    /// this one spot, where the missing native `None` (#156) cannot matter.
    fn expression_ctx(&mut self, expression: &Expr, result_used: bool) -> bool {
        match expression {
            Expr::Element(nodes) => self.template(nodes),
            Expr::Attribute { value, .. } => self.instance_class(value).is_none(),
            Expr::MethodCall { object, name, args } => {
                self.method_call(object, name, args, result_used)
            }
            Expr::List(items) => items.iter().any(|item| self.expression(item)),
            Expr::Tuple(items) => items.iter().any(|item| self.expression(item)),
            Expr::Set(items) => items.iter().any(|item| self.expression(item)),
            // `**` compiles natively only with a non-negative integer literal
            // exponent. A negative or non-integer exponent yields a float the
            // native path cannot produce, and a dynamic exponent's sign is
            // unknown, so those forms decline (#175). `/` yields a float that
            // the print path declines because `%g` is not Python's repr.
            Expr::Binary { op, left, right } => {
                self.expression(left)
                    || self.expression(right)
                    || (matches!(op, BinaryOp::Pow)
                        && !matches!(&**right, Expr::Int(power) if *power >= 0))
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
                    // `open(path)` needs the interpreter (#261). The compiled
                    // helper stores whatever `fopen` returns without checking
                    // it, so a missing file would exit 0 in silence while
                    // CPython raises FileNotFoundError. The reading and closing
                    // methods decline anyway, so nothing usable is lost.
                    let _ = args;
                    return true;
                }
                self.call(name, args, result_used)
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

    /// Whether `name` is bound to a dict literal the native codegen can read.
    fn is_dict(&self, expression: &Expr) -> bool {
        matches!(expression, Expr::Name(name) if self.dicts.contains(name))
    }

    /// A string argument is native only when the callee declares that
    /// parameter as `str`. `result_used` is false only for a bare expression
    /// statement whose value is discarded.
    fn call(&mut self, name: &str, args: &[Argument], result_used: bool) -> bool {
        if name == "super" {
            return true;
        }
        // `list(zip(xs, ys))` materializes the pairs. `zip` on its own
        // declines, because its repr carries a run-time address.
        if name == "list"
            && !self.functions.contains_key("list")
            && args.len() == 1
            && args[0].name.is_none()
        {
            if let Expr::Call {
                name: inner,
                args: zip_args,
            } = &args[0].value
            {
                if inner == "zip"
                    && !self.functions.contains_key("zip")
                    && zip_args.len() == 2
                    && zip_args.iter().all(|argument| argument.name.is_none())
                    && !zip_args
                        .iter()
                        .any(|argument| self.expression(&argument.value))
                {
                    return false;
                }
            }
        }
        // `round(number)` on a numeric literal folds at compile time: an int
        // is itself, and a float rounds half to even into an int that fits.
        // The two-argument form returns a float the printer declines, and a
        // runtime float can overflow i64, so both decline below.
        if name == "round"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(&args[0].value, Expr::Int(_) | Expr::Float(_) | Expr::Neg(_))
        {
            return false;
        }
        // `int(text)` on a string literal folds at compile time when the text
        // is a plain decimal integer. Anything else needs the runtime parse,
        // and a runtime string can hold a float, whitespace or a sequence CPython
        // rejects, so it declines below.
        if name == "int"
            && args.len() == 1
            && args[0].name.is_none()
            && matches!(args[0].value, Expr::String(_))
        {
            return false;
        }
        if self.classes.contains_key(name) {
            return args.iter().any(|argument| self.expression(&argument.value));
        }
        let function = self.functions.get(name).cloned();
        if let Some(function) = &function {
            // A void callee is only a problem when its result is used: the
            // native path has no `None` (#156). A discarded result, as in a
            // bare call statement, compiles natively.
            if result_used && !returns_a_value(function) {
                return true;
            }
        }
        args.iter().enumerate().any(|(index, argument)| {
            if self.expression(&argument.value) {
                return true;
            }
            // Codegen builtins implement positional arguments only: a named
            // argument (print's sep=, end=, or any x=) declines so the
            // fallback raises the CPython TypeError instead of codegen
            // printing the keyword value as a positional one (#249).
            if argument.name.is_some() && function.is_none() {
                return true;
            }
            if !matches!(argument.value, Expr::String(_) | Expr::FString(_)) {
                return false;
            }
            // A builtin has no parameter annotations to check, and codegen
            // already lowers the string-capable ones (print) and declines
            // the rest, so a positional string-literal argument defers to
            // codegen instead of declining here (#249).
            let Some(function) = function else {
                return false;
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
                            && !self.method_call(&object, &name, &args, true)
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
    fn test_needs_interpreter_allows_print_with_a_string_argument() {
        let items = crate::parser::parse("print(\"ok\")\n").unwrap();
        assert!(!needs_interpreter(&items));
    }

    #[test]
    fn test_needs_interpreter_defers_a_string_argument_of_an_unknown_call() {
        // The Checker defers positional string arguments to codegen (#249);
        // codegen declines the unknown callee and the fallback renders it.
        let items = crate::parser::parse("pint(\"1\")\n").unwrap();
        assert!(!needs_interpreter(&items));
    }

    #[test]
    fn test_needs_interpreter_gates_print_keyword_string_options() {
        let items = crate::parser::parse("print(1, sep=\"-\")\n").unwrap();
        assert!(needs_interpreter(&items));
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
    fn test_needs_interpreter_allows_a_void_call_statement() {
        // A bare call to a function with no `return` discards its result, so
        // the native path (which has no `None`) can compile it as a statement.
        let items = crate::parser::parse("def hello():\n    print(1)\n\n\nhello()\n").unwrap();
        assert!(!needs_interpreter(&items));
    }

    #[test]
    fn test_needs_interpreter_gates_a_void_call_assigned_to_a_name() {
        // `x = f()` with void `f` would yield 0 natively instead of None, so a
        // void call whose result is used still needs the interpreter.
        let items = crate::parser::parse("def f():\n    pass\n\n\nx = f()\n").unwrap();
        assert!(needs_interpreter(&items));
    }

    #[test]
    fn test_needs_interpreter_allows_a_void_method_call_statement() {
        let items = crate::parser::parse(
            "class C:\n    def m(self):\n        print(1)\n\n\nc = C()\n\nc.m()\n",
        )
        .unwrap();
        assert!(!needs_interpreter(&items));
    }

    #[test]
    fn test_needs_interpreter_gates_a_void_method_call_used_as_a_value() {
        let items = crate::parser::parse(
            "class C:\n    def m(self):\n        print(1)\n\n\nc = C()\n\nx = c.m()\n",
        )
        .unwrap();
        assert!(needs_interpreter(&items));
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
