use crate::ast::{BinaryOp, Expr, Function, Item, Stmt};
use std::collections::HashMap;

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
        local: &mut HashMap<String, i64>,
    ) -> Result<Option<i64>, String> {
        match statement {
            Stmt::Return(value) => Ok(Some(self.eval(value, local)?)),
            Stmt::Expr(value) => {
                self.eval(value, local)?;
                Ok(None)
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                let body = if self.eval(condition, local)? == 0 {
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
        local: &mut HashMap<String, i64>,
    ) -> Result<Option<i64>, String> {
        for statement in body {
            if let Some(value) = self.exec(statement, local)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn eval(&mut self, expr: &Expr, local: &HashMap<String, i64>) -> Result<i64, String> {
        match expr {
            Expr::Int(value) => Ok(*value),
            Expr::Name(name) => local
                .get(name)
                .copied()
                .ok_or_else(|| format!("undefined name: {name}")),
            Expr::Binary { op, left, right } => self.binary(*op, left, right, local),
            Expr::Call { name, arg } => self.call(name, arg, local),
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        local: &HashMap<String, i64>,
    ) -> Result<i64, String> {
        let left = self.eval(left, local)?;
        let right = self.eval(right, local)?;
        match op {
            BinaryOp::Add => Ok(left + right),
            BinaryOp::Sub => Ok(left - right),
            BinaryOp::Lt => Ok(i64::from(left < right)),
        }
    }

    fn call(
        &mut self,
        name: &str,
        arg: &Expr,
        local: &HashMap<String, i64>,
    ) -> Result<i64, String> {
        let value = self.eval(arg, local)?;
        if name == "print" {
            self.output.push(value.to_string());
            return Ok(0);
        }
        let function = self
            .functions
            .get(name)
            .cloned()
            .ok_or_else(|| format!("undefined function: {name}"))?;
        let mut scope = HashMap::from([(function.parameter.clone(), value)]);
        Ok(self.exec_block(&function.body, &mut scope)?.unwrap_or(0))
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
