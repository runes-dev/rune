#[cfg(test)]
use super::needs_interpreter;

use crate::core::element::Node;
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
    pub fn test_needs_interpreter_accepts_the_native_subset() {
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
    pub fn test_needs_interpreter_detects_a_float_literal() {
        assert!(!needs_interpreter(&[Item::Stmt(Stmt::Return(
            Expr::Float(2.5)
        ))]));
    }

    #[test]
    pub fn test_needs_interpreter_detects_a_call_to_a_falling_through_function() {
        let source = "def f():\n    pass\n\n\nprint(f())\n";
        let items = crate::core::syntax::parser::parse(source).unwrap();
        assert!(needs_interpreter(&items));
        let fib = crate::core::syntax::parser::parse(include_str!("../../../../examples/fib.py"))
            .unwrap();
        assert!(!needs_interpreter(&fib));
    }

    #[test]
    pub fn test_needs_interpreter_detects_a_class() {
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
    pub fn test_needs_interpreter_detects_an_attribute() {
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
    pub fn test_binary_stores_operands() {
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
