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
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Function(Function),
    Stmt(Stmt),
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
