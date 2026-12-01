use crate::ast::{BinaryOp, Expr, Function, Item, Stmt};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(i64),
    Str(String),
    List(Vec<Value>),
}

impl Value {
    fn as_int(&self) -> Result<i64, String> {
        match self {
            Value::Int(value) => Ok(*value),
            _ => Err("expected integer".to_string()),
        }
    }

    fn display(&self) -> String {
        match self {
            Value::Int(value) => value.to_string(),
            Value::Str(value) => value.clone(),
            Value::List(items) => {
                let inner = items
                    .iter()
                    .map(Value::display)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("[{inner}]")
            }
        }
    }
}

#[derive(Default)]
pub struct Interpreter {
    functions: HashMap<String, Function>,
    output: Vec<String>,
}

impl Interpreter {
    pub fn run(&mut self, items: &[Item]) -> Result<Vec<String>, String> {
        for item in items {
            match item {
                Item::Function(function) => {
                    self.functions
                        .insert(function.name.clone(), function.clone());
                }
                Item::Stmt(statement) => {
                    self.exec(statement, &mut HashMap::new())?;
                }
            }
        }
        Ok(self.output.clone())
    }

    fn exec(
        &mut self,
        statement: &Stmt,
        local: &mut HashMap<String, Value>,
    ) -> Result<Option<Value>, String> {
        match statement {
            Stmt::Return(value) => Ok(Some(self.eval(value, local)?)),
            Stmt::Expr(value) => {
                self.eval(value, local)?;
                Ok(None)
            }
            Stmt::Assign { name, value } => {
                let value = self.eval(value, local)?;
                local.insert(name.clone(), value);
                Ok(None)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let body = if self.eval(condition, local)?.as_int()? == 0 {
                    else_body
                } else {
                    then_body
                };
                self.exec_block(body, local)
            }
        }
    }

    fn exec_block(
        &mut self,
        body: &[Stmt],
        local: &mut HashMap<String, Value>,
    ) -> Result<Option<Value>, String> {
        for statement in body {
            if let Some(value) = self.exec(statement, local)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn eval(&mut self, expr: &Expr, local: &HashMap<String, Value>) -> Result<Value, String> {
        match expr {
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::String(value) => Ok(Value::Str(value.clone())),
            Expr::Name(name) => local
                .get(name)
                .cloned()
                .ok_or_else(|| format!("undefined name: {name}")),
            Expr::List(items) => {
                let mut values = Vec::with_capacity(items.len());
                for item in items {
                    values.push(self.eval(item, local)?);
                }
                Ok(Value::List(values))
            }
            Expr::Binary { op, left, right } => self.binary(*op, left, right, local),
            Expr::Call { name, arg } => self.call(name, arg, local),
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        local: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        let left = self.eval(left, local)?.as_int()?;
        let right = self.eval(right, local)?.as_int()?;
        match op {
            BinaryOp::Add => Ok(Value::Int(left + right)),
            BinaryOp::Sub => Ok(Value::Int(left - right)),
            BinaryOp::Lt => Ok(Value::Int(i64::from(left < right))),
        }
    }

    fn call(
        &mut self,
        name: &str,
        arg: &Expr,
        local: &HashMap<String, Value>,
    ) -> Result<Value, String> {
        let value = self.eval(arg, local)?;
        if name == "print" {
            self.output.push(value.display());
            return Ok(Value::Int(0));
        }
        if name == "sum" {
            let Value::List(items) = value else {
                return Err("sum expects a list".to_string());
            };
            let mut total = 0i64;
            for item in items {
                total += item.as_int()?;
            }
            return Ok(Value::Int(total));
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined function: {name}"))?;
        let mut scope = HashMap::from([(function.parameter.clone(), value)]);
        match self.exec_block(&function.body, &mut scope)? {
            Some(result) => Ok(result),
            None => Ok(Value::Int(0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser;

    #[test]
    fn test_run_prints_fib_20() {
        let source = include_str!("../examples/fib.py").replace("fib(35)", "fib(20)");
        let items = parser::parse(&source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["6765".to_string()]);
    }

    #[test]
    fn test_run_reports_undefined_name() {
        let items = parser::parse("print(missing)\n").unwrap();
        let mut interpreter = Interpreter::default();
        assert!(interpreter.run(&items).is_err());
    }

    #[test]
    fn test_run_uses_else_branch() {
        let source =
            "def f(n):\n    if n:\n        return 1\n    else:\n        return 2\nprint(f(0))\n";
        let items = parser::parse(source).unwrap();
        let mut interpreter = Interpreter::default();
        assert_eq!(interpreter.run(&items).unwrap(), vec!["2".to_string()]);
    }
}
