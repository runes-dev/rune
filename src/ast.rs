use crate::element::Node;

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
    Value(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Int(i64),
    String(String),
    Name(String),
    List(Vec<Expr>),
    Element(Vec<Node>),
    FString(Vec<FStringPart>),
    Attribute {
        value: Box<Expr>,
        name: String,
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
    Call {
        name: String,
        args: Vec<Argument>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Lt,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    If {
        condition: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    Return(Expr),
    Assign {
        name: String,
        value: Expr,
    },
    SetAttribute {
        object: String,
        name: String,
        value: Expr,
    },
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<String>,
    /// Parameters annotated `str`, passed as pointers by the native ABI.
    pub string_parameters: Vec<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    pub name: String,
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
    items.iter().any(|item| match item {
        Item::Class(_) => true,
        Item::Function(function) => function.body.iter().any(statement_needs_interpreter),
        Item::Stmt(statement) => statement_needs_interpreter(statement),
    })
}

fn statement_needs_interpreter(statement: &Stmt) -> bool {
    match statement {
        Stmt::If {
            condition,
            then_body,
            else_body,
        } => {
            expression_needs_interpreter(condition)
                || then_body.iter().any(statement_needs_interpreter)
                || else_body.iter().any(statement_needs_interpreter)
        }
        Stmt::Return(value) => expression_needs_interpreter(value),
        Stmt::Expr(value) => expression_needs_interpreter(value),
        Stmt::Assign { value, .. } => expression_needs_interpreter(value),
        Stmt::SetAttribute { .. } => true,
    }
}

fn expression_needs_interpreter(expression: &Expr) -> bool {
    match expression {
        Expr::Element(nodes) => template_needs_interpreter(nodes),
        Expr::Attribute { .. } => true,
        Expr::List(items) => items.iter().any(expression_needs_interpreter),
        Expr::Binary { left, right, .. } => {
            expression_needs_interpreter(left) || expression_needs_interpreter(right)
        }
        Expr::Call { args, .. } => args.iter().any(|argument| {
            matches!(argument.value, Expr::String(_) | Expr::FString(_))
                || expression_needs_interpreter(&argument.value)
        }),
        Expr::FString(parts) => parts.iter().any(|part| match part {
            FStringPart::Text(_) => false,
            FStringPart::Value(value) => expression_needs_interpreter(value),
        }),
        Expr::Conditional {
            condition,
            then_value,
            else_value,
        } => {
            expression_needs_interpreter(condition)
                || expression_needs_interpreter(then_value)
                || expression_needs_interpreter(else_value)
        }
        Expr::Int(_) | Expr::String(_) | Expr::Name(_) => false,
    }
}

/// Whether an element template uses a node the native renderer cannot lower.
fn template_needs_interpreter(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| match node {
        Node::Text { .. } => false,
        Node::Expression { source, .. } => match crate::parser::parse_expression(source) {
            Ok(expression) => expression_needs_interpreter(&expression),
            Err(_) => true,
        },
        Node::Element {
            attributes,
            children,
            ..
        } => {
            attributes.iter().any(|attribute| {
                matches!(
                    attribute.value,
                    Some(crate::element::AttributeValue::Expression(_))
                )
            }) || template_needs_interpreter(children)
        }
        Node::Condition {
            condition,
            then_body,
            else_body,
            ..
        } => {
            crate::parser::parse_expression(condition)
                .map_or(true, |expression| expression_needs_interpreter(&expression))
                || template_needs_interpreter(then_body)
                || template_needs_interpreter(else_body)
        }
        Node::Loop {
            target,
            iterable,
            body,
            ..
        } => {
            if target.contains(',') {
                true
            } else {
                match crate::parser::parse_expression(iterable) {
                    Ok(Expr::List(items)) => {
                        items.iter().any(expression_needs_interpreter)
                            || template_needs_interpreter(body)
                    }
                    _ => true,
                }
            }
        }
        Node::Component { .. } => true,
    })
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
            string_parameters: Vec::new(),
            body: vec![statement],
        };
        assert!(!needs_interpreter(&[Item::Function(function)]));
    }

    #[test]
    fn test_needs_interpreter_detects_a_class() {
        let class = Class {
            name: "User".to_string(),
            methods: Vec::new(),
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
